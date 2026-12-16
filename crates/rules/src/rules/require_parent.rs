use std::collections::{HashMap, HashSet};

use oxc_ast::ast::{
    BindingPatternKind, CallExpression, Expression, Function, JSXAttribute, JSXAttributeItem,
    JSXAttributeValue, JSXElement, Statement, UnaryOperator, VariableDeclarator,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use serde::Deserialize;

use crate::JsRuleContext;
use crate::diagnostic::Diagnostic;
use crate::helpers::annotations::comment_tag_values;
use crate::helpers::jsx::{attribute, jsx_name, unwrap_parens};
use crate::helpers::project_index::ModuleSummary;

pub const RULE_NAME: &str = "require-parent";
const INSIDE_TAG: &str = "@systomic-inside";
const MAX_WRAPPER_DEPTH: usize = 4;

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum StringOrVec {
    One(String),
    Many(Vec<String>),
}

impl StringOrVec {
    fn into_group(self) -> String {
        match self {
            Self::One(s) => s,
            Self::Many(v) => v.join("|"),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Options {
    parents: HashMap<String, Vec<StringOrVec>>,
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains('<') {
        return;
    }

    let opts: Options = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        Options::default()
    };

    let option_parents: HashMap<String, Vec<String>> = opts
        .parents
        .into_iter()
        .map(|(k, v)| (k, v.into_iter().map(StringOrVec::into_group).collect()))
        .collect();

    let program = ctx.program;
    let mut visitor = Visitor {
        ctx,
        option_parents,
        ancestor_tags: Vec::new(),
        component_root_spans: HashSet::new(),
        cache: HashMap::new(),
    };

    visitor.visit_program(program);
}

fn collect_root_jsx_expr(expr: &Expression<'_>, out: &mut HashSet<u32>) {
    match unwrap_parens(expr) {
        Expression::JSXElement(el) => {
            out.insert(el.span.start);
        }
        Expression::JSXFragment(frag) => {
            for child in &frag.children {
                if let oxc_ast::ast::JSXChild::Element(el) = child {
                    out.insert(el.span.start);
                }
            }
        }
        Expression::ConditionalExpression(c) => {
            collect_root_jsx_expr(&c.consequent, out);
            collect_root_jsx_expr(&c.alternate, out);
        }
        Expression::LogicalExpression(l) => {
            collect_root_jsx_expr(&l.left, out);
            collect_root_jsx_expr(&l.right, out);
        }
        _ => {}
    }
}

fn collect_root_jsx_spans(stmts: &[Statement<'_>], out: &mut HashSet<u32>) {
    for stmt in stmts {
        match stmt {
            Statement::ReturnStatement(r) => {
                if let Some(arg) = &r.argument {
                    collect_root_jsx_expr(arg, out);
                }
            }
            Statement::ExpressionStatement(e) => {
                collect_root_jsx_expr(&e.expression, out);
            }
            _ => {}
        }
    }
}

fn is_nullish_attr(attr: &JSXAttribute<'_>) -> bool {
    let Some(JSXAttributeValue::ExpressionContainer(c)) = &attr.value else {
        return false;
    };
    let Some(expr) = c.expression.as_expression() else {
        return false;
    };
    match unwrap_parens(expr) {
        Expression::NullLiteral(_) => true,
        Expression::Identifier(id) => id.name.as_str() == "undefined",
        Expression::UnaryExpression(u) => u.operator == UnaryOperator::Void,
        _ => false,
    }
}

struct Visitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    option_parents: HashMap<String, Vec<String>>,
    ancestor_tags: Vec<String>,
    component_root_spans: HashSet<u32>,
    /// Cache: tag name -> required parent spec tokens (e.g. `["FieldLabel|aria-label|aria-labelledby"]`).
    cache: HashMap<String, Option<Vec<String>>>,
}

impl<'a, 'b, 'c> Visitor<'a, 'b, 'c> {
    fn canonical_tag(&self, tag: &str) -> String {
        let mut parts = tag.splitn(2, '.');
        let root = parts.next().unwrap_or(tag);
        let rest = parts.next();
        let summary = self.ctx.module_summary();
        if let Some(imp) = summary.imports.get(root) {
            if imp.imported != "*" && imp.imported != "default" {
                return match rest {
                    Some(r) => format!("{}.{r}", imp.imported),
                    None => imp.imported.clone(),
                };
            }
        }
        tag.to_string()
    }

    fn required_for(&mut self, tag: &str) -> Option<Vec<String>> {
        if let Some(cached) = self.cache.get(tag) {
            return cached.clone();
        }

        let canonical = self.canonical_tag(tag);
        let mut reqs: Vec<String> = Vec::new();
        if let Some(opt) = self
            .option_parents
            .get(tag)
            .or_else(|| self.option_parents.get(&canonical))
        {
            reqs.extend(opt.iter().cloned());
        }

        if reqs.is_empty() {
            let root_ident = tag.split('.').next().unwrap_or(tag);
            let current_summary = self.ctx.module_summary();
            if let Some((_, decl)) = self.ctx.project.resolve_declaration(current_summary, root_ident) {
                if let Some(comment) = &decl.comment {
                    if comment.contains(INSIDE_TAG) {
                        reqs.extend(comment_tag_values(comment, INSIDE_TAG));
                    }
                }
            }
        }

        let result = if reqs.is_empty() { None } else { Some(reqs) };
        self.cache.insert(tag.to_string(), result.clone());
        result
    }

    fn ancestor_satisfies(&self, required_tag: &str) -> bool {
        if self.ancestor_tags.iter().any(|a| {
            tag_matches(a, required_tag) || tag_matches(&self.canonical_tag(a), required_tag)
        }) {
            return true;
        }
        // Check cross-file wrapper components in ancestor stack
        let current_summary = self.ctx.module_summary();
        for anc in &self.ancestor_tags {
            if self.component_wraps_with(current_summary, anc, required_tag, 0) {
                return true;
            }
        }
        false
    }

    fn component_wraps_with(
        &self,
        summary: &ModuleSummary,
        comp_tag: &str,
        required_tag: &str,
        depth: usize,
    ) -> bool {
        if depth >= MAX_WRAPPER_DEPTH {
            return false;
        }
        let root_ident = comp_tag.split('.').next().unwrap_or(comp_tag);
        let Some((file, decl)) = self.ctx.project.resolve_declaration(summary, root_ident) else {
            return false;
        };
        if decl
            .wraps_children_with
            .iter()
            .any(|t| tag_matches(t, required_tag))
        {
            return true;
        }
        if let Some(next_mod) = self.ctx.project.load_module(&file) {
            for wrapped in &decl.wraps_children_with {
                if wrapped.starts_with(|c: char| c.is_ascii_uppercase())
                    && self.component_wraps_with(&next_mod, wrapped, required_tag, depth + 1)
                {
                    return true;
                }
            }
        }
        false
    }
}

fn tag_matches(actual: &str, expected: &str) -> bool {
    if actual == expected {
        return true;
    }
    // Support matching `Field.Label` against `FieldLabel` or vice versa if exact doesn't match
    actual.replace('.', "") == expected.replace('.', "")
}

fn is_prop_alternative(alt: &str) -> bool {
    alt.starts_with(|c: char| c.is_ascii_lowercase())
}

fn collect_component_expr_roots(expr: &Expression<'_>, out: &mut HashSet<u32>) {
    let mut cur = unwrap_parens(expr);
    while let Expression::CallExpression(call) = cur {
        let callee_name = match unwrap_parens(&call.callee) {
            Expression::Identifier(id) => Some(id.name.as_str()),
            Expression::StaticMemberExpression(m) => Some(m.property.name.as_str()),
            _ => None,
        };
        if matches!(callee_name, Some("memo" | "forwardRef")) {
            if let Some(arg) = call.arguments.first().and_then(|a| a.as_expression()) {
                cur = unwrap_parens(arg);
                continue;
            }
        }
        break;
    }
    match cur {
        Expression::ArrowFunctionExpression(arrow) => {
            collect_root_jsx_spans(&arrow.body.statements, out);
        }
        Expression::FunctionExpression(f) => {
            if let Some(body) = &f.body {
                collect_root_jsx_spans(&body.statements, out);
            }
        }
        _ => {}
    }
}

impl<'a, 'b, 'c> Visit<'a> for Visitor<'a, 'b, 'c> {
    fn visit_function(&mut self, func: &Function<'a>, flags: oxc_semantic::ScopeFlags) {
        let is_component = func
            .id
            .as_ref()
            .is_some_and(|id| id.name.as_str().starts_with(|c: char| c.is_ascii_uppercase()));
        if is_component {
            if let Some(body) = &func.body {
                collect_root_jsx_spans(&body.statements, &mut self.component_root_spans);
            }
        }
        walk::walk_function(self, func, flags);
    }

    fn visit_variable_declarator(&mut self, decl: &VariableDeclarator<'a>) {
        if let BindingPatternKind::BindingIdentifier(id) = &decl.id.kind {
            if id.name.as_str().starts_with(|c: char| c.is_ascii_uppercase()) {
                if let Some(init) = &decl.init {
                    collect_component_expr_roots(init, &mut self.component_root_spans);
                }
            }
        }
        walk::walk_variable_declarator(self, decl);
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        // Standalone `export default React.memo(...)` / `React.forwardRef(...)`
        let callee_name = match unwrap_parens(&call.callee) {
            Expression::Identifier(id) => Some(id.name.as_str()),
            Expression::StaticMemberExpression(m) => Some(m.property.name.as_str()),
            _ => None,
        };
        if matches!(callee_name, Some("memo" | "forwardRef")) {
            if let Some(arg) = call.arguments.first().and_then(|a| a.as_expression()) {
                collect_component_expr_roots(arg, &mut self.component_root_spans);
            }
        }
        walk::walk_call_expression(self, call);
    }

    fn visit_jsx_element(&mut self, el: &JSXElement<'a>) {
        let tag = jsx_name(&el.opening_element.name);

        if tag.starts_with(|c: char| c.is_ascii_uppercase()) {
            let is_root = self.component_root_spans.contains(&el.span.start)
                && self.ancestor_tags.is_empty();
            if !is_root {
                if let Some(reqs) = self.required_for(&tag) {
                    let has_spread = el
                        .opening_element
                        .attributes
                        .iter()
                        .any(|a| matches!(a, JSXAttributeItem::SpreadAttribute(_)));

                    let mut missing_groups: Vec<String> = Vec::new();
                    for group in &reqs {
                        let alternatives: Vec<&str> = group
                            .split('|')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .collect();
                        if alternatives.is_empty() {
                            continue;
                        }
                        let has_component_alt = alternatives
                            .iter()
                            .any(|a| a.starts_with(|c: char| c.is_ascii_uppercase()));
                        let is_prop_alt = |alt: &str| -> bool {
                            has_component_alt && is_prop_alternative(alt)
                        };
                        let satisfied = alternatives.iter().any(|alt| {
                            if is_prop_alt(alt) {
                                attribute(&el.opening_element, alt)
                                    .is_some_and(|a| !is_nullish_attr(a))
                                    || has_spread
                            } else {
                                self.ancestor_satisfies(alt)
                            }
                        });
                        if !satisfied {
                            let expected = alternatives
                                .iter()
                                .map(|a| {
                                    if is_prop_alt(a) {
                                        format!("`{a}`")
                                    } else {
                                        format!("`<{a}>`")
                                    }
                                })
                                .collect::<Vec<_>>()
                                .join(" or ");
                            missing_groups.push(expected);
                        }
                    }
                    if !missing_groups.is_empty() {
                        let span = el.opening_element.span();
                        let lc = self.ctx.line_col(span.start as usize);
                        self.ctx.diagnostics.push(Diagnostic {
                            rule: RULE_NAME.to_string(),
                            severity: self.ctx.severity,
                            file: self.ctx.file.to_path_buf(),
                            line: lc.line,
                            column: lc.column,
                            start: span.start as usize,
                            end: span.end as usize,
                            message: format!(
                                "`<{tag}>` requires {}.",
                                missing_groups.join(", ")
                            ),
                            fix: None,
                        });
                    }
                }
            }
        }

        self.ancestor_tags.push(tag);
        walk::walk_jsx_element(self, el);
        self.ancestor_tags.pop();
    }
}
