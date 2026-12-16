use std::collections::{HashMap, HashSet};

use oxc_ast::ast::{
    ArrowFunctionExpression, BinaryOperator, BindingPatternKind, CallExpression, Expression,
    Function, IfStatement, JSXAttributeValue, JSXChild, JSXElement, LogicalOperator, PropertyKey,
    Statement, UnaryOperator,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use serde::Deserialize;

use crate::JsRuleContext;
use crate::diagnostic::Diagnostic;
use crate::helpers::jsx::{attribute, file_matches_ignore_in_pkg, jsx_name, unwrap_parens};

pub const RULE_NAME: &str = "require-skeleton";

const DEFAULT_QUERY_HOOKS: &[&str] = &[
    "useQuery",
    "useInfiniteQuery",
    "useQueries",
    "useSWR",
    "useSWRImmutable",
    "useSWRInfinite",
    "useLazyQuery",
    "useFragment",
    "usePreloadedQuery",
];

const LOADING_FIELDS: &[&str] = &["isLoading", "isPending", "isFetching", "loading", "pending"];
const DATA_FIELDS: &[&str] = &["data", "result", "items", "isSuccess", "isFetched"];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Options {
    query_hooks: Vec<String>,
    hooks: Vec<String>,
    ignore_suspense: bool,
    ignore: Option<Vec<String>>,
}

fn is_overlay_jsx(expr: &Expression<'_>) -> bool {
    let Expression::JSXElement(el) = unwrap_parens(expr) else {
        return false;
    };
    let tag = jsx_name(&el.opening_element.name);
    let root = tag.split('.').next().unwrap_or(&tag);
    [
        "Dialog",
        "Sheet",
        "Drawer",
        "Modal",
        "Popover",
        "Tooltip",
        "Toast",
        "Toaster",
        "Menu",
    ]
    .iter()
    .any(|suffix| root.ends_with(suffix))
}

#[derive(Debug, Default, Clone)]
struct QueryBindings {
    /// Local identifier bound to a loading boolean (`isPending`, `isLoading`, ...).
    loading_vars: HashSet<String>,
    /// Local identifier bound to query data (`data`).
    data_vars: HashSet<String>,
    /// Local identifier bound to query `status`.
    status_vars: HashSet<String>,
    /// Local identifier bound to whole query result (`const query = useQuery(...)`).
    result_vars: HashSet<String>,
}

impl QueryBindings {
    fn is_empty(&self) -> bool {
        self.loading_vars.is_empty()
            && self.data_vars.is_empty()
            && self.status_vars.is_empty()
            && self.result_vars.is_empty()
    }

    fn merge(&mut self, other: &QueryBindings) {
        self.loading_vars.extend(other.loading_vars.iter().cloned());
        self.data_vars.extend(other.data_vars.iter().cloned());
        self.status_vars.extend(other.status_vars.iter().cloned());
        self.result_vars.extend(other.result_vars.iter().cloned());
    }
}

/// 3-valued evaluation of a condition while the query is loading:
/// - `Some(true)`: expression is true while loading (e.g. `isPending`, `!data`, `status === "pending"`)
/// - `Some(false)`: expression is false while loading (e.g. `data`, `!isLoading`, `Boolean(data)`)
/// - `None`: unrelated to query loading state
fn eval_while_loading(expr: &Expression<'_>, bindings: &QueryBindings) -> Option<bool> {
    let expr = unwrap_parens(expr);
    match expr {
        Expression::ChainExpression(chain) => match &chain.expression {
            oxc_ast::ast::ChainElement::StaticMemberExpression(m) => {
                eval_member_while_loading(&m.object, m.property.name.as_str(), bindings)
            }
            oxc_ast::ast::ChainElement::ComputedMemberExpression(m) => {
                if eval_while_loading(&m.object, bindings) == Some(false) {
                    Some(false)
                } else {
                    None
                }
            }
            _ => None,
        },
        Expression::Identifier(id) => {
            let name = id.name.as_str();
            if bindings.loading_vars.contains(name) {
                return Some(true);
            }
            if bindings.data_vars.contains(name) || bindings.result_vars.contains(name) {
                return Some(false);
            }
            None
        }
        Expression::StaticMemberExpression(m) => {
            eval_member_while_loading(&m.object, m.property.name.as_str(), bindings)
        }
        Expression::UnaryExpression(u) if u.operator == UnaryOperator::LogicalNot => {
            eval_while_loading(&u.argument, bindings).map(|v| !v)
        }
        Expression::CallExpression(call) => {
            if let Expression::Identifier(id) = &call.callee {
                if id.name.as_str() == "Boolean" {
                    if let Some(arg) = call.arguments.first().and_then(|a| a.as_expression()) {
                        return eval_while_loading(arg, bindings);
                    }
                }
            }
            None
        }
        Expression::BinaryExpression(b) => {
            // `status === "pending"` / `status === "loading"` / `data != null` / `data === undefined`
            let is_eq = matches!(
                b.operator,
                BinaryOperator::Equality | BinaryOperator::StrictEquality
            );
            let is_neq = matches!(
                b.operator,
                BinaryOperator::Inequality | BinaryOperator::StrictInequality
            );
            if !is_eq && !is_neq {
                return None;
            }
            let check_pair = |lhs: &Expression<'_>, rhs: &Expression<'_>| -> Option<bool> {
                let is_status = match unwrap_parens(lhs) {
                    Expression::Identifier(id) => bindings.status_vars.contains(id.name.as_str()),
                    Expression::StaticMemberExpression(m) => {
                        m.property.name.as_str() == "status"
                            && matches!(unwrap_parens(&m.object), Expression::Identifier(id) if bindings.result_vars.contains(id.name.as_str()))
                    }
                    _ => false,
                };
                if is_status {
                    if let Expression::StringLiteral(s) = unwrap_parens(rhs) {
                        let s = s.value.as_str();
                        if matches!(s, "pending" | "loading") {
                            return Some(is_eq);
                        }
                        if s == "success" {
                            return Some(is_neq);
                        }
                    }
                }
                let is_nullish = matches!(
                    unwrap_parens(rhs),
                    Expression::NullLiteral(_)
                ) || matches!(
                    unwrap_parens(rhs),
                    Expression::Identifier(id) if id.name.as_str() == "undefined"
                );
                if is_nullish {
                    if let Some(false) = eval_while_loading(lhs, bindings) {
                        // `data === null` is true while loading; `data !== null` is false while loading
                        return Some(is_eq);
                    }
                }
                None
            };
            check_pair(&b.left, &b.right).or_else(|| check_pair(&b.right, &b.left))
        }
        Expression::LogicalExpression(l) => {
            let left = eval_while_loading(&l.left, bindings);
            let right = eval_while_loading(&l.right, bindings);
            match l.operator {
                LogicalOperator::And => match (left, right) {
                    (Some(false), _) | (_, Some(false)) => Some(false),
                    (Some(true), Some(true)) => Some(true),
                    _ => None,
                },
                LogicalOperator::Or => match (left, right) {
                    (Some(true), _) | (_, Some(true)) => Some(true),
                    (Some(false), Some(false)) => Some(false),
                    _ => None,
                },
                LogicalOperator::Coalesce => None,
            }
        }
        _ => None,
    }
}

fn eval_member_while_loading(
    object: &Expression<'_>,
    prop: &str,
    bindings: &QueryBindings,
) -> Option<bool> {
    if let Expression::Identifier(obj) = unwrap_parens(object) {
        let obj_name = obj.name.as_str();
        if bindings.result_vars.contains(obj_name) {
            if LOADING_FIELDS.contains(&prop) {
                return Some(true);
            }
            if DATA_FIELDS.contains(&prop) {
                return Some(false);
            }
            // Error/meta fields like `isError`, `error`, `status`, `failureReason`, `isLoadingError`
            return None;
        }
        if bindings.data_vars.contains(obj_name) {
            return Some(false);
        }
    }
    if eval_while_loading(object, bindings) == Some(false) {
        return Some(false);
    }
    None
}

fn stmts_return_jsx(stmts: &[Statement<'_>]) -> bool {
    for stmt in stmts {
        match stmt {
            Statement::ReturnStatement(r) => {
                if r.argument.as_ref().is_some_and(contains_jsx) {
                    return true;
                }
            }
            Statement::ExpressionStatement(e) => {
                if contains_jsx(&e.expression) {
                    return true;
                }
            }
            Statement::IfStatement(i) => {
                if stmt_contains_jsx_return(&i.consequent)
                    || i.alternate
                        .as_ref()
                        .is_some_and(|a| stmt_contains_jsx_return(a))
                {
                    return true;
                }
            }
            Statement::BlockStatement(b) => {
                if stmts_return_jsx(&b.body) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn stmt_contains_jsx_return(stmt: &Statement<'_>) -> bool {
    match stmt {
        Statement::ReturnStatement(r) => r.argument.as_ref().is_some_and(contains_jsx),
        Statement::BlockStatement(b) => stmts_return_jsx(&b.body),
        Statement::IfStatement(i) => {
            stmt_contains_jsx_return(&i.consequent)
                || i.alternate
                    .as_ref()
                    .is_some_and(|a| stmt_contains_jsx_return(a))
        }
        _ => false,
    }
}

fn is_empty_render(expr: &Expression<'_>) -> bool {
    match unwrap_parens(expr) {
        Expression::NullLiteral(_) => true,
        Expression::BooleanLiteral(b) => !b.value,
        Expression::StringLiteral(s) => s.value.trim().is_empty(),
        Expression::Identifier(id) => id.name.as_str() == "undefined",
        Expression::JSXFragment(frag) => frag.children.iter().all(|c| match c {
            JSXChild::Text(t) => t.value.trim().is_empty(),
            _ => false,
        }),
        _ => false,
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

fn is_query_hook_call(call: &CallExpression<'_>, extra_hooks: &HashSet<String>) -> bool {
    let name = match &call.callee {
        Expression::Identifier(id) => Some(id.name.as_str()),
        Expression::StaticMemberExpression(m) => Some(m.property.name.as_str()),
        _ => None,
    };
    let Some(name) = name else {
        return false;
    };
    DEFAULT_QUERY_HOOKS.contains(&name) || extra_hooks.contains(name)
}

fn collect_query_bindings(stmts: &[Statement<'_>], extra_hooks: &HashSet<String>) -> QueryBindings {
    let mut bindings = QueryBindings::default();
    let mut derived: HashMap<String, bool> = HashMap::new();

    for stmt in stmts {
        let Statement::VariableDeclaration(v) = stmt else {
            continue;
        };
        for decl in &v.declarations {
            let Some(init) = &decl.init else { continue };
            if let Expression::CallExpression(call) = unwrap_parens(init) {
                if is_query_hook_call(call, extra_hooks) {
                    match &decl.id.kind {
                        BindingPatternKind::BindingIdentifier(id) => {
                            bindings.result_vars.insert(id.name.to_string());
                        }
                        BindingPatternKind::ObjectPattern(obj) => {
                            for prop in &obj.properties {
                                let key = match &prop.key {
                                    PropertyKey::StaticIdentifier(id) => Some(id.name.as_str()),
                                    PropertyKey::StringLiteral(s) => Some(s.value.as_str()),
                                    _ => None,
                                };
                                let Some(key) = key else { continue };
                                let local = match &prop.value.kind {
                                    BindingPatternKind::BindingIdentifier(id) => {
                                        Some(id.name.to_string())
                                    }
                                    BindingPatternKind::AssignmentPattern(ap) => {
                                        if let BindingPatternKind::BindingIdentifier(id) =
                                            &ap.left.kind
                                        {
                                            Some(id.name.to_string())
                                        } else {
                                            None
                                        }
                                    }
                                    _ => None,
                                };
                                let Some(local) = local else { continue };
                                if LOADING_FIELDS.contains(&key) {
                                    bindings.loading_vars.insert(local);
                                } else if DATA_FIELDS.contains(&key) {
                                    bindings.data_vars.insert(local);
                                } else if key == "status" {
                                    bindings.status_vars.insert(local);
                                }
                            }
                        }
                        _ => {}
                    }
                    continue;
                }
            }
            // Derived booleans like `const ready = Boolean(data)` or `const loading = isPending || isFetching`
            if let BindingPatternKind::BindingIdentifier(id) = &decl.id.kind {
                if let Some(val) = eval_while_loading(init, &bindings) {
                    derived.insert(id.name.to_string(), val);
                }
            }
        }
    }

    for (name, val) in derived {
        if val {
            bindings.loading_vars.insert(name);
        } else {
            bindings.data_vars.insert(name);
        }
    }
    bindings
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    let opts: Options = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        Options::default()
    };

    if file_matches_ignore_in_pkg(
        ctx.rel_path,
        ctx.file,
        &ctx.project.package_root(ctx.file),
        opts.ignore.as_deref(),
    ) {
        return;
    }

    let mut extra_hooks: HashSet<String> = opts.query_hooks.into_iter().collect();
    extra_hooks.extend(opts.hooks);

    // Fast path: check if file mentions Suspense or any query hook at all
    let has_suspense = !opts.ignore_suspense && ctx.source.contains("Suspense");
    let has_query_hook = DEFAULT_QUERY_HOOKS.iter().any(|h| ctx.source.contains(h))
        || extra_hooks.iter().any(|h| ctx.source.contains(h));
    if !has_suspense && !has_query_hook {
        return;
    }

    let program = ctx.program;
    let top_bindings = collect_query_bindings(&program.body, &extra_hooks);
    let mut visitor = Visitor {
        ctx,
        extra_hooks,
        ignore_suspense: opts.ignore_suspense,
        stack: vec![top_bindings],
        fn_returns_jsx: Vec::new(),
    };
    visitor.visit_program(program);
}

struct Visitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    extra_hooks: HashSet<String>,
    ignore_suspense: bool,
    stack: Vec<QueryBindings>,
    fn_returns_jsx: Vec<bool>,
}

impl<'a, 'b, 'c> Visitor<'a, 'b, 'c> {
    fn current_bindings(&self) -> Option<&QueryBindings> {
        self.stack.last().filter(|b| !b.is_empty())
    }

    fn report(&mut self, span: oxc_span::Span, message: &str) {
        let lc = self.ctx.line_col(span.start as usize);
        self.ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: self.ctx.severity,
            file: self.ctx.file.to_path_buf(),
            line: lc.line,
            column: lc.column,
            start: span.start as usize,
            end: span.end as usize,
            message: message.to_string(),
            fix: None,
        });
    }

    fn check_early_return_if(&mut self, if_stmt: &IfStatement<'a>) {
        if !self.fn_returns_jsx.last().copied().unwrap_or(false) {
            return;
        }
        let Some(bindings) = self.current_bindings() else {
            return;
        };
        if eval_while_loading(&if_stmt.test, bindings) != Some(true) {
            return;
        }
        let returns_empty = match &if_stmt.consequent {
            Statement::ReturnStatement(r) => {
                r.argument.as_ref().is_none_or(|arg| is_empty_render(arg))
            }
            Statement::BlockStatement(b) => b.body.iter().any(|s| match s {
                Statement::ReturnStatement(r) => {
                    r.argument.as_ref().is_none_or(|arg| is_empty_render(arg))
                }
                _ => false,
            }),
            _ => false,
        };
        if returns_empty {
            self.report(
                if_stmt.span,
                "Render a skeleton placeholder while loading instead of returning nothing.",
            );
        }
    }
}

impl<'a, 'b, 'c> Visit<'a> for Visitor<'a, 'b, 'c> {
    fn visit_function(&mut self, func: &Function<'a>, flags: oxc_semantic::ScopeFlags) {
        let mut bindings = self.stack.last().cloned().unwrap_or_default();
        let returns_jsx = if let Some(b) = &func.body {
            bindings.merge(&collect_query_bindings(&b.statements, &self.extra_hooks));
            stmts_return_jsx(&b.statements)
        } else {
            false
        };
        self.stack.push(bindings);
        self.fn_returns_jsx.push(returns_jsx);
        walk::walk_function(self, func, flags);
        self.fn_returns_jsx.pop();
        self.stack.pop();
    }

    fn visit_arrow_function_expression(&mut self, arrow: &ArrowFunctionExpression<'a>) {
        let mut bindings = self.stack.last().cloned().unwrap_or_default();
        bindings.merge(&collect_query_bindings(
            &arrow.body.statements,
            &self.extra_hooks,
        ));
        let returns_jsx = stmts_return_jsx(&arrow.body.statements);
        self.stack.push(bindings);
        self.fn_returns_jsx.push(returns_jsx);
        walk::walk_arrow_function_expression(self, arrow);
        self.fn_returns_jsx.pop();
        self.stack.pop();
    }

    fn visit_if_statement(&mut self, stmt: &IfStatement<'a>) {
        self.check_early_return_if(stmt);
        walk::walk_if_statement(self, stmt);
    }

    fn visit_jsx_element(&mut self, el: &JSXElement<'a>) {
        if !self.ignore_suspense {
            let tag = jsx_name(&el.opening_element.name);
            if tag == "Suspense" || tag == "React.Suspense" {
                let fallback = attribute(&el.opening_element, "fallback");
                let empty_fallback = match fallback {
                    None => true,
                    Some(attr) => match &attr.value {
                        None => true,
                        Some(JSXAttributeValue::StringLiteral(s)) => s.value.trim().is_empty(),
                        Some(JSXAttributeValue::ExpressionContainer(c)) => c
                            .expression
                            .as_expression()
                            .is_none_or(|e| is_empty_render(e)),
                        _ => false,
                    },
                };
                if empty_fallback {
                    self.report(
                        el.opening_element.span,
                        "`<Suspense>` should provide a skeleton `fallback` instead of rendering nothing while loading.",
                    );
                }
            }
        }
        walk::walk_jsx_element(self, el);
    }

    fn visit_jsx_expression_container(
        &mut self,
        container: &oxc_ast::ast::JSXExpressionContainer<'a>,
    ) {
        if let Some(bindings) = self.current_bindings() {
            if let Some(expr) = container.expression.as_expression() {
                match unwrap_parens(expr) {
                    Expression::LogicalExpression(l) if l.operator == LogicalOperator::And => {
                        if eval_while_loading(&l.left, bindings) == Some(false)
                            && contains_jsx(&l.right)
                            && !is_overlay_jsx(&l.right)
                        {
                            self.report(
                                expr.span(),
                                "Render a skeleton placeholder while loading instead of conditionally hiding the content.",
                            );
                        }
                    }
                    Expression::ConditionalExpression(c) => {
                        match eval_while_loading(&c.test, bindings) {
                            Some(false)
                                if contains_jsx(&c.consequent)
                                    && !is_overlay_jsx(&c.consequent)
                                    && is_empty_render(&c.alternate) =>
                            {
                                self.report(
                                    expr.span(),
                                    "Render a skeleton placeholder in the loading branch instead of `null`.",
                                );
                            }
                            Some(true)
                                if is_empty_render(&c.consequent)
                                    && contains_jsx(&c.alternate)
                                    && !is_overlay_jsx(&c.alternate) =>
                            {
                                self.report(
                                    expr.span(),
                                    "Render a skeleton placeholder in the loading branch instead of `null`.",
                                );
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
        }
        walk::walk_jsx_expression_container(self, container);
    }
}
