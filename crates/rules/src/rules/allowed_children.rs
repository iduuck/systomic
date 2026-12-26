//! `allowed-children`: a compound container (`TabsList`, `ButtonGroup`, `BreadcrumbList`, …)
//! only accepts the direct JSX children it declares via `@systomic-children` or the
//! `children` option. Top-down counterpart to `require-parent`.

use std::collections::HashMap;

use oxc_ast::ast::{
    Argument, BindingPatternKind, BlockStatement, ChainElement, Expression, Function,
    FunctionBody, JSXChild, JSXElement, LogicalOperator, Statement, VariableDeclaration,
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
        scopes: Vec::new(),
        found: HashMap::new(),
    };
    nested.visit_program(program);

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

/// A component declared inside a function or block (not at the top level, which the module
/// summary already indexes), with the block it is visible in and its `@systomic-children`.
#[derive(Debug, Clone)]
struct NestedDecl {
    scope_start: u32,
    scope_end: u32,
    /// `None` when the declaration has no `@systomic-children`: it still shadows outer ones.
    values: Option<Vec<String>>,
}

/// Components declared inside functions and blocks, scoped lexically so two functions can
/// each declare their own `MenuList` with a different (or no) contract.
struct NestedAnnotations<'s, 'c> {
    source: &'s str,
    comments: &'c [oxc_ast::Comment],
    /// Spans of the enclosing blocks / function bodies, innermost last.
    scopes: Vec<(u32, u32)>,
    found: HashMap<String, Vec<NestedDecl>>,
}

impl NestedAnnotations<'_, '_> {
    fn record(&mut self, name: &str, offset: u32) {
        if !is_component_name(name) {
            return;
        }
        // Top-level declarations are resolved through the module summary.
        let Some(&(scope_start, scope_end)) = self.scopes.last() else {
            return;
        };
        let values = comment_above(self.source, self.comments, offset)
            .map(|comment| split_values(comment_tag_values(comment, CHILDREN_TAG)))
            .filter(|v| !v.is_empty());
        self.found.entry(name.to_string()).or_default().push(NestedDecl {
            scope_start,
            scope_end,
            values,
        });
    }
}

/// The innermost nested declaration of a name visible at `offset`.
fn innermost(decls: &[NestedDecl], offset: u32) -> Option<&NestedDecl> {
    decls
        .iter()
        .filter(|d| d.scope_start <= offset && offset < d.scope_end)
        .max_by_key(|d| d.scope_start)
}

impl<'a> Visit<'a> for NestedAnnotations<'_, '_> {
    fn visit_function(&mut self, func: &Function<'a>, flags: oxc_semantic::ScopeFlags) {
        if func.is_declaration() {
            if let Some(id) = &func.id {
                self.record(id.name.as_str(), func.span.start);
            }
        }
        walk::walk_function(self, func, flags);
    }

    fn visit_function_body(&mut self, body: &FunctionBody<'a>) {
        self.scopes.push((body.span.start, body.span.end));
        walk::walk_function_body(self, body);
        self.scopes.pop();
    }

    fn visit_block_statement(&mut self, block: &BlockStatement<'a>) {
        self.scopes.push((block.span.start, block.span.end));
        walk::walk_block_statement(self, block);
        self.scopes.pop();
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
    nested: HashMap<String, Vec<NestedDecl>>,
    /// (container tag, scope of the nested declaration it resolves to) -> allowed direct children.
    cache: HashMap<(String, u32), Option<Vec<String>>>,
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
    fn allowed_for(&mut self, tag: &str, offset: u32) -> Option<Vec<String>> {
        // A component declared in an enclosing function or block shadows top-level and imported ones.
        let local = if tag.contains('.') {
            None
        } else {
            self.nested.get(tag).and_then(|decls| innermost(decls, offset))
        };
        let key = (tag.to_string(), local.map_or(u32::MAX, |d| d.scope_start));
        if let Some(cached) = self.cache.get(&key) {
            return cached.clone();
        }
        let local_values = local.map(|d| d.values.clone());
        let summary = self.ctx.module_summary();
        let names = tag_names(summary, tag);

        // The config wins over annotations.
        let mut result = names
            .iter()
            .find_map(|n| self.option_children.get(n))
            .map(|v| split_values(v.iter().cloned()));

        if let (None, Some(values)) = (&result, local_values) {
            result = values;
        } else if result.is_none() && is_component_name(tag) {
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
            result = from_decl;
        }

        let result = result.filter(|v| !v.is_empty());
        self.cache.insert(key, result.clone());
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
            // `a && <X />` renders `a` only when it is falsy, never as an element.
            if l.operator != LogicalOperator::And {
                collect_expr(&l.left, out);
            }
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
            if arrow.expression {
                // `(x) => <X />`: the body is a single expression statement.
                if let Some(Statement::ExpressionStatement(e)) = arrow.body.statements.first() {
                    collect_expr(&e.expression, out);
                }
            } else {
                collect_statements(&arrow.body.statements, out);
            }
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
    // Only returned values are rendered; expression statements are discarded.
    match stmt {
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
        Statement::SwitchStatement(sw) => {
            for case in &sw.cases {
                collect_statements(&case.consequent, out);
            }
        }
        Statement::TryStatement(t) => {
            collect_statements(&t.block.body, out);
            if let Some(handler) = &t.handler {
                collect_statements(&handler.body.body, out);
            }
            if let Some(finalizer) = &t.finalizer {
                collect_statements(&finalizer.body, out);
            }
        }
        Statement::LabeledStatement(l) => collect_statement(&l.body, out),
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
            if let Some(allowed) = self.allowed_for(&tag, el.span.start) {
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
