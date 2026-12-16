use std::collections::HashSet;
use std::sync::OnceLock;

use oxc_ast::ast::{
    CallExpression, Expression, JSXAttributeItem, JSXAttributeName, JSXOpeningElement,
    ObjectExpression, ObjectPropertyKind, PropertyKey,
};
use oxc_ast_visit::{Visit, walk};
use regex::Regex;
use serde::Deserialize;

use crate::classes::{
    ClassLiteral, collect_from_arg, collect_from_jsx_attribute, format_class_with_variants,
    is_class_helper_call, split_classes,
};
use crate::diagnostic::{Diagnostic, TextEdit};
use crate::helpers::jsx::jsx_name;
use crate::{CssRuleContext, JsRuleContext};

pub const RULE_NAME: &str = "prefer-focus-visible";

const DEFAULT_IGNORE_ELEMENTS: &[&str] = &["input", "textarea", "select"];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    ignore_elements: Option<Vec<String>>,
    ignore_selectors: Option<Vec<String>>,
    attributes: Option<Vec<String>>,
    callees: Option<Vec<String>>,
}

fn default_ignore_selector_regex() -> &'static [Regex] {
    static RE: OnceLock<Vec<Regex>> = OnceLock::new();
    RE.get_or_init(|| vec![Regex::new(r"^(input|textarea|select)\b").unwrap()])
}

fn focus_variant_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^((?:group|peer)-)?focus(/.+)?$").unwrap())
}

fn focus_pseudo_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r":focus(?:[^-\w]|$)").unwrap())
}

fn rewrite_focus_variant(variant: &str) -> Option<String> {
    if !variant.contains("focus") {
        return None;
    }
    let caps = focus_variant_regex().captures(variant)?;
    let prefix = caps.get(1).map(|m| m.as_str()).unwrap_or("");
    let group = caps.get(2).map(|m| m.as_str()).unwrap_or("");
    Some(format!("{prefix}focus-visible{group}"))
}

fn replace_focus_pseudos(text: &str) -> Option<String> {
    if !text.contains(":focus") {
        return None;
    }
    let mut out = String::with_capacity(text.len() + 16);
    let mut cursor = 0usize;
    let mut changed = false;

    for m in focus_pseudo_regex().find_iter(text) {
        let start = m.start();
        let focus_end = start + ":focus".len();
        out.push_str(&text[cursor..start]);
        out.push_str(":focus-visible");
        cursor = focus_end;
        changed = true;
    }

    if !changed {
        return None;
    }
    out.push_str(&text[cursor..]);
    Some(out)
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains("focus") {
        return;
    }

    let raw: RawOptions = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        RawOptions::default()
    };

    let styling = ctx.styling;
    let custom_ignore = raw.ignore_elements;
    let class_attrs: &[String] = raw
        .attributes
        .as_deref()
        .unwrap_or(&styling.class_attributes);
    let class_helpers: &[String] = raw.callees.as_deref().unwrap_or(&styling.class_helpers);
    let program = ctx.program;

    let mut visitor = JsVisitor {
        ctx,
        custom_ignore: custom_ignore.as_deref(),
        class_attrs,
        class_helpers,
        reported_literal_spans: HashSet::new(),
    };
    visitor.visit_program(program);
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    custom_ignore: Option<&'c [String]>,
    class_attrs: &'c [String],
    class_helpers: &'c [String],
    reported_literal_spans: HashSet<(usize, usize)>,
}

impl<'a, 'b, 'c> JsVisitor<'a, 'b, 'c> {
    fn is_ignored_element(&self, name: &str) -> bool {
        match self.custom_ignore {
            Some(list) => list.iter().any(|ig| ig == name),
            None => DEFAULT_IGNORE_ELEMENTS.contains(&name),
        }
    }

    fn check_literals(&mut self, literals: Vec<ClassLiteral<'a>>) {
        for literal in literals {
            if !literal.value.contains("focus") {
                continue;
            }
            if !self
                .reported_literal_spans
                .insert((literal.span_start, literal.span_end))
            {
                continue;
            }
            for token in split_classes(&literal.value) {
                if token.variants.is_empty() {
                    continue;
                }
                let mut changed = false;
                let new_variants: Vec<String> = token
                    .variants
                    .iter()
                    .map(|v| {
                        if let Some(replaced) = rewrite_focus_variant(v) {
                            changed = true;
                            replaced
                        } else {
                            (*v).to_string()
                        }
                    })
                    .collect();
                if !changed {
                    continue;
                }
                let replacement = format_class_with_variants(&token, &new_variants);
                let (start, end) = literal.token_span(&token);
                let fix = literal.replace_token_fix(&token, replacement.clone());
                let lc = self.ctx.line_col(start);
                self.ctx.diagnostics.push(Diagnostic {
                    rule: RULE_NAME.to_string(),
                    severity: self.ctx.severity,
                    message: format!(
                        "`{}` styles mouse focus too. Use `{}`.",
                        token.raw, replacement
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

    fn check_stylex_object(&mut self, obj: &ObjectExpression<'a>) {
        for prop in &obj.properties {
            let ObjectPropertyKind::ObjectProperty(p) = prop else {
                continue;
            };
            if let PropertyKey::StringLiteral(key_lit) = &p.key {
                let key = key_lit.value.as_str();
                if let Some(replacement) = replace_focus_pseudos(key) {
                    let start = key_lit.span.start as usize;
                    let end = key_lit.span.end as usize;
                    let raw = self.ctx.source.get(start..end).unwrap_or("");
                    let fix = if raw.len() >= 2 && &raw[1..raw.len() - 1] == key {
                        let quote = &raw[0..1];
                        Some(TextEdit {
                            start,
                            end,
                            replacement: format!("{quote}{replacement}{quote}"),
                        })
                    } else {
                        None
                    };
                    let lc = self.ctx.line_col(start);
                    self.ctx.diagnostics.push(Diagnostic {
                        rule: RULE_NAME.to_string(),
                        severity: self.ctx.severity,
                        message: format!("`{key}` styles mouse focus too. Use `{replacement}`."),
                        file: self.ctx.file.to_path_buf(),
                        start,
                        end,
                        line: lc.line,
                        column: lc.column,
                        fix,
                    });
                }
            }
            if let Expression::ObjectExpression(nested) = &p.value {
                self.check_stylex_object(nested);
            }
        }
    }
}

impl<'a, 'b, 'c> Visit<'a> for JsVisitor<'a, 'b, 'c> {
    fn visit_jsx_opening_element(&mut self, elem: &JSXOpeningElement<'a>) {
        let name = jsx_name(&elem.name);
        if self.is_ignored_element(&name) {
            return;
        }
        let consts = self.ctx.consts();
        for attr_item in &elem.attributes {
            let JSXAttributeItem::Attribute(attr) = attr_item else {
                continue;
            };
            let JSXAttributeName::Identifier(id) = &attr.name else {
                continue;
            };
            if !self.class_attrs.iter().any(|a| a == id.name.as_str()) {
                continue;
            }
            let mut lits = Vec::new();
            collect_from_jsx_attribute(
                self.ctx.source,
                attr,
                self.class_helpers,
                Some(consts),
                &mut lits,
            );
            self.check_literals(lits);
        }
        walk::walk_jsx_opening_element(self, elem);
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if self.ctx.styles().imports.is_create(call) {
            for arg in &call.arguments {
                if let Some(Expression::ObjectExpression(obj)) = arg.as_expression() {
                    self.check_stylex_object(obj);
                }
            }
        } else if is_class_helper_call(call, self.class_helpers) {
            let consts = self.ctx.consts();
            let mut lits = Vec::new();
            let mut seen = HashSet::new();
            for arg in &call.arguments {
                collect_from_arg(
                    self.ctx.source,
                    arg,
                    self.class_helpers,
                    Some(consts),
                    0,
                    &mut seen,
                    &mut lits,
                );
            }
            self.check_literals(lits);
        }
        walk::walk_call_expression(self, call);
    }
}

pub fn check_css(ctx: &mut CssRuleContext<'_, '_>) {
    static FOCUS_COMPOUND: OnceLock<Regex> = OnceLock::new();

    if !ctx.block_source.contains("focus") {
        return;
    }

    let custom_ignore: Option<Vec<Regex>> = if ctx.has_custom_options() {
        let raw: RawOptions = serde_json::from_value(ctx.options.clone()).unwrap_or_default();
        raw.ignore_selectors
            .map(|list| list.into_iter().filter_map(|p| Regex::new(&p).ok()).collect())
    } else {
        None
    };
    let ignore_selectors: &[Regex] = custom_ignore
        .as_deref()
        .unwrap_or_else(|| default_ignore_selector_regex());
    let focus_re =
        FOCUS_COMPOUND.get_or_init(|| Regex::new(r"([^\s>+~,()]*):focus(?:[^-\w]|$)").unwrap());

    for rule in ctx.css_rules {
        if let Some(sel_text) = ctx.host_source.get(rule.selector_start..rule.selector_end) {
            if sel_text.contains(":focus") {
                for caps in focus_re.captures_iter(sel_text) {
                    let compound = caps.get(1).map(|m| m.as_str()).unwrap_or("");
                    if ignore_selectors.iter().any(|ig| ig.is_match(compound)) {
                        continue;
                    }
                    let full_start = caps.get(0).unwrap().start();
                    let start = rule.selector_start + full_start + compound.len();
                    let end = start + ":focus".len();
                    let lc = ctx.line_col(start);
                    ctx.diagnostics.push(Diagnostic {
                        rule: RULE_NAME.to_string(),
                        severity: ctx.severity,
                        message: "`:focus` styles mouse focus too. Use `:focus-visible`.".to_string(),
                        file: ctx.file.to_path_buf(),
                        start,
                        end,
                        line: lc.line,
                        column: lc.column,
                        fix: Some(TextEdit {
                            start,
                            end,
                            replacement: ":focus-visible".to_string(),
                        }),
                    });
                }
            }
        }

        for apply in &rule.applies {
            if !apply.params.contains("focus") {
                continue;
            }
            for token in split_classes(apply.params) {
                if token.variants.is_empty() {
                    continue;
                }
                let mut changed = false;
                let new_variants: Vec<String> = token
                    .variants
                    .iter()
                    .map(|v| {
                        if let Some(replaced) = rewrite_focus_variant(v) {
                            changed = true;
                            replaced
                        } else {
                            (*v).to_string()
                        }
                    })
                    .collect();
                if !changed {
                    continue;
                }
                let replacement = format_class_with_variants(&token, &new_variants);
                let start = apply.params_start + token.offset;
                let end = start + token.raw.len();
                let lc = ctx.line_col(start);
                ctx.diagnostics.push(Diagnostic {
                    rule: RULE_NAME.to_string(),
                    severity: ctx.severity,
                    message: format!(
                        "`{}` styles mouse focus too. Use `{}`.",
                        token.raw, replacement
                    ),
                    file: ctx.file.to_path_buf(),
                    start,
                    end,
                    line: lc.line,
                    column: lc.column,
                    fix: Some(TextEdit {
                        start,
                        end,
                        replacement,
                    }),
                });
            }
        }
    }
}
