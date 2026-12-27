use std::collections::{HashMap, HashSet};

use oxc_ast::ast::{
    Expression, JSXAttributeItem, JSXAttributeName, JSXAttributeValue, JSXElement,
    JSXOpeningElement, ObjectPropertyKind,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;

use crate::JsRuleContext;
use crate::classes::{
    collect_from_jsx_attribute, collect_imported_class_strings, split_classes,
};
use crate::diagnostic::Diagnostic;
use crate::helpers::annotations::{
    ChildPolicies, Policy, allows_all, describe_policy, forbids_prop, parse_child_policies,
    parse_policy, policy_matches_class, policy_matches_literal, policy_matches_style,
};
use crate::helpers::jsx::{expr_static_string, jsx_name, unwrap_parens};
use crate::helpers::styles::{property_key, to_camel_case};

pub const RULE_NAME: &str = "component-overrides";

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains('<') {
        return;
    }

    let program = ctx.program;
    let mut visitor = Visitor {
        ctx,
        policy_cache: HashMap::new(),
        child_policy_cache: HashMap::new(),
        parents: Vec::new(),
    };
    visitor.visit_program(program);
}

struct Visitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    policy_cache: HashMap<String, Option<Policy>>,
    child_policy_cache: HashMap<String, Option<ChildPolicies>>,
    /// Enclosing components with `@systomic-child-allow` / `@systomic-child-disallow`, outermost first.
    parents: Vec<(String, ChildPolicies)>,
}

impl<'a, 'b, 'c> Visitor<'a, 'b, 'c> {
    fn policy_for(&mut self, tag: &str) -> Option<Policy> {
        if let Some(cached) = self.policy_cache.get(tag) {
            return cached.clone();
        }
        let root_ident = tag.split('.').next().unwrap_or(tag);
        let current = self.ctx.module_summary();
        let found = self
            .ctx
            .project
            .resolve_declaration(current, root_ident)
            .and_then(|(_, decl)| {
                let comment = decl.comment.as_deref()?;
                if !comment.contains("@systomic-allow") && !comment.contains("@systomic-disallow") {
                    return None;
                }
                let policy = parse_policy(comment);
                if policy.is_empty() { None } else { Some(policy) }
            });
        self.policy_cache.insert(tag.to_string(), found.clone());
        found
    }

    fn child_policies_for(&mut self, tag: &str) -> Option<ChildPolicies> {
        if let Some(cached) = self.child_policy_cache.get(tag) {
            return cached.clone();
        }
        // Only plain names: `<Dialog.Footer>` must not pick up the annotations of `Dialog`.
        if tag.contains('.') {
            return None;
        }
        let current = self.ctx.module_summary();
        let found = self
            .ctx
            .project
            .resolve_declaration(current, tag)
            .and_then(|(_, decl)| {
                let comment = decl.comment.as_deref()?;
                if !comment.contains("@systomic-child-") {
                    return None;
                }
                let policies = parse_child_policies(comment);
                if policies.is_empty() { None } else { Some(policies) }
            });
        self.child_policy_cache.insert(tag.to_string(), found.clone());
        found
    }

    /// Names a child element can be listed under in a parent's annotation: the name written at the
    /// call site, the name it was imported as (`import { Button as Btn }` -> `Button`), and the member
    /// name for namespace imports (`<UI.Button>` -> `Button`).
    fn child_names(&self, tag: &str) -> Vec<String> {
        let mut names = vec![tag.to_string()];
        let summary = self.ctx.module_summary();
        let (root, rest) = match tag.split_once('.') {
            Some((r, rest)) => (r, Some(rest)),
            None => (tag, None),
        };
        if let Some(imp) = summary.imports.get(root) {
            if imp.is_namespace {
                if let Some(rest) = rest {
                    names.push(rest.to_string());
                }
            } else if imp.imported != "default" {
                names.push(match rest {
                    Some(rest) => format!("{}.{rest}", imp.imported),
                    None => imp.imported.clone(),
                });
            }
        }
        names
    }

    fn report(&mut self, span: oxc_span::Span, message: String) {
        let lc = self.ctx.line_col(span.start as usize);
        self.ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: self.ctx.severity,
            file: self.ctx.file.to_path_buf(),
            line: lc.line,
            column: lc.column,
            start: span.start as usize,
            end: span.end as usize,
            message,
            fix: None,
        });
    }
}

fn static_prop_value(value: &Option<JSXAttributeValue<'_>>) -> Option<String> {
    match value {
        None => Some("true".to_string()),
        Some(JSXAttributeValue::StringLiteral(s)) => Some(s.value.to_string()),
        Some(JSXAttributeValue::ExpressionContainer(c)) => {
            let expr = c.expression.as_expression()?;
            match unwrap_parens(expr) {
                Expression::StringLiteral(s) => Some(s.value.to_string()),
                Expression::NumericLiteral(n) => {
                    if n.value.fract() == 0.0 {
                        Some(format!("{}", n.value as i64))
                    } else {
                        Some(format!("{}", n.value))
                    }
                }
                Expression::BooleanLiteral(b) => {
                    Some(if b.value { "true" } else { "false" }.to_string())
                }
                Expression::TemplateLiteral(_) => expr_static_string(expr),
                _ => None,
            }
        }
        _ => None,
    }
}

impl<'a, 'b, 'c> Visitor<'a, 'b, 'c> {
    /// Check the attributes of `opening` against `policy`. `subject` names what is checked in messages:
    /// "`<Button>`" for the component's own policy, "`<Button>` inside `<DialogFooter>`" for a parent's.
    fn check_attributes(&mut self, opening: &JSXOpeningElement<'a>, policy: &Policy, subject: &str) {
                for item in &opening.attributes {
            if let JSXAttributeItem::SpreadAttribute(spread) = item {
                if self.ctx.styles().is_stylex_props_expr(&spread.argument) {
                    let Some(rule) = policy.get("style") else {
                        continue;
                    };
                    if allows_all(rule) {
                        continue;
                    }
                    if forbids_prop(rule) {
                        self.report(
                            spread.span(),
                            format!("{subject} does not allow the `style` prop."),
                        );
                        continue;
                    }
                    let mut objs = Vec::new();
                    self.ctx.styles().objects_of(&spread.argument, &mut objs);
                    let desc = describe_policy(rule);
                    let mut reported_props = HashSet::new();
                    for obj in objs {
                        for prop in &obj.properties {
                            let ObjectPropertyKind::ObjectProperty(p) = prop else {
                                continue;
                            };
                            let Some(raw_key) = property_key(p) else {
                                continue;
                            };
                            let camel = to_camel_case(&raw_key);
                            if !policy_matches_style(rule, &camel)
                                && reported_props.insert(camel.clone())
                            {
                                self.report(
                                    p.span(),
                                    format!(
                                        "{subject} only allows {desc} in `style` — `{camel}` is not allowed."
                                    ),
                                );
                            }
                        }
                    }
                }
                continue;
            }
            let JSXAttributeItem::Attribute(attr) = item else {
                continue;
            };
            let JSXAttributeName::Identifier(id) = &attr.name else {
                continue;
            };
            let prop_name = id.name.as_str();
            let Some(rule) = policy.get(prop_name) else {
                continue;
            };
            if allows_all(rule) {
                continue;
            }
            if forbids_prop(rule) {
                self.report(
                    attr.span(),
                    format!("{subject} does not allow the `{prop_name}` prop."),
                );
                continue;
            }

            // 1. Class attribute (`className`, `class`, ...)
            if self
                .ctx
                .styling
                .class_attributes
                .iter()
                .any(|a| a == prop_name)
            {
                let mut lits = Vec::new();
                collect_from_jsx_attribute(
                    self.ctx.source,
                    attr,
                    &self.ctx.styling.class_helpers,
                    Some(self.ctx.consts()),
                    &mut lits,
                );
                let mut imported_lits = Vec::new();
                collect_imported_class_strings(
                    attr,
                    &self.ctx.styling.class_helpers,
                    self.ctx.module_summary(),
                    self.ctx.project,
                    &mut imported_lits,
                );
                let desc = describe_policy(rule);
                let css_matches = if self.ctx.stylesheets().is_empty() {
                    None
                } else {
                    Some(self.ctx.stylesheets().lookup_for_class_attr(
                        self.ctx.source,
                        attr,
                        &self.ctx.styling.class_helpers,
                        Some(self.ctx.consts()),
                        self.ctx.project,
                    ))
                };
                let matched_css_classes: HashSet<&str> = css_matches
                    .as_ref()
                    .map(|m| m.rules.iter().map(|r| r.class_name.as_str()).collect())
                    .unwrap_or_default();

                for lit in &lits {
                    for tok in split_classes(&lit.value) {
                        if matched_css_classes.contains(tok.utility) {
                            continue;
                        }
                        if !policy_matches_class(rule, tok.utility) {
                            let (start, end) = lit.token_span(&tok);
                            self.report(
                                oxc_span::Span::new(start as u32, end as u32),
                                format!(
                                    "{subject} only allows {desc} in `{prop_name}` — `{}` is not allowed.",
                                    tok.raw
                                ),
                            );
                        }
                    }
                }
                for (start, end, val) in &imported_lits {
                    for tok in split_classes(val) {
                        if !policy_matches_class(rule, tok.utility) {
                            self.report(
                                oxc_span::Span::new(*start as u32, *end as u32),
                                format!(
                                    "{subject} only allows {desc} in `{prop_name}` — `{}` is not allowed.",
                                    tok.raw
                                ),
                            );
                        }
                    }
                }
                if let Some(m) = css_matches {
                    let mut reported_css: HashSet<String> = HashSet::new();
                    for css_rule in &m.rules {
                        for decl in &css_rule.decls {
                            let camel = to_camel_case(&decl.prop);
                            if !policy_matches_style(rule, &camel) {
                                let found =
                                    format!(".{} {{ {} }}", css_rule.class_name, decl.prop);
                                if reported_css.insert(found.clone()) {
                                    self.report(
                                        attr.span(),
                                        format!(
                                            "{subject} only allows {desc} in `{prop_name}` — `{found}` is not allowed."
                                        ),
                                    );
                                }
                            }
                        }
                        for apply in &css_rule.applies {
                            for tok in split_classes(&apply.params) {
                                if !policy_matches_class(rule, tok.utility) {
                                    let found = format!(
                                        ".{} {{ @apply {} }}",
                                        css_rule.class_name, tok.raw
                                    );
                                    if reported_css.insert(found.clone()) {
                                        self.report(
                                            attr.span(),
                                            format!(
                                                "{subject} only allows {desc} in `{prop_name}` — `{found}` is not allowed."
                                            ),
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
                continue;
            }

            // 2. Style attribute (`style`, `xstyle`, ...)
            if self
                .ctx
                .styling
                .style_attributes
                .iter()
                .any(|a| a == prop_name)
            {
                let objs = self
                    .ctx
                    .styles()
                    .objects_of_element(opening, &[prop_name.to_string()]);
                let desc = describe_policy(rule);
                let mut reported_props = HashSet::new();
                for obj in objs {
                    for prop in &obj.properties {
                        let ObjectPropertyKind::ObjectProperty(p) = prop else {
                            continue;
                        };
                        let Some(raw_key) = property_key(p) else {
                            continue;
                        };
                        let camel = to_camel_case(&raw_key);
                        if !policy_matches_style(rule, &camel)
                            && reported_props.insert(camel.clone())
                        {
                            self.report(
                                p.span(),
                                format!(
                                    "{subject} only allows {desc} in `{prop_name}` — `{camel}` is not allowed."
                                ),
                            );
                        }
                    }
                }
                continue;
            }

            // 3. Literal prop value (`tone="danger"`, etc.)
            if let Some(val) = static_prop_value(&attr.value) {
                if !policy_matches_literal(rule, &val) {
                    let desc = describe_policy(rule);
                    self.report(
                        attr.span(),
                        format!(
                            "{subject} only allows {desc} for `{prop_name}` — `{val}` is not allowed."
                        ),
                    );
                }
            }
        }
    }
}

impl<'a, 'b, 'c> Visit<'a> for Visitor<'a, 'b, 'c> {
    fn visit_jsx_element(&mut self, el: &JSXElement<'a>) {
        let tag = jsx_name(&el.opening_element.name);
        let is_component = tag.starts_with(|c: char| c.is_ascii_uppercase());

        if is_component {
            if let Some(policy) = self.policy_for(&tag) {
                self.check_attributes(&el.opening_element, &policy, &format!("`<{tag}>`"));
            }
            if !self.parents.is_empty() {
                let names = self.child_names(&tag);
                let mut applicable: Vec<(String, Policy)> = Vec::new();
                for (parent, policies) in &self.parents {
                    for name in &names {
                        if let Some(policy) = policies.get(name) {
                            applicable.push((parent.clone(), policy.clone()));
                            break;
                        }
                    }
                }
                for (parent, policy) in applicable {
                    self.check_attributes(
                        &el.opening_element,
                        &policy,
                        &format!("`<{tag}>` inside `<{parent}>`"),
                    );
                }
            }
        }

        let pushed = if is_component {
            match self.child_policies_for(&tag) {
                Some(policies) => {
                    self.parents.push((tag.clone(), policies));
                    true
                }
                None => false,
            }
        } else {
            false
        };
        walk::walk_jsx_element(self, el);
        if pushed {
            self.parents.pop();
        }
    }
}
