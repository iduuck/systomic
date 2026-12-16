use std::collections::{HashMap, HashSet};

use oxc_ast::ast::{
    ArrowFunctionExpression, Expression, Function, JSXAttributeItem, JSXElement, Statement,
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

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Options {
    parents: HashMap<String, Vec<String>>,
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
        option_parents: opts.parents,
        ancestor_tags: Vec::new(),
        component_root_spans: HashSet::new(),
        cache: HashMap::new(),
    };

    visitor.visit_program(program);
}

fn collect_root_jsx_spans(stmts: &[Statement<'_>], out: &mut HashSet<u32>) {
    for stmt in stmts {
        match stmt {
            Statement::ReturnStatement(r) => {
                if let Some(arg) = &r.argument {
                    if let Expression::JSXElement(el) = unwrap_parens(arg) {
                        out.insert(el.span.start);
                    }
                }
            }
            Statement::ExpressionStatement(e) => {
                if let Expression::JSXElement(el) = unwrap_parens(&e.expression) {
                    out.insert(el.span.start);
                }
            }
            _ => {}
        }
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
    fn required_for(&mut self, tag: &str) -> Option<Vec<String>> {
        if let Some(cached) = self.cache.get(tag) {
            return cached.clone();
        }

        let mut reqs: Vec<String> = Vec::new();
        if let Some(opt) = self.option_parents.get(tag) {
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
        if self
            .ancestor_tags
            .iter()
            .any(|a| tag_matches(a, required_tag))
        {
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

impl<'a, 'b, 'c> Visit<'a> for Visitor<'a, 'b, 'c> {
    fn visit_function(&mut self, func: &Function<'a>, flags: oxc_semantic::ScopeFlags) {
        if let Some(body) = &func.body {
            collect_root_jsx_spans(&body.statements, &mut self.component_root_spans);
        }
        walk::walk_function(self, func, flags);
    }

    fn visit_arrow_function_expression(&mut self, arrow: &ArrowFunctionExpression<'a>) {
        collect_root_jsx_spans(&arrow.body.statements, &mut self.component_root_spans);
        walk::walk_arrow_function_expression(self, arrow);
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

                    for group in &reqs {
                        let alternatives: Vec<&str> = group
                            .split('|')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .collect();
                        if alternatives.is_empty() {
                            continue;
                        }
                        let satisfied = alternatives.iter().any(|alt| {
                            if is_prop_alternative(alt) {
                                attribute(&el.opening_element, alt).is_some() || has_spread
                            } else {
                                self.ancestor_satisfies(alt)
                            }
                        });
                        if !satisfied {
                            let expected = alternatives
                                .iter()
                                .map(|a| {
                                    if is_prop_alternative(a) {
                                        format!("`{a}`")
                                    } else {
                                        format!("`<{a}>`")
                                    }
                                })
                                .collect::<Vec<_>>()
                                .join(" or ");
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
                                message: format!("`<{tag}>` requires {expected}."),
                                fix: None,
                            });
                        }
                    }
                }
            }
        }

        self.ancestor_tags.push(tag);
        walk::walk_jsx_element(self, el);
        self.ancestor_tags.pop();
    }
}
