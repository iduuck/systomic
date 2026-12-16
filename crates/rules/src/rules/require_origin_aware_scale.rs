use std::collections::HashMap;
use std::sync::OnceLock;

use oxc_ast::ast::{
    Expression, ImportDeclarationSpecifier, JSXAttribute, JSXAttributeItem, JSXAttributeName,
    JSXAttributeValue, JSXChild, JSXElement, JSXElementName, JSXMemberExpressionObject,
    JSXOpeningElement, ObjectExpression, ObjectPropertyKind, Statement,
};
use oxc_ast_visit::{Visit, walk};
use regex::Regex;
use serde::Deserialize;

use crate::classes::{
    ClassLiteral, collect_from_jsx_attribute, collect_imported_class_strings, parse_class,
    split_classes,
};
use crate::diagnostic::Diagnostic;
use crate::helpers::css_lookup::{ElementCssMatches, SelectorTarget};
use crate::helpers::jsx::{attribute, jsx_name};
use crate::helpers::styles::{StyleResolver, property_key, static_style_value, to_camel_case};
use crate::{CssRuleContext, JsRuleContext};

pub const RULE_NAME: &str = "require-origin-aware-scale";

const DEFAULT_OVERLAY_PATTERN: &str = r"^(Popover|DropdownMenu|Dropdown|Menu|ContextMenu|Menubar|Select|Combobox|Autocomplete|Tooltip|HoverCard|PreviewCard|NavigationMenu)\.?(Content|SubContent|Popup|Positioner|Viewport|Panel)$";
const DEFAULT_ROLES: &[&str] = &["menu", "listbox", "tooltip"];
const MOTION_PROPS: &[&str] = &[
    "initial",
    "animate",
    "exit",
    "whileHover",
    "whileTap",
    "whileFocus",
    "whileInView",
    "whileDrag",
];
const SCALE_KEYS: &[&str] = &["scale", "scaleX", "scaleY"];
const ORIGIN_KEYS: &[&str] = &["transformOrigin", "originX", "originY"];

const RADIX_ORIGINS: &[(&str, &str)] = &[
    ("DropdownMenu", "--radix-dropdown-menu-content-transform-origin"),
    ("ContextMenu", "--radix-context-menu-content-transform-origin"),
    ("Menubar", "--radix-menubar-content-transform-origin"),
    ("Popover", "--radix-popover-content-transform-origin"),
    ("Tooltip", "--radix-tooltip-content-transform-origin"),
    ("HoverCard", "--radix-hover-card-content-transform-origin"),
    ("Select", "--radix-select-content-transform-origin"),
];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    overlay_pattern: Option<String>,
    overlays: Option<Vec<String>>,
    roles: Option<Vec<String>>,
    require_variable: Option<bool>,
    attributes: Option<Vec<String>>,
    callees: Option<Vec<String>>,
    style_attributes: Option<Vec<String>>,
}

fn default_overlay_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(DEFAULT_OVERLAY_PATTERN).unwrap())
}

fn zoom_class_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^zoom-(in|out)(-|$)").unwrap())
}

fn scale_class_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^scale(-[xy])?-").unwrap())
}

fn side_variant_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(data-\[side[=\]]|data-side|group-data-\[side)").unwrap())
}

fn scale_fn_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\bscale(3d|X|Y|Z)?\(").unwrap())
}

fn overlay_selector_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"\[data-side|\[role=["']?(menu|listbox|tooltip)\b|data-radix-popper|\[data-popper"#)
            .unwrap()
    })
}

fn css_class_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\.((?:\\.|[\w-])+)").unwrap())
}

fn root_name<'a>(name: &'a JSXElementName<'a>) -> Option<&'a str> {
    match name {
        JSXElementName::Identifier(id) => Some(id.name.as_str()),
        JSXElementName::IdentifierReference(id) => Some(id.name.as_str()),
        JSXElementName::MemberExpression(m) => {
            let mut cur = &m.object;
            while let JSXMemberExpressionObject::MemberExpression(inner) = cur {
                cur = &inner.object;
            }
            match cur {
                JSXMemberExpressionObject::IdentifierReference(id) => Some(id.name.as_str()),
                _ => None,
            }
        }
        _ => None,
    }
}

fn attr_expr<'a, 'e>(attr: Option<&'e JSXAttribute<'a>>) -> Option<&'e Expression<'a>> {
    match attr?.value.as_ref()? {
        JSXAttributeValue::ExpressionContainer(c) => c.expression.as_expression(),
        _ => None,
    }
}

fn attr_string<'a>(attr: Option<&'a JSXAttribute<'a>>) -> Option<String> {
    match attr?.value.as_ref()? {
        JSXAttributeValue::StringLiteral(s) => Some(s.value.to_string()),
        JSXAttributeValue::ExpressionContainer(c) => {
            c.expression.as_expression().and_then(static_style_value)
        }
        _ => None,
    }
}

fn has_key_deep(expr: Option<&Expression<'_>>, keys: &[&str], depth: u8) -> bool {
    let Some(expr) = expr else { return false };
    if depth > 6 {
        return false;
    }
    match expr {
        Expression::ObjectExpression(obj) => obj.properties.iter().any(|prop| {
            let ObjectPropertyKind::ObjectProperty(p) = prop else {
                return false;
            };
            let k = property_key(p).unwrap_or_default();
            keys.contains(&k.as_str()) || has_key_deep(Some(&p.value), keys, depth + 1)
        }),
        Expression::ConditionalExpression(c) => {
            has_key_deep(Some(&c.consequent), keys, depth + 1)
                || has_key_deep(Some(&c.alternate), keys, depth + 1)
        }
        _ => false,
    }
}

fn mentions_scale(expr: Option<&Expression<'_>>, depth: u8) -> bool {
    let Some(expr) = expr else { return false };
    if depth > 6 {
        return false;
    }
    if let Some(text) = static_style_value(expr) {
        return scale_fn_re().is_match(&text);
    }
    match expr {
        Expression::ConditionalExpression(c) => {
            mentions_scale(Some(&c.consequent), depth + 1)
                || mentions_scale(Some(&c.alternate), depth + 1)
        }
        Expression::LogicalExpression(l) => {
            mentions_scale(Some(&l.left), depth + 1) || mentions_scale(Some(&l.right), depth + 1)
        }
        Expression::TemplateLiteral(tpl) => tpl
            .quasis
            .iter()
            .any(|q| scale_fn_re().is_match(q.value.raw.as_str())),
        Expression::ObjectExpression(obj) => obj.properties.iter().any(|prop| {
            let ObjectPropertyKind::ObjectProperty(p) = prop else {
                return false;
            };
            let k = property_key(p).unwrap_or_default();
            SCALE_KEYS.contains(&k.as_str()) || mentions_scale(Some(&p.value), depth + 1)
        }),
        _ => false,
    }
}

fn obj_has_transition(obj: &ObjectExpression<'_>) -> bool {
    obj.properties.iter().any(|prop| {
        let ObjectPropertyKind::ObjectProperty(p) = prop else {
            return false;
        };
        let Some(k) = property_key(p) else { return false };
        let c = to_camel_case(&k);
        c == "transition" || c == "transitionProperty"
    })
}

fn obj_entry_values<'e, 'a>(expr: &'e Expression<'a>, out: &mut Vec<&'e Expression<'a>>) {
    if let Expression::ObjectExpression(obj) = expr {
        for prop in &obj.properties {
            if let ObjectPropertyKind::ObjectProperty(p) = prop {
                obj_entry_values(&p.value, out);
            }
        }
    } else {
        out.push(expr);
    }
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains('<')
        || (!ctx.source.contains("scale")
            && !ctx.source.contains("zoom-")
            && !ctx.source.contains("keyframes")
            && !ctx.source.contains("import")
            && ctx.styling.stylesheets.is_empty())
    {
        return;
    }
    let raw: RawOptions = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        RawOptions::default()
    };

    let custom_overlay_re = raw
        .overlay_pattern
        .as_deref()
        .and_then(|p| Regex::new(p).ok());
    let overlay_re: &Regex = custom_overlay_re
        .as_ref()
        .unwrap_or_else(|| default_overlay_re());
    let extra_overlays: &[String] = raw.overlays.as_deref().unwrap_or(&[]);
    let custom_roles = raw.roles;
    let require_variable = raw.require_variable.unwrap_or(false);
    let styling = ctx.styling;
    let class_attrs: &[String] = raw
        .attributes
        .as_deref()
        .unwrap_or(&styling.class_attributes);
    let class_helpers: &[String] = raw.callees.as_deref().unwrap_or(&styling.class_helpers);
    let style_attrs: &[String] = raw
        .style_attributes
        .as_deref()
        .unwrap_or(&styling.style_attributes);
    let styles = ctx.styles();
    let consts = ctx.consts();
    let program = ctx.program;

    let mut imports = HashMap::new();
    for stmt in &program.body {
        if let Statement::ImportDeclaration(decl) = stmt {
            let src = decl.source.value.as_str();
            if let Some(specs) = &decl.specifiers {
                for spec in specs {
                    let local = match spec {
                        ImportDeclarationSpecifier::ImportSpecifier(s) => s.local.name.as_str(),
                        ImportDeclarationSpecifier::ImportDefaultSpecifier(s) => {
                            s.local.name.as_str()
                        }
                        ImportDeclarationSpecifier::ImportNamespaceSpecifier(s) => {
                            s.local.name.as_str()
                        }
                    };
                    imports.insert(local, src);
                }
            }
        }
    }

    let mut visitor = JsVisitor {
        ctx,
        overlay_re,
        extra_overlays,
        custom_roles: custom_roles.as_deref(),
        require_variable,
        class_attrs,
        class_helpers,
        style_attrs,
        styles,
        consts,
        imports,
        checked_as_child_spans: std::collections::HashSet::new(),
    };
    visitor.visit_program(program);
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    overlay_re: &'c Regex,
    extra_overlays: &'c [String],
    custom_roles: Option<&'c [String]>,
    require_variable: bool,
    class_attrs: &'c [String],
    class_helpers: &'c [String],
    style_attrs: &'c [String],
    styles: &'a StyleResolver<'a, 'a>,
    consts: &'a crate::classes::LocalConsts<'a, 'a>,
    imports: HashMap<&'a str, &'a str>,
    checked_as_child_spans: std::collections::HashSet<u32>,
}

impl<'a, 'b, 'c> JsVisitor<'a, 'b, 'c> {
    fn accepts_value(&self, val: &str) -> bool {
        !self.require_variable || val.contains("var(") || val.contains("--")
    }

    fn class_literals(&self, opening: &JSXOpeningElement<'a>) -> Vec<ClassLiteral<'a>> {
        let mut out = Vec::new();
        for item in &opening.attributes {
            let JSXAttributeItem::Attribute(attr) = item else {
                continue;
            };
            let JSXAttributeName::Identifier(id) = &attr.name else {
                continue;
            };
            if self.class_attrs.iter().any(|a| a == id.name.as_str()) {
                collect_from_jsx_attribute(
                    self.ctx.source,
                    attr,
                    self.class_helpers,
                    Some(self.consts),
                    &mut out,
                );
                let mut imported = Vec::new();
                collect_imported_class_strings(
                    attr,
                    self.class_helpers,
                    self.ctx.module_summary(),
                    self.ctx.project,
                    &mut imported,
                );
                for (start, end, val) in imported {
                    out.push(ClassLiteral {
                        value: std::borrow::Cow::Owned(val),
                        value_start: None,
                        span_start: start,
                        span_end: end,
                    });
                }
            }
        }
        out
    }

    fn css_matches(&self, opening: &JSXOpeningElement<'a>) -> ElementCssMatches {
        let sheets = self.ctx.stylesheets();
        if sheets.is_empty() {
            return ElementCssMatches::default();
        }
        let mut merged = ElementCssMatches::default();
        for item in &opening.attributes {
            let JSXAttributeItem::Attribute(attr) = item else {
                continue;
            };
            let JSXAttributeName::Identifier(id) = &attr.name else {
                continue;
            };
            if self.class_attrs.iter().any(|a| a == id.name.as_str()) {
                let m = sheets.lookup_for_class_attr(
                    self.ctx.source,
                    attr,
                    self.class_helpers,
                    Some(self.consts),
                    self.ctx.project,
                );
                merged.rules.extend(m.rules);
                for (k, v) in m.keyframes {
                    merged.keyframes.entry(k).or_insert(v);
                }
                merged.has_css_module_ref |= m.has_css_module_ref;
            }
        }
        merged
    }

    fn is_overlay(&self, opening: &JSXOpeningElement<'a>) -> bool {
        let name = jsx_name(&opening.name);
        if self.extra_overlays.iter().any(|o| o == &name) || self.overlay_re.is_match(&name) {
            return true;
        }
        if let Some(role) = attr_string(attribute(opening, "role")) {
            let matches_role = match self.custom_roles {
                Some(rs) => rs.iter().any(|r| r == &role),
                None => DEFAULT_ROLES.contains(&role.as_str()),
            };
            if matches_role {
                return true;
            }
        }
        for lit in self.class_literals(opening) {
            if lit.value.contains("side")
                && split_classes(&lit.value)
                    .iter()
                    .any(|t| t.variants.iter().any(|v| side_variant_re().is_match(v)))
            {
                return true;
            }
        }
        let css = self.css_matches(opening);
        if css.rules.iter().any(|r| {
            overlay_selector_re().is_match(&r.selector)
                || r.applies.iter().any(|a| {
                    a.params.split_whitespace().any(|raw| {
                        parse_class(raw, 0)
                            .variants
                            .iter()
                            .any(|v| side_variant_re().is_match(v))
                    })
                })
        }) {
            return true;
        }
        false
    }

    fn keyframes_of(&self, name: &str) -> Option<&'a Expression<'a>> {
        let init = self.consts.get(name)?;
        let Expression::CallExpression(call) = init else {
            return None;
        };
        let is_kf = match &call.callee {
            Expression::Identifier(id) => id.name.as_str() == "keyframes",
            Expression::StaticMemberExpression(m) => m.property.name.as_str() == "keyframes",
            _ => false,
        };
        if is_kf {
            call.arguments.first().and_then(|a| a.as_expression())
        } else {
            None
        }
    }

    fn scales(&self, parts: &[&JSXOpeningElement<'a>]) -> bool {
        for &opening in parts {
            let lits = self.class_literals(opening);
            let mut has_transition = false;
            let mut tokens = Vec::new();
            for lit in &lits {
                for tok in split_classes(&lit.value) {
                    if tok.utility.starts_with("transition") || tok.utility.starts_with("animate-")
                    {
                        has_transition = true;
                    }
                    tokens.push(tok);
                }
            }
            if tokens.iter().any(|t| {
                zoom_class_re().is_match(t.utility)
                    || (scale_class_re().is_match(t.utility)
                        && (!t.variants.is_empty() || has_transition))
            }) {
                return true;
            }

            // Motion props
            for &prop in MOTION_PROPS {
                if has_key_deep(attr_expr(attribute(opening, prop)), SCALE_KEYS, 0) {
                    return true;
                }
            }
            if let Some(variants) = attr_expr(attribute(opening, "variants")) {
                let target = match variants {
                    Expression::Identifier(id) => self.consts.get(id.name.as_str()),
                    other => Some(other),
                };
                if has_key_deep(target, SCALE_KEYS, 0) {
                    return true;
                }
            }

            // Inline styles & StyleX
            for obj in self.styles.objects_of_element(opening, self.style_attrs) {
                let has_tr = obj_has_transition(obj);
                for prop in &obj.properties {
                    let ObjectPropertyKind::ObjectProperty(p) = prop else {
                        continue;
                    };
                    let Some(raw_k) = property_key(p) else {
                        continue;
                    };
                    let k = to_camel_case(&raw_k);
                    let mut vals = Vec::new();
                    obj_entry_values(&p.value, &mut vals);
                    if SCALE_KEYS.contains(&k.as_str()) && (vals.len() > 1 || has_tr) {
                        return true;
                    }
                    if k == "transform"
                        && vals.iter().any(|v| mentions_scale(Some(v), 0))
                        && (vals.len() > 1 || has_tr)
                    {
                        return true;
                    }
                    if k == "animationName" {
                        for v in vals {
                            if let Expression::Identifier(id) = v {
                                if mentions_scale(self.keyframes_of(id.name.as_str()), 0) {
                                    return true;
                                }
                            }
                        }
                    }
                }
            }

            // Stylesheet / CSS module rules
            let css = self.css_matches(opening);
            if !css.rules.is_empty() {
                let has_css_transition = has_transition
                    || css.rules.iter().any(|r| {
                        r.decls.iter().any(|d| {
                            d.prop.eq_ignore_ascii_case("transition")
                                || d.prop.eq_ignore_ascii_case("transition-property")
                        })
                    });
                let mut global_kf: Option<HashMap<String, Vec<(String, String)>>> = None;
                for r in &css.rules {
                    let is_state = r.conditional || r.target != SelectorTarget::Base;
                    for d in &r.decls {
                        let d_scales = d.prop.eq_ignore_ascii_case("scale")
                            || (d.prop.eq_ignore_ascii_case("transform")
                                && scale_fn_re().is_match(&d.value));
                        if d_scales && (is_state || has_css_transition) {
                            return true;
                        }
                        if d.prop.eq_ignore_ascii_case("animation")
                            || d.prop.eq_ignore_ascii_case("animation-name")
                        {
                            for word in d.value.split(|c: char| c.is_ascii_whitespace() || c == ',')
                            {
                                if word.is_empty() {
                                    continue;
                                }
                                let frames = css.keyframes.get(word).or_else(|| {
                                    global_kf
                                        .get_or_insert_with(|| {
                                            self.ctx
                                                .stylesheets()
                                                .load_all_global_keyframes(self.ctx.project)
                                        })
                                        .get(word)
                                });
                                if let Some(frames) = frames {
                                    if frames.iter().any(|(prop, val)| {
                                        prop.eq_ignore_ascii_case("scale")
                                            || (prop.eq_ignore_ascii_case("transform")
                                                && scale_fn_re().is_match(val))
                                    }) {
                                        return true;
                                    }
                                }
                            }
                        }
                    }
                    for a in &r.applies {
                        for tok in split_classes(&a.params) {
                            if zoom_class_re().is_match(tok.utility)
                                || (scale_class_re().is_match(tok.utility)
                                    && (!tok.variants.is_empty() || is_state || has_css_transition))
                            {
                                return true;
                            }
                        }
                    }
                }
            }
        }
        false
    }

    fn sets_origin(&self, parts: &[&JSXOpeningElement<'a>]) -> bool {
        for &opening in parts {
            for lit in self.class_literals(opening) {
                if split_classes(&lit.value)
                    .iter()
                    .any(|t| t.utility.starts_with("origin-") && self.accepts_value(t.utility))
                {
                    return true;
                }
            }
            let mut objects = self.styles.objects_of_element(opening, self.style_attrs);
            if let Some(Expression::ObjectExpression(mo)) = attr_expr(attribute(opening, "style")) {
                let ptr = mo.as_ref() as *const ObjectExpression;
                if !objects.iter().any(|o| std::ptr::eq(*o, ptr)) {
                    objects.push(mo.as_ref());
                }
            }
            for obj in objects {
                for prop in &obj.properties {
                    let ObjectPropertyKind::ObjectProperty(p) = prop else {
                        continue;
                    };
                    let Some(raw_k) = property_key(p) else {
                        continue;
                    };
                    let k = to_camel_case(&raw_k);
                    if !ORIGIN_KEYS.contains(&k.as_str()) {
                        continue;
                    }
                    if k != "transformOrigin" {
                        return true;
                    }
                    let mut vals = Vec::new();
                    obj_entry_values(&p.value, &mut vals);
                    if vals.iter().any(|v| {
                        let s = static_style_value(v);
                        self.accepts_value(s.as_deref().unwrap_or("--dynamic"))
                    }) {
                        return true;
                    }
                }
            }

            let css = self.css_matches(opening);
            if css.rules.iter().any(|r| {
                r.decls.iter().any(|d| {
                    d.prop.eq_ignore_ascii_case("transform-origin") && self.accepts_value(&d.value)
                }) || r.applies.iter().any(|a| {
                    split_classes(&a.params)
                        .iter()
                        .any(|t| t.utility.starts_with("origin-") && self.accepts_value(t.utility))
                })
            }) {
                return true;
            }
        }
        false
    }

    fn origin_variable(&self, overlay: &JSXOpeningElement<'a>) -> Option<&'static str> {
        let root = root_name(&overlay.name)?;
        let src = self.imports.get(root).copied()?;
        if src.starts_with("@base-ui") || src.starts_with("@base-ui-components") {
            return Some("--transform-origin");
        }
        if src.starts_with("@radix-ui/") || src == "radix-ui" {
            let name = jsx_name(&overlay.name);
            for &(prefix, var_name) in RADIX_ORIGINS {
                if name.starts_with(prefix) {
                    return Some(var_name);
                }
            }
        }
        None
    }

    fn check_overlay(&mut self, opening: &JSXOpeningElement<'a>, overlay: &JSXOpeningElement<'a>) {
        let parts: Vec<&JSXOpeningElement<'a>> = if std::ptr::eq(opening, overlay) {
            vec![opening]
        } else {
            vec![overlay, opening]
        };
        if !self.scales(&parts) || self.sets_origin(&parts) {
            return;
        }
        let hint = match self.origin_variable(overlay) {
            Some(var) => format!("`var({var})` (`origin-({var})`)"),
            None => "the side of the trigger, for example the popover library's origin variable (Radix `--radix-…-transform-origin`, Base UI `--transform-origin`)".to_string(),
        };
        let start = opening.span.start as usize;
        let end = opening.span.end as usize;
        let lc = self.ctx.line_col(start);
        self.ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: self.ctx.severity,
            message: format!(
                "`<{}>` scales from its center, away from the trigger. Set the transform origin to {hint}.",
                jsx_name(&opening.name)
            ),
            file: self.ctx.file.to_path_buf(),
            start,
            end,
            line: lc.line,
            column: lc.column,
            fix: None,
        });
    }
}

impl<'a, 'b, 'c> Visit<'a> for JsVisitor<'a, 'b, 'c> {
    fn visit_jsx_element(&mut self, elem: &JSXElement<'a>) {
        let opening = &elem.opening_element;
        let has_as_child = attribute(opening, "asChild").is_some();
        let own_is_overlay = self.is_overlay(opening);

        if has_as_child && own_is_overlay {
            for child in &elem.children {
                if let JSXChild::Element(child_el) = child {
                    self.checked_as_child_spans
                        .insert(child_el.opening_element.span.start);
                    if attribute(&child_el.opening_element, "asChild").is_none() {
                        self.check_overlay(&child_el.opening_element, opening);
                    }
                }
            }
        } else if !has_as_child
            && own_is_overlay
            && !self.checked_as_child_spans.contains(&opening.span.start)
        {
            self.check_overlay(opening, opening);
        }

        // Also support Base UI `render={<motion.div />}` prop.
        if own_is_overlay {
            if let Some(Expression::JSXElement(rendered)) = attr_expr(attribute(opening, "render"))
            {
                self.checked_as_child_spans
                    .insert(rendered.opening_element.span.start);
                self.check_overlay(&rendered.opening_element, opening);
            }
        }

        walk::walk_jsx_element(self, elem);
    }
}

pub fn check_css(ctx: &mut CssRuleContext<'_, '_>) {
    if !ctx.block_source.contains("scale")
        && !ctx.block_source.contains("zoom-")
        && !ctx.block_source.contains("animation")
    {
        return;
    }
    let raw: RawOptions = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        RawOptions::default()
    };
    let require_variable = raw.require_variable.unwrap_or(false);
    let accepts = |val: &str| !require_variable || val.contains("var(") || val.contains("--");

    // Index CSS rules by class name, preserving first-seen order.
    let mut class_order: Vec<String> = Vec::new();
    let mut by_class: HashMap<String, Vec<usize>> = HashMap::new();
    let cls_re = css_class_re();
    for (idx, rule) in ctx.css_rules.iter().enumerate() {
        for caps in cls_re.captures_iter(&rule.resolved_selector) {
            let name = caps[1].replace('\\', "");
            let entry = by_class.entry(name.clone()).or_insert_with(|| {
                class_order.push(name);
                Vec::new()
            });
            if entry.last().copied() != Some(idx) {
                entry.push(idx);
            }
        }
    }

    for name in class_order {
        let Some(rule_indices) = by_class.get(&name) else {
            continue;
        };
        let is_overlay = rule_indices.iter().any(|&idx| {
            let r = &ctx.css_rules[idx];
            overlay_selector_re().is_match(&r.resolved_selector)
                || r.applies.iter().any(|a| {
                    a.params.split_whitespace().any(|tok| {
                        parse_class(tok, 0)
                            .variants
                            .iter()
                            .any(|v| side_variant_re().is_match(v))
                    })
                })
        });
        if !is_overlay {
            continue;
        }

        let has_transition = rule_indices.iter().any(|&idx| {
            ctx.css_rules[idx].decls.iter().any(|d| {
                d.prop.eq_ignore_ascii_case("transition")
                    || d.prop.eq_ignore_ascii_case("transition-property")
            })
        });
        let exact_cls = format!(".{name}");

        let mut scaling_span: Option<(usize, usize)> = None;
        'outer: for &idx in rule_indices {
            let rule = &ctx.css_rules[idx];
            let is_state = rule.conditional
                || rule
                    .resolved_selector
                    .split(',')
                    .all(|p| p.trim() != exact_cls);
            for decl in &rule.decls {
                let scales = decl.prop.eq_ignore_ascii_case("scale")
                    || (decl.prop.eq_ignore_ascii_case("transform")
                        && scale_fn_re().is_match(decl.value));
                if scales && (is_state || has_transition) {
                    scaling_span = Some((decl.decl_start, decl.decl_end));
                    break 'outer;
                }
                if decl.prop.eq_ignore_ascii_case("animation")
                    || decl.prop.eq_ignore_ascii_case("animation-name")
                {
                    let uses_scale = decl
                        .value
                        .split(|c: char| c.is_ascii_whitespace() || c == ',')
                        .any(|word| {
                            ctx.css_keyframes.get(word).is_some_and(|frames| {
                                frames.iter().any(|f| {
                                    f.prop.eq_ignore_ascii_case("scale")
                                        || (f.prop.eq_ignore_ascii_case("transform")
                                            && scale_fn_re().is_match(f.value))
                                })
                            })
                        });
                    if uses_scale {
                        scaling_span = Some((decl.decl_start, decl.decl_end));
                        break 'outer;
                    }
                }
            }
        }
        if scaling_span.is_none() {
            for &idx in rule_indices {
                let rule = &ctx.css_rules[idx];
                for apply in &rule.applies {
                    if apply
                        .params
                        .split_whitespace()
                        .any(|raw| zoom_class_re().is_match(parse_class(raw, 0).utility))
                    {
                        scaling_span = Some((apply.at_rule_start, apply.at_rule_end));
                        break;
                    }
                }
                if scaling_span.is_some() {
                    break;
                }
            }
        }
        let Some((start, end)) = scaling_span else {
            continue;
        };

        let has_origin = rule_indices.iter().any(|&idx| {
            let r = &ctx.css_rules[idx];
            r.decls.iter().any(|d| {
                d.prop.eq_ignore_ascii_case("transform-origin") && accepts(d.value)
            }) || r.applies.iter().any(|a| {
                a.params.split_whitespace().any(|raw| {
                    let u = parse_class(raw, 0).utility;
                    u.starts_with("origin-") && accepts(u)
                })
            })
        });
        if has_origin {
            continue;
        }

        let lc = ctx.line_col(start);
        ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: ctx.severity,
            message: format!(
                "`.{name}` is a positioned overlay that scales from its center, away from the trigger. Set `transform-origin` to the trigger side (Radix `--radix-…-transform-origin`, Base UI `--transform-origin`)."
            ),
            file: ctx.file.to_path_buf(),
            start,
            end,
            line: lc.line,
            column: lc.column,
            fix: None,
        });
    }
}
