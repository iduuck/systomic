use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;

use oxc_ast::ast::{
    Argument, ArrayExpressionElement, CallExpression, Expression, ImportDeclarationSpecifier,
    JSXAttributeItem, JSXAttributeName, JSXAttributeValue, JSXElementName, JSXExpression,
    JSXOpeningElement, ModuleExportName, ObjectExpression, ObjectPropertyKind, Program,
    PropertyKey, Statement, StringLiteral, TemplateElement,
};
use oxc_ast_visit::{Visit, walk};
use raffia::Spanned;
use raffia::ast::{SimpleBlock, Statement as CssStatement};
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;
use systomic_config::{Severity, StylingConfig};
use systomic_project::LineIndex;

use crate::classes::{ClassToken, format_class, split_classes};
use crate::diagnostic::{Diagnostic, TextEdit};
use crate::{CssRuleContext, JsRuleContext};

pub const RULE_NAME: &str = "prefer-focus-visible";

const DEFAULT_IGNORE_ELEMENTS: &[&str] = &["input", "textarea", "select"];
const DEFAULT_IGNORE_SELECTORS: &[&str] = &[r"^(input|textarea|select)\b"];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    ignore_elements: Option<Vec<String>>,
    ignore_selectors: Option<Vec<String>>,
    attributes: Option<Vec<String>>,
    callees: Option<Vec<String>>,
}

struct Options {
    ignore_elements: Vec<String>,
    ignore_selectors: Vec<Regex>,
    class_attributes: Vec<String>,
    class_helpers: Vec<String>,
}

impl Options {
    fn from_value(value: &Value, styling: &StylingConfig) -> Self {
        let raw: RawOptions = serde_json::from_value(value.clone()).unwrap_or_default();
        let ignore_elements = raw
            .ignore_elements
            .unwrap_or_else(|| DEFAULT_IGNORE_ELEMENTS.iter().map(|s| (*s).to_string()).collect());
        let selector_patterns = raw
            .ignore_selectors
            .unwrap_or_else(|| DEFAULT_IGNORE_SELECTORS.iter().map(|s| (*s).to_string()).collect());
        let ignore_selectors = selector_patterns
            .into_iter()
            .filter_map(|p| Regex::new(&p).ok())
            .collect();
        let class_attributes = raw
            .attributes
            .unwrap_or_else(|| styling.class_attributes.clone());
        let class_helpers = raw
            .callees
            .unwrap_or_else(|| styling.class_helpers.clone());

        Self {
            ignore_elements,
            ignore_selectors,
            class_attributes,
            class_helpers,
        }
    }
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
    let caps = focus_variant_regex().captures(variant)?;
    let prefix = caps.get(1).map(|m| m.as_str()).unwrap_or("");
    let group = caps.get(2).map(|m| m.as_str()).unwrap_or("");
    Some(format!("{prefix}focus-visible{group}"))
}

fn replace_focus_pseudos(text: &str) -> Option<String> {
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

#[derive(Default)]
struct StylexImports {
    namespaces: HashSet<String>,
    create_names: HashSet<String>,
}

impl StylexImports {
    fn collect(program: &Program<'_>) -> Self {
        let mut out = Self::default();
        for stmt in &program.body {
            let Statement::ImportDeclaration(decl) = stmt else {
                continue;
            };
            let src = decl.source.value.as_str();
            if src != "@stylexjs/stylex" && src != "stylex" {
                continue;
            }
            let Some(specifiers) = &decl.specifiers else {
                continue;
            };
            for spec in specifiers {
                match spec {
                    ImportDeclarationSpecifier::ImportNamespaceSpecifier(ns) => {
                        out.namespaces.insert(ns.local.name.to_string());
                    }
                    ImportDeclarationSpecifier::ImportDefaultSpecifier(def) => {
                        out.namespaces.insert(def.local.name.to_string());
                    }
                    ImportDeclarationSpecifier::ImportSpecifier(named) => {
                        let imported = match &named.imported {
                            ModuleExportName::IdentifierName(id) => id.name.as_str(),
                            ModuleExportName::IdentifierReference(id) => id.name.as_str(),
                            ModuleExportName::StringLiteral(s) => s.value.as_str(),
                        };
                        if imported == "create" {
                            out.create_names.insert(named.local.name.to_string());
                        }
                    }
                }
            }
        }
        out
    }

    fn is_stylex_create(&self, call: &CallExpression<'_>) -> bool {
        match &call.callee {
            Expression::Identifier(id) => self.create_names.contains(id.name.as_str()),
            Expression::StaticMemberExpression(member) => {
                member.property.name.as_str() == "create"
                    && matches!(
                        &member.object,
                        Expression::Identifier(id) if self.namespaces.contains(id.name.as_str())
                    )
            }
            _ => false,
        }
    }
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains("focus") {
        return;
    }

    let options = Options::from_value(ctx.options, ctx.styling);
    let stylex = StylexImports::collect(ctx.program);

    let mut visitor = JsVisitor {
        file: ctx.file,
        source: ctx.source,
        line_index: ctx.line_index,
        severity: ctx.severity,
        options: &options,
        stylex: &stylex,
        reported_literal_spans: HashSet::new(),
        diagnostics: ctx.diagnostics,
    };
    visitor.visit_program(ctx.program);
}

struct JsVisitor<'a, 'b> {
    file: &'b Path,
    source: &'a str,
    line_index: &'b LineIndex,
    severity: Severity,
    options: &'b Options,
    stylex: &'b StylexImports,
    /// Avoid double-reporting string literals visited both via JSX attributes and nested helper calls.
    reported_literal_spans: HashSet<(usize, usize)>,
    diagnostics: &'b mut Vec<Diagnostic>,
}

impl<'a, 'b> JsVisitor<'a, 'b> {
    fn check_class_text(&mut self, value: &str, value_start: Option<usize>, fallback_start: usize, fallback_end: usize) {
        if !value.contains("focus") {
            return;
        }
        if !self.reported_literal_spans.insert((fallback_start, fallback_end)) {
            return;
        }
        for token in split_classes(value) {
            self.check_token(&token, value_start, fallback_start, fallback_end);
        }
    }

    fn check_token(&mut self, token: &ClassToken, value_start: Option<usize>, fallback_start: usize, fallback_end: usize) {
        let mut changed = false;
        let new_variants: Vec<String> = token
            .variants
            .iter()
            .map(|v| {
                if let Some(replaced) = rewrite_focus_variant(v) {
                    changed = true;
                    replaced
                } else {
                    v.clone()
                }
            })
            .collect();
        if !changed {
            return;
        }

        let replaced_token = ClassToken {
            variants: new_variants,
            ..token.clone()
        };
        let replacement = format_class(&replaced_token);

        let (start, end, fix) = match value_start {
            Some(vs) => {
                let s = vs + token.offset;
                let e = s + token.raw.len();
                (
                    s,
                    e,
                    Some(TextEdit {
                        start: s,
                        end: e,
                        replacement: replacement.clone(),
                    }),
                )
            }
            None => (fallback_start, fallback_end, None),
        };

        let lc = self.line_index.line_col(self.source, start);
        self.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: self.severity,
            message: format!(
                "`{}` styles mouse focus too. Use `{}`.",
                token.raw, replacement
            ),
            file: self.file.to_path_buf(),
            start,
            end,
            line: lc.line,
            column: lc.column,
            fix,
        });
    }

    fn check_string_literal(&mut self, lit: &StringLiteral<'a>) {
        let span = lit.span;
        let start = span.start as usize;
        let end = span.end as usize;
        let val = lit.value.as_str();
        let value_start = if end >= start + 2 && &self.source[start + 1..end - 1] == val {
            Some(start + 1)
        } else {
            None
        };
        self.check_class_text(val, value_start, start, end);
    }

    fn check_template_element(&mut self, el: &TemplateElement<'a>) {
        let span = el.span;
        let start = span.start as usize;
        let end = span.end as usize;
        let raw = el.value.raw.as_str();
        let cooked = el.value.cooked.as_ref().map(|c| c.as_str()).unwrap_or(raw);
        let value_start = if cooked == raw {
            if end.saturating_sub(start) == raw.len() && self.source.get(start..end) == Some(raw) {
                Some(start)
            } else if self.source.get(start + 1..start + 1 + raw.len()) == Some(raw) {
                Some(start + 1)
            } else {
                None
            }
        } else {
            None
        };
        self.check_class_text(cooked, value_start, start, end);
    }

    fn collect_classes_from_expr(&mut self, expr: &Expression<'a>) {
        match expr {
            Expression::StringLiteral(lit) => self.check_string_literal(lit),
            Expression::TemplateLiteral(tpl) => {
                for quasi in &tpl.quasis {
                    self.check_template_element(quasi);
                }
                for inner in &tpl.expressions {
                    self.collect_classes_from_expr(inner);
                }
            }
            Expression::ConditionalExpression(cond) => {
                self.collect_classes_from_expr(&cond.consequent);
                self.collect_classes_from_expr(&cond.alternate);
            }
            Expression::LogicalExpression(logic) => {
                self.collect_classes_from_expr(&logic.left);
                self.collect_classes_from_expr(&logic.right);
            }
            Expression::ArrayExpression(arr) => {
                for el in &arr.elements {
                    match el {
                        ArrayExpressionElement::SpreadElement(s) => {
                            self.collect_classes_from_expr(&s.argument);
                        }
                        ArrayExpressionElement::Elision(_) => {}
                        _ => {
                            if let Some(inner) = el.as_expression() {
                                self.collect_classes_from_expr(inner);
                            }
                        }
                    }
                }
            }
            Expression::ObjectExpression(obj) => {
                self.collect_classes_from_object(obj);
            }
            Expression::CallExpression(call) => {
                if self.is_class_helper_call(call) {
                    for arg in &call.arguments {
                        self.collect_classes_from_arg(arg);
                    }
                }
            }
            Expression::ParenthesizedExpression(p) => self.collect_classes_from_expr(&p.expression),
            Expression::TSAsExpression(a) => self.collect_classes_from_expr(&a.expression),
            Expression::TSSatisfiesExpression(s) => self.collect_classes_from_expr(&s.expression),
            Expression::TSNonNullExpression(n) => self.collect_classes_from_expr(&n.expression),
            _ => {}
        }
    }

    fn collect_classes_from_object(&mut self, obj: &ObjectExpression<'a>) {
        for prop in &obj.properties {
            match prop {
                ObjectPropertyKind::SpreadProperty(spread) => {
                    self.collect_classes_from_expr(&spread.argument);
                }
                ObjectPropertyKind::ObjectProperty(p) => {
                    if let PropertyKey::StringLiteral(lit) = &p.key {
                        self.check_string_literal(lit);
                    }
                    self.collect_classes_from_expr(&p.value);
                }
            }
        }
    }

    fn collect_classes_from_arg(&mut self, arg: &Argument<'a>) {
        match arg {
            Argument::SpreadElement(spread) => self.collect_classes_from_expr(&spread.argument),
            _ => {
                if let Some(expr) = arg.as_expression() {
                    self.collect_classes_from_expr(expr);
                }
            }
        }
    }

    fn is_class_helper_call(&self, call: &CallExpression<'a>) -> bool {
        let callee_name = match &call.callee {
            Expression::Identifier(id) => Some(id.name.as_str()),
            Expression::StaticMemberExpression(member) => Some(member.property.name.as_str()),
            _ => None,
        };
        callee_name.is_some_and(|name| self.options.class_helpers.iter().any(|h| h == name))
    }

    fn check_stylex_object(&mut self, obj: &ObjectExpression<'a>) {
        for prop in &obj.properties {
            let ObjectPropertyKind::ObjectProperty(p) = prop else {
                continue;
            };
            if let PropertyKey::StringLiteral(key_lit) = &p.key {
                let key = key_lit.value.as_str();
                if let Some(replacement) = replace_focus_pseudos(key) {
                    let span = key_lit.span;
                    let start = span.start as usize;
                    let end = span.end as usize;
                    let raw = self.source.get(start..end).unwrap_or("");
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
                    let lc = self.line_index.line_col(self.source, start);
                    self.diagnostics.push(Diagnostic {
                        rule: RULE_NAME.to_string(),
                        severity: self.severity,
                        message: format!(
                            "`{key}` styles mouse focus too. Use `{replacement}`."
                        ),
                        file: self.file.to_path_buf(),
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

impl<'a, 'b> Visit<'a> for JsVisitor<'a, 'b> {
    fn visit_jsx_opening_element(&mut self, elem: &JSXOpeningElement<'a>) {
        let element_name = match &elem.name {
            JSXElementName::Identifier(id) => Some(id.name.as_str()),
            _ => None,
        };
        let ignored_element = element_name
            .is_some_and(|name| self.options.ignore_elements.iter().any(|ig| ig == name));

        for attr_item in &elem.attributes {
            let JSXAttributeItem::Attribute(attr) = attr_item else {
                continue;
            };
            let attr_name = match &attr.name {
                JSXAttributeName::Identifier(id) => id.name.as_str(),
                JSXAttributeName::NamespacedName(_) => continue,
            };
            if !self.options.class_attributes.iter().any(|a| a == attr_name) {
                continue;
            }
            if ignored_element {
                // Still mark string spans so nested helper calls don't re-report on an ignored element.
                continue;
            }
            if let Some(value) = &attr.value {
                match value {
                    JSXAttributeValue::StringLiteral(lit) => self.check_string_literal(lit),
                    JSXAttributeValue::ExpressionContainer(container) => {
                        if let Some(expr) = container.expression.as_expression() {
                            self.collect_classes_from_expr(expr);
                        } else if matches!(container.expression, JSXExpression::EmptyExpression(_)) {
                            // empty
                        }
                    }
                    _ => {}
                }
            }
        }

        if !ignored_element {
            walk::walk_jsx_opening_element(self, elem);
        }
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if self.stylex.is_stylex_create(call) {
            for arg in &call.arguments {
                if let Some(Expression::ObjectExpression(obj)) = arg.as_expression() {
                    self.check_stylex_object(obj);
                }
            }
        } else if self.is_class_helper_call(call) {
            for arg in &call.arguments {
                self.collect_classes_from_arg(arg);
            }
        }
        walk::walk_call_expression(self, call);
    }
}

// ---------------------------------------------------------------------------------------------
// CSS / SCSS / <style> support via `raffia`

pub fn check_css(ctx: &mut CssRuleContext<'_, '_>) {
    if !ctx.block_source.contains("focus") {
        return;
    }

    let options = Options::from_value(ctx.options, ctx.styling);
    walk_css_statements(
        &ctx.stylesheet.statements,
        ctx.file,
        ctx.host_source,
        ctx.block_source,
        ctx.block_offset,
        ctx.line_index,
        ctx.severity,
        &options,
        ctx.diagnostics,
    );
}

#[allow(clippy::too_many_arguments)]
fn walk_css_statements(
    statements: &[CssStatement<'_>],
    file: &Path,
    host_source: &str,
    block_source: &str,
    block_offset: usize,
    line_index: &LineIndex,
    severity: Severity,
    options: &Options,
    out: &mut Vec<Diagnostic>,
) {
    for stmt in statements {
        match stmt {
            CssStatement::QualifiedRule(rule) => {
                let sel_span = rule.selector.span();
                if let Some(sel_text) = block_source.get(sel_span.start..sel_span.end) {
                    check_css_selector(
                        sel_text,
                        block_offset + sel_span.start,
                        file,
                        host_source,
                        line_index,
                        severity,
                        options,
                        out,
                    );
                }
                walk_css_block(
                    &rule.block,
                    file,
                    host_source,
                    block_source,
                    block_offset,
                    line_index,
                    severity,
                    options,
                    out,
                );
            }
            CssStatement::AtRule(at_rule) => {
                let name = at_rule.name.span();
                let name_text = block_source.get(name.start..name.end).unwrap_or("");
                if name_text.eq_ignore_ascii_case("apply") {
                    if let Some(prelude) = &at_rule.prelude {
                        let p_span = prelude.span();
                        if let Some(params) = block_source.get(p_span.start..p_span.end) {
                            check_css_apply(
                                params,
                                block_offset + p_span.start,
                                file,
                                host_source,
                                line_index,
                                severity,
                                out,
                            );
                        }
                    }
                }
                if let Some(block) = &at_rule.block {
                    walk_css_block(
                        block,
                        file,
                        host_source,
                        block_source,
                        block_offset,
                        line_index,
                        severity,
                        options,
                        out,
                    );
                }
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn walk_css_block(
    block: &SimpleBlock<'_>,
    file: &Path,
    host_source: &str,
    block_source: &str,
    block_offset: usize,
    line_index: &LineIndex,
    severity: Severity,
    options: &Options,
    out: &mut Vec<Diagnostic>,
) {
    walk_css_statements(
        &block.statements,
        file,
        host_source,
        block_source,
        block_offset,
        line_index,
        severity,
        options,
        out,
    );
}

#[allow(clippy::too_many_arguments)]
fn check_css_selector(
    selector: &str,
    selector_offset: usize,
    file: &Path,
    host_source: &str,
    line_index: &LineIndex,
    severity: Severity,
    options: &Options,
    out: &mut Vec<Diagnostic>,
) {
    static FOCUS_COMPOUND: OnceLock<Regex> = OnceLock::new();
    let re = FOCUS_COMPOUND.get_or_init(|| Regex::new(r"([^\s>+~,()]*):focus(?:[^-\w]|$)").unwrap());

    for caps in re.captures_iter(selector) {
        let compound = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        if options.ignore_selectors.iter().any(|ig| ig.is_match(compound)) {
            continue;
        }
        let full_start = caps.get(0).unwrap().start();
        let focus_rel_start = full_start + compound.len();
        let start = selector_offset + focus_rel_start;
        let end = start + ":focus".len();
        let lc = line_index.line_col(host_source, start);
        out.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity,
            message: "`:focus` styles mouse focus too. Use `:focus-visible`.".to_string(),
            file: file.to_path_buf(),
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

fn check_css_apply(
    params: &str,
    params_offset: usize,
    file: &Path,
    host_source: &str,
    line_index: &LineIndex,
    severity: Severity,
    out: &mut Vec<Diagnostic>,
) {
    if !params.contains("focus") {
        return;
    }
    for token in split_classes(params) {
        let mut changed = false;
        let new_variants: Vec<String> = token
            .variants
            .iter()
            .map(|v| {
                if let Some(replaced) = rewrite_focus_variant(v) {
                    changed = true;
                    replaced
                } else {
                    v.clone()
                }
            })
            .collect();
        if !changed {
            continue;
        }
        let replacement = format_class(&ClassToken {
            variants: new_variants,
            ..token.clone()
        });
        let start = params_offset + token.offset;
        let end = start + token.raw.len();
        let lc = line_index.line_col(host_source, start);
        out.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity,
            message: format!(
                "`{}` styles mouse focus too. Use `{}`.",
                token.raw, replacement
            ),
            file: file.to_path_buf(),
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
