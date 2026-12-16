use std::collections::HashMap;
use std::sync::OnceLock;

use oxc_ast::ast::{
    Expression, JSXAttributeItem, JSXAttributeName, JSXAttributeValue, JSXElement,
    JSXElementName, JSXOpeningElement, ObjectExpression, ObjectPropertyKind,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use regex::Regex;
use serde::Deserialize;

use crate::classes::{ClassLiteral, collect_from_jsx_attribute, split_classes};
use crate::diagnostic::Diagnostic;
use crate::helpers::jsx::{attribute, jsx_name};
use crate::helpers::styles::{StyleResolver, property_key, static_style_value, to_camel_case};
use crate::helpers::units::{css_length_to_px, font_shorthand_size, format_px, mobile_font_size};
use crate::{CssRuleContext, JsRuleContext};

pub const RULE_NAME: &str = "min-input-font-size";

const MIN_SIZE: f64 = 16.0;
const DEFAULT_COMPONENT_PATTERN: &str = r"(^|[a-z])(Input|Textarea|TextArea|TextField)$";
const NON_TEXT_TYPES: &[&str] = &[
    "checkbox", "radio", "range", "color", "file", "hidden", "submit", "button", "reset", "image",
];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    component_pattern: Option<String>,
    font_sizes: Option<HashMap<String, f64>>,
    breakpoints: Option<Vec<String>>,
    desktop_breakpoint: Option<String>,
    attributes: Option<Vec<String>>,
    callees: Option<Vec<String>>,
    style_attributes: Option<Vec<String>>,
}

fn default_component_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(DEFAULT_COMPONENT_PATTERN).unwrap())
}

fn empty_font_sizes() -> &'static HashMap<String, f64> {
    static EMPTY: OnceLock<HashMap<String, f64>> = OnceLock::new();
    EMPTY.get_or_init(HashMap::new)
}

fn static_attr_value(elem: &JSXOpeningElement<'_>, name: &str) -> Option<Option<String>> {
    let attr = attribute(elem, name)?;
    let Some(val) = &attr.value else {
        return Some(Some("true".to_string()));
    };
    match val {
        JSXAttributeValue::StringLiteral(s) => Some(Some(s.value.to_string())),
        JSXAttributeValue::ExpressionContainer(c) => {
            if let Some(expr) = c.expression.as_expression() {
                match expr {
                    Expression::StringLiteral(s) => Some(Some(s.value.to_string())),
                    Expression::BooleanLiteral(b) => Some(Some(b.value.to_string())),
                    Expression::NumericLiteral(n) => Some(Some(n.value.to_string())),
                    _ => Some(None),
                }
            } else {
                Some(None)
            }
        }
        _ => Some(None),
    }
}

fn mobile_style_value<'e, 'a>(expr: &'e Expression<'a>) -> Option<&'e Expression<'a>> {
    let Expression::ObjectExpression(obj) = expr else {
        return Some(expr);
    };
    let mut base = None;
    let mut max = None;
    for prop in &obj.properties {
        let ObjectPropertyKind::ObjectProperty(p) = prop else {
            continue;
        };
        let Some(k) = property_key(p) else { continue };
        if k == "default" {
            base = Some(&p.value);
        } else if k.contains("max-width") {
            max = Some(&p.value);
        }
    }
    mobile_style_value(max.or(base)?)
}

fn find_font_size_in_obj<'e, 'a>(
    obj: &'e ObjectExpression<'a>,
) -> Option<(String, f64, usize, usize)> {
    for prop in &obj.properties {
        let ObjectPropertyKind::ObjectProperty(p) = prop else {
            continue;
        };
        let Some(raw_key) = property_key(p) else {
            continue;
        };
        let key = to_camel_case(&raw_key);
        if key != "fontSize" && key != "font" {
            continue;
        }
        let val_expr = mobile_style_value(&p.value)?;
        let text = static_style_value(val_expr)?;
        let px = if key == "font" {
            font_shorthand_size(&text)?
        } else {
            css_length_to_px(&text)?
        };
        let span = val_expr.span();
        return Some((
            format!("{key}: {text}"),
            px,
            span.start as usize,
            span.end as usize,
        ));
    }
    None
}

#[derive(Clone)]
struct FontSizeSource {
    px: f64,
    found: String,
    start: usize,
    end: usize,
    is_plain_class: bool,
}

fn field_kind(
    opening: &JSXOpeningElement<'_>,
    component_re: &Regex,
) -> Option<(String, bool)> {
    match &opening.name {
        JSXElementName::Identifier(id) => {
            let name = id.name.as_str();
            if name == "input" {
                if let Some(Some(ty)) = static_attr_value(opening, "type") {
                    if NON_TEXT_TYPES.contains(&ty.as_str()) {
                        return None;
                    }
                }
                return Some(("input".to_string(), true));
            }
            if matches!(name, "textarea" | "select") {
                return Some((name.to_string(), true));
            }
            if name.starts_with(|c: char| c.is_ascii_lowercase()) {
                if let Some(Some(ed)) = static_attr_value(opening, "contentEditable") {
                    if ed != "false" {
                        return Some(("editable element".to_string(), true));
                    }
                }
                return None;
            }
            if component_re.is_match(name) {
                Some((format!("`<{name}>`"), false))
            } else {
                None
            }
        }
        JSXElementName::IdentifierReference(id) => {
            let name = id.name.as_str();
            if component_re.is_match(name) {
                Some((format!("`<{name}>`"), false))
            } else {
                None
            }
        }
        JSXElementName::MemberExpression(member) => {
            if component_re.is_match(member.property.name.as_str()) {
                Some((format!("`<{}>`", jsx_name(&opening.name)), false))
            } else {
                None
            }
        }
        _ => None,
    }
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains('<') {
        return;
    }
    let raw: RawOptions = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        RawOptions::default()
    };

    if raw.component_pattern.is_none()
        && !ctx.source.contains("<input")
        && !ctx.source.contains("<textarea")
        && !ctx.source.contains("<select")
        && !ctx.source.contains("contentEditable")
        && !ctx.source.contains("Input")
        && !ctx.source.contains("Textarea")
        && !ctx.source.contains("TextArea")
        && !ctx.source.contains("TextField")
    {
        return;
    }

    let custom_re = raw
        .component_pattern
        .as_deref()
        .and_then(|p| Regex::new(p).ok());
    let component_re: &Regex = custom_re.as_ref().unwrap_or_else(|| default_component_re());
    let font_sizes: &HashMap<String, f64> =
        raw.font_sizes.as_ref().unwrap_or_else(|| empty_font_sizes());
    let breakpoints = raw.breakpoints.as_deref();
    let desktop = raw.desktop_breakpoint.as_deref().unwrap_or("md");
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
    let styles = ctx.styles();
    let consts = ctx.consts();
    let program = ctx.program;

    let mut visitor = JsVisitor {
        ctx,
        component_re,
        font_sizes,
        breakpoints,
        desktop,
        class_attrs,
        class_helpers,
        style_attrs,
        styles,
        consts,
        ancestor_sizes: Vec::new(),
    };
    visitor.visit_program(program);
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    component_re: &'c Regex,
    font_sizes: &'c HashMap<String, f64>,
    breakpoints: Option<&'c [String]>,
    desktop: &'c str,
    class_attrs: &'c [String],
    class_helpers: &'c [String],
    style_attrs: &'c [String],
    styles: &'a StyleResolver<'a, 'a>,
    consts: &'a crate::classes::LocalConsts<'a, 'a>,
    ancestor_sizes: Vec<Option<FontSizeSource>>,
}

impl<'a, 'b, 'c> JsVisitor<'a, 'b, 'c> {
    fn own_size(&self, opening: &JSXOpeningElement<'a>) -> Option<FontSizeSource> {
        for obj in self.styles.objects_of_element(opening, self.style_attrs) {
            if let Some((found, px, start, end)) = find_font_size_in_obj(obj) {
                return Some(FontSizeSource {
                    px,
                    found,
                    start,
                    end,
                    is_plain_class: false,
                });
            }
        }

        let mut literals: Vec<ClassLiteral<'a>> = Vec::new();
        let mut first_class_attr: Option<&oxc_ast::ast::JSXAttribute<'a>> = None;
        for item in &opening.attributes {
            let JSXAttributeItem::Attribute(attr) = item else {
                continue;
            };
            let JSXAttributeName::Identifier(id) = &attr.name else {
                continue;
            };
            if self.class_attrs.iter().any(|a| a == id.name.as_str()) {
                if first_class_attr.is_none() {
                    first_class_attr = Some(attr);
                }
                collect_from_jsx_attribute(
                    self.ctx.source,
                    attr,
                    self.class_helpers,
                    Some(self.consts),
                    &mut literals,
                );
            }
        }
        if !literals.is_empty() {
            // Build flat token list with owning literal index.
            let mut tokens = Vec::new();
            let mut lit_indices = Vec::new();
            for (li, lit) in literals.iter().enumerate() {
                for tok in split_classes(&lit.value) {
                    tokens.push(tok);
                    lit_indices.push(li);
                }
            }
            if let Some((win_idx, px)) = mobile_font_size(&tokens, self.font_sizes, self.breakpoints) {
                let tok = &tokens[win_idx];
                let lit = &literals[lit_indices[win_idx]];
                let (start, end) = lit.token_span(tok);
                return Some(FontSizeSource {
                    px,
                    found: tok.raw.to_string(),
                    start,
                    end,
                    is_plain_class: tok.variants.is_empty(),
                });
            }
        }

        // Check imported CSS modules & configured stylesheets (`import styles from "./field.module.css"`)
        if let Some(attr) = first_class_attr {
            let sheets = self.ctx.stylesheets();
            if !sheets.is_empty() {
                let matches = sheets.lookup_for_class_attr(
                    self.ctx.source,
                    attr,
                    self.class_helpers,
                    Some(self.consts),
                    self.ctx.project,
                );
                let mut found_css: Option<(f64, String)> = None;
                for rule in &matches.rules {
                    if rule.desktop_only
                        || rule.conditional
                        || rule.target != crate::helpers::css_lookup::SelectorTarget::Base
                    {
                        continue;
                    }
                    for decl in &rule.decls {
                        let prop = decl.prop.to_ascii_lowercase();
                        let px = if prop == "font-size" {
                            css_length_to_px(&decl.value)
                        } else if prop == "font" {
                            font_shorthand_size(&decl.value)
                        } else {
                            None
                        };
                        if let Some(px) = px {
                            found_css = Some((px, format!(".{} {{ {}: {} }}", rule.class_name, decl.prop, decl.value)));
                        }
                    }
                }
                if let Some((px, found)) = found_css {
                    let span = attr.span();
                    return Some(FontSizeSource {
                        px,
                        found,
                        start: span.start as usize,
                        end: span.end as usize,
                        is_plain_class: false,
                    });
                }
            }
        }
        None
    }
}

impl<'a, 'b, 'c> Visit<'a> for JsVisitor<'a, 'b, 'c> {
    fn visit_jsx_element(&mut self, elem: &JSXElement<'a>) {
        let opening = &elem.opening_element;
        let own = self.own_size(opening);

        if let Some((label, is_host)) = field_kind(opening, self.component_re) {
            let (source, inherited) = match &own {
                Some(s) => (Some(s.clone()), false),
                None if is_host => {
                    let found = self
                        .ancestor_sizes
                        .iter()
                        .rev()
                        .find_map(|a| a.as_ref().cloned());
                    let inh = found.is_some();
                    (found, inh)
                }
                None => (None, false),
            };

            if let Some(src) = source {
                if src.px < MIN_SIZE {
                    let px_str = format_px(src.px);
                    let px_num = px_str.trim_end_matches("px");
                    let hint = if src.is_plain_class && !inherited {
                        format!(" (`text-base {}:{}`)", self.desktop, src.found)
                    } else {
                        String::new()
                    };
                    let (start, end) = if inherited {
                        (opening.span.start as usize, opening.span.end as usize)
                    } else {
                        (src.start, src.end)
                    };
                    let lc = self.ctx.line_col(start);
                    let message = if inherited {
                        format!(
                            "This {label} inherits {px_num}px from `{}` on phones. iOS Safari zooms in below 16px on focus; set 16px on the field{hint}.",
                            src.found
                        )
                    } else {
                        format!(
                            "`{}` makes this {label} {px_num}px on phones. iOS Safari zooms in below 16px on focus; use 16px on phones{hint}.",
                            src.found
                        )
                    };
                    self.ctx.diagnostics.push(Diagnostic {
                        rule: RULE_NAME.to_string(),
                        severity: self.ctx.severity,
                        message,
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

        self.ancestor_sizes.push(own);
        walk::walk_jsx_element(self, elem);
        self.ancestor_sizes.pop();
    }
}

fn field_selector_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(^|[\s>+~(])(input|textarea|select)(?:[^\w-]|$)|\[contenteditable")
            .unwrap()
    })
}

fn non_text_input_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r#"(?i)\[type=["']?(checkbox|radio|range|color|file|hidden|submit|button|reset|image)\b"#,
        )
        .unwrap()
    })
}

pub fn check_css(ctx: &mut CssRuleContext<'_, '_>) {
    if !ctx.block_source.contains("font") && !ctx.block_source.contains("text-") {
        return;
    }

    let field_re = field_selector_re();
    let non_text_re = non_text_input_re();
    let empty = empty_font_sizes();

    for rule in ctx.css_rules {
        if rule.desktop_only {
            continue;
        }
        let matches_field = rule
            .resolved_selector
            .split(',')
            .any(|part| field_re.is_match(part) && !non_text_re.is_match(part));
        if !matches_field {
            continue;
        }

        for decl in &rule.decls {
            let is_font = decl.prop.eq_ignore_ascii_case("font");
            let is_font_size = decl.prop.eq_ignore_ascii_case("font-size");
            if !is_font && !is_font_size {
                continue;
            }
            let px = if is_font {
                font_shorthand_size(decl.value)
            } else {
                css_length_to_px(decl.value)
            };
            let Some(px) = px else { continue };
            if px >= MIN_SIZE {
                continue;
            }
            let lc = ctx.line_col(decl.decl_start);
            let px_num = format_px(px);
            let px_num = px_num.trim_end_matches("px");
            ctx.diagnostics.push(Diagnostic {
                rule: RULE_NAME.to_string(),
                severity: ctx.severity,
                message: format!(
                    "`{}: {}` makes text fields {px_num}px on phones. iOS Safari zooms in below 16px on focus; use 16px on phones.",
                    decl.prop, decl.value
                ),
                file: ctx.file.to_path_buf(),
                start: decl.decl_start,
                end: decl.decl_end,
                line: lc.line,
                column: lc.column,
                fix: None,
            });
        }

        for apply in &rule.applies {
            if !apply.params.contains("text-") {
                continue;
            }
            let tokens = split_classes(apply.params);
            let Some((idx, px)) = mobile_font_size(&tokens, empty, None) else {
                continue;
            };
            if px >= MIN_SIZE {
                continue;
            }
            let token = &tokens[idx];
            let start = apply.params_start + token.offset;
            let end = start + token.raw.len();
            let lc = ctx.line_col(start);
            let px_num = format_px(px);
            let px_num = px_num.trim_end_matches("px");
            ctx.diagnostics.push(Diagnostic {
                rule: RULE_NAME.to_string(),
                severity: ctx.severity,
                message: format!(
                    "`{}` makes text fields {px_num}px on phones. iOS Safari zooms in below 16px on focus; use 16px on phones.",
                    token.raw
                ),
                file: ctx.file.to_path_buf(),
                start,
                end,
                line: lc.line,
                column: lc.column,
                fix: None,
            });
        }
    }
}
