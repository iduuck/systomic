use std::collections::HashMap;
use std::sync::OnceLock;

use oxc_ast::ast::{
    Expression, JSXAttributeItem, JSXAttributeName, JSXAttributeValue, JSXElement, JSXElementName,
    JSXOpeningElement, ObjectPropertyKind,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use regex::Regex;
use serde::Deserialize;

use crate::classes::{ClassToken, collect_from_jsx_attribute, split_classes};
use crate::diagnostic::Diagnostic;
use crate::helpers::css_lookup::{MatchedCssRule, SelectorTarget};
use crate::helpers::jsx::{
    attribute, class_attribute_of, file_matches_ignore, is_interactive_name, is_interactive_role,
    jsx_name, kebab_name, string_attribute,
};
use crate::helpers::styles::{
    StaticValue, StyleResolver, format_number, property_key, static_value, to_camel_case,
};
use crate::helpers::units::{css_length_to_px, spacing_to_px};
use crate::{CssRuleContext, JsRuleContext};

pub const RULE_NAME: &str = "min-hit-area";

const DEFAULT_MIN_SIZE: f64 = 24.0;
const INTERACTIVE_TAGS: &[&str] = &["button", "a", "input", "select", "summary"];
const HIT_HANDLERS: &[&str] = &["onClick", "onPointerDown", "onMouseDown", "onTouchStart"];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    min_size: Option<f64>,
    spacing: Option<f64>,
    components: Option<Vec<String>>,
    hit_area_classes: Option<HashMap<String, f64>>,
    ignore: Option<Vec<String>>,
    attributes: Option<Vec<String>>,
    callees: Option<Vec<String>>,
    style_attributes: Option<Vec<String>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PseudoName {
    After,
    Before,
}

impl PseudoName {
    fn as_str(self) -> &'static str {
        match self {
            Self::After => "after",
            Self::Before => "before",
        }
    }
}

#[derive(Default, Clone)]
struct Pseudo {
    used: bool,
    absolute: bool,
    pass_through: bool,
    top: Option<f64>,
    right: Option<f64>,
    bottom: Option<f64>,
    left: Option<f64>,
    width: Option<f64>,
    height: Option<f64>,
}

#[derive(Default, Clone)]
struct Target {
    width: Option<f64>,
    height: Option<f64>,
    positioned: bool,
    after: Pseudo,
    before: Pseudo,
    hit_area_classes: Vec<(String, f64)>,
}

impl Target {
    fn pseudo_mut(&mut self, name: PseudoName) -> &mut Pseudo {
        match name {
            PseudoName::After => &mut self.after,
            PseudoName::Before => &mut self.before,
        }
    }

    fn free_pseudo_raw(&self) -> Option<PseudoName> {
        if !self.after.used {
            Some(PseudoName::After)
        } else if !self.before.used {
            Some(PseudoName::Before)
        } else {
            None
        }
    }

    fn settle_hit_area_classes(&mut self) {
        let items = std::mem::take(&mut self.hit_area_classes);
        for (_, px) in items {
            let name = self.free_pseudo_raw().unwrap_or(PseudoName::After);
            *self.pseudo_mut(name) = Pseudo {
                used: true,
                absolute: true,
                pass_through: false,
                top: Some(-px),
                right: Some(-px),
                bottom: Some(-px),
                left: Some(-px),
                width: None,
                height: None,
            };
        }
    }
}

fn empty_hit_classes() -> &'static HashMap<String, f64> {
    static EMPTY: OnceLock<HashMap<String, f64>> = OnceLock::new();
    EMPTY.get_or_init(HashMap::new)
}

fn is_positioned(val: &str) -> bool {
    matches!(val, "relative" | "absolute" | "fixed" | "sticky")
}

fn parse_size_utility(utility: &str) -> Option<(&str, &str)> {
    if let Some(rest) = utility.strip_prefix("size-") {
        Some(("size", rest))
    } else if let Some(rest) = utility.strip_prefix("w-") {
        Some(("w", rest))
    } else if let Some(rest) = utility.strip_prefix("h-") {
        Some(("h", rest))
    } else {
        None
    }
}

fn parse_inset_utility(utility: &str) -> Option<(&str, &str)> {
    for prefix in [
        "inset-x-", "inset-y-", "inset-", "top-", "right-", "bottom-", "left-", "start-", "end-",
    ] {
        if let Some(rest) = utility.strip_prefix(prefix) {
            return Some((&prefix[..prefix.len() - 1], rest));
        }
    }
    None
}

fn apply_classes(
    target: &mut Target,
    tokens: &[ClassToken<'_>],
    spacing: f64,
    hit_area_classes: &HashMap<String, f64>,
    forced_pseudo: Option<PseudoName>,
) {
    for token in tokens {
        let variant: Option<Option<PseudoName>> = match (forced_pseudo, token.variants.len()) {
            (Some(p), 0) => Some(Some(p)),
            (Some(p), _) => {
                target.pseudo_mut(p).used = true;
                None
            }
            (None, 0) => Some(None),
            (None, 1) => match token.variants[0] {
                "after" => Some(Some(PseudoName::After)),
                "before" => Some(Some(PseudoName::Before)),
                _ => None,
            },
            (None, _) => {
                for v in &token.variants {
                    if *v == "after" {
                        target.after.used = true;
                    } else if *v == "before" {
                        target.before.used = true;
                    }
                }
                None
            }
        };

        let Some(variant) = variant else { continue };
        let sized = parse_size_utility(token.utility);

        let Some(pseudo_name) = variant else {
            if is_positioned(token.utility) {
                target.positioned = true;
            } else if token.utility == "static" {
                target.positioned = false;
            }
            if !token.negative {
                if let Some(&slop) = hit_area_classes.get(token.utility) {
                    target.positioned = true;
                    if !target
                        .hit_area_classes
                        .iter()
                        .any(|(n, _)| n == token.utility)
                    {
                        target
                            .hit_area_classes
                            .push((token.utility.to_string(), slop));
                    }
                }
                if let Some((dim, val)) = sized {
                    let px = spacing_to_px(val, spacing);
                    if dim != "h" {
                        target.width = px;
                    }
                    if dim != "w" {
                        target.height = px;
                    }
                }
            }
            continue;
        };

        let pseudo = target.pseudo_mut(pseudo_name);
        pseudo.used = true;
        if matches!(
            token.utility,
            "absolute" | "fixed" | "static" | "relative" | "sticky"
        ) {
            pseudo.absolute = matches!(token.utility, "absolute" | "fixed");
            continue;
        }
        if matches!(token.utility, "pointer-events-none" | "pointer-events-auto") {
            pseudo.pass_through = token.utility == "pointer-events-none";
            continue;
        }
        if let Some((dim, val)) = sized {
            let px = spacing_to_px(val, spacing).map(|p| if token.negative { -p } else { p });
            if dim != "h" {
                pseudo.width = px;
            }
            if dim != "w" {
                pseudo.height = px;
            }
            continue;
        }
        if let Some((side, val)) = parse_inset_utility(token.utility) {
            let px = spacing_to_px(val, spacing).map(|p| if token.negative { -p } else { p });
            match side {
                "inset" => {
                    pseudo.top = px;
                    pseudo.right = px;
                    pseudo.bottom = px;
                    pseudo.left = px;
                }
                "inset-x" => {
                    pseudo.left = px;
                    pseudo.right = px;
                }
                "inset-y" => {
                    pseudo.top = px;
                    pseudo.bottom = px;
                }
                "top" => pseudo.top = px,
                "right" | "end" => pseudo.right = px,
                "bottom" => pseudo.bottom = px,
                "left" | "start" => pseudo.left = px,
                _ => {}
            }
        }
    }
}

fn apply_declaration(
    target: &mut Target,
    property: &str,
    value: &StaticValue,
    pseudo: Option<PseudoName>,
) {
    let to_px = |v: &StaticValue| match v {
        StaticValue::Num(n) => Some(*n),
        StaticValue::Str(s) => css_length_to_px(s),
    };
    let as_str = |v: &StaticValue| match v {
        StaticValue::Str(s) => s.trim().to_string(),
        StaticValue::Num(n) => format_number(*n),
    };

    let Some(pseudo_name) = pseudo else {
        match property {
            "width" | "inlineSize" => target.width = to_px(value),
            "height" | "blockSize" => target.height = to_px(value),
            "position" => {
                let pos = as_str(value);
                if is_positioned(&pos) || pos == "static" {
                    target.positioned = pos != "static";
                }
            }
            _ => {}
        }
        return;
    };

    let el = target.pseudo_mut(pseudo_name);
    el.used = true;
    match property {
        "position" => {
            let pos = as_str(value);
            if matches!(
                pos.as_str(),
                "absolute" | "fixed" | "relative" | "sticky" | "static"
            ) {
                el.absolute = matches!(pos.as_str(), "absolute" | "fixed");
            }
        }
        "pointerEvents" => {
            el.pass_through = as_str(value) == "none";
        }
        "width" | "inlineSize" => el.width = to_px(value),
        "height" | "blockSize" => el.height = to_px(value),
        "inset" => {
            let parts: Vec<Option<f64>> = match value {
                StaticValue::Num(n) => vec![Some(*n)],
                StaticValue::Str(s) => s.split_whitespace().map(css_length_to_px).collect(),
            };
            let top = parts.first().copied().flatten();
            let right = parts.get(1).copied().flatten().or(top);
            let bottom = parts.get(2).copied().flatten().or(top);
            let left = parts.get(3).copied().flatten().or(right);
            el.top = top;
            el.right = right;
            el.bottom = bottom;
            el.left = left;
        }
        "insetBlock" => {
            let px = to_px(value);
            el.top = px;
            el.bottom = px;
        }
        "insetInline" => {
            let px = to_px(value);
            el.left = px;
            el.right = px;
        }
        "top" => el.top = to_px(value),
        "right" | "insetInlineEnd" => el.right = to_px(value),
        "bottom" => el.bottom = to_px(value),
        "left" | "insetInlineStart" => el.left = to_px(value),
        _ => {}
    }
}

fn apply_matched_css_rule(
    target: &mut Target,
    rule: &MatchedCssRule,
    spacing: f64,
    hit_area_classes: &HashMap<String, f64>,
) {
    if rule.conditional {
        return;
    }
    let pseudo = match rule.target {
        SelectorTarget::Base => None,
        SelectorTarget::After => Some(PseudoName::After),
        SelectorTarget::Before => Some(PseudoName::Before),
        SelectorTarget::State | SelectorTarget::WebkitScrollbar => return,
    };

    // Interleave declarations and `@apply` rules in exact source statement order.
    enum Item<'a> {
        Decl(&'a str, &'a str),
        Apply(&'a str),
    }
    let mut items: Vec<(usize, Item<'_>)> = Vec::with_capacity(rule.decls.len() + rule.applies.len());
    for d in &rule.decls {
        items.push((d.stmt_index, Item::Decl(&d.prop, &d.value)));
    }
    for a in &rule.applies {
        items.push((a.stmt_index, Item::Apply(&a.params)));
    }
    items.sort_by_key(|(idx, _)| *idx);

    for (_, item) in items {
        match item {
            Item::Decl(prop, value) => {
                let camel = to_camel_case(prop);
                // Base element dimensions from stylesheets are left to Stylelint.
                if pseudo.is_none()
                    && matches!(
                        camel.as_str(),
                        "width" | "inlineSize" | "height" | "blockSize"
                    )
                {
                    continue;
                }
                apply_declaration(
                    target,
                    &camel,
                    &StaticValue::Str(value.to_string()),
                    pseudo,
                );
            }
            Item::Apply(params) => {
                let tokens = split_classes(params);
                // Ignore base element size utilities in stylesheet `@apply` too? Keep consistent with base decls.
                let filtered: Vec<_> = if pseudo.is_none() {
                    tokens
                        .into_iter()
                        .filter(|t| !(t.variants.is_empty() && parse_size_utility(t.utility).is_some()))
                        .collect()
                } else {
                    tokens
                };
                apply_classes(target, &filtered, spacing, hit_area_classes, pseudo);
            }
        }
    }
}

struct HitArea {
    size: String,
    width: f64,
    height: f64,
    pseudo: Option<PseudoName>,
}

fn hit_area(target: &mut Target, min_size: f64) -> Option<HitArea> {
    target.settle_hit_area_classes();
    let (w, h) = (target.width, target.height);
    if w.is_none() && h.is_none() {
        return None;
    }
    if w.is_none_or(|v| v >= min_size) && h.is_none_or(|v| v >= min_size) {
        return None;
    }
    let size = match (w, h) {
        (Some(wv), Some(hv)) => format!("{}×{}px", format_number(wv), format_number(hv)),
        (Some(wv), None) => format!("{}px wide", format_number(wv)),
        (None, Some(hv)) => format!("{}px tall", format_number(hv)),
        (None, None) => unreachable!(),
    };
    let elem_w = w.unwrap_or(min_size);
    let elem_h = h.unwrap_or(min_size);
    let mut best = HitArea {
        size: size.clone(),
        width: elem_w,
        height: elem_h,
        pseudo: None,
    };
    for (name, pseudo) in [
        (PseudoName::After, &target.after),
        (PseudoName::Before, &target.before),
    ] {
        if !pseudo.absolute || pseudo.pass_through {
            continue;
        }
        let grow_x = -pseudo.left.unwrap_or(0.0) - pseudo.right.unwrap_or(0.0);
        let grow_y = -pseudo.top.unwrap_or(0.0) - pseudo.bottom.unwrap_or(0.0);
        let area_w = pseudo.width.unwrap_or(0.0).max(elem_w + grow_x);
        let area_h = pseudo.height.unwrap_or(0.0).max(elem_h + grow_y);
        if area_w <= elem_w && area_h <= elem_h && (area_w < elem_w || area_h < elem_h) {
            continue;
        }
        if area_w.min(area_h) > best.width.min(best.height) || best.pseudo.is_none() {
            best = HitArea {
                size: size.clone(),
                width: area_w,
                height: area_h,
                pseudo: Some(name),
            };
        }
    }
    Some(best)
}

fn slop_step(target: &Target, min_size: f64, spacing: f64) -> f64 {
    let smallest = target.width.unwrap_or(min_size).min(target.height.unwrap_or(min_size));
    (((min_size - smallest) / 2.0 / spacing) * 2.0).ceil() / 2.0
}

fn style_value_default(expr: &Expression<'_>) -> Option<StaticValue> {
    if let Expression::ObjectExpression(obj) = expr {
        for prop in &obj.properties {
            if let ObjectPropertyKind::ObjectProperty(p) = prop {
                if property_key(p).as_deref() == Some("default") {
                    return style_value_default(&p.value);
                }
            }
        }
        return None;
    }
    static_value(expr)
}

fn decorative_part_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(^|-)(indicator|icon)$").unwrap())
}

fn inner_part_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"-(thumb|control)$").unwrap())
}

fn decorative_thumb_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(^|-)(switch|toggle)(-|$)").unwrap())
}

fn root_family(name: &JSXElementName<'_>) -> Option<String> {
    match name {
        JSXElementName::MemberExpression(m) => {
            if m.property.name.as_str() == "Root" {
                let full = jsx_name(name);
                let obj = full.strip_suffix(".Root").unwrap_or(&full);
                Some(kebab_name(obj))
            } else {
                None
            }
        }
        _ => {
            let k = kebab_name(&jsx_name(name));
            Some(k.strip_suffix("-root").unwrap_or(&k).to_string())
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InteractKind {
    Control,
    Handler,
    Name,
}

fn interactivity(elem: &JSXOpeningElement<'_>, extra: &[String]) -> Option<InteractKind> {
    let name = jsx_name(&elem.name);
    if string_attribute(elem, "aria-hidden") == Some("true") {
        return None;
    }
    if name == "input" && string_attribute(elem, "type") == Some("hidden") {
        return None;
    }
    if INTERACTIVE_TAGS.contains(&name.as_str()) || extra.iter().any(|c| c == &name) {
        return Some(InteractKind::Control);
    }
    if let Some(role) = string_attribute(elem, "role") {
        if is_interactive_role(role) {
            return Some(InteractKind::Control);
        }
    }
    if elem.attributes.iter().any(|item| {
        matches!(
            item,
            JSXAttributeItem::Attribute(a)
                if matches!(&a.name, JSXAttributeName::Identifier(id) if HIT_HANDLERS.contains(&id.name.as_str()))
        )
    }) {
        return Some(InteractKind::Handler);
    }
    if decorative_part_re().is_match(&kebab_name(&name)) {
        return None;
    }
    if name.starts_with(|c: char| c.is_ascii_uppercase()) && is_interactive_name(&name) {
        Some(InteractKind::Name)
    } else {
        None
    }
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains('<') {
        return;
    }
    let raw: RawOptions = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        RawOptions::default()
    };
    if file_matches_ignore(ctx.rel_path, raw.ignore.as_deref()) {
        return;
    }

    let min_size = raw.min_size.unwrap_or(DEFAULT_MIN_SIZE);
    let spacing = raw.spacing.unwrap_or(4.0);
    let extra_components: &[String] = raw.components.as_deref().unwrap_or(&[]);
    let hit_area_classes: &HashMap<String, f64> = raw
        .hit_area_classes
        .as_ref()
        .unwrap_or_else(|| empty_hit_classes());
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

    let mut visitor = JsVisitor {
        ctx,
        min_size,
        spacing,
        extra_components,
        hit_area_classes,
        class_attrs,
        class_helpers,
        style_attrs,
        styles,
        consts,
        ancestor_roots: Vec::new(),
        parent_as_child_interactive: false,
        render_replaced_spans: std::collections::HashSet::new(),
    };
    visitor.visit_program(program);
}

#[derive(Debug, Clone)]
enum AncestorRoot {
    Element(Option<String>),
    AttrBarrier,
}

fn collect_render_prop_jsx_spans(expr: &Expression<'_>, out: &mut std::collections::HashSet<u32>) {
    match crate::helpers::jsx::unwrap_parens(expr) {
        Expression::JSXElement(el) => {
            out.insert(el.span.start);
        }
        Expression::ArrowFunctionExpression(a) => {
            for stmt in &a.body.statements {
                match stmt {
                    oxc_ast::ast::Statement::ExpressionStatement(e) => {
                        collect_render_prop_jsx_spans(&e.expression, out);
                    }
                    oxc_ast::ast::Statement::ReturnStatement(r) => {
                        if let Some(arg) = &r.argument {
                            collect_render_prop_jsx_spans(arg, out);
                        }
                    }
                    _ => {}
                }
            }
        }
        Expression::FunctionExpression(f) => {
            if let Some(body) = &f.body {
                for stmt in &body.statements {
                    if let oxc_ast::ast::Statement::ReturnStatement(r) = stmt {
                        if let Some(arg) = &r.argument {
                            collect_render_prop_jsx_spans(arg, out);
                        }
                    }
                }
            }
        }
        Expression::ConditionalExpression(c) => {
            collect_render_prop_jsx_spans(&c.consequent, out);
            collect_render_prop_jsx_spans(&c.alternate, out);
        }
        Expression::LogicalExpression(l) => {
            collect_render_prop_jsx_spans(&l.right, out);
        }
        _ => {}
    }
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    min_size: f64,
    spacing: f64,
    extra_components: &'c [String],
    hit_area_classes: &'c HashMap<String, f64>,
    class_attrs: &'c [String],
    class_helpers: &'c [String],
    style_attrs: &'c [String],
    styles: &'a StyleResolver<'a, 'a>,
    consts: &'a crate::classes::LocalConsts<'a, 'a>,
    /// Families of enclosing interactive component roots (`Switch.Root` -> `"switch"`).
    ancestor_roots: Vec<AncestorRoot>,
    parent_as_child_interactive: bool,
    render_replaced_spans: std::collections::HashSet<u32>,
}

impl<'a, 'b, 'c> JsVisitor<'a, 'b, 'c> {
    fn is_inside_own_root(&self, opening: &JSXOpeningElement<'a>) -> bool {
        let part = kebab_name(&jsx_name(&opening.name));
        let Some(m) = inner_part_re().find(&part) else {
            return false;
        };
        let own = &part[..m.start()];
        if part.ends_with("-thumb") && !decorative_thumb_re().is_match(own) {
            return false;
        }
        let mut crossed_barrier = false;
        for entry in self.ancestor_roots.iter().rev() {
            match entry {
                AncestorRoot::AttrBarrier => {
                    if crossed_barrier {
                        return false;
                    }
                    crossed_barrier = true;
                }
                AncestorRoot::Element(fam) => {
                    if fam.as_deref() == Some(own) {
                        return true;
                    }
                    if crossed_barrier {
                        return false;
                    }
                }
            }
        }
        false
    }

    fn check_element(&mut self, opening: &JSXOpeningElement<'a>, elem_start: u32) -> bool {
        let kind = interactivity(opening, self.extra_components);
        let hidden = string_attribute(opening, "aria-hidden") == Some("true");
        let replaces_ctrl =
            self.parent_as_child_interactive || self.render_replaced_spans.contains(&elem_start);
        let is_inter = match kind {
            Some(InteractKind::Control | InteractKind::Handler) => true,
            _ if !hidden && replaces_ctrl => true,
            Some(InteractKind::Name) => !self.is_inside_own_root(opening),
            None => false,
        };
        if !is_inter {
            return false;
        }

        let mut target = Target::default();
        let class_attr = class_attribute_of(opening, self.class_attrs);
        let mut literals = Vec::new();
        let css_matches = if let Some(attr) = class_attr {
            collect_from_jsx_attribute(
                self.ctx.source,
                attr,
                self.class_helpers,
                Some(self.consts),
                &mut literals,
            );
            if !self.ctx.stylesheets().is_empty() {
                Some(self.ctx.stylesheets().lookup_for_class_attr(
                    self.ctx.source,
                    attr,
                    self.class_helpers,
                    Some(self.consts),
                    self.ctx.project,
                ))
            } else {
                None
            }
        } else {
            None
        };

        // CSS cascade:
        // 1. Layered stylesheet rules (`@utility`, `@layer`) — same layer as Tailwind utilities,
        //    so inline utility classes beat them.
        if let Some(m) = &css_matches {
            for rule in m.rules.iter().filter(|r| r.layered && !r.conditional) {
                apply_matched_css_rule(&mut target, rule, self.spacing, self.hit_area_classes);
            }
        }

        // 2. Inline `className` Tailwind utilities.
        for lit in &literals {
            let tokens = split_classes(&lit.value);
            apply_classes(&mut target, &tokens, self.spacing, self.hit_area_classes, None);
        }

        // 3. Unlayered stylesheet rules — beat Tailwind's layered utilities.
        if let Some(m) = &css_matches {
            for rule in m.rules.iter().filter(|r| !r.layered && !r.conditional) {
                apply_matched_css_rule(&mut target, rule, self.spacing, self.hit_area_classes);
            }
        }

        let objects = self.styles.objects_of_element(opening, self.style_attrs);
        let mut stylex = !objects.is_empty() && !self.styles.imports.is_empty();
        for obj in &objects {
            for prop in &obj.properties {
                let ObjectPropertyKind::ObjectProperty(p) = prop else {
                    continue;
                };
                let Some(key) = property_key(p) else { continue };
                let pseudo = match key.as_str() {
                    ":after" | "::after" => Some(PseudoName::After),
                    ":before" | "::before" => Some(PseudoName::Before),
                    _ => None,
                };
                if let (Some(pn), Expression::ObjectExpression(inner_obj)) = (pseudo, &p.value) {
                    stylex = true;
                    for ip in &inner_obj.properties {
                        if let ObjectPropertyKind::ObjectProperty(inner_p) = ip {
                            if let (Some(ik), Some(iv)) =
                                (property_key(inner_p), style_value_default(&inner_p.value))
                            {
                                apply_declaration(&mut target, &to_camel_case(&ik), &iv, Some(pn));
                            }
                        }
                    }
                    continue;
                }
                if key.starts_with(':') || key.starts_with('@') {
                    continue;
                }
                if let Some(val) = style_value_default(&p.value) {
                    apply_declaration(&mut target, &to_camel_case(&key), &val, None);
                }
            }
        }

        let Some(area) = hit_area(&mut target, self.min_size) else {
            return true;
        };

        let name = jsx_name(&opening.name);
        let step = slop_step(&target, self.min_size, self.spacing);
        let step_str = format_number(step);
        let enough =
            area.pseudo.is_some() && area.width >= self.min_size && area.height >= self.min_size;

        let span = opening.name.span();
        let start = span.start as usize;
        let end = span.end as usize;

        if enough {
            if target.positioned || literals.is_empty() {
                return true;
            }
            let lc = self.ctx.line_col(start);
            self.ctx.diagnostics.push(Diagnostic {
                rule: RULE_NAME.to_string(),
                severity: self.ctx.severity,
                message: format!(
                    "`<{name}>` has a hit area pseudo-element, but isn't positioned itself: the pseudo-element is placed against another ancestor. Add `relative`."
                ),
                file: self.ctx.file.to_path_buf(),
                start,
                end,
                line: lc.line,
                column: lc.column,
                fix: None,
            });
            return true;
        }

        let pseudo = area.pseudo.or_else(|| target.free_pseudo_raw());
        let p_str = pseudo.map(PseudoName::as_str).unwrap_or("after");
        let replacement = if stylex {
            let inset_px = format_number(-step * self.spacing);
            format!("\"::{p_str}\": {{ content: \"''\", position: \"absolute\", inset: {inset_px} }}")
        } else {
            let mut parts = Vec::new();
            if !target.positioned {
                parts.push("relative".to_string());
            }
            if area.pseudo.is_none() {
                parts.push(format!("{p_str}:absolute"));
            }
            parts.push(format!("{p_str}:-inset-{step_str}"));
            parts.join(" ")
        };

        let lc = self.ctx.line_col(start);
        let min_str = format_number(self.min_size);
        let message = if area.pseudo.is_some() {
            format!(
                "`<{name}>` is {} and its hit area only reaches {}×{}px, under {min_str}px. Use `{replacement}`.",
                area.size,
                format_number(area.width),
                format_number(area.height)
            )
        } else {
            format!(
                "`<{name}>` is {}: too small to hit reliably. Extend its hit area to {min_str}px with a pseudo-element, without changing how it looks: `{replacement}`.",
                area.size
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
            fix: None,
        });
        true
    }
}

impl<'a, 'b, 'c> Visit<'a> for JsVisitor<'a, 'b, 'c> {
    fn visit_jsx_attribute(&mut self, attr: &oxc_ast::ast::JSXAttribute<'a>) {
        let is_render = matches!(
            &attr.name,
            oxc_ast::ast::JSXAttributeName::Identifier(id) if id.name.as_str() == "render"
        );
        if !is_render {
            self.ancestor_roots.push(AncestorRoot::AttrBarrier);
        }
        walk::walk_jsx_attribute(self, attr);
        if !is_render {
            self.ancestor_roots.pop();
        }
    }

    fn visit_jsx_element(&mut self, elem: &JSXElement<'a>) {
        let opening = &elem.opening_element;
        let is_inter = self.check_element(opening, elem.span.start);

        if is_inter {
            if let Some(render_attr) = attribute(opening, "render") {
                if let Some(JSXAttributeValue::ExpressionContainer(c)) = &render_attr.value {
                    if let Some(expr) = c.expression.as_expression() {
                        collect_render_prop_jsx_spans(expr, &mut self.render_replaced_spans);
                    }
                }
            }
        }

        let name = jsx_name(&opening.name);
        let own_root_fam = if is_inter
            && (self.extra_components.iter().any(|c| c == &name)
                || (name.starts_with(|c: char| c.is_ascii_uppercase())
                    && is_interactive_name(&name)))
        {
            root_family(&opening.name)
        } else {
            None
        };

        let has_as_child = attribute(opening, "asChild").is_some_and(|a| match &a.value {
            None => true,
            Some(JSXAttributeValue::ExpressionContainer(c)) => matches!(
                c.expression.as_expression(),
                Some(Expression::BooleanLiteral(b)) if b.value
            ),
            _ => false,
        });

        let prev_as_child = self.parent_as_child_interactive;
        self.parent_as_child_interactive = has_as_child && is_inter;
        self.ancestor_roots.push(AncestorRoot::Element(own_root_fam));
        walk::walk_jsx_element(self, elem);
        self.ancestor_roots.pop();
        self.parent_as_child_interactive = prev_as_child;
    }
}

fn interactive_css_selector(compound: &str) -> bool {
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    static ROLE_RE: OnceLock<Regex> = OnceLock::new();
    static CLASS_RE: OnceLock<Regex> = OnceLock::new();

    if TAG_RE
        .get_or_init(|| Regex::new(r"^(?:button|a|input|select|summary)(?:[^\w-]|$)").unwrap())
        .is_match(compound)
    {
        return true;
    }
    if let Some(caps) = ROLE_RE
        .get_or_init(|| Regex::new(r#"\[role=["']?([\w-]+)"#).unwrap())
        .captures(compound)
    {
        if is_interactive_role(&caps[1]) {
            return true;
        }
    }
    CLASS_RE
        .get_or_init(|| Regex::new(r"\.([\w-]+)").unwrap())
        .captures_iter(compound)
        .any(|c| is_interactive_name(&c[1]))
}

pub fn check_css(ctx: &mut CssRuleContext<'_, '_>) {
    static PSEUDO_END: OnceLock<Regex> = OnceLock::new();
    let pseudo_re = PSEUDO_END.get_or_init(|| Regex::new(r"^(.*?)::?(after|before)$").unwrap());

    let raw: RawOptions = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        RawOptions::default()
    };
    if file_matches_ignore(ctx.rel_path, raw.ignore.as_deref()) {
        return;
    }

    let min_size = raw.min_size.unwrap_or(DEFAULT_MIN_SIZE);
    let spacing = raw.spacing.unwrap_or(4.0);
    let hit_area_classes: &HashMap<String, f64> = raw
        .hit_area_classes
        .as_ref()
        .unwrap_or_else(|| empty_hit_classes());

    // Process layered rules first, then unlayered (matching CSS cascade), recording earliest rule index for reporting.
    let mut ordered_indices: Vec<usize> = Vec::with_capacity(ctx.css_rules.len());
    for (idx, r) in ctx.css_rules.iter().enumerate() {
        if r.layered {
            ordered_indices.push(idx);
        }
    }
    for (idx, r) in ctx.css_rules.iter().enumerate() {
        if !r.layered {
            ordered_indices.push(idx);
        }
    }

    let mut targets: HashMap<String, (Target, usize)> = HashMap::new();
    for idx in ordered_indices {
        let rule = &ctx.css_rules[idx];
        if rule.conditional {
            continue;
        }
        for raw_sel in rule.resolved_selector.split(',') {
            let selector: String = raw_sel.split_whitespace().collect::<Vec<_>>().join(" ");
            if selector.is_empty() {
                continue;
            }
            let (base, pseudo) = if let Some(caps) = pseudo_re.captures(&selector) {
                let p = if &caps[2] == "before" {
                    PseudoName::Before
                } else {
                    PseudoName::After
                };
                (caps[1].to_string(), Some(p))
            } else {
                (selector.clone(), None)
            };
            // Skip state pseudos like `:hover`.
            if base.contains(':') {
                continue;
            }
            let entry = targets
                .entry(base)
                .or_insert_with(|| (Target::default(), idx));
            if idx < entry.1 {
                entry.1 = idx;
            }
            for decl in &rule.decls {
                let prop = to_camel_case(&decl.prop.to_ascii_lowercase());
                apply_declaration(
                    &mut entry.0,
                    &prop,
                    &StaticValue::Str(decl.value.to_string()),
                    pseudo,
                );
            }
            for apply in &rule.applies {
                let tokens = split_classes(apply.params);
                apply_classes(&mut entry.0, &tokens, spacing, hit_area_classes, pseudo);
            }
        }
    }

    let mut sorted: Vec<_> = targets.into_iter().collect();
    sorted.sort_by_key(|(_, (_, rule_idx))| *rule_idx);

    for (selector, (mut target, rule_idx)) in sorted {
        let compound = selector
            .split(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '+' | '~'))
            .rfind(|s| !s.is_empty())
            .unwrap_or("");
        if !interactive_css_selector(compound) {
            continue;
        }
        let Some(area) = hit_area(&mut target, min_size) else {
            continue;
        };
        let rule = &ctx.css_rules[rule_idx];
        let lc = ctx.line_col(rule.rule_start);
        let enough = area.pseudo.is_some() && area.width >= min_size && area.height >= min_size;
        let min_str = format_number(min_size);

        let message = if enough {
            if target.positioned {
                continue;
            }
            format!(
                "`{selector}` has a hit area pseudo-element, but isn't positioned itself: the pseudo-element is placed against another ancestor. Add `position: relative`."
            )
        } else if area.pseudo.is_some() {
            format!(
                "`{selector}` is {} and its hit area only reaches {}×{}px, under {min_str}px. Grow the pseudo-element's negative inset.",
                area.size,
                format_number(area.width),
                format_number(area.height)
            )
        } else {
            let inset = format_number(slop_step(&target, min_size, spacing) * spacing);
            let pos = if target.positioned {
                ""
            } else {
                "position: relative; "
            };
            let free = target
                .free_pseudo_raw()
                .map(PseudoName::as_str)
                .unwrap_or("after");
            let replacement = format!(
                "{pos}{selector}::{free} {{ content: \"\"; position: absolute; inset: -{inset}px; }}"
            );
            format!(
                "`{selector}` is {}: too small to hit reliably. Extend its hit area to {min_str}px with a pseudo-element, without changing how it looks: `{replacement}`.",
                area.size
            )
        };

        ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: ctx.severity,
            message,
            file: ctx.file.to_path_buf(),
            start: rule.rule_start,
            end: rule.rule_end,
            line: lc.line,
            column: lc.column,
            fix: None,
        });
    }
}
