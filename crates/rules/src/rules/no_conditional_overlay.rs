use oxc_ast::ast::{
    ArrowFunctionExpression, Expression, Function, JSXChild, JSXElement, LogicalOperator,
    Statement,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::{GetSpan, Span};

use crate::JsRuleContext;
use crate::diagnostic::Diagnostic;
use crate::helpers::jsx::{jsx_name, unwrap_parens};
use crate::helpers::overlays::OverlayClassifier;

pub const RULE_NAME: &str = "no-conditional-overlay";

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    // Fast path: requires JSX
    if !ctx.source.contains('<') {
        return;
    }

    let program = ctx.program;
    let classifier = OverlayClassifier::new(program, ctx.overlays, ctx.options);
    let mut visitor = Visitor { ctx, classifier };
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

struct Visitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    classifier: OverlayClassifier,
}

impl<'a, 'b, 'c> Visitor<'a, 'b, 'c> {
    fn overlay_root_in_expr<'e>(&self, expr: &'e Expression<'a>) -> Option<&'e JSXElement<'a>> {
        let current_summary = self.ctx.module_summary();
        match unwrap_parens(expr) {
            Expression::JSXElement(el) => {
                if self.classifier.is_overlay_element(
                    &el.opening_element,
                    current_summary,
                    self.ctx.project,
                ) && !OverlayClassifier::has_self_trigger(el)
                {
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
                        ) && !OverlayClassifier::has_self_trigger(el)
                        {
                            return Some(el.as_ref());
                        }
                    }
                }
                None
            }
            _ => None,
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
        // Pattern: `if (!open) return null; return <Dialog ... />;`
        let mut guard_span: Option<Span> = None;
        for stmt in stmts {
            match stmt {
                Statement::IfStatement(if_stmt) => {
                    let returns_null = match &if_stmt.consequent {
                        Statement::ReturnStatement(r) => {
                            r.argument.as_ref().is_none_or(|a| is_empty_branch(a))
                        }
                        Statement::BlockStatement(b) => b.body.iter().any(|s| match s {
                            Statement::ReturnStatement(r) => {
                                r.argument.as_ref().is_none_or(|a| is_empty_branch(a))
                            }
                            _ => false,
                        }),
                        _ => false,
                    };
                    if returns_null {
                        guard_span = Some(if_stmt.span);
                    }
                }
                Statement::ReturnStatement(ret) => {
                    if let (Some(gspan), Some(arg)) = (guard_span, &ret.argument) {
                        if let Some(el) = self.overlay_root_in_expr(arg) {
                            let tag = jsx_name(&el.opening_element.name);
                            self.report(gspan, &tag);
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

impl<'a, 'b, 'c> Visit<'a> for Visitor<'a, 'b, 'c> {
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

    fn visit_jsx_expression_container(
        &mut self,
        container: &oxc_ast::ast::JSXExpressionContainer<'a>,
    ) {
        if let Some(expr) = container.expression.as_expression() {
            match unwrap_parens(expr) {
                Expression::LogicalExpression(l) if l.operator == LogicalOperator::And => {
                    if let Some(el) = self.overlay_root_in_expr(&l.right) {
                        let tag = jsx_name(&el.opening_element.name);
                        self.report(expr.span(), &tag);
                    }
                }
                Expression::ConditionalExpression(c) => {
                    if is_empty_branch(&c.alternate) {
                        if let Some(el) = self.overlay_root_in_expr(&c.consequent) {
                            let tag = jsx_name(&el.opening_element.name);
                            self.report(expr.span(), &tag);
                        }
                    } else if is_empty_branch(&c.consequent) {
                        if let Some(el) = self.overlay_root_in_expr(&c.alternate) {
                            let tag = jsx_name(&el.opening_element.name);
                            self.report(expr.span(), &tag);
                        }
                    }
                }
                _ => {}
            }
        }
        walk::walk_jsx_expression_container(self, container);
    }
}
