use std::path::Path;
use std::sync::OnceLock;

use globset::{Glob, GlobSetBuilder};
use oxc_ast::ast::{
    Expression, JSXAttribute, JSXAttributeItem, JSXAttributeName, JSXAttributeValue,
    JSXElementName, JSXOpeningElement,
};
use oxc_span::GetSpan;
use regex::Regex;

use crate::diagnostic::TextEdit;
use crate::helpers::styles::StyleResolver;

pub const CLICK_HANDLERS: &[&str] = &[
    "onClick",
    "onPointerDown",
    "onPointerUp",
    "onMouseDown",
    "onMouseUp",
];

pub const INTERACTIVE_ROLES: &[&str] = &[
    "button",
    "link",
    "checkbox",
    "radio",
    "switch",
    "slider",
    "tab",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "option",
    "spinbutton",
    "scrollbar",
];

pub fn is_interactive_role(role: &str) -> bool {
    INTERACTIVE_ROLES.contains(&role)
}

pub fn kebab_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    let mut prev_lower_or_digit = false;
    let mut last_dash = true;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            if c.is_ascii_uppercase() {
                if prev_lower_or_digit && !last_dash {
                    out.push('-');
                }
                out.push(c.to_ascii_lowercase());
                prev_lower_or_digit = false;
            } else {
                out.push(c);
                prev_lower_or_digit = c.is_ascii_lowercase() || c.is_ascii_digit();
            }
            last_dash = false;
        } else {
            if !last_dash {
                out.push('-');
                last_dash = true;
            }
            prev_lower_or_digit = false;
        }
    }
    if out.ends_with('-') {
        out.pop();
    }
    out
}

pub fn is_interactive_name(name: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(^|-)(button|btn|link|trigger|toggle|switch|checkbox|radio|thumb|knob|handle|close|dismiss|clear|stepper)(-|$)").unwrap()
    });
    re.is_match(&kebab_name(name))
}

pub fn jsx_name(name: &JSXElementName<'_>) -> String {
    match name {
        JSXElementName::Identifier(id) => id.name.to_string(),
        JSXElementName::IdentifierReference(id) => id.name.to_string(),
        JSXElementName::NamespacedName(ns) => format!("{}:{}", ns.namespace.name, ns.name.name),
        JSXElementName::MemberExpression(member) => {
            format!("{}.{}", jsx_member_obj(&member.object), member.property.name)
        }
        JSXElementName::ThisExpression(_) => "this".to_string(),
    }
}

fn jsx_member_obj(obj: &oxc_ast::ast::JSXMemberExpressionObject<'_>) -> String {
    match obj {
        oxc_ast::ast::JSXMemberExpressionObject::IdentifierReference(id) => id.name.to_string(),
        oxc_ast::ast::JSXMemberExpressionObject::MemberExpression(m) => {
            format!("{}.{}", jsx_member_obj(&m.object), m.property.name)
        }
        oxc_ast::ast::JSXMemberExpressionObject::ThisExpression(_) => "this".to_string(),
    }
}

pub fn attribute<'a, 'e>(
    elem: &'e JSXOpeningElement<'a>,
    name: &str,
) -> Option<&'e JSXAttribute<'a>> {
    for item in &elem.attributes {
        if let JSXAttributeItem::Attribute(attr) = item {
            if let JSXAttributeName::Identifier(id) = &attr.name {
                if id.name.as_str() == name {
                    return Some(attr);
                }
            }
        }
    }
    None
}

pub fn string_attribute<'a>(elem: &JSXOpeningElement<'a>, name: &str) -> Option<&'a str> {
    match attribute(elem, name)?.value.as_ref()? {
        JSXAttributeValue::StringLiteral(s) => Some(s.value.as_str()),
        _ => None,
    }
}

pub fn has_click_handler(elem: &JSXOpeningElement<'_>) -> bool {
    elem.attributes.iter().any(|item| match item {
        JSXAttributeItem::Attribute(attr) => match &attr.name {
            JSXAttributeName::Identifier(id) => CLICK_HANDLERS.contains(&id.name.as_str()),
            JSXAttributeName::NamespacedName(_) => false,
        },
        JSXAttributeItem::SpreadAttribute(_) => false,
    })
}

pub fn class_attribute_of<'a, 'e>(
    elem: &'e JSXOpeningElement<'a>,
    attributes: &[String],
) -> Option<&'e JSXAttribute<'a>> {
    for name in attributes {
        if let Some(attr) = attribute(elem, name) {
            return Some(attr);
        }
    }
    None
}

fn is_passthrough_name(name: &str) -> bool {
    matches!(name, "className" | "class" | "classes" | "classNames")
}

pub fn passes_through(expr: &Expression<'_>) -> bool {
    match expr {
        Expression::Identifier(id) => is_passthrough_name(id.name.as_str()),
        Expression::StaticMemberExpression(m) => {
            is_passthrough_name(m.property.name.as_str()) || passes_through(&m.object)
        }
        Expression::ComputedMemberExpression(m) => passes_through(&m.object),
        Expression::CallExpression(call) => call.arguments.iter().any(|arg| match arg {
            oxc_ast::ast::Argument::SpreadElement(s) => passes_through(&s.argument),
            _ => arg.as_expression().is_some_and(passes_through),
        }),
        Expression::ConditionalExpression(c) => {
            passes_through(&c.consequent) || passes_through(&c.alternate)
        }
        Expression::LogicalExpression(l) => passes_through(&l.left) || passes_through(&l.right),
        Expression::ArrayExpression(arr) => arr.elements.iter().any(|el| match el {
            oxc_ast::ast::ArrayExpressionElement::SpreadElement(s) => passes_through(&s.argument),
            oxc_ast::ast::ArrayExpressionElement::Elision(_) => false,
            _ => el.as_expression().is_some_and(passes_through),
        }),
        Expression::TemplateLiteral(tpl) => tpl.expressions.iter().any(passes_through),
        Expression::ParenthesizedExpression(p) => passes_through(&p.expression),
        Expression::TSAsExpression(a) => passes_through(&a.expression),
        Expression::TSSatisfiesExpression(s) => passes_through(&s.expression),
        Expression::TSNonNullExpression(n) => passes_through(&n.expression),
        _ => false,
    }
}

pub fn may_carry_classes(
    elem: &JSXOpeningElement<'_>,
    class_attr: Option<&JSXAttribute<'_>>,
    styles: &StyleResolver<'_, '_>,
) -> bool {
    if let Some(attr) = class_attr {
        if let Some(JSXAttributeValue::ExpressionContainer(c)) = &attr.value {
            if let Some(expr) = c.expression.as_expression() {
                if passes_through(expr) {
                    return true;
                }
            }
        }
    }

    let class_span = class_attr.map(|a| a.span);
    let mut after_class = class_attr.is_none();
    for item in &elem.attributes {
        match item {
            JSXAttributeItem::Attribute(a) if Some(a.span) == class_span => {
                after_class = true;
            }
            JSXAttributeItem::SpreadAttribute(s) if after_class => {
                if !styles.is_stylex_props_expr(&s.argument) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

pub fn append_class_fix(
    elem: &JSXOpeningElement<'_>,
    class_attr: Option<&JSXAttribute<'_>>,
    attributes: &[String],
    class_name: &str,
) -> Option<TextEdit> {
    let class_span = class_attr.map(|a| a.span);
    let mut after_class = class_attr.is_none();
    for item in &elem.attributes {
        match item {
            JSXAttributeItem::Attribute(a) if Some(a.span) == class_span => {
                after_class = true;
            }
            JSXAttributeItem::SpreadAttribute(_) if after_class => return None,
            _ => {}
        }
    }

    if let Some(attr) = class_attr {
        if let Some(JSXAttributeValue::StringLiteral(lit)) = &attr.value {
            let sep = if lit.value.trim().is_empty() { "" } else { " " };
            let insert_at = (lit.span.end as usize).saturating_sub(1);
            return Some(TextEdit {
                start: insert_at,
                end: insert_at,
                replacement: format!("{sep}{class_name}"),
            });
        }
        return None;
    }

    let attr_name = attributes.first().map(String::as_str).unwrap_or("className");
    let insert_at = elem.name.span().end as usize;
    Some(TextEdit {
        start: insert_at,
        end: insert_at,
        replacement: format!(" {attr_name}=\"{class_name}\""),
    })
}

pub fn unwrap_parens<'a, 'e>(mut expr: &'e Expression<'a>) -> &'e Expression<'a> {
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

pub fn expr_static_string(expr: &Expression<'_>) -> Option<String> {
    match unwrap_parens(expr) {
        Expression::StringLiteral(s) => Some(s.value.to_string()),
        Expression::TemplateLiteral(tpl) if tpl.expressions.is_empty() => {
            let cooked = tpl.quasis.first()?.value.cooked.as_ref();
            Some(
                cooked
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| tpl.quasis[0].value.raw.to_string()),
            )
        }
        _ => None,
    }
}

pub fn glob_to_regex(glob: &str) -> Regex {
    let escaped = regex::escape(glob).replace(r"\*", ".*");
    Regex::new(&format!("^{escaped}$")).unwrap()
}

pub fn file_matches_ignore(rel_path: &Path, patterns: Option<&[String]>) -> bool {
    let Some(patterns) = patterns else {
        return false;
    };
    if patterns.is_empty() {
        return false;
    }
    let mut builder = GlobSetBuilder::new();
    for p in patterns {
        if let Ok(g) = Glob::new(p) {
            builder.add(g);
        }
    }
    builder
        .build()
        .is_ok_and(|set| set.is_match(rel_path))
}
