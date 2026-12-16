use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use oxc_ast::ast::{
    ArrayExpressionElement, CallExpression, Expression, JSXAttributeItem, JSXAttributeName,
    JSXOpeningElement, ObjectProperty, ObjectPropertyKind,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use regex::Regex;
use serde::Deserialize;

use crate::classes::{
    ClassLiteral, collect_from_arg, collect_from_jsx_attribute, format_class_with_utility,
    is_class_helper_call, split_classes,
};
use crate::diagnostic::{Diagnostic, TextEdit};
use crate::helpers::jsx::file_matches_ignore;
use crate::helpers::styles::{property_key, static_style_value};
use crate::helpers::units::css_length_to_px;
use crate::{CssRuleContext, JsRuleContext};

pub const RULE_NAME: &str = "max-blur";

const TAILWIND_BLURS: &[(&str, f64)] = &[
    ("xs", 4.0),
    ("sm", 8.0),
    ("md", 12.0),
    ("lg", 16.0),
    ("xl", 24.0),
    ("2xl", 40.0),
    ("3xl", 64.0),
];

fn default_blur_scale() -> &'static HashMap<String, f64> {
    static SCALE: OnceLock<HashMap<String, f64>> = OnceLock::new();
    SCALE.get_or_init(|| {
        TAILWIND_BLURS
            .iter()
            .map(|&(k, v)| (k.to_string(), v))
            .collect()
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlurKind {
    Filter,
    Backdrop,
}

impl BlurKind {
    fn label(self) -> &'static str {
        match self {
            Self::Filter => "blur",
            Self::Backdrop => "backdrop blur",
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLimits {
    filter: Option<f64>,
    backdrop: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    limits: Option<RawLimits>,
    blurs: Option<HashMap<String, f64>>,
    ignore: Option<Vec<String>>,
    attributes: Option<Vec<String>>,
    callees: Option<Vec<String>>,
}

struct Options {
    filter_limit: f64,
    backdrop_limit: f64,
    custom_scale: Option<HashMap<String, f64>>,
}

impl Options {
    fn limit(&self, kind: BlurKind) -> f64 {
        match kind {
            BlurKind::Filter => self.filter_limit,
            BlurKind::Backdrop => self.backdrop_limit,
        }
    }

    fn scale(&self) -> &HashMap<String, f64> {
        self.custom_scale.as_ref().unwrap_or_else(|| default_blur_scale())
    }

    fn from_raw(raw: &RawOptions) -> Self {
        let custom_scale = raw.blurs.as_ref().map(|custom| {
            let mut scale = default_blur_scale().clone();
            scale.extend(custom.iter().map(|(k, v)| (k.clone(), *v)));
            scale
        });
        let filter_limit = raw.limits.as_ref().and_then(|l| l.filter).unwrap_or(20.0);
        let backdrop_limit = raw.limits.as_ref().and_then(|l| l.backdrop).unwrap_or(20.0);
        Self {
            filter_limit,
            backdrop_limit,
            custom_scale,
        }
    }
}

fn format_px(px: f64) -> String {
    if px.fract() == 0.0 {
        format!("{}px", px as i64)
    } else {
        let s = format!("{px:.2}");
        format!("{}px", s.trim_end_matches('0').trim_end_matches('.'))
    }
}

fn blur_kind_of_property(prop: &str) -> Option<BlurKind> {
    let lower = prop.to_ascii_lowercase();
    let stripped = lower
        .trim_start_matches('-')
        .strip_prefix("webkit")
        .unwrap_or(&lower)
        .replace('-', "");
    match stripped.as_str() {
        "filter" => Some(BlurKind::Filter),
        "backdropfilter" => Some(BlurKind::Backdrop),
        _ => None,
    }
}

fn blur_class(utility: &str, scale: &HashMap<String, f64>) -> Option<(BlurKind, Option<f64>, &'static str)> {
    let (kind, prefix, rest) = if let Some(r) = utility.strip_prefix("backdrop-blur") {
        (BlurKind::Backdrop, "backdrop-blur", r)
    } else if let Some(r) = utility.strip_prefix("blur") {
        (BlurKind::Filter, "blur", r)
    } else {
        return None;
    };

    if rest.is_empty() {
        return Some((kind, Some(*scale.get("DEFAULT").unwrap_or(&8.0)), prefix));
    }
    let val = rest.strip_prefix('-')?;
    if val == "none" {
        return Some((kind, Some(0.0), prefix));
    }
    if let Some(&px) = scale.get(val) {
        return Some((kind, Some(px), prefix));
    }
    if val.starts_with('[') && val.ends_with(']') {
        return Some((kind, css_length_to_px(&val[1..val.len() - 1]), prefix));
    }
    Some((kind, None, prefix))
}

fn largest_step_within(limit: f64, scale: &HashMap<String, f64>) -> Option<String> {
    scale
        .iter()
        .filter(|(name, px)| name.as_str() != "DEFAULT" && **px <= limit && **px > 0.0)
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(name, _)| name.clone())
}

fn blurs_in_value(value: &str) -> Vec<(String, f64, usize, usize)> {
    if !value.contains("blur(") && !value.contains("BLUR(") {
        return Vec::new();
    }
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?i)blur\(\s*([^)]*?)\s*\)").unwrap());
    let mut out = Vec::new();
    for caps in re.captures_iter(value) {
        let full = caps.get(0).unwrap();
        if let Some(px) = css_length_to_px(&caps[1]) {
            out.push((full.as_str().to_string(), px, full.start(), full.end()));
        }
    }
    out
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains("blur") {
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
    let class_attrs: &[String] = raw
        .attributes
        .as_deref()
        .unwrap_or(&styling.class_attributes);
    let class_helpers: &[String] = raw.callees.as_deref().unwrap_or(&styling.class_helpers);
    let options = Options::from_raw(&raw);
    let program = ctx.program;

    let mut visitor = JsVisitor {
        ctx,
        options,
        class_attrs,
        class_helpers,
        seen_literals: HashSet::new(),
    };
    visitor.visit_program(program);
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    options: Options,
    class_attrs: &'c [String],
    class_helpers: &'c [String],
    seen_literals: HashSet<(usize, usize)>,
}

impl<'a, 'b, 'c> JsVisitor<'a, 'b, 'c> {

    fn report(
        &mut self,
        found: &str,
        px: f64,
        kind: BlurKind,
        start: usize,
        end: usize,
        fix: Option<TextEdit>,
    ) {
        let limit = self.options.limit(kind);
        let lc = self.ctx.line_col(start);
        self.ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: self.ctx.severity,
            message: format!(
                "`{found}` blurs {}. Large blur radii are expensive to paint (especially in Safari and over large areas): keep {} at or under {}px.",
                format_px(px),
                kind.label(),
                limit
            ),
            file: self.ctx.file.to_path_buf(),
            start,
            end,
            line: lc.line,
            column: lc.column,
            fix,
        });
    }

    fn check_literals(&mut self, literals: Vec<ClassLiteral<'a>>) {
        static ARB_PROP: OnceLock<Regex> = OnceLock::new();
        let arb_re = ARB_PROP.get_or_init(|| Regex::new(r"^\[([a-z-]+):(.+)\]$").unwrap());

        for literal in literals {
            if !literal.value.contains("blur") {
                continue;
            }
            if !self
                .seen_literals
                .insert((literal.span_start, literal.span_end))
            {
                continue;
            }
            for token in split_classes(&literal.value) {
                if let Some((kind, Some(px), prefix)) =
                    blur_class(token.utility, self.options.scale())
                {
                    let limit = self.options.limit(kind);
                    if px <= limit {
                        continue;
                    }
                    let step = largest_step_within(limit, self.options.scale());
                    let util = match step {
                        Some(s) => format!("{prefix}-{s}"),
                        None => format!("{prefix}-[{}]", format_px(limit)),
                    };
                    let replacement = format_class_with_utility(&token, &util, token.negative);
                    let (start, end) = literal.token_span(&token);
                    let fix = literal.replace_token_fix(&token, replacement);
                    self.report(token.raw, px, kind, start, end, fix);
                    continue;
                }
                if token.utility.starts_with('[') {
                    if let Some(caps) = arb_re.captures(token.utility) {
                        let Some(kind) = blur_kind_of_property(&caps[1]) else {
                            continue;
                        };
                        let val = caps[2].replace('_', " ");
                        for (_, px, _, _) in blurs_in_value(&val) {
                            if px > self.options.limit(kind) {
                                let (start, end) = literal.token_span(&token);
                                self.report(token.raw, px, kind, start, end, None);
                            }
                        }
                    }
                }
            }
        }
    }

    fn check_style_value(&mut self, kind: BlurKind, prop_name: &str, expr: &Expression<'a>) {
        match expr {
            Expression::ObjectExpression(obj) => {
                for p in &obj.properties {
                    if let ObjectPropertyKind::ObjectProperty(prop) = p {
                        self.check_style_value(kind, prop_name, &prop.value);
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
                                self.check_style_value(kind, prop_name, inner);
                            }
                        }
                    }
                }
            }
            _ => {
                let Some(raw) = static_style_value(expr) else {
                    return;
                };
                let blurs = blurs_in_value(&raw);
                let limit = self.options.limit(kind);
                let span = expr.span();
                let start = span.start as usize;
                let end = span.end as usize;
                let text = self.ctx.source.get(start..end).unwrap_or("");
                let is_lit = matches!(expr, Expression::StringLiteral(_));

                for (found_blur, px, _, _) in &blurs {
                    if *px <= limit {
                        continue;
                    }
                    let fix = if is_lit && blurs.len() == 1 {
                        let fixed = text.replacen(found_blur, &format!("blur({})", format_px(limit)), 1);
                        Some(TextEdit {
                            start,
                            end,
                            replacement: fixed,
                        })
                    } else {
                        None
                    };
                    self.report(&format!("{prop_name}: {text}"), *px, kind, start, end, fix);
                }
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
            if self.class_attrs.iter().any(|a| a == id.name.as_str()) {
                let mut lits = Vec::new();
                collect_from_jsx_attribute(
                    self.ctx.source,
                    attr,
                    self.class_helpers,
                    None,
                    &mut lits,
                );
                self.check_literals(lits);
            }
        }
        walk::walk_jsx_opening_element(self, elem);
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if is_class_helper_call(call, self.class_helpers) {
            let mut lits = Vec::new();
            let mut seen = HashSet::new();
            for arg in &call.arguments {
                collect_from_arg(
                    self.ctx.source,
                    arg,
                    self.class_helpers,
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

    fn visit_object_property(&mut self, prop: &ObjectProperty<'a>) {
        if let Some(key) = property_key(prop) {
            if let Some(kind) = blur_kind_of_property(&key) {
                self.check_style_value(kind, &key, &prop.value);
            }
        }
        walk::walk_object_property(self, prop);
    }
}

pub fn check_css(ctx: &mut CssRuleContext<'_, '_>) {
    if !ctx.block_source.contains("blur") {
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
    let options = Options::from_raw(&raw);

    for rule in ctx.css_rules {
        for decl in &rule.decls {
            let Some(kind) = blur_kind_of_property(decl.prop) else {
                continue;
            };
            let limit = options.limit(kind);
            for (_, px, rel_start, rel_end) in blurs_in_value(decl.value) {
                if px <= limit {
                    continue;
                }
                let start = decl.value_start + rel_start;
                let end = decl.value_start + rel_end;
                let lc = ctx.line_col(start);
                ctx.diagnostics.push(Diagnostic {
                    rule: RULE_NAME.to_string(),
                    severity: ctx.severity,
                    message: format!(
                        "`{}: {}` blurs {}. Large blur radii are expensive to paint (especially in Safari and over large areas): keep {} at or under {}px.",
                        decl.prop,
                        decl.value,
                        format_px(px),
                        kind.label(),
                        limit
                    ),
                    file: ctx.file.to_path_buf(),
                    start,
                    end,
                    line: lc.line,
                    column: lc.column,
                    fix: Some(TextEdit {
                        start,
                        end,
                        replacement: format!("blur({})", format_px(limit)),
                    }),
                });
            }
        }
        for apply in &rule.applies {
            if !apply.params.contains("blur") {
                continue;
            }
            for token in split_classes(apply.params) {
                let Some((kind, Some(px), prefix)) = blur_class(token.utility, options.scale())
                else {
                    continue;
                };
                let limit = options.limit(kind);
                if px <= limit {
                    continue;
                }
                let step = largest_step_within(limit, options.scale());
                let util = match step {
                    Some(s) => format!("{prefix}-{s}"),
                    None => format!("{prefix}-[{}]", format_px(limit)),
                };
                let replacement = format_class_with_utility(&token, &util, token.negative);
                let start = apply.params_start + token.offset;
                let end = start + token.raw.len();
                let lc = ctx.line_col(start);
                ctx.diagnostics.push(Diagnostic {
                    rule: RULE_NAME.to_string(),
                    severity: ctx.severity,
                    message: format!(
                        "`{}` blurs {}. Large blur radii are expensive to paint (especially in Safari and over large areas): keep {} at or under {}px.",
                        token.raw,
                        format_px(px),
                        kind.label(),
                        limit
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
