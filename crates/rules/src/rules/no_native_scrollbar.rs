use std::collections::HashSet;
use std::sync::OnceLock;

use oxc_ast::ast::{
    Expression, Function, JSXElement, ObjectExpression, ObjectPropertyKind, VariableDeclarator,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use regex::Regex;
use serde::Deserialize;

use crate::classes::{ClassToken, collect_from_jsx_attribute, parse_class, split_classes};
use crate::diagnostic::Diagnostic;
use crate::helpers::jsx::{append_class_fix, class_attribute_of, jsx_name};
use crate::helpers::styles::{StyleResolver, property_key, static_style_value, to_camel_case};
use crate::{CssRuleContext, JsRuleContext};

pub const RULE_NAME: &str = "no-native-scrollbar";

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    components: Option<Vec<String>>,
    classes: Option<Vec<String>>,
    attributes: Option<Vec<String>>,
    callees: Option<Vec<String>>,
    style_attributes: Option<Vec<String>>,
}

fn scroll_class_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^overflow(-[xy])?-(auto|scroll)$").unwrap())
}

fn overflow_style_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^overflow(X|Y|Block|Inline)?$").unwrap())
}

fn scroll_value_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b(auto|scroll)\b").unwrap())
}

fn keeps_width_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(scrollbar-(thumb|track|corner|color|gutter)|\[scrollbar-(color|gutter):)")
            .unwrap()
    })
}

fn scroll_area_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"ScrollArea|SimpleBar|OverlayScrollbars|^Scrollbars$").unwrap())
}

fn scroll_area_selector_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(^|[^\w-])(scroll-area|simplebar|os-viewport|os-content)").unwrap()
    })
}

fn webkit_strip_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"::-webkit-scrollbar[\w-]*(:[\w-]+)*$").unwrap())
}

fn is_scrollbar_class(utility: &str) -> bool {
    utility.contains("scrollbar") && !keeps_width_re().is_match(utility)
}

fn is_scroll_area_name(name: &str, extra_components: &[String]) -> bool {
    extra_components.iter().any(|c| c == name)
        || name.split('.').any(|part| scroll_area_re().is_match(part))
}

fn styles_scrollbar_token(token: &ClassToken<'_>, extra_classes: &[String]) -> bool {
    extra_classes
        .iter()
        .any(|c| c == token.raw || c == token.utility)
        || is_scrollbar_class(token.utility)
        || token
            .variants
            .iter()
            .any(|v| v.contains("::-webkit-scrollbar"))
}

fn collect_overflow_and_scrollbar(
    obj: &ObjectExpression<'_>,
    scroll_entry: &mut Option<(String, String)>,
    has_scrollbar_width: &mut bool,
) {
    for prop in &obj.properties {
        let ObjectPropertyKind::ObjectProperty(p) = prop else {
            continue;
        };
        let Some(raw_key) = property_key(p) else {
            continue;
        };
        if raw_key.starts_with(':') || raw_key.starts_with('@') {
            if let Expression::ObjectExpression(nested) = &p.value {
                collect_overflow_and_scrollbar(nested, scroll_entry, has_scrollbar_width);
            }
            continue;
        }
        let key = to_camel_case(&raw_key);
        if key == "scrollbarWidth" {
            *has_scrollbar_width = true;
            continue;
        }
        if scroll_entry.is_none() && overflow_style_re().is_match(&key) {
            if let Some(val) = find_scroll_value(&p.value) {
                *scroll_entry = Some((key, val));
            }
        }
    }
}

fn find_scroll_value(expr: &Expression<'_>) -> Option<String> {
    if let Expression::ObjectExpression(obj) = expr {
        for prop in &obj.properties {
            if let ObjectPropertyKind::ObjectProperty(p) = prop {
                if let Some(val) = find_scroll_value(&p.value) {
                    return Some(val);
                }
            }
        }
        return None;
    }
    let val = static_style_value(expr)?;
    scroll_value_re().is_match(&val).then_some(val)
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains('<')
        || (!ctx.source.contains("overflow")
            && !ctx.source.contains(".css")
            && !ctx.source.contains(".scss")
            && ctx.styling.stylesheets.is_empty())
    {
        return;
    }
    let raw: RawOptions = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        RawOptions::default()
    };
    let styling = ctx.styling;
    let class_attrs: &[String] = raw
        .attributes
        .as_deref()
        .unwrap_or(&styling.class_attributes);
    let class_helpers: &[String] = raw.callees.as_deref().unwrap_or(&styling.class_helpers);
    let style_attrs: &[String] = raw
        .style_attributes
        .as_deref()
        .unwrap_or(&styling.style_attributes);
    let extra_components: &[String] = raw.components.as_deref().unwrap_or(&[]);
    let extra_classes: &[String] = raw.classes.as_deref().unwrap_or(&[]);
    let styles = ctx.styles();
    let consts = ctx.consts();
    let program = ctx.program;

    let mut visitor = JsVisitor {
        ctx,
        class_attrs,
        class_helpers,
        style_attrs,
        extra_components,
        extra_classes,
        styles,
        consts,
        scroll_area_depth: 0,
    };
    visitor.visit_program(program);
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    class_attrs: &'c [String],
    class_helpers: &'c [String],
    style_attrs: &'c [String],
    extra_components: &'c [String],
    extra_classes: &'c [String],
    styles: &'a StyleResolver<'a, 'a>,
    consts: &'a crate::classes::LocalConsts<'a, 'a>,
    scroll_area_depth: usize,
}

impl<'a, 'b, 'c> Visit<'a> for JsVisitor<'a, 'b, 'c> {
    fn visit_function(&mut self, func: &Function<'a>, flags: oxc_semantic::ScopeFlags) {
        let matches = func
            .id
            .as_ref()
            .is_some_and(|id| is_scroll_area_name(id.name.as_str(), self.extra_components));
        if matches {
            self.scroll_area_depth += 1;
        }
        walk::walk_function(self, func, flags);
        if matches {
            self.scroll_area_depth -= 1;
        }
    }

    fn visit_variable_declarator(&mut self, decl: &VariableDeclarator<'a>) {
        let matches = match &decl.id.kind {
            oxc_ast::ast::BindingPatternKind::BindingIdentifier(id) => {
                is_scroll_area_name(id.name.as_str(), self.extra_components)
            }
            _ => false,
        };
        if matches {
            self.scroll_area_depth += 1;
        }
        walk::walk_variable_declarator(self, decl);
        if matches {
            self.scroll_area_depth -= 1;
        }
    }

    fn visit_jsx_element(&mut self, elem: &JSXElement<'a>) {
        let opening = &elem.opening_element;
        let name = jsx_name(&opening.name);
        let is_area = is_scroll_area_name(&name, self.extra_components);
        if is_area {
            self.scroll_area_depth += 1;
        }

        if self.scroll_area_depth == 0 && name != "html" && name != "body" {
            let class_attr = class_attribute_of(opening, self.class_attrs);
            let mut literals = Vec::new();
            if let Some(attr) = class_attr {
                collect_from_jsx_attribute(
                    self.ctx.source,
                    attr,
                    self.class_helpers,
                    Some(self.consts),
                    &mut literals,
                );
            }

            let mut scroll_token: Option<String> = None;
            let mut styled_by_class = false;
            for lit in &literals {
                for token in split_classes(&lit.value) {
                    if scroll_token.is_none() && scroll_class_re().is_match(token.utility) {
                        scroll_token = Some(token.raw.to_string());
                    }
                    if styles_scrollbar_token(&token, self.extra_classes) {
                        styled_by_class = true;
                    }
                }
            }

            let mut scroll_entry: Option<(String, String)> = None;
            let mut has_scrollbar_width = false;
            for obj in self.styles.objects_of_element(opening, self.style_attrs) {
                collect_overflow_and_scrollbar(obj, &mut scroll_entry, &mut has_scrollbar_width);
            }

            if let Some(attr) = class_attr {
                let sheets = self.ctx.stylesheets();
                if !sheets.is_empty() {
                    let matches = sheets.lookup_for_class_attr(
                        self.ctx.source,
                        attr,
                        self.class_helpers,
                        Some(self.consts),
                        self.ctx.project,
                    );
                    for rule in &matches.rules {
                        if rule.target == crate::helpers::css_lookup::SelectorTarget::WebkitScrollbar {
                            has_scrollbar_width = true;
                            continue;
                        }
                        for apply in &rule.applies {
                            for token in split_classes(&apply.params) {
                                if scroll_token.is_none() && scroll_class_re().is_match(token.utility) {
                                    scroll_token = Some(token.raw.to_string());
                                }
                                if styles_scrollbar_token(&token, self.extra_classes) {
                                    styled_by_class = true;
                                }
                            }
                        }
                        for decl in &rule.decls {
                            let prop = decl.prop.to_ascii_lowercase();
                            if prop == "scrollbar-width" {
                                has_scrollbar_width = true;
                            } else if matches!(prop.as_str(), "overflow" | "overflow-x" | "overflow-y")
                                && scroll_value_re().is_match(&decl.value)
                                && scroll_entry.is_none()
                            {
                                scroll_entry = Some((decl.prop.clone(), decl.value.clone()));
                            }
                        }
                    }
                }
            }

            if (scroll_token.is_some() || scroll_entry.is_some())
                && !styled_by_class
                && !has_scrollbar_width
            {
                let span = opening.name.span();
                let start = span.start as usize;
                let end = span.end as usize;
                let lc = self.ctx.line_col(start);

                if let Some(overflow_raw) = scroll_token {
                    let fix =
                        append_class_fix(opening, class_attr, self.class_attrs, "scrollbar-thin");
                    self.ctx.diagnostics.push(Diagnostic {
                        rule: RULE_NAME.to_string(),
                        severity: self.ctx.severity,
                        message: format!(
                            "`<{name}>` scrolls (`{overflow_raw}`) with the default scrollbar, which is wide and gray on Windows and Linux. Add `scrollbar-thin` or use a scroll area component."
                        ),
                        file: self.ctx.file.to_path_buf(),
                        start,
                        end,
                        line: lc.line,
                        column: lc.column,
                        fix,
                    });
                } else if let Some((prop_name, val)) = scroll_entry {
                    self.ctx.diagnostics.push(Diagnostic {
                        rule: RULE_NAME.to_string(),
                        severity: self.ctx.severity,
                        message: format!(
                            "`<{name}>` scrolls (`{prop_name}: \"{val}\"`) with the default scrollbar, which is wide and gray on Windows and Linux. Add `scrollbarWidth: \"thin\"` or use a scroll area component."
                        ),
                        file: self.ctx.file.to_path_buf(),
                        start,
                        end,
                        line: lc.line,
                        column: lc.column,
                        fix: None,
                    });
                }
            }
        }

        walk::walk_jsx_element(self, elem);
        if is_area {
            self.scroll_area_depth -= 1;
        }
    }
}

pub fn check_css(ctx: &mut CssRuleContext<'_, '_>) {
    if !ctx.block_source.contains("overflow") {
        return;
    }

    let mut styled: HashSet<String> = HashSet::new();
    for rule in ctx.css_rules {
        let mut parts: Vec<&str> = rule
            .resolved_selector
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        for part in &parts {
            if part.contains("::-webkit-scrollbar") {
                let base = webkit_strip_re().replace(part, "").trim().to_string();
                styled.insert(base);
            }
        }
        let rule_styles_scrollbar = rule
            .decls
            .iter()
            .any(|d| d.prop.eq_ignore_ascii_case("scrollbar-width"))
            || rule.applies.iter().any(|a| {
                a.params
                    .split_whitespace()
                    .any(|raw| is_scrollbar_class(parse_class(raw, 0).utility))
            });
        if rule_styles_scrollbar {
            for part in parts.drain(..) {
                styled.insert(part.to_string());
            }
        }
    }

    for rule in ctx.css_rules {
        let mut overflow: Option<String> = None;
        for decl in &rule.decls {
            let camel = to_camel_case(&decl.prop.to_ascii_lowercase());
            if overflow_style_re().is_match(&camel) && scroll_value_re().is_match(decl.value) {
                overflow = Some(format!("{}: {}", decl.prop, decl.value));
                break;
            }
        }
        if overflow.is_none() {
            'applies: for apply in &rule.applies {
                for raw in apply.params.split_whitespace() {
                    if scroll_class_re().is_match(parse_class(raw, 0).utility) {
                        overflow = Some(format!("@apply {raw}"));
                        break 'applies;
                    }
                }
            }
        }
        let Some(overflow_desc) = overflow else {
            continue;
        };

        let unstyled: Vec<&str> = rule
            .resolved_selector
            .split(',')
            .map(str::trim)
            .filter(|s| {
                !s.is_empty()
                    && !matches!(*s, "html" | "body" | ":root")
                    && !scroll_area_selector_re().is_match(s)
                    && !styled.contains(*s)
            })
            .collect();
        if unstyled.is_empty() {
            continue;
        }
        let lc = ctx.line_col(rule.rule_start);
        ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: ctx.severity,
            message: format!(
                "`{}` scrolls (`{overflow_desc}`) with the default scrollbar, which is wide and gray on Windows and Linux. Add `scrollbar-width: thin` or use a scroll area component.",
                unstyled.join(", ")
            ),
            file: ctx.file.to_path_buf(),
            start: rule.rule_start,
            end: rule.rule_end,
            line: lc.line,
            column: lc.column,
            fix: None,
        });
    }
}
