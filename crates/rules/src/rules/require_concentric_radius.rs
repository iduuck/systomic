use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use oxc_ast::ast::{
    Expression, JSXChild, JSXElement, JSXOpeningElement, ObjectExpression, ObjectPropertyKind,
    Statement,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use regex::Regex;
use serde::Deserialize;

use crate::classes::{
    ClassLiteral, ClassToken, collect_from_jsx_attribute, format_class_with_utility, split_classes,
};
use crate::diagnostic::Diagnostic;
use crate::helpers::jsx::file_matches_ignore;
use crate::helpers::styles::{
    StaticValue, StyleResolver, property_key, static_value, to_camel_case,
};
use crate::helpers::units::{TAILWIND_RADII, css_length_to_px, format_px, spacing_to_px};
use crate::{CssRuleContext, JsRuleContext};

pub const RULE_NAME: &str = "require-concentric-radius";

const CORNERS: &[&str] = &[
    "t", "r", "b", "l", "s", "e", "tl", "tr", "br", "bl", "ss", "se", "es", "ee",
];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    spacing: Option<f64>,
    radii: Option<HashMap<String, f64>>,
    ignore: Option<Vec<String>>,
    attributes: Option<Vec<String>>,
    callees: Option<Vec<String>>,
    style_attributes: Option<Vec<String>>,
}

fn default_radii_map() -> &'static HashMap<String, f64> {
    static MAP: OnceLock<HashMap<String, f64>> = OnceLock::new();
    MAP.get_or_init(|| {
        TAILWIND_RADII
            .iter()
            .map(|&(k, v)| (k.to_string(), v))
            .collect()
    })
}

struct Scales<'c> {
    spacing: f64,
    radii: &'c HashMap<String, f64>,
}

struct RadiusClass<'a> {
    corner: Option<&'a str>,
    px: Option<f64>,
}

fn parse_radius_class<'a>(utility: &'a str, scales: &Scales<'_>) -> Option<RadiusClass<'a>> {
    let mut rest = if utility == "rounded" {
        ""
    } else if let Some(r) = utility.strip_prefix("rounded-") {
        r
    } else {
        return None;
    };
    let mut corner = None;
    let (head, tail) = match rest.find('-') {
        Some(idx) => (&rest[..idx], Some(&rest[idx + 1..])),
        None => (rest, None),
    };
    if CORNERS.contains(&head) {
        corner = Some(head);
        rest = tail.unwrap_or("");
    }
    if rest.is_empty() {
        return Some(RadiusClass {
            corner,
            px: Some(*scales.radii.get("DEFAULT").unwrap_or(&4.0)),
        });
    }
    if rest == "none" {
        return Some(RadiusClass {
            corner,
            px: Some(0.0),
        });
    }
    if rest == "full" {
        return Some(RadiusClass {
            corner,
            px: Some(f64::INFINITY),
        });
    }
    if let Some(&px) = scales.radii.get(rest) {
        return Some(RadiusClass {
            corner,
            px: Some(px),
        });
    }
    if rest.starts_with('[') && rest.ends_with(']') {
        return Some(RadiusClass {
            corner,
            px: css_length_to_px(&rest[1..rest.len() - 1]),
        });
    }
    Some(RadiusClass { corner, px: None })
}

#[derive(Default, Clone)]
struct BoxMetrics {
    radius: Option<f64>,
    pad_top: Option<f64>,
    pad_right: Option<f64>,
    pad_bottom: Option<f64>,
    pad_left: Option<f64>,
    border: Option<f64>,
    has_border_source: bool,
}

fn parse_padding_prefix(utility: &str) -> Option<(&str, &str)> {
    for prefix in [
        "px-", "py-", "pt-", "pr-", "pb-", "pl-", "ps-", "pe-", "p-",
    ] {
        if let Some(rest) = utility.strip_prefix(prefix) {
            return Some((&prefix[..prefix.len() - 1], rest));
        }
    }
    None
}

fn apply_classes(box_m: &mut BoxMetrics, tokens: &[ClassToken<'_>], scales: &Scales<'_>) {
    for token in tokens {
        if !token.variants.is_empty() || token.negative {
            continue;
        }
        if let Some(radius) = parse_radius_class(token.utility, scales) {
            if radius.corner.is_none() {
                box_m.radius = radius.px;
            }
            continue;
        }
        if let Some((side, val)) = parse_padding_prefix(token.utility) {
            let px = spacing_to_px(val, scales.spacing);
            match side {
                "p" => {
                    box_m.pad_top = px;
                    box_m.pad_right = px;
                    box_m.pad_bottom = px;
                    box_m.pad_left = px;
                }
                "px" => {
                    box_m.pad_left = px;
                    box_m.pad_right = px;
                }
                "py" => {
                    box_m.pad_top = px;
                    box_m.pad_bottom = px;
                }
                "pt" => box_m.pad_top = px,
                "pr" | "pe" => box_m.pad_right = px,
                "pb" => box_m.pad_bottom = px,
                "pl" | "ps" => box_m.pad_left = px,
                _ => {}
            }
            continue;
        }
        if token.utility == "border" {
            box_m.border = Some(1.0);
            box_m.has_border_source = true;
        } else if let Some(rest) = token.utility.strip_prefix("border-") {
            if rest.starts_with('[') && rest.ends_with(']') {
                box_m.border = css_length_to_px(&rest[1..rest.len() - 1]);
                box_m.has_border_source = true;
            } else if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                box_m.border = rest.parse::<f64>().ok();
                box_m.has_border_source = true;
            }
        }
    }
}

fn lengths(value: &StaticValue) -> Option<Vec<f64>> {
    match value {
        StaticValue::Num(n) => Some(vec![*n]),
        StaticValue::Str(s) => {
            let mut out = Vec::new();
            for part in s.split_whitespace() {
                out.push(css_length_to_px(part)?);
            }
            if out.is_empty() { None } else { Some(out) }
        }
    }
}

fn apply_declaration(box_m: &mut BoxMetrics, property: &str, value: &StaticValue) {
    match property {
        "borderRadius" => {
            box_m.radius = lengths(value).and_then(|vs| {
                let first = vs[0];
                vs.iter().all(|v| (*v - first).abs() < 1e-9).then_some(first)
            });
        }
        "borderWidth" => {
            box_m.border = lengths(value).and_then(|vs| {
                let first = vs[0];
                vs.iter().all(|v| (*v - first).abs() < 1e-9).then_some(first)
            });
            box_m.has_border_source = true;
        }
        "border" => {
            box_m.border = match value {
                StaticValue::Num(n) => Some(*n),
                StaticValue::Str(s) => s.split_whitespace().next().and_then(css_length_to_px),
            };
            box_m.has_border_source = true;
        }
        "padding" => {
            if let Some(vs) = lengths(value) {
                let top = vs[0];
                let right = vs.get(1).copied().unwrap_or(top);
                let bottom = vs.get(2).copied().unwrap_or(top);
                let left = vs.get(3).copied().unwrap_or(right);
                box_m.pad_top = Some(top);
                box_m.pad_right = Some(right);
                box_m.pad_bottom = Some(bottom);
                box_m.pad_left = Some(left);
            } else {
                box_m.pad_top = None;
                box_m.pad_right = None;
                box_m.pad_bottom = None;
                box_m.pad_left = None;
            }
        }
        "paddingBlock" => {
            let vs = lengths(value);
            let start = vs.as_ref().and_then(|v| v.first().copied());
            let end = vs.as_ref().and_then(|v| v.get(1).copied()).or(start);
            box_m.pad_top = start;
            box_m.pad_bottom = end;
        }
        "paddingInline" => {
            let vs = lengths(value);
            let start = vs.as_ref().and_then(|v| v.first().copied());
            let end = vs.as_ref().and_then(|v| v.get(1).copied()).or(start);
            box_m.pad_left = start;
            box_m.pad_right = end;
        }
        "paddingTop" | "paddingBlockStart" => {
            box_m.pad_top = lengths(value).and_then(|v| v.first().copied());
        }
        "paddingBottom" | "paddingBlockEnd" => {
            box_m.pad_bottom = lengths(value).and_then(|v| v.first().copied());
        }
        "paddingLeft" | "paddingInlineStart" => {
            box_m.pad_left = lengths(value).and_then(|v| v.first().copied());
        }
        "paddingRight" | "paddingInlineEnd" => {
            box_m.pad_right = lengths(value).and_then(|v| v.first().copied());
        }
        _ => {}
    }
}

fn inset_of(box_m: &BoxMetrics) -> Option<f64> {
    let top = box_m.pad_top?;
    let right = box_m.pad_right?;
    let bottom = box_m.pad_bottom?;
    let left = box_m.pad_left?;
    if (top - right).abs() > 1e-9 || (top - bottom).abs() > 1e-9 || (top - left).abs() > 1e-9 {
        return None;
    }
    if box_m.border.is_none() && box_m.has_border_source {
        return None;
    }
    Some(top + box_m.border.unwrap_or(0.0))
}

struct ConcentricCheck {
    outer: f64,
    inset: f64,
    expected: f64,
    accepted: Vec<f64>,
    name: Option<String>,
}

impl ConcentricCheck {
    fn passes(&self, px: Option<f64>) -> bool {
        let Some(px) = px else { return true };
        if px <= 0.0 || !px.is_finite() {
            return true;
        }
        self.accepted.iter().any(|a| (*a - px).abs() < 1e-9)
    }
}

fn concentric_check(box_m: &BoxMetrics, scales: &Scales<'_>) -> Option<ConcentricCheck> {
    let outer = box_m.radius?;
    if !outer.is_finite() || outer <= 0.0 {
        return None;
    }
    let inset = inset_of(box_m)?;
    if inset <= 0.0 || inset >= outer {
        return None;
    }
    let expected = outer - inset;

    let mut entries: Vec<(&str, f64)> = scales
        .radii
        .iter()
        .filter(|(k, _)| k.as_str() != "DEFAULT")
        .map(|(k, v)| (k.as_str(), *v))
        .collect();
    if let Some(&(name, _)) = entries.iter().find(|(_, px)| (*px - expected).abs() < 1e-9) {
        return Some(ConcentricCheck {
            outer,
            inset,
            expected,
            accepted: vec![expected],
            name: Some(name.to_string()),
        });
    }

    let min_dist = entries
        .iter()
        .map(|(_, px)| (px - expected).abs())
        .fold(f64::INFINITY, f64::min);
    let mut accepted = vec![expected];
    let mut name = None;
    if min_dist <= 2.0 + 1e-9 {
        entries.retain(|(_, px)| ((px - expected).abs() - min_dist).abs() < 1e-9);
        entries.sort_by(|a, b| a.1.total_cmp(&b.1));
        for &(_, px) in &entries {
            accepted.push(px);
        }
        name = entries.first().map(|(n, _)| (*n).to_string());
    }
    Some(ConcentricCheck {
        outer,
        inset,
        expected,
        accepted,
        name,
    })
}

fn is_radius_style_prop(name: &str) -> bool {
    matches!(
        name,
        "borderRadius"
            | "borderTopLeftRadius"
            | "borderTopRightRadius"
            | "borderBottomLeftRadius"
            | "borderBottomRightRadius"
            | "borderStartStartRadius"
            | "borderStartEndRadius"
            | "borderEndStartRadius"
            | "borderEndEndRadius"
    )
}

fn collect_rendered_jsx<'e, 'a>(expr: &'e Expression<'a>, out: &mut Vec<&'e JSXElement<'a>>) {
    match expr {
        Expression::JSXElement(el) => out.push(el.as_ref()),
        Expression::JSXFragment(frag) => {
            for c in &frag.children {
                collect_child_elements(c, out);
            }
        }
        Expression::ParenthesizedExpression(p) => collect_rendered_jsx(&p.expression, out),
        Expression::LogicalExpression(l) => collect_rendered_jsx(&l.right, out),
        Expression::ConditionalExpression(c) => {
            collect_rendered_jsx(&c.consequent, out);
            collect_rendered_jsx(&c.alternate, out);
        }
        Expression::CallExpression(call) => {
            let is_map = matches!(
                &call.callee,
                Expression::StaticMemberExpression(m) if m.property.name.as_str() == "map"
            );
            if !is_map {
                return;
            }
            if let Some(arg) = call.arguments.first().and_then(|a| a.as_expression()) {
                match arg {
                    Expression::ArrowFunctionExpression(arrow) => {
                        if arrow.expression {
                            if let Some(Statement::ExpressionStatement(es)) =
                                arrow.body.statements.first()
                            {
                                collect_rendered_jsx(&es.expression, out);
                            }
                        } else {
                            for stmt in &arrow.body.statements {
                                if let Statement::ReturnStatement(ret) = stmt {
                                    if let Some(val) = &ret.argument {
                                        collect_rendered_jsx(val, out);
                                    }
                                }
                            }
                        }
                    }
                    Expression::FunctionExpression(func) => {
                        if let Some(body) = &func.body {
                            for stmt in &body.statements {
                                if let Statement::ReturnStatement(ret) = stmt {
                                    if let Some(val) = &ret.argument {
                                        collect_rendered_jsx(val, out);
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

fn collect_child_elements<'e, 'a>(child: &'e JSXChild<'a>, out: &mut Vec<&'e JSXElement<'a>>) {
    match child {
        JSXChild::Element(el) => out.push(el.as_ref()),
        JSXChild::Fragment(frag) => {
            for c in &frag.children {
                collect_child_elements(c, out);
            }
        }
        JSXChild::ExpressionContainer(c) => {
            if let Some(expr) = c.expression.as_expression() {
                collect_rendered_jsx(expr, out);
            }
        }
        _ => {}
    }
}

fn style_declarations<'e, 'a>(obj: &'e ObjectExpression<'a>) -> Vec<(String, &'e Expression<'a>)> {
    let mut out = Vec::new();
    for prop in &obj.properties {
        let ObjectPropertyKind::ObjectProperty(p) = prop else {
            continue;
        };
        let Some(key) = property_key(p) else { continue };
        if key.starts_with(':') || key.starts_with('@') {
            continue;
        }
        let val = if let Expression::ObjectExpression(nested) = &p.value {
            let mut fallback = None;
            for np in &nested.properties {
                if let ObjectPropertyKind::ObjectProperty(inner) = np {
                    if property_key(inner).as_deref() == Some("default") {
                        fallback = Some(&inner.value);
                        break;
                    }
                }
            }
            match fallback {
                Some(v) => v,
                None => continue,
            }
        } else {
            &p.value
        };
        out.push((to_camel_case(&key), val));
    }
    out
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains('<')
        || (!ctx.source.contains("rounded") && !ctx.source.contains("Radius"))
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

    let custom_radii = raw.radii.as_ref().map(|custom| {
        let mut m = default_radii_map().clone();
        m.extend(custom.iter().map(|(k, v)| (k.clone(), *v)));
        m
    });
    let scales = Scales {
        spacing: raw.spacing.unwrap_or(4.0),
        radii: custom_radii
            .as_ref()
            .unwrap_or_else(|| default_radii_map()),
    };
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
        scales,
        class_attrs,
        class_helpers,
        style_attrs,
        styles,
        consts,
        reported: HashSet::new(),
    };
    visitor.visit_program(program);
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    scales: Scales<'c>,
    class_attrs: &'c [String],
    class_helpers: &'c [String],
    style_attrs: &'c [String],
    styles: &'a StyleResolver<'a, 'a>,
    consts: &'a crate::classes::LocalConsts<'a, 'a>,
    reported: HashSet<(usize, usize)>,
}

impl<'a, 'b, 'c> JsVisitor<'a, 'b, 'c> {
    fn literals_of(&self, opening: &JSXOpeningElement<'a>) -> Vec<ClassLiteral<'a>> {
        let mut out = Vec::new();
        for item in &opening.attributes {
            if let oxc_ast::ast::JSXAttributeItem::Attribute(attr) = item {
                if let oxc_ast::ast::JSXAttributeName::Identifier(id) = &attr.name {
                    if self.class_attrs.iter().any(|a| a == id.name.as_str()) {
                        collect_from_jsx_attribute(
                            self.ctx.source,
                            attr,
                            self.class_helpers,
                            Some(self.consts),
                            &mut out,
                        );
                        break;
                    }
                }
            }
        }
        out
    }

    fn box_of(&self, opening: &JSXOpeningElement<'a>) -> BoxMetrics {
        let mut box_m = BoxMetrics::default();
        for lit in self.literals_of(opening) {
            let tokens = split_classes(&lit.value);
            apply_classes(&mut box_m, &tokens, &self.scales);
        }
        for obj in self.styles.objects_of_element(opening, self.style_attrs) {
            for (name, val_expr) in style_declarations(obj) {
                match static_value(val_expr) {
                    Some(v) => apply_declaration(&mut box_m, &name, &v),
                    None if name == "borderRadius" => box_m.radius = None,
                    None => {}
                }
            }
        }
        box_m
    }

    fn check_child(&mut self, opening: &JSXOpeningElement<'a>, check: &ConcentricCheck) {
        for lit in self.literals_of(opening) {
            if !lit.value.contains("rounded") {
                continue;
            }
            if self.reported.contains(&(lit.span_start, lit.span_end)) {
                continue;
            }
            for token in split_classes(&lit.value) {
                if !token.variants.is_empty() {
                    continue;
                }
                let Some(radius) = parse_radius_class(token.utility, &self.scales) else {
                    continue;
                };
                if check.passes(radius.px) {
                    continue;
                }
                self.reported.insert((lit.span_start, lit.span_end));
                let px = radius.px.unwrap();
                let val_str = check
                    .name
                    .clone()
                    .unwrap_or_else(|| format!("[{}]", format_px(check.expected)));
                let util = match radius.corner {
                    Some(c) => format!("rounded-{c}-{val_str}"),
                    None => format!("rounded-{val_str}"),
                };
                let replacement = format_class_with_utility(&token, &util, token.negative);
                let (start, end) = lit.token_span(&token);
                let lc = self.ctx.line_col(start);
                self.ctx.diagnostics.push(Diagnostic {
                    rule: RULE_NAME.to_string(),
                    severity: self.ctx.severity,
                    message: format!(
                        "`{}` is {}, but its parent's corners are {} with {} of padding: a concentric inner radius is {} − {} = {}. Use `{replacement}`.",
                        token.raw,
                        format_px(px),
                        format_px(check.outer),
                        format_px(check.inset),
                        format_px(check.outer),
                        format_px(check.inset),
                        format_px(check.expected)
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

        for obj in self.styles.objects_of_element(opening, self.style_attrs) {
            for (name, val_expr) in style_declarations(obj) {
                if !is_radius_style_prop(&name) {
                    continue;
                }
                let span = val_expr.span();
                let start = span.start as usize;
                let end = span.end as usize;
                if self.reported.contains(&(start, end)) {
                    continue;
                }
                let Some(raw_val) = static_value(val_expr) else {
                    continue;
                };
                let mut tmp = BoxMetrics::default();
                apply_declaration(&mut tmp, "borderRadius", &raw_val);
                if check.passes(tmp.radius) {
                    continue;
                }
                self.reported.insert((start, end));
                let px = tmp.radius.unwrap();
                let numeric = matches!(raw_val, StaticValue::Num(_));
                let rep_val = if numeric {
                    crate::helpers::styles::format_number(check.expected)
                } else {
                    format!("\"{}\"", format_px(check.expected))
                };
                let raw_text = self.ctx.source.get(start..end).unwrap_or("");
                let lc = self.ctx.line_col(start);
                self.ctx.diagnostics.push(Diagnostic {
                    rule: RULE_NAME.to_string(),
                    severity: self.ctx.severity,
                    message: format!(
                        "`{name}: {raw_text}` is {}, but its parent's corners are {} with {} of padding: a concentric inner radius is {} − {} = {}. Use `{name}: {rep_val}`.",
                        format_px(px),
                        format_px(check.outer),
                        format_px(check.inset),
                        format_px(check.outer),
                        format_px(check.inset),
                        format_px(check.expected)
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
    }
}

impl<'a, 'b, 'c> Visit<'a> for JsVisitor<'a, 'b, 'c> {
    fn visit_jsx_element(&mut self, elem: &JSXElement<'a>) {
        let mut children = Vec::new();
        for c in &elem.children {
            collect_child_elements(c, &mut children);
        }
        if !children.is_empty() {
            let parent_box = self.box_of(&elem.opening_element);
            if let Some(check) = concentric_check(&parent_box, &self.scales) {
                for child in children {
                    self.check_child(&child.opening_element, &check);
                }
            }
        }
        walk::walk_jsx_element(self, elem);
    }
}

fn css_child_selector_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(.+?)\s*>\s*[^\s>+~]+$").unwrap())
}

fn css_radius_prop_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^border(-(top|bottom)-(left|right)|-(start|end)-(start|end))?-radius$")
            .unwrap()
    })
}

pub fn check_css(ctx: &mut CssRuleContext<'_, '_>) {
    if !ctx.block_source.contains("radius") && !ctx.block_source.contains("rounded") {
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

    let custom_radii = raw.radii.as_ref().map(|custom| {
        let mut m = default_radii_map().clone();
        m.extend(custom.iter().map(|(k, v)| (k.clone(), *v)));
        m
    });
    let scales = Scales {
        spacing: raw.spacing.unwrap_or(4.0),
        radii: custom_radii
            .as_ref()
            .unwrap_or_else(|| default_radii_map()),
    };

    let mut boxes: HashMap<String, BoxMetrics> = HashMap::new();
    let mut children: Vec<(String, usize)> = Vec::new();
    let child_re = css_child_selector_re();

    for (idx, rule) in ctx.css_rules.iter().enumerate() {
        if rule.conditional || rule.raw_selector.contains(',') {
            continue;
        }
        let selector: String = rule
            .resolved_selector
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let box_m = boxes.entry(selector.clone()).or_default();
        for decl in &rule.decls {
            let prop = to_camel_case(&decl.prop.to_ascii_lowercase());
            apply_declaration(box_m, &prop, &StaticValue::Str(decl.value.to_string()));
        }
        for apply in &rule.applies {
            let tokens = split_classes(apply.params);
            apply_classes(box_m, &tokens, &scales);
        }
        if let Some(caps) = child_re.captures(&selector) {
            children.push((caps[1].trim().to_string(), idx));
        }
    }

    let radius_re = css_radius_prop_re();
    for (parent_sel, rule_idx) in children {
        let Some(parent_box) = boxes.get(&parent_sel) else {
            continue;
        };
        let Some(check) = concentric_check(parent_box, &scales) else {
            continue;
        };
        let rule = &ctx.css_rules[rule_idx];
        for decl in &rule.decls {
            if !radius_re.is_match(decl.prop) {
                continue;
            }
            let mut tmp = BoxMetrics::default();
            apply_declaration(
                &mut tmp,
                "borderRadius",
                &StaticValue::Str(decl.value.to_string()),
            );
            if check.passes(tmp.radius) {
                continue;
            }
            let px = tmp.radius.unwrap();
            let replacement = format!("{}: {}", decl.prop, format_px(check.expected));
            let lc = ctx.line_col(decl.decl_start);
            ctx.diagnostics.push(Diagnostic {
                rule: RULE_NAME.to_string(),
                severity: ctx.severity,
                message: format!(
                    "`{}: {}` is {}, but its parent's corners are {} with {} of padding: a concentric inner radius is {} − {} = {}. Use `{replacement}`.",
                    decl.prop,
                    decl.value,
                    format_px(px),
                    format_px(check.outer),
                    format_px(check.inset),
                    format_px(check.outer),
                    format_px(check.inset),
                    format_px(check.expected)
                ),
                file: ctx.file.to_path_buf(),
                start: decl.decl_start,
                end: decl.decl_end,
                line: lc.line,
                column: lc.column,
                fix: None,
            });
        }

        for apply in &rule.applies {
            if !apply.params.contains("rounded") {
                continue;
            }
            for token in split_classes(apply.params) {
                if !token.variants.is_empty() {
                    continue;
                }
                let Some(radius) = parse_radius_class(token.utility, &scales) else {
                    continue;
                };
                if check.passes(radius.px) {
                    continue;
                }
                let px = radius.px.unwrap();
                let val_str = check
                    .name
                    .clone()
                    .unwrap_or_else(|| format!("[{}]", format_px(check.expected)));
                let util = match radius.corner {
                    Some(c) => format!("rounded-{c}-{val_str}"),
                    None => format!("rounded-{val_str}"),
                };
                let replacement = format_class_with_utility(&token, &util, token.negative);
                let start = apply.params_start + token.offset;
                let end = start + token.raw.len();
                let lc = ctx.line_col(start);
                ctx.diagnostics.push(Diagnostic {
                    rule: RULE_NAME.to_string(),
                    severity: ctx.severity,
                    message: format!(
                        "`{}` is {}, but its parent's corners are {} with {} of padding: a concentric inner radius is {} − {} = {}. Use `{replacement}`.",
                        token.raw,
                        format_px(px),
                        format_px(check.outer),
                        format_px(check.inset),
                        format_px(check.outer),
                        format_px(check.inset),
                        format_px(check.expected)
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
