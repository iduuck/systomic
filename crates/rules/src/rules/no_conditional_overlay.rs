use std::sync::OnceLock;

use oxc_ast::ast::{
    ArrowFunctionExpression, Expression, Function, JSXChild, JSXElement, LogicalOperator,
    Statement,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::Span;
use regex::Regex;
use serde::Deserialize;

use crate::JsRuleContext;
use crate::diagnostic::Diagnostic;
use crate::helpers::jsx::{jsx_name, unwrap_parens};
use crate::helpers::overlays::{
    OpenPropState, OverlayClassifier, collect_condition_paths, paths_overlap,
};

pub const RULE_NAME: &str = "no-conditional-overlay";

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Options {
    open_state_pattern: Option<String>,
}

fn default_open_state_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(^is|^show|open|visible|shown|^selected|^active|^editing)").unwrap()
    })
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    // Fast path: requires JSX
    if !ctx.source.contains('<') {
        return;
    }

    let opts: Options = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        Options::default()
    };
    let custom_open_re = opts
        .open_state_pattern
        .as_deref()
        .and_then(|p| Regex::new(&format!("(?i){p}")).ok());

    let program = ctx.program;
    let classifier = OverlayClassifier::new(program, ctx.overlays, ctx.options);
    let mut visitor = Visitor {
        ctx,
        classifier,
        open_state_re: custom_open_re
            .as_ref()
            .unwrap_or_else(|| default_open_state_re()),
    };
    visitor.visit_program(program);
}

fn is_empty_branch(expr: &Expression<'_>) -> bool {
    match unwrap_parens(expr) {
        Expression::NullLiteral(_) => true,
        Expression::BooleanLiteral(b) => !b.value,
        Expression::Identifier(id) => id.name.as_str() == "undefined",
        Expression::JSXFragment(frag) => frag.children.iter().all(|c| match c {
            JSXChild::Text(t) => t.value.trim().is_empty(),
            _ => false,
        }),
        _ => false,
    }
}

fn returns_nothing(stmt: &Statement<'_>) -> bool {
    match stmt {
        Statement::BlockStatement(b) => b.body.len() == 1 && returns_nothing(&b.body[0]),
        Statement::ReturnStatement(r) => r.argument.as_ref().is_none_or(|a| is_empty_branch(a)),
        _ => false,
    }
}

fn collect_identifiers(expr: &Expression<'_>, out: &mut Vec<String>) {
    match unwrap_parens(expr) {
        Expression::Identifier(id) => out.push(id.name.to_string()),
        Expression::UnaryExpression(u) => collect_identifiers(&u.argument, out),
        Expression::LogicalExpression(l) => {
            collect_identifiers(&l.left, out);
            collect_identifiers(&l.right, out);
        }
        Expression::BinaryExpression(b) => {
            collect_identifiers(&b.left, out);
            collect_identifiers(&b.right, out);
        }
        Expression::StaticMemberExpression(m) => {
            collect_identifiers(&m.object, out);
            out.push(m.property.name.to_string());
        }
        Expression::ComputedMemberExpression(m) => {
            collect_identifiers(&m.object, out);
        }
        Expression::CallExpression(c) => {
            collect_identifiers(&c.callee, out);
        }
        _ => {}
    }
}

struct Visitor<'a, 'b, 'c, 'r> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    classifier: OverlayClassifier,
    open_state_re: &'r Regex,
}

impl<'a, 'b, 'c, 'r> Visitor<'a, 'b, 'c, 'r> {
    /// The overlay element a branch renders (matches `overlayIn` in `src/rules/no-conditional-overlay.ts`),
    /// before checking `is_self_triggered`.
    fn overlay_in_expr<'e>(&self, expr: &'e Expression<'a>) -> Option<&'e JSXElement<'a>> {
        let current_summary = self.ctx.module_summary();
        match unwrap_parens(expr) {
            Expression::JSXElement(el) => {
                if self.classifier.is_overlay_element(
                    &el.opening_element,
                    current_summary,
                    self.ctx.project,
                ) {
                    Some(el.as_ref())
                } else {
                    None
                }
            }
            Expression::JSXFragment(frag) => {
                for child in &frag.children {
                    if let JSXChild::Element(el) = child {
                        if self.classifier.is_overlay_element(
                            &el.opening_element,
                            current_summary,
                            self.ctx.project,
                        ) {
                            return Some(el.as_ref());
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn overlay_root_in_expr<'e>(&self, expr: &'e Expression<'a>) -> Option<&'e JSXElement<'a>> {
        let el = self.overlay_in_expr(expr)?;
        let current_summary = self.ctx.module_summary();
        if self
            .classifier
            .is_self_triggered(el, current_summary, self.ctx.project)
        {
            None
        } else {
            Some(el)
        }
    }

    /// Whether a conditional guard (`cond && <Overlay />` or `cond ? <Overlay /> : null`)
    /// actually controls the overlay's visibility instead of gating an already-controlled overlay.
    fn condition_controls_overlay(cond: &Expression<'a>, overlay: &JSXElement<'a>) -> bool {
        match OverlayClassifier::open_prop_state(&overlay.opening_element) {
            OpenPropState::AlwaysFalse => false,
            OpenPropState::Dynamic(open_paths) => {
                let mut cond_paths = Vec::new();
                collect_condition_paths(cond, &mut cond_paths);
                paths_overlap(&cond_paths, &open_paths)
            }
            OpenPropState::None | OpenPropState::AlwaysTrue => true,
        }
    }

    fn report(&mut self, span: Span, tag: &str) {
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
                "Don't conditionally mount `<{tag}>` — keep it mounted and control visibility with its `open` prop so exit animations and focus restoration can run."
            ),
            fix: None,
        });
    }

    fn check_early_return_body(&mut self, stmts: &[Statement<'a>]) {
        // Match JS `no-conditional-overlay`: check the last top-level `return` for an overlay,
        // and only flag an earlier `if (...) return null;` when its condition reads `openNames`
        // or an identifier matching `openStatePattern`.
        let Some((last_idx, last_ret)) = stmts
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, s)| match s {
                Statement::ReturnStatement(r) => Some((i, r)),
                _ => None,
            })
        else {
            return;
        };
        let Some(arg) = &last_ret.argument else {
            return;
        };
        let Some(overlay) = self.overlay_root_in_expr(arg) else {
            return;
        };

        let open_state = OverlayClassifier::open_prop_state(&overlay.opening_element);
        if matches!(open_state, OpenPropState::AlwaysFalse) {
            return;
        }
        let tag = jsx_name(&overlay.opening_element.name);

        for stmt in &stmts[..last_idx] {
            let Statement::IfStatement(if_stmt) = stmt else {
                continue;
            };
            if !returns_nothing(&if_stmt.consequent) {
                continue;
            }
            let should_report = match &open_state {
                OpenPropState::Dynamic(open_paths) => {
                    let mut test_paths = Vec::new();
                    collect_condition_paths(&if_stmt.test, &mut test_paths);
                    paths_overlap(&test_paths, open_paths)
                }
                OpenPropState::None | OpenPropState::AlwaysTrue => {
                    let mut test_names = Vec::new();
                    collect_identifiers(&if_stmt.test, &mut test_names);
                    test_names.iter().any(|n| self.open_state_re.is_match(n))
                }
                OpenPropState::AlwaysFalse => false,
            };
            if should_report {
                self.report(if_stmt.span, &tag);
            }
        }
    }
}

impl<'a, 'b, 'c, 'r> Visit<'a> for Visitor<'a, 'b, 'c, 'r> {
    fn visit_function(&mut self, func: &Function<'a>, flags: oxc_semantic::ScopeFlags) {
        if let Some(body) = &func.body {
            self.check_early_return_body(&body.statements);
        }
        walk::walk_function(self, func, flags);
    }

    fn visit_arrow_function_expression(&mut self, arrow: &ArrowFunctionExpression<'a>) {
        self.check_early_return_body(&arrow.body.statements);
        walk::walk_arrow_function_expression(self, arrow);
    }

    fn visit_logical_expression(&mut self, l: &oxc_ast::ast::LogicalExpression<'a>) {
        if l.operator == LogicalOperator::And {
            if let Some(el) = self.overlay_root_in_expr(&l.right) {
                if Self::condition_controls_overlay(&l.left, el) {
                    let tag = jsx_name(&el.opening_element.name);
                    self.report(l.span, &tag);
                    return;
                }
            }
        }
        walk::walk_logical_expression(self, l);
    }

    fn visit_conditional_expression(&mut self, c: &oxc_ast::ast::ConditionalExpression<'a>) {
        let cons = self.overlay_root_in_expr(&c.consequent);
        let alt = self.overlay_root_in_expr(&c.alternate);
        // `isMobile ? <Drawer /> : <Dialog />` picks an overlay rather than mounting conditionally.
        if cons.is_some() && alt.is_some() {
            // ok
        } else if let Some(el) = cons.or(alt) {
            if Self::condition_controls_overlay(&c.test, el) {
                let tag = jsx_name(&el.opening_element.name);
                self.report(c.span, &tag);
                return;
            }
        }
        walk::walk_conditional_expression(self, c);
    }
}
