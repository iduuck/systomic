use std::collections::HashMap;
use std::sync::OnceLock;

use oxc_ast::ast::{
    ConditionalExpression, Expression, ImportDeclarationSpecifier, JSXAttribute,
    JSXAttributeItem, JSXAttributeName, JSXChild, JSXElement, JSXElementName, JSXFragment,
    JSXMemberExpressionObject, Statement,
};
use oxc_ast_visit::{Visit, walk};
use regex::Regex;
use serde::Deserialize;

use crate::diagnostic::Diagnostic;
use crate::helpers::jsx::{JsRegex, glob_to_regex, jsx_name};
use crate::JsRuleContext;

pub const RULE_NAME: &str = "require-animated-icon-swap";

const DEFAULT_ICON_SOURCES: &[&str] = &[
    "lucide-react",
    "@heroicons/react/*",
    "@phosphor-icons/react",
    "@phosphor-icons/react/*",
    "@radix-ui/react-icons",
    "@tabler/icons-react",
    "react-icons/*",
    "@/icons",
    "@/icons/*",
];

const DEFAULT_ICON_NAME_PATTERN: &str = r"^[A-Z][A-Za-z0-9]*Icon$|^Icon[A-Z][A-Za-z0-9]*$";
const DEFAULT_ANIMATED_WRAPPERS: &[&str] = &["AnimatePresence", "IconSwap"];
const DEFAULT_ANIMATED_ELEMENT_PATTERN: &str = r"^(motion|m)\.";

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    icon_sources: Option<Vec<String>>,
    icon_name_pattern: Option<String>,
    animated_wrappers: Option<Vec<String>>,
    animated_element_pattern: Option<String>,
    check_attributes: Option<bool>,
}

struct SourceMatcher {
    exact: Vec<String>,
    prefixes: Vec<String>,
    globs: Vec<Regex>,
}

impl SourceMatcher {
    fn compile(patterns: &[String]) -> Self {
        let mut exact = Vec::new();
        let mut prefixes = Vec::new();
        let mut globs = Vec::new();
        for p in patterns {
            if !p.contains('*') {
                exact.push(p.clone());
            } else if let Some(base) = p.strip_suffix("/*") {
                if !base.contains('*') {
                    exact.push(base.to_string());
                    prefixes.push(format!("{base}/"));
                } else {
                    globs.push(glob_to_regex(p));
                }
            } else {
                globs.push(glob_to_regex(p));
            }
        }
        Self {
            exact,
            prefixes,
            globs,
        }
    }

    fn matches(&self, source: &str) -> bool {
        self.exact.iter().any(|s| s == source)
            || self.prefixes.iter().any(|p| source.starts_with(p))
            || self.globs.iter().any(|r| r.is_match(source))
    }
}

fn unwrap_parens<'e, 'a>(mut expr: &'e Expression<'a>) -> &'e Expression<'a> {
    while let Expression::ParenthesizedExpression(p) = expr {
        expr = &p.expression;
    }
    expr
}

fn has_key_attr(elem: &JSXElement<'_>) -> bool {
    elem.opening_element.attributes.iter().any(|item| match item {
        JSXAttributeItem::Attribute(a) => {
            matches!(&a.name, JSXAttributeName::Identifier(id) if id.name.as_str() == "key")
        }
        JSXAttributeItem::SpreadAttribute(_) => false,
    })
}

fn default_icon_sources() -> &'static SourceMatcher {
    static MATCHER: OnceLock<SourceMatcher> = OnceLock::new();
    MATCHER.get_or_init(|| {
        let patterns: Vec<String> = DEFAULT_ICON_SOURCES.iter().map(|s| (*s).to_string()).collect();
        SourceMatcher::compile(&patterns)
    })
}

fn default_icon_name_re() -> &'static JsRegex {
    static RE: OnceLock<JsRegex> = OnceLock::new();
    RE.get_or_init(|| JsRegex::compile(DEFAULT_ICON_NAME_PATTERN).unwrap())
}

fn default_animated_el_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(DEFAULT_ANIMATED_ELEMENT_PATTERN).unwrap())
}

fn default_wrappers() -> &'static [String] {
    static WRAPPERS: OnceLock<Vec<String>> = OnceLock::new();
    WRAPPERS.get_or_init(|| DEFAULT_ANIMATED_WRAPPERS.iter().map(|s| (*s).to_string()).collect())
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains('?') || !ctx.source.contains('<') {
        return;
    }
    let raw: RawOptions = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        RawOptions::default()
    };
    let custom_sources = raw.icon_sources.as_deref().map(SourceMatcher::compile);
    let icon_sources: &SourceMatcher = custom_sources.as_ref().unwrap_or_else(|| default_icon_sources());
    let custom_icon_re = raw
        .icon_name_pattern
        .as_deref()
        .and_then(JsRegex::compile);
    let icon_name_re: &JsRegex = custom_icon_re
        .as_ref()
        .unwrap_or_else(|| default_icon_name_re());
    let wrappers: &[String] = raw
        .animated_wrappers
        .as_deref()
        .unwrap_or_else(|| default_wrappers());
    let custom_el_re = raw
        .animated_element_pattern
        .as_deref()
        .and_then(|p| Regex::new(p).ok());
    let animated_el_re: &Regex = custom_el_re.as_ref().unwrap_or_else(|| default_animated_el_re());
    let check_attributes = raw.check_attributes.unwrap_or(false);

    let program = ctx.program;
    let mut imports = HashMap::new();
    for stmt in &program.body {
        if let Statement::ImportDeclaration(decl) = stmt {
            let src = decl.source.value.as_str();
            if let Some(specs) = &decl.specifiers {
                for spec in specs {
                    let local = match spec {
                        ImportDeclarationSpecifier::ImportSpecifier(s) => s.local.name.as_str(),
                        ImportDeclarationSpecifier::ImportDefaultSpecifier(s) => s.local.name.as_str(),
                        ImportDeclarationSpecifier::ImportNamespaceSpecifier(s) => s.local.name.as_str(),
                    };
                    imports.insert(local, src);
                }
            }
        }
    }

    let mut visitor = JsVisitor {
        ctx,
        icon_sources,
        icon_name_re,
        wrappers,
        animated_el_re,
        check_attributes,
        imports,
        jsx_ancestors: Vec::new(),
    };
    visitor.visit_program(program);
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    icon_sources: &'c SourceMatcher,
    icon_name_re: &'c JsRegex,
    wrappers: &'c [String],
    animated_el_re: &'c Regex,
    check_attributes: bool,
    imports: HashMap<&'a str, &'a str>,
    jsx_ancestors: Vec<String>,
}

impl<'a, 'b, 'c> JsVisitor<'a, 'b, 'c> {
    fn is_icon<'e>(&self, expr: &'e Expression<'a>) -> Option<&'e JSXElement<'a>> {
        let Expression::JSXElement(el) = expr else {
            return None;
        };
        let ok = match &el.opening_element.name {
            JSXElementName::Identifier(id) => {
                let name = id.name.as_str();
                self.imports
                    .get(name)
                    .is_some_and(|s| self.icon_sources.matches(s))
                    || self.icon_name_re.is_match(name)
            }
            JSXElementName::IdentifierReference(id) => {
                let name = id.name.as_str();
                self.imports
                    .get(name)
                    .is_some_and(|s| self.icon_sources.matches(s))
                    || self.icon_name_re.is_match(name)
            }
            JSXElementName::MemberExpression(member) => {
                let mut root = &member.object;
                while let JSXMemberExpressionObject::MemberExpression(inner) = root {
                    root = &inner.object;
                }
                let root_src = match root {
                    JSXMemberExpressionObject::IdentifierReference(id) => {
                        self.imports.get(id.name.as_str())
                    }
                    _ => None,
                };
                root_src.is_some_and(|s| self.icon_sources.matches(s))
                    || self.icon_name_re.is_match(member.property.name.as_str())
            }
            _ => false,
        };
        if ok { Some(el.as_ref()) } else { None }
    }

    fn check_conditional(&mut self, cond: &ConditionalExpression<'a>) {
        let consequent = unwrap_parens(&cond.consequent);
        let alternate = unwrap_parens(&cond.alternate);
        let (Some(a), Some(b)) = (self.is_icon(consequent), self.is_icon(alternate)) else {
            return;
        };

        for ancestor in self.jsx_ancestors.iter().rev() {
            if ancestor == "AnimatePresence" {
                if !has_key_attr(a) || !has_key_attr(b) {
                    let start = cond.span.start as usize;
                    let end = cond.span.end as usize;
                    let lc = self.ctx.line_col(start);
                    self.ctx.diagnostics.push(Diagnostic {
                        rule: RULE_NAME.to_string(),
                        severity: self.ctx.severity,
                        message: "Give each icon a unique `key` so `AnimatePresence` can animate the swap.".to_string(),
                        file: self.ctx.file.to_path_buf(),
                        start,
                        end,
                        line: lc.line,
                        column: lc.column,
                        fix: None,
                    });
                }
                return;
            }
            if self.wrappers.iter().any(|w| w == ancestor) || self.animated_el_re.is_match(ancestor)
            {
                return;
            }
        }

        let start = cond.span.start as usize;
        let end = cond.span.end as usize;
        let lc = self.ctx.line_col(start);
        let wrappers_desc = self
            .wrappers
            .iter()
            .map(|w| format!("`<{w}>`"))
            .collect::<Vec<_>>()
            .join(" or ");
        self.ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: self.ctx.severity,
            message: format!(
                "This swaps `{}` for `{}` without animation. Wrap it in {wrappers_desc}, or animate both icons with `motion`.",
                jsx_name(&a.opening_element.name),
                jsx_name(&b.opening_element.name),
            ),
            file: self.ctx.file.to_path_buf(),
            start,
            end,
            line: lc.line,
            column: lc.column,
            fix: None,
        });
    }

    fn check_children(&mut self, children: &[JSXChild<'a>]) {
        for child in children {
            if let JSXChild::ExpressionContainer(c) = child {
                if let Some(Expression::ConditionalExpression(cond)) = c.expression.as_expression()
                {
                    self.check_conditional(cond);
                }
            }
        }
    }
}

impl<'a, 'b, 'c> Visit<'a> for JsVisitor<'a, 'b, 'c> {
    fn visit_jsx_element(&mut self, el: &JSXElement<'a>) {
        let name = jsx_name(&el.opening_element.name);
        self.jsx_ancestors.push(name);
        self.check_children(&el.children);
        walk::walk_jsx_element(self, el);
        self.jsx_ancestors.pop();
    }

    fn visit_jsx_fragment(&mut self, frag: &JSXFragment<'a>) {
        self.check_children(&frag.children);
        walk::walk_jsx_fragment(self, frag);
    }

    fn visit_jsx_attribute(&mut self, attr: &JSXAttribute<'a>) {
        if self.check_attributes {
            if let Some(oxc_ast::ast::JSXAttributeValue::ExpressionContainer(c)) = &attr.value {
                if let Some(Expression::ConditionalExpression(cond)) = c.expression.as_expression()
                {
                    self.check_conditional(cond);
                }
            }
        }
        walk::walk_jsx_attribute(self, attr);
    }
}
