use std::collections::HashSet;

use oxc_ast::ast::{
    CallExpression, Expression, JSXAttributeItem, JSXAttributeName, JSXAttributeValue, JSXElement,
    JSXOpeningElement, LogicalOperator, ObjectExpression, ObjectPropertyKind,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use regex::Regex;
use serde::Deserialize;

use crate::classes::{
    ClassLiteral, arbitrary_value, collect_from_arg, collect_from_jsx_attribute,
    is_class_helper_call, split_classes,
};
use crate::diagnostic::Diagnostic;
use crate::helpers::colors::{
    COLOR_ATTRIBUTES, Palette, color_regex, hardcodes_color, has_token_reference,
};
use crate::helpers::jsx::{file_matches_ignore, glob_to_regex, jsx_name};
use crate::helpers::styles::{StyleResolver, property_key, static_style_value, to_camel_case};
use crate::{CssRuleContext, JsRuleContext};

pub const RULE_NAME: &str = "prefer-semantic-colors";

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    palette: Option<Vec<String>>,
    extend_tailwind: Option<bool>,
    hardcoded: Option<bool>,
    allow: Option<Vec<String>>,
    ignore_elements: Option<Vec<String>>,
    ignore: Option<Vec<String>>,
    attributes: Option<Vec<String>>,
    callees: Option<Vec<String>>,
    style_attributes: Option<Vec<String>>,
}

fn member_path(expr: &Expression<'_>) -> Option<Vec<String>> {
    match expr {
        Expression::Identifier(id) => Some(vec![id.name.to_string()]),
        Expression::StaticMemberExpression(m) => {
            let mut base = member_path(&m.object)?;
            base.push(m.property.name.to_string());
            Some(base)
        }
        Expression::ComputedMemberExpression(m) => {
            let mut base = member_path(&m.object)?;
            let key = match &m.expression {
                Expression::StringLiteral(s) => s.value.to_string(),
                Expression::NumericLiteral(n) => {
                    if n.value.fract() == 0.0 {
                        format!("{}", n.value as i64)
                    } else {
                        n.value.to_string()
                    }
                }
                _ => return None,
            };
            base.push(key);
            Some(base)
        }
        _ => None,
    }
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    let raw: RawOptions = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        RawOptions::default()
    };
    if file_matches_ignore(ctx.rel_path, raw.ignore.as_deref()) {
        return;
    }

    let styling = ctx.styling;
    let class_attributes: &[String] = raw
        .attributes
        .as_deref()
        .unwrap_or(&styling.class_attributes);
    let class_helpers: &[String] = raw.callees.as_deref().unwrap_or(&styling.class_helpers);
    let style_attributes: &[String] = raw
        .style_attributes
        .as_deref()
        .unwrap_or(&styling.style_attributes);

    // Pure non-JSX files can only trigger via StyleX/StyleSheet `create(` or class helper calls.
    if !ctx.source.contains('<')
        && !ctx.source.contains("create(")
        && !class_helpers.iter().any(|h| ctx.source.contains(h.as_str()))
    {
        return;
    }

    let extend = raw.extend_tailwind.unwrap_or(true);
    let custom_palette = if raw.palette.is_some() || !extend {
        Some(Palette::new(raw.palette.as_deref(), extend))
    } else {
        None
    };
    let palette: &Palette = custom_palette
        .as_ref()
        .unwrap_or_else(|| Palette::default_tailwind());
    let check_hardcoded = raw.hardcoded.unwrap_or(false);
    let allow: Vec<Regex> = raw
        .allow
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|g| glob_to_regex(g))
        .collect();
    let ignore_elements: Vec<Regex> = raw
        .ignore_elements
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|g| glob_to_regex(g))
        .collect();
    let styles = ctx.styles();
    let program = ctx.program;

    let mut visitor = JsVisitor {
        ctx,
        palette,
        check_hardcoded,
        allow,
        ignore_elements,
        class_attributes,
        class_helpers,
        style_attributes,
        styles,
        ignored_depth: 0,
        seen_literals: HashSet::new(),
    };
    visitor.visit_program(program);
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    palette: &'c Palette,
    check_hardcoded: bool,
    allow: Vec<Regex>,
    ignore_elements: Vec<Regex>,
    class_attributes: &'c [String],
    class_helpers: &'c [String],
    style_attributes: &'c [String],
    styles: &'a StyleResolver<'a, 'a>,
    ignored_depth: usize,
    seen_literals: HashSet<(usize, usize)>,
}

impl<'a, 'b, 'c> JsVisitor<'a, 'b, 'c> {
    fn is_allowed(&self, candidates: &[&str]) -> bool {
        if self.allow.is_empty() {
            return false;
        }
        candidates
            .iter()
            .any(|c| self.allow.iter().any(|r| r.is_match(c)))
    }

    fn report_palette(&mut self, found: &str, color: &str, start: usize, end: usize) {
        let lc = self.ctx.line_col(start);
        self.ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: self.ctx.severity,
            message: format!(
                "`{found}` uses the palette color `{color}`. Use a semantic color token that says what the color is for (`bg-primary`, `text-muted`)."
            ),
            file: self.ctx.file.to_path_buf(),
            start,
            end,
            line: lc.line,
            column: lc.column,
            fix: None,
        });
    }

    fn report_hardcoded(&mut self, found: &str, start: usize, end: usize) {
        let lc = self.ctx.line_col(start);
        self.ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: self.ctx.severity,
            message: format!(
                "`{found}` hardcodes a color. Use a semantic color token that says what the color is for."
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
        for literal in literals {
            if !self
                .seen_literals
                .insert((literal.span_start, literal.span_end))
            {
                continue;
            }
            for token in split_classes(&literal.value) {
                let (start, end) = literal.token_span(&token);
                if let Some(color) = self.palette.of_utility(token.utility) {
                    if !self.is_allowed(&[token.raw, token.utility, &color]) {
                        self.report_palette(token.raw, &color, start, end);
                    }
                    continue;
                }
                if !token.utility.contains('[') && !token.utility.contains('(') {
                    continue;
                }
                if let Some(reference) = self
                    .palette
                    .references_in(token.utility)
                    .into_iter()
                    .find(|name| !self.is_allowed(&[token.raw, token.utility, name]))
                {
                    self.report_palette(token.raw, &reference, start, end);
                    continue;
                }
                if !self.check_hardcoded {
                    continue;
                }
                if let Some((_, val)) = arbitrary_value(token.utility) {
                    if !has_token_reference(&val)
                        && !val.contains("url(")
                        && color_regex().is_match(&val)
                        && !self.is_allowed(&[token.raw, token.utility, &val])
                    {
                        self.report_hardcoded(token.raw, start, end);
                    }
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
            if key.starts_with("--") {
                continue;
            }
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
        let span = expr.span();
        let text = self
            .ctx
            .source
            .get(span.start as usize..span.end as usize)
            .unwrap_or("")
            .to_string();
        let found = format!("{property}: {text}");
        self.check_value(property, expr, &found);
    }

    fn check_value(&mut self, property: &str, expr: &Expression<'a>, found: &str) {
        match expr {
            Expression::ConditionalExpression(c) => {
                self.check_value(property, &c.consequent, found);
                self.check_value(property, &c.alternate, found);
            }
            Expression::LogicalExpression(l) => {
                if l.operator != LogicalOperator::And {
                    self.check_value(property, &l.left, found);
                }
                self.check_value(property, &l.right, found);
            }
            Expression::TemplateLiteral(tpl) => {
                let partial = !tpl.expressions.is_empty();
                let start = tpl.span.start as usize;
                let end = tpl.span.end as usize;
                for q in &tpl.quasis {
                    let s = q
                        .value
                        .cooked
                        .as_ref()
                        .map(|c| c.as_str())
                        .unwrap_or(q.value.raw.as_str());
                    self.check_string(property, s, start, end, found, partial);
                }
                for inner in &tpl.expressions {
                    self.check_value(property, inner, found);
                }
            }
            Expression::StaticMemberExpression(_) | Expression::ComputedMemberExpression(_) => {
                if let Some(path) = member_path(expr) {
                    if let Some(color) = self.palette.of_path(&path) {
                        let span = expr.span();
                        let start = span.start as usize;
                        let end = span.end as usize;
                        let expr_text = self.ctx.source.get(start..end).unwrap_or("");
                        if !self.is_allowed(&[expr_text, &color]) {
                            self.report_palette(found, &color, start, end);
                        }
                    }
                }
            }
            _ => {
                if let Some(raw) = static_style_value(expr) {
                    let span = expr.span();
                    self.check_string(
                        property,
                        &raw,
                        span.start as usize,
                        span.end as usize,
                        found,
                        false,
                    );
                }
            }
        }
    }

    fn check_string(
        &mut self,
        property: &str,
        raw: &str,
        start: usize,
        end: usize,
        found: &str,
        partial: bool,
    ) {
        if let Some(reference) = self
            .palette
            .references_in(raw)
            .into_iter()
            .find(|name| !self.is_allowed(&[raw, name]))
        {
            self.report_palette(found, &reference, start, end);
            return;
        }
        if !self.check_hardcoded || self.is_allowed(&[raw]) {
            return;
        }
        let is_hardcoded = if partial {
            color_regex().is_match(raw) && !has_token_reference(raw)
        } else {
            hardcodes_color(property, raw)
        };
        if is_hardcoded {
            self.report_hardcoded(found, start, end);
        }
    }
}

impl<'a, 'b, 'c> Visit<'a> for JsVisitor<'a, 'b, 'c> {
    fn visit_jsx_element(&mut self, elem: &JSXElement<'a>) {
        let ignored = !self.ignore_elements.is_empty() && {
            let name = jsx_name(&elem.opening_element.name);
            self.ignore_elements.iter().any(|r| r.is_match(&name))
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
            if self.class_attributes.iter().any(|a| a == attr_name) {
                let consts = self.ctx.consts();
                let mut lits = Vec::new();
                collect_from_jsx_attribute(
                    self.ctx.source,
                    attr,
                    self.class_helpers,
                    Some(consts),
                    &mut lits,
                );
                self.check_literals(lits);
            } else if self.style_attributes.iter().any(|a| a == attr_name) {
                if let Some(JSXAttributeValue::ExpressionContainer(c)) = &attr.value {
                    if let Some(expr) = c.expression.as_expression() {
                        let mut objs = Vec::new();
                        self.styles.objects_of(expr, &mut objs);
                        for obj in objs {
                            self.check_style_object(obj);
                        }
                    }
                }
            } else if COLOR_ATTRIBUTES.contains(&attr_name) {
                if let Some(val) = &attr.value {
                    let val_span = val.span();
                    let val_text = self
                        .ctx
                        .source
                        .get(val_span.start as usize..val_span.end as usize)
                        .unwrap_or("")
                        .to_string();
                    let found = format!("{attr_name}={val_text}");
                    match val {
                        JSXAttributeValue::StringLiteral(lit) => {
                            self.check_string(
                                "color",
                                lit.value.as_str(),
                                lit.span.start as usize,
                                lit.span.end as usize,
                                &found,
                                false,
                            );
                        }
                        JSXAttributeValue::ExpressionContainer(c) => {
                            if let Some(expr) = c.expression.as_expression() {
                                self.check_value("color", expr, &found);
                            }
                        }
                        _ => {}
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
        } else if is_class_helper_call(call, self.class_helpers) {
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
}

pub fn check_css(ctx: &mut CssRuleContext<'_, '_>) {
    let raw: RawOptions = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        RawOptions::default()
    };
    if file_matches_ignore(ctx.rel_path, raw.ignore.as_deref()) {
        return;
    }

    let extend = raw.extend_tailwind.unwrap_or(true);
    let custom_palette = if raw.palette.is_some() || !extend {
        Some(Palette::new(raw.palette.as_deref(), extend))
    } else {
        None
    };
    let palette: &Palette = custom_palette
        .as_ref()
        .unwrap_or_else(|| Palette::default_tailwind());
    // Matches Stylelint behavior: CSS checks hardcoded colors by default unless disabled.
    let check_hardcoded = raw.hardcoded.unwrap_or(true);
    let allow: Vec<Regex> = raw
        .allow
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|g| glob_to_regex(g))
        .collect();
    let is_allowed = |candidates: &[&str]| {
        if allow.is_empty() {
            return false;
        }
        candidates
            .iter()
            .any(|c| allow.iter().any(|r| r.is_match(c)))
    };

    let rules = ctx.css_rules;
    for rule in rules {
        for decl in &rule.decls {
            // Custom properties / preprocessor variables define tokens.
            if decl.prop.starts_with("--") || decl.prop.starts_with('$') || decl.prop.starts_with('@') {
                continue;
            }
            if let Some(reference) = palette
                .references_in(decl.value)
                .into_iter()
                .find(|c| !is_allowed(&[decl.value, c]))
            {
                let found = format!("{}: {}", decl.prop, decl.value);
                let lc = ctx.line_col(decl.value_start);
                ctx.diagnostics.push(Diagnostic {
                    rule: RULE_NAME.to_string(),
                    severity: ctx.severity,
                    message: format!(
                        "`{found}` uses the palette color `{reference}`. Use a semantic color token that says what the color is for."
                    ),
                    file: ctx.file.to_path_buf(),
                    start: decl.value_start,
                    end: decl.value_end,
                    line: lc.line,
                    column: lc.column,
                    fix: None,
                });
                continue;
            }
            if !check_hardcoded || is_allowed(&[decl.value]) {
                continue;
            }
            if hardcodes_color(&to_camel_case(&decl.prop.to_ascii_lowercase()), decl.value) {
                let found = format!("{}: {}", decl.prop, decl.value);
                let lc = ctx.line_col(decl.value_start);
                ctx.diagnostics.push(Diagnostic {
                    rule: RULE_NAME.to_string(),
                    severity: ctx.severity,
                    message: format!(
                        "`{found}` hardcodes a color. Use a semantic color token that says what the color is for."
                    ),
                    file: ctx.file.to_path_buf(),
                    start: decl.value_start,
                    end: decl.value_end,
                    line: lc.line,
                    column: lc.column,
                    fix: None,
                });
            }
        }

        for apply in &rule.applies {
            for token in split_classes(apply.params) {
                let start = apply.params_start + token.offset;
                let end = start + token.raw.len();

                let mut colors = Vec::new();
                if let Some(c) = palette.of_utility(token.utility) {
                    colors.push(c);
                }
                colors.extend(palette.references_in(token.utility));

                if !colors.is_empty() {
                    if let Some(color) = colors
                        .into_iter()
                        .find(|name| !is_allowed(&[token.raw, token.utility, name]))
                    {
                        let lc = ctx.line_col(start);
                        ctx.diagnostics.push(Diagnostic {
                            rule: RULE_NAME.to_string(),
                            severity: ctx.severity,
                            message: format!(
                                "`{}` uses the palette color `{color}`. Use a semantic color token that says what the color is for.",
                                token.raw
                            ),
                            file: ctx.file.to_path_buf(),
                            start,
                            end,
                            line: lc.line,
                            column: lc.column,
                            fix: None,
                        });
                    }
                    continue;
                }

                if !check_hardcoded {
                    continue;
                }
                if let Some((_, val)) = arbitrary_value(token.utility) {
                    if !has_token_reference(&val)
                        && !val.contains("url(")
                        && color_regex().is_match(&val)
                        && !is_allowed(&[token.raw, token.utility, &val])
                    {
                        let lc = ctx.line_col(start);
                        ctx.diagnostics.push(Diagnostic {
                            rule: RULE_NAME.to_string(),
                            severity: ctx.severity,
                            message: format!(
                                "`{}` hardcodes a color. Use a semantic color token that says what the color is for.",
                                token.raw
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
    }
}
