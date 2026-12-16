use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use oxc_ast::ast::{
    Argument, ArrayExpressionElement, BindingPatternKind, CallExpression, Declaration, Expression,
    JSXAttribute, JSXAttributeValue, ObjectExpression, ObjectPropertyKind, Program, PropertyKey,
    Statement, StringLiteral, TemplateElement, VariableDeclarationKind,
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

/// Top-level `const x = ...` map in the current file for lightweight same-file class reference resolution.
pub struct LocalConsts<'a, 'b> {
    by_name: HashMap<&'b str, &'b Expression<'a>>,
}

impl<'a, 'b> LocalConsts<'a, 'b> {
    pub fn collect(program: &'b Program<'a>) -> Self {
        let mut by_name = HashMap::new();
        for stmt in &program.body {
            let decl = match stmt {
                Statement::VariableDeclaration(v) => Some(v.as_ref()),
                Statement::ExportNamedDeclaration(exp) => match &exp.declaration {
                    Some(Declaration::VariableDeclaration(v)) => Some(v.as_ref()),
                    _ => None,
                },
                _ => None,
            };
            let Some(var_decl) = decl else { continue };
            if var_decl.kind != VariableDeclarationKind::Const {
                continue;
            }
            for declarator in &var_decl.declarations {
                if let BindingPatternKind::BindingIdentifier(id) = &declarator.id.kind {
                    if let Some(init) = &declarator.init {
                        by_name.insert(id.name.as_str(), init);
                    }
                }
            }
        }
        Self { by_name }
    }

    pub fn get(&self, name: &str) -> Option<&'b Expression<'a>> {
        self.by_name.get(name).copied()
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

pub fn collect_from_jsx_attribute<'a, 'b>(
    source: &'a str,
    attr: &JSXAttribute<'a>,
    class_helpers: &[String],
    consts: Option<&LocalConsts<'a, 'b>>,
    out: &mut Vec<ClassLiteral<'a>>,
) {
    let Some(val) = &attr.value else { return };
    match val {
        JSXAttributeValue::StringLiteral(lit) => out.push(literal_from_string(source, lit)),
        JSXAttributeValue::ExpressionContainer(container) => {
            if let Some(expr) = container.expression.as_expression() {
                let mut seen = HashSet::new();
                collect_from_expr(source, expr, class_helpers, consts, 0, &mut seen, out);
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
    if depth > 6 {
        return;
    }
    match expr {
        Expression::StringLiteral(lit) => out.push(literal_from_string(source, lit)),
        Expression::TemplateLiteral(tpl) => {
            for q in &tpl.quasis {
                out.push(literal_from_template(source, q));
            }
            for e in &tpl.expressions {
                collect_from_expr(source, e, class_helpers, consts, depth + 1, seen, out);
            }
        }
        Expression::ConditionalExpression(cond) => {
            collect_from_expr(source, &cond.consequent, class_helpers, consts, depth + 1, seen, out);
            collect_from_expr(source, &cond.alternate, class_helpers, consts, depth + 1, seen, out);
        }
        Expression::LogicalExpression(logic) => {
            collect_from_expr(source, &logic.left, class_helpers, consts, depth + 1, seen, out);
            collect_from_expr(source, &logic.right, class_helpers, consts, depth + 1, seen, out);
        }
        Expression::ArrayExpression(arr) => {
            for el in &arr.elements {
                match el {
                    ArrayExpressionElement::SpreadElement(s) => {
                        collect_from_expr(source, &s.argument, class_helpers, consts, depth + 1, seen, out);
                    }
                    ArrayExpressionElement::Elision(_) => {}
                    _ => {
                        if let Some(inner) = el.as_expression() {
                            collect_from_expr(source, inner, class_helpers, consts, depth + 1, seen, out);
                        }
                    }
                }
            }
        }
        Expression::ObjectExpression(obj) => {
            collect_from_object(source, obj, class_helpers, consts, depth + 1, seen, out);
        }
        Expression::CallExpression(call) => {
            if is_class_helper_call(call, class_helpers) {
                for arg in &call.arguments {
                    collect_from_arg(source, arg, class_helpers, consts, depth + 1, seen, out);
                }
            } else if let (Some(c), Expression::Identifier(id)) = (consts, &call.callee) {
                if let Some(target) = c.get(id.name.as_str()) {
                    let ptr = target as *const Expression as usize;
                    if seen.insert(ptr) {
                        collect_from_expr(source, target, class_helpers, consts, depth + 1, seen, out);
                    }
                }
            }
        }
        Expression::Identifier(id) => {
            if let Some(c) = consts {
                if let Some(target) = c.get(id.name.as_str()) {
                    let ptr = target as *const Expression as usize;
                    if seen.insert(ptr) {
                        collect_from_expr(source, target, class_helpers, consts, depth + 1, seen, out);
                    }
                }
            }
        }
        Expression::ParenthesizedExpression(p) => {
            collect_from_expr(source, &p.expression, class_helpers, consts, depth, seen, out);
        }
        Expression::TSAsExpression(a) => {
            collect_from_expr(source, &a.expression, class_helpers, consts, depth, seen, out);
        }
        Expression::TSSatisfiesExpression(s) => {
            collect_from_expr(source, &s.expression, class_helpers, consts, depth, seen, out);
        }
        Expression::TSNonNullExpression(n) => {
            collect_from_expr(source, &n.expression, class_helpers, consts, depth, seen, out);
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
    for prop in &obj.properties {
        match prop {
            ObjectPropertyKind::SpreadProperty(spread) => {
                collect_from_expr(source, &spread.argument, class_helpers, consts, depth + 1, seen, out);
            }
            ObjectPropertyKind::ObjectProperty(p) => {
                if let PropertyKey::StringLiteral(lit) = &p.key {
                    out.push(literal_from_string(source, lit));
                }
                collect_from_expr(source, &p.value, class_helpers, consts, depth + 1, seen, out);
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
    match arg {
        Argument::SpreadElement(s) => {
            collect_from_expr(source, &s.argument, class_helpers, consts, depth + 1, seen, out);
        }
        _ => {
            if let Some(expr) = arg.as_expression() {
                collect_from_expr(source, expr, class_helpers, consts, depth + 1, seen, out);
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
