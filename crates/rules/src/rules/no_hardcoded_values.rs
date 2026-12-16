use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use oxc_ast::ast::{
    CallExpression, Expression, JSXAttributeItem, JSXAttributeName, JSXAttributeValue, JSXElement,
    JSXOpeningElement, ObjectExpression, ObjectPropertyKind,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use regex::Regex;
use serde::Deserialize;

use crate::classes::{
    ClassLiteral, ClassToken, arbitrary_value, collect_from_arg, collect_from_jsx_attribute,
    format_class_with_utility, is_class_helper_call, split_classes,
};
use crate::diagnostic::Diagnostic;
use crate::helpers::colors::{
    COLOR_ATTRIBUTES, color_regex, hardcodes_color, has_token_reference,
};
use crate::helpers::jsx::{file_matches_ignore, glob_to_regex, jsx_name};
use crate::helpers::styles::{
    StyleResolver, format_number, property_key, static_style_value, to_camel_case,
};
use crate::helpers::units::{TAILWIND_FONT_SIZES, TAILWIND_RADII, css_length_to_px};
use crate::JsRuleContext;

pub const RULE_NAME: &str = "no-hardcoded-values";

const SPACING_PREFIXES: &[&str] = &[
    "p", "px", "py", "pt", "pr", "pb", "pl", "ps", "pe", "m", "mx", "my", "mt", "mr", "mb", "ml",
    "ms", "me", "gap", "gap-x", "gap-y", "space-x", "space-y", "w", "h", "size", "min-w", "min-h",
    "max-w", "max-h", "inset", "inset-x", "inset-y", "top", "right", "bottom", "left", "start",
    "end", "translate-x", "translate-y", "indent", "basis", "scroll-m", "scroll-mx", "scroll-my",
    "scroll-mt", "scroll-mr", "scroll-mb", "scroll-ml", "scroll-p", "scroll-px", "scroll-py",
    "scroll-pt", "scroll-pr", "scroll-pb", "scroll-pl",
];

const LENGTH_PROPERTIES: &[&str] = &[
    "padding", "paddingTop", "paddingRight", "paddingBottom", "paddingLeft", "paddingInline",
    "paddingBlock", "paddingInlineStart", "paddingInlineEnd", "paddingBlockStart",
    "paddingBlockEnd", "margin", "marginTop", "marginRight", "marginBottom", "marginLeft",
    "marginInline", "marginBlock", "marginInlineStart", "marginInlineEnd", "marginBlockStart",
    "marginBlockEnd", "gap", "rowGap", "columnGap", "width", "height", "minWidth", "minHeight",
    "maxWidth", "maxHeight", "inlineSize", "blockSize", "top", "right", "bottom", "left", "inset",
    "insetInline", "insetBlock", "fontSize", "lineHeight", "letterSpacing", "borderRadius",
    "borderTopLeftRadius", "borderTopRightRadius", "borderBottomLeftRadius",
    "borderBottomRightRadius", "borderWidth", "borderTopWidth", "borderRightWidth",
    "borderBottomWidth", "borderLeftWidth", "outlineWidth", "outlineOffset", "flexBasis",
];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    spacing: Option<f64>,
    radii: Option<HashMap<String, f64>>,
    font_sizes: Option<HashMap<String, f64>>,
    extend_tailwind: Option<bool>,
    lengths: Option<bool>,
    colors: Option<bool>,
    allow: Option<Vec<String>>,
    ignore_elements: Option<Vec<String>>,
    ignore: Option<Vec<String>>,
    attributes: Option<Vec<String>>,
    callees: Option<Vec<String>>,
    style_attributes: Option<Vec<String>>,
}

fn default_radii() -> &'static [(String, f64)] {
    static RADII: OnceLock<Vec<(String, f64)>> = OnceLock::new();
    RADII.get_or_init(|| {
        TAILWIND_RADII
            .iter()
            .map(|&(k, v)| (k.to_string(), v))
            .collect()
    })
}

fn default_font_sizes() -> &'static [(String, f64)] {
    static SIZES: OnceLock<Vec<(String, f64)>> = OnceLock::new();
    SIZES.get_or_init(|| {
        TAILWIND_FONT_SIZES
            .iter()
            .map(|&(k, v)| (k.to_string(), v))
            .collect()
    })
}

struct Options<'c> {
    spacing: f64,
    radii: &'c [(String, f64)],
    font_sizes: &'c [(String, f64)],
    check_lengths: bool,
    check_colors: bool,
    allow: Vec<Regex>,
    ignore_elements: Vec<Regex>,
    class_attributes: &'c [String],
    class_helpers: &'c [String],
    style_attributes: &'c [String],
}

fn scale_entries(
    tailwind: &[(&str, f64)],
    custom: Option<&HashMap<String, f64>>,
    extend: bool,
) -> Vec<(String, f64)> {
    let mut out: Vec<(String, f64)> = custom
        .map(|m| m.iter().map(|(k, v)| (k.clone(), *v)).collect())
        .unwrap_or_default();
    if extend {
        for &(name, val) in tailwind {
            if !custom.is_some_and(|m| m.contains_key(name)) {
                out.push((name.to_string(), val));
            }
        }
    }
    out
}

fn widths_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(?:border(?:-[xytrblse])?|ring|ring-offset|outline|outline-offset|divide-[xy]|stroke|underline-offset|decoration)$").unwrap()
    })
}

fn radius_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^rounded(?:-(?:t|r|b|l|s|e|tl|tr|br|bl|ss|se|es|ee))?$").unwrap()
    })
}

fn length_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:^|[^\w-])(-?\d*\.?\d+)(?:px|rem)\b").unwrap())
}

fn on_scale(prefix: &str, px: f64, token: &ClassToken<'_>, opts: &Options<'_>) -> Option<(String, &'static str)> {
    let negative = (px < 0.0) != token.negative;
    let size = px.abs();

    let build = |utility: &str, allow_negative: bool| -> Option<String> {
        if negative && !allow_negative {
            return None;
        }
        Some(format_class_with_utility(
            token,
            utility,
            negative && allow_negative,
        ))
    };

    if SPACING_PREFIXES.contains(&prefix) {
        if (size - 1.0).abs() < 1e-9 {
            return build(&format!("{prefix}-px"), true).map(|r| (r, "spacing"));
        }
        let steps = size / opts.spacing;
        if (steps * 2.0 - (steps * 2.0).round()).abs() > 1e-9 {
            return None;
        }
        let step_str = format_number(steps);
        return build(&format!("{prefix}-{step_str}"), true).map(|r| (r, "spacing"));
    }

    if widths_regex().is_match(prefix) && size.fract() == 0.0 && !negative {
        let int_size = size as i64;
        let util = if int_size == 1 && prefix.starts_with("border") {
            prefix.to_string()
        } else {
            format!("{prefix}-{int_size}")
        };
        return build(&util, false).map(|r| (r, "width"));
    }

    if radius_regex().is_match(prefix) && !negative {
        let (name, _) = opts.radii.iter().find(|(_, v)| (*v - size).abs() < 1e-9)?;
        let util = if name == "DEFAULT" {
            prefix.to_string()
        } else {
            format!("{prefix}-{name}")
        };
        return build(&util, false).map(|r| (r, "radius"));
    }

    if prefix == "text" && !negative {
        let (name, _) = opts
            .font_sizes
            .iter()
            .find(|(n, v)| n != "DEFAULT" && (*v - size).abs() < 1e-9)?;
        return build(&format!("text-{name}"), false).map(|r| (r, "font size"));
    }

    None
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains('<')
        && !ctx.source.contains('[')
        && !ctx.source.contains("create(")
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

    let extend = raw.extend_tailwind.unwrap_or(true);
    let custom_radii = if raw.radii.is_some() || !extend {
        Some(scale_entries(TAILWIND_RADII, raw.radii.as_ref(), extend))
    } else {
        None
    };
    let custom_font_sizes = if raw.font_sizes.is_some() || !extend {
        Some(scale_entries(
            TAILWIND_FONT_SIZES,
            raw.font_sizes.as_ref(),
            extend,
        ))
    } else {
        None
    };
    let styling = ctx.styling;
    let options = Options {
        spacing: raw.spacing.unwrap_or(4.0),
        radii: custom_radii.as_deref().unwrap_or_else(|| default_radii()),
        font_sizes: custom_font_sizes
            .as_deref()
            .unwrap_or_else(|| default_font_sizes()),
        check_lengths: raw.lengths.unwrap_or(true),
        check_colors: raw.colors.unwrap_or(true),
        allow: raw
            .allow
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|g| glob_to_regex(g))
            .collect(),
        ignore_elements: raw
            .ignore_elements
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|g| glob_to_regex(g))
            .collect(),
        class_attributes: raw
            .attributes
            .as_deref()
            .unwrap_or(&styling.class_attributes),
        class_helpers: raw.callees.as_deref().unwrap_or(&styling.class_helpers),
        style_attributes: raw
            .style_attributes
            .as_deref()
            .unwrap_or(&styling.style_attributes),
    };
    let styles = ctx.styles();
    let program = ctx.program;

    let mut visitor = JsVisitor {
        ctx,
        options,
        styles,
        ignored_depth: 0,
        seen_literals: HashSet::new(),
    };
    visitor.visit_program(program);
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    options: Options<'c>,
    styles: &'a StyleResolver<'a, 'a>,
    ignored_depth: usize,
    seen_literals: HashSet<(usize, usize)>,
}

impl<'a, 'b, 'c> JsVisitor<'a, 'b, 'c> {
    fn is_allowed(&self, candidates: &[&str]) -> bool {
        if self.options.allow.is_empty() {
            return false;
        }
        candidates
            .iter()
            .any(|c| self.options.allow.iter().any(|r| r.is_match(c)))
    }

    fn check_literals(&mut self, literals: Vec<ClassLiteral<'a>>) {
        for literal in literals {
            if !literal.value.contains('[') {
                continue;
            }
            if !self
                .seen_literals
                .insert((literal.span_start, literal.span_end))
            {
                continue;
            }
            for token in split_classes(&literal.value) {
                let Some((prefix, val)) = arbitrary_value(token.utility) else {
                    continue;
                };
                if has_token_reference(&val) || val.contains("url(") {
                    continue;
                }
                if self.is_allowed(&[token.utility, token.raw, &val]) {
                    continue;
                }
                let (start, end) = literal.token_span(&token);
                let lc = self.ctx.line_col(start);

                if self.options.check_colors && color_regex().is_match(&val) {
                    self.ctx.diagnostics.push(Diagnostic {
                        rule: RULE_NAME.to_string(),
                        severity: self.ctx.severity,
                        message: format!(
                            "`{}` hardcodes a color. Use a color token (a theme color or `var(--…)`).",
                            token.raw
                        ),
                        file: self.ctx.file.to_path_buf(),
                        start,
                        end,
                        line: lc.line,
                        column: lc.column,
                        fix: None,
                    });
                    continue;
                }

                if !self.options.check_lengths || !length_regex().is_match(&val) {
                    continue;
                }
                let px = prefix.and_then(|_| css_length_to_px(&val));
                let scaled = match (prefix, px) {
                    (Some(p), Some(px_val)) => on_scale(p, px_val, &token, &self.options),
                    _ => None,
                };
                if let (Some((replacement, scale)), Some(px_val)) = (scaled, px) {
                    let fix = literal.replace_token_fix(&token, replacement.clone());
                    self.ctx.diagnostics.push(Diagnostic {
                        rule: RULE_NAME.to_string(),
                        severity: self.ctx.severity,
                        message: format!(
                            "`{}` hardcodes a length. {}px is `{replacement}` on the {scale} scale.",
                            token.raw,
                            format_number(px_val.abs())
                        ),
                        file: self.ctx.file.to_path_buf(),
                        start,
                        end,
                        line: lc.line,
                        column: lc.column,
                        fix,
                    });
                } else {
                    self.ctx.diagnostics.push(Diagnostic {
                        rule: RULE_NAME.to_string(),
                        severity: self.ctx.severity,
                        message: format!(
                            "`{}` hardcodes a length. Use a value from the scale or a token.",
                            token.raw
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

    fn check_style_object(&mut self, obj: &ObjectExpression<'a>) {
        for prop in &obj.properties {
            let ObjectPropertyKind::ObjectProperty(p) = prop else {
                continue;
            };
            let Some(key) = property_key(p) else { continue };
            if key == "default" || key.starts_with(':') || key.starts_with('@') {
                if let Expression::ObjectExpression(nested) = &p.value {
                    self.check_style_object(nested);
                }
                continue;
            }
            let camel = to_camel_case(&key);
            self.check_style_leaves(&camel, &p.value);
        }
    }

    fn check_style_leaves(&mut self, property: &str, expr: &Expression<'a>) {
        if let Expression::ObjectExpression(obj) = expr {
            for prop in &obj.properties {
                if let ObjectPropertyKind::ObjectProperty(p) = prop {
                    self.check_style_leaves(property, &p.value);
                }
            }
            return;
        }
        let Some(raw) = static_style_value(expr) else {
            return;
        };
        let span = expr.span();
        let start = span.start as usize;
        let end = span.end as usize;
        let text = self.ctx.source.get(start..end).unwrap_or("");
        let found = format!("{property}: {text}");
        if self.is_allowed(&[&raw, &found]) {
            return;
        }

        if self.options.check_colors && hardcodes_color(property, &raw) {
            let lc = self.ctx.line_col(start);
            self.ctx.diagnostics.push(Diagnostic {
                rule: RULE_NAME.to_string(),
                severity: self.ctx.severity,
                message: format!(
                    "`{found}` hardcodes a color. Use a color token (a theme color or `var(--…)`)."
                ),
                file: self.ctx.file.to_path_buf(),
                start,
                end,
                line: lc.line,
                column: lc.column,
                fix: None,
            });
            return;
        }

        if !self.options.check_lengths
            || !LENGTH_PROPERTIES.contains(&property)
            || has_token_reference(&raw)
        {
            return;
        }
        let is_number = matches!(expr, Expression::NumericLiteral(_));
        let bad = if is_number {
            let num = match expr {
                Expression::NumericLiteral(n) => n.value,
                _ => 0.0,
            };
            num != 0.0 && property != "lineHeight"
        } else {
            length_regex().is_match(&raw)
        };
        if !bad {
            return;
        }
        let lc = self.ctx.line_col(start);
        self.ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: self.ctx.severity,
            message: format!("`{found}` hardcodes a length. Use a value from the scale or a token."),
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
        let ignored = !self.options.ignore_elements.is_empty() && {
            let name = jsx_name(&elem.opening_element.name);
            self.options
                .ignore_elements
                .iter()
                .any(|r| r.is_match(&name))
        };
        if ignored {
            self.ignored_depth += 1;
        }
        walk::walk_jsx_element(self, elem);
        if ignored {
            self.ignored_depth -= 1;
        }
    }

    fn visit_jsx_opening_element(&mut self, elem: &JSXOpeningElement<'a>) {
        if self.ignored_depth > 0 {
            return;
        }
        for item in &elem.attributes {
            let JSXAttributeItem::Attribute(attr) = item else {
                continue;
            };
            let JSXAttributeName::Identifier(id) = &attr.name else {
                continue;
            };
            let attr_name = id.name.as_str();
            if self.options.class_attributes.iter().any(|a| a == attr_name) {
                let consts = self.ctx.consts();
                let mut lits = Vec::new();
                collect_from_jsx_attribute(
                    self.ctx.source,
                    attr,
                    self.options.class_helpers,
                    Some(consts),
                    &mut lits,
                );
                self.check_literals(lits);
            } else if self.options.style_attributes.iter().any(|a| a == attr_name) {
                if let Some(JSXAttributeValue::ExpressionContainer(c)) = &attr.value {
                    if let Some(expr) = c.expression.as_expression() {
                        let mut objs = Vec::new();
                        self.styles.objects_of(expr, &mut objs);
                        for obj in objs {
                            self.check_style_object(obj);
                        }
                    }
                }
            } else if self.options.check_colors && COLOR_ATTRIBUTES.contains(&attr_name) {
                if let Some(JSXAttributeValue::StringLiteral(lit)) = &attr.value {
                    let val = lit.value.as_str();
                    let found = format!("{attr_name}=\"{val}\"");
                    if color_regex().is_match(val) && !self.is_allowed(&[val, &found]) {
                        let start = lit.span.start as usize;
                        let end = lit.span.end as usize;
                        let lc = self.ctx.line_col(start);
                        self.ctx.diagnostics.push(Diagnostic {
                            rule: RULE_NAME.to_string(),
                            severity: self.ctx.severity,
                            message: format!(
                                "`{found}` hardcodes a color. Use a color token (a theme color or `var(--…)`)."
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
        walk::walk_jsx_opening_element(self, elem);
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if self.ignored_depth > 0 {
            return;
        }
        if self.styles.imports.is_create(call) {
            for arg in &call.arguments {
                if let Some(Expression::ObjectExpression(sheet)) = arg.as_expression() {
                    for prop in &sheet.properties {
                        if let ObjectPropertyKind::ObjectProperty(p) = prop {
                            if let Expression::ObjectExpression(rule_obj) = &p.value {
                                self.check_style_object(rule_obj);
                            }
                        }
                    }
                }
            }
        } else if is_class_helper_call(call, self.options.class_helpers) {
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
}
