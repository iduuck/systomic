use std::collections::HashMap;
use std::sync::OnceLock;

use oxc_ast::ast::{
    Expression, JSXElementName, JSXOpeningElement, ObjectExpression, ObjectPropertyKind,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use regex::Regex;
use serde::Deserialize;

use crate::classes::{collect_from_jsx_attribute_checked, parse_class, split_classes};
use crate::diagnostic::{Diagnostic, TextEdit};
use crate::helpers::jsx::{
    append_class_fix, attribute, class_attribute_of, file_matches_ignore, has_click_handler,
    is_interactive_name, is_interactive_role, may_carry_classes, string_attribute,
};
use crate::helpers::styles::{property_key, static_style_value};
use crate::{CssRuleContext, JsRuleContext};

pub const RULE_NAME: &str = "interactive-cursor";

const CLICKABLE_INPUTS: &[&str] = &[
    "checkbox", "radio", "submit", "button", "reset", "file", "range", "color", "image",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum CursorMode {
    #[default]
    Pointer,
    Default,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    cursor: Option<CursorMode>,
    ignore: Option<Vec<String>>,
    attributes: Option<Vec<String>>,
    callees: Option<Vec<String>>,
    style_attributes: Option<Vec<String>>,
}

fn is_clickable(elem: &JSXOpeningElement<'_>) -> bool {
    let JSXElementName::Identifier(id) = &elem.name else {
        return false;
    };
    let tag = id.name.as_str();
    if !tag.starts_with(|c: char| c.is_ascii_lowercase()) {
        return false;
    }
    if string_attribute(elem, "aria-hidden") == Some("true") {
        return false;
    }
    if tag == "a" {
        return attribute(elem, "href").is_none() && has_click_handler(elem);
    }
    if matches!(tag, "button" | "select" | "summary") {
        return true;
    }
    if tag == "input" {
        let input_type = string_attribute(elem, "type").unwrap_or("text");
        return CLICKABLE_INPUTS.contains(&input_type);
    }
    if let Some(role) = string_attribute(elem, "role") {
        if is_interactive_role(role) && role != "scrollbar" {
            return true;
        }
    }
    has_click_handler(elem)
}

fn collect_style_cursors<'a>(
    obj: &'a ObjectExpression<'a>,
    out: &mut Vec<(Option<String>, usize, usize)>,
) {
    for prop in &obj.properties {
        let ObjectPropertyKind::ObjectProperty(p) = prop else {
            continue;
        };
        let Some(key) = property_key(p) else { continue };
        if let Expression::ObjectExpression(nested) = &p.value {
            if key == "cursor" {
                for inner in &nested.properties {
                    if let ObjectPropertyKind::ObjectProperty(ip) = inner {
                        let span = ip.value.span();
                        out.push((
                            static_style_value(&ip.value),
                            span.start as usize,
                            span.end as usize,
                        ));
                    }
                }
            } else if key.starts_with(':') || key.starts_with('@') {
                collect_style_cursors(nested, out);
            }
            continue;
        }
        if key == "cursor" {
            let span = p.value.span();
            out.push((
                static_style_value(&p.value),
                span.start as usize,
                span.end as usize,
            ));
        }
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
    if file_matches_ignore(ctx.rel_path, raw.ignore.as_deref()) {
        return;
    }
    let mode = raw.cursor.unwrap_or(CursorMode::Pointer);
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
    let program = ctx.program;

    let mut visitor = JsVisitor {
        ctx,
        mode,
        class_attrs,
        class_helpers,
        style_attrs,
    };
    visitor.visit_program(program);
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    mode: CursorMode,
    class_attrs: &'c [String],
    class_helpers: &'c [String],
    style_attrs: &'c [String],
}

impl<'a, 'b, 'c> Visit<'a> for JsVisitor<'a, 'b, 'c> {
    fn visit_jsx_opening_element(&mut self, elem: &JSXOpeningElement<'a>) {
        if is_clickable(elem) {
            let JSXElementName::Identifier(id) = &elem.name else {
                walk::walk_jsx_opening_element(self, elem);
                return;
            };
            let name = id.name.as_str();
            let styles = self.ctx.styles();
            let consts = self.ctx.consts();

            let class_attr = class_attribute_of(elem, self.class_attrs);
            let mut literals = Vec::new();
            let has_unresolved = if let Some(attr) = class_attr {
                collect_from_jsx_attribute_checked(
                    self.ctx.source,
                    attr,
                    self.class_helpers,
                    Some(consts),
                    &mut literals,
                )
            } else {
                false
            };

            let mut cursors = Vec::new();
            for obj in styles.objects_of_element(elem, self.style_attrs) {
                collect_style_cursors(obj, &mut cursors);
            }

            match self.mode {
                CursorMode::Default => {
                    for lit in &literals {
                        for token in split_classes(&lit.value) {
                            if token.utility != "cursor-pointer" {
                                continue;
                            }
                            let (start, end) = lit.token_span(&token);
                            let lc = self.ctx.line_col(start);
                            self.ctx.diagnostics.push(Diagnostic {
                                rule: RULE_NAME.to_string(),
                                severity: self.ctx.severity,
                                message: format!(
                                    "`<{name}>` sets `{}`. Clickable elements keep the default cursor in this product, like native buttons.",
                                    token.raw
                                ),
                                file: self.ctx.file.to_path_buf(),
                                start,
                                end,
                                line: lc.line,
                                column: lc.column,
                                fix: lit.remove_token_fix(&token),
                            });
                        }
                    }
                    for (val, start, end) in cursors {
                        if val.as_deref() != Some("pointer") {
                            continue;
                        }
                        let raw_text = self.ctx.source.get(start..end).unwrap_or("\"pointer\"");
                        let lc = self.ctx.line_col(start);
                        self.ctx.diagnostics.push(Diagnostic {
                            rule: RULE_NAME.to_string(),
                            severity: self.ctx.severity,
                            message: format!(
                                "`<{name}>` sets `cursor: {raw_text}`. Clickable elements keep the default cursor in this product, like native buttons."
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
                CursorMode::Pointer => {
                    let has_cursor_class = literals.iter().any(|lit| {
                        split_classes(&lit.value)
                            .iter()
                            .any(|t| t.utility.starts_with("cursor-"))
                    });
                    if !has_cursor_class
                        && !has_unresolved
                        && cursors.is_empty()
                        && !may_carry_classes(elem, class_attr, styles)
                    {
                        let span = elem.name.span();
                        let start = span.start as usize;
                        let end = span.end as usize;
                        let lc = self.ctx.line_col(start);
                        let fix =
                            append_class_fix(elem, class_attr, self.class_attrs, "cursor-pointer");
                        self.ctx.diagnostics.push(Diagnostic {
                            rule: RULE_NAME.to_string(),
                            severity: self.ctx.severity,
                            message: format!(
                                "`<{name}>` is clickable but has no `cursor-pointer`. Clickable elements show the pointer cursor in this product."
                            ),
                            file: self.ctx.file.to_path_buf(),
                            start,
                            end,
                            line: lc.line,
                            column: lc.column,
                            fix,
                        });
                    }
                }
            }
        }
        walk::walk_jsx_opening_element(self, elem);
    }
}

fn interactive_css_selector(compound: &str) -> bool {
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    static ROLE_RE: OnceLock<Regex> = OnceLock::new();
    static CLASS_RE: OnceLock<Regex> = OnceLock::new();

    if TAG_RE
        .get_or_init(|| Regex::new(r"^(?:button|a|input|select|summary)(?:[^\w-]|$)").unwrap())
        .is_match(compound)
    {
        return true;
    }
    if let Some(caps) = ROLE_RE
        .get_or_init(|| Regex::new(r#"\[role=["']?([\w-]+)"#).unwrap())
        .captures(compound)
    {
        if is_interactive_role(&caps[1]) {
            return true;
        }
    }
    CLASS_RE
        .get_or_init(|| Regex::new(r"\.([\w-]+)").unwrap())
        .captures_iter(compound)
        .any(|c| is_interactive_name(&c[1]))
}

pub fn check_css(ctx: &mut CssRuleContext<'_, '_>) {
    static PSEUDO_RE: OnceLock<Regex> = OnceLock::new();
    static ATTR_RE: OnceLock<Regex> = OnceLock::new();
    static CLASS_CHECK_RE: OnceLock<Regex> = OnceLock::new();

    let raw: RawOptions = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        RawOptions::default()
    };
    if file_matches_ignore(ctx.rel_path, raw.ignore.as_deref()) {
        return;
    }
    let mode = raw.cursor.unwrap_or(CursorMode::Pointer);
    let pseudo_re = PSEUDO_RE.get_or_init(|| Regex::new(r"::?[\w-]+(?:\([^)]*\))?").unwrap());
    let attr_re = ATTR_RE.get_or_init(|| Regex::new(r"\[[^\]]*\]").unwrap());
    let class_check_re = CLASS_CHECK_RE.get_or_init(|| Regex::new(r"\.[\w-]").unwrap());

    let mut controls: HashMap<String, (Option<(usize, usize)>, bool)> = HashMap::new();

    for rule in ctx.css_rules {
        for raw_sel in rule.resolved_selector.split(',') {
            let trimmed = raw_sel.trim();
            let compound = trimmed
                .split(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '+' | '~'))
                .rfind(|s| !s.is_empty())
                .unwrap_or("");
            let no_pseudo = pseudo_re.replace_all(compound, "");
            let base = attr_re
                .replace_all(&no_pseudo, |caps: &regex::Captures<'_>| {
                    let s = &caps[0];
                    if s.starts_with("[role=") {
                        s.to_string()
                    } else {
                        String::new()
                    }
                })
                .into_owned();
            if base.is_empty() || !interactive_css_selector(&base) {
                continue;
            }

            let cursor_decls: Vec<_> = rule
                .decls
                .iter()
                .filter(|d| d.prop.eq_ignore_ascii_case("cursor"))
                .collect();
            let has_applied_cursor = rule.applies.iter().any(|a| {
                a.params
                    .split_whitespace()
                    .any(|t| parse_class(t, 0).utility.starts_with("cursor-"))
            });

            if mode == CursorMode::Default {
                for decl in cursor_decls {
                    if decl.value.trim() != "pointer" {
                        continue;
                    }
                    let lc = ctx.line_col(decl.decl_start);
                    let mut remove_start = decl.decl_start;
                    let mut remove_end = decl.decl_end;
                    if ctx.host_source.as_bytes().get(remove_end) == Some(&b';') {
                        remove_end += 1;
                    }
                    if remove_start > 0
                        && ctx.host_source.as_bytes()[remove_start - 1] == b' '
                        && ctx.host_source.as_bytes().get(remove_end) == Some(&b' ')
                    {
                        remove_start -= 1;
                    }
                    ctx.diagnostics.push(Diagnostic {
                        rule: RULE_NAME.to_string(),
                        severity: ctx.severity,
                        message: format!(
                            "`{trimmed}` sets `cursor: pointer`. Clickable elements keep the default cursor in this product, like native buttons."
                        ),
                        file: ctx.file.to_path_buf(),
                        start: decl.decl_start,
                        end: decl.decl_end,
                        line: lc.line,
                        column: lc.column,
                        fix: Some(TextEdit {
                            start: remove_start,
                            end: remove_end,
                            replacement: String::new(),
                        }),
                    });
                }
                continue;
            }

            if !class_check_re.is_match(&base) {
                continue;
            }
            let entry = controls.entry(base.clone()).or_insert((None, false));
            if base == compound {
                entry.0 = Some((rule.rule_start, rule.rule_end));
            }
            entry.1 |= !cursor_decls.is_empty() || has_applied_cursor;
        }
    }

    if mode == CursorMode::Pointer {
        let mut sorted: Vec<_> = controls.into_iter().collect();
        sorted.sort_by_key(|(_, (span, _))| span.map(|s| s.0).unwrap_or(usize::MAX));
        for (selector, (rule_span, has_cursor)) in sorted {
            if let (Some((start, end)), false) = (rule_span, has_cursor) {
                let lc = ctx.line_col(start);
                ctx.diagnostics.push(Diagnostic {
                    rule: RULE_NAME.to_string(),
                    severity: ctx.severity,
                    message: format!(
                        "`{selector}` styles a clickable element but sets no cursor. Clickable elements show the pointer cursor in this product: add `cursor: pointer`."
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
}
