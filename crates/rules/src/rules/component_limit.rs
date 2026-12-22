//! `component-limit`: components rendered more often in one render scope than allowed by
//! `@systomic-max <n> [when <prop>=<value>...]` or the `limits` option.
//!
//! Counting walks each render scope (component, top-level function, or the file itself) as a
//! control-flow tree: siblings, `&&`, fragments and arrays add up, while exclusive branches
//! (`?:`, `||` / `??`, `if` / `else`, early returns, `switch` cases, `try` / `catch`) take the
//! larger side per limit.

use std::collections::{BTreeMap, HashMap, HashSet};

use oxc_ast::ast::{
    ArrowFunctionExpression, BindingPatternKind, CallExpression, Class, ConditionalExpression,
    Expression, ForStatementLeft, Function, FunctionBody, JSXAttributeItem, JSXAttributeName,
    JSXAttributeValue, JSXElement, JSXElementName, JSXMemberExpressionObject, JSXOpeningElement,
    LogicalExpression, LogicalOperator, MethodDefinition, ObjectProperty, PropertyDefinition,
    PropertyKey, Statement, VariableDeclarator,
};
use oxc_ast_visit::{Visit, walk};
use oxc_semantic::ScopeFlags;
use oxc_span::Span;
use serde::Deserialize;
use serde_json::Value;

use crate::JsRuleContext;
use crate::diagnostic::Diagnostic;
use crate::helpers::annotations::comment_tag_lines;
use crate::helpers::jsx::unwrap_parens;

pub const RULE_NAME: &str = "component-limit";
const MAX_TAG: &str = "@systomic-max";

// ---------------------------------------------------------------------------------------------
// Options and annotations
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Constraint {
    Many(Vec<Value>),
    One(Value),
}

#[derive(Debug, Deserialize)]
struct LimitConfig {
    max: u64,
    #[serde(default)]
    when: Option<serde_json::Map<String, Value>>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum LimitEntry {
    Max(u64),
    One(LimitConfig),
    Many(Vec<LimitConfig>),
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Options {
    limits: HashMap<String, LimitEntry>,
}

#[derive(Debug, Clone)]
struct Limit {
    max: usize,
    /// Prop to allowed static values (stringified); empty for an unconditional limit.
    when: Vec<(String, Vec<String>)>,
    /// The condition as written for messages: `variant=primary`.
    label: String,
}

fn condition_label(when: &[(String, Vec<String>)]) -> String {
    when.iter()
        .map(|(prop, values)| format!("{prop}={}", values.join("|")))
        .collect::<Vec<_>>()
        .join(" ")
}

fn limit(max: usize, when: Vec<(String, Vec<String>)>) -> Limit {
    let label = condition_label(&when);
    Limit { max, when, label }
}

/// JS `String(value)` for config primitives.
fn value_string(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => n.as_f64().map(number_string),
        _ => None,
    }
}

fn number_string(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e21 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn from_config(entry: &LimitEntry) -> Vec<Limit> {
    let one = |cfg: &LimitConfig| {
        let mut when = Vec::new();
        if let Some(map) = &cfg.when {
            for (prop, raw) in map {
                let constraint: Constraint =
                    serde_json::from_value(raw.clone()).unwrap_or(Constraint::Many(Vec::new()));
                let values: Vec<String> = match constraint {
                    Constraint::One(v) => value_string(&v).into_iter().collect(),
                    Constraint::Many(vs) => vs.iter().filter_map(value_string).collect(),
                };
                when.push((prop.clone(), values));
            }
        }
        limit(cfg.max as usize, when)
    };
    match entry {
        LimitEntry::Max(max) => vec![limit(*max as usize, Vec::new())],
        LimitEntry::One(cfg) => vec![one(cfg)],
        LimitEntry::Many(list) => list.iter().map(one).collect(),
    }
}

fn is_prop_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == ':' || c == '-')
}

/// `variant=primary`, `size=lg|xl`, `primary` (= `primary=true`). All tokens must match.
fn parse_conditions(text: &str) -> Option<Vec<(String, Vec<String>)>> {
    let mut when: Vec<(String, Vec<String>)> = Vec::new();
    for token in text
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|t| !t.is_empty())
    {
        let (prop, values) = match token.split_once('=') {
            Some((prop, values)) => (prop, values),
            None => (token, "true"),
        };
        if !is_prop_name(prop) || values.is_empty() {
            return None;
        }
        let values: Vec<String> = values.split('|').map(ToString::to_string).collect();
        if let Some(existing) = when.iter_mut().find(|(p, _)| p == prop) {
            existing.1 = values;
        } else {
            when.push((prop.to_string(), values));
        }
    }
    Some(when)
}

/// `1`, `1 when variant=primary`, `1 when:variant=primary`.
fn parse_tag_line(line: &str) -> Option<Limit> {
    let line = line.trim();
    let digits_end = line
        .char_indices()
        .find(|(_, c)| !c.is_ascii_digit())
        .map_or(line.len(), |(i, _)| i);
    if digits_end == 0 {
        return None;
    }
    let max: usize = line[..digits_end].parse().ok()?;
    let rest = &line[digits_end..];
    if rest.is_empty() {
        return Some(limit(max, Vec::new()));
    }
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = rest.trim_start().strip_prefix("when")?;
    let conditions = if let Some(r) = rest.strip_prefix(':') {
        r
    } else if rest.starts_with(char::is_whitespace) {
        rest.trim_start()
    } else {
        return None;
    };
    if conditions.trim().is_empty() {
        return None;
    }
    Some(limit(max, parse_conditions(conditions)?))
}

// ---------------------------------------------------------------------------------------------
// Counting
// ---------------------------------------------------------------------------------------------

/// Matched elements per limit index, along one render path.
type Counts = BTreeMap<usize, Vec<Span>>;

#[derive(Clone, Default)]
struct Flow {
    fall: Option<Counts>,
    exits: Option<Counts>,
    breaks: Option<Counts>,
}

impl Flow {
    fn fall(counts: Counts) -> Self {
        Self {
            fall: Some(counts),
            exits: None,
            breaks: None,
        }
    }
}

/// Elements rendered together: lists are joined.
fn sum(a: &Counts, b: &Counts) -> Counts {
    if a.is_empty() {
        return b.clone();
    }
    let mut out = a.clone();
    for (key, nodes) in b {
        out.entry(*key).or_default().extend(nodes.iter().copied());
    }
    out
}

/// Mutually exclusive branches: per limit, the branch that renders the most.
fn max(a: Option<&Counts>, b: Option<&Counts>) -> Option<Counts> {
    match (a, b) {
        (None, None) => None,
        (Some(a), None) => Some(a.clone()),
        (None, Some(b)) => Some(b.clone()),
        (Some(a), Some(b)) => {
            let mut out = a.clone();
            for (key, nodes) in b {
                if nodes.len() > out.get(key).map_or(0, Vec::len) {
                    out.insert(*key, nodes.clone());
                }
            }
            Some(out)
        }
    }
}

fn max_owned(a: Option<Counts>, b: Option<Counts>) -> Option<Counts> {
    max(a.as_ref(), b.as_ref())
}

fn sum_opt(a: &Counts, b: Option<&Counts>) -> Option<Counts> {
    b.map(|b| sum(a, b))
}

// ---------------------------------------------------------------------------------------------
// Scopes
// ---------------------------------------------------------------------------------------------

type FnKey = (u32, u32);

#[derive(Debug, Clone)]
struct FnInfo {
    root: bool,
    name: Option<String>,
}

fn is_component_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
}

fn is_wrapper_call(call: &CallExpression<'_>) -> bool {
    match unwrap_parens(&call.callee) {
        Expression::Identifier(id) => matches!(id.name.as_str(), "memo" | "forwardRef"),
        Expression::StaticMemberExpression(m) => {
            matches!(m.property.name.as_str(), "memo" | "forwardRef")
        }
        _ => false,
    }
}

/// The function an initializer defines, through parentheses, TS casts and `memo` / `forwardRef`.
/// Returns its key and whether a wrapper call was crossed.
fn defined_function(expr: &Expression<'_>) -> Option<(FnKey, bool)> {
    let mut wrapped = false;
    let mut cur = unwrap_parens(expr);
    loop {
        match cur {
            Expression::CallExpression(call) if is_wrapper_call(call) => {
                let arg = call.arguments.first()?.as_expression()?;
                wrapped = true;
                cur = unwrap_parens(arg);
            }
            Expression::FunctionExpression(f) => {
                return Some(((f.span.start, f.span.end), wrapped));
            }
            Expression::ArrowFunctionExpression(a) => {
                return Some(((a.span.start, a.span.end), wrapped));
            }
            _ => return None,
        }
    }
}

fn property_key_name(key: &PropertyKey<'_>) -> Option<String> {
    match key {
        PropertyKey::StaticIdentifier(id) => Some(id.name.to_string()),
        _ => None,
    }
}

/// Decides, for every function, whether it starts its own render scope and what it is called.
#[derive(Default)]
struct ScopeCollector {
    depth: usize,
    bindings: HashMap<FnKey, String>,
    wrapped: HashSet<FnKey>,
    infos: HashMap<FnKey, FnInfo>,
}

impl ScopeCollector {
    fn bind(&mut self, name: String, init: &Expression<'_>) {
        if let Some((key, wrapped)) = defined_function(init) {
            self.bindings.insert(key, name);
            if wrapped {
                self.wrapped.insert(key);
            }
        }
    }

    fn record(&mut self, key: FnKey, own: Option<&str>) {
        let binding = self.bindings.get(&key).cloned();
        let component =
            binding.as_deref().is_some_and(is_component_name) || own.is_some_and(is_component_name);
        let root = self.depth == 0 || component || self.wrapped.contains(&key);
        let name = binding.or_else(|| own.map(ToString::to_string));
        self.infos.insert(key, FnInfo { root, name });
    }
}

impl<'a> Visit<'a> for ScopeCollector {
    fn visit_variable_declarator(&mut self, it: &VariableDeclarator<'a>) {
        if let (BindingPatternKind::BindingIdentifier(id), Some(init)) = (&it.id.kind, &it.init) {
            self.bind(id.name.to_string(), init);
        }
        walk::walk_variable_declarator(self, it);
    }

    fn visit_object_property(&mut self, it: &ObjectProperty<'a>) {
        if let Some(name) = property_key_name(&it.key) {
            self.bind(name, &it.value);
        }
        walk::walk_object_property(self, it);
    }

    fn visit_property_definition(&mut self, it: &PropertyDefinition<'a>) {
        if let (Some(name), Some(value)) = (property_key_name(&it.key), &it.value) {
            self.bind(name, value);
        }
        walk::walk_property_definition(self, it);
    }

    fn visit_method_definition(&mut self, it: &MethodDefinition<'a>) {
        if let Some(name) = property_key_name(&it.key) {
            self.bindings
                .insert((it.value.span.start, it.value.span.end), name);
        }
        walk::walk_method_definition(self, it);
    }

    fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
        // `export default memo(() => …)`, `forwardRef(function render() {})` without a binding.
        if is_wrapper_call(it) {
            if let Some(arg) = it.arguments.first().and_then(|a| a.as_expression()) {
                let mut cur = unwrap_parens(arg);
                loop {
                    match cur {
                        Expression::CallExpression(inner) if is_wrapper_call(inner) => {
                            match inner.arguments.first().and_then(|a| a.as_expression()) {
                                Some(next) => cur = unwrap_parens(next),
                                None => break,
                            }
                        }
                        Expression::FunctionExpression(f) => {
                            self.wrapped.insert((f.span.start, f.span.end));
                            break;
                        }
                        Expression::ArrowFunctionExpression(a) => {
                            self.wrapped.insert((a.span.start, a.span.end));
                            break;
                        }
                        _ => break,
                    }
                }
            }
        }
        walk::walk_call_expression(self, it);
    }

    fn visit_function(&mut self, it: &Function<'a>, flags: ScopeFlags) {
        let own = it.id.as_ref().map(|id| id.name.as_str());
        self.record((it.span.start, it.span.end), own);
        self.depth += 1;
        walk::walk_function(self, it, flags);
        self.depth -= 1;
    }

    fn visit_arrow_function_expression(&mut self, it: &ArrowFunctionExpression<'a>) {
        self.record((it.span.start, it.span.end), None);
        self.depth += 1;
        walk::walk_arrow_function_expression(self, it);
        self.depth -= 1;
    }
}

// ---------------------------------------------------------------------------------------------
// Element names and matching
// ---------------------------------------------------------------------------------------------

struct ElementName {
    local: String,
    /// Root mapped to its imported name; used for `limits` and messages.
    canonical: String,
    /// Identity of the component: aliases of one import share it, and so share one counter.
    key: String,
}

fn member_path(name: &JSXElementName<'_>) -> Vec<String> {
    fn object(obj: &JSXMemberExpressionObject<'_>, out: &mut Vec<String>) {
        match obj {
            JSXMemberExpressionObject::IdentifierReference(id) => out.push(id.name.to_string()),
            JSXMemberExpressionObject::MemberExpression(m) => {
                object(&m.object, out);
                out.push(m.property.name.to_string());
            }
            JSXMemberExpressionObject::ThisExpression(_) => out.push("this".to_string()),
        }
    }
    match name {
        JSXElementName::Identifier(id) => vec![id.name.to_string()],
        JSXElementName::IdentifierReference(id) => vec![id.name.to_string()],
        JSXElementName::NamespacedName(ns) => {
            vec![format!("{}:{}", ns.namespace.name, ns.name.name)]
        }
        JSXElementName::MemberExpression(m) => {
            let mut out = Vec::new();
            object(&m.object, &mut out);
            out.push(m.property.name.to_string());
            out
        }
        JSXElementName::ThisExpression(_) => vec!["this".to_string()],
    }
}

enum Static {
    Missing,
    Unknown,
    Value(String),
}

/// Static value of an attribute: string / number / boolean literals, `"true"` for shorthand.
fn static_value(value: Option<&JSXAttributeValue<'_>>) -> Static {
    let Some(value) = value else {
        return Static::Value("true".to_string());
    };
    match value {
        JSXAttributeValue::StringLiteral(s) => Static::Value(s.value.to_string()),
        JSXAttributeValue::ExpressionContainer(c) => {
            let Some(expr) = c.expression.as_expression() else {
                return Static::Unknown;
            };
            match unwrap_parens(expr) {
                Expression::StringLiteral(s) => Static::Value(s.value.to_string()),
                Expression::NumericLiteral(n) => Static::Value(number_string(n.value)),
                Expression::BooleanLiteral(b) => Static::Value(b.value.to_string()),
                Expression::TemplateLiteral(t) if t.expressions.is_empty() => t
                    .quasis
                    .first()
                    .and_then(|q| q.value.cooked.as_ref())
                    .map_or(Static::Unknown, |c| Static::Value(c.to_string())),
                _ => Static::Unknown,
            }
        }
        _ => Static::Unknown,
    }
}

/// Whether every `when` prop is set to an allowed static value. Dynamic values and spreads that may
/// override the prop never match, so they can't cause false positives.
fn matches_when(el: &JSXOpeningElement<'_>, when: &[(String, Vec<String>)]) -> bool {
    for (prop, values) in when {
        let mut value = Static::Missing;
        for item in &el.attributes {
            match item {
                // A spread may set or override the prop; an explicit attribute after it wins again.
                JSXAttributeItem::SpreadAttribute(_) => value = Static::Unknown,
                JSXAttributeItem::Attribute(attr) => {
                    if let JSXAttributeName::Identifier(id) = &attr.name {
                        if id.name.as_str() == prop {
                            value = static_value(attr.value.as_ref());
                        }
                    }
                }
            }
        }
        match value {
            Static::Value(v) if values.contains(&v) => {}
            _ => return false,
        }
    }
    true
}

// ---------------------------------------------------------------------------------------------
// Analyzer
// ---------------------------------------------------------------------------------------------

struct Analyzer<'c, 'a, 'b> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    configured: HashMap<String, Vec<Limit>>,
    scopes: HashMap<FnKey, FnInfo>,
    limits: Vec<(String, Limit)>,
    by_key: HashMap<String, Vec<usize>>,
    names: HashMap<String, ElementName>,
}

impl<'c, 'a, 'b> Analyzer<'c, 'a, 'b> {
    fn element_name(&mut self, path: Vec<String>) -> &ElementName {
        let local = path.join(".");
        if !self.names.contains_key(&local) {
            let root = path[0].clone();
            let rest = &path[1..];
            let summary = self.ctx.module_summary();
            let name = match summary.imports.get(&root) {
                None => ElementName {
                    canonical: local.clone(),
                    key: format!("local\0{local}"),
                    local: local.clone(),
                },
                Some(binding) => {
                    // Key by the resolved file when possible, so `./ui` and `@/ui` agree.
                    let target = self
                        .ctx
                        .project
                        .resolve_path(self.ctx.file, &binding.source)
                        .map_or_else(
                            || binding.source.clone(),
                            |p| p.to_string_lossy().to_string(),
                        );
                    let members: Vec<String> = if binding.is_namespace {
                        rest.to_vec()
                    } else {
                        std::iter::once(binding.imported.clone())
                            .chain(rest.iter().cloned())
                            .collect()
                    };
                    let canonical = if binding.imported == "default" || members.is_empty() {
                        local.clone()
                    } else {
                        members.join(".")
                    };
                    ElementName {
                        canonical,
                        key: format!("import\0{target}\0{}", members.join(".")),
                        local: local.clone(),
                    }
                }
            };
            self.names.insert(local.clone(), name);
        }
        &self.names[&local]
    }

    fn limits_of(&mut self, name: &JSXElementName<'_>) -> Vec<usize> {
        let is_identifier = matches!(
            name,
            JSXElementName::Identifier(_) | JSXElementName::IdentifierReference(_)
        );
        let element = self.element_name(member_path(name));
        let (local, canonical, key) = (
            element.local.clone(),
            element.canonical.clone(),
            element.key.clone(),
        );
        if let Some(cached) = self.by_key.get(&key) {
            return cached.clone();
        }
        let mut found = self
            .configured
            .get(&canonical)
            .or_else(|| self.configured.get(&local))
            .cloned();
        if found.is_none() && is_identifier && is_component_name(&local) {
            let summary = self.ctx.module_summary();
            if let Some((_, decl)) = self.ctx.project.resolve_declaration(summary, &local) {
                if let Some(comment) = &decl.comment {
                    let lines = comment_tag_lines(comment, MAX_TAG);
                    if !lines.is_empty() {
                        found = Some(lines.iter().filter_map(|l| parse_tag_line(l)).collect());
                    }
                }
            }
        }
        let indexes: Vec<usize> = found
            .unwrap_or_default()
            .into_iter()
            .map(|limit| {
                self.limits.push((canonical.clone(), limit));
                self.limits.len() - 1
            })
            .collect();
        self.by_key.insert(key, indexes.clone());
        indexes
    }

    fn own_matches(&mut self, el: &JSXElement<'_>) -> Vec<usize> {
        let name = &el.opening_element.name;
        let first = member_path(name);
        if first
            .first()
            .is_none_or(|n| !n.starts_with(|c: char| c.is_ascii_uppercase()))
            && first.len() == 1
            && !self.configured.contains_key(&first[0])
        {
            // Intrinsic elements (`<div>`) only count when configured by name.
            return Vec::new();
        }
        self.limits_of(name)
            .into_iter()
            .filter(|&i| {
                let when = &self.limits[i].1.when;
                when.is_empty() || matches_when(&el.opening_element, when)
            })
            .collect()
    }

    fn is_root(&self, key: FnKey) -> bool {
        self.scopes.get(&key).is_some_and(|i| i.root)
    }

    fn expr<'x>(&mut self, expr: &Expression<'x>) -> Counts {
        let mut v = Counter {
            an: self,
            counts: Counts::new(),
        };
        v.visit_expression(expr);
        v.counts
    }

    fn function_body<'x>(&mut self, body: &FunctionBody<'x>) -> Counts {
        let flow = self.statements(&body.statements);
        max_owned(max_owned(flow.fall, flow.exits), flow.breaks).unwrap_or_default()
    }

    /// A statement list: earlier statements add to every later path, `return` ends a path.
    fn statements<'x>(&mut self, list: &[Statement<'x>]) -> Flow {
        let mut fall: Option<Counts> = Some(Counts::new());
        let mut exits: Option<Counts> = None;
        let mut breaks: Option<Counts> = None;
        for stmt in list {
            let Some(before) = fall.take() else {
                break;
            };
            let flow = self.statement(stmt);
            if let Some(e) = &flow.exits {
                exits = max_owned(exits, Some(sum(&before, e)));
            }
            if let Some(b) = &flow.breaks {
                breaks = max_owned(breaks, Some(sum(&before, b)));
            }
            fall = flow.fall.map(|f| sum(&before, &f));
        }
        Flow {
            fall,
            exits,
            breaks,
        }
    }

    fn statement<'x>(&mut self, stmt: &Statement<'x>) -> Flow {
        match stmt {
            Statement::BlockStatement(b) => self.statements(&b.body),
            Statement::ReturnStatement(r) => Flow {
                fall: None,
                exits: Some(
                    r.argument
                        .as_ref()
                        .map(|a| self.expr(a))
                        .unwrap_or_default(),
                ),
                breaks: None,
            },
            Statement::ThrowStatement(_) => Flow::default(),
            Statement::BreakStatement(_) | Statement::ContinueStatement(_) => Flow {
                fall: None,
                exits: None,
                breaks: Some(Counts::new()),
            },
            Statement::LabeledStatement(l) => self.statement(&l.body),
            Statement::IfStatement(i) => {
                let test = self.expr(&i.test);
                let consequent = self.statement(&i.consequent);
                let alternate = match &i.alternate {
                    Some(alt) => self.statement(alt),
                    None => Flow::fall(Counts::new()),
                };
                Flow {
                    fall: max(consequent.fall.as_ref(), alternate.fall.as_ref())
                        .map(|c| sum(&test, &c)),
                    exits: max(consequent.exits.as_ref(), alternate.exits.as_ref())
                        .map(|c| sum(&test, &c)),
                    breaks: max(consequent.breaks.as_ref(), alternate.breaks.as_ref())
                        .map(|c| sum(&test, &c)),
                }
            }
            Statement::SwitchStatement(s) => {
                let discriminant = self.expr(&s.discriminant);
                let has_default = s.cases.iter().any(|c| c.test.is_none());
                let mut fall: Option<Counts> = if has_default {
                    None
                } else {
                    Some(Counts::new())
                };
                let mut exits: Option<Counts> = None;
                for case in &s.cases {
                    if case.consequent.is_empty() {
                        continue;
                    }
                    let flow = self.statements(&case.consequent);
                    // `break` leaves the switch; a case without one is treated the same.
                    fall = max_owned(fall, max_owned(flow.fall, flow.breaks));
                    exits = max_owned(exits, flow.exits);
                }
                Flow {
                    fall: fall.map(|c| sum(&discriminant, &c)),
                    exits: exits.map(|c| sum(&discriminant, &c)),
                    breaks: None,
                }
            }
            Statement::ForStatement(f) => {
                let mut head = Counts::new();
                if let Some(init) = &f.init {
                    let mut v = Counter {
                        an: self,
                        counts: Counts::new(),
                    };
                    v.visit_for_statement_init(init);
                    head = sum(&head, &v.counts);
                }
                if let Some(test) = &f.test {
                    head = sum(&head, &self.expr(test));
                }
                if let Some(update) = &f.update {
                    head = sum(&head, &self.expr(update));
                }
                self.loop_flow(head, &f.body)
            }
            Statement::ForInStatement(f) => {
                let head = self.loop_head(&f.left, &f.right);
                self.loop_flow(head, &f.body)
            }
            Statement::ForOfStatement(f) => {
                let head = self.loop_head(&f.left, &f.right);
                self.loop_flow(head, &f.body)
            }
            Statement::WhileStatement(w) => {
                let head = self.expr(&w.test);
                self.loop_flow(head, &w.body)
            }
            Statement::DoWhileStatement(w) => {
                let head = self.expr(&w.test);
                self.loop_flow(head, &w.body)
            }
            Statement::TryStatement(t) => {
                let block = self.statements(&t.block.body);
                let handler = match &t.handler {
                    Some(h) => self.statements(&h.body.body),
                    None => Flow::default(),
                };
                let tried = Flow {
                    fall: max(block.fall.as_ref(), handler.fall.as_ref()),
                    exits: max(block.exits.as_ref(), handler.exits.as_ref()),
                    breaks: max(block.breaks.as_ref(), handler.breaks.as_ref()),
                };
                let Some(finalizer) = &t.finalizer else {
                    return tried;
                };
                // `finally` runs after every path; its own branches stay exclusive.
                let fin = self.statements(&finalizer.body);
                // A path that throws out of `try` / `catch` still runs `finally`.
                let any = max_owned(
                    max_owned(
                        max(tried.fall.as_ref(), tried.exits.as_ref()),
                        tried.breaks.clone(),
                    ),
                    Some(Counts::new()),
                )
                .unwrap_or_default();
                let after = |c: Option<&Counts>| match (c, fin.fall.as_ref()) {
                    (Some(c), Some(f)) => Some(sum(c, f)),
                    _ => None,
                };
                Flow {
                    fall: after(tried.fall.as_ref()),
                    exits: max_owned(
                        after(tried.exits.as_ref()),
                        sum_opt(&any, fin.exits.as_ref()),
                    ),
                    breaks: max_owned(
                        after(tried.breaks.as_ref()),
                        sum_opt(&any, fin.breaks.as_ref()),
                    ),
                }
            }
            other => {
                let mut v = Counter {
                    an: self,
                    counts: Counts::new(),
                };
                v.visit_statement(other);
                Flow::fall(v.counts)
            }
        }
    }

    fn loop_head<'x>(&mut self, left: &ForStatementLeft<'x>, right: &Expression<'x>) -> Counts {
        let mut v = Counter {
            an: self,
            counts: Counts::new(),
        };
        v.visit_for_statement_left(left);
        let left = v.counts;
        sum(&left, &self.expr(right))
    }

    /// The body may run any number of times: count it once, as a path that may or may not be taken.
    fn loop_flow<'x>(&mut self, head: Counts, body: &Statement<'x>) -> Flow {
        let body = self.statement(body);
        let once = max_owned(body.fall, body.breaks);
        let fall = max(Some(&Counts::new()), once.as_ref()).unwrap_or_default();
        Flow {
            fall: Some(sum(&head, &fall)),
            exits: body.exits.map(|e| sum(&head, &e)),
            breaks: None,
        }
    }

    fn report(&mut self, counts: &Counts, scope: &str) {
        for (index, nodes) in counts {
            let (name, limit) = &self.limits[*index];
            if nodes.len() <= limit.max {
                continue;
            }
            let extra = nodes[limit.max];
            let condition = if limit.label.is_empty() {
                String::new()
            } else {
                format!(" with `{}`", limit.label)
            };
            let keep = match limit.max {
                0 => "none".to_string(),
                1 => "one".to_string(),
                n => n.to_string(),
            };
            let message = format!(
                "`<{name}>`{condition} is rendered {} times in {scope}, but the design system allows at most {}. Keep {keep} and use a different component or variant for the rest.",
                nodes.len(),
                limit.max
            );
            let lc = self.ctx.line_col(extra.start as usize);
            self.ctx.diagnostics.push(Diagnostic {
                rule: RULE_NAME.to_string(),
                severity: self.ctx.severity,
                file: self.ctx.file.to_path_buf(),
                line: lc.line,
                column: lc.column,
                start: extra.start as usize,
                end: extra.end as usize,
                message,
                fix: None,
            });
        }
    }

    fn scope_name(&self, key: FnKey) -> String {
        match self.scopes.get(&key).and_then(|i| i.name.as_deref()) {
            Some(name) => format!("`{name}`"),
            None => "this function".to_string(),
        }
    }
}

/// Sums the counts of an expression or statement subtree. Exclusive expressions take the max;
/// nested render scopes and classes are skipped; other nested functions are counted as callbacks.
struct Counter<'r, 'c, 'a, 'b> {
    an: &'r mut Analyzer<'c, 'a, 'b>,
    counts: Counts,
}

impl<'x> Visit<'x> for Counter<'_, '_, '_, '_> {
    fn visit_jsx_element(&mut self, it: &JSXElement<'x>) {
        let own = self.an.own_matches(it);
        for index in own {
            // Report on the opening tag.
            self.counts
                .entry(index)
                .or_default()
                .push(it.opening_element.span);
        }
        walk::walk_jsx_element(self, it);
    }

    fn visit_conditional_expression(&mut self, it: &ConditionalExpression<'x>) {
        let test = self.an.expr(&it.test);
        let consequent = self.an.expr(&it.consequent);
        let alternate = self.an.expr(&it.alternate);
        let branch = max(Some(&consequent), Some(&alternate)).unwrap_or_default();
        self.counts = sum(&self.counts, &sum(&test, &branch));
    }

    fn visit_logical_expression(&mut self, it: &LogicalExpression<'x>) {
        let left = self.an.expr(&it.left);
        let right = self.an.expr(&it.right);
        // `a || <B />` and `a ?? <B />` render one side; `a && <B />` renders both.
        let both = if it.operator == LogicalOperator::And {
            sum(&left, &right)
        } else {
            max(Some(&left), Some(&right)).unwrap_or_default()
        };
        self.counts = sum(&self.counts, &both);
    }

    fn visit_function(&mut self, it: &Function<'x>, _flags: ScopeFlags) {
        if self.an.is_root((it.span.start, it.span.end)) {
            return;
        }
        if let Some(body) = &it.body {
            let inner = self.an.function_body(body);
            self.counts = sum(&self.counts, &inner);
        }
    }

    fn visit_arrow_function_expression(&mut self, it: &ArrowFunctionExpression<'x>) {
        if self.an.is_root((it.span.start, it.span.end)) {
            return;
        }
        let inner = self.an.function_body(&it.body);
        self.counts = sum(&self.counts, &inner);
    }

    fn visit_class(&mut self, _it: &Class<'x>) {}
}

/// Visits every render scope and reports what it renders over its limits.
struct Reporter<'r, 'c, 'a, 'b> {
    an: &'r mut Analyzer<'c, 'a, 'b>,
}

impl<'x> Visit<'x> for Reporter<'_, '_, '_, '_> {
    fn visit_function(&mut self, it: &Function<'x>, flags: ScopeFlags) {
        let key = (it.span.start, it.span.end);
        if self.an.is_root(key) {
            if let Some(body) = &it.body {
                let counts = self.an.function_body(body);
                let scope = self.an.scope_name(key);
                self.an.report(&counts, &scope);
            }
        }
        walk::walk_function(self, it, flags);
    }

    fn visit_arrow_function_expression(&mut self, it: &ArrowFunctionExpression<'x>) {
        let key = (it.span.start, it.span.end);
        if self.an.is_root(key) {
            let counts = self.an.function_body(&it.body);
            let scope = self.an.scope_name(key);
            self.an.report(&counts, &scope);
        }
        walk::walk_arrow_function_expression(self, it);
    }
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains('<') {
        return;
    }
    let configured: HashMap<String, Vec<Limit>> = if ctx.has_custom_options() {
        serde_json::from_value::<Options>(ctx.options.clone())
            .unwrap_or_default()
            .limits
            .iter()
            .map(|(name, entry)| (name.clone(), from_config(entry)))
            .collect()
    } else {
        HashMap::new()
    };
    // Without options, only annotated components are limited: skip files that can't reference one.
    if configured.is_empty() && !ctx.source.contains(MAX_TAG) {
        let summary = ctx.module_summary();
        if summary.imports.is_empty() {
            return;
        }
    }

    let program = ctx.program;
    let mut collector = ScopeCollector::default();
    collector.visit_program(program);

    let mut an = Analyzer {
        ctx,
        configured,
        scopes: collector.infos,
        limits: Vec::new(),
        by_key: HashMap::new(),
        names: HashMap::new(),
    };

    let file_counts = an.statements(&program.body).fall.unwrap_or_default();
    an.report(&file_counts, "this file");
    let mut reporter = Reporter { an: &mut an };
    reporter.visit_program(program);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tag_lines() {
        let l = parse_tag_line("1").unwrap();
        assert_eq!(l.max, 1);
        assert!(l.when.is_empty());

        let l = parse_tag_line("1 when variant=primary").unwrap();
        assert_eq!(
            l.when,
            vec![("variant".to_string(), vec!["primary".to_string()])]
        );
        assert_eq!(l.label, "variant=primary");

        let l = parse_tag_line("2 when:size=lg|xl tone=accent").unwrap();
        assert_eq!(l.max, 2);
        assert_eq!(l.label, "size=lg|xl tone=accent");

        let l = parse_tag_line("1 when primary").unwrap();
        assert_eq!(
            l.when,
            vec![("primary".to_string(), vec!["true".to_string()])]
        );

        assert!(parse_tag_line("one").is_none());
        assert!(parse_tag_line("1 when").is_none());
        assert!(parse_tag_line("1 if variant=primary").is_none());
        assert!(parse_tag_line("1 when variant=").is_none());
        assert!(parse_tag_line("1x").is_none());
    }

    #[test]
    fn combines_counts() {
        let s = |n: u32| Span::new(n, n + 1);
        let a: Counts = BTreeMap::from([(0, vec![s(1)]), (1, vec![s(2), s(3)])]);
        let b: Counts = BTreeMap::from([(0, vec![s(4), s(5)])]);
        let total = sum(&a, &b);
        assert_eq!(total[&0].len(), 3);
        assert_eq!(total[&1].len(), 2);
        let larger = max(Some(&a), Some(&b)).unwrap();
        assert_eq!(larger[&0].len(), 2);
        assert_eq!(larger[&1].len(), 2);
        assert!(max(None, None).is_none());
    }

    #[test]
    fn config_entries() {
        let opts: Options = serde_json::from_value(serde_json::json!({
            "limits": {
                "Banner": 1,
                "Tab": { "max": 1, "when": { "selected": true } },
                "Chip": [{ "max": 1, "when": { "size": ["lg", "xl"] } }],
                "Step": { "max": 2, "when": { "index": 2 } }
            }
        }))
        .unwrap();
        let banner = from_config(&opts.limits["Banner"]);
        assert_eq!(banner[0].max, 1);
        let tab = from_config(&opts.limits["Tab"]);
        assert_eq!(tab[0].when[0].1, vec!["true"]);
        let chip = from_config(&opts.limits["Chip"]);
        assert_eq!(chip[0].when[0].1, vec!["lg", "xl"]);
        let step = from_config(&opts.limits["Step"]);
        assert_eq!(step[0].when[0].1, vec!["2"]);
    }
}
