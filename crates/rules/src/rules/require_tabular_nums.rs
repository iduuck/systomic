use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use oxc_ast::ast::{
    ArrowFunctionExpression, BinaryOperator, BindingPattern, BindingPatternKind, CallExpression,
    Declaration, Expression, Function, JSXChild, JSXElement, LogicalOperator, ObjectPropertyKind,
    PropertyKey, Statement, TSType, TSTypeName, UnaryOperator, VariableDeclarator,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use regex::Regex;
use serde::Deserialize;

use crate::JsRuleContext;
use crate::classes::{
    collect_from_jsx_attribute_checked, collect_imported_class_strings, split_classes,
};
use crate::diagnostic::Diagnostic;
use crate::helpers::jsx::{
    append_class_fix, class_attribute_of, jsx_name, may_carry_classes, unwrap_parens,
};
use crate::helpers::project_index::{ModuleSummary, TypeRefSummary, summarize_ts_type};
use crate::helpers::styles::{StyleResolver, property_key, static_style_value, to_camel_case};

pub const RULE_NAME: &str = "require-tabular-nums";

const MAX_DEPTH: usize = 10;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Options {
    components: Vec<String>,
    tabular_components: Vec<String>,
    numeric_functions: Vec<String>,
    ignore_elements: Vec<String>,
}

fn date_getter_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"^get(UTC)?(FullYear|Month|Date|Day|Hours|Minutes|Seconds|Milliseconds|Time)$",
        )
        .unwrap()
    })
}

fn is_number_function(name: &str) -> bool {
    matches!(name, "Number" | "parseInt" | "parseFloat" | "BigInt")
}

fn is_number_to_string_method(name: &str) -> bool {
    matches!(name, "toFixed" | "toPrecision" | "toExponential")
}

fn is_same_as_receiver_method(name: &str) -> bool {
    matches!(name, "toLocaleString" | "toString" | "valueOf")
}

fn is_numeric_property(name: &str) -> bool {
    matches!(name, "length" | "size" | "byteLength")
}

fn is_array_callback(name: &str) -> bool {
    matches!(
        name,
        "map" | "forEach" | "filter" | "find" | "findLast" | "some" | "every" | "flatMap"
    )
}

fn is_fc_type(name: &str) -> bool {
    matches!(name, "FC" | "FunctionComponent" | "VFC" | "VoidFunctionComponent")
}

fn is_always_numeric_binary(op: BinaryOperator) -> bool {
    matches!(
        op,
        BinaryOperator::Subtraction
            | BinaryOperator::Multiplication
            | BinaryOperator::Division
            | BinaryOperator::Remainder
            | BinaryOperator::Exponential
            | BinaryOperator::BitwiseOR
            | BinaryOperator::BitwiseAnd
            | BinaryOperator::BitwiseXOR
            | BinaryOperator::ShiftLeft
            | BinaryOperator::ShiftRight
            | BinaryOperator::ShiftRightZeroFill
    )
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    // Fast path: only files with JSX expression containers `{...}` can render numeric values
    if !ctx.source.contains('{') || !ctx.source.contains('<') {
        return;
    }

    let opts: Options = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        Options::default()
    };

    let components: HashSet<String> = opts.components.into_iter().collect();
    let tabular_components: HashSet<String> = opts.tabular_components.into_iter().collect();
    let numeric_functions: HashSet<String> = opts.numeric_functions.into_iter().collect();
    let ignore_elements: HashSet<String> = opts.ignore_elements.into_iter().collect();

    let program = ctx.program;
    let mut visitor = Visitor {
        ctx,
        components,
        tabular_components,
        numeric_functions,
        ignore_elements,
        scopes: vec![ScopeBindings::default()],
        tabular_depth: 0,
    };

    // Pre-populate top-level declarations into root scope
    visitor.collect_block_bindings(&program.body);
    visitor.visit_program(program);
}

#[derive(Debug, Default)]
struct ScopeBindings {
    /// Local variable -> inferred TypeRefSummary (if known from TS annotation / destructuring / map callback).
    var_types: HashMap<String, TypeRefSummary>,
    /// Local variable -> definitely numeric (from initializer, `useState(0)`, default `= 0`, etc.).
    numeric_vars: HashSet<String>,
    /// Local variable -> is `Intl.NumberFormat` instance.
    number_format_vars: HashSet<String>,
    /// Local function name -> returns numeric.
    numeric_fns: HashSet<String>,
}

struct Visitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    components: HashSet<String>,
    tabular_components: HashSet<String>,
    numeric_functions: HashSet<String>,
    ignore_elements: HashSet<String>,
    scopes: Vec<ScopeBindings>,
    tabular_depth: usize,
}

impl<'a, 'b, 'c> Visitor<'a, 'b, 'c> {
    fn push_scope(&mut self) {
        self.scopes.push(ScopeBindings::default());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn lookup_var_type(&self, name: &str) -> Option<TypeRefSummary> {
        for scope in self.scopes.iter().rev() {
            if let Some(ty) = scope.var_types.get(name) {
                return Some(ty.clone());
            }
        }
        None
    }

    fn is_numeric_var(&self, name: &str) -> bool {
        for scope in self.scopes.iter().rev() {
            if scope.numeric_vars.contains(name) {
                return true;
            }
            if scope.var_types.contains_key(name) {
                return false;
            }
        }
        false
    }

    fn is_number_format_var(&self, name: &str) -> bool {
        self.scopes
            .iter()
            .rev()
            .any(|s| s.number_format_vars.contains(name))
    }

    fn is_local_numeric_fn(&self, name: &str) -> bool {
        self.scopes
            .iter()
            .rev()
            .any(|s| s.numeric_fns.contains(name))
    }

    fn collect_block_bindings(&mut self, stmts: &[Statement<'_>]) {
        for stmt in stmts {
            let decl = match stmt {
                Statement::ExportNamedDeclaration(e) => e.declaration.as_ref(),
                other => other.as_declaration(),
            };
            let Some(decl) = decl else {
                continue;
            };
            match decl {
                Declaration::FunctionDeclaration(f) => {
                    if let Some(id) = &f.id {
                        if self.function_returns_numeric(f, 0) {
                            if let Some(scope) = self.scopes.last_mut() {
                                scope.numeric_fns.insert(id.name.to_string());
                            }
                        }
                    }
                }
                Declaration::VariableDeclaration(v) => {
                    for declarator in &v.declarations {
                        self.record_declarator(declarator);
                    }
                }
                _ => {}
            }
        }
    }

    fn record_declarator(&mut self, decl: &VariableDeclarator<'_>) {
        // Explicit type annotation on declarator id (e.g. `const x: number = ...` or `const { a }: Props = ...`)
        if let Some(ann) = &decl.id.type_annotation {
            let ty = summarize_ts_type(&ann.type_annotation);
            self.bind_pattern_type(&decl.id, &ty, 0);
        }

        let Some(init) = &decl.init else {
            return;
        };

        // Check `const Comp: FC<Props> = ...` (handled on function entry too)
        match &decl.id.kind {
            BindingPatternKind::BindingIdentifier(id) => {
                let name = id.name.to_string();
                if self.is_number_format_expr(init, 0) {
                    if let Some(scope) = self.scopes.last_mut() {
                        scope.number_format_vars.insert(name.clone());
                    }
                }
                if self.is_numeric_expr(init, 0) {
                    if let Some(scope) = self.scopes.last_mut() {
                        scope.numeric_vars.insert(name.clone());
                    }
                } else if let Some(ty) = self.type_of_expr(init, 0) {
                    if let Some(scope) = self.scopes.last_mut() {
                        scope.var_types.entry(name.clone()).or_insert(ty);
                    }
                }
                // Check if init is a function returning numeric
                match unwrap_parens(init) {
                    Expression::ArrowFunctionExpression(a) => {
                        if self.arrow_returns_numeric(a, 0) {
                            if let Some(scope) = self.scopes.last_mut() {
                                scope.numeric_fns.insert(name);
                            }
                        }
                    }
                    Expression::FunctionExpression(f) => {
                        if self.function_returns_numeric(f, 0) {
                            if let Some(scope) = self.scopes.last_mut() {
                                scope.numeric_fns.insert(name);
                            }
                        }
                    }
                    _ => {}
                }
            }
            BindingPatternKind::ArrayPattern(arr) => {
                // `const [count, setCount] = useState(0)` / `useState<number>()`
                if let Some(Some(first_elem)) = arr.elements.first() {
                    if let BindingPatternKind::BindingIdentifier(id) = &first_elem.kind {
                        if self.is_numeric_state_call(init, 0) {
                            if let Some(scope) = self.scopes.last_mut() {
                                scope.numeric_vars.insert(id.name.to_string());
                            }
                        }
                    }
                }
            }
            BindingPatternKind::ObjectPattern(_) => {
                if let Some(ty) = self.type_of_expr(init, 0) {
                    self.bind_pattern_type(&decl.id, &ty, 0);
                }
            }
            BindingPatternKind::AssignmentPattern(_) => {}
        }
    }

    fn bind_params(
        &mut self,
        params: &oxc_ast::ast::FormalParameters<'_>,
        fc_props_type: Option<TypeRefSummary>,
        callback_elem_type: Option<TypeRefSummary>,
    ) {
        for (idx, param) in params.items.iter().enumerate() {
            if let Some(ann) = &param.pattern.type_annotation {
                let ty = summarize_ts_type(&ann.type_annotation);
                self.bind_pattern_type(&param.pattern, &ty, 0);
            } else if idx == 0 {
                if let Some(ref ty) = fc_props_type {
                    self.bind_pattern_type(&param.pattern, ty, 0);
                } else if let Some(ref ty) = callback_elem_type {
                    self.bind_pattern_type(&param.pattern, ty, 0);
                }
            }
            self.bind_pattern_defaults(&param.pattern);
        }
    }

    fn bind_pattern_defaults(&mut self, pattern: &BindingPattern<'_>) {
        match &pattern.kind {
            BindingPatternKind::AssignmentPattern(ap) => {
                if let BindingPatternKind::BindingIdentifier(id) = &ap.left.kind {
                    if self.is_numeric_expr(&ap.right, 0) {
                        if let Some(scope) = self.scopes.last_mut() {
                            scope.numeric_vars.insert(id.name.to_string());
                        }
                    }
                } else {
                    self.bind_pattern_defaults(&ap.left);
                }
            }
            BindingPatternKind::ObjectPattern(obj) => {
                for prop in &obj.properties {
                    self.bind_pattern_defaults(&prop.value);
                }
            }
            BindingPatternKind::ArrayPattern(arr) => {
                for el in arr.elements.iter().flatten() {
                    self.bind_pattern_defaults(el);
                }
            }
            BindingPatternKind::BindingIdentifier(_) => {}
        }
    }

    fn bind_pattern_type(
        &mut self,
        pattern: &BindingPattern<'_>,
        ty: &TypeRefSummary,
        depth: usize,
    ) {
        if depth > MAX_DEPTH {
            return;
        }
        match &pattern.kind {
            BindingPatternKind::BindingIdentifier(id) => {
                if let Some(scope) = self.scopes.last_mut() {
                    scope.var_types.insert(id.name.to_string(), ty.clone());
                }
            }
            BindingPatternKind::AssignmentPattern(ap) => {
                self.bind_pattern_type(&ap.left, ty, depth + 1);
            }
            BindingPatternKind::ObjectPattern(obj) => {
                let summary = self.ctx.module_summary();
                for prop in &obj.properties {
                    let key = match &prop.key {
                        PropertyKey::StaticIdentifier(id) => Some(id.name.as_str()),
                        PropertyKey::StringLiteral(s) => Some(s.value.as_str()),
                        _ => None,
                    };
                    let Some(key) = key else { continue };
                    if let Some((_m, member_ty)) =
                        self.member_type(ty, summary, key, depth + 1)
                    {
                        self.bind_pattern_type(&prop.value, &member_ty, depth + 1);
                    }
                }
            }
            BindingPatternKind::ArrayPattern(arr) => {
                let summary = self.ctx.module_summary();
                if let Some((_m, elem_ty)) = self.element_type(ty, summary, depth + 1) {
                    for el in arr.elements.iter().flatten() {
                        self.bind_pattern_type(el, &elem_ty, depth + 1);
                    }
                }
            }
        }
    }

    fn is_numeric_state_call(&self, init: &Expression<'_>, depth: usize) -> bool {
        let Expression::CallExpression(call) = unwrap_parens(init) else {
            return false;
        };
        let is_use_state = match &call.callee {
            Expression::Identifier(id) => id.name.as_str() == "useState",
            Expression::StaticMemberExpression(m) => m.property.name.as_str() == "useState",
            _ => false,
        };
        if !is_use_state {
            return false;
        }
        if let Some(ta) = &call.type_arguments {
            if let Some(first) = ta.params.first() {
                let summary = self.ctx.module_summary();
                return self.is_numeric_type(&summarize_ts_type(first), summary, depth + 1);
            }
        }
        if let Some(arg) = call.arguments.first().and_then(|a| a.as_expression()) {
            match unwrap_parens(arg) {
                Expression::ArrowFunctionExpression(a) => {
                    return self.arrow_returns_numeric(a, depth + 1);
                }
                Expression::FunctionExpression(f) => {
                    return self.function_returns_numeric(f, depth + 1);
                }
                other => return self.is_numeric_expr(other, depth + 1),
            }
        }
        false
    }

    fn is_number_format_expr(&self, expr: &Expression<'_>, depth: usize) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        match unwrap_parens(expr) {
            Expression::NewExpression(ne) => {
                let text = &self.ctx.source
                    [ne.callee.span().start as usize..ne.callee.span().end as usize];
                text == "Intl.NumberFormat" || text == "NumberFormat"
            }
            Expression::CallExpression(call) => {
                let callee_text = &self.ctx.source
                    [call.callee.span().start as usize..call.callee.span().end as usize];
                if callee_text == "Intl.NumberFormat" || callee_text == "NumberFormat" {
                    return true;
                }
                let is_use_memo = match &call.callee {
                    Expression::Identifier(id) => id.name.as_str() == "useMemo",
                    Expression::StaticMemberExpression(m) => m.property.name.as_str() == "useMemo",
                    _ => false,
                };
                if is_use_memo {
                    if let Some(arg) = call.arguments.first().and_then(|a| a.as_expression()) {
                        if let Expression::ArrowFunctionExpression(a) = unwrap_parens(arg) {
                            if let Some(ret) = arrow_return_expr(a) {
                                return self.is_number_format_expr(ret, depth + 1);
                            }
                        }
                    }
                }
                false
            }
            Expression::Identifier(id) => self.is_number_format_var(id.name.as_str()),
            _ => false,
        }
    }

    fn function_returns_numeric(&self, f: &Function<'_>, depth: usize) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        if let Some(rt) = &f.return_type {
            let summary = self.ctx.module_summary();
            return self.is_numeric_type(
                &summarize_ts_type(&rt.type_annotation),
                summary,
                depth + 1,
            );
        }
        if let Some(body) = &f.body {
            if let Some(ret) = last_return_expr(&body.statements) {
                return self.is_numeric_expr(ret, depth + 1);
            }
        }
        false
    }

    fn arrow_returns_numeric(&self, a: &ArrowFunctionExpression<'_>, depth: usize) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        if let Some(rt) = &a.return_type {
            let summary = self.ctx.module_summary();
            return self.is_numeric_type(
                &summarize_ts_type(&rt.type_annotation),
                summary,
                depth + 1,
            );
        }
        if let Some(ret) = arrow_return_expr(a) {
            return self.is_numeric_expr(ret, depth + 1);
        }
        false
    }

    fn is_numeric_expr(&self, expr: &Expression<'_>, depth: usize) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let next = depth + 1;
        match expr {
            Expression::NumericLiteral(_) | Expression::BigIntLiteral(_) => true,
            Expression::UnaryExpression(u) => matches!(
                u.operator,
                UnaryOperator::UnaryNegation
                    | UnaryOperator::UnaryPlus
                    | UnaryOperator::BitwiseNot
            ),
            Expression::UpdateExpression(_) => true,
            Expression::BinaryExpression(b) => {
                if is_always_numeric_binary(b.operator) {
                    return true;
                }
                b.operator == BinaryOperator::Addition
                    && self.is_numeric_expr(&b.left, next)
                    && self.is_numeric_expr(&b.right, next)
            }
            Expression::ConditionalExpression(c) => {
                self.is_numeric_expr(&c.consequent, next)
                    && self.is_numeric_expr(&c.alternate, next)
            }
            Expression::LogicalExpression(l) => {
                l.operator != LogicalOperator::And
                    && self.is_numeric_expr(&l.left, next)
                    && self.is_numeric_expr(&l.right, next)
            }
            Expression::ParenthesizedExpression(p) => self.is_numeric_expr(&p.expression, next),
            Expression::TSNonNullExpression(n) => self.is_numeric_expr(&n.expression, next),
            Expression::TSSatisfiesExpression(s) => self.is_numeric_expr(&s.expression, next),
            Expression::TSAsExpression(a) => {
                let summary = self.ctx.module_summary();
                self.is_numeric_type(&summarize_ts_type(&a.type_annotation), summary, next)
            }
            Expression::Identifier(id) => {
                let name = id.name.as_str();
                if name == "Infinity" || name == "NaN" {
                    return true;
                }
                if let Some(ty) = self.lookup_var_type(name) {
                    let summary = self.ctx.module_summary();
                    if self.is_numeric_type(&ty, summary, next) {
                        return true;
                    }
                }
                self.is_numeric_var(name)
            }
            Expression::StaticMemberExpression(m) => {
                let prop = m.property.name.as_str();
                if is_numeric_property(prop) {
                    return true;
                }
                if let Expression::Identifier(obj) = unwrap_parens(&m.object) {
                    if matches!(obj.name.as_str(), "Math" | "Number") {
                        return true;
                    }
                }
                if let Some(ty) = self.type_of_expr(expr, next) {
                    let summary = self.ctx.module_summary();
                    return self.is_numeric_type(&ty, summary, next);
                }
                false
            }
            Expression::ComputedMemberExpression(_) => {
                if let Some(ty) = self.type_of_expr(expr, next) {
                    let summary = self.ctx.module_summary();
                    return self.is_numeric_type(&ty, summary, next);
                }
                false
            }
            Expression::CallExpression(call) => self.is_numeric_call(call, next),
            _ => false,
        }
    }

    fn is_numeric_call(&self, call: &CallExpression<'_>, depth: usize) -> bool {
        let callee_text = &self.ctx.source
            [call.callee.span().start as usize..call.callee.span().end as usize];
        if self.numeric_functions.contains(callee_text) {
            return true;
        }

        match &call.callee {
            Expression::Identifier(id) => {
                let name = id.name.as_str();
                if is_number_function(name) || self.numeric_functions.contains(name) {
                    return true;
                }
                if name == "useMemo" {
                    if let Some(arg) = call.arguments.first().and_then(|a| a.as_expression()) {
                        match unwrap_parens(arg) {
                            Expression::ArrowFunctionExpression(a) => {
                                return self.arrow_returns_numeric(a, depth + 1);
                            }
                            Expression::FunctionExpression(f) => {
                                return self.function_returns_numeric(f, depth + 1);
                            }
                            _ => {}
                        }
                    }
                    return false;
                }
                if self.is_local_numeric_fn(name) {
                    return true;
                }
                let current = self.ctx.module_summary();
                if let Some((_, decl)) = self.ctx.project.resolve_declaration(current, name) {
                    return decl.returns_numeric;
                }
                false
            }
            Expression::StaticMemberExpression(m) => {
                let method = m.property.name.as_str();
                if let Expression::Identifier(obj) = unwrap_parens(&m.object) {
                    if matches!(obj.name.as_str(), "Math" | "Number") {
                        return true;
                    }
                    if obj.name.as_str() == "Date" && method == "now" {
                        return true;
                    }
                    if obj.name.as_str() == "React" && method == "useMemo" {
                        if let Some(arg) = call.arguments.first().and_then(|a| a.as_expression()) {
                            if let Expression::ArrowFunctionExpression(a) = unwrap_parens(arg) {
                                return self.arrow_returns_numeric(a, depth + 1);
                            }
                        }
                    }
                }
                if self.numeric_functions.contains(method) {
                    return true;
                }
                if is_number_to_string_method(method) || date_getter_re().is_match(method) {
                    return true;
                }
                if is_same_as_receiver_method(method) {
                    return self.is_numeric_expr(&m.object, depth + 1);
                }
                if method == "format" {
                    return self.is_number_format_expr(&m.object, depth + 1);
                }
                false
            }
            _ => false,
        }
    }

    fn type_of_expr(&self, expr: &Expression<'_>, depth: usize) -> Option<TypeRefSummary> {
        if depth > MAX_DEPTH {
            return None;
        }
        match expr {
            Expression::Identifier(id) => self.lookup_var_type(id.name.as_str()),
            Expression::StaticMemberExpression(m) => {
                let obj_ty = self.type_of_expr(&m.object, depth + 1)?;
                let summary = self.ctx.module_summary();
                self.member_type(&obj_ty, summary, m.property.name.as_str(), depth + 1)
                    .map(|(_, t)| t)
            }
            Expression::ComputedMemberExpression(m) => {
                let obj_ty = self.type_of_expr(&m.object, depth + 1)?;
                let summary = self.ctx.module_summary();
                self.element_type(&obj_ty, summary, depth + 1)
                    .map(|(_, t)| t)
            }
            Expression::TSAsExpression(a) => Some(summarize_ts_type(&a.type_annotation)),
            Expression::TSNonNullExpression(n) => self.type_of_expr(&n.expression, depth + 1),
            Expression::ParenthesizedExpression(p) => self.type_of_expr(&p.expression, depth + 1),
            _ => None,
        }
    }

    fn resolve_named_type(
        &self,
        ty: &TypeRefSummary,
        module: &Arc<ModuleSummary>,
        depth: usize,
    ) -> Option<(Arc<ModuleSummary>, TypeRefSummary, Vec<String>)> {
        if depth > MAX_DEPTH {
            return None;
        }
        if let TypeRefSummary::Named(name) = ty {
            if let Some((next_mod, ts)) = self.ctx.project.resolve_type(module, name) {
                if let TypeRefSummary::Named(_) = ts.kind {
                    return self.resolve_named_type(&ts.kind, &next_mod, depth + 1);
                }
                return Some((next_mod, ts.kind, ts.extends));
            }
        }
        Some((Arc::clone(module), ty.clone(), Vec::new()))
    }

    fn member_type(
        &self,
        ty: &TypeRefSummary,
        module: &Arc<ModuleSummary>,
        key: &str,
        depth: usize,
    ) -> Option<(Arc<ModuleSummary>, TypeRefSummary)> {
        if depth > MAX_DEPTH {
            return None;
        }
        let (res_mod, res_ty, extends) = self.resolve_named_type(ty, module, depth + 1)?;
        match res_ty {
            TypeRefSummary::Object(fields) => {
                if let Some(found) = fields.get(key) {
                    return Some((res_mod, found.clone()));
                }
                for base in extends {
                    if let Some(hit) = self.member_type(
                        &TypeRefSummary::Named(base),
                        &res_mod,
                        key,
                        depth + 1,
                    ) {
                        return Some(hit);
                    }
                }
                None
            }
            TypeRefSummary::Union(parts) | TypeRefSummary::Intersection(parts) => {
                for part in parts {
                    if let Some(hit) = self.member_type(&part, &res_mod, key, depth + 1) {
                        return Some(hit);
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn element_type(
        &self,
        ty: &TypeRefSummary,
        module: &Arc<ModuleSummary>,
        depth: usize,
    ) -> Option<(Arc<ModuleSummary>, TypeRefSummary)> {
        if depth > MAX_DEPTH {
            return None;
        }
        let (res_mod, res_ty, _) = self.resolve_named_type(ty, module, depth + 1)?;
        match res_ty {
            TypeRefSummary::Array(inner) => Some((res_mod, *inner)),
            _ => None,
        }
    }

    fn is_numeric_type(
        &self,
        ty: &TypeRefSummary,
        module: &Arc<ModuleSummary>,
        depth: usize,
    ) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        match ty {
            TypeRefSummary::Numeric => true,
            TypeRefSummary::Union(parts) => {
                let non_null: Vec<_> = parts
                    .iter()
                    .filter(|p| !matches!(p, TypeRefSummary::Nullish))
                    .collect();
                !non_null.is_empty()
                    && non_null
                        .iter()
                        .all(|p| self.is_numeric_type(p, module, depth + 1))
            }
            TypeRefSummary::Named(name) => {
                if let Some((next_mod, ts)) = self.ctx.project.resolve_type(module, name) {
                    return self.is_numeric_type(&ts.kind, &next_mod, depth + 1);
                }
                false
            }
            _ => false,
        }
    }

    fn element_has_tabular_nums(&self, el: &JSXElement<'a>, tag: &str) -> bool {
        if self.tabular_components.contains(tag) {
            return true;
        }
        let opening = &el.opening_element;
        let styles: &StyleResolver<'_, '_> = self.ctx.styles();
        let class_attr = class_attribute_of(opening, &self.ctx.styling.class_attributes);
        if may_carry_classes(opening, class_attr, styles) {
            return true;
        }

        if let Some(attr) = class_attr {
            let mut lits = Vec::new();
            let has_unresolved = collect_from_jsx_attribute_checked(
                self.ctx.source,
                attr,
                &self.ctx.styling.class_helpers,
                Some(self.ctx.consts()),
                &mut lits,
            );
            let mut imported = Vec::new();
            let resolved_import = collect_imported_class_strings(
                attr,
                &self.ctx.styling.class_helpers,
                self.ctx.module_summary(),
                self.ctx.project,
                &mut imported,
            );
            for lit in &lits {
                for tok in split_classes(&lit.value) {
                    if matches!(
                        tok.utility,
                        "tabular-nums"
                            | "normal-nums"
                            | "[font-variant-numeric:tabular-nums]"
                            | "[font-variant-numeric:normal]"
                    ) {
                        return true;
                    }
                }
            }
            for (_, _, val) in &imported {
                for tok in split_classes(val) {
                    if matches!(
                        tok.utility,
                        "tabular-nums"
                            | "normal-nums"
                            | "[font-variant-numeric:tabular-nums]"
                            | "[font-variant-numeric:normal]"
                    ) {
                        return true;
                    }
                }
            }
            let mut resolved_css_module = false;
            let sheets = self.ctx.stylesheets();
            if !sheets.is_empty() {
                let matches = sheets.lookup_for_class_attr(
                    self.ctx.source,
                    attr,
                    &self.ctx.styling.class_helpers,
                    Some(self.ctx.consts()),
                    self.ctx.project,
                );
                resolved_css_module = matches.has_css_module_ref;
                for rule in &matches.rules {
                    for apply in &rule.applies {
                        for tok in split_classes(&apply.params) {
                            if matches!(
                                tok.utility,
                                "tabular-nums"
                                    | "normal-nums"
                                    | "[font-variant-numeric:tabular-nums]"
                                    | "[font-variant-numeric:normal]"
                            ) {
                                return true;
                            }
                        }
                    }
                    for decl in &rule.decls {
                        let prop = decl.prop.to_ascii_lowercase();
                        if (prop == "font-variant-numeric"
                            && (decl.value.contains("tabular-nums") || decl.value.contains("normal")))
                            || (prop == "font-feature-settings" && decl.value.contains("tnum"))
                        {
                            return true;
                        }
                    }
                }
            }
            if has_unresolved && !resolved_import && !resolved_css_module {
                return true;
            }
        }

        for obj in styles.objects_of_element(opening, &self.ctx.styling.style_attributes) {
            for prop in &obj.properties {
                let ObjectPropertyKind::ObjectProperty(p) = prop else {
                    continue;
                };
                if let Some(key) = property_key(p) {
                    let camel = to_camel_case(&key);
                    if (camel == "fontVariantNumeric"
                        && static_style_value(&p.value)
                            .is_some_and(|v| v.contains("tabular-nums") || v.contains("normal")))
                        || (camel == "fontFeatureSettings"
                            && static_style_value(&p.value).is_some_and(|v| v.contains("tnum")))
                    {
                        return true;
                    }
                }
            }
        }

        false
    }
}

fn arrow_return_expr<'a, 'e>(a: &'e ArrowFunctionExpression<'a>) -> Option<&'e Expression<'a>> {
    if a.expression {
        if let Some(Statement::ExpressionStatement(e)) = a.body.statements.first() {
            return Some(&e.expression);
        }
    }
    last_return_expr(&a.body.statements)
}

fn last_return_expr<'a, 'e>(stmts: &'e [Statement<'a>]) -> Option<&'e Expression<'a>> {
    for stmt in stmts.iter().rev() {
        if let Statement::ReturnStatement(r) = stmt {
            return r.argument.as_ref();
        }
    }
    None
}

fn extract_fc_props_type(decl: &VariableDeclarator<'_>) -> Option<TypeRefSummary> {
    let ann = decl.id.type_annotation.as_ref()?;
    let TSType::TSTypeReference(tr) = &ann.type_annotation else {
        return None;
    };
    let name = match &tr.type_name {
        TSTypeName::IdentifierReference(id) => id.name.as_str(),
        TSTypeName::QualifiedName(q) => q.right.name.as_str(),
        _ => return None,
    };
    if !is_fc_type(name) {
        return None;
    }
    let first = tr.type_arguments.as_ref()?.params.first()?;
    Some(summarize_ts_type(first))
}

impl<'a, 'b, 'c> Visit<'a> for Visitor<'a, 'b, 'c> {
    fn visit_function(&mut self, func: &Function<'a>, flags: oxc_semantic::ScopeFlags) {
        self.push_scope();
        self.bind_params(&func.params, None, None);
        if let Some(body) = &func.body {
            self.collect_block_bindings(&body.statements);
        }
        walk::walk_function(self, func, flags);
        self.pop_scope();
    }

    fn visit_variable_declarator(&mut self, decl: &VariableDeclarator<'a>) {
        // Special-case `const Comp: FC<Props> = ({ count }) => ...`
        if let Some(fc_props) = extract_fc_props_type(decl) {
            if let Some(init) = &decl.init {
                if let Expression::ArrowFunctionExpression(arrow) = unwrap_parens(init) {
                    self.push_scope();
                    self.bind_params(&arrow.params, Some(fc_props), None);
                    self.collect_block_bindings(&arrow.body.statements);
                    walk::walk_arrow_function_expression(self, arrow);
                    self.pop_scope();
                    return;
                }
            }
        }
        walk::walk_variable_declarator(self, decl);
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        // Special-case `items.map((item) => ...)` to propagate array element type
        if let Expression::StaticMemberExpression(m) = &call.callee {
            if is_array_callback(m.property.name.as_str()) {
                if let Some(arr_ty) = self.type_of_expr(&m.object, 0) {
                    let summary = self.ctx.module_summary();
                    if let Some((_, elem_ty)) = self.element_type(&arr_ty, summary, 0) {
                        if let Some(arg) = call.arguments.first().and_then(|a| a.as_expression()) {
                            if let Expression::ArrowFunctionExpression(arrow) = unwrap_parens(arg) {
                                self.visit_expression(&call.callee);
                                self.push_scope();
                                self.bind_params(&arrow.params, None, Some(elem_ty));
                                self.collect_block_bindings(&arrow.body.statements);
                                walk::walk_arrow_function_expression(self, arrow);
                                self.pop_scope();
                                return;
                            }
                        }
                    }
                }
            }
        }
        walk::walk_call_expression(self, call);
    }

    fn visit_arrow_function_expression(&mut self, arrow: &ArrowFunctionExpression<'a>) {
        self.push_scope();
        self.bind_params(&arrow.params, None, None);
        self.collect_block_bindings(&arrow.body.statements);
        walk::walk_arrow_function_expression(self, arrow);
        self.pop_scope();
    }

    fn visit_jsx_element(&mut self, el: &JSXElement<'a>) {
        let tag = jsx_name(&el.opening_element.name);
        let is_checked_tag =
            tag.starts_with(|c: char| c.is_ascii_lowercase()) || self.components.contains(&tag);
        let ignored = self.ignore_elements.contains(&tag);
        let sets_tabular = self.tabular_depth > 0 || self.element_has_tabular_nums(el, &tag);

        if is_checked_tag && !ignored && !sets_tabular {
            // Match `src/rules/tabular-nums.ts`: only flag elements that SOLELY show a number
            // (no alphabetic letters in sibling text, no nested JSX elements, and ALL expression children numeric).
            let mut expr_count = 0usize;
            let mut candidate = true;
            for child in &el.children {
                match child {
                    JSXChild::Text(t) => {
                        if t.value.chars().any(char::is_alphabetic) {
                            candidate = false;
                            break;
                        }
                    }
                    JSXChild::ExpressionContainer(c) => {
                        if let Some(expr) = c.expression.as_expression() {
                            expr_count += 1;
                            if !self.is_numeric_expr(expr, 0) {
                                candidate = false;
                                break;
                            }
                        }
                    }
                    _ => {
                        candidate = false;
                        break;
                    }
                }
            }

            if candidate && expr_count > 0 {
                let opening = &el.opening_element;
                let span = opening.span();
                let lc = self.ctx.line_col(span.start as usize);
                let class_attr = class_attribute_of(opening, &self.ctx.styling.class_attributes);
                let fix = append_class_fix(
                    opening,
                    class_attr,
                    &self.ctx.styling.class_attributes,
                    "tabular-nums",
                );
                self.ctx.diagnostics.push(Diagnostic {
                    rule: RULE_NAME.to_string(),
                    severity: self.ctx.severity,
                    file: self.ctx.file.to_path_buf(),
                    line: lc.line,
                    column: lc.column,
                    start: span.start as usize,
                    end: span.end as usize,
                    message: "Numeric output should use `tabular-nums` (`font-variant-numeric: tabular-nums`) so digits don't jitter when values change.".to_string(),
                    fix,
                });
            }
        }

        let prev = self.tabular_depth;
        if sets_tabular {
            self.tabular_depth += 1;
        }
        walk::walk_jsx_element(self, el);
        self.tabular_depth = prev;
    }
}
