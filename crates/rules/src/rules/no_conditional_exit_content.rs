use std::collections::{HashMap, HashSet};

use oxc_ast::ast::{
    ArrowFunctionExpression, BinaryOperator, BindingPatternKind, CallExpression, Expression,
    Function, JSXChild, JSXElement, LogicalOperator, Statement, UnaryOperator,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;

use crate::JsRuleContext;
use crate::diagnostic::Diagnostic;
use crate::helpers::jsx::unwrap_parens;
use crate::helpers::overlays::OverlayClassifier;

pub const RULE_NAME: &str = "no-conditional-exit-content";

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains('<') {
        return;
    }

    let program = ctx.program;
    let classifier = OverlayClassifier::new(program, ctx.overlays, ctx.options);
    let mut visitor = Visitor {
        ctx,
        classifier,
        fn_stack: Vec::new(),
        overlay_cleared_vars: Vec::new(),
    };
    visitor.visit_program(program);
}

#[derive(Debug, Default)]
struct FnStateInfo {
    /// `state_var` -> `setter_name` from `const [x, setX] = useState(...)`
    setter_for_state: HashMap<String, String>,
    /// `setter_name` -> `state_var`
    state_for_setter: HashMap<String, String>,
    /// Variables synchronously reset to null/empty in any helper/handler that also sets `open_setter(false)`.
    /// Key: `open_setter_name` -> set of `state_var`s reset alongside it.
    reset_with_setter: HashMap<String, HashSet<String>>,
}

fn collect_fn_state_info(stmts: &[Statement<'_>]) -> FnStateInfo {
    let mut info = FnStateInfo::default();

    // 1. Collect `const [state, setState] = useState(...)`
    for stmt in stmts {
        let Statement::VariableDeclaration(v) = stmt else {
            continue;
        };
        for decl in &v.declarations {
            let Some(init) = &decl.init else { continue };
            let Expression::CallExpression(call) = unwrap_parens(init) else {
                continue;
            };
            let is_use_state = match &call.callee {
                Expression::Identifier(id) => id.name.as_str() == "useState",
                Expression::StaticMemberExpression(m) => m.property.name.as_str() == "useState",
                _ => false,
            };
            if !is_use_state {
                continue;
            }
            if let BindingPatternKind::ArrayPattern(arr) = &decl.id.kind {
                let first = arr.elements.first().and_then(|e| e.as_ref());
                let second = arr.elements.get(1).and_then(|e| e.as_ref());
                if let (
                    Some(BindingPatternKind::BindingIdentifier(state_id)),
                    Some(BindingPatternKind::BindingIdentifier(setter_id)),
                ) = (first.map(|p| &p.kind), second.map(|p| &p.kind))
                {
                    let s = state_id.name.to_string();
                    let set = setter_id.name.to_string();
                    info.setter_for_state.insert(s.clone(), set.clone());
                    info.state_for_setter.insert(set, s);
                }
            }
        }
    }

    if info.state_for_setter.is_empty() {
        return info;
    }

    // 2. Scan functions/callbacks inside this component for synchronous `setOpen(false)` + `setOther(null/undefined/false/"")`
    let mut scanner = SyncResetScanner {
        state_for_setter: &info.state_for_setter,
        reset_with_setter: &mut info.reset_with_setter,
    };
    for stmt in stmts {
        scanner.visit_statement(stmt);
    }

    info
}

fn is_falsy_reset_arg(call: &CallExpression<'_>) -> bool {
    let Some(arg) = call.arguments.first().and_then(|a| a.as_expression()) else {
        return true;
    };
    match unwrap_parens(arg) {
        Expression::NullLiteral(_) => true,
        Expression::BooleanLiteral(b) => !b.value,
        Expression::StringLiteral(s) => s.value.is_empty(),
        Expression::Identifier(id) => id.name.as_str() == "undefined",
        _ => false,
    }
}

fn collect_sync_falsy_setter_calls<'a>(
    stmts: &[Statement<'a>],
    state_for_setter: &HashMap<String, String>,
    out: &mut Vec<String>,
) {
    for stmt in stmts {
        match stmt {
            Statement::ExpressionStatement(es) => {
                collect_sync_falsy_calls_in_expr(&es.expression, state_for_setter, out);
            }
            Statement::BlockStatement(b) => {
                collect_sync_falsy_setter_calls(&b.body, state_for_setter, out);
            }
            Statement::IfStatement(ifs) => {
                collect_sync_falsy_setter_calls(
                    std::slice::from_ref(&ifs.consequent),
                    state_for_setter,
                    out,
                );
                if let Some(alt) = &ifs.alternate {
                    collect_sync_falsy_setter_calls(
                        std::slice::from_ref(alt),
                        state_for_setter,
                        out,
                    );
                }
            }
            _ => {}
        }
    }
}

fn collect_sync_falsy_calls_in_expr<'a>(
    expr: &Expression<'a>,
    state_for_setter: &HashMap<String, String>,
    out: &mut Vec<String>,
) {
    match unwrap_parens(expr) {
        Expression::CallExpression(call) => {
            if let Expression::Identifier(id) = &call.callee {
                let name = id.name.as_str();
                if state_for_setter.contains_key(name) && is_falsy_reset_arg(call) {
                    out.push(name.to_string());
                }
            }
        }
        Expression::SequenceExpression(seq) => {
            for e in &seq.expressions {
                collect_sync_falsy_calls_in_expr(e, state_for_setter, out);
            }
        }
        Expression::LogicalExpression(l) => {
            collect_sync_falsy_calls_in_expr(&l.left, state_for_setter, out);
            collect_sync_falsy_calls_in_expr(&l.right, state_for_setter, out);
        }
        _ => {}
    }
}

struct SyncResetScanner<'m> {
    state_for_setter: &'m HashMap<String, String>,
    reset_with_setter: &'m mut HashMap<String, HashSet<String>>,
}

impl<'m> SyncResetScanner<'m> {
    fn record_group(&mut self, callers: &[String]) {
        if callers.len() < 2 {
            return;
        }
        for open_setter in callers {
            for other_setter in callers {
                if open_setter == other_setter {
                    continue;
                }
                if let Some(state_var) = self.state_for_setter.get(other_setter) {
                    self.reset_with_setter
                        .entry(open_setter.clone())
                        .or_default()
                        .insert(state_var.clone());
                }
            }
        }
    }
}

impl<'a, 'm> Visit<'a> for SyncResetScanner<'m> {
    fn visit_arrow_function_expression(&mut self, arrow: &ArrowFunctionExpression<'a>) {
        let mut calls = Vec::new();
        collect_sync_falsy_setter_calls(&arrow.body.statements, self.state_for_setter, &mut calls);
        self.record_group(&calls);
        walk::walk_arrow_function_expression(self, arrow);
    }

    fn visit_function(&mut self, func: &Function<'a>, flags: oxc_semantic::ScopeFlags) {
        if let Some(body) = &func.body {
            let mut calls = Vec::new();
            collect_sync_falsy_setter_calls(&body.statements, self.state_for_setter, &mut calls);
            self.record_group(&calls);
        }
        walk::walk_function(self, func, flags);
    }
}

/// Extract variable names that an `open={...}` expression directly derives its truthiness from.
/// e.g. `selected !== null`, `Boolean(selected)`, `!!selected`, `selected != undefined`.
fn derived_open_vars(expr: &Expression<'_>, out: &mut HashSet<String>) {
    match unwrap_parens(expr) {
        Expression::Identifier(id) => {
            out.insert(id.name.to_string());
        }
        Expression::UnaryExpression(u) if u.operator == UnaryOperator::LogicalNot => {
            if let Expression::UnaryExpression(inner) = unwrap_parens(&u.argument) {
                if inner.operator == UnaryOperator::LogicalNot {
                    derived_open_vars(&inner.argument, out);
                }
            }
        }
        Expression::CallExpression(call) => {
            if let Expression::Identifier(id) = &call.callee {
                if id.name.as_str() == "Boolean" {
                    if let Some(arg) = call.arguments.first().and_then(|a| a.as_expression()) {
                        derived_open_vars(arg, out);
                    }
                }
            }
        }
        Expression::BinaryExpression(b)
            if matches!(
                b.operator,
                BinaryOperator::Inequality | BinaryOperator::StrictInequality
            ) =>
        {
            let rhs_nullish = matches!(unwrap_parens(&b.right), Expression::NullLiteral(_))
                || matches!(unwrap_parens(&b.right), Expression::Identifier(id) if id.name.as_str() == "undefined");
            let lhs_nullish = matches!(unwrap_parens(&b.left), Expression::NullLiteral(_))
                || matches!(unwrap_parens(&b.left), Expression::Identifier(id) if id.name.as_str() == "undefined");
            if rhs_nullish {
                derived_open_vars(&b.left, out);
            } else if lhs_nullish {
                derived_open_vars(&b.right, out);
            }
        }
        _ => {}
    }
}

/// Extract variables tested as truthy/non-null by a conditional guard (`selected && ...`, `draft !== null && ...`).
fn guarded_vars(expr: &Expression<'_>, out: &mut HashSet<String>) {
    match unwrap_parens(expr) {
        Expression::Identifier(id) => {
            out.insert(id.name.to_string());
        }
        Expression::BinaryExpression(b)
            if matches!(
                b.operator,
                BinaryOperator::Inequality | BinaryOperator::StrictInequality
            ) =>
        {
            let rhs_nullish = matches!(unwrap_parens(&b.right), Expression::NullLiteral(_))
                || matches!(unwrap_parens(&b.right), Expression::Identifier(id) if id.name.as_str() == "undefined");
            let lhs_nullish = matches!(unwrap_parens(&b.left), Expression::NullLiteral(_))
                || matches!(unwrap_parens(&b.left), Expression::Identifier(id) if id.name.as_str() == "undefined");
            if rhs_nullish {
                guarded_vars(&b.left, out);
            } else if lhs_nullish {
                guarded_vars(&b.right, out);
            }
        }
        Expression::LogicalExpression(l) if l.operator == LogicalOperator::And => {
            guarded_vars(&l.left, out);
            guarded_vars(&l.right, out);
        }
        Expression::CallExpression(call) => {
            if let Expression::Identifier(id) = &call.callee {
                if id.name.as_str() == "Boolean" {
                    if let Some(arg) = call.arguments.first().and_then(|a| a.as_expression()) {
                        guarded_vars(arg, out);
                    }
                }
            }
        }
        _ => {}
    }
}

fn contains_jsx(expr: &Expression<'_>) -> bool {
    match unwrap_parens(expr) {
        Expression::JSXElement(_) | Expression::JSXFragment(_) => true,
        Expression::ConditionalExpression(c) => {
            contains_jsx(&c.consequent) || contains_jsx(&c.alternate)
        }
        Expression::LogicalExpression(l) => contains_jsx(&l.left) || contains_jsx(&l.right),
        _ => false,
    }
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
    fn_stack: Vec<FnStateInfo>,
    /// Stack of sets of variable names that become null/falsy synchronously when the enclosing overlay closes.
    overlay_cleared_vars: Vec<HashSet<String>>,
}

impl<'a, 'b, 'c> Visitor<'a, 'b, 'c> {
    fn compute_cleared_vars_for_overlay(&self, el: &JSXElement<'a>) -> HashSet<String> {
        let mut cleared = HashSet::new();
        let Some(open_expr) = OverlayClassifier::open_prop_expr(&el.opening_element) else {
            return cleared;
        };

        // Signal 1: `open` is derived from a non-boolean state variable (e.g. `open={selected !== null}`)
        // Only if `open_expr` is NOT a plain boolean identifier (or if it is, we check Signal 2 below).
        match unwrap_parens(open_expr) {
            Expression::Identifier(open_id) => {
                let open_var = open_id.name.as_str();
                // Signal 2: check if `setOpen(false)` is called alongside resetting another state var
                if let Some(fn_info) = self.fn_stack.last() {
                    if let Some(open_setter) = fn_info.setter_for_state.get(open_var) {
                        if let Some(resets) = fn_info.reset_with_setter.get(open_setter) {
                            cleared.extend(resets.iter().cloned());
                        }
                    }
                    // Also inspect inline `onOpenChange={(o) => { setOpen(o); if (!o) setDraft(null); }}`
                    if let Some(on_change) =
                        OverlayClassifier::on_open_change_expr(&el.opening_element)
                    {
                        let mut calls = Vec::new();
                        match unwrap_parens(on_change) {
                            Expression::ArrowFunctionExpression(a) => {
                                collect_sync_falsy_setter_calls(
                                    &a.body.statements,
                                    &fn_info.state_for_setter,
                                    &mut calls,
                                );
                            }
                            Expression::FunctionExpression(f) => {
                                if let Some(b) = &f.body {
                                    collect_sync_falsy_setter_calls(
                                        &b.statements,
                                        &fn_info.state_for_setter,
                                        &mut calls,
                                    );
                                }
                            }
                            _ => {}
                        }
                        for setter in calls {
                            if let Some(var) = fn_info.state_for_setter.get(&setter) {
                                if var != open_var {
                                    cleared.insert(var.clone());
                                }
                            }
                        }
                    }
                }
            }
            other => {
                // Derived open expression (e.g. `selected !== null`, `Boolean(selected)`, `!!selected`)
                derived_open_vars(other, &mut cleared);
            }
        }

        cleared
    }

    fn is_cleared_var(&self, name: &str) -> bool {
        self.overlay_cleared_vars.iter().any(|s| s.contains(name))
    }

    fn report(&mut self, span: oxc_span::Span, var: &str) {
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
                "`{var}` is cleared while the overlay is closing, causing its content to vanish before the exit animation finishes. Clear `{var}` after the exit animation completes instead."
            ),
            fix: None,
        });
    }
}

impl<'a, 'b, 'c> Visit<'a> for Visitor<'a, 'b, 'c> {
    fn visit_function(&mut self, func: &Function<'a>, flags: oxc_semantic::ScopeFlags) {
        let info = func
            .body
            .as_ref()
            .map(|b| collect_fn_state_info(&b.statements))
            .unwrap_or_default();
        self.fn_stack.push(info);
        walk::walk_function(self, func, flags);
        self.fn_stack.pop();
    }

    fn visit_arrow_function_expression(&mut self, arrow: &ArrowFunctionExpression<'a>) {
        let info = collect_fn_state_info(&arrow.body.statements);
        self.fn_stack.push(info);
        walk::walk_arrow_function_expression(self, arrow);
        self.fn_stack.pop();
    }

    fn visit_jsx_element(&mut self, el: &JSXElement<'a>) {
        let current_summary = self.ctx.module_summary();
        let is_overlay = self.classifier.is_overlay_element(
            &el.opening_element,
            current_summary,
            self.ctx.project,
        );
        let pushed = if is_overlay {
            let cleared = self.compute_cleared_vars_for_overlay(el);
            if !cleared.is_empty() {
                self.overlay_cleared_vars.push(cleared);
                true
            } else {
                false
            }
        } else {
            false
        };

        walk::walk_jsx_element(self, el);

        if pushed {
            self.overlay_cleared_vars.pop();
        }
    }

    fn visit_jsx_expression_container(
        &mut self,
        container: &oxc_ast::ast::JSXExpressionContainer<'a>,
    ) {
        if !self.overlay_cleared_vars.is_empty() {
            if let Some(expr) = container.expression.as_expression() {
                match unwrap_parens(expr) {
                    Expression::LogicalExpression(l)
                        if l.operator == LogicalOperator::And && contains_jsx(&l.right) =>
                    {
                        let mut vars = HashSet::new();
                        guarded_vars(&l.left, &mut vars);
                        if let Some(hit) = vars.into_iter().find(|v| self.is_cleared_var(v)) {
                            self.report(expr.span(), &hit);
                        }
                    }
                    Expression::ConditionalExpression(c)
                        if (contains_jsx(&c.consequent) && is_empty_branch(&c.alternate))
                            || (is_empty_branch(&c.consequent) && contains_jsx(&c.alternate)) =>
                    {
                        let mut vars = HashSet::new();
                        guarded_vars(&c.test, &mut vars);
                        if let Some(hit) = vars.into_iter().find(|v| self.is_cleared_var(v)) {
                            self.report(expr.span(), &hit);
                        }
                    }
                    _ => {}
                }
            }
        }
        walk::walk_jsx_expression_container(self, container);
    }
}
