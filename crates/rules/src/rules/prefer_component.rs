use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use oxc_ast::ast::{JSXAttribute, JSXAttributeValue, JSXElement};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use serde::Deserialize;

use crate::JsRuleContext;
use crate::diagnostic::Diagnostic;
use crate::helpers::annotations::ReplaceException;
use crate::helpers::jsx::{attribute, expr_static_string, file_matches_ignore, jsx_name};
use crate::helpers::project_index::Replacement;

pub const RULE_NAME: &str = "prefer-component";

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Options {
    replace: HashMap<String, String>,
    sources: Option<Vec<String>>,
    ignore: Option<Vec<String>>,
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

    if file_matches_ignore(ctx.rel_path, opts.ignore.as_deref()) {
        return;
    }

    let pkg_root = ctx.project.package_root(ctx.file);
    let scanned = ctx
        .project
        .scan_replacements(&pkg_root, opts.sources.as_deref());

    if scanned.replacements.is_empty() && opts.replace.is_empty() {
        return;
    }

    // Skip canonicalize unless this file might be a declaring file.
    let is_declaring_file = !scanned.declaring_files.is_empty() && {
        let canonical_file = fs::canonicalize(ctx.file).unwrap_or_else(|_| ctx.file.to_path_buf());
        scanned.declaring_files.contains(&canonical_file)
    };
    let canonical_file = if is_declaring_file {
        Some(fs::canonicalize(ctx.file).unwrap_or_else(|_| ctx.file.to_path_buf()))
    } else {
        None
    };

    // Fast path: when no custom `replace` option is set, borrow `scanned.by_tag` directly without cloning!
    let merged_owned: Option<HashMap<String, Vec<Replacement>>> = if opts.replace.is_empty() {
        None
    } else {
        let mut map = scanned.by_tag.clone();
        for (tag, component) in opts.replace {
            map.entry(tag.clone()).or_default().push(Replacement {
                tag,
                component,
                except: Vec::new(),
                file: None,
            });
        }
        Some(map)
    };
    let by_tag = merged_owned.as_ref().unwrap_or(&scanned.by_tag);

    if by_tag.is_empty() {
        return;
    }

    let program = ctx.program;
    let mut visitor = Visitor {
        ctx,
        by_tag,
        canonical_file,
        in_attr_depth: 0,
        parent_as_child_stack: Vec::new(),
    };
    visitor.visit_program(program);
}

fn attr_matches_exception(el: &JSXElement<'_>, ex: &ReplaceException) -> bool {
    let Some(attr) = attribute(&el.opening_element, &ex.prop) else {
        return false;
    };
    let val = match &attr.value {
        None => Some("true".to_string()),
        Some(JSXAttributeValue::StringLiteral(s)) => Some(s.value.to_string()),
        Some(JSXAttributeValue::ExpressionContainer(c)) => c
            .expression
            .as_expression()
            .and_then(expr_static_string),
        _ => None,
    };
    val.as_deref() == Some(ex.value.as_str())
}

struct Visitor<'a, 'b, 'c, 'd> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    by_tag: &'d HashMap<String, Vec<Replacement>>,
    canonical_file: Option<PathBuf>,
    in_attr_depth: usize,
    parent_as_child_stack: Vec<bool>,
}

impl<'a, 'b, 'c, 'd> Visit<'a> for Visitor<'a, 'b, 'c, 'd> {
    fn visit_jsx_attribute(&mut self, attr: &JSXAttribute<'a>) {
        self.in_attr_depth += 1;
        walk::walk_jsx_attribute(self, attr);
        self.in_attr_depth -= 1;
    }

    fn visit_jsx_element(&mut self, el: &JSXElement<'a>) {
        let tag = jsx_name(&el.opening_element.name);
        let is_composed = self.in_attr_depth > 0
            || self.parent_as_child_stack.last().copied().unwrap_or(false);

        if !is_composed && tag.starts_with(|c: char| c.is_ascii_lowercase()) {
            if let Some(replacements) = self.by_tag.get(&tag) {
                // Skip if this file declares a replacement for this tag
                let declared_here = self.canonical_file.as_ref().is_some_and(|cf| {
                    replacements
                        .iter()
                        .any(|r| r.file.as_ref().is_some_and(|f| f == cf))
                });
                if !declared_here {
                    // Find first replacement whose exceptions don't exempt this element
                    let active: Vec<&Replacement> = replacements
                        .iter()
                        .filter(|r| !r.except.iter().any(|ex| attr_matches_exception(el, ex)))
                        .collect();
                    if !active.is_empty() {
                        let names: Vec<&str> =
                            active.iter().map(|r| r.component.as_str()).collect();
                        let suggestion = names
                            .iter()
                            .map(|n| format!("`<{n}>`"))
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
                            message: format!("Use {suggestion} instead of raw `<{tag}>`."),
                            fix: None,
                        });
                    }
                }
            }
        }

        let has_as_child = attribute(&el.opening_element, "asChild").is_some();
        self.parent_as_child_stack.push(has_as_child);
        walk::walk_jsx_element(self, el);
        self.parent_as_child_stack.pop();
    }
}
