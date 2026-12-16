use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use oxc_ast::ast::{
    Argument, ArrayExpressionElement, BindingPatternKind, CallExpression, Declaration, Expression,
    JSXAttribute, JSXAttributeValue, ObjectExpression, ObjectPropertyKind, Program, PropertyKey,
    Statement, StringLiteral, TemplateElement, VariableDeclarationKind,
};
use regex::Regex;

use crate::diagnostic::TextEdit;

/// A single Tailwind / CSS utility class token parsed from a class string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassToken {
    /// Full class text as written (e.g. `md:hover:-mt-2!`).
    pub raw: String,
    /// UTF-8 byte offset of `raw` inside the enclosing class string.
    pub offset: usize,
    /// Variant segments (e.g. `["md", "hover"]`).
    pub variants: Vec<String>,
    /// Utility name without variants, `!`, and leading `-`.
    pub utility: String,
    pub important: bool,
    pub negative: bool,
}

/// A string literal or template chunk containing zero or more classes.
#[derive(Debug, Clone)]
pub struct ClassLiteral {
    pub value: String,
    /// Byte offset of `value[0]` in the source file, or `None` if escapes prevent safe rewriting.
    pub value_start: Option<usize>,
    pub span_start: usize,
    pub span_end: usize,
}

impl ClassLiteral {
    pub fn token_span(&self, token: &ClassToken) -> (usize, usize) {
        match self.value_start {
            Some(vs) => (vs + token.offset, vs + token.offset + token.raw.len()),
            None => (self.span_start, self.span_end),
        }
    }

    pub fn replace_token_fix(&self, token: &ClassToken, replacement: String) -> Option<TextEdit> {
        let vs = self.value_start?;
        let start = vs + token.offset;
        Some(TextEdit {
            start,
            end: start + token.raw.len(),
            replacement,
        })
    }

    pub fn remove_token_fix(&self, token: &ClassToken) -> Option<TextEdit> {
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

/// Split a whitespace-separated class string into parsed tokens with byte offsets.
pub fn split_classes(value: &str) -> Vec<ClassToken> {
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

/// Parse one Tailwind class into variants, utility, `!important`, and `-negative`.
/// Colons inside `[...]` or `(...)` do not split variants.
pub fn parse_class(raw: &str, offset: usize) -> ClassToken {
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
                    variants.push(raw[seg_start..idx].to_string());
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
        raw: raw.to_string(),
        offset,
        variants,
        utility: utility.to_string(),
        important,
        negative,
    }
}

/// Format a `ClassToken` back into its class string representation.
pub fn format_class(token: &ClassToken) -> String {
    let mut out = String::with_capacity(token.raw.len() + 8);
    for v in &token.variants {
        out.push_str(v);
        out.push(':');
    }
    if token.important && token.raw.ends_with('!') {
        if token.negative {
            out.push('-');
        }
        out.push_str(&token.utility);
        out.push('!');
    } else {
        if token.important {
            out.push('!');
        }
        if token.negative {
            out.push('-');
        }
        out.push_str(&token.utility);
    }
    out
}

/// `p-[12px]` -> `(Some("p"), "12px")`; arbitrary property `[height:12px]` -> `(None, "12px")`.
pub fn arbitrary_value(utility: &str) -> Option<(Option<String>, String)> {
    static PROP_RE: OnceLock<Regex> = OnceLock::new();
    static VAL_RE: OnceLock<Regex> = OnceLock::new();

    if let Some(caps) = PROP_RE
        .get_or_init(|| Regex::new(r"^\[([a-z-]+):(.+)\]$").unwrap())
        .captures(utility)
    {
        return Some((None, caps[2].replace('_', " ")));
    }
    if let Some(caps) = VAL_RE
        .get_or_init(|| Regex::new(r"^([a-z][a-z0-9-]*?)-\[(.+)\]$").unwrap())
        .captures(utility)
    {
        let raw_val = &caps[2];
        let stripped = raw_val
            .strip_prefix("length:")
            .or_else(|| raw_val.strip_prefix("color:"))
            .or_else(|| raw_val.strip_prefix("size:"))
            .unwrap_or(raw_val);
        return Some((Some(caps[1].to_string()), stripped.replace('_', " ")));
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

pub fn literal_from_string(source: &str, lit: &StringLiteral<'_>) -> ClassLiteral {
    let start = lit.span.start as usize;
    let end = lit.span.end as usize;
    let val = lit.value.as_str();
    let value_start = if end >= start + 2 && source.get(start + 1..end - 1) == Some(val) {
        Some(start + 1)
    } else {
        None
    };
    ClassLiteral {
        value: val.to_string(),
        value_start,
        span_start: start,
        span_end: end,
    }
}

pub fn literal_from_template(source: &str, el: &TemplateElement<'_>) -> ClassLiteral {
    let start = el.span.start as usize;
    let end = el.span.end as usize;
    let raw = el.value.raw.as_str();
    let cooked = el.value.cooked.as_ref().map(|c| c.as_str()).unwrap_or(raw);
    let value_start = if cooked == raw {
        if end.saturating_sub(start) == raw.len() && source.get(start..end) == Some(raw) {
            Some(start)
        } else if source.get(start + 1..start + 1 + raw.len()) == Some(raw) {
            Some(start + 1)
        } else {
            None
        }
    } else {
        None
    };
    ClassLiteral {
        value: cooked.to_string(),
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
    source: &str,
    attr: &JSXAttribute<'a>,
    class_helpers: &[String],
    consts: Option<&LocalConsts<'a, 'b>>,
    out: &mut Vec<ClassLiteral>,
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
    source: &str,
    expr: &Expression<'a>,
    class_helpers: &[String],
    consts: Option<&LocalConsts<'a, 'b>>,
    depth: u8,
    seen: &mut HashSet<usize>,
    out: &mut Vec<ClassLiteral>,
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
    source: &str,
    obj: &ObjectExpression<'a>,
    class_helpers: &[String],
    consts: Option<&LocalConsts<'a, 'b>>,
    depth: u8,
    seen: &mut HashSet<usize>,
    out: &mut Vec<ClassLiteral>,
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
    source: &str,
    arg: &Argument<'a>,
    class_helpers: &[String],
    consts: Option<&LocalConsts<'a, 'b>>,
    depth: u8,
    seen: &mut HashSet<usize>,
    out: &mut Vec<ClassLiteral>,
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
        assert_eq!(format_class(&tokens[3]), "peer-focus/item:-mt-2!");
    }

    #[test]
    fn parses_arbitrary_values() {
        assert_eq!(
            arbitrary_value("p-[12px]"),
            Some((Some("p".to_string()), "12px".to_string()))
        );
        assert_eq!(
            arbitrary_value("text-[length:14px]"),
            Some((Some("text".to_string()), "14px".to_string()))
        );
        assert_eq!(
            arbitrary_value("[backdrop-filter:blur(40px)_saturate(1.8)]"),
            Some((None, "blur(40px) saturate(1.8)".to_string()))
        );
    }
}
