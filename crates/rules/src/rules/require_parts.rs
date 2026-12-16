use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use oxc_ast::ast::{
    Expression, JSXAttribute, JSXAttributeItem, JSXAttributeValue, JSXChild, JSXElement,
    UnaryOperator,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use serde::Deserialize;

use crate::JsRuleContext;
use crate::classes::LocalConsts;
use crate::diagnostic::Diagnostic;
use crate::helpers::annotations::comment_tag_values;
use crate::helpers::jsx::{attribute, jsx_name, unwrap_parens};
use crate::helpers::project_index::ModuleSummary;

pub const RULE_NAME: &str = "require-parts";
const PARTS_TAG: &str = "@systomic-parts";
const MAX_COMPONENT_DEPTH: usize = 4;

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
    parts: HashMap<String, Vec<StringOrVec>>,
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

    let option_parts: HashMap<String, Vec<String>> = opts
        .parts
        .into_iter()
        .map(|(k, v)| (k, v.into_iter().map(StringOrVec::into_group).collect()))
        .collect();

    let program = ctx.program;
    let mut visitor = Visitor {
        ctx,
        option_parts,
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

fn is_primitive_expr(expr: &Expression<'_>) -> bool {
    matches!(
        unwrap_parens(expr),
        Expression::StringLiteral(_)
            | Expression::NumericLiteral(_)
            | Expression::BooleanLiteral(_)
            | Expression::TemplateLiteral(_)
            | Expression::NullLiteral(_)
    )
}

fn collect_non_nullish_props(el: &JSXElement<'_>, props: &mut HashSet<String>) {
    for attr_item in &el.opening_element.attributes {
        if let JSXAttributeItem::Attribute(attr) = attr_item {
            if !is_nullish_attr(attr) {
                if let oxc_ast::ast::JSXAttributeName::Identifier(id) = &attr.name {
                    props.insert(id.name.to_string());
                }
            }
        }
    }
}

fn collect_descendant_info<'a>(
    el: &JSXElement<'a>,
    consts: &LocalConsts<'a, 'a>,
    tags: &mut HashSet<String>,
    props: &mut HashSet<String>,
    has_opaque: &mut bool,
) {
    collect_non_nullish_props(el, props);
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
                        let mut dummy_opaque = false;
                        collect_expr_tags(expr, consts, tags, props, &mut dummy_opaque);
                    }
                }
            }
        }
    }
    for child in &el.children {
        collect_child_info(child, consts, tags, props, has_opaque);
    }
}

fn collect_child_info<'a>(
    child: &JSXChild<'a>,
    consts: &LocalConsts<'a, 'a>,
    tags: &mut HashSet<String>,
    props: &mut HashSet<String>,
    has_opaque: &mut bool,
) {
    match child {
        JSXChild::Element(el) => {
            tags.insert(jsx_name(&el.opening_element.name));
            collect_descendant_info(el, consts, tags, props, has_opaque);
        }
        JSXChild::Fragment(frag) => {
            for c in &frag.children {
                collect_child_info(c, consts, tags, props, has_opaque);
            }
        }
        JSXChild::ExpressionContainer(c) => {
            if let Some(expr) = c.expression.as_expression() {
                collect_expr_tags(expr, consts, tags, props, has_opaque);
            }
        }
        _ => {}
    }
}

fn collect_expr_tags<'a>(
    expr: &Expression<'a>,
    consts: &LocalConsts<'a, 'a>,
    tags: &mut HashSet<String>,
    props: &mut HashSet<String>,
    has_opaque: &mut bool,
) {
    match unwrap_parens(expr) {
        Expression::JSXElement(el) => {
            tags.insert(jsx_name(&el.opening_element.name));
            collect_descendant_info(el, consts, tags, props, has_opaque);
        }
        Expression::JSXFragment(frag) => {
            for c in &frag.children {
                collect_child_info(c, consts, tags, props, has_opaque);
            }
        }
        Expression::ConditionalExpression(c) => {
            collect_expr_tags(&c.consequent, consts, tags, props, has_opaque);
            collect_expr_tags(&c.alternate, consts, tags, props, has_opaque);
        }
        Expression::LogicalExpression(l) => {
            collect_expr_tags(&l.left, consts, tags, props, has_opaque);
            collect_expr_tags(&l.right, consts, tags, props, has_opaque);
        }
        Expression::ArrayExpression(arr) => {
            for elem in &arr.elements {
                if let Some(e) = elem.as_expression() {
                    collect_expr_tags(e, consts, tags, props, has_opaque);
                }
            }
        }
        Expression::CallExpression(call) => {
            // Also inspect callee (e.g. `[<DialogContent />].map((p) => p)`)
            if let Expression::StaticMemberExpression(m) = unwrap_parens(&call.callee) {
                let mut dummy = false;
                collect_expr_tags(&m.object, consts, tags, props, &mut dummy);
            }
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
                                            collect_expr_tags(arg, consts, tags, props, has_opaque);
                                        }
                                    }
                                    oxc_ast::ast::Statement::ExpressionStatement(es) => {
                                        collect_expr_tags(
                                            &es.expression,
                                            consts,
                                            tags,
                                            props,
                                            has_opaque,
                                        );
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
                                            collect_expr_tags(arg, consts, tags, props, has_opaque);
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
            let name = id.name.as_str();
            if matches!(name, "undefined" | "null") {
                return;
            }
            if let Some(init) = consts.get(name) {
                if is_primitive_expr(init) {
                    return;
                }
            }
            *has_opaque = true;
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
                let consts = self.ctx.consts();
                let mut direct_tags = HashSet::new();
                let mut present_props = HashSet::new();
                let mut has_opaque = false;
                collect_descendant_info(
                    el,
                    consts,
                    &mut direct_tags,
                    &mut present_props,
                    &mut has_opaque,
                );

                if !has_opaque {
                    let mut all_tags = self.expand_rendered_tags(&direct_tags);
                    let summary = self.ctx.module_summary();
                    let extra_unaliased: Vec<String> = all_tags
                        .iter()
                        .filter_map(|t| {
                            let mut parts = t.splitn(2, '.');
                            let root = parts.next()?;
                            let rest = parts.next();
                            let imp = summary.imports.get(root)?;
                            if imp.imported != "*" && imp.imported != "default" {
                                Some(match rest {
                                    Some(r) => format!("{}.{r}", imp.imported),
                                    None => imp.imported.clone(),
                                })
                            } else {
                                None
                            }
                        })
                        .collect();
                    all_tags.extend(extra_unaliased);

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
                        let has_component_alt = alts
                            .iter()
                            .any(|a| a.starts_with(|c: char| c.is_ascii_uppercase()));
                        let is_prop_alt = |alt: &str| -> bool {
                            has_component_alt && alt.starts_with(|c: char| c.is_ascii_lowercase())
                        };
                        let satisfied = alts.iter().any(|alt| {
                            if is_prop_alt(alt) {
                                attribute(&el.opening_element, alt)
                                    .is_some_and(|a| !is_nullish_attr(a))
                                    || present_props.contains(*alt)
                            } else {
                                all_tags.iter().any(|t| tag_matches(t, alt))
                            }
                        });
                        if !satisfied {
                            missing.push(
                                alts.iter()
                                    .map(|a| {
                                        if is_prop_alt(a) {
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
