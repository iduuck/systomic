use std::collections::HashSet;
use std::sync::OnceLock;

use oxc_ast::ast::{
    BindingPatternKind, Expression, Function, ImportDeclarationSpecifier, JSXAttribute,
    JSXAttributeItem, JSXAttributeName, JSXAttributeValue, JSXChild, JSXElement,
    JSXOpeningElement, ObjectExpression, ObjectPropertyKind, Statement, VariableDeclarator,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use regex::Regex;
use serde::Deserialize;

use crate::classes::{
    ClassToken, collect_from_jsx_attribute, format_class_parts, parse_class, split_classes,
};
use crate::diagnostic::{Diagnostic, TextEdit};
use crate::helpers::durations::{
    DropdownLink, DropdownLinkKind, DurationCategory, ResolvedDropdown, category_of_name,
    category_of_role, is_list_part, is_popover_only, resolve_dropdown_kind,
};
use crate::helpers::jsx::{attribute, jsx_name, kebab_name};
use crate::helpers::styles::{
    StaticValue, StyleResolver, format_number, property_key, static_value, to_camel_case,
};
use crate::{CssRuleContext, JsRuleContext};

pub const RULE_NAME: &str = "require-dropdown-scroll-padding";

const ITEM_ROLES: &[&str] = &["option", "menuitem", "menuitemcheckbox", "menuitemradio"];
const FOCUSABLE_ELEMENTS: &[&str] = &["button", "input", "select", "textarea", "summary"];
const BLOCK_PADDING_STYLES: &[&str] = &[
    "padding",
    "paddingBlock",
    "paddingTop",
    "paddingBottom",
    "paddingBlockStart",
    "paddingBlockEnd",
];
const PSEUDO_ELEMENT_VARIANTS: &[&str] = &[
    "before",
    "after",
    "placeholder",
    "file",
    "marker",
    "selection",
    "backdrop",
    "first-letter",
    "first-line",
];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    components: Option<Vec<String>>,
    attributes: Option<Vec<String>>,
    callees: Option<Vec<String>>,
    style_attributes: Option<Vec<String>>,
}

fn overflow_class_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^overflow(-y)?-(auto|scroll)$").unwrap())
}

fn block_padding_class_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(p|py|pt|pb)-(.+)$").unwrap())
}

fn scroll_padding_class_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^scroll-(p|py|pt|pb)-").unwrap())
}

fn zero_val_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(0|0px|\[0(px)?\])$").unwrap())
}

fn scroll_area_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(^|-)scroll-area(-|$)").unwrap())
}

fn scroll_area_part_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(^|-)(root|scrollbar|scroll-bar|thumb|corner|content)$").unwrap()
    })
}

fn list_viewport_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(^|-)(select|combobox|listbox|autocomplete|command|dropdown-menu|context-menu)(-|$)")
            .unwrap()
    })
}

fn item_component_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(^|-)(item|option|button|link|input|textarea|checkbox|radio|switch)$").unwrap()
    })
}

fn icon_package_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(lucide-react|lucide-preact|lucide-solid|@heroicons/|@phosphor-icons/|phosphor-react|@tabler/icons|react-feather|react-icons|@radix-ui/react-icons|@mui/icons-material|@iconify/|@fortawesome/)")
            .unwrap()
    })
}

fn close_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(^|-)(close|dismiss)(-button|-trigger)?$").unwrap())
}

fn close_label_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(close|dismiss)( (popover|dialog|menu|panel|popup|sheet))?$").unwrap()
    })
}

fn selector_variant_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(\[|\*|data-|aria-|has-|not-|in-|group|peer|nth-|first|last|only|odd|even|hover|focus|active|visited|target|disabled|enabled|checked|indeterminate|default|required|valid|invalid|user-|open|empty|placeholder|read-|autofill|before|after|marker|selection|file|backdrop|details-content)")
            .unwrap()
    })
}

fn open_variant_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(open|data-open|data-\[state=open\]|group-data-\[state=open\].*|aria-expanded)$")
            .unwrap()
    })
}

fn without_groups(selector: &str) -> String {
    let mut out = String::with_capacity(selector.len());
    let mut depth = 0u32;
    for ch in selector.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

fn is_selector_variant(v: &str) -> bool {
    if v.starts_with("[@") {
        return false;
    }
    selector_variant_re().is_match(v)
}

fn is_child_variant(v: &str) -> bool {
    if v == "*" || v == "**" {
        return true;
    }
    if v.starts_with("[&") && v.ends_with(']') {
        let stripped = without_groups(&v[2..v.len() - 1]);
        return stripped.contains('>') || stripped.contains('_');
    }
    false
}

fn is_sibling_variant(v: &str) -> bool {
    if v.starts_with("[&") && v.ends_with(']') {
        let stripped = without_groups(&v[2..v.len() - 1]);
        return stripped.contains('+') || stripped.contains('~');
    }
    false
}

fn child_variant_index(variants: &[&str]) -> Option<usize> {
    variants.iter().position(|v| is_child_variant(v))
}

fn holds_on_content<'a>(variants: impl Iterator<Item = &'a str>) -> bool {
    variants.into_iter().all(|v| {
        !is_selector_variant(v) || open_variant_re().is_match(v) || v.starts_with("data-[slot=")
    })
}

fn is_wrapper_selector(s: &str) -> bool {
    static ITEM_WORDS: OnceLock<Regex> = OnceLock::new();
    static WRAPPER_WORDS: OnceLock<Regex> = OnceLock::new();
    let has_item = ITEM_WORDS
        .get_or_init(|| Regex::new(r"(^|[-_.=\[:])(item|option|row|cell)($|[-_\]:])").unwrap())
        .is_match(s);
    let has_wrapper = WRAPPER_WORDS
        .get_or_init(|| {
            Regex::new(r"(^|[-_.=\[:])(content|viewport|wrapper|inner)($|[-_\]:])").unwrap()
        })
        .is_match(s);
    !has_item && has_wrapper
}

fn is_block_padding_token(token: &ClassToken<'_>) -> bool {
    let Some(caps) = block_padding_class_re().captures(token.utility) else {
        return false;
    };
    !zero_val_re().is_match(&caps[2])
        && !token.negative
        && !token
            .variants
            .iter()
            .any(|v| PSEUDO_ELEMENT_VARIANTS.contains(v))
}

fn scroll_padding_for(raw_utility: &str, variants: &[String]) -> Option<String> {
    let caps = block_padding_class_re().captures(raw_utility)?;
    let side = if &caps[1] == "p" { "py" } else { &caps[1] };
    let val = &caps[2];
    let refs: Vec<&str> = variants.iter().map(String::as_str).collect();
    let kept: Vec<&str> = match child_variant_index(&refs) {
        None => refs,
        Some(child_idx) => {
            let mut v = refs[..child_idx].to_vec();
            v.extend(
                refs[child_idx + 1..]
                    .iter()
                    .copied()
                    .filter(|vr| !is_selector_variant(vr)),
            );
            v
        }
    };
    Some(format_class_parts(
        &kept,
        &format!("scroll-{side}-{val}"),
        false,
        false,
        false,
    ))
}

fn is_list_viewport(kebab: &str) -> bool {
    (kebab == "viewport" || kebab.ends_with("-viewport"))
        && (scroll_area_re().is_match(kebab) || list_viewport_re().is_match(kebab))
}

fn str_attr_val(elem: &JSXOpeningElement<'_>, name: &str) -> Option<String> {
    let attr = attribute(elem, name)?;
    match attr.value.as_ref()? {
        JSXAttributeValue::StringLiteral(s) => Some(s.value.to_string()),
        JSXAttributeValue::ExpressionContainer(c) => match c.expression.as_expression()? {
            Expression::StringLiteral(s) => Some(s.value.to_string()),
            _ => None,
        },
        _ => None,
    }
}

fn append_string_fix(attr: Option<&JSXAttribute<'_>>, replacement: &str) -> Option<TextEdit> {
    let attr = attr?;
    let JSXAttributeValue::StringLiteral(lit) = attr.value.as_ref()? else {
        return None;
    };
    let insert_at = (lit.span.end as usize).saturating_sub(1);
    Some(TextEdit {
        start: insert_at,
        end: insert_at,
        replacement: format!(" {replacement}"),
    })
}

fn is_zero_css(s: &str) -> bool {
    let t = s.trim();
    t == "0" || t == "0px"
}

fn find_style_overflow_and_padding(
    objs: &[&ObjectExpression<'_>],
) -> (bool, bool, Option<(String, String, bool)>) {
    let mut scrolls = false;
    let mut has_scroll_pad = false;
    let mut block_pad: Option<(String, String, bool)> = None;

    for obj in objs {
        for prop in &obj.properties {
            let ObjectPropertyKind::ObjectProperty(p) = prop else {
                continue;
            };
            let Some(raw_k) = property_key(p) else {
                continue;
            };
            let k = to_camel_case(&raw_k);
            if k.starts_with("scrollPadding") {
                has_scroll_pad = true;
            }
            if k == "overflow" || k == "overflowY" {
                if let Some(StaticValue::Str(s)) = static_value(&p.value) {
                    let t = s.trim();
                    if t.starts_with("auto") || t.starts_with("scroll") {
                        scrolls = true;
                    }
                }
            }
            if block_pad.is_none() && BLOCK_PADDING_STYLES.contains(&k.as_str()) {
                if let Some(sv) = static_value(&p.value) {
                    let (val_str, numeric) = match sv {
                        StaticValue::Num(n) => (format_number(n), true),
                        StaticValue::Str(s) => (s, false),
                    };
                    if !is_zero_css(&val_str) {
                        block_pad = Some((k, val_str, numeric));
                    }
                }
            }
        }
    }
    (scrolls, has_scroll_pad, block_pad)
}

fn element_children<'e, 'a>(children: &'e [JSXChild<'a>]) -> Option<Vec<&'e JSXElement<'a>>> {
    let mut out = Vec::new();
    for c in children {
        match c {
            JSXChild::Text(t) if t.value.trim().is_empty() => {}
            JSXChild::ExpressionContainer(ec) if ec.expression.as_expression().is_none() => {}
            JSXChild::Element(el) => out.push(el.as_ref()),
            JSXChild::Fragment(frag) => {
                let inner = element_children(&frag.children)?;
                out.extend(inner);
            }
            _ => return None,
        }
    }
    Some(out)
}

#[derive(Clone)]
struct OwnedToken {
    raw: String,
    utility: String,
    variants: Vec<String>,
    negative: bool,
}

impl OwnedToken {
    fn from_token(t: &ClassToken<'_>) -> Self {
        Self {
            raw: t.raw.to_string(),
            utility: t.utility.to_string(),
            variants: t.variants.iter().map(|s| (*s).to_string()).collect(),
            negative: t.negative,
        }
    }
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains('<') {
        return;
    }
    if !ctx.source.contains("overflow")
        && !ctx.source.contains("ScrollArea")
        && !ctx.source.contains("Viewport")
    {
        return;
    }
    let raw: RawOptions = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        RawOptions::default()
    };

    let styling = ctx.styling;
    let all_attrs: &[String] = raw
        .attributes
        .as_deref()
        .unwrap_or(&styling.class_attributes);
    let class_helpers: &[String] = raw.callees.as_deref().unwrap_or(&styling.class_helpers);
    let style_attrs: &[String] = raw
        .style_attributes
        .as_deref()
        .unwrap_or(&styling.style_attributes);
    let extra_components: &[String] = raw.components.as_deref().unwrap_or(&[]);

    let mut class_attrs: Vec<String> = all_attrs
        .iter()
        .filter(|a| !(a.len() > "ClassName".len() && a.ends_with("ClassName")))
        .cloned()
        .collect();
    class_attrs.sort_by_key(|a| if a == "className" || a == "class" { 0 } else { 1 });

    let part_attrs: Vec<String> = all_attrs
        .iter()
        .filter(|a| a.len() > "ClassName".len() && a.ends_with("ClassName"))
        .cloned()
        .collect();

    let mut viewport_attrs: Vec<String> = all_attrs
        .iter()
        .filter(|a| a.to_ascii_lowercase().contains("viewport"))
        .cloned()
        .collect();
    if !viewport_attrs.iter().any(|a| a == "viewportClassName") {
        viewport_attrs.push("viewportClassName".to_string());
    }

    let program = ctx.program;
    let mut icon_imports = HashSet::new();
    for stmt in &program.body {
        if let Statement::ImportDeclaration(decl) = stmt {
            let src = decl.source.value.as_str();
            if icon_package_re().is_match(src) {
                if let Some(specs) = &decl.specifiers {
                    for s in specs {
                        let local = match s {
                            ImportDeclarationSpecifier::ImportSpecifier(sp) => sp.local.name.as_str(),
                            ImportDeclarationSpecifier::ImportDefaultSpecifier(sp) => sp.local.name.as_str(),
                            ImportDeclarationSpecifier::ImportNamespaceSpecifier(sp) => sp.local.name.as_str(),
                        };
                        icon_imports.insert(local);
                    }
                }
            }
        }
    }

    let styles = ctx.styles();
    let consts = ctx.consts();

    let mut visitor = JsVisitor {
        ctx,
        extra_components,
        class_attrs,
        part_attrs,
        viewport_attrs,
        class_helpers,
        style_attrs,
        styles,
        consts,
        icon_imports,
        ancestor_links: Vec::new(),
    };
    visitor.visit_program(program);
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    extra_components: &'c [String],
    class_attrs: Vec<String>,
    part_attrs: Vec<String>,
    viewport_attrs: Vec<String>,
    class_helpers: &'c [String],
    style_attrs: &'c [String],
    styles: &'a StyleResolver<'a, 'a>,
    consts: &'a crate::classes::LocalConsts<'a, 'a>,
    icon_imports: HashSet<&'a str>,
    ancestor_links: Vec<DropdownLink>,
}

impl<'a, 'b, 'c> JsVisitor<'a, 'b, 'c> {
    fn is_icon(&self, name: &str) -> bool {
        let head = name.split('.').next().unwrap_or(name);
        if self.icon_imports.contains(head) {
            return true;
        }
        let k = kebab_name(name);
        k == "icon" || k.ends_with("-icon")
    }

    fn kind_of_name(&self, name: &str, role: Option<&str>) -> Option<DropdownLinkKind> {
        if self.extra_components.iter().any(|c| c == name) {
            return Some(DropdownLinkKind::List);
        }
        let cat = category_of_name(name).or_else(|| role.and_then(category_of_role))?;
        if cat != DurationCategory::Dropdown {
            return Some(DropdownLinkKind::Other);
        }
        if !is_popover_only(name) {
            return Some(DropdownLinkKind::List);
        }
        if role.and_then(category_of_role) == Some(DurationCategory::Dropdown) {
            Some(DropdownLinkKind::List)
        } else {
            Some(DropdownLinkKind::Popover)
        }
    }

    fn link_of_element(&self, elem: &JSXOpeningElement<'a>) -> DropdownLink {
        let name = jsx_name(&elem.name);
        let role = str_attr_val(elem, "role");
        let kind = self.kind_of_name(&name, role.as_deref());
        let is_part = (!self.extra_components.iter().any(|c| c == &name) && is_list_part(&name))
            || role.as_deref().is_some_and(|r| ITEM_ROLES.contains(&r));
        DropdownLink {
            kind,
            part: is_part,
        }
    }

    fn is_item(&self, elem: &JSXOpeningElement<'a>) -> bool {
        if let Some(role) = str_attr_val(elem, "role") {
            if ITEM_ROLES.contains(&role.as_str()) {
                return true;
            }
        }
        if let Some(ed) = attribute(elem, "contentEditable") {
            let is_false = match &ed.value {
                Some(JSXAttributeValue::StringLiteral(s)) => s.value.as_str().trim() == "false",
                Some(JSXAttributeValue::ExpressionContainer(c)) => matches!(
                    c.expression.as_expression(),
                    Some(Expression::BooleanLiteral(b)) if !b.value
                ),
                _ => false,
            };
            if !is_false {
                return true;
            }
        }
        if let Some(ti) = attribute(elem, "tabIndex") {
            let is_neg_one = match &ti.value {
                Some(JSXAttributeValue::StringLiteral(s)) => s.value.as_str().trim() == "-1",
                Some(JSXAttributeValue::ExpressionContainer(c)) => {
                    let s = c.expression.span();
                    let raw = self
                        .ctx
                        .source
                        .get(s.start as usize..s.end as usize)
                        .unwrap_or("")
                        .trim();
                    raw == "-1" || raw == "- 1"
                }
                _ => false,
            };
            if !is_neg_one {
                return true;
            }
        }
        let name = jsx_name(&elem.name);
        if name.starts_with(|c: char| c.is_ascii_lowercase()) {
            let tag = name.rsplit('.').next().unwrap_or(&name);
            if tag == "a" {
                return attribute(elem, "href").is_some();
            }
            if tag == "input" {
                return str_attr_val(elem, "type").as_deref() != Some("hidden");
            }
            return FOCUSABLE_ELEMENTS.contains(&tag);
        }
        if !self.is_icon(&name) && item_component_re().is_match(&kebab_name(&name)) {
            return true;
        }
        // Check local component declarations in the same file (e.g. `function Entry() { return <button />; }`)
        let root_ident = name.split('.').next().unwrap_or(&name);
        if let Some(decl) = self.ctx.module_summary().locals.get(root_ident) {
            if decl.rendered_tags.iter().any(|t| {
                let low = t.rsplit('.').next().unwrap_or(t);
                matches!(low, "a" | "button" | "input" | "select" | "textarea" | "summary")
                    || (!self.is_icon(t) && item_component_re().is_match(&kebab_name(t)))
            }) {
                return true;
            }
        }
        false
    }

    fn is_list(&self, elem: &JSXOpeningElement<'a>) -> bool {
        let name = jsx_name(&elem.name);
        if self.extra_components.iter().any(|c| c == &name)
            || (name.starts_with(|c: char| c.is_ascii_uppercase())
                && !self.is_icon(&name)
                && category_of_name(&name) == Some(DurationCategory::Dropdown)
                && !is_popover_only(&name))
        {
            return true;
        }
        str_attr_val(elem, "role")
            .as_deref()
            .and_then(category_of_role)
            == Some(DurationCategory::Dropdown)
    }

    fn element_renders_link(&self, el: &JSXElement<'a>) -> bool {
        let name = jsx_name(&el.opening_element.name);
        if name == "a" && attribute(&el.opening_element, "href").is_some() {
            return true;
        }
        let root_ident = name.split('.').next().unwrap_or(&name);
        if let Some(decl) = self.ctx.module_summary().locals.get(root_ident) {
            if decl.rendered_tags.iter().any(|t| t == "a") {
                return true;
            }
        }
        el.children.iter().any(|c| match c {
            JSXChild::Element(sub) => self.element_renders_link(sub),
            JSXChild::Fragment(f) => f.children.iter().any(|fc| match fc {
                JSXChild::Element(sub) => self.element_renders_link(sub),
                _ => false,
            }),
            _ => false,
        })
    }

    fn static_text_label(children: &[JSXChild<'a>]) -> Option<String> {
        let mut text = String::new();
        for c in children {
            match c {
                JSXChild::Text(t) => text.push_str(t.value.as_str()),
                JSXChild::Element(_) => return None,
                JSXChild::ExpressionContainer(ec) => match ec.expression.as_expression() {
                    Some(Expression::StringLiteral(s)) => text.push_str(s.value.as_str()),
                    _ => return None,
                },
                _ => {}
            }
        }
        let trimmed = text.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    }

    fn is_close(&self, el: &JSXElement<'a>) -> bool {
        let elem = &el.opening_element;
        let name = jsx_name(&elem.name);
        if close_re().is_match(&kebab_name(&name)) {
            let has_as_child = attribute(elem, "asChild").is_some();
            if has_as_child && self.element_renders_link(el) {
                return false;
            }
            return true;
        }
        if !self.is_item(elem) {
            return false;
        }
        for label_attr in ["aria-label", "title"] {
            if let Some(label) = str_attr_val(elem, label_attr) {
                if close_label_re().is_match(label.trim()) {
                    return true;
                }
            }
        }
        // `<Button onClick={...}>Close</Button>` or `<button>Close</button>` (not `<a href>`)
        if name != "a" {
            if let Some(label) = Self::static_text_label(&el.children) {
                if close_label_re().is_match(&label) {
                    return true;
                }
            }
        }
        false
    }

    fn contains_items_in_children(&self, children: &[JSXChild<'a>]) -> bool {
        for c in children {
            match c {
                JSXChild::Element(el) => {
                    if self.is_close(el) {
                        continue;
                    }
                    if self.is_item(&el.opening_element) || self.is_list(&el.opening_element) {
                        return true;
                    }
                    if self.contains_items_in_children(&el.children) {
                        return true;
                    }
                }
                JSXChild::Fragment(frag) => {
                    if self.contains_items_in_children(&frag.children) {
                        return true;
                    }
                }
                JSXChild::ExpressionContainer(ec) => {
                    if let Some(expr) = ec.expression.as_expression() {
                        if self.expr_contains_items(expr) {
                            return true;
                        }
                    }
                }
                _ => {}
            }
        }
        false
    }

    fn expr_contains_items(&self, expr: &Expression<'a>) -> bool {
        match expr {
            Expression::JSXElement(el) => {
                if self.is_close(el) {
                    return false;
                }
                self.is_item(&el.opening_element)
                    || self.is_list(&el.opening_element)
                    || self.contains_items_in_children(&el.children)
            }
            Expression::JSXFragment(frag) => self.contains_items_in_children(&frag.children),
            Expression::ParenthesizedExpression(p) => self.expr_contains_items(&p.expression),
            Expression::LogicalExpression(l) => {
                self.expr_contains_items(&l.left) || self.expr_contains_items(&l.right)
            }
            Expression::ConditionalExpression(c) => {
                self.expr_contains_items(&c.consequent) || self.expr_contains_items(&c.alternate)
            }
            Expression::CallExpression(call) => {
                for arg in &call.arguments {
                    if let Some(e) = arg.as_expression() {
                        match e {
                            Expression::ArrowFunctionExpression(af) => {
                                for stmt in &af.body.statements {
                                    match stmt {
                                        Statement::ExpressionStatement(es)
                                            if self.expr_contains_items(&es.expression) =>
                                        {
                                            return true;
                                        }
                                        Statement::ReturnStatement(ret)
                                            if ret
                                                .argument
                                                .as_ref()
                                                .is_some_and(|r| self.expr_contains_items(r)) =>
                                        {
                                            return true;
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            Expression::FunctionExpression(f) => {
                                if let Some(body) = &f.body {
                                    for stmt in &body.statements {
                                        if let Statement::ReturnStatement(ret) = stmt {
                                            if ret
                                                .argument
                                                .as_ref()
                                                .is_some_and(|r| self.expr_contains_items(r))
                                            {
                                                return true;
                                            }
                                        }
                                    }
                                }
                            }
                            other if self.expr_contains_items(other) => return true,
                            _ => {}
                        }
                    }
                }
                false
            }
            _ => false,
        }
    }

    fn class_tokens_of_attr(&self, attr: Option<&JSXAttribute<'a>>) -> Vec<OwnedToken> {
        let Some(attr) = attr else { return Vec::new() };
        let mut lits = Vec::new();
        collect_from_jsx_attribute(
            self.ctx.source,
            attr,
            self.class_helpers,
            Some(self.consts),
            &mut lits,
        );
        let mut out = Vec::new();
        for lit in &lits {
            for tok in split_classes(&lit.value) {
                if !tok.variants.iter().any(|v| is_sibling_variant(v)) {
                    out.push(OwnedToken::from_token(&tok));
                }
            }
        }
        out
    }

    fn own_tokens(&self, elem: &JSXOpeningElement<'a>) -> Vec<OwnedToken> {
        let mut out = Vec::new();
        for item in &elem.attributes {
            let JSXAttributeItem::Attribute(attr) = item else {
                continue;
            };
            let JSXAttributeName::Identifier(id) = &attr.name else {
                continue;
            };
            if self.class_attrs.iter().any(|a| a == id.name.as_str()) {
                out.extend(self.class_tokens_of_attr(Some(attr)));
            }
        }
        out
    }

    fn scrolls_itself(&self, elem: &JSXOpeningElement<'a>, kebab: &str) -> bool {
        if scroll_area_re().is_match(kebab) {
            return !scroll_area_part_re().is_match(kebab);
        }
        if is_list_viewport(kebab) {
            return true;
        }
        for tok in self.own_tokens(elem) {
            let refs: Vec<&str> = tok.variants.iter().map(String::as_str).collect();
            if child_variant_index(&refs).is_none() && overflow_class_re().is_match(&tok.utility) {
                return true;
            }
        }
        let objs = self.styles.objects_of_element(elem, self.style_attrs);
        find_style_overflow_and_padding(&objs).0
    }

    fn first_attr<'e>(
        &self,
        elem: &'e JSXOpeningElement<'a>,
        names: &[String],
    ) -> Option<&'e JSXAttribute<'a>> {
        for n in names {
            if let Some(a) = attribute(elem, n) {
                return Some(a);
            }
        }
        None
    }

    fn check_element(&mut self, elem: &JSXElement<'a>) {
        let opening = &elem.opening_element;
        let name = jsx_name(&opening.name);
        let kebab = kebab_name(&name);
        let is_sa = scroll_area_re().is_match(&kebab);
        if is_sa && scroll_area_part_re().is_match(&kebab) {
            return;
        }
        let wraps_viewport = is_sa && !(kebab == "viewport" || kebab.ends_with("-viewport"));

        let is_dropdown = |visitor: &Self| {
            let own_link = visitor.link_of_element(opening);
            let links = std::iter::once(own_link)
                .chain(visitor.ancestor_links.iter().rev().copied());
            match resolve_dropdown_kind(links) {
                Some(ResolvedDropdown::List) => true,
                Some(ResolvedDropdown::Popover) => visitor.contains_items_in_children(&elem.children),
                None => false,
            }
        };

        // Check part attributes (`listClassName`, etc.).
        for part in self.part_attrs.clone() {
            if wraps_viewport && part.to_ascii_lowercase().contains("viewport") {
                continue;
            }
            let Some(attr) = attribute(opening, &part) else {
                continue;
            };
            let part_tokens: Vec<OwnedToken> = self
                .class_tokens_of_attr(Some(attr))
                .into_iter()
                .filter(|t| {
                    let refs: Vec<&str> = t.variants.iter().map(String::as_str).collect();
                    child_variant_index(&refs).is_none()
                })
                .collect();
            let scrolls = part_tokens
                .iter()
                .any(|t| overflow_class_re().is_match(&t.utility));
            let has_sp = part_tokens
                .iter()
                .any(|t| scroll_padding_class_re().is_match(&t.utility));
            if !scrolls || has_sp {
                continue;
            }
            let pad_tokens: Vec<&OwnedToken> = part_tokens
                .iter()
                .filter(|t| {
                    let refs: Vec<&str> = t.variants.iter().map(String::as_str).collect();
                    is_block_padding_token(&ClassToken {
                        raw: &t.raw,
                        offset: 0,
                        variants: refs,
                        utility: &t.utility,
                        important: false,
                        negative: t.negative,
                    })
                })
                .collect();
            if pad_tokens.is_empty() || !is_dropdown(self) {
                continue;
            }
            let padding_desc = pad_tokens
                .iter()
                .map(|t| t.raw.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let replacement = pad_tokens
                .iter()
                .filter_map(|t| scroll_padding_for(&t.utility, &t.variants))
                .collect::<Vec<_>>()
                .join(" ");
            let span = opening.name.span();
            let start = span.start as usize;
            let end = span.end as usize;
            let lc = self.ctx.line_col(start);
            self.ctx.diagnostics.push(Diagnostic {
                rule: RULE_NAME.to_string(),
                severity: self.ctx.severity,
                message: format!(
                    "`<{name}>` scrolls and has `{padding_desc}`, but no scroll padding: an item scrolled into view with the keyboard sits flush against the edge. Add `{replacement}`."
                ),
                file: self.ctx.file.to_path_buf(),
                start,
                end,
                line: lc.line,
                column: lc.column,
                fix: append_string_fix(Some(attr), &replacement),
            });
        }

        if !self.scrolls_itself(opening, &kebab) {
            return;
        }
        let class_attr = self.first_attr(opening, &self.class_attrs);
        let viewport_attr = if wraps_viewport {
            self.first_attr(opening, &self.viewport_attrs)
        } else {
            None
        };
        let tokens = self.own_tokens(opening);
        let viewport_tokens: Vec<OwnedToken> = self
            .class_tokens_of_attr(viewport_attr)
            .into_iter()
            .filter(|t| {
                let refs: Vec<&str> = t.variants.iter().map(String::as_str).collect();
                child_variant_index(&refs).is_none()
            })
            .collect();
        let objs = self.styles.objects_of_element(opening, self.style_attrs);
        let (_, style_has_sp, own_style_pad) = find_style_overflow_and_padding(&objs);

        let has_sp_class = if wraps_viewport {
            viewport_tokens
                .iter()
                .any(|t| scroll_padding_class_re().is_match(&t.utility))
                || tokens.iter().any(|t| {
                    if !scroll_padding_class_re().is_match(&t.utility) {
                        return false;
                    }
                    let refs: Vec<&str> = t.variants.iter().map(String::as_str).collect();
                    let Some(ci) = child_variant_index(&refs) else {
                        return false;
                    };
                    let v = refs[ci];
                    let direct_reaches = (v == "*" || v == "**" || (v.starts_with("[&") && v.contains('>') && v.ends_with(']')))
                        && refs[ci + 1..].iter().all(|vr| !is_selector_variant(vr));
                    direct_reaches || refs[ci..].iter().any(|vr| vr.contains("viewport"))
                })
        } else {
            tokens.iter().any(|t| {
                let refs: Vec<&str> = t.variants.iter().map(String::as_str).collect();
                child_variant_index(&refs).is_none()
                    && scroll_padding_class_re().is_match(&t.utility)
            })
        };
        if has_sp_class || (!wraps_viewport && style_has_sp) {
            return;
        }

        let is_bp = |t: &OwnedToken| {
            let refs: Vec<&str> = t.variants.iter().map(String::as_str).collect();
            is_block_padding_token(&ClassToken {
                raw: &t.raw,
                offset: 0,
                variants: refs,
                utility: &t.utility,
                important: false,
                negative: t.negative,
            })
        };

        let own_pad_tokens: Vec<OwnedToken> = if wraps_viewport {
            let mut v: Vec<OwnedToken> = viewport_tokens.into_iter().filter(&is_bp).collect();
            v.extend(tokens.iter().filter(|t| {
                if !is_bp(t) {
                    return false;
                }
                let refs: Vec<&str> = t.variants.iter().map(String::as_str).collect();
                let Some(ci) = child_variant_index(&refs) else {
                    return false;
                };
                let cv = refs[ci];
                (cv == "*" || (cv.starts_with("[&") && cv.contains('>') && cv.ends_with(']')))
                    && holds_on_content(
                        refs.iter()
                            .enumerate()
                            .filter(|(i, _)| *i != ci)
                            .map(|(_, s)| *s),
                    )
            }).cloned());
            v
        } else {
            tokens
                .iter()
                .filter(|t| {
                    let refs: Vec<&str> = t.variants.iter().map(String::as_str).collect();
                    child_variant_index(&refs).is_none() && is_bp(t)
                })
                .cloned()
                .collect()
        };
        let own_pad_style = if wraps_viewport { None } else { own_style_pad };

        let children = element_children(&elem.children);
        let single = children.as_ref().and_then(|cs| {
            if cs.len() == 1 && !self.is_item(&cs[0].opening_element) {
                Some(cs[0])
            } else {
                None
            }
        });

        let mut content_pad_tokens: Vec<OwnedToken> = tokens
            .iter()
            .filter(|t| {
                if !is_bp(t) {
                    return false;
                }
                let refs: Vec<&str> = t.variants.iter().map(String::as_str).collect();
                let Some(ci) = child_variant_index(&refs) else {
                    return false;
                };
                if !holds_on_content(
                    refs.iter()
                        .enumerate()
                        .filter(|(i, _)| *i != ci)
                        .map(|(_, s)| *s),
                ) {
                    return false;
                }
                let cv = refs[ci].replace("_>_", ">").replace("_>", ">").replace(">_", ">");
                if cv == "*" {
                    return single.is_some();
                }
                if let Some(target) = cv.strip_prefix("[&>").and_then(|s| s.strip_suffix(']')) {
                    return single.is_some_and(|s| {
                        target == "*" || target == jsx_name(&s.opening_element.name)
                    });
                }
                is_wrapper_selector(&refs[ci..].join(":"))
            })
            .cloned()
            .collect();
        let mut content_pad_style = None;

        if let Some(s) = single {
            let s_kebab = kebab_name(&jsx_name(&s.opening_element.name));
            if self.scrolls_itself(&s.opening_element, &s_kebab) {
                content_pad_tokens.clear();
            } else {
                for mut t in self.own_tokens(&s.opening_element) {
                    let refs: Vec<&str> = t.variants.iter().map(String::as_str).collect();
                    if child_variant_index(&refs).is_none()
                        && is_bp(&t)
                        && holds_on_content(refs.iter().copied())
                    {
                        t.variants.retain(|v| !is_selector_variant(v));
                        content_pad_tokens.push(t);
                    }
                }
                let s_objs = self
                    .styles
                    .objects_of_element(&s.opening_element, self.style_attrs);
                content_pad_style = find_style_overflow_and_padding(&s_objs).2;
            }
        }

        let (use_own, pad_tokens, pad_style) =
            if !own_pad_tokens.is_empty() || own_pad_style.is_some() {
                (true, own_pad_tokens, own_pad_style)
            } else if !content_pad_tokens.is_empty() || content_pad_style.is_some() {
                (false, content_pad_tokens, content_pad_style)
            } else {
                return;
            };

        if !is_dropdown(self) {
            return;
        }

        let span = opening.name.span();
        let start = span.start as usize;
        let end = span.end as usize;
        let lc = self.ctx.line_col(start);

        let (padding_desc, replacement, fix) = if !pad_tokens.is_empty() {
            let pad_str = pad_tokens
                .iter()
                .map(|t| t.raw.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let mut reps = Vec::new();
            for t in &pad_tokens {
                if let Some(r) = scroll_padding_for(&t.utility, &t.variants) {
                    if !reps.contains(&r) {
                        reps.push(r);
                    }
                }
            }
            let rep_str = reps.join(" ");
            let target_attr = if wraps_viewport {
                viewport_attr
            } else {
                class_attr
            };
            (pad_str, rep_str.clone(), append_string_fix(target_attr, &rep_str))
        } else {
            let (prop_name, val_str, numeric) = pad_style.unwrap();
            let block = if prop_name == "padding" {
                val_str
                    .split_whitespace()
                    .next()
                    .unwrap_or(&val_str)
                    .to_string()
            } else {
                val_str.clone()
            };
            let pad_str = if numeric {
                format!("{prop_name}: {val_str}")
            } else {
                format!("{prop_name}: \"{val_str}\"")
            };
            let rep_str = if numeric {
                format!("scrollPaddingBlock: {block}")
            } else {
                format!("scrollPaddingBlock: \"{block}\"")
            };
            (pad_str, rep_str, None)
        };

        let message = if wraps_viewport {
            format!(
                "`<{name}>` scrolls in its viewport and has `{padding_desc}`, but no scroll padding: an item scrolled into view with the keyboard sits flush against the edge. Add `{replacement}` to the viewport."
            )
        } else if use_own {
            format!(
                "`<{name}>` scrolls and has `{padding_desc}`, but no scroll padding: an item scrolled into view with the keyboard sits flush against the edge. Add `{replacement}`."
            )
        } else {
            format!(
                "`<{name}>` scrolls and its content has `{padding_desc}`, but no scroll padding: an item scrolled into view with the keyboard sits flush against the edge. Add `{replacement}` to `<{name}>`."
            )
        };

        self.ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: self.ctx.severity,
            message,
            file: self.ctx.file.to_path_buf(),
            start,
            end,
            line: lc.line,
            column: lc.column,
            fix,
        });
    }
}

impl<'a, 'b, 'c> Visit<'a> for JsVisitor<'a, 'b, 'c> {
    fn visit_function(&mut self, func: &Function<'a>, flags: oxc_semantic::ScopeFlags) {
        let pushed = if let Some(id) = &func.id {
            let n = id.name.as_str();
            let kind = self.kind_of_name(n, None);
            let part = !self.extra_components.iter().any(|c| c == n) && is_list_part(n);
            self.ancestor_links.push(DropdownLink { kind, part });
            true
        } else {
            false
        };
        walk::walk_function(self, func, flags);
        if pushed {
            self.ancestor_links.pop();
        }
    }

    fn visit_variable_declarator(&mut self, decl: &VariableDeclarator<'a>) {
        let pushed = if let BindingPatternKind::BindingIdentifier(id) = &decl.id.kind {
            let n = id.name.as_str();
            let kind = self.kind_of_name(n, None);
            let part = !self.extra_components.iter().any(|c| c == n) && is_list_part(n);
            self.ancestor_links.push(DropdownLink { kind, part });
            true
        } else {
            false
        };
        walk::walk_variable_declarator(self, decl);
        if pushed {
            self.ancestor_links.pop();
        }
    }

    fn visit_jsx_element(&mut self, elem: &JSXElement<'a>) {
        self.check_element(elem);
        let link = self.link_of_element(&elem.opening_element);
        self.ancestor_links.push(link);
        walk::walk_jsx_element(self, elem);
        self.ancestor_links.pop();
    }
}

pub fn check_css(ctx: &mut CssRuleContext<'_, '_>) {
    if !ctx.block_source.contains("overflow") {
        return;
    }

    for rule in ctx.css_rules {
        let links = std::iter::once(rule.raw_selector)
            .chain(rule.ancestor_selectors.iter().copied())
            .map(|sel| {
                let cat = category_of_name(sel);
                let kind = match cat {
                    None => None,
                    Some(DurationCategory::Dropdown) => {
                        if is_popover_only(sel) {
                            Some(DropdownLinkKind::Popover)
                        } else {
                            Some(DropdownLinkKind::List)
                        }
                    }
                    Some(_) => Some(DropdownLinkKind::Other),
                };
                DropdownLink {
                    kind,
                    part: is_list_part(sel),
                }
            });
        if resolve_dropdown_kind(links) != Some(ResolvedDropdown::List) {
            continue;
        }

        let mut scrolls = false;
        let mut has_scroll_padding = false;
        let mut padding: Option<(String, String)> = None;

        for decl in &rule.decls {
            let prop_lower = decl.prop.to_ascii_lowercase();
            if matches!(
                prop_lower.as_str(),
                "overflow" | "overflow-y" | "overflow-block"
            ) && (decl.value.contains("auto") || decl.value.contains("scroll"))
            {
                scrolls = true;
            }
            if prop_lower.starts_with("scroll-padding") {
                has_scroll_padding = true;
            }
            if padding.is_none()
                && matches!(
                    prop_lower.as_str(),
                    "padding"
                        | "padding-block"
                        | "padding-top"
                        | "padding-bottom"
                        | "padding-block-start"
                        | "padding-block-end"
                )
                && !is_zero_css(decl.value)
            {
                let block = if prop_lower == "padding" {
                    decl.value.split_whitespace().next().unwrap_or(decl.value)
                } else {
                    decl.value
                };
                let sp_prop = match prop_lower.as_str() {
                    "padding-top" | "padding-block-start" => "scroll-padding-top",
                    "padding-bottom" | "padding-block-end" => "scroll-padding-bottom",
                    _ => "scroll-padding-block",
                };
                padding = Some((
                    format!("{}: {}", decl.prop, decl.value),
                    format!("{sp_prop}: {block}"),
                ));
            }
        }

        for apply in &rule.applies {
            for raw in apply.params.split_whitespace() {
                let tok = parse_class(raw, 0);
                if overflow_class_re().is_match(tok.utility) {
                    scrolls = true;
                }
                if scroll_padding_class_re().is_match(tok.utility) {
                    has_scroll_padding = true;
                }
                if padding.is_none() {
                    if let Some(caps) = block_padding_class_re().captures(tok.utility) {
                        if &caps[2] != "0" {
                            let side = if &caps[1] == "p" { "py" } else { &caps[1] };
                            let rep = format_class_parts(
                                &tok.variants,
                                &format!("scroll-{side}-{}", &caps[2]),
                                tok.important,
                                tok.raw.ends_with('!'),
                                tok.negative,
                            );
                            padding = Some((format!("@apply {raw}"), rep));
                        }
                    }
                }
            }
        }

        if !scrolls || has_scroll_padding {
            continue;
        }
        let Some((pad_found, replacement)) = padding else {
            continue;
        };
        let lc = ctx.line_col(rule.rule_start);
        ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: ctx.severity,
            message: format!(
                "`{}` scrolls and has `{pad_found}`, but no scroll padding: an item scrolled into view with the keyboard sits flush against the edge. Add `{replacement}`.",
                rule.raw_selector
            ),
            file: ctx.file.to_path_buf(),
            start: rule.rule_start,
            end: rule.rule_end,
            line: lc.line,
            column: lc.column,
            fix: None,
        });
    }
}
