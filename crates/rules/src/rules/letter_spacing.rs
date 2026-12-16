use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use oxc_ast::ast::{
    ArrayExpressionElement, CallExpression, Expression, JSXAttributeItem, JSXAttributeName,
    JSXOpeningElement, ObjectExpression, ObjectPropertyKind,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use regex::Regex;
use serde::Deserialize;

use crate::classes::{
    ClassLiteral, ClassToken, collect_from_arg, collect_from_jsx_attribute,
    format_class_with_utility, is_class_helper_call, parse_class, split_classes,
};
use crate::diagnostic::{Diagnostic, TextEdit};
use crate::helpers::css_walk::CssRuleInfo;
use crate::helpers::jsx::file_matches_ignore;
use crate::helpers::styles::{StaticValue, property_key, static_value};
use crate::helpers::units::{css_length_to_px, font_shorthand_size, tailwind_font_size};
use crate::{CssRuleContext, JsRuleContext};

pub const RULE_NAME: &str = "letter-spacing";

const DEFAULT_MIN: &str = "-2%";
const DEFAULT_MAX: &str = "0%";
const DEFAULT_BASE_FONT_SIZE: f64 = 16.0;
const EPSILON: f64 = 1e-9;

const TAILWIND_TRACKINGS: &[(&str, f64)] = &[
    ("tighter", -0.05),
    ("tight", -0.025),
    ("normal", 0.0),
    ("wide", 0.025),
    ("wider", 0.05),
    ("widest", 0.1),
];

const RELATIVE_VIEWPORT_UNITS: &[&str] = &[
    "vw", "vh", "vi", "vb", "vmin", "vmax", "svw", "svh", "svi", "svb", "svmin", "svmax", "lvw",
    "lvh", "lvi", "lvb", "lvmin", "lvmax", "dvw", "dvh", "dvi", "dvb", "dvmin", "dvmax", "cqw",
    "cqh", "cqi", "cqb", "cqmin", "cqmax",
];

#[derive(Debug, Clone, Copy)]
enum ParsedLetterSpacing {
    Exact(f64),
    Sign(i8),
}

#[derive(Debug, Clone, Copy)]
struct RangeViolation {
    direction: &'static str,
    bound_em: f64,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    min: Option<String>,
    max: Option<String>,
    base_font_size: Option<f64>,
    trackings: Option<HashMap<String, String>>,
    font_sizes: Option<HashMap<String, f64>>,
    ignore: Option<Vec<String>>,
    attributes: Option<Vec<String>>,
    callees: Option<Vec<String>>,
}

fn default_scale() -> &'static [(String, f64)] {
    static SCALE: OnceLock<Vec<(String, f64)>> = OnceLock::new();
    SCALE.get_or_init(|| {
        TAILWIND_TRACKINGS
            .iter()
            .map(|&(k, v)| (k.to_string(), v))
            .collect()
    })
}

fn empty_font_sizes() -> &'static HashMap<String, f64> {
    static EMPTY: OnceLock<HashMap<String, f64>> = OnceLock::new();
    EMPTY.get_or_init(HashMap::new)
}

struct Options<'c> {
    min_em: f64,
    max_em: f64,
    min_label: String,
    max_label: String,
    base_font_size: f64,
    custom_scale: Option<Vec<(String, f64)>>,
    custom_font_sizes: Option<HashMap<String, f64>>,
    class_attributes: &'c [String],
    class_helpers: &'c [String],
}

impl<'c> Options<'c> {
    fn scale(&self) -> &[(String, f64)] {
        self.custom_scale.as_deref().unwrap_or_else(|| default_scale())
    }

    fn font_sizes(&self) -> &HashMap<String, f64> {
        self.custom_font_sizes
            .as_ref()
            .unwrap_or_else(|| empty_font_sizes())
    }

    fn from_raw(
        raw: &'c RawOptions,
        default_attrs: &'c [String],
        default_helpers: &'c [String],
    ) -> Option<Self> {
        let base_font_size = raw.base_font_size.unwrap_or(DEFAULT_BASE_FONT_SIZE);
        let min_em = parse_bound(raw.min.as_deref().unwrap_or(DEFAULT_MIN), base_font_size)?;
        let max_em = parse_bound(raw.max.as_deref().unwrap_or(DEFAULT_MAX), base_font_size)?;
        if min_em > max_em {
            return None;
        }
        let custom_scale = raw.trackings.as_ref().map(|custom| {
            let mut scale: Vec<(String, f64)> = default_scale().to_vec();
            for (name, val) in custom {
                if let Some(em) = parse_bound(val, base_font_size) {
                    if let Some(entry) = scale.iter_mut().find(|(k, _)| k == name) {
                        entry.1 = em;
                    } else {
                        scale.push((name.clone(), em));
                    }
                }
            }
            scale
        });
        Some(Self {
            min_em,
            max_em,
            min_label: format_percent(min_em),
            max_label: format_percent(max_em),
            base_font_size,
            custom_scale,
            custom_font_sizes: raw.font_sizes.clone(),
            class_attributes: raw.attributes.as_deref().unwrap_or(default_attrs),
            class_helpers: raw.callees.as_deref().unwrap_or(default_helpers),
        })
    }
}

fn normalize_zero(n: f64) -> f64 {
    if n.abs() < EPSILON { 0.0 } else { n }
}

fn is_known_unit(unit: &str) -> bool {
    matches!(
        unit,
        "em" | "ch"
            | "ex"
            | "cap"
            | "ic"
            | "lh"
            | "rem"
            | "rch"
            | "rex"
            | "rcap"
            | "ric"
            | "rlh"
            | "px"
            | "pt"
            | "pc"
            | "in"
            | "cm"
            | "mm"
            | "q"
    ) || RELATIVE_VIEWPORT_UNITS.contains(&unit)
}

fn parse_letter_spacing_str(
    value: &str,
    font_size_px: Option<f64>,
    root_font_size: f64,
    unitless_as_px: bool,
) -> Option<ParsedLetterSpacing> {
    static NUM_UNIT: OnceLock<Regex> = OnceLock::new();
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.eq_ignore_ascii_case("normal") {
        return Some(ParsedLetterSpacing::Exact(0.0));
    }
    let caps = NUM_UNIT
        .get_or_init(|| {
            Regex::new(r"(?i)^\s*([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)\s*([a-z%]*)\s*$").unwrap()
        })
        .captures(trimmed)?;
    let num: f64 = caps[1].parse().ok()?;
    if !num.is_finite() {
        return None;
    }
    let unit = caps.get(2).map(|m| m.as_str()).unwrap_or("").to_ascii_lowercase();
    let fs = font_size_px.unwrap_or(root_font_size);

    if num == 0.0 {
        if unit.is_empty() || unit == "%" || is_known_unit(&unit) {
            return Some(ParsedLetterSpacing::Exact(0.0));
        }
        return None;
    }

    let em = match unit.as_str() {
        "" => {
            if unitless_as_px {
                num / fs
            } else {
                return None;
            }
        }
        "em" | "ic" => num,
        "%" => num / 100.0,
        "ch" | "ex" => num * 0.5,
        "cap" => num * 0.7,
        "lh" => num * 1.2,
        "rem" | "ric" => (num * root_font_size) / fs,
        "rch" | "rex" => (num * 0.5 * root_font_size) / fs,
        "rcap" => (num * 0.7 * root_font_size) / fs,
        "rlh" => (num * 1.2 * root_font_size) / fs,
        "px" => num / fs,
        "pt" => (num * (96.0 / 72.0)) / fs,
        "pc" => (num * 16.0) / fs,
        "in" => (num * 96.0) / fs,
        "cm" => (num * (96.0 / 2.54)) / fs,
        "mm" => (num * (96.0 / 25.4)) / fs,
        "q" => (num * (96.0 / 101.6)) / fs,
        u if RELATIVE_VIEWPORT_UNITS.contains(&u) => {
            return Some(ParsedLetterSpacing::Sign(if num > 0.0 { 1 } else { -1 }));
        }
        _ => return None,
    };
    Some(ParsedLetterSpacing::Exact(normalize_zero(em)))
}

fn parse_letter_spacing_val(
    value: &StaticValue,
    font_size_px: Option<f64>,
    root_font_size: f64,
    unitless_as_px: bool,
) -> Option<ParsedLetterSpacing> {
    match value {
        StaticValue::Str(s) => {
            parse_letter_spacing_str(s, font_size_px, root_font_size, unitless_as_px)
        }
        StaticValue::Num(n) => {
            if !n.is_finite() {
                return None;
            }
            if *n == 0.0 {
                return Some(ParsedLetterSpacing::Exact(0.0));
            }
            if !unitless_as_px {
                return None;
            }
            let fs = font_size_px.unwrap_or(root_font_size);
            Some(ParsedLetterSpacing::Exact(normalize_zero(n / fs)))
        }
    }
}

fn parse_bound(raw: &str, base_font_size: f64) -> Option<f64> {
    match parse_letter_spacing_str(raw, Some(base_font_size), base_font_size, false)? {
        ParsedLetterSpacing::Exact(em) => Some(em),
        ParsedLetterSpacing::Sign(_) => None,
    }
}

fn check_range(parsed: ParsedLetterSpacing, min_em: f64, max_em: f64) -> Option<RangeViolation> {
    match parsed {
        ParsedLetterSpacing::Exact(em) => {
            if em > max_em + EPSILON {
                Some(RangeViolation {
                    direction: "above",
                    bound_em: max_em,
                })
            } else if em < min_em - EPSILON {
                Some(RangeViolation {
                    direction: "below",
                    bound_em: min_em,
                })
            } else {
                None
            }
        }
        ParsedLetterSpacing::Sign(sign) => {
            if sign == 1 && max_em <= EPSILON {
                Some(RangeViolation {
                    direction: "above",
                    bound_em: max_em,
                })
            } else if sign == -1 && min_em >= -EPSILON {
                Some(RangeViolation {
                    direction: "below",
                    bound_em: min_em,
                })
            } else {
                None
            }
        }
    }
}

fn format_percent(em: f64) -> String {
    let pct = normalize_zero(em * 100.0);
    let rounded = (pct * 100.0).round() / 100.0;
    if rounded == 0.0 {
        "0%".to_string()
    } else if rounded.fract() == 0.0 {
        format!("{}%", rounded as i64)
    } else {
        let s = format!("{rounded:.2}");
        format!("{}%", s.trim_end_matches('0').trim_end_matches('.'))
    }
}

fn format_css_em(em: f64) -> String {
    let clean = normalize_zero(em);
    if clean == 0.0 {
        return "0".to_string();
    }
    let rounded = (clean * 10000.0).round() / 10000.0;
    let s = format!("{rounded:.4}");
    format!("{}em", s.trim_end_matches('0').trim_end_matches('.'))
}

fn tracking_utility_for(em: f64, scale: &[(String, f64)]) -> String {
    let clean = normalize_zero(em);
    for (name, step) in scale {
        if (step - clean).abs() < EPSILON {
            return format!("tracking-{name}");
        }
    }
    format!("tracking-[{}]", format_css_em(clean))
}

fn tracking_class(
    token: &ClassToken<'_>,
    scale: &[(String, f64)],
    font_size_px: Option<f64>,
    root_font_size: f64,
) -> Option<ParsedLetterSpacing> {
    let val = token.utility.strip_prefix("tracking-")?;
    if val.is_empty() {
        return None;
    }
    let parsed = if let Some((_, step)) = scale.iter().find(|(k, _)| k == val) {
        ParsedLetterSpacing::Exact(*step)
    } else if val.starts_with('[') && val.ends_with(']') {
        let inner = &val[1..val.len() - 1];
        let inner = inner.strip_prefix("length:").unwrap_or(inner).replace('_', " ");
        parse_letter_spacing_str(&inner, font_size_px, root_font_size, false)?
    } else {
        return None;
    };

    if !token.negative {
        return Some(parsed);
    }
    Some(match parsed {
        ParsedLetterSpacing::Exact(em) => ParsedLetterSpacing::Exact(normalize_zero(-em)),
        ParsedLetterSpacing::Sign(s) => ParsedLetterSpacing::Sign(-s),
    })
}

fn arbitrary_letter_spacing(utility: &str) -> Option<String> {
    let lower = utility.to_ascii_lowercase();
    if lower.starts_with("[letter-spacing:") && utility.ends_with(']') {
        let start = "[letter-spacing:".len();
        return Some(utility[start..utility.len() - 1].replace('_', " "));
    }
    None
}

fn font_size_from_tokens(tokens: &[ClassToken<'_>], custom: &HashMap<String, f64>) -> Option<f64> {
    let mut found = None;
    for token in tokens {
        if !token.variants.is_empty() {
            continue;
        }
        if let Some(Some(px)) = tailwind_font_size(token.utility, custom) {
            if px > 0.0 {
                found = Some(px);
            }
        }
    }
    found
}

fn font_size_from_css_val(prop: &str, val: &StaticValue) -> Option<f64> {
    let lower = prop.to_ascii_lowercase();
    let px = match (lower.as_str(), val) {
        ("font", StaticValue::Str(s)) => font_shorthand_size(s),
        ("font-size" | "fontsize", StaticValue::Str(s)) => css_length_to_px(s),
        ("font-size" | "fontsize", StaticValue::Num(n)) => Some(*n),
        _ => None,
    }?;
    (px > 0.0).then_some(px)
}

fn is_letter_spacing_prop(prop: &str) -> bool {
    prop == "letterSpacing" || prop.eq_ignore_ascii_case("letter-spacing")
}

fn format_message(
    found: &str,
    parsed: ParsedLetterSpacing,
    violation: RangeViolation,
    min_label: &str,
    max_label: &str,
) -> String {
    match parsed {
        ParsedLetterSpacing::Exact(em) => format!(
            "`{found}` sets letter spacing to {}, {} the allowed {min_label} to {max_label} range.",
            format_percent(em),
            violation.direction
        ),
        ParsedLetterSpacing::Sign(sign) => format!(
            "`{found}` sets {} letter spacing, {} the allowed {min_label} to {max_label} range.",
            if sign > 0 { "positive" } else { "negative" },
            violation.direction
        ),
    }
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains("tracking-")
        && !ctx.source.contains("letter-spacing")
        && !ctx.source.contains("letterSpacing")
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
    let styling = ctx.styling;
    let Some(options) = Options::from_raw(
        &raw,
        &styling.class_attributes,
        &styling.class_helpers,
    ) else {
        return;
    };
    let program = ctx.program;

    let mut visitor = JsVisitor {
        ctx,
        options,
        seen_literals: HashSet::new(),
    };
    visitor.visit_program(program);
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    options: Options<'c>,
    seen_literals: HashSet<(usize, usize)>,
}

impl<'a, 'b, 'c> JsVisitor<'a, 'b, 'c> {
    fn check_literals(&mut self, literals: Vec<ClassLiteral<'a>>) {
        for literal in literals {
            if !literal.value.contains("tracking-") && !literal.value.contains("letter-spacing") {
                continue;
            }
            if !self
                .seen_literals
                .insert((literal.span_start, literal.span_end))
            {
                continue;
            }
            let tokens = split_classes(&literal.value);
            let font_size_px = font_size_from_tokens(&tokens, self.options.font_sizes());

            for token in &tokens {
                if let Some(parsed) = tracking_class(
                    token,
                    self.options.scale(),
                    font_size_px,
                    self.options.base_font_size,
                ) {
                    if let Some(violation) =
                        check_range(parsed, self.options.min_em, self.options.max_em)
                    {
                        let util = tracking_utility_for(violation.bound_em, self.options.scale());
                        let replacement = format_class_with_utility(token, &util, false);
                        let (start, end) = literal.token_span(token);
                        let fix = literal.replace_token_fix(token, replacement);
                        let lc = self.ctx.line_col(start);
                        self.ctx.diagnostics.push(Diagnostic {
                            rule: RULE_NAME.to_string(),
                            severity: self.ctx.severity,
                            message: format_message(
                                token.raw,
                                parsed,
                                violation,
                                &self.options.min_label,
                                &self.options.max_label,
                            ),
                            file: self.ctx.file.to_path_buf(),
                            start,
                            end,
                            line: lc.line,
                            column: lc.column,
                            fix,
                        });
                    }
                    continue;
                }

                if let Some(raw_prop) = arbitrary_letter_spacing(token.utility) {
                    if let Some(parsed) = parse_letter_spacing_str(
                        &raw_prop,
                        font_size_px,
                        self.options.base_font_size,
                        false,
                    ) {
                        if let Some(violation) =
                            check_range(parsed, self.options.min_em, self.options.max_em)
                        {
                            let util = format!(
                                "[letter-spacing:{}]",
                                format_css_em(violation.bound_em)
                            );
                            let replacement = format_class_with_utility(token, &util, false);
                            let (start, end) = literal.token_span(token);
                            let fix = literal.replace_token_fix(token, replacement);
                            let lc = self.ctx.line_col(start);
                            self.ctx.diagnostics.push(Diagnostic {
                                rule: RULE_NAME.to_string(),
                                severity: self.ctx.severity,
                                message: format_message(
                                    token.raw,
                                    parsed,
                                    violation,
                                    &self.options.min_label,
                                    &self.options.max_label,
                                ),
                                file: self.ctx.file.to_path_buf(),
                                start,
                                end,
                                line: lc.line,
                                column: lc.column,
                                fix,
                            });
                        }
                    }
                }
            }
        }
    }

    fn check_style_value(&mut self, prop_name: &str, expr: &Expression<'a>, font_size_px: Option<f64>) {
        match expr {
            Expression::ObjectExpression(obj) => {
                for prop in &obj.properties {
                    if let ObjectPropertyKind::ObjectProperty(p) = prop {
                        self.check_style_value(prop_name, &p.value, font_size_px);
                    }
                }
            }
            Expression::ArrayExpression(arr) => {
                for el in &arr.elements {
                    match el {
                        ArrayExpressionElement::SpreadElement(_)
                        | ArrayExpressionElement::Elision(_) => {}
                        _ => {
                            if let Some(inner) = el.as_expression() {
                                self.check_style_value(prop_name, inner, font_size_px);
                            }
                        }
                    }
                }
            }
            _ => {
                let Some(val) = static_value(expr) else {
                    return;
                };
                let Some(parsed) = parse_letter_spacing_val(
                    &val,
                    font_size_px,
                    self.options.base_font_size,
                    true,
                ) else {
                    return;
                };
                let Some(violation) =
                    check_range(parsed, self.options.min_em, self.options.max_em)
                else {
                    return;
                };
                let span = expr.span();
                let start = span.start as usize;
                let end = span.end as usize;
                let text = self.ctx.source.get(start..end).unwrap_or("");
                let replacement = match &val {
                    StaticValue::Num(_) => {
                        if normalize_zero(violation.bound_em) == 0.0 {
                            Some("0".to_string())
                        } else {
                            Some(format!("\"{}\"", format_css_em(violation.bound_em)))
                        }
                    }
                    StaticValue::Str(_) if matches!(expr, Expression::StringLiteral(_)) => {
                        let quote = if text.starts_with('\'') { '\'' } else { '"' };
                        Some(format!("{quote}{}{quote}", format_css_em(violation.bound_em)))
                    }
                    _ => None,
                };
                let fix = replacement.map(|r| TextEdit {
                    start,
                    end,
                    replacement: r,
                });
                let lc = self.ctx.line_col(start);
                self.ctx.diagnostics.push(Diagnostic {
                    rule: RULE_NAME.to_string(),
                    severity: self.ctx.severity,
                    message: format_message(
                        &format!("{prop_name}: {text}"),
                        parsed,
                        violation,
                        &self.options.min_label,
                        &self.options.max_label,
                    ),
                    file: self.ctx.file.to_path_buf(),
                    start,
                    end,
                    line: lc.line,
                    column: lc.column,
                    fix,
                });
            }
        }
    }
}

impl<'a, 'b, 'c> Visit<'a> for JsVisitor<'a, 'b, 'c> {
    fn visit_jsx_opening_element(&mut self, elem: &JSXOpeningElement<'a>) {
        for item in &elem.attributes {
            let JSXAttributeItem::Attribute(attr) = item else {
                continue;
            };
            let JSXAttributeName::Identifier(id) = &attr.name else {
                continue;
            };
            if self.options.class_attributes.iter().any(|a| a == id.name.as_str()) {
                let mut lits = Vec::new();
                collect_from_jsx_attribute(
                    self.ctx.source,
                    attr,
                    self.options.class_helpers,
                    None,
                    &mut lits,
                );
                self.check_literals(lits);
            }
        }
        walk::walk_jsx_opening_element(self, elem);
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if is_class_helper_call(call, self.options.class_helpers) {
            let mut lits = Vec::new();
            let mut seen = HashSet::new();
            for arg in &call.arguments {
                collect_from_arg(
                    self.ctx.source,
                    arg,
                    self.options.class_helpers,
                    None,
                    0,
                    &mut seen,
                    &mut lits,
                );
            }
            self.check_literals(lits);
        }
        walk::walk_call_expression(self, call);
    }

    fn visit_object_expression(&mut self, obj: &ObjectExpression<'a>) {
        // Compute sibling font-size once per object if it has a letterSpacing property.
        let has_ls = obj.properties.iter().any(|prop| {
            matches!(prop, ObjectPropertyKind::ObjectProperty(p) if property_key(p).as_deref().is_some_and(is_letter_spacing_prop))
        });
        if has_ls {
            let mut font_size_px = None;
            for prop in &obj.properties {
                if let ObjectPropertyKind::ObjectProperty(p) = prop {
                    if let Some(k) = property_key(p) {
                        if let Some(v) = static_value(&p.value) {
                            if let Some(px) = font_size_from_css_val(&k, &v) {
                                font_size_px = Some(px);
                            }
                        }
                    }
                }
            }
            for prop in &obj.properties {
                if let ObjectPropertyKind::ObjectProperty(p) = prop {
                    if let Some(k) = property_key(p) {
                        if is_letter_spacing_prop(&k) {
                            self.check_style_value(&k, &p.value, font_size_px);
                        }
                    }
                }
            }
        }
        walk::walk_object_expression(self, obj);
    }
}

fn rule_font_size_px(rule: &CssRuleInfo<'_>, custom_font_sizes: &HashMap<String, f64>) -> Option<f64> {
    let mut found = None;
    for decl in &rule.decls {
        if let Some(px) = font_size_from_css_val(decl.prop, &StaticValue::Str(decl.value.to_string())) {
            found = Some(px);
        }
    }
    for apply in &rule.applies {
        let tokens: Vec<ClassToken> = apply
            .params
            .split_whitespace()
            .map(|r| parse_class(r, 0))
            .collect();
        if let Some(px) = font_size_from_tokens(&tokens, custom_font_sizes) {
            found = Some(px);
        }
    }
    found
}

pub fn check_css(ctx: &mut CssRuleContext<'_, '_>) {
    if !ctx.block_source.contains("letter-spacing") && !ctx.block_source.contains("tracking-") {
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
    let styling = ctx.styling;
    let Some(options) = Options::from_raw(
        &raw,
        &styling.class_attributes,
        &styling.class_helpers,
    ) else {
        return;
    };

    let rules = ctx.css_rules;
    for rule in rules {
        let rule_fs = rule_font_size_px(rule, options.font_sizes());

        for decl in &rule.decls {
            if !decl.prop.eq_ignore_ascii_case("letter-spacing") {
                continue;
            }
            let Some(parsed) =
                parse_letter_spacing_str(decl.value, rule_fs, options.base_font_size, false)
            else {
                continue;
            };
            let Some(violation) = check_range(parsed, options.min_em, options.max_em) else {
                continue;
            };
            let lc = ctx.line_col(decl.value_start);
            ctx.diagnostics.push(Diagnostic {
                rule: RULE_NAME.to_string(),
                severity: ctx.severity,
                message: format_message(
                    &format!("{}: {}", decl.prop, decl.value),
                    parsed,
                    violation,
                    &options.min_label,
                    &options.max_label,
                ),
                file: ctx.file.to_path_buf(),
                start: decl.value_start,
                end: decl.value_end,
                line: lc.line,
                column: lc.column,
                fix: Some(TextEdit {
                    start: decl.value_start,
                    end: decl.value_end,
                    replacement: format_css_em(violation.bound_em),
                }),
            });
        }

        for apply in &rule.applies {
            if !apply.params.contains("tracking-") && !apply.params.contains("letter-spacing") {
                continue;
            }
            let tokens = split_classes(apply.params);
            let fs = font_size_from_tokens(&tokens, options.font_sizes()).or(rule_fs);
            for token in &tokens {
                if let Some(parsed) = tracking_class(token, options.scale(), fs, options.base_font_size) {
                    if let Some(violation) = check_range(parsed, options.min_em, options.max_em) {
                        let util = tracking_utility_for(violation.bound_em, options.scale());
                        let replacement = format_class_with_utility(token, &util, false);
                        let start = apply.params_start + token.offset;
                        let end = start + token.raw.len();
                        let lc = ctx.line_col(start);
                        ctx.diagnostics.push(Diagnostic {
                            rule: RULE_NAME.to_string(),
                            severity: ctx.severity,
                            message: format_message(
                                token.raw,
                                parsed,
                                violation,
                                &options.min_label,
                                &options.max_label,
                            ),
                            file: ctx.file.to_path_buf(),
                            start,
                            end,
                            line: lc.line,
                            column: lc.column,
                            fix: Some(TextEdit {
                                start,
                                end,
                                replacement,
                            }),
                        });
                    }
                    continue;
                }
                if let Some(raw_prop) = arbitrary_letter_spacing(token.utility) {
                    if let Some(parsed) =
                        parse_letter_spacing_str(&raw_prop, fs, options.base_font_size, false)
                    {
                        if let Some(violation) = check_range(parsed, options.min_em, options.max_em)
                        {
                            let util = format!(
                                "[letter-spacing:{}]",
                                format_css_em(violation.bound_em)
                            );
                            let replacement = format_class_with_utility(token, &util, false);
                            let start = apply.params_start + token.offset;
                            let end = start + token.raw.len();
                            let lc = ctx.line_col(start);
                            ctx.diagnostics.push(Diagnostic {
                                rule: RULE_NAME.to_string(),
                                severity: ctx.severity,
                                message: format_message(
                                    token.raw,
                                    parsed,
                                    violation,
                                    &options.min_label,
                                    &options.max_label,
                                ),
                                file: ctx.file.to_path_buf(),
                                start,
                                end,
                                line: lc.line,
                                column: lc.column,
                                fix: Some(TextEdit {
                                    start,
                                    end,
                                    replacement,
                                }),
                            });
                        }
                    }
                }
            }
        }
    }
}
