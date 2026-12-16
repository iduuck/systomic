use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use oxc_ast::ast::{
    Expression, JSXAttributeItem, JSXAttributeValue, JSXChild, JSXElement,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use serde::Deserialize;

use crate::JsRuleContext;
use crate::diagnostic::Diagnostic;
use crate::helpers::annotations::comment_tag_values;
use crate::helpers::jsx::{attribute, jsx_name, unwrap_parens};
use crate::helpers::project_index::ModuleSummary;

pub const RULE_NAME: &str = "require-parts";
const PARTS_TAG: &str = "@systomic-parts";
const MAX_COMPONENT_DEPTH: usize = 4;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Options {
    parts: HashMap<String, Vec<String>>,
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
    let mut visitor = Visitor {
        ctx,
        option_parts: opts.parts,
        cache: HashMap::new(),
    };
    visitor.visit_program(program);
}

struct Visitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    option_parts: HashMap<String, Vec<String>>,
    cache: HashMap<String, Option<Vec<String>>>,
}

impl<'a, 'b, 'c> Visitor<'a, 'b, 'c> {
    fn required_parts_for(&mut self, tag: &str) -> Option<Vec<String>> {
        if let Some(cached) = self.cache.get(tag) {
            return cached.clone();
        }
        let mut parts = Vec::new();
        if let Some(opt) = self.option_parts.get(tag) {
            parts.extend(opt.iter().cloned());
        }
        if parts.is_empty() {
            let root_ident = tag.split('.').next().unwrap_or(tag);
            let current_summary = self.ctx.module_summary();
            if let Some((_, decl)) = self.ctx.project.resolve_declaration(current_summary, root_ident)
            {
                if let Some(comment) = &decl.comment {
                    if comment.contains(PARTS_TAG) {
                        parts.extend(comment_tag_values(comment, PARTS_TAG));
                    }
                }
            }
        }
        let result = if parts.is_empty() { None } else { Some(parts) };
        self.cache.insert(tag.to_string(), result.clone());
        result
    }

    fn expand_rendered_tags(&self, direct_tags: &HashSet<String>) -> HashSet<String> {
        let mut all = direct_tags.clone();
        let current = self.ctx.module_summary();
        let mut queue: Vec<(Arc<ModuleSummary>, String, usize)> = direct_tags
            .iter()
            .filter(|t| t.starts_with(|c: char| c.is_ascii_uppercase()))
            .map(|t| (Arc::clone(current), t.clone(), 0))
            .collect();
        let mut visited: HashSet<String> = HashSet::new();

        while let Some((summary, tag, depth)) = queue.pop() {
            if depth >= MAX_COMPONENT_DEPTH {
                continue;
            }
            let root_ident = tag.split('.').next().unwrap_or(&tag);
            if !visited.insert(format!("{}:{root_ident}", summary.file.display())) {
                continue;
            }
            if let Some((file, decl)) = self.ctx.project.resolve_declaration(&summary, root_ident) {
                let next_mod = self.ctx.project.load_module(&file);
                for rendered in &decl.rendered_tags {
                    all.insert(rendered.clone());
                    if rendered.starts_with(|c: char| c.is_ascii_uppercase()) {
                        if let Some(ref m) = next_mod {
                            queue.push((Arc::clone(m), rendered.clone(), depth + 1));
                        }
                    }
                }
            }
        }
        all
    }
}

fn collect_descendant_info(el: &JSXElement<'_>, tags: &mut HashSet<String>, has_opaque: &mut bool) {
    // Check JSX props on the element itself (e.g. `<Dialog trigger={<DialogTrigger />} />`)
    for attr in &el.opening_element.attributes {
        match attr {
            JSXAttributeItem::SpreadAttribute(_) => {
                if el.children.is_empty() {
                    *has_opaque = true;
                }
            }
            JSXAttributeItem::Attribute(a) => {
                if let Some(JSXAttributeValue::ExpressionContainer(c)) = &a.value {
                    if let Some(expr) = c.expression.as_expression() {
                        collect_expr_tags(expr, tags, has_opaque);
                    }
                }
            }
        }
    }
    for child in &el.children {
        collect_child_info(child, tags, has_opaque);
    }
}

fn collect_child_info(child: &JSXChild<'_>, tags: &mut HashSet<String>, has_opaque: &mut bool) {
    match child {
        JSXChild::Element(el) => {
            tags.insert(jsx_name(&el.opening_element.name));
            collect_descendant_info(el, tags, has_opaque);
        }
        JSXChild::Fragment(frag) => {
            for c in &frag.children {
                collect_child_info(c, tags, has_opaque);
            }
        }
        JSXChild::ExpressionContainer(c) => {
            if let Some(expr) = c.expression.as_expression() {
                collect_expr_tags(expr, tags, has_opaque);
            }
        }
        _ => {}
    }
}

fn collect_expr_tags(expr: &Expression<'_>, tags: &mut HashSet<String>, has_opaque: &mut bool) {
    match unwrap_parens(expr) {
        Expression::JSXElement(el) => {
            tags.insert(jsx_name(&el.opening_element.name));
            collect_descendant_info(el, tags, has_opaque);
        }
        Expression::JSXFragment(frag) => {
            for c in &frag.children {
                collect_child_info(c, tags, has_opaque);
            }
        }
        Expression::ConditionalExpression(c) => {
            collect_expr_tags(&c.consequent, tags, has_opaque);
            collect_expr_tags(&c.alternate, tags, has_opaque);
        }
        Expression::LogicalExpression(l) => {
            collect_expr_tags(&l.left, tags, has_opaque);
            collect_expr_tags(&l.right, tags, has_opaque);
        }
        Expression::ArrayExpression(arr) => {
            for elem in &arr.elements {
                if let Some(e) = elem.as_expression() {
                    collect_expr_tags(e, tags, has_opaque);
                }
            }
        }
        Expression::CallExpression(call) => {
            // Look into `.map((x) => <...>)` callbacks; other opaque calls like `renderItems()` mark opaque
            let mut walked_callback = false;
            for arg in &call.arguments {
                if let Some(e) = arg.as_expression() {
                    match unwrap_parens(e) {
                        Expression::ArrowFunctionExpression(a) => {
                            walked_callback = true;
                            for stmt in &a.body.statements {
                                match stmt {
                                    oxc_ast::ast::Statement::ReturnStatement(r) => {
                                        if let Some(arg) = &r.argument {
                                            collect_expr_tags(arg, tags, has_opaque);
                                        }
                                    }
                                    oxc_ast::ast::Statement::ExpressionStatement(es) => {
                                        collect_expr_tags(&es.expression, tags, has_opaque);
                                    }
                                    _ => {}
                                }
                            }
                        }
                        Expression::FunctionExpression(f) => {
                            walked_callback = true;
                            if let Some(body) = &f.body {
                                for stmt in &body.statements {
                                    if let oxc_ast::ast::Statement::ReturnStatement(r) = stmt {
                                        if let Some(arg) = &r.argument {
                                            collect_expr_tags(arg, tags, has_opaque);
                                        }
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            if !walked_callback {
                *has_opaque = true;
            }
        }
        Expression::Identifier(id) => {
            // `{children}` or arbitrary JSX variable passed as child -> opaque
            let name = id.name.as_str();
            if name == "children" || !matches!(name, "undefined" | "null") {
                *has_opaque = true;
            }
        }
        Expression::StaticMemberExpression(m) => {
            if m.property.name.as_str() == "children" {
                *has_opaque = true;
            }
        }
        _ => {}
    }
}

fn tag_matches(actual: &str, expected: &str) -> bool {
    actual == expected || actual.replace('.', "") == expected.replace('.', "")
}

impl<'a, 'b, 'c> Visit<'a> for Visitor<'a, 'b, 'c> {
    fn visit_jsx_element(&mut self, el: &JSXElement<'a>) {
        let tag = jsx_name(&el.opening_element.name);

        if tag.starts_with(|c: char| c.is_ascii_uppercase()) {
            if let Some(required) = self.required_parts_for(&tag) {
                let mut direct_tags = HashSet::new();
                let mut has_opaque = false;
                collect_descendant_info(el, &mut direct_tags, &mut has_opaque);

                if !has_opaque {
                    let all_tags = self.expand_rendered_tags(&direct_tags);
                    let mut missing: Vec<String> = Vec::new();
                    for group in &required {
                        let alts: Vec<&str> = group
                            .split('|')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .collect();
                        if alts.is_empty() {
                            continue;
                        }
                        let satisfied = alts.iter().any(|alt| {
                            if alt.starts_with(|c: char| c.is_ascii_lowercase()) {
                                attribute(&el.opening_element, alt).is_some()
                            } else {
                                all_tags.iter().any(|t| tag_matches(t, alt))
                            }
                        });
                        if !satisfied {
                            missing.push(
                                alts.iter()
                                    .map(|a| {
                                        if a.starts_with(|c: char| c.is_ascii_lowercase()) {
                                            format!("`{a}`")
                                        } else {
                                            format!("`<{a}>`")
                                        }
                                    })
                                    .collect::<Vec<_>>()
                                    .join(" or "),
                            );
                        }
                    }

                    if !missing.is_empty() {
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
                                "`<{tag}>` is missing required part(s): {}.",
                                missing.join(", ")
                            ),
                            fix: None,
                        });
                    }
                }
            }
        }

        walk::walk_jsx_element(self, el);
    }
}
