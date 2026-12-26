//! `allowed-children`: a compound container (`TabsList`, `ButtonGroup`, `BreadcrumbList`, …)
//! only accepts the direct JSX children it declares via `@systomic-children` or the
//! `children` option. Top-down counterpart to `require-parent`.

use std::collections::HashMap;

use oxc_ast::ast::{
    Argument, BindingPatternKind, ChainElement, Expression, Function, JSXChild, JSXElement,
    Statement, VariableDeclaration,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use serde::Deserialize;

use crate::JsRuleContext;
use crate::diagnostic::Diagnostic;
use crate::helpers::annotations::{comment_above, comment_tag_values};
use crate::helpers::jsx::{jsx_name, unwrap_parens};

pub const RULE_NAME: &str = "allowed-children";
const CHILDREN_TAG: &str = "@systomic-children";

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Options {
    children: HashMap<String, Vec<String>>,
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

    let program = ctx.program;
    let mut nested = NestedAnnotations {
        source: ctx.source,
        comments: &program.comments,
        found: HashMap::new(),
    };
    if ctx.source.contains(CHILDREN_TAG) {
        nested.visit_program(program);
    }

    let mut visitor = Visitor {
        nested: nested.found,
        ctx,
        option_children: opts.children,
        cache: HashMap::new(),
    };
    visitor.visit_program(program);
}

fn split_values(values: impl IntoIterator<Item = String>) -> Vec<String> {
    values
        .into_iter()
        .flat_map(|v| {
            v.split('|')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect()
}

fn is_component_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
}

/// `@systomic-children` annotations on components declared anywhere in the file, including
/// components nested inside other functions (which the module summary doesn't index).
struct NestedAnnotations<'s, 'c> {
    source: &'s str,
    comments: &'c [oxc_ast::Comment],
    found: HashMap<String, Vec<String>>,
}

impl NestedAnnotations<'_, '_> {
    fn record(&mut self, name: &str, offset: u32) {
        if !is_component_name(name) || self.found.contains_key(name) {
            return;
        }
        let Some(comment) = comment_above(self.source, self.comments, offset) else {
            return;
        };
        let values = split_values(comment_tag_values(comment, CHILDREN_TAG));
        if !values.is_empty() {
            self.found.insert(name.to_string(), values);
        }
    }
}

impl<'a> Visit<'a> for NestedAnnotations<'_, '_> {
    fn visit_function(&mut self, func: &Function<'a>, flags: oxc_semantic::ScopeFlags) {
        if let Some(id) = &func.id {
            self.record(id.name.as_str(), func.span.start);
        }
        walk::walk_function(self, func, flags);
    }

    fn visit_variable_declaration(&mut self, decl: &VariableDeclaration<'a>) {
        for d in &decl.declarations {
            if let BindingPatternKind::BindingIdentifier(id) = &d.id.kind {
                self.record(id.name.as_str(), decl.span.start);
            }
        }
        walk::walk_variable_declaration(self, decl);
    }
}

struct Visitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    option_children: HashMap<String, Vec<String>>,
    nested: HashMap<String, Vec<String>>,
    /// Container tag -> allowed direct children.
    cache: HashMap<String, Option<Vec<String>>>,
}

/// Names a tag may be matched by: as written, through its imported name
/// (`Trigger` from `import { TabsTrigger as Trigger }`) and without its namespace
/// (`UI.TabsTrigger` from `import * as UI`).
fn tag_names(summary: &crate::helpers::project_index::ModuleSummary, tag: &str) -> Vec<String> {
    let mut names = vec![tag.to_string()];
    let (root, rest) = match tag.split_once('.') {
        Some((root, rest)) => (root, Some(rest)),
        None => (tag, None),
    };
    if let Some(imp) = summary.imports.get(root) {
        if imp.is_namespace {
            if let Some(rest) = rest {
                names.push(rest.to_string());
            }
        } else if imp.imported != "default" && imp.imported != "*" {
            names.push(match rest {
                Some(r) => format!("{}.{r}", imp.imported),
                None => imp.imported.clone(),
            });
        }
    }
    names
}

fn tag_matches(actual: &str, expected: &str) -> bool {
    actual == expected || actual.replace('.', "") == expected.replace('.', "")
}

fn is_fragment(names: &[String]) -> bool {
    names
        .iter()
        .any(|n| n == "Fragment" || n.ends_with(".Fragment"))
}

impl Visitor<'_, '_, '_> {
    fn allowed_for(&mut self, tag: &str) -> Option<Vec<String>> {
        if let Some(cached) = self.cache.get(tag) {
            return cached.clone();
        }
        let summary = self.ctx.module_summary();
        let names = tag_names(summary, tag);

        // The config wins over annotations.
        let mut result = names
            .iter()
            .find_map(|n| self.option_children.get(n))
            .map(|v| split_values(v.iter().cloned()));

        if result.is_none() && is_component_name(tag) {
            let resolved = match tag.split_once('.') {
                None => self.ctx.project.resolve_declaration(summary, tag),
                Some((ns, member)) if !member.contains('.') => {
                    self.ctx.project.resolve_namespace_member(summary, ns, member)
                }
                Some(_) => None,
            };
            let from_decl = resolved
                .and_then(|(_, decl)| decl.comment)
                .map(|c| split_values(comment_tag_values(&c, CHILDREN_TAG)))
                .filter(|v| !v.is_empty());
            result = from_decl.or_else(|| {
                if tag.contains('.') {
                    None
                } else {
                    self.nested.get(tag).cloned()
                }
            });
        }

        let result = result.filter(|v| !v.is_empty());
        self.cache.insert(tag.to_string(), result.clone());
        result
    }

    /// Name of the declaration a component tag resolves to, so a child re-exported under
    /// another name (`export { TabsTrigger as Segment }`) still matches `TabsTrigger`.
    fn declared_name(&self, tag: &str) -> Option<String> {
        if !is_component_name(tag) {
            return None;
        }
        let summary = self.ctx.module_summary();
        let resolved = match tag.split_once('.') {
            None => self.ctx.project.resolve_declaration(summary, tag),
            Some((ns, member)) if !member.contains('.') => {
                self.ctx.project.resolve_namespace_member(summary, ns, member)
            }
            Some(_) => None,
        };
        resolved.map(|(_, decl)| decl.name).filter(|n| !n.is_empty())
    }
}

/// Direct child elements of a container, looking through fragments, conditions, arrays
/// and `.map()` / `.flatMap()` callbacks. Anything else (`{children}`, `{renderItems()}`,
/// variables) can't be known and is skipped.
fn collect_children<'e, 'a>(children: &'e [JSXChild<'a>], out: &mut Vec<&'e JSXElement<'a>>) {
    for child in children {
        match child {
            JSXChild::Element(el) => out.push(el),
            JSXChild::Fragment(frag) => collect_children(&frag.children, out),
            JSXChild::ExpressionContainer(c) => {
                if let Some(expr) = c.expression.as_expression() {
                    collect_expr(expr, out);
                }
            }
            JSXChild::Text(_) | JSXChild::Spread(_) => {}
        }
    }
}

fn collect_expr<'e, 'a>(expr: &'e Expression<'a>, out: &mut Vec<&'e JSXElement<'a>>) {
    match unwrap_parens(expr) {
        Expression::JSXElement(el) => out.push(el),
        Expression::JSXFragment(frag) => collect_children(&frag.children, out),
        Expression::ConditionalExpression(c) => {
            collect_expr(&c.consequent, out);
            collect_expr(&c.alternate, out);
        }
        Expression::LogicalExpression(l) => {
            collect_expr(&l.left, out);
            collect_expr(&l.right, out);
        }
        Expression::ArrayExpression(arr) => {
            for el in &arr.elements {
                if let Some(e) = el.as_expression() {
                    collect_expr(e, out);
                }
            }
        }
        Expression::CallExpression(call) => collect_map_call(&call.callee, &call.arguments, out),
        Expression::ChainExpression(chain) => {
            if let ChainElement::CallExpression(call) = &chain.expression {
                collect_map_call(&call.callee, &call.arguments, out);
            }
        }
        _ => {}
    }
}

fn collect_map_call<'e, 'a>(
    callee: &'e Expression<'a>,
    arguments: &'e [Argument<'a>],
    out: &mut Vec<&'e JSXElement<'a>>,
) {
    let method = match unwrap_parens(callee) {
        Expression::StaticMemberExpression(m) => m.property.name.as_str(),
        Expression::ChainExpression(chain) => match &chain.expression {
            ChainElement::StaticMemberExpression(m) => m.property.name.as_str(),
            _ => return,
        },
        _ => return,
    };
    if !matches!(method, "map" | "flatMap") {
        return;
    }
    let Some(callback) = arguments.first().and_then(|a| a.as_expression()) else {
        return;
    };
    match unwrap_parens(callback) {
        Expression::ArrowFunctionExpression(arrow) => {
            collect_statements(&arrow.body.statements, out);
        }
        Expression::FunctionExpression(f) => {
            if let Some(body) = &f.body {
                collect_statements(&body.statements, out);
            }
        }
        _ => {}
    }
}

fn collect_statements<'e, 'a>(stmts: &'e [Statement<'a>], out: &mut Vec<&'e JSXElement<'a>>) {
    for stmt in stmts {
        collect_statement(stmt, out);
    }
}

fn collect_statement<'e, 'a>(stmt: &'e Statement<'a>, out: &mut Vec<&'e JSXElement<'a>>) {
    match stmt {
        // Arrow functions with an expression body are a single expression statement.
        Statement::ExpressionStatement(e) => collect_expr(&e.expression, out),
        Statement::ReturnStatement(r) => {
            if let Some(arg) = &r.argument {
                collect_expr(arg, out);
            }
        }
        Statement::BlockStatement(b) => collect_statements(&b.body, out),
        Statement::IfStatement(i) => {
            collect_statement(&i.consequent, out);
            if let Some(alt) = &i.alternate {
                collect_statement(alt, out);
            }
        }
        _ => {}
    }
}

fn describe(allowed: &[String]) -> String {
    allowed
        .iter()
        .map(|a| format!("`<{a}>`"))
        .collect::<Vec<_>>()
        .join(", ")
}

impl<'a> Visit<'a> for Visitor<'a, '_, '_> {
    fn visit_jsx_element(&mut self, el: &JSXElement<'a>) {
        if !el.children.is_empty() {
            let tag = jsx_name(&el.opening_element.name);
            if let Some(allowed) = self.allowed_for(&tag) {
                let mut direct: Vec<&JSXElement<'a>> = Vec::new();
                collect_children(&el.children, &mut direct);

                let summary = self.ctx.module_summary();
                let mut i = 0;
                // Fragments (`<Fragment>`, `<React.Fragment>`) are transparent.
                while i < direct.len() {
                    let child = direct[i];
                    let child_tag = jsx_name(&child.opening_element.name);
                    let names = tag_names(summary, &child_tag);
                    if is_fragment(&names) {
                        direct.remove(i);
                        let mut inner = Vec::new();
                        collect_children(&child.children, &mut inner);
                        for (offset, inner_el) in inner.into_iter().enumerate() {
                            direct.insert(i + offset, inner_el);
                        }
                        continue;
                    }
                    i += 1;

                    let matches = |names: &[String]| {
                        allowed
                            .iter()
                            .any(|a| names.iter().any(|n| tag_matches(n, a)))
                    };
                    let ok = matches(&names)
                        || self
                            .declared_name(&child_tag)
                            .is_some_and(|n| matches(std::slice::from_ref(&n)));
                    if ok {
                        continue;
                    }
                    let span = child.opening_element.span();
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
                            "`<{child_tag}>` is not allowed directly inside `<{tag}>`. Allowed children: {}.",
                            describe(&allowed)
                        ),
                        fix: None,
                    });
                }
            }
        }
        walk::walk_jsx_element(self, el);
    }
}
