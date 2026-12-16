use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use oxc_ast::ast::{
    Argument, ArrayExpressionElement, AssignmentTarget, BindingPatternKind, CallExpression,
    Declaration, Expression, JSXAttribute, JSXAttributeValue, JSXChild, LogicalOperator,
    ObjectExpression, ObjectPropertyKind, Program, PropertyKey, Statement, StringLiteral,
    TemplateElement, VariableDeclarator,
};
use regex::Regex;

use crate::diagnostic::TextEdit;

/// A single Tailwind / CSS utility class token parsed from a class string (zero-copy slices).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassToken<'a> {
    /// Full class text as written (e.g. `md:hover:-mt-2!`).
    pub raw: &'a str,
    /// UTF-8 byte offset of `raw` inside the enclosing class string.
    pub offset: usize,
    /// Variant segments (e.g. `["md", "hover"]`). Empty `Vec` allocates nothing for plain classes.
    pub variants: Vec<&'a str>,
    /// Utility name without variants, `!`, and leading `-`.
    pub utility: &'a str,
    pub important: bool,
    pub negative: bool,
}

/// A string literal or template chunk containing zero or more classes.
#[derive(Debug, Clone)]
pub struct ClassLiteral<'a> {
    pub value: Cow<'a, str>,
    /// Byte offset of `value[0]` in the source file, or `None` if escapes prevent safe rewriting.
    pub value_start: Option<usize>,
    pub span_start: usize,
    pub span_end: usize,
}

impl<'a> ClassLiteral<'a> {
    pub fn token_span(&self, token: &ClassToken<'_>) -> (usize, usize) {
        match self.value_start {
            Some(vs) => (vs + token.offset, vs + token.offset + token.raw.len()),
            None => (self.span_start, self.span_end),
        }
    }

    pub fn replace_token_fix(&self, token: &ClassToken<'_>, replacement: String) -> Option<TextEdit> {
        let vs = self.value_start?;
        let start = vs + token.offset;
        Some(TextEdit {
            start,
            end: start + token.raw.len(),
            replacement,
        })
    }

    pub fn remove_token_fix(&self, token: &ClassToken<'_>) -> Option<TextEdit> {
        let vs = self.value_start?;
        let mut start = token.offset;
        let mut end = token.offset + token.raw.len();
        let bytes = self.value.as_bytes();
        if start > 0 && bytes[start - 1].is_ascii_whitespace() {
            start -= 1;
        } else if end < bytes.len() && bytes[end].is_ascii_whitespace() {
            end += 1;
        }
        Some(TextEdit {
            start: vs + start,
            end: vs + end,
            replacement: String::new(),
        })
    }
}

/// Split a whitespace-separated class string into zero-copy parsed tokens with byte offsets.
pub fn split_classes(value: &str) -> Vec<ClassToken<'_>> {
    let bytes = value.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut tokens = Vec::new();

    while i < len {
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }
        let start = i;
        while i < len && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        tokens.push(parse_class(&value[start..i], start));
    }

    tokens
}

/// Parse one Tailwind class into variants, utility, `!important`, and `-negative` without allocating Strings.
pub fn parse_class(raw: &str, offset: usize) -> ClassToken<'_> {
    let mut variants = Vec::new();
    let utility_slice = if !raw.contains(':') {
        raw
    } else {
        let mut depth = 0u32;
        let mut seg_start = 0usize;
        for (idx, b) in raw.bytes().enumerate() {
            match b {
                b'[' | b'(' => depth += 1,
                b']' | b')' => depth = depth.saturating_sub(1),
                b':' if depth == 0 => {
                    variants.push(&raw[seg_start..idx]);
                    seg_start = idx + 1;
                }
                _ => {}
            }
        }
        &raw[seg_start..]
    };

    let mut utility = utility_slice;
    let mut important = false;
    if let Some(rest) = utility.strip_prefix('!') {
        important = true;
        utility = rest;
    } else if let Some(rest) = utility.strip_suffix('!') {
        important = true;
        utility = rest;
    }

    let mut negative = false;
    if let Some(rest) = utility.strip_prefix('-') {
        negative = true;
        utility = rest;
    }

    ClassToken {
        raw,
        offset,
        variants,
        utility,
        important,
        negative,
    }
}

/// Format a class back from its parts.
pub fn format_class_parts(
    variants: &[&str],
    utility: &str,
    important: bool,
    trailing_important: bool,
    negative: bool,
) -> String {
    let mut out = String::with_capacity(utility.len() + variants.len() * 8 + 4);
    for v in variants {
        out.push_str(v);
        out.push(':');
    }
    if important && trailing_important {
        if negative {
            out.push('-');
        }
        out.push_str(utility);
        out.push('!');
    } else {
        if important {
            out.push('!');
        }
        if negative {
            out.push('-');
        }
        out.push_str(utility);
    }
    out
}

/// Format a `ClassToken` with a new utility name (and optional negative override).
pub fn format_class_with_utility(token: &ClassToken<'_>, utility: &str, negative: bool) -> String {
    format_class_parts(
        &token.variants,
        utility,
        token.important,
        token.raw.ends_with('!'),
        negative,
    )
}

/// Format a `ClassToken` with replaced variants.
pub fn format_class_with_variants(token: &ClassToken<'_>, variants: &[String]) -> String {
    let refs: Vec<&str> = variants.iter().map(String::as_str).collect();
    format_class_parts(
        &refs,
        token.utility,
        token.important,
        token.raw.ends_with('!'),
        token.negative,
    )
}

/// `p-[12px]` -> `(Some("p"), "12px")`; arbitrary property `[height:12px]` -> `(None, "12px")`.
pub fn arbitrary_value(utility: &str) -> Option<(Option<&str>, Cow<'_, str>)> {
    if !utility.contains('[') {
        return None;
    }
    static PROP_RE: OnceLock<Regex> = OnceLock::new();
    static VAL_RE: OnceLock<Regex> = OnceLock::new();

    if utility.starts_with('[') {
        if let Some(caps) = PROP_RE
            .get_or_init(|| Regex::new(r"^\[([a-z-]+):(.+)\]$").unwrap())
            .captures(utility)
        {
            let raw = caps.get(2)?.as_str();
            let val = if raw.contains('_') {
                Cow::Owned(raw.replace('_', " "))
            } else {
                Cow::Borrowed(raw)
            };
            return Some((None, val));
        }
        return None;
    }
    if let Some(caps) = VAL_RE
        .get_or_init(|| Regex::new(r"^([a-z][a-z0-9-]*?)-\[(.+)\]$").unwrap())
        .captures(utility)
    {
        let prefix = caps.get(1)?.as_str();
        let raw_val = caps.get(2)?.as_str();
        let stripped = raw_val
            .strip_prefix("length:")
            .or_else(|| raw_val.strip_prefix("color:"))
            .or_else(|| raw_val.strip_prefix("size:"))
            .unwrap_or(raw_val);
        let val = if stripped.contains('_') {
            Cow::Owned(stripped.replace('_', " "))
        } else {
            Cow::Borrowed(stripped)
        };
        return Some((Some(prefix), val));
    }
    None
}

/// Variable and destructuring map in the current file for same-file class & `tv()` slot resolution.
pub struct LocalConsts<'a, 'b> {
    by_name: HashMap<&'b str, Vec<&'b Expression<'a>>>,
    destructured: HashMap<&'b str, Vec<(&'b Expression<'a>, &'b str)>>,
}

impl<'a, 'b> LocalConsts<'a, 'b> {
    pub fn collect(program: &'b Program<'a>) -> Self {
        let mut this = Self {
            by_name: HashMap::new(),
            destructured: HashMap::new(),
        };
        this.walk_stmts(&program.body);
        this
    }

    fn record_declarator(&mut self, decl: &'b VariableDeclarator<'a>) {
        let Some(init) = &decl.init else { return };
        match &decl.id.kind {
            BindingPatternKind::BindingIdentifier(id) => {
                self.by_name.entry(id.name.as_str()).or_default().push(init);
            }
            BindingPatternKind::ObjectPattern(obj) => {
                for prop in &obj.properties {
                    let prop_key = match &prop.key {
                        PropertyKey::StaticIdentifier(id) => Some(id.name.as_str()),
                        PropertyKey::StringLiteral(s) => Some(s.value.as_str()),
                        _ => None,
                    };
                    let local_name = match &prop.value.kind {
                        BindingPatternKind::BindingIdentifier(id) => Some(id.name.as_str()),
                        BindingPatternKind::AssignmentPattern(ap) => {
                            if let BindingPatternKind::BindingIdentifier(id) = &ap.left.kind {
                                Some(id.name.as_str())
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    if let (Some(key), Some(local)) = (prop_key, local_name) {
                        self.destructured
                            .entry(local)
                            .or_default()
                            .push((init, key));
                    }
                }
            }
            _ => {}
        }
        self.walk_expr(init);
    }

    fn walk_stmts(&mut self, stmts: &'b [Statement<'a>]) {
        for stmt in stmts {
            self.walk_stmt(stmt);
        }
    }

    fn walk_stmt(&mut self, stmt: &'b Statement<'a>) {
        match stmt {
            Statement::VariableDeclaration(v) => {
                for d in &v.declarations {
                    self.record_declarator(d);
                }
            }
            Statement::FunctionDeclaration(f) => {
                if let Some(body) = &f.body {
                    self.walk_stmts(&body.statements);
                }
            }
            Statement::ExportNamedDeclaration(exp) => {
                if let Some(decl) = &exp.declaration {
                    match decl {
                        Declaration::VariableDeclaration(v) => {
                            for d in &v.declarations {
                                self.record_declarator(d);
                            }
                        }
                        Declaration::FunctionDeclaration(f) => {
                            if let Some(body) = &f.body {
                                self.walk_stmts(&body.statements);
                            }
                        }
                        _ => {}
                    }
                }
            }
            Statement::ExportDefaultDeclaration(exp) => {
                if let oxc_ast::ast::ExportDefaultDeclarationKind::FunctionDeclaration(f) =
                    &exp.declaration
                {
                    if let Some(body) = &f.body {
                        self.walk_stmts(&body.statements);
                    }
                } else if let Some(expr) = exp.declaration.as_expression() {
                    self.walk_expr(expr);
                }
            }
            Statement::ExpressionStatement(e) => self.walk_expr(&e.expression),
            Statement::ReturnStatement(r) => {
                if let Some(arg) = &r.argument {
                    self.walk_expr(arg);
                }
            }
            Statement::BlockStatement(b) => self.walk_stmts(&b.body),
            Statement::IfStatement(i) => {
                self.walk_stmt(&i.consequent);
                if let Some(alt) = &i.alternate {
                    self.walk_stmt(alt);
                }
            }
            Statement::SwitchStatement(s) => {
                for case in &s.cases {
                    self.walk_stmts(&case.consequent);
                }
            }
            Statement::ForStatement(f) => self.walk_stmt(&f.body),
            Statement::ForInStatement(f) => self.walk_stmt(&f.body),
            Statement::ForOfStatement(f) => self.walk_stmt(&f.body),
            Statement::WhileStatement(w) => self.walk_stmt(&w.body),
            Statement::DoWhileStatement(w) => self.walk_stmt(&w.body),
            Statement::TryStatement(t) => {
                self.walk_stmts(&t.block.body);
                if let Some(h) = &t.handler {
                    self.walk_stmts(&h.body.body);
                }
                if let Some(f) = &t.finalizer {
                    self.walk_stmts(&f.body);
                }
            }
            _ => {}
        }
    }

    fn walk_expr(&mut self, expr: &'b Expression<'a>) {
        match expr {
            Expression::AssignmentExpression(a) => {
                if let AssignmentTarget::AssignmentTargetIdentifier(id) = &a.left {
                    self.by_name
                        .entry(id.name.as_str())
                        .or_default()
                        .push(&a.right);
                }
                self.walk_expr(&a.right);
            }
            Expression::ArrowFunctionExpression(a) => self.walk_stmts(&a.body.statements),
            Expression::FunctionExpression(f) => {
                if let Some(body) = &f.body {
                    self.walk_stmts(&body.statements);
                }
            }
            Expression::CallExpression(c) => {
                self.walk_expr(&c.callee);
                for arg in &c.arguments {
                    if let Some(e) = arg.as_expression() {
                        self.walk_expr(e);
                    }
                }
            }
            Expression::ParenthesizedExpression(p) => self.walk_expr(&p.expression),
            Expression::TSAsExpression(a) => self.walk_expr(&a.expression),
            Expression::TSSatisfiesExpression(s) => self.walk_expr(&s.expression),
            Expression::JSXElement(el) => {
                for child in &el.children {
                    if let JSXChild::ExpressionContainer(c) = child {
                        if let Some(e) = c.expression.as_expression() {
                            self.walk_expr(e);
                        }
                    } else if let JSXChild::Element(sub) = child {
                        self.walk_jsx_children(&sub.children);
                    }
                }
            }
            Expression::JSXFragment(f) => self.walk_jsx_children(&f.children),
            _ => {}
        }
    }

    fn walk_jsx_children(&mut self, children: &'b [JSXChild<'a>]) {
        for child in children {
            match child {
                JSXChild::Element(el) => self.walk_jsx_children(&el.children),
                JSXChild::Fragment(f) => self.walk_jsx_children(&f.children),
                JSXChild::ExpressionContainer(c) => {
                    if let Some(e) = c.expression.as_expression() {
                        self.walk_expr(e);
                    }
                }
                _ => {}
            }
        }
    }

    pub fn get(&self, name: &str) -> Option<&'b Expression<'a>> {
        self.by_name.get(name).and_then(|v| v.first().copied())
    }

    pub fn get_all(&self, name: &str) -> Option<&[&'b Expression<'a>]> {
        self.by_name.get(name).map(Vec::as_slice)
    }

    pub fn get_destructured(&self, name: &str) -> Option<&[(&'b Expression<'a>, &'b str)]> {
        self.destructured.get(name).map(Vec::as_slice)
    }
}

pub fn literal_from_string<'a>(source: &'a str, lit: &StringLiteral<'a>) -> ClassLiteral<'a> {
    let start = lit.span.start as usize;
    let end = lit.span.end as usize;
    let val = lit.value.as_str();
    let (value, value_start) = if end >= start + 2 && source.get(start + 1..end - 1) == Some(val) {
        (Cow::Borrowed(&source[start + 1..end - 1]), Some(start + 1))
    } else {
        (Cow::Owned(val.to_string()), None)
    };
    ClassLiteral {
        value,
        value_start,
        span_start: start,
        span_end: end,
    }
}

pub fn literal_from_template<'a>(source: &'a str, el: &TemplateElement<'a>) -> ClassLiteral<'a> {
    let start = el.span.start as usize;
    let end = el.span.end as usize;
    let raw = el.value.raw.as_str();
    let cooked = el.value.cooked.as_ref().map(|c| c.as_str()).unwrap_or(raw);
    let (value, value_start) = if cooked == raw {
        if end.saturating_sub(start) == raw.len() && source.get(start..end) == Some(raw) {
            (Cow::Borrowed(&source[start..end]), Some(start))
        } else if source.get(start + 1..start + 1 + raw.len()) == Some(raw) {
            (
                Cow::Borrowed(&source[start + 1..start + 1 + raw.len()]),
                Some(start + 1),
            )
        } else {
            (Cow::Owned(cooked.to_string()), None)
        }
    } else {
        (Cow::Owned(cooked.to_string()), None)
    };
    ClassLiteral {
        value,
        value_start,
        span_start: start,
        span_end: end,
    }
}

pub fn is_class_helper_call(call: &CallExpression<'_>, class_helpers: &[String]) -> bool {
    let callee_name = match &call.callee {
        Expression::Identifier(id) => Some(id.name.as_str()),
        Expression::StaticMemberExpression(member) => Some(member.property.name.as_str()),
        _ => None,
    };
    callee_name.is_some_and(|name| class_helpers.iter().any(|h| h == name))
}

fn unwrap_ts<'a, 'e>(mut expr: &'e Expression<'a>) -> &'e Expression<'a> {
    loop {
        match expr {
            Expression::ParenthesizedExpression(p) => expr = &p.expression,
            Expression::TSAsExpression(a) => expr = &a.expression,
            Expression::TSSatisfiesExpression(s) => expr = &s.expression,
            Expression::TSTypeAssertion(t) => expr = &t.expression,
            Expression::TSNonNullExpression(n) => expr = &n.expression,
            _ => return expr,
        }
    }
}

fn obj_prop_name<'a>(key: &'a PropertyKey<'a>) -> Option<&'a str> {
    match key {
        PropertyKey::StaticIdentifier(id) => Some(id.name.as_str()),
        PropertyKey::StringLiteral(s) => Some(s.value.as_str()),
        _ => None,
    }
}

fn find_obj_prop<'a, 'e>(obj: &'e ObjectExpression<'a>, name: &str) -> Option<&'e Expression<'a>> {
    for prop in &obj.properties {
        if let ObjectPropertyKind::ObjectProperty(p) = prop {
            if obj_prop_name(&p.key) == Some(name) {
                return Some(&p.value);
            }
        }
    }
    None
}

fn is_tv_call(call: &CallExpression<'_>) -> bool {
    match unwrap_ts(&call.callee) {
        Expression::Identifier(id) => matches!(id.name.as_str(), "tv" | "cva"),
        Expression::StaticMemberExpression(m) => matches!(m.property.name.as_str(), "tv" | "cva"),
        _ => false,
    }
}

/// Resolve an expression representing a `tv(...)` definition or invoked `tv(...)()` slot bag
/// to the underlying `tv(...)` call expression.
fn resolve_tv_call<'a, 'b>(
    expr: &'b Expression<'a>,
    consts: Option<&LocalConsts<'a, 'b>>,
    depth: u8,
) -> Option<&'b CallExpression<'a>> {
    if depth > 6 {
        return None;
    }
    match unwrap_ts(expr) {
        Expression::CallExpression(call) => {
            if is_tv_call(call) {
                return Some(call);
            }
            // Invoked tv result: `menu()` or `tv({...})()`
            resolve_tv_call(&call.callee, consts, depth + 1)
        }
        Expression::Identifier(id) => {
            let c = consts?;
            let targets = c.get_all(id.name.as_str())?;
            for target in targets {
                if let Some(found) = resolve_tv_call(target, consts, depth + 1) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

/// Collect class literals for a single `slot_name` (or `None` for non-slot `tv({ base: ... })`)
/// from a `tv(config)` call expression. Sets `*unresolved = true` if any dynamic/unresolvable
/// piece could contribute classes to this slot.
#[allow(clippy::too_many_arguments)]
fn collect_from_tv_config<'a, 'b>(
    source: &'a str,
    tv_call: &'b CallExpression<'a>,
    slot_name: Option<&str>,
    class_helpers: &[String],
    consts: Option<&LocalConsts<'a, 'b>>,
    depth: u8,
    seen: &mut HashSet<usize>,
    out: &mut Vec<ClassLiteral<'a>>,
    unresolved: &mut bool,
) {
    if depth > 12 {
        return;
    }
    let Some(first_arg) = tv_call.arguments.first().and_then(|a| a.as_expression()) else {
        *unresolved = true;
        return;
    };
    let first_resolved = match unwrap_ts(first_arg) {
        Expression::Identifier(id) => match consts.and_then(|c| c.get(id.name.as_str())) {
            Some(target) => unwrap_ts(target),
            None => {
                *unresolved = true;
                return;
            }
        },
        other => other,
    };
    // `cva("base-classes", { variants: ... })` passes base classes as arg 0 and config as arg 1.
    let config = match first_resolved {
        Expression::ObjectExpression(obj) => obj,
        other => {
            if slot_name.is_none() || slot_name == Some("base") {
                collect_from_expr_inner(
                    source,
                    other,
                    class_helpers,
                    consts,
                    depth + 1,
                    seen,
                    out,
                    unresolved,
                );
            }
            let Some(second_arg) = tv_call.arguments.get(1).and_then(|a| a.as_expression()) else {
                return;
            };
            let Expression::ObjectExpression(obj) = unwrap_ts(second_arg) else {
                return;
            };
            obj
        }
    };

    // 1. `extend`: recursively inspect extended `tv(...)`
    if let Some(extend_expr) = find_obj_prop(config, "extend") {
        if let Some(ext_tv) = resolve_tv_call(extend_expr, consts, 0) {
            let ptr = ext_tv as *const CallExpression as usize;
            if seen.insert(ptr) {
                collect_from_tv_config(
                    source,
                    ext_tv,
                    slot_name,
                    class_helpers,
                    consts,
                    depth + 1,
                    seen,
                    out,
                    unresolved,
                );
            }
        } else {
            *unresolved = true;
        }
    }

    // 2. `base`: applies when no slot or when slot == "base"
    if slot_name.is_none() || slot_name == Some("base") {
        if let Some(base_expr) = find_obj_prop(config, "base") {
            collect_from_expr_inner(
                source,
                base_expr,
                class_helpers,
                consts,
                depth + 1,
                seen,
                out,
                unresolved,
            );
        }
    }

    // 3. `slots`
    if let Some(slot) = slot_name {
        if let Some(slots_expr) = find_obj_prop(config, "slots") {
            match unwrap_ts(slots_expr) {
                Expression::ObjectExpression(slots_obj) => {
                    let mut found_slot = false;
                    let mut has_spread = false;
                    for prop in &slots_obj.properties {
                        match prop {
                            ObjectPropertyKind::SpreadProperty(_) => has_spread = true,
                            ObjectPropertyKind::ObjectProperty(p) => {
                                if obj_prop_name(&p.key) == Some(slot) {
                                    found_slot = true;
                                    collect_from_expr_inner(
                                        source,
                                        &p.value,
                                        class_helpers,
                                        consts,
                                        depth + 1,
                                        seen,
                                        out,
                                        unresolved,
                                    );
                                }
                            }
                        }
                    }
                    if has_spread && !found_slot {
                        *unresolved = true;
                    }
                }
                _ => *unresolved = true,
            }
        }
    }

    // 4. `variants`
    if let Some(variants_expr) = find_obj_prop(config, "variants") {
        if let Expression::ObjectExpression(variants_obj) = unwrap_ts(variants_expr) {
            for vprop in &variants_obj.properties {
                let ObjectPropertyKind::ObjectProperty(vp) = vprop else {
                    *unresolved = true;
                    continue;
                };
                if let Expression::ObjectExpression(group_obj) = unwrap_ts(&vp.value) {
                    for gprop in &group_obj.properties {
                        let ObjectPropertyKind::ObjectProperty(gp) = gprop else {
                            *unresolved = true;
                            continue;
                        };
                        match (slot_name, unwrap_ts(&gp.value)) {
                            (Some(slot), Expression::ObjectExpression(slot_map)) => {
                                if let Some(sv) = find_obj_prop(slot_map, slot) {
                                    collect_from_expr_inner(
                                        source,
                                        sv,
                                        class_helpers,
                                        consts,
                                        depth + 1,
                                        seen,
                                        out,
                                        unresolved,
                                    );
                                }
                            }
                            (None, val) => {
                                collect_from_expr_inner(
                                    source,
                                    val,
                                    class_helpers,
                                    consts,
                                    depth + 1,
                                    seen,
                                    out,
                                    unresolved,
                                );
                            }
                            _ => {}
                        }
                    }
                }
            }
        } else {
            *unresolved = true;
        }
    }

    // 5. `compoundVariants`
    if let Some(cv_expr) = find_obj_prop(config, "compoundVariants") {
        if let Expression::ArrayExpression(arr) = unwrap_ts(cv_expr) {
            for el in &arr.elements {
                let Some(Expression::ObjectExpression(item)) = el.as_expression().map(unwrap_ts)
                else {
                    *unresolved = true;
                    continue;
                };
                for key in ["class", "className"] {
                    if let Some(cls_val) = find_obj_prop(item, key) {
                        match (slot_name, unwrap_ts(cls_val)) {
                            (Some(slot), Expression::ObjectExpression(slot_map)) => {
                                if let Some(sv) = find_obj_prop(slot_map, slot) {
                                    collect_from_expr_inner(
                                        source,
                                        sv,
                                        class_helpers,
                                        consts,
                                        depth + 1,
                                        seen,
                                        out,
                                        unresolved,
                                    );
                                }
                            }
                            (None, val) => {
                                collect_from_expr_inner(
                                    source,
                                    val,
                                    class_helpers,
                                    consts,
                                    depth + 1,
                                    seen,
                                    out,
                                    unresolved,
                                );
                            }
                            _ => {}
                        }
                    }
                }
            }
        } else {
            *unresolved = true;
        }
    }

    // 6. `compoundSlots`
    if let Some(slot) = slot_name {
        if let Some(cs_expr) = find_obj_prop(config, "compoundSlots") {
            let cs_resolved = match unwrap_ts(cs_expr) {
                Expression::Identifier(id) => consts
                    .and_then(|c| c.get(id.name.as_str()))
                    .map(unwrap_ts),
                other => Some(other),
            };
            if let Some(Expression::ArrayExpression(arr)) = cs_resolved {
                for el in &arr.elements {
                    let Some(Expression::ObjectExpression(item)) =
                        el.as_expression().map(unwrap_ts)
                    else {
                        *unresolved = true;
                        continue;
                    };
                    let matches_slot = match find_obj_prop(item, "slots").map(unwrap_ts) {
                        Some(Expression::ArrayExpression(slots_arr)) => {
                            slots_arr.elements.iter().any(|s| {
                                matches!(
                                    s.as_expression().map(unwrap_ts),
                                    Some(Expression::StringLiteral(lit)) if lit.value.as_str() == slot
                                )
                            })
                        }
                        _ => true,
                    };
                    if matches_slot {
                        for key in ["class", "className"] {
                            if let Some(cls_val) = find_obj_prop(item, key) {
                                collect_from_expr_inner(
                                    source,
                                    cls_val,
                                    class_helpers,
                                    consts,
                                    depth + 1,
                                    seen,
                                    out,
                                    unresolved,
                                );
                            }
                        }
                    }
                }
            } else {
                // Imported or dynamic `compoundSlots`
                *unresolved = true;
            }
        }
    }
}

/// Inspect arguments passed to a `tv` slot call like `styles.count({ class: "tabular-nums" })`
/// or `styles.count(extra)` / `styles.count(options)`.
#[allow(clippy::too_many_arguments)]
fn collect_tv_call_args<'a, 'b>(
    source: &'a str,
    call: &CallExpression<'a>,
    class_helpers: &[String],
    consts: Option<&LocalConsts<'a, 'b>>,
    depth: u8,
    seen: &mut HashSet<usize>,
    out: &mut Vec<ClassLiteral<'a>>,
    unresolved: &mut bool,
) {
    for arg in &call.arguments {
        let Some(expr) = arg.as_expression() else {
            *unresolved = true;
            continue;
        };
        let resolved = match unwrap_ts(expr) {
            Expression::Identifier(id) => match consts.and_then(|c| c.get(id.name.as_str())) {
                Some(target) => unwrap_ts(target),
                None => {
                    *unresolved = true;
                    continue;
                }
            },
            other => other,
        };
        if let Expression::ObjectExpression(obj) = resolved {
            for prop in &obj.properties {
                match prop {
                    ObjectPropertyKind::SpreadProperty(_) => *unresolved = true,
                    ObjectPropertyKind::ObjectProperty(p) => {
                        if matches!(obj_prop_name(&p.key), Some("class" | "className")) {
                            collect_from_expr_inner(
                                source,
                                &p.value,
                                class_helpers,
                                consts,
                                depth + 1,
                                seen,
                                out,
                                unresolved,
                            );
                        }
                    }
                }
            }
        } else {
            *unresolved = true;
        }
    }
}

pub fn collect_from_jsx_attribute<'a, 'b>(
    source: &'a str,
    attr: &JSXAttribute<'a>,
    class_helpers: &[String],
    consts: Option<&LocalConsts<'a, 'b>>,
    out: &mut Vec<ClassLiteral<'a>>,
) {
    let _ = collect_from_jsx_attribute_checked(source, attr, class_helpers, consts, out);
}

/// Like `collect_from_jsx_attribute`, returning `true` if any part of the class expression
/// could not be statically resolved (e.g. unknown prop/function call/dynamic `tv` slot).
pub fn collect_from_jsx_attribute_checked<'a, 'b>(
    source: &'a str,
    attr: &JSXAttribute<'a>,
    class_helpers: &[String],
    consts: Option<&LocalConsts<'a, 'b>>,
    out: &mut Vec<ClassLiteral<'a>>,
) -> bool {
    let Some(val) = &attr.value else {
        return false;
    };
    match val {
        JSXAttributeValue::StringLiteral(lit) => {
            out.push(literal_from_string(source, lit));
            false
        }
        JSXAttributeValue::ExpressionContainer(container) => {
            if let Some(expr) = container.expression.as_expression() {
                let mut seen = HashSet::new();
                let mut unresolved = false;
                collect_from_expr_inner(
                    source,
                    expr,
                    class_helpers,
                    consts,
                    0,
                    &mut seen,
                    out,
                    &mut unresolved,
                );
                unresolved
            } else {
                false
            }
        }
        _ => false,
    }
}

/// Collect imported class strings (`import { menuContent, tabular, badgeClasses } from ...`)
/// referenced inside a JSX class attribute. Returns `true` if an imported class ref was resolved
/// (and fills `out` with `(span_start, span_end, class_string)`).
pub fn collect_imported_class_strings(
    attr: &JSXAttribute<'_>,
    class_helpers: &[String],
    summary: &crate::helpers::project_index::ModuleSummary,
    project: &crate::helpers::project_index::ProjectIndex,
    out: &mut Vec<(usize, usize, String)>,
) -> bool {
    let Some(JSXAttributeValue::ExpressionContainer(c)) = &attr.value else {
        return false;
    };
    let Some(expr) = c.expression.as_expression() else {
        return false;
    };
    let mut found_any = false;
    collect_imported_in_expr(expr, class_helpers, summary, project, out, &mut found_any, 0);
    found_any
}

fn collect_imported_in_expr(
    expr: &Expression<'_>,
    class_helpers: &[String],
    summary: &crate::helpers::project_index::ModuleSummary,
    project: &crate::helpers::project_index::ProjectIndex,
    out: &mut Vec<(usize, usize, String)>,
    found_any: &mut bool,
    depth: u8,
) {
    use oxc_span::GetSpan;
    if depth > 8 {
        return;
    }
    match unwrap_ts(expr) {
        Expression::Identifier(id) => {
            if summary.imports.contains_key(id.name.as_str()) {
                if let Some(strings) = project.resolve_class_strings(summary, id.name.as_str()) {
                    *found_any = true;
                    let span = id.span();
                    for s in strings {
                        out.push((span.start as usize, span.end as usize, s));
                    }
                }
            }
        }
        Expression::CallExpression(call) => {
            if is_class_helper_call(call, class_helpers) {
                for arg in &call.arguments {
                    if let Some(e) = arg.as_expression() {
                        collect_imported_in_expr(
                            e,
                            class_helpers,
                            summary,
                            project,
                            out,
                            found_any,
                            depth + 1,
                        );
                    }
                }
            } else if let Expression::Identifier(id) = unwrap_ts(&call.callee) {
                if summary.imports.contains_key(id.name.as_str()) {
                    if let Some(strings) = project.resolve_class_strings(summary, id.name.as_str()) {
                        *found_any = true;
                        let span = call.span();
                        for s in strings {
                            out.push((span.start as usize, span.end as usize, s));
                        }
                    }
                }
            }
        }
        Expression::ConditionalExpression(c) => {
            collect_imported_in_expr(&c.consequent, class_helpers, summary, project, out, found_any, depth + 1);
            collect_imported_in_expr(&c.alternate, class_helpers, summary, project, out, found_any, depth + 1);
        }
        Expression::LogicalExpression(l) => {
            if l.operator != LogicalOperator::And {
                collect_imported_in_expr(&l.left, class_helpers, summary, project, out, found_any, depth + 1);
            }
            collect_imported_in_expr(&l.right, class_helpers, summary, project, out, found_any, depth + 1);
        }
        Expression::ArrayExpression(arr) => {
            for el in &arr.elements {
                if let Some(e) = el.as_expression() {
                    collect_imported_in_expr(e, class_helpers, summary, project, out, found_any, depth + 1);
                }
            }
        }
        _ => {}
    }
}

pub fn collect_from_expr<'a, 'b>(
    source: &'a str,
    expr: &Expression<'a>,
    class_helpers: &[String],
    consts: Option<&LocalConsts<'a, 'b>>,
    depth: u8,
    seen: &mut HashSet<usize>,
    out: &mut Vec<ClassLiteral<'a>>,
) {
    let mut unresolved = false;
    collect_from_expr_inner(
        source,
        expr,
        class_helpers,
        consts,
        depth,
        seen,
        out,
        &mut unresolved,
    );
}

#[allow(clippy::too_many_arguments)]
fn collect_from_expr_inner<'a, 'b>(
    source: &'a str,
    expr: &Expression<'a>,
    class_helpers: &[String],
    consts: Option<&LocalConsts<'a, 'b>>,
    depth: u8,
    seen: &mut HashSet<usize>,
    out: &mut Vec<ClassLiteral<'a>>,
    unresolved: &mut bool,
) {
    if depth > 12 {
        return;
    }
    match expr {
        Expression::StringLiteral(lit) => out.push(literal_from_string(source, lit)),
        Expression::BooleanLiteral(_)
        | Expression::NullLiteral(_)
        | Expression::NumericLiteral(_)
        | Expression::BigIntLiteral(_) => {}
        Expression::TemplateLiteral(tpl) => {
            for q in &tpl.quasis {
                out.push(literal_from_template(source, q));
            }
            for e in &tpl.expressions {
                collect_from_expr_inner(
                    source,
                    e,
                    class_helpers,
                    consts,
                    depth + 1,
                    seen,
                    out,
                    unresolved,
                );
            }
        }
        Expression::ConditionalExpression(cond) => {
            collect_from_expr_inner(
                source,
                &cond.consequent,
                class_helpers,
                consts,
                depth + 1,
                seen,
                out,
                unresolved,
            );
            collect_from_expr_inner(
                source,
                &cond.alternate,
                class_helpers,
                consts,
                depth + 1,
                seen,
                out,
                unresolved,
            );
        }
        Expression::LogicalExpression(logic) => {
            if logic.operator != LogicalOperator::And {
                collect_from_expr_inner(
                    source,
                    &logic.left,
                    class_helpers,
                    consts,
                    depth + 1,
                    seen,
                    out,
                    unresolved,
                );
            }
            collect_from_expr_inner(
                source,
                &logic.right,
                class_helpers,
                consts,
                depth + 1,
                seen,
                out,
                unresolved,
            );
        }
        Expression::ArrayExpression(arr) => {
            for el in &arr.elements {
                match el {
                    ArrayExpressionElement::SpreadElement(s) => {
                        collect_from_expr_inner(
                            source,
                            &s.argument,
                            class_helpers,
                            consts,
                            depth + 1,
                            seen,
                            out,
                            unresolved,
                        );
                    }
                    ArrayExpressionElement::Elision(_) => {}
                    _ => {
                        if let Some(inner) = el.as_expression() {
                            collect_from_expr_inner(
                                source,
                                inner,
                                class_helpers,
                                consts,
                                depth + 1,
                                seen,
                                out,
                                unresolved,
                            );
                        }
                    }
                }
            }
        }
        Expression::ObjectExpression(obj) => {
            collect_from_object_inner(
                source,
                obj,
                class_helpers,
                consts,
                depth,
                seen,
                out,
                unresolved,
            );
        }
        Expression::CallExpression(call) => {
            if is_class_helper_call(call, class_helpers) {
                for arg in &call.arguments {
                    collect_from_arg_inner(
                        source,
                        arg,
                        class_helpers,
                        consts,
                        depth + 1,
                        seen,
                        out,
                        unresolved,
                    );
                }
            } else if let Expression::StaticMemberExpression(member) = unwrap_ts(&call.callee) {
                let slot_name = member.property.name.as_str();
                if let Some(tv_call) = resolve_tv_call(&member.object, consts, 0) {
                    collect_from_tv_config(
                        source,
                        tv_call,
                        Some(slot_name),
                        class_helpers,
                        consts,
                        depth + 1,
                        seen,
                        out,
                        unresolved,
                    );
                    collect_tv_call_args(
                        source,
                        call,
                        class_helpers,
                        consts,
                        depth + 1,
                        seen,
                        out,
                        unresolved,
                    );
                } else {
                    *unresolved = true;
                }
            } else if let Expression::Identifier(id) = unwrap_ts(&call.callee) {
                let name = id.name.as_str();
                let mut handled = false;
                if let Some(c) = consts {
                    if let Some(destr_list) = c.get_destructured(name) {
                        for &(src_expr, prop_name) in destr_list {
                            if let Some(tv_call) = resolve_tv_call(src_expr, consts, 0) {
                                handled = true;
                                collect_from_tv_config(
                                    source,
                                    tv_call,
                                    Some(prop_name),
                                    class_helpers,
                                    consts,
                                    depth + 1,
                                    seen,
                                    out,
                                    unresolved,
                                );
                                collect_tv_call_args(
                                    source,
                                    call,
                                    class_helpers,
                                    consts,
                                    depth + 1,
                                    seen,
                                    out,
                                    unresolved,
                                );
                            }
                        }
                    }
                    if !handled {
                        if let Some(targets) = c.get_all(name) {
                            for &target in targets {
                                if let Some(tv_call) = resolve_tv_call(target, consts, 0) {
                                    handled = true;
                                    collect_from_tv_config(
                                        source,
                                        tv_call,
                                        None,
                                        class_helpers,
                                        consts,
                                        depth + 1,
                                        seen,
                                        out,
                                        unresolved,
                                    );
                                    collect_tv_call_args(
                                        source,
                                        call,
                                        class_helpers,
                                        consts,
                                        depth + 1,
                                        seen,
                                        out,
                                        unresolved,
                                    );
                                } else {
                                    handled = true;
                                    let ptr = target as *const Expression as usize;
                                    if seen.insert(ptr) {
                                        collect_from_expr_inner(
                                            source,
                                            target,
                                            class_helpers,
                                            consts,
                                            depth + 1,
                                            seen,
                                            out,
                                            unresolved,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
                if !handled {
                    *unresolved = true;
                }
            } else {
                *unresolved = true;
            }
        }
        Expression::Identifier(id) => {
            let name = id.name.as_str();
            if name == "undefined" {
                return;
            }
            if let Some(c) = consts {
                if let Some(targets) = c.get_all(name) {
                    for &target in targets {
                        let ptr = target as *const Expression as usize;
                        if seen.insert(ptr) {
                            collect_from_expr_inner(
                                source,
                                target,
                                class_helpers,
                                consts,
                                depth + 1,
                                seen,
                                out,
                                unresolved,
                            );
                        }
                    }
                    return;
                }
            }
            *unresolved = true;
        }
        Expression::StaticMemberExpression(member) => {
            if let (Some(c), Expression::Identifier(obj_id)) = (consts, unwrap_ts(&member.object)) {
                if let Some(targets) = c.get_all(obj_id.name.as_str()) {
                    let mut found = false;
                    for &target in targets {
                        if let Expression::ObjectExpression(obj) = unwrap_ts(target) {
                            if let Some(val) = find_obj_prop(obj, member.property.name.as_str()) {
                                found = true;
                                let ptr = val as *const Expression as usize;
                                if seen.insert(ptr) {
                                    collect_from_expr_inner(
                                        source,
                                        val,
                                        class_helpers,
                                        consts,
                                        depth + 1,
                                        seen,
                                        out,
                                        unresolved,
                                    );
                                }
                            }
                        }
                    }
                    if found {
                        return;
                    }
                }
            }
            *unresolved = true;
        }
        Expression::ComputedMemberExpression(member) => {
            if let (Some(c), Expression::Identifier(obj_id)) = (consts, unwrap_ts(&member.object)) {
                if let Some(targets) = c.get_all(obj_id.name.as_str()) {
                    let mut found = false;
                    for &target in targets {
                        if let Expression::ObjectExpression(obj) = unwrap_ts(target) {
                            // Dynamic key lookup into a known local map (`sizes[size]`): collect all values
                            found = true;
                            for prop in &obj.properties {
                                if let ObjectPropertyKind::ObjectProperty(p) = prop {
                                    let ptr = &p.value as *const Expression as usize;
                                    if seen.insert(ptr) {
                                        collect_from_expr_inner(
                                            source,
                                            &p.value,
                                            class_helpers,
                                            consts,
                                            depth + 1,
                                            seen,
                                            out,
                                            unresolved,
                                        );
                                    }
                                }
                            }
                        }
                    }
                    if found {
                        return;
                    }
                }
            }
            *unresolved = true;
        }
        Expression::ParenthesizedExpression(p) => {
            collect_from_expr_inner(
                source,
                &p.expression,
                class_helpers,
                consts,
                depth,
                seen,
                out,
                unresolved,
            );
        }
        Expression::TSAsExpression(a) => {
            collect_from_expr_inner(
                source,
                &a.expression,
                class_helpers,
                consts,
                depth,
                seen,
                out,
                unresolved,
            );
        }
        Expression::TSSatisfiesExpression(s) => {
            collect_from_expr_inner(
                source,
                &s.expression,
                class_helpers,
                consts,
                depth,
                seen,
                out,
                unresolved,
            );
        }
        Expression::TSNonNullExpression(n) => {
            collect_from_expr_inner(
                source,
                &n.expression,
                class_helpers,
                consts,
                depth,
                seen,
                out,
                unresolved,
            );
        }
        _ => {}
    }
}

pub fn collect_from_object<'a, 'b>(
    source: &'a str,
    obj: &ObjectExpression<'a>,
    class_helpers: &[String],
    consts: Option<&LocalConsts<'a, 'b>>,
    depth: u8,
    seen: &mut HashSet<usize>,
    out: &mut Vec<ClassLiteral<'a>>,
) {
    let mut unresolved = false;
    collect_from_object_inner(
        source,
        obj,
        class_helpers,
        consts,
        depth,
        seen,
        out,
        &mut unresolved,
    );
}

#[allow(clippy::too_many_arguments)]
fn collect_from_object_inner<'a, 'b>(
    source: &'a str,
    obj: &ObjectExpression<'a>,
    class_helpers: &[String],
    consts: Option<&LocalConsts<'a, 'b>>,
    depth: u8,
    seen: &mut HashSet<usize>,
    out: &mut Vec<ClassLiteral<'a>>,
    unresolved: &mut bool,
) {
    for prop in &obj.properties {
        match prop {
            ObjectPropertyKind::SpreadProperty(spread) => {
                collect_from_expr_inner(
                    source,
                    &spread.argument,
                    class_helpers,
                    consts,
                    depth + 1,
                    seen,
                    out,
                    unresolved,
                );
            }
            ObjectPropertyKind::ObjectProperty(p) => {
                let key_is_string = matches!(&p.key, PropertyKey::StringLiteral(_));
                if let PropertyKey::StringLiteral(lit) = &p.key {
                    out.push(literal_from_string(source, lit));
                }
                if key_is_string {
                    // In `clsx({ "flex": isActive })`, the value is a boolean condition, not a class.
                    // Still collect string/object/array values (e.g. cva variants with string keys),
                    // without letting boolean identifiers mark the expression unresolved.
                    let mut ignored_unresolved = false;
                    collect_from_expr_inner(
                        source,
                        &p.value,
                        class_helpers,
                        consts,
                        depth + 1,
                        seen,
                        out,
                        &mut ignored_unresolved,
                    );
                } else {
                    collect_from_expr_inner(
                        source,
                        &p.value,
                        class_helpers,
                        consts,
                        depth + 1,
                        seen,
                        out,
                        unresolved,
                    );
                }
            }
        }
    }
}

pub fn collect_from_arg<'a, 'b>(
    source: &'a str,
    arg: &Argument<'a>,
    class_helpers: &[String],
    consts: Option<&LocalConsts<'a, 'b>>,
    depth: u8,
    seen: &mut HashSet<usize>,
    out: &mut Vec<ClassLiteral<'a>>,
) {
    let mut unresolved = false;
    collect_from_arg_inner(
        source,
        arg,
        class_helpers,
        consts,
        depth,
        seen,
        out,
        &mut unresolved,
    );
}

#[allow(clippy::too_many_arguments)]
fn collect_from_arg_inner<'a, 'b>(
    source: &'a str,
    arg: &Argument<'a>,
    class_helpers: &[String],
    consts: Option<&LocalConsts<'a, 'b>>,
    depth: u8,
    seen: &mut HashSet<usize>,
    out: &mut Vec<ClassLiteral<'a>>,
    unresolved: &mut bool,
) {
    match arg {
        Argument::SpreadElement(s) => {
            collect_from_expr_inner(
                source,
                &s.argument,
                class_helpers,
                consts,
                depth + 1,
                seen,
                out,
                unresolved,
            );
        }
        _ => {
            if let Some(expr) = arg.as_expression() {
                collect_from_expr_inner(
                    source,
                    expr,
                    class_helpers,
                    consts,
                    depth + 1,
                    seen,
                    out,
                    unresolved,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_variants_brackets_important_and_negative() {
        let tokens = split_classes("p-2 md:focus:outline-none [&:focus]:ring-2 peer-focus/item:-mt-2!");
        assert_eq!(tokens.len(), 4);
        assert_eq!(tokens[1].variants, vec!["md", "focus"]);
        assert_eq!(tokens[1].utility, "outline-none");
        assert_eq!(tokens[2].variants, vec!["[&:focus]"]);
        assert_eq!(tokens[2].utility, "ring-2");
        assert_eq!(tokens[3].variants, vec!["peer-focus/item"]);
        assert_eq!(tokens[3].utility, "mt-2");
        assert!(tokens[3].negative);
        assert!(tokens[3].important);
        assert_eq!(
            format_class_with_utility(&tokens[3], tokens[3].utility, tokens[3].negative),
            "peer-focus/item:-mt-2!"
        );
    }

    #[test]
    fn parses_arbitrary_values() {
        assert_eq!(
            arbitrary_value("p-[12px]"),
            Some((Some("p"), Cow::Borrowed("12px")))
        );
        assert_eq!(
            arbitrary_value("text-[length:14px]"),
            Some((Some("text"), Cow::Borrowed("14px")))
        );
        assert_eq!(
            arbitrary_value("[backdrop-filter:blur(40px)_saturate(1.8)]"),
            Some((None, Cow::Owned("blur(40px) saturate(1.8)".to_string())))
        );
    }
}
