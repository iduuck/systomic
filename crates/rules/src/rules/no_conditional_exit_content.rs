use std::collections::{HashMap, HashSet};

use oxc_ast::ast::{
    ArrowFunctionExpression, BinaryOperator, BindingPatternKind, CallExpression, ChainElement,
    Expression, Function, JSXAttribute, JSXChild, JSXElement, LogicalOperator, Statement,
    UnaryOperator,
};
use oxc_ast_visit::{Visit, walk};

use crate::JsRuleContext;
use crate::diagnostic::Diagnostic;
use crate::helpers::jsx::{jsx_name, unwrap_parens};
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
        active_frames: Vec::new(),
        in_attr_depth: 0,
        reported_keys: Vec::new(),
    };
    visitor.visit_program(program);
}

/// Extract a canonical read path like `"selected"`, `"props.target"`, `"channel.isPending"`, `"enrollment.required"`.
fn expr_path_key(expr: &Expression<'_>) -> Option<String> {
    match unwrap_parens(expr) {
        Expression::Identifier(id) => Some(id.name.to_string()),
        Expression::StaticMemberExpression(m) => {
            let base = expr_path_key(&m.object)?;
            Some(format!("{base}.{}", m.property.name.as_str()))
        }
        Expression::ChainExpression(c) => match &c.expression {
            ChainElement::StaticMemberExpression(m) => {
                let base = expr_path_key(&m.object)?;
                Some(format!("{base}.{}", m.property.name.as_str()))
            }
            _ => None,
        },
        _ => None,
    }
}

fn is_previous_hook_call(expr: &Expression<'_>) -> bool {
    let Expression::CallExpression(call) = unwrap_parens(expr) else {
        return false;
    };
    let name = match unwrap_parens(&call.callee) {
        Expression::Identifier(id) => Some(id.name.as_str()),
        Expression::StaticMemberExpression(m) => Some(m.property.name.as_str()),
        _ => None,
    };
    name.is_some_and(|n| {
        let low = n.to_ascii_lowercase();
        low.contains("previous") || low.contains("prev") || low.contains("latest") || low.contains("frozen")
    })
}

fn collect_read_paths(expr: &Expression<'_>, out: &mut HashSet<String>) {
    let expr = unwrap_parens(expr);
    if is_previous_hook_call(expr) {
        return;
    }
    if let Some(p) = expr_path_key(expr) {
        out.insert(p);
        return;
    }
    match expr {
        Expression::UnaryExpression(u) => collect_read_paths(&u.argument, out),
        Expression::BinaryExpression(b) => {
            collect_read_paths(&b.left, out);
            collect_read_paths(&b.right, out);
        }
        Expression::LogicalExpression(l) => {
            collect_read_paths(&l.left, out);
            collect_read_paths(&l.right, out);
        }
        Expression::ConditionalExpression(c) => {
            collect_read_paths(&c.test, out);
            collect_read_paths(&c.consequent, out);
            collect_read_paths(&c.alternate, out);
        }
        Expression::CallExpression(call) => {
            // Unwrap `useMemo(() => ..., deps)` or `items.find((i) => i.id === selectedId)` or `query.trim()`
            if let Expression::StaticMemberExpression(m) = unwrap_parens(&call.callee) {
                collect_read_paths(&m.object, out);
            }
            for arg in &call.arguments {
                if let Some(e) = arg.as_expression() {
                    match unwrap_parens(e) {
                        Expression::ArrowFunctionExpression(a) => {
                            for s in &a.body.statements {
                                collect_read_paths_in_stmt(s, out);
                            }
                        }
                        Expression::FunctionExpression(f) => {
                            if let Some(b) = &f.body {
                                for s in &b.statements {
                                    collect_read_paths_in_stmt(s, out);
                                }
                            }
                        }
                        other => collect_read_paths(other, out),
                    }
                }
            }
        }
        Expression::ChainExpression(c) => match &c.expression {
            ChainElement::CallExpression(call) => {
                if let Expression::StaticMemberExpression(m) = unwrap_parens(&call.callee) {
                    collect_read_paths(&m.object, out);
                }
                for arg in &call.arguments {
                    if let Some(e) = arg.as_expression() {
                        collect_read_paths(e, out);
                    }
                }
            }
            ChainElement::StaticMemberExpression(m) => {
                if let Some(p) = expr_path_key(&m.object) {
                    out.insert(format!("{p}.{}", m.property.name.as_str()));
                } else {
                    collect_read_paths(&m.object, out);
                }
            }
            ChainElement::ComputedMemberExpression(m) => {
                collect_read_paths(&m.object, out);
                collect_read_paths(&m.expression, out);
            }
            _ => {}
        },
        Expression::ArrayExpression(arr) => {
            for el in &arr.elements {
                if let Some(e) = el.as_expression() {
                    collect_read_paths(e, out);
                }
            }
        }
        _ => {}
    }
}

fn collect_read_paths_in_stmt(stmt: &Statement<'_>, out: &mut HashSet<String>) {
    match stmt {
        Statement::ReturnStatement(r) => {
            if let Some(arg) = &r.argument {
                collect_read_paths(arg, out);
            }
        }
        Statement::ExpressionStatement(e) => collect_read_paths(&e.expression, out),
        Statement::BlockStatement(b) => {
            for s in &b.body {
                collect_read_paths_in_stmt(s, out);
            }
        }
        Statement::IfStatement(i) => {
            collect_read_paths(&i.test, out);
            collect_read_paths_in_stmt(&i.consequent, out);
            if let Some(alt) = &i.alternate {
                collect_read_paths_in_stmt(alt, out);
            }
        }
        _ => {}
    }
}

#[derive(Debug, Default, Clone)]
struct HelperResetInfo {
    /// Setters synchronously reset to falsy by this helper (in its final await-free segment, or any segment).
    sync_falsy_setters: HashSet<String>,
    /// Setters synchronously reset in the SAME await-free segment as calling a closing setter (`setOpen(false)` / `onOpenChange(false)`).
    reset_with_close: HashMap<String, HashSet<String>>,
    /// Direct helper functions called synchronously in this helper.
    called_helpers: Vec<String>,
}

#[derive(Debug, Default, Clone)]
struct FnStateInfo {
    /// `state_var` -> `setter_name` from `const [x, setX] = useState(...)`
    setter_for_state: HashMap<String, String>,
    /// `setter_name` -> `state_var`
    state_for_setter: HashMap<String, String>,
    /// Local derived variable -> direct read paths it depends on (e.g. `shown -> {"selected.item"}`, `empty -> {"estimate"}`).
    derived_deps: HashMap<String, HashSet<String>>,
    /// Local helper functions (`close`, `handleClose`, `resetState`, `remove`, ...) -> reset info.
    helpers: HashMap<String, HelperResetInfo>,
    /// Key: `open_setter_name` -> set of `state_var`s synchronously reset in the same await-free segment.
    reset_with_setter: HashMap<String, HashSet<String>>,
}

impl FnStateInfo {
    fn is_empty(&self) -> bool {
        self.setter_for_state.is_empty()
            && self.derived_deps.is_empty()
            && self.helpers.is_empty()
            && self.reset_with_setter.is_empty()
    }

    /// Expand a set of cleared keys to include any local derived variables whose dependencies
    /// are affected by those cleared keys.
    fn expand_derived(&self, cleared: &mut HashSet<String>) {
        // Iterate to fixed point (chains like `pending -> estimate -> empty`).
        loop {
            let mut added = false;
            for (var, deps) in &self.derived_deps {
                if cleared.contains(var) {
                    continue;
                }
                let depends_on_cleared = deps.iter().any(|dep| path_matches_cleared(dep, cleared));
                if depends_on_cleared {
                    cleared.insert(var.clone());
                    added = true;
                }
            }
            if !added {
                break;
            }
        }
    }

    /// Collect all state vars synchronously reset to falsy when calling `helper_name` (up to depth 4).
    fn helper_falsy_state_vars(&self, helper_name: &str, depth: u8) -> HashSet<String> {
        let mut out = HashSet::new();
        if depth > 4 {
            return out;
        }
        let Some(h) = self.helpers.get(helper_name) else {
            return out;
        };
        for setter in &h.sync_falsy_setters {
            if let Some(state_var) = self.state_for_setter.get(setter) {
                out.insert(state_var.clone());
            }
        }
        for sub in &h.called_helpers {
            out.extend(self.helper_falsy_state_vars(sub, depth + 1));
        }
        out
    }
}

/// Whether a read path `dep` (e.g. `"selected.item"` or `"props.target"` or `"empty"`) is cleared by `cleared`.
/// - Exact match: `"props.target"` matches `"props.target"`; `"channel.isPending"` matches `"channel.isPending"`.
/// - Prefix match when a whole object is cleared: `"selected"` cleared -> `"selected.item"` IS cleared!
/// - Does NOT match sibling fields: `"enrollment.required"` cleared does NOT clear `"enrollment.deadline"`,
///   and `"props.open"` cleared does NOT clear `"props.error"`!
fn path_matches_cleared(path: &str, cleared: &HashSet<String>) -> bool {
    if cleared.contains(path) {
        return true;
    }
    let mut cur = path;
    while let Some((prefix, _)) = cur.rsplit_once('.') {
        if cleared.contains(prefix) {
            return true;
        }
        cur = prefix;
    }
    false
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
        Expression::UnaryExpression(u) => u.operator == UnaryOperator::Void,
        _ => false,
    }
}

fn expr_contains_await(expr: &Expression<'_>) -> bool {
    match unwrap_parens(expr) {
        Expression::AwaitExpression(_) => true,
        Expression::UnaryExpression(u) => expr_contains_await(&u.argument),
        Expression::BinaryExpression(b) => {
            expr_contains_await(&b.left) || expr_contains_await(&b.right)
        }
        Expression::LogicalExpression(l) => {
            expr_contains_await(&l.left) || expr_contains_await(&l.right)
        }
        Expression::ConditionalExpression(c) => {
            expr_contains_await(&c.test)
                || expr_contains_await(&c.consequent)
                || expr_contains_await(&c.alternate)
        }
        Expression::CallExpression(c) => {
            expr_contains_await(&c.callee)
                || c.arguments
                    .iter()
                    .any(|a| a.as_expression().is_some_and(expr_contains_await))
        }
        Expression::SequenceExpression(s) => s.expressions.iter().any(expr_contains_await),
        Expression::AssignmentExpression(a) => expr_contains_await(&a.right),
        _ => false,
    }
}

fn stmt_contains_await(stmt: &Statement<'_>) -> bool {
    match stmt {
        Statement::ExpressionStatement(e) => expr_contains_await(&e.expression),
        Statement::VariableDeclaration(v) => v
            .declarations
            .iter()
            .any(|d| d.init.as_ref().is_some_and(expr_contains_await)),
        Statement::ReturnStatement(r) => r.argument.as_ref().is_some_and(expr_contains_await),
        Statement::BlockStatement(b) => b.body.iter().any(stmt_contains_await),
        Statement::IfStatement(i) => {
            expr_contains_await(&i.test)
                || stmt_contains_await(&i.consequent)
                || i.alternate.as_ref().is_some_and(|a| stmt_contains_await(a))
        }
        Statement::TryStatement(t) => t.block.body.iter().any(stmt_contains_await),
        _ => false,
    }
}

/// Collect synchronous falsy setter calls & called helper names from a list of statements,
/// splitting into await-free synchronous segments so statements BEFORE an `await` do not
/// mix with `setOpen(false)` AFTER the `await`!
fn collect_segments(
    stmts: &[Statement<'_>],
    state_for_setter: &HashMap<String, String>,
    segments: &mut Vec<(Vec<String>, Vec<String>)>,
) {
    let mut cur_setters: Vec<String> = Vec::new();
    let mut cur_helpers: Vec<String> = Vec::new();

    for stmt in stmts {
        match stmt {
            Statement::TryStatement(t) => {
                // Flush current segment if try block contains an await; walk try block sequentially
                if t.block.body.iter().any(stmt_contains_await) {
                    if !cur_setters.is_empty() || !cur_helpers.is_empty() {
                        segments.push((
                            std::mem::take(&mut cur_setters),
                            std::mem::take(&mut cur_helpers),
                        ));
                    }
                    collect_segments(&t.block.body, state_for_setter, segments);
                } else {
                    for s in &t.block.body {
                        collect_stmt_sync_calls(s, state_for_setter, &mut cur_setters, &mut cur_helpers);
                    }
                }
                // `finally` / `catch` run separately from normal try completion; don't mix with try before await
            }
            _ => {
                if stmt_contains_await(stmt) {
                    if !cur_setters.is_empty() || !cur_helpers.is_empty() {
                        segments.push((
                            std::mem::take(&mut cur_setters),
                            std::mem::take(&mut cur_helpers),
                        ));
                    }
                } else {
                    collect_stmt_sync_calls(stmt, state_for_setter, &mut cur_setters, &mut cur_helpers);
                }
            }
        }
    }

    if !cur_setters.is_empty() || !cur_helpers.is_empty() {
        segments.push((cur_setters, cur_helpers));
    }
}

fn collect_stmt_sync_calls(
    stmt: &Statement<'_>,
    state_for_setter: &HashMap<String, String>,
    setters: &mut Vec<String>,
    helpers: &mut Vec<String>,
) {
    match stmt {
        Statement::ExpressionStatement(es) => {
            collect_expr_sync_calls(&es.expression, state_for_setter, setters, helpers);
        }
        Statement::ReturnStatement(r) => {
            if let Some(arg) = &r.argument {
                collect_expr_sync_calls(arg, state_for_setter, setters, helpers);
            }
        }
        Statement::BlockStatement(b) => {
            for s in &b.body {
                collect_stmt_sync_calls(s, state_for_setter, setters, helpers);
            }
        }
        Statement::IfStatement(ifs) => {
            collect_stmt_sync_calls(&ifs.consequent, state_for_setter, setters, helpers);
            if let Some(alt) = &ifs.alternate {
                collect_stmt_sync_calls(alt, state_for_setter, setters, helpers);
            }
        }
        _ => {}
    }
}

fn collect_expr_sync_calls(
    expr: &Expression<'_>,
    state_for_setter: &HashMap<String, String>,
    setters: &mut Vec<String>,
    helpers: &mut Vec<String>,
) {
    match unwrap_parens(expr) {
        Expression::CallExpression(call) => {
            if let Expression::Identifier(id) = unwrap_parens(&call.callee) {
                let name = id.name.as_str();
                if matches!(name, "setTimeout" | "setInterval" | "requestAnimationFrame") {
                    return;
                }
                if state_for_setter.contains_key(name) {
                    if is_falsy_reset_arg(call) {
                        setters.push(name.to_string());
                    }
                } else if !call.arguments.iter().any(|a| {
                    matches!(
                        a.as_expression().map(unwrap_parens),
                        Some(
                            Expression::ArrowFunctionExpression(_)
                                | Expression::FunctionExpression(_)
                        )
                    )
                }) {
                    helpers.push(name.to_string());
                }
            }
            // Don't descend into `addEventListener("animationend", () => setSelected(null))`
        }
        Expression::UnaryExpression(u) if u.operator == UnaryOperator::Void => {
            collect_expr_sync_calls(&u.argument, state_for_setter, setters, helpers);
        }
        Expression::SequenceExpression(seq) => {
            for e in &seq.expressions {
                collect_expr_sync_calls(e, state_for_setter, setters, helpers);
            }
        }
        Expression::LogicalExpression(l) => {
            collect_expr_sync_calls(&l.left, state_for_setter, setters, helpers);
            collect_expr_sync_calls(&l.right, state_for_setter, setters, helpers);
        }
        Expression::ConditionalExpression(c) => {
            collect_expr_sync_calls(&c.consequent, state_for_setter, setters, helpers);
            collect_expr_sync_calls(&c.alternate, state_for_setter, setters, helpers);
        }
        _ => {}
    }
}

fn unwrap_callback_stmts<'a>(expr: &'a Expression<'a>) -> Option<&'a [Statement<'a>]> {
    match unwrap_parens(expr) {
        Expression::ArrowFunctionExpression(a) => Some(&a.body.statements),
        Expression::FunctionExpression(f) => f.body.as_ref().map(|b| b.statements.as_slice()),
        Expression::CallExpression(call) => {
            let name = match unwrap_parens(&call.callee) {
                Expression::Identifier(id) => Some(id.name.as_str()),
                Expression::StaticMemberExpression(m) => Some(m.property.name.as_str()),
                _ => None,
            };
            if name == Some("useCallback") {
                call.arguments
                    .first()
                    .and_then(|a| a.as_expression())
                    .and_then(unwrap_callback_stmts)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn build_helper_info(
    stmts: &[Statement<'_>],
    state_for_setter: &HashMap<String, String>,
) -> HelperResetInfo {
    let mut segments = Vec::new();
    collect_segments(stmts, state_for_setter, &mut segments);
    let mut info = HelperResetInfo::default();
    for (setters, helpers) in &segments {
        for s in setters {
            info.sync_falsy_setters.insert(s.clone());
        }
        for h in helpers {
            if !info.called_helpers.contains(h) {
                info.called_helpers.push(h.clone());
            }
        }
        if setters.len() >= 2 {
            for open_setter in setters {
                for other_setter in setters {
                    if open_setter == other_setter {
                        continue;
                    }
                    if let Some(state_var) = state_for_setter.get(other_setter) {
                        info.reset_with_close
                            .entry(open_setter.clone())
                            .or_default()
                            .insert(state_var.clone());
                    }
                }
            }
        }
    }
    info
}

fn collect_fn_state_info(stmts: &[Statement<'_>]) -> FnStateInfo {
    let mut info = FnStateInfo::default();

    // 1. Collect `useState` bindings, derived local variables, and local helper functions
    for stmt in stmts {
        match stmt {
            Statement::VariableDeclaration(v) => {
                for decl in &v.declarations {
                    let Some(init) = &decl.init else { continue };
                    let unwrapped = unwrap_parens(init);
                    if let Expression::CallExpression(call) = unwrapped {
                        let is_use_state = match &call.callee {
                            Expression::Identifier(id) => id.name.as_str() == "useState",
                            Expression::StaticMemberExpression(m) => {
                                m.property.name.as_str() == "useState"
                            }
                            _ => false,
                        };
                        if is_use_state {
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
                            continue;
                        }
                    }

                    if let BindingPatternKind::BindingIdentifier(id) = &decl.id.kind {
                        if unwrap_callback_stmts(init).is_none() && !is_previous_hook_call(init) {
                            let mut deps = HashSet::new();
                            collect_read_paths(init, &mut deps);
                            if !deps.is_empty() {
                                info.derived_deps.insert(id.name.to_string(), deps);
                            }
                        }
                    }
                }
            }
            Statement::FunctionDeclaration(f) => {
                if let Some(id) = &f.id {
                    if let Some(body) = &f.body {
                        let h = build_helper_info(&body.statements, &info.state_for_setter);
                        info.helpers.insert(id.name.to_string(), h);
                    }
                }
            }
            _ => {}
        }
    }

    // Second pass for arrow / `useCallback` helpers now that `state_for_setter` is complete
    for stmt in stmts {
        match stmt {
            Statement::VariableDeclaration(v) => {
                for decl in &v.declarations {
                    let Some(init) = &decl.init else { continue };
                    if let BindingPatternKind::BindingIdentifier(id) = &decl.id.kind {
                        if let Some(helper_stmts) = unwrap_callback_stmts(init) {
                            let h = build_helper_info(helper_stmts, &info.state_for_setter);
                            info.helpers.insert(id.name.to_string(), h);
                        }
                    }
                }
            }
            Statement::FunctionDeclaration(f) => {
                if let Some(id) = &f.id {
                    if let Some(body) = &f.body {
                        let h = build_helper_info(&body.statements, &info.state_for_setter);
                        info.helpers.insert(id.name.to_string(), h);
                    }
                }
            }
            _ => {}
        }
    }

    if info.state_for_setter.is_empty() {
        return info;
    }

    // 2. Scan all functions/callbacks inside this component for await-free synchronous resets
    let mut scanner = SyncResetScanner {
        state_for_setter: &info.state_for_setter,
        reset_with_setter: &mut info.reset_with_setter,
    };
    for stmt in stmts {
        scanner.visit_statement(stmt);
    }

    info
}

struct SyncResetScanner<'m> {
    state_for_setter: &'m HashMap<String, String>,
    reset_with_setter: &'m mut HashMap<String, HashSet<String>>,
}

impl<'m> SyncResetScanner<'m> {
    fn record_stmts(&mut self, stmts: &[Statement<'_>]) {
        let mut segments = Vec::new();
        collect_segments(stmts, self.state_for_setter, &mut segments);
        for (setters, _) in segments {
            if setters.len() < 2 {
                continue;
            }
            for open_setter in &setters {
                for other_setter in &setters {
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
}

impl<'a, 'm> Visit<'a> for SyncResetScanner<'m> {
    fn visit_arrow_function_expression(&mut self, arrow: &ArrowFunctionExpression<'a>) {
        self.record_stmts(&arrow.body.statements);
        walk::walk_arrow_function_expression(self, arrow);
    }

    fn visit_function(&mut self, func: &Function<'a>, flags: oxc_semantic::ScopeFlags) {
        if let Some(body) = &func.body {
            self.record_stmts(&body.statements);
        }
        walk::walk_function(self, func, flags);
    }
}

/// Extract canonical keys (`selected`, `props.target`, `channel.isPending`, `open`, ...)
/// that an `open={...}` expression directly depends on.
fn derived_open_keys(expr: &Expression<'_>, out: &mut HashSet<String>) {
    let expr = unwrap_parens(expr);
    if let Some(path) = expr_path_key(expr) {
        out.insert(path);
        return;
    }
    match expr {
        Expression::UnaryExpression(u) if u.operator == UnaryOperator::LogicalNot => {
            derived_open_keys(&u.argument, out);
        }
        Expression::CallExpression(call) => {
            if let Expression::Identifier(id) = &call.callee {
                if id.name.as_str() == "Boolean" {
                    if let Some(arg) = call.arguments.first().and_then(|a| a.as_expression()) {
                        derived_open_keys(arg, out);
                    }
                }
            }
        }
        Expression::BinaryExpression(b)
            if matches!(
                b.operator,
                BinaryOperator::Inequality
                    | BinaryOperator::StrictInequality
                    | BinaryOperator::Equality
                    | BinaryOperator::StrictEquality
            ) =>
        {
            let is_nullish = |e: &Expression<'_>| {
                matches!(unwrap_parens(e), Expression::NullLiteral(_))
                    || matches!(unwrap_parens(e), Expression::Identifier(id) if id.name.as_str() == "undefined")
            };
            if is_nullish(&b.right) {
                derived_open_keys(&b.left, out);
            } else if is_nullish(&b.left) {
                derived_open_keys(&b.right, out);
            }
        }
        _ => {}
    }
}

/// Extract canonical read paths tested by a conditional guard (`selected && ...`, `props.target ? ...`, `channel.isPending ? ...`).
fn guarded_keys(expr: &Expression<'_>, out: &mut HashSet<String>) {
    let expr = unwrap_parens(expr);
    if let Some(path) = expr_path_key(expr) {
        out.insert(path);
        return;
    }
    match expr {
        Expression::UnaryExpression(u) if u.operator == UnaryOperator::LogicalNot => {
            guarded_keys(&u.argument, out);
        }
        Expression::BinaryExpression(b)
            if matches!(
                b.operator,
                BinaryOperator::Inequality
                    | BinaryOperator::StrictInequality
                    | BinaryOperator::Equality
                    | BinaryOperator::StrictEquality
            ) =>
        {
            let is_nullish = |e: &Expression<'_>| {
                matches!(unwrap_parens(e), Expression::NullLiteral(_))
                    || matches!(unwrap_parens(e), Expression::Identifier(id) if id.name.as_str() == "undefined")
            };
            if is_nullish(&b.right) {
                guarded_keys(&b.left, out);
            } else if is_nullish(&b.left) {
                guarded_keys(&b.right, out);
            }
        }
        Expression::LogicalExpression(l) if l.operator == LogicalOperator::And => {
            guarded_keys(&l.left, out);
            guarded_keys(&l.right, out);
        }
        Expression::CallExpression(call) => {
            if let Expression::Identifier(id) = &call.callee {
                if id.name.as_str() == "Boolean" {
                    if let Some(arg) = call.arguments.first().and_then(|a| a.as_expression()) {
                        guarded_keys(arg, out);
                    }
                }
            }
        }
        _ => {}
    }
}

fn is_content_part_tag(tag: &str) -> bool {
    let last = tag.rsplit('.').next().unwrap_or(tag);
    matches!(last, "Content" | "Popup" | "Panel" | "Viewport")
        || tag.ends_with("Content")
        || tag.ends_with("Popup")
        || tag.ends_with("Panel")
}

fn has_content_child(children: &[JSXChild<'_>]) -> bool {
    for c in children {
        match c {
            JSXChild::Element(el) => {
                let tag = jsx_name(&el.opening_element.name);
                if is_content_part_tag(&tag) || has_content_child(&el.children) {
                    return true;
                }
            }
            JSXChild::Fragment(f) => {
                if has_content_child(&f.children) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

#[derive(Debug)]
enum OverlayFrame {
    /// Active content frame: conditionals inside here are checked against `cleared`.
    Active(HashSet<String>),
    /// Pending compound root frame: waiting to enter a `*Content`/`*Popup`/`*Panel` child.
    PendingContent(HashSet<String>),
    /// Explicitly ignored container (`ignoreComponents` / `ignoreOverlays`): suppresses checks inside.
    Suppressed,
}

struct Visitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    classifier: OverlayClassifier,
    fn_stack: Vec<FnStateInfo>,
    active_frames: Vec<OverlayFrame>,
    in_attr_depth: usize,
    /// Cleared keys already reported on an enclosing conditional so inner conditionals don't double-report.
    reported_keys: Vec<HashSet<String>>,
}

impl<'a, 'b, 'c> Visitor<'a, 'b, 'c> {
    fn current_fn_info(&self) -> Option<&FnStateInfo> {
        self.fn_stack.iter().rev().find(|f| !f.is_empty())
    }

    fn current_active_cleared(&self) -> Option<&HashSet<String>> {
        match self.active_frames.last()? {
            OverlayFrame::Active(set) => Some(set),
            OverlayFrame::PendingContent(_) | OverlayFrame::Suppressed => None,
        }
    }

    fn is_already_reported(&self, key: &str) -> bool {
        self.reported_keys
            .iter()
            .any(|s| path_matches_cleared(key, s))
    }

    fn compute_cleared_vars_for_overlay(&self, el: &JSXElement<'a>) -> HashSet<String> {
        let mut cleared = HashSet::new();
        let fn_info = self.current_fn_info();

        // 1. Inspect `open={...}` prop if present
        if let Some(open_expr) = OverlayClassifier::open_prop_expr(&el.opening_element) {
            let mut open_keys = HashSet::new();
            derived_open_keys(open_expr, &mut open_keys);
            for key in &open_keys {
                cleared.insert(key.clone());
                // If `open` is itself a derived local variable (e.g. `const open = Boolean(enrollment?.required)`),
                // include its direct read paths (e.g. `enrollment.required`), NOT unrelated sibling fields!
                if let Some(fi) = fn_info {
                    if let Some(deps) = fi.derived_deps.get(key) {
                        for d in deps {
                            cleared.insert(d.clone());
                        }
                    }
                    // Signal 2: check if `setOpen(false)` is called alongside resetting another state var
                    // in the SAME await-free segment!
                    if let Some(open_setter) = fi.setter_for_state.get(key) {
                        if let Some(resets) = fi.reset_with_setter.get(open_setter) {
                            cleared.extend(resets.iter().cloned());
                        }
                    }
                }
            }
        }

        // 2. Inspect `onOpenChange` / `onClose` handler (even when `open` prop is absent — uncontrolled root!)
        if let Some(on_change) = OverlayClassifier::on_open_change_expr(&el.opening_element) {
            if let Some(fi) = fn_info {
                match unwrap_parens(on_change) {
                    Expression::Identifier(id) => {
                        let name = id.name.as_str();
                        cleared.extend(fi.helper_falsy_state_vars(name, 0));
                    }
                    other => {
                        if let Some(stmts) = unwrap_callback_stmts(other) {
                            let h = build_helper_info(stmts, &fi.state_for_setter);
                            for setter in &h.sync_falsy_setters {
                                if let Some(state_var) = fi.state_for_setter.get(setter) {
                                    cleared.insert(state_var.clone());
                                }
                            }
                            for helper_name in &h.called_helpers {
                                cleared.extend(fi.helper_falsy_state_vars(helper_name, 0));
                            }
                        }
                    }
                }
            }
        }

        // 3. Expand transitively to derived local variables (`const shown = selected?.item`, `const empty = ...`, `const words = query.trim()`, ...)
        if let Some(fi) = fn_info {
            fi.expand_derived(&mut cleared);
        }

        cleared
    }

    fn is_overlay_expr(&self, expr: &Expression<'a>) -> bool {
        let Expression::JSXElement(el) = unwrap_parens(expr) else {
            return false;
        };
        self.classifier.is_overlay_element(
            &el.opening_element,
            self.ctx.module_summary(),
            self.ctx.project,
        )
    }

    fn match_cleared_key(&self, test_expr: &Expression<'a>) -> Option<String> {
        let cleared = self.current_active_cleared()?;
        let mut keys = HashSet::new();
        guarded_keys(test_expr, &mut keys);
        keys.into_iter()
            .find(|k| path_matches_cleared(k, cleared) && !self.is_already_reported(k))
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

    fn visit_jsx_attribute(&mut self, attr: &JSXAttribute<'a>) {
        self.in_attr_depth += 1;
        walk::walk_jsx_attribute(self, attr);
        self.in_attr_depth -= 1;
    }

    fn visit_jsx_element(&mut self, el: &JSXElement<'a>) {
        let tag = jsx_name(&el.opening_element.name);

        let pushed = if self.classifier.is_ignored(&tag) {
            self.active_frames.push(OverlayFrame::Suppressed);
            true
        } else if is_content_part_tag(&tag) {
            // If parent was a PendingContent overlay root, activate its cleared vars now!
            if let Some(OverlayFrame::PendingContent(cleared)) = self.active_frames.last() {
                let c = cleared.clone();
                self.active_frames.push(OverlayFrame::Active(c));
                true
            } else {
                false
            }
        } else {
            let current_summary = self.ctx.module_summary();
            let is_overlay = self.classifier.is_overlay_element(
                &el.opening_element,
                current_summary,
                self.ctx.project,
            );
            if is_overlay {
                let cleared = self.compute_cleared_vars_for_overlay(el);
                if !cleared.is_empty() {
                    if has_content_child(&el.children) {
                        self.active_frames.push(OverlayFrame::PendingContent(cleared));
                    } else {
                        self.active_frames.push(OverlayFrame::Active(cleared));
                    }
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };

        walk::walk_jsx_element(self, el);

        if pushed {
            self.active_frames.pop();
        }
    }

    fn visit_logical_expression(&mut self, l: &oxc_ast::ast::LogicalExpression<'a>) {
        if self.in_attr_depth == 0
            && l.operator == LogicalOperator::And
            && !self.is_overlay_expr(&l.right)
        {
            if let Some(hit) = self.match_cleared_key(&l.left) {
                self.report(l.span, &hit);
                let mut set = HashSet::new();
                set.insert(hit);
                self.reported_keys.push(set);
                walk::walk_logical_expression(self, l);
                self.reported_keys.pop();
                return;
            }
        }
        walk::walk_logical_expression(self, l);
    }

    fn visit_conditional_expression(&mut self, c: &oxc_ast::ast::ConditionalExpression<'a>) {
        if self.in_attr_depth == 0
            && !self.is_overlay_expr(&c.consequent)
            && !self.is_overlay_expr(&c.alternate)
        {
            if let Some(hit) = self.match_cleared_key(&c.test) {
                self.report(c.span, &hit);
                let mut set = HashSet::new();
                set.insert(hit);
                self.reported_keys.push(set);
                walk::walk_conditional_expression(self, c);
                self.reported_keys.pop();
                return;
            }
        }
        walk::walk_conditional_expression(self, c);
    }
}
