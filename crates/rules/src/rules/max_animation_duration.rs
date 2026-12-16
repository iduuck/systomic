use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use oxc_ast::ast::{
    BindingPatternKind, CallExpression, Class, Expression, Function, ImportDeclarationSpecifier,
    JSXAttribute, JSXAttributeName, JSXAttributeValue, JSXElement, ObjectExpression,
    ObjectProperty, ObjectPropertyKind, Statement, VariableDeclarator,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use regex::Regex;
use serde::Deserialize;

use crate::classes::{ClassLiteral, is_class_helper_call, split_classes};
use crate::diagnostic::Diagnostic;
use crate::helpers::durations::{
    AnimationCascade, AnimationDeclaration, DeclBranches, DurationCategory, animation_cascade,
    category_of_name, category_of_role, durations_of, format_ms, is_animation_property,
    is_duration_property, is_looping_class, tailwind_duration,
};
use crate::helpers::jsx::{
    file_matches_ignore, file_matches_ignore_in_pkg, jsx_name, kebab_name, string_attribute,
};
use crate::helpers::styles::{StyleResolver, property_key, static_style_value, to_camel_case};
use crate::{CssRuleContext, JsRuleContext};

pub const RULE_NAME: &str = "max-animation-duration";

const MOTION_PROPS: &[&str] = &[
    "transition",
    "animate",
    "initial",
    "exit",
    "whileHover",
    "whileTap",
    "whileFocus",
    "whileDrag",
    "whileInView",
    "variants",
];
const MOTION_DURATION_KEYS: &[&str] = &["duration", "visualDuration"];
const OVERLAY_PROPS: &[&str] = &["content", "title", "label", "overlay", "popup"];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLimits {
    press: Option<f64>,
    tooltip: Option<f64>,
    dropdown: Option<f64>,
    default: Option<f64>,
    toast: Option<f64>,
    modal: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    limits: Option<RawLimits>,
    components: Option<HashMap<String, DurationCategory>>,
    ignore: Option<Vec<String>>,
    attributes: Option<Vec<String>>,
    callees: Option<Vec<String>>,
    style_attributes: Option<Vec<String>>,
}

#[derive(Clone, Copy)]
struct Limits {
    press: f64,
    tooltip: f64,
    dropdown: f64,
    default: f64,
    toast: f64,
    modal: f64,
}

impl Limits {
    fn from_raw(raw: Option<&RawLimits>) -> Self {
        Self {
            press: raw
                .and_then(|l| l.press)
                .unwrap_or_else(|| DurationCategory::Press.default_limit()),
            tooltip: raw
                .and_then(|l| l.tooltip)
                .unwrap_or_else(|| DurationCategory::Tooltip.default_limit()),
            dropdown: raw
                .and_then(|l| l.dropdown)
                .unwrap_or_else(|| DurationCategory::Dropdown.default_limit()),
            default: raw
                .and_then(|l| l.default)
                .unwrap_or_else(|| DurationCategory::Default.default_limit()),
            toast: raw
                .and_then(|l| l.toast)
                .unwrap_or_else(|| DurationCategory::Toast.default_limit()),
            modal: raw
                .and_then(|l| l.modal)
                .unwrap_or_else(|| DurationCategory::Modal.default_limit()),
        }
    }

    fn get(self, cat: DurationCategory) -> f64 {
        match cat {
            DurationCategory::Press => self.press,
            DurationCategory::Tooltip => self.tooltip,
            DurationCategory::Dropdown => self.dropdown,
            DurationCategory::Default => self.default,
            DurationCategory::Toast => self.toast,
            DurationCategory::Modal => self.modal,
        }
    }

    fn min(self) -> f64 {
        self.press
            .min(self.tooltip)
            .min(self.dropdown)
            .min(self.default)
            .min(self.toast)
            .min(self.modal)
    }
}

fn empty_components() -> &'static HashMap<String, DurationCategory> {
    static EMPTY: OnceLock<HashMap<String, DurationCategory>> = OnceLock::new();
    EMPTY.get_or_init(HashMap::new)
}

fn trigger_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(^|-)trigger(-(styles?|variants|class(es|-name)?))?$").unwrap()
    })
}

fn sub_trigger_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(^|-)sub-?(menu-)?trigger(-|$)").unwrap())
}

fn alt_trigger_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(^|-)(menu|popover|listbox|combobox)-button$|(^|-)(tooltip|hovercard|hover-card)-anchor$|(^|-)disclosure$")
            .unwrap()
    })
}

fn root_or_provider_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(^|-)(root|provider)$").unwrap())
}

fn bare_tooltip_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(^|-)(tooltip|hover-?card|preview-card)$").unwrap())
}

fn bare_overlay_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(^|-)(tooltip|hover-?card|preview-card|dialog|modal|drawer|sheet|dropdown|menu|menubar|select|combobox|popover|listbox|autocomplete|command)$")
            .unwrap()
    })
}

fn overlay_content_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(^|-)(content|popup|positioner|portal|panel|items|options|viewport|backdrop|overlay)$")
            .unwrap()
    })
}

fn trigger_slot_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^trigger(-(styles?|variants|class(es|-name)?))?$").unwrap()
    })
}

fn family_strip_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"-(trigger(-(styles?|variants|class(es|-name)?))?|button|anchor|disclosure)$")
            .unwrap()
    })
}

fn menubar_or_group_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(^|-)(menubar(-root)?|popover-group)$").unwrap())
}

fn item_or_option_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(^|-)(item|option)$").unwrap())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OverlayPart {
    Trigger,
    Root,
}

fn overlay_part(name: &str, category: Option<DurationCategory>) -> Option<OverlayPart> {
    let cat = category?;
    if cat == DurationCategory::Toast {
        return None;
    }
    let kebab = kebab_name(name);
    if trigger_re().is_match(&kebab) && !sub_trigger_re().is_match(&kebab) {
        return Some(OverlayPart::Trigger);
    }
    if alt_trigger_re().is_match(&kebab) {
        return Some(OverlayPart::Trigger);
    }
    if root_or_provider_re().is_match(&kebab)
        || (cat == DurationCategory::Tooltip && bare_tooltip_re().is_match(&kebab))
    {
        return Some(OverlayPart::Root);
    }
    None
}

fn same_family(name: &str, family: &str) -> bool {
    let kebab = kebab_name(name);
    let tail = family.rsplit('-').next().unwrap_or(family);
    kebab == family
        || kebab.starts_with(&format!("{family}-"))
        || kebab == tail
        || kebab.ends_with(&format!("-{tail}"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StepKind {
    JsxElement,
    Property,
    Other,
}

#[derive(Clone)]
struct Step {
    kind: StepKind,
    name: String,
    category: Option<DurationCategory>,
    via: Option<String>,
}

fn style_value_branches(expr: &Expression<'_>) -> Option<Vec<String>> {
    if let Expression::ObjectExpression(obj) = expr {
        let mut out = Vec::new();
        for prop in &obj.properties {
            let ObjectPropertyKind::ObjectProperty(p) = prop else {
                return None;
            };
            out.extend(style_value_branches(&p.value)?);
        }
        return Some(out);
    }
    static_style_value(expr).map(|v| vec![v])
}

fn unwrap_ts_and_parens<'e, 'a>(mut expr: &'e Expression<'a>) -> &'e Expression<'a> {
    loop {
        match expr {
            Expression::ParenthesizedExpression(p) => expr = &p.expression,
            Expression::TSAsExpression(a) => expr = &a.expression,
            Expression::TSSatisfiesExpression(s) => expr = &s.expression,
            Expression::TSNonNullExpression(n) => expr = &n.expression,
            _ => return expr,
        }
    }
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains("duration")
        && !ctx.source.contains("Duration")
        && !ctx.source.contains("transition")
        && !ctx.source.contains("animation")
    {
        return;
    }
    let raw: RawOptions = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        RawOptions::default()
    };
    if file_matches_ignore_in_pkg(
        ctx.rel_path,
        ctx.file,
        &ctx.project.package_root(ctx.file),
        raw.ignore.as_deref(),
    ) {
        return;
    }

    let limits = Limits::from_raw(raw.limits.as_ref());
    let configured: &HashMap<String, DurationCategory> = raw
        .components
        .as_ref()
        .unwrap_or_else(|| empty_components());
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

    let mut wrapping = HashSet::new();
    let mut popups = HashSet::new();
    for stmt in &program.body {
        if let Statement::ImportDeclaration(decl) = stmt {
            let src = decl.source.value.as_str();
            let target = if src == "react-aria-components" {
                Some(&mut wrapping)
            } else if src == "@ariakit/react" || src == "@ariakit/react-core" {
                Some(&mut popups)
            } else {
                None
            };
            if let (Some(set), Some(specs)) = (target, &decl.specifiers) {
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
                    set.insert(local);
                }
            }
        }
    }

    let mut visitor = JsVisitor {
        ctx,
        limits,
        min_limit: limits.min(),
        configured,
        class_attrs,
        class_helpers,
        style_attrs,
        styles,
        consts,
        wrapping,
        popups,
        steps: Vec::new(),
        pending_attr: None,
        style_depth: 0,
        active_prop_depth: 0,
        seen_literals: HashSet::new(),
    };
    visitor.visit_program(program);
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    limits: Limits,
    min_limit: f64,
    configured: &'c HashMap<String, DurationCategory>,
    class_attrs: &'c [String],
    class_helpers: &'c [String],
    style_attrs: &'c [String],
    styles: &'a StyleResolver<'a, 'a>,
    consts: &'a crate::classes::LocalConsts<'a, 'a>,
    wrapping: HashSet<&'a str>,
    popups: HashSet<&'a str>,
    /// Outermost-to-innermost stack of named ancestors (JSXElement, Function, VariableDeclarator, Property).
    steps: Vec<Step>,
    pending_attr: Option<String>,
    style_depth: usize,
    active_prop_depth: usize,
    seen_literals: HashSet<(usize, usize)>,
}

impl<'a, 'b, 'c> JsVisitor<'a, 'b, 'c> {
    fn is_popup(&self, name: &str) -> bool {
        let head = name.split('.').next().unwrap_or(name);
        self.popups.contains(name) || self.popups.contains(head)
    }

    fn keeps_category(&self, name: &str) -> bool {
        let head = name.split('.').next().unwrap_or(name);
        self.configured.contains_key(name)
            || self.configured.contains_key(head)
            || self.wrapping.contains(head)
    }

    fn part_of(&self, name: &str, category: Option<DurationCategory>) -> Option<OverlayPart> {
        if self.keeps_category(name) {
            return None;
        }
        let part = overlay_part(name, category)?;
        if part == OverlayPart::Root
            && self.is_popup(name)
            && !root_or_provider_re().is_match(&kebab_name(name))
        {
            return None;
        }
        Some(part)
    }

    fn named_category(&self, name: &str) -> Option<DurationCategory> {
        self.configured
            .get(name)
            .copied()
            .or_else(|| category_of_name(name))
    }

    fn is_trigger_slot(step: &Step) -> bool {
        step.kind == StepKind::Property && trigger_slot_re().is_match(&kebab_name(&step.name))
    }

    fn trigger_kind(&self, step: &Step) -> Option<Option<DurationCategory>> {
        // Some(None) => "slot", Some(Some(cat)) => trigger of cat, None => not a trigger
        if Self::is_trigger_slot(step) {
            return Some(None);
        }
        if self.part_of(&step.name, step.category) == Some(OverlayPart::Trigger) {
            Some(step.category)
        } else {
            None
        }
    }

    fn family_of(step: &Step) -> Option<String> {
        if Self::is_trigger_slot(step) {
            return None;
        }
        let k = kebab_name(&step.name);
        let stripped = family_strip_re().replace(&k, "");
        if stripped.is_empty() {
            None
        } else {
            Some(stripped.into_owned())
        }
    }

    fn current_category(&self, press: bool) -> DurationCategory {
        // Innermost-first view of `self.steps`.
        let rev_steps: Vec<&Step> = self.steps.iter().rev().collect();
        let mut trigger_idx = rev_steps.iter().position(|s| self.trigger_kind(s).is_some());

        if let Some(ti) = trigger_idx {
            let trigger_step = rev_steps[ti];
            let in_component = trigger_step.kind != StepKind::JsxElement;
            let family = Self::family_of(trigger_step);
            let has_content_inside = rev_steps[..ti].iter().enumerate().any(|(idx, s)| {
                if s.via
                    .as_deref()
                    .is_some_and(|v| OVERLAY_PROPS.contains(&v))
                {
                    let owner_has_cat = rev_steps
                        .get(idx + 1)
                        .and_then(|parent| parent.category)
                        .is_some();
                    if owner_has_cat || s.category.is_some() {
                        return true;
                    }
                }
                let Some(cat) = s.category else { return false };
                let k = kebab_name(&s.name);
                if overlay_content_re().is_match(&k) {
                    return true;
                }
                if s.kind != StepKind::JsxElement {
                    return false;
                }
                if self.keeps_category(&s.name) || self.part_of(&s.name, Some(cat)).is_some() {
                    return self.keeps_category(&s.name);
                }
                if bare_overlay_re().is_match(&k) {
                    return in_component;
                }
                family.as_deref().is_some_and(|f| {
                    !same_family(&s.name, f) && item_or_option_re().is_match(&k)
                })
            });
            if has_content_inside {
                trigger_idx = None;
            }
        }

        let Some(ti) = trigger_idx else {
            if let Some(own) = rev_steps.iter().find(|s| s.kind == StepKind::JsxElement) {
                if let Some(cat) = own.category {
                    return cat;
                }
            }
            if press {
                return DurationCategory::Press;
            }
            for (idx, step) in rev_steps.iter().enumerate() {
                let Some(cat) = step.category else { continue };
                let child_via = if idx > 0 {
                    rev_steps[idx - 1].via.as_deref()
                } else {
                    None
                };
                let wraps = step.kind == StepKind::JsxElement
                    && cat == DurationCategory::Tooltip
                    && self.part_of(&step.name, Some(cat)) == Some(OverlayPart::Root);
                if wraps && (child_via.is_none() || child_via == Some("children")) {
                    continue;
                }
                return cat;
            }
            return DurationCategory::Default;
        };

        if press {
            return DurationCategory::Press;
        }

        let mut kinds: Vec<Option<DurationCategory>> = vec![self.trigger_kind(rev_steps[ti]).unwrap()];
        let mut rooted: HashSet<DurationCategory> = HashSet::new();
        let mut families: Vec<Option<String>> = vec![Self::family_of(rev_steps[ti])];

        let of_kind = |kinds: &[Option<DurationCategory>], cat: DurationCategory| -> bool {
            kinds.contains(&Some(cat))
                || (kinds.contains(&None)
                    && matches!(cat, DurationCategory::Dropdown | DurationCategory::Tooltip))
        };

        for (offset, step) in rev_steps[ti + 1..].iter().enumerate() {
            let rev_idx = ti + 1 + offset;
            let child_via = rev_steps[rev_idx - 1].via.as_deref();
            let Some(cat) = step.category else { continue };
            let k = kebab_name(&step.name);
            if menubar_or_group_re().is_match(&k) {
                continue;
            }
            if step.kind == StepKind::JsxElement {
                let part = self.part_of(&step.name, Some(cat));
                if part == Some(OverlayPart::Trigger) {
                    kinds.push(Some(cat));
                    families.push(Self::family_of(step));
                    continue;
                }
                let tooltip_around = cat == DurationCategory::Tooltip
                    && (rooted.contains(&DurationCategory::Tooltip)
                        || child_via.is_none()
                        || child_via == Some("children"));
                if part == Some(OverlayPart::Root)
                    && !of_kind(&kinds, cat)
                    && (k == "provider" || k.ends_with("-provider") || tooltip_around)
                {
                    continue;
                }
                let of_family = families
                    .iter()
                    .any(|f| f.as_deref().is_none_or(|fam| same_family(&step.name, fam)));
                let own_part = part.is_none()
                    && !self.keeps_category(&step.name)
                    && !self.is_popup(&step.name)
                    && of_kind(&kinds, cat)
                    && of_family;
                let is_root = (part == Some(OverlayPart::Root) && of_kind(&kinds, cat))
                    || (own_part && bare_overlay_re().is_match(&k));
                let via_overlay_prop =
                    child_via.is_some_and(|v| OVERLAY_PROPS.contains(&v));
                if is_root && !via_overlay_prop {
                    if let Some(pos) = kinds
                        .iter()
                        .position(|kd| *kd == Some(cat))
                        .or_else(|| kinds.iter().position(|kd| kd.is_none()))
                    {
                        kinds.remove(pos);
                    }
                    rooted.insert(cat);
                    continue;
                }
                if own_part && !overlay_content_re().is_match(&k) && !via_overlay_prop {
                    continue;
                }
            } else if self.trigger_kind(step).is_some()
                || ((of_kind(&kinds, cat) || rooted.contains(&cat))
                    && !overlay_content_re().is_match(&k))
            {
                continue;
            }
            return cat;
        }
        DurationCategory::Default
    }

    fn report(&mut self, found: &str, ms: f64, category: DurationCategory, start: usize, end: usize) {
        let limit = self.limits.get(category);
        if ms <= limit {
            return;
        }
        let lc = self.ctx.line_col(start);
        self.ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: self.ctx.severity,
            message: format!(
                "`{found}` is {}. {} stay at or under {}ms: shorter animations feel more responsive.",
                format_ms(ms),
                category.label(),
                crate::helpers::styles::format_number(limit)
            ),
            file: self.ctx.file.to_path_buf(),
            start,
            end,
            line: lc.line,
            column: lc.column,
            fix: None,
        });
    }

    fn check_literals(&mut self, literals: Vec<ClassLiteral<'a>>) {
        for lit in literals {
            if !lit.value.contains("duration-") {
                continue;
            }
            if !self.seen_literals.insert((lit.span_start, lit.span_end)) {
                continue;
            }
            let tokens = split_classes(&lit.value);
            if tokens.iter().any(|t| is_looping_class(t.utility)) {
                continue;
            }
            let mut press: Option<bool> = None;
            for tok in &tokens {
                let Some(ms) = tailwind_duration(tok.utility) else {
                    continue;
                };
                if ms <= self.min_limit {
                    continue;
                }
                let is_press = *press.get_or_insert_with(|| {
                    tokens.iter().any(|t| t.variants.contains(&"active"))
                });
                let cat = self.current_category(is_press);
                let (start, end) = lit.token_span(tok);
                self.report(tok.raw, ms, cat, start, end);
            }
        }
    }

    fn resolve_object<'e>(&self, expr: &'e Expression<'a>) -> Option<&'e ObjectExpression<'a>>
    where
        'a: 'e,
    {
        match unwrap_ts_and_parens(expr) {
            Expression::ObjectExpression(obj) => Some(obj.as_ref()),
            Expression::Identifier(id) => {
                if let Some(Expression::ObjectExpression(obj)) = self.consts.get(id.name.as_str()) {
                    Some(obj.as_ref())
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn check_motion<'e>(
        &mut self,
        obj: &'e ObjectExpression<'a>,
        press: bool,
        seen: &mut HashSet<usize>,
    ) where
        'a: 'e,
    {
        let ptr = obj as *const ObjectExpression as usize;
        if !seen.insert(ptr) {
            return;
        }
        let repeats = obj.properties.iter().any(|p| {
            matches!(
                p,
                ObjectPropertyKind::ObjectProperty(prop) if property_key(prop).as_deref() == Some("repeat")
            )
        });
        for prop in &obj.properties {
            let ObjectPropertyKind::ObjectProperty(p) = prop else {
                continue;
            };
            let Some(k) = property_key(p) else { continue };
            if MOTION_DURATION_KEYS.contains(&k.as_str()) && !repeats {
                if let Expression::NumericLiteral(n) = &p.value {
                    let ms = n.value * 1000.0;
                    if ms > self.min_limit {
                        let cat = self.current_category(press);
                        let start = n.span.start as usize;
                        let end = n.span.end as usize;
                        self.report(
                            &format!("{k}: {}", crate::helpers::styles::format_number(n.value)),
                            ms,
                            cat,
                            start,
                            end,
                        );
                    }
                    continue;
                }
            }
            if let Some(nested) = self.resolve_object(&p.value) {
                self.check_motion(nested, press || k == "whileTap", seen);
            }
        }
    }

    fn spread_object<'e>(&self, expr: &'e Expression<'a>) -> Option<&'e ObjectExpression<'a>>
    where
        'a: 'e,
    {
        let inner = unwrap_ts_and_parens(expr);
        if matches!(
            inner,
            Expression::ConditionalExpression(_) | Expression::LogicalExpression(_)
        ) {
            return None;
        }
        if let Some(obj) = self.resolve_object(inner) {
            return Some(obj);
        }
        let mut objs = Vec::new();
        self.styles.objects_of(inner, &mut objs);
        if objs.len() == 1 {
            Some(objs[0])
        } else {
            None
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_obj_decls<'e>(
        &self,
        obj: &'e ObjectExpression<'a>,
        own_ptr: *const ObjectProperty<'a>,
        own_leaf: &str,
        skip_unknown: bool,
        out_keys: &mut Vec<String>,
        out_vals: &mut Vec<Option<Vec<String>>>,
        path: &mut HashSet<usize>,
    ) where
        'a: 'e,
    {
        let ptr = obj as *const ObjectExpression as usize;
        if !path.insert(ptr) {
            return;
        }
        for child in &obj.properties {
            match child {
                ObjectPropertyKind::SpreadProperty(sp) => {
                    if let Some(spread_obj) = self.spread_object(&sp.argument) {
                        self.collect_obj_decls(
                            spread_obj,
                            own_ptr,
                            own_leaf,
                            skip_unknown,
                            out_keys,
                            out_vals,
                            path,
                        );
                    } else if !skip_unknown {
                        out_keys.push("animation".to_string());
                        out_vals.push(None);
                    }
                }
                ObjectPropertyKind::ObjectProperty(p) => {
                    let Some(k) = property_key(p) else { continue };
                    out_keys.push(k);
                    if std::ptr::eq(p.as_ref(), own_ptr) {
                        out_vals.push(Some(vec![own_leaf.to_string()]));
                    } else {
                        out_vals.push(style_value_branches(&p.value));
                    }
                }
            }
        }
        path.remove(&ptr);
    }

    fn compute_cascade<'e>(
        &self,
        parent_obj: &'e ObjectExpression<'a>,
        own_prop: &ObjectProperty<'a>,
        own_leaf: &str,
        skip_unknown: bool,
    ) -> AnimationCascade
    where
        'a: 'e,
    {
        let mut keys = Vec::new();
        let mut vals = Vec::new();
        let mut path = HashSet::new();
        self.collect_obj_decls(
            parent_obj,
            own_prop as *const ObjectProperty<'a>,
            own_leaf,
            skip_unknown,
            &mut keys,
            &mut vals,
            &mut path,
        );
        let decls: Vec<AnimationDeclaration<'_>> = keys
            .iter()
            .zip(vals)
            .map(|(k, v)| AnimationDeclaration {
                property: k.as_str(),
                value: match v {
                    None => DeclBranches::Unknown,
                    Some(list) => DeclBranches::Many(list),
                },
                important: false,
            })
            .collect();
        animation_cascade(&decls)
    }

    fn check_style_leaves<'e>(
        &mut self,
        parent_obj: &'e ObjectExpression<'a>,
        prop: &ObjectProperty<'a>,
        property: &str,
        expr: &Expression<'a>,
        press: bool,
    ) where
        'a: 'e,
    {
        if let Expression::ObjectExpression(nested) = expr {
            for p in &nested.properties {
                if let ObjectPropertyKind::ObjectProperty(inner) = p {
                    let is_active = property_key(inner).as_deref() == Some(":active");
                    self.check_style_leaves(
                        parent_obj,
                        prop,
                        property,
                        &inner.value,
                        press || is_active,
                    );
                }
            }
            return;
        }
        let Some(raw) = static_style_value(expr) else {
            return;
        };
        let cascade = if is_animation_property(property) {
            Some(self.compute_cascade(parent_obj, prop, &raw, property == "animation"))
        } else {
            None
        };
        let found_durations = durations_of(property, &raw, cascade.as_ref());
        if found_durations.is_empty() {
            return;
        }
        let cat = self.current_category(press);
        let span = expr.span();
        let start = span.start as usize;
        let end = span.end as usize;
        let raw_text = self.ctx.source.get(start..end).unwrap_or("");
        let found = format!("{property}: {raw_text}");
        for d in found_durations {
            self.report(&found, d.ms, cat, start, end);
        }
    }

    fn check_class_expr_with_steps(&mut self, expr: &Expression<'a>, depth: u8) {
        if depth > 10 {
            return;
        }
        match unwrap_ts_and_parens(expr) {
            Expression::ObjectExpression(obj) => {
                for prop in &obj.properties {
                    match prop {
                        ObjectPropertyKind::SpreadProperty(s) => {
                            self.check_class_expr_with_steps(&s.argument, depth + 1);
                        }
                        ObjectPropertyKind::ObjectProperty(p) => {
                            let key = property_key(p);
                            let pushed = if let Some(ref k) = key {
                                let cat = self.named_category(k);
                                self.steps.push(Step {
                                    kind: StepKind::Property,
                                    name: k.clone(),
                                    category: cat,
                                    via: None,
                                });
                                true
                            } else {
                                false
                            };
                            if let oxc_ast::ast::PropertyKey::StringLiteral(lit) = &p.key {
                                self.check_literals(vec![crate::classes::literal_from_string(
                                    self.ctx.source,
                                    lit,
                                )]);
                            }
                            self.check_class_expr_with_steps(&p.value, depth + 1);
                            if pushed {
                                self.steps.pop();
                            }
                        }
                    }
                }
            }
            Expression::CallExpression(call) if is_class_helper_call(call, self.class_helpers) => {
                for arg in &call.arguments {
                    if let Some(e) = arg.as_expression() {
                        self.check_class_expr_with_steps(e, depth + 1);
                    }
                }
            }
            Expression::ArrayExpression(arr) => {
                for el in &arr.elements {
                    if let Some(e) = el.as_expression() {
                        self.check_class_expr_with_steps(e, depth + 1);
                    }
                }
            }
            Expression::ConditionalExpression(c) => {
                self.check_class_expr_with_steps(&c.consequent, depth + 1);
                self.check_class_expr_with_steps(&c.alternate, depth + 1);
            }
            Expression::LogicalExpression(l) => {
                self.check_class_expr_with_steps(&l.left, depth + 1);
                self.check_class_expr_with_steps(&l.right, depth + 1);
            }
            other => {
                let mut lits = Vec::new();
                let mut seen = HashSet::new();
                crate::classes::collect_from_expr(
                    self.ctx.source,
                    other,
                    self.class_helpers,
                    Some(self.consts),
                    0,
                    &mut seen,
                    &mut lits,
                );
                self.check_literals(lits);
            }
        }
    }
}

impl<'a, 'b, 'c> Visit<'a> for JsVisitor<'a, 'b, 'c> {
    fn visit_function(&mut self, func: &Function<'a>, flags: oxc_semantic::ScopeFlags) {
        let pushed = if let Some(id) = &func.id {
            let name = id.name.to_string();
            let cat = self.named_category(&name);
            self.steps.push(Step {
                kind: StepKind::Other,
                name,
                category: cat,
                via: None,
            });
            true
        } else {
            false
        };
        walk::walk_function(self, func, flags);
        if pushed {
            self.steps.pop();
        }
    }

    fn visit_class(&mut self, class: &Class<'a>) {
        let pushed = if let Some(id) = &class.id {
            let name = id.name.to_string();
            let cat = self.named_category(&name);
            self.steps.push(Step {
                kind: StepKind::Other,
                name,
                category: cat,
                via: None,
            });
            true
        } else {
            false
        };
        walk::walk_class(self, class);
        if pushed {
            self.steps.pop();
        }
    }

    fn visit_variable_declarator(&mut self, decl: &VariableDeclarator<'a>) {
        let pushed = if let BindingPatternKind::BindingIdentifier(id) = &decl.id.kind {
            let name = id.name.to_string();
            let cat = self.named_category(&name);
            self.steps.push(Step {
                kind: StepKind::Other,
                name,
                category: cat,
                via: None,
            });
            true
        } else {
            false
        };
        walk::walk_variable_declarator(self, decl);
        if pushed {
            self.steps.pop();
        }
    }

    fn visit_jsx_element(&mut self, elem: &JSXElement<'a>) {
        let opening = &elem.opening_element;
        let name = jsx_name(&opening.name);
        let role = string_attribute(opening, "role");
        let cat = self
            .named_category(&name)
            .or_else(|| role.and_then(category_of_role));
        let via = self.pending_attr.take();
        self.steps.push(Step {
            kind: StepKind::JsxElement,
            name,
            category: cat,
            via,
        });
        walk::walk_jsx_element(self, elem);
        self.steps.pop();
    }

    fn visit_jsx_attribute(&mut self, attr: &JSXAttribute<'a>) {
        let attr_name = match &attr.name {
            JSXAttributeName::Identifier(id) => Some(id.name.as_str()),
            _ => None,
        };
        if let Some(name) = attr_name {
            if self.class_attrs.iter().any(|a| a == name) {
                match &attr.value {
                    Some(JSXAttributeValue::StringLiteral(lit)) => {
                        self.check_literals(vec![crate::classes::literal_from_string(
                            self.ctx.source,
                            lit,
                        )]);
                    }
                    Some(JSXAttributeValue::ExpressionContainer(c)) => {
                        if let Some(expr) = c.expression.as_expression() {
                            self.check_class_expr_with_steps(expr, 0);
                        }
                    }
                    _ => {}
                }
            }
            if MOTION_PROPS.contains(&name) {
                if let Some(JSXAttributeValue::ExpressionContainer(c)) = &attr.value {
                    if let Some(expr) = c.expression.as_expression() {
                        if let Some(obj) = self.resolve_object(expr) {
                            let mut seen = HashSet::new();
                            self.check_motion(obj, name == "whileTap", &mut seen);
                        }
                    }
                }
            }
        }

        let is_style = attr_name
            .is_some_and(|n| self.style_attrs.iter().any(|s| s == n));
        let prev_attr = self.pending_attr.replace(attr_name.unwrap_or("").to_string());
        if is_style {
            self.style_depth += 1;
            walk::walk_jsx_attribute(self, attr);
            self.style_depth -= 1;
        } else {
            walk::walk_jsx_attribute(self, attr);
        }
        self.pending_attr = prev_attr;
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if self.styles.imports.is_create(call) || self.styles.imports.is_props(call) {
            self.style_depth += 1;
            walk::walk_call_expression(self, call);
            self.style_depth -= 1;
            return;
        }
        if is_class_helper_call(call, self.class_helpers) {
            for arg in &call.arguments {
                if let Some(e) = arg.as_expression() {
                    self.check_class_expr_with_steps(e, 0);
                }
            }
        }
        walk::walk_call_expression(self, call);
    }

    fn visit_object_property(&mut self, prop: &ObjectProperty<'a>) {
        let key = property_key(prop);
        let is_active = key.as_deref() == Some(":active");
        let pushed = if let Some(ref k) = key {
            let cat = self.named_category(k);
            self.steps.push(Step {
                kind: StepKind::Property,
                name: k.clone(),
                category: cat,
                via: None,
            });
            true
        } else {
            false
        };
        if is_active {
            self.active_prop_depth += 1;
        }
        walk::walk_object_property(self, prop);
        if is_active {
            self.active_prop_depth -= 1;
        }
        if pushed {
            self.steps.pop();
        }
    }

    fn visit_object_expression(&mut self, obj: &ObjectExpression<'a>) {
        if self.style_depth > 0 {
            for prop in &obj.properties {
                let ObjectPropertyKind::ObjectProperty(p) = prop else {
                    continue;
                };
                let Some(raw_k) = property_key(p) else {
                    continue;
                };
                let property = if raw_k.contains('-') {
                    to_camel_case(&raw_k)
                } else {
                    raw_k
                };
                if !is_duration_property(&property) {
                    continue;
                }
                self.check_style_leaves(
                    obj,
                    p,
                    &property,
                    &p.value,
                    self.active_prop_depth > 0,
                );
            }
        }
        walk::walk_object_expression(self, obj);
    }
}

fn category_of_css_selectors(own: &str, ancestors: &[&str]) -> DurationCategory {
    if let Some(cat) = category_of_name(own) {
        return cat;
    }
    let has_active = std::iter::once(own)
        .chain(ancestors.iter().copied())
        .any(|s| s.contains(":active"));
    if has_active {
        return DurationCategory::Press;
    }
    for &anc in ancestors {
        if let Some(cat) = category_of_name(anc) {
            return cat;
        }
    }
    DurationCategory::Default
}

pub fn check_css(ctx: &mut CssRuleContext<'_, '_>) {
    if !ctx.block_source.contains("transition")
        && !ctx.block_source.contains("animation")
        && !ctx.block_source.contains("duration-")
    {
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

    let limits = Limits::from_raw(raw.limits.as_ref());

    for rule in ctx.css_rules {
        let cat = category_of_css_selectors(rule.raw_selector, &rule.ancestor_selectors);
        let limit = limits.get(cat);

        // Compute animation cascade lazily only if this rule has an animation/animation-duration decl.
        let mut cached_cascade: Option<AnimationCascade> = None;

        for decl in &rule.decls {
            let prop_lower = decl.prop.to_ascii_lowercase();
            if !matches!(
                prop_lower.as_str(),
                "transition" | "transition-duration" | "animation" | "animation-duration"
            ) {
                continue;
            }
            let cascade_ref = if is_animation_property(&prop_lower) {
                let c = cached_cascade.get_or_insert_with(|| {
                    let all_decls: Vec<AnimationDeclaration<'_>> = rule
                        .decls
                        .iter()
                        .map(|d| AnimationDeclaration {
                            property: d.prop,
                            value: DeclBranches::Single(d.value),
                            important: d.important,
                        })
                        .collect();
                    animation_cascade(&all_decls)
                });
                Some(&*c)
            } else {
                None
            };
            for d in durations_of(&prop_lower, decl.value, cascade_ref) {
                if d.ms <= limit {
                    continue;
                }
                let start = decl.value_start + d.offset;
                let end = start + d.raw.len();
                let lc = ctx.line_col(start);
                ctx.diagnostics.push(Diagnostic {
                    rule: RULE_NAME.to_string(),
                    severity: ctx.severity,
                    message: format!(
                        "`{}: {}` is {}. {} stay at or under {}ms: shorter animations feel more responsive.",
                        decl.prop,
                        decl.value,
                        format_ms(d.ms),
                        cat.label(),
                        crate::helpers::styles::format_number(limit)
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

        for apply in &rule.applies {
            if !apply.params.contains("duration-") {
                continue;
            }
            let tokens = split_classes(apply.params);
            if tokens.iter().any(|t| is_looping_class(t.utility)) {
                continue;
            }
            for tok in &tokens {
                let Some(ms) = tailwind_duration(tok.utility) else {
                    continue;
                };
                if ms <= limit {
                    continue;
                }
                let start = apply.params_start + tok.offset;
                let end = start + tok.raw.len();
                let lc = ctx.line_col(start);
                ctx.diagnostics.push(Diagnostic {
                    rule: RULE_NAME.to_string(),
                    severity: ctx.severity,
                    message: format!(
                        "`@apply {}` is {}. {} stay at or under {}ms: shorter animations feel more responsive.",
                        tok.raw,
                        format_ms(ms),
                        cat.label(),
                        crate::helpers::styles::format_number(limit)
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
    }
}
