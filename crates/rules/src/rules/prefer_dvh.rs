use std::collections::HashSet;
use std::sync::OnceLock;

use oxc_ast::ast::{
    CallExpression, Expression, JSXAttributeItem, JSXAttributeName, JSXOpeningElement,
    ObjectExpression, ObjectPropertyKind,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use regex::Regex;
use serde::Deserialize;

use crate::classes::{
    ClassLiteral, ClassToken, collect_from_arg, collect_from_jsx_attribute, format_class,
    is_class_helper_call, split_classes,
};
use crate::diagnostic::Diagnostic;
use crate::helpers::css_walk::collect_css_rules;
use crate::helpers::styles::{StyleResolver, property_key, static_style_value, to_camel_case};
use crate::{CssRuleContext, JsRuleContext};

pub const RULE_NAME: &str = "prefer-dvh";

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    attributes: Option<Vec<String>>,
    callees: Option<Vec<String>>,
    style_attributes: Option<Vec<String>>,
}

fn replacement_for_screen(utility: &str) -> Option<&'static str> {
    match utility {
        "h-screen" => Some("h-dvh"),
        "min-h-screen" => Some("min-h-dvh"),
        "max-h-screen" => Some("max-h-dvh"),
        _ => None,
    }
}

fn is_height_property(camel: &str) -> bool {
    matches!(
        camel,
        "height" | "minHeight" | "maxHeight" | "blockSize" | "minBlockSize" | "maxBlockSize"
    )
}

fn vh_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:^|[^\w.])(100vh)\b").unwrap())
}

fn replace_100vh(value: &str) -> Option<String> {
    let re = vh_regex();
    let mut out = String::with_capacity(value.len() + 8);
    let mut cursor = 0;
    let mut changed = false;
    for caps in re.captures_iter(value) {
        let m = caps.get(1).unwrap();
        out.push_str(&value[cursor..m.start()]);
        out.push_str("100dvh");
        cursor = m.end();
        changed = true;
    }
    if !changed {
        return None;
    }
    out.push_str(&value[cursor..]);
    Some(out)
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains("screen") && !ctx.source.contains("100vh") {
        return;
    }

    let raw: RawOptions = serde_json::from_value(ctx.options.clone()).unwrap_or_default();
    let class_attributes = raw
        .attributes
        .unwrap_or_else(|| ctx.styling.class_attributes.clone());
    let class_helpers = raw
        .callees
        .unwrap_or_else(|| ctx.styling.class_helpers.clone());
    let style_attributes = raw
        .style_attributes
        .unwrap_or_else(|| ctx.styling.style_attributes.clone());
    let styles = StyleResolver::new(ctx.program);

    let mut visitor = JsVisitor {
        ctx,
        class_attributes,
        class_helpers,
        style_attributes,
        styles,
        seen_literals: HashSet::new(),
    };
    visitor.visit_program(visitor.ctx.program);
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    class_attributes: Vec<String>,
    class_helpers: Vec<String>,
    style_attributes: Vec<String>,
    styles: StyleResolver<'a, 'b>,
    seen_literals: HashSet<(usize, usize)>,
}

impl<'a, 'b, 'c> JsVisitor<'a, 'b, 'c> {
    fn check_literals(&mut self, literals: Vec<ClassLiteral>) {
        for literal in literals {
            if !literal.value.contains("screen") {
                continue;
            }
            if !self
                .seen_literals
                .insert((literal.span_start, literal.span_end))
            {
                continue;
            }
            for token in split_classes(&literal.value) {
                if token.negative {
                    continue;
                }
                let Some(replacement_util) = replacement_for_screen(&token.utility) else {
                    continue;
                };
                let replacement = format_class(&ClassToken {
                    utility: replacement_util.to_string(),
                    ..token.clone()
                });
                let (start, end) = literal.token_span(&token);
                let lc = self.ctx.line_index.line_col(self.ctx.source, start);
                self.ctx.diagnostics.push(Diagnostic {
                    rule: RULE_NAME.to_string(),
                    severity: self.ctx.severity,
                    message: format!(
                        "`{}` is taller than the visible area on mobile. Consider `{}`.",
                        token.raw, replacement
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

    fn check_style_object(&mut self, obj: &ObjectExpression<'a>) {
        for prop in &obj.properties {
            let ObjectPropertyKind::ObjectProperty(p) = prop else {
                continue;
            };
            let Some(key) = property_key(p) else { continue };
            if key.starts_with(':') || key.starts_with('@') {
                if let Expression::ObjectExpression(nested) = &p.value {
                    self.check_style_object(nested);
                }
                continue;
            }
            if !is_height_property(&to_camel_case(&key)) {
                continue;
            }
            self.check_style_leaves(&p.value);
        }
    }

    fn check_style_leaves(&mut self, expr: &Expression<'a>) {
        if let Expression::ObjectExpression(obj) = expr {
            for prop in &obj.properties {
                if let ObjectPropertyKind::ObjectProperty(p) = prop {
                    self.check_style_leaves(&p.value);
                }
            }
            return;
        }
        let Some(found) = static_style_value(expr) else {
            return;
        };
        let Some(replacement) = replace_100vh(&found) else {
            return;
        };
        let span = expr.span();
        let start = span.start as usize;
        let end = span.end as usize;
        let lc = self.ctx.line_index.line_col(self.ctx.source, start);
        self.ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: self.ctx.severity,
            message: format!(
                "`{found}` is taller than the visible area on mobile. Consider `{replacement}`."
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

impl<'a, 'b, 'c> Visit<'a> for JsVisitor<'a, 'b, 'c> {
    fn visit_jsx_opening_element(&mut self, elem: &JSXOpeningElement<'a>) {
        for item in &elem.attributes {
            let JSXAttributeItem::Attribute(attr) = item else {
                continue;
            };
            let JSXAttributeName::Identifier(id) = &attr.name else {
                continue;
            };
            let name = id.name.as_str();
            if self.class_attributes.iter().any(|a| a == name) {
                let mut lits = Vec::new();
                collect_from_jsx_attribute(
                    self.ctx.source,
                    attr,
                    &self.class_helpers,
                    None,
                    &mut lits,
                );
                self.check_literals(lits);
            } else if self.style_attributes.iter().any(|a| a == name) {
                if let Some(oxc_ast::ast::JSXAttributeValue::ExpressionContainer(c)) = &attr.value {
                    if let Some(expr) = c.expression.as_expression() {
                        let mut objs = Vec::new();
                        self.styles.objects_of(expr, &mut objs);
                        for obj in objs {
                            self.check_style_object(obj);
                        }
                    }
                }
            }
        }
        walk::walk_jsx_opening_element(self, elem);
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if self.styles.imports.is_create(call) {
            for arg in &call.arguments {
                if let Some(Expression::ObjectExpression(sheet)) = arg.as_expression() {
                    for prop in &sheet.properties {
                        if let ObjectPropertyKind::ObjectProperty(p) = prop {
                            if let Expression::ObjectExpression(rule_obj) = &p.value {
                                self.check_style_object(rule_obj);
                            }
                        }
                    }
                }
            }
        } else if is_class_helper_call(call, &self.class_helpers) {
            let mut lits = Vec::new();
            let mut seen = HashSet::new();
            for arg in &call.arguments {
                collect_from_arg(
                    self.ctx.source,
                    arg,
                    &self.class_helpers,
                    None,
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
    if !ctx.block_source.contains("100vh") && !ctx.block_source.contains("screen") {
        return;
    }
    let rules = collect_css_rules(ctx.stylesheet, ctx.block_source, ctx.block_offset);
    for rule in rules {
        for decl in &rule.decls {
            if !is_height_property(&to_camel_case(&decl.prop.to_ascii_lowercase())) {
                continue;
            }
            let Some(replacement) = replace_100vh(decl.value) else {
                continue;
            };
            let lc = ctx.line_index.line_col(ctx.host_source, decl.value_start);
            ctx.diagnostics.push(Diagnostic {
                rule: RULE_NAME.to_string(),
                severity: ctx.severity,
                message: format!(
                    "`{}` is taller than the visible area on mobile. Consider `{replacement}`.",
                    decl.value
                ),
                file: ctx.file.to_path_buf(),
                start: decl.value_start,
                end: decl.value_end,
                line: lc.line,
                column: lc.column,
                fix: None,
            });
        }
        for apply in &rule.applies {
            if !apply.params.contains("screen") {
                continue;
            }
            for token in split_classes(apply.params) {
                if token.negative {
                    continue;
                }
                let Some(replacement_util) = replacement_for_screen(&token.utility) else {
                    continue;
                };
                let replacement = format_class(&ClassToken {
                    utility: replacement_util.to_string(),
                    ..token.clone()
                });
                let start = apply.params_start + token.offset;
                let end = start + token.raw.len();
                let lc = ctx.line_index.line_col(ctx.host_source, start);
                ctx.diagnostics.push(Diagnostic {
                    rule: RULE_NAME.to_string(),
                    severity: ctx.severity,
                    message: format!(
                        "`{}` is taller than the visible area on mobile. Consider `{replacement}`.",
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
}
