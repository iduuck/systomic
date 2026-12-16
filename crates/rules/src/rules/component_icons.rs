use std::collections::HashMap;

use oxc_ast::ast::{
    Expression, JSXAttributeItem, JSXAttributeName, JSXAttributeValue, JSXElement,
    JSXOpeningElement, ObjectPropertyKind,
};
use oxc_ast_visit::Visit;
use oxc_span::GetSpan;
use serde::Deserialize;

use crate::JsRuleContext;
use crate::classes::{collect_from_jsx_attribute, split_classes};
use crate::diagnostic::Diagnostic;
use crate::helpers::annotations::{comment_tag_lines, glob_matches};
use crate::helpers::jsx::{
    JsRegex, attribute, class_attribute_of, expr_static_string, jsx_name, unwrap_parens,
};
use crate::helpers::project_index::{HostStrokeSummary, StrokeValue, normalize_stroke_num};
use crate::helpers::styles::{property_key, static_style_value, to_camel_case};

pub const RULE_NAME: &str = "component-icons";
const ICONS_TAG: &str = "@systomic-icons";

const KNOWN_ICON_PACKAGES: &[&str] = &[
    "lucide-react",
    "@heroicons/react",
    "@tabler/icons-react",
    "react-icons",
    "@phosphor-icons/react",
    "@radix-ui/react-icons",
    "hugeicons-react",
    "iconsax-react",
    "@fortawesome/",
    "@mui/icons-material",
    "@ant-design/icons",
    "feather-icons",
    "react-feather",
    "iconoir-react",
    "solar-icon-set",
];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Options {
    icon_packages: Vec<String>,
    icon_sources: Vec<String>,
    icon_name_pattern: Option<String>,
    default_stroke_width: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct WhenCond {
    prop: String,
    values: Vec<String>,
}

#[derive(Debug, Clone, Default)]
struct IconRuleLine {
    when: Vec<WhenCond>,
    forbid_all: bool,
    allow_all: bool,
    from: Vec<String>,
    names: Vec<String>,
    props: Vec<(String, Vec<String>)>,
}

fn parse_icons_line(line: &str) -> IconRuleLine {
    let mut parsed = IconRuleLine::default();
    for token in line.split_whitespace() {
        let token = token.trim_end_matches(',');
        if token.is_empty() {
            continue;
        }
        if token == "none" {
            parsed.forbid_all = true;
            continue;
        }
        if token == "*" {
            parsed.allow_all = true;
            continue;
        }
        if let Some(rest) = token.strip_prefix("when:") {
            if let Some((prop, vals)) = rest.split_once('=') {
                let values: Vec<String> = vals
                    .split('|')
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect();
                parsed.when.push(WhenCond {
                    prop: prop.to_string(),
                    values,
                });
            } else {
                parsed.when.push(WhenCond {
                    prop: rest.to_string(),
                    values: vec!["true".to_string()],
                });
            }
            continue;
        }
        if let Some(rest) = token.strip_prefix("from:") {
            for pat in rest.split('|').filter(|s| !s.is_empty()) {
                parsed.from.push(pat.to_string());
            }
            continue;
        }
        if let Some((prop, vals)) = token.split_once('=') {
            let values: Vec<String> = vals
                .split('|')
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .collect();
            if !prop.is_empty() && !values.is_empty() {
                parsed.props.push((prop.to_string(), values));
            }
            continue;
        }
        parsed.names.push(token.to_string());
    }
    parsed
}

fn static_attr_value(opening: &JSXOpeningElement<'_>, name: &str) -> Option<String> {
    let attr = attribute(opening, name)?;
    match &attr.value {
        None => Some("true".to_string()),
        Some(JSXAttributeValue::StringLiteral(s)) => Some(s.value.to_string()),
        Some(JSXAttributeValue::ExpressionContainer(c)) => {
            let expr = c.expression.as_expression()?;
            static_expr_value(expr)
        }
        _ => None,
    }
}

fn static_expr_value(expr: &Expression<'_>) -> Option<String> {
    match unwrap_parens(expr) {
        Expression::StringLiteral(s) => Some(s.value.to_string()),
        Expression::NumericLiteral(n) => {
            if n.value.fract() == 0.0 {
                Some(format!("{}", n.value as i64))
            } else {
                Some(format!("{}", n.value))
            }
        }
        Expression::BooleanLiteral(b) => Some(if b.value { "true" } else { "false" }.to_string()),
        Expression::TemplateLiteral(_) => expr_static_string(expr),
        _ => None,
    }
}

fn line_matches_host(line: &IconRuleLine, host_opening: &JSXOpeningElement<'_>) -> bool {
    for cond in &line.when {
        let Some(actual) = static_attr_value(host_opening, &cond.prop) else {
            return false;
        };
        if !cond.values.iter().any(|v| v == &actual) {
            return false;
        }
    }
    true
}

fn select_active_line<'a>(
    lines: &'a [IconRuleLine],
    host_opening: &JSXOpeningElement<'_>,
) -> Option<&'a IconRuleLine> {
    let has_spread = host_opening
        .attributes
        .iter()
        .any(|a| matches!(a, JSXAttributeItem::SpreadAttribute(_)));

    // Prefer the most specific matching `when:` line; fall back to the unconditional default line.
    let mut best: Option<&IconRuleLine> = None;
    for line in lines {
        if !line_matches_host(line, host_opening) {
            continue;
        }
        match best {
            None => best = Some(line),
            Some(prev) => {
                if line.when.len() >= prev.when.len() {
                    best = Some(line);
                }
            }
        }
    }

    // If a spread attribute on the host could supply a prop checked by a conditional `when:` line
    // (e.g. `<SelectTrigger {...(panel ? { unstyled: true } : {})}>`), don't guess the fallback branch.
    if has_spread {
        let matched_conditional = best.is_some_and(|b| !b.when.is_empty());
        if !matched_conditional {
            let has_uncertain_when = lines.iter().any(|l| {
                !l.when.is_empty()
                    && l.when
                        .iter()
                        .any(|c| attribute(host_opening, &c.prop).is_none())
            });
            if has_uncertain_when {
                return None;
            }
        }
    }
    best
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains('<') {
        return;
    }

    let opts: Options = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        Options::default()
    };

    let mut extra_icon_packages = opts.icon_packages;
    extra_icon_packages.extend(opts.icon_sources);
    let icon_name_re = opts
        .icon_name_pattern
        .as_deref()
        .and_then(JsRegex::compile);

    let program = ctx.program;
    let mut visitor = Visitor {
        ctx,
        extra_icon_packages,
        icon_name_re,
        default_stroke_width: opts.default_stroke_width,
        host_cache: HashMap::new(),
        host_stack: Vec::new(),
    };
    visitor.visit_program(program);
}

#[derive(Debug, Clone)]
struct ActiveHost {
    tag: String,
    line: IconRuleLine,
    host_stroke: Option<StrokeValue>,
}

type HostSpecEntry = Option<(Vec<IconRuleLine>, Option<HostStrokeSummary>)>;

struct Visitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    extra_icon_packages: Vec<String>,
    icon_name_re: Option<JsRegex>,
    default_stroke_width: Option<String>,
    host_cache: HashMap<String, HostSpecEntry>,
    host_stack: Vec<ActiveHost>,
}

impl<'a, 'b, 'c> Visitor<'a, 'b, 'c> {
    fn host_spec(
        &mut self,
        tag: &str,
    ) -> Option<(Vec<IconRuleLine>, Option<HostStrokeSummary>)> {
        if let Some(cached) = self.host_cache.get(tag) {
            return cached.clone();
        }
        let root_ident = tag.split('.').next().unwrap_or(tag);
        let current = self.ctx.module_summary();
        let found = self
            .ctx
            .project
            .resolve_declaration(current, root_ident)
            .and_then(|(_, decl)| {
                let comment = decl.comment.as_deref()?;
                if !comment.contains(ICONS_TAG) {
                    return None;
                }
                let lines: Vec<IconRuleLine> = comment_tag_lines(comment, ICONS_TAG)
                    .iter()
                    .map(|l| parse_icons_line(l))
                    .collect();
                if lines.is_empty() {
                    None
                } else {
                    Some((lines, decl.host_stroke))
                }
            });
        self.host_cache.insert(tag.to_string(), found.clone());
        found
    }

    fn import_source_of(&self, tag: &str) -> Option<String> {
        let root_ident = tag.split('.').next().unwrap_or(tag);
        self.ctx
            .module_summary()
            .imports
            .get(root_ident)
            .map(|imp| imp.source.clone())
    }

    fn is_icon_element(&self, tag: &str, active: &IconRuleLine) -> bool {
        if tag == "svg" {
            return true;
        }
        if tag.starts_with(|c: char| c.is_ascii_lowercase()) {
            return false;
        }
        let root_ident = tag.split('.').next().unwrap_or(tag);
        let summary = self.ctx.module_summary();
        let import_src = summary.imports.get(root_ident).map(|imp| imp.source.as_str());
        let is_top_level_local = summary.locals.contains_key(root_ident);

        // Skip dynamic component props/parameters (e.g. `function ListEmptyState({ icon: Icon }) { <Icon /> }`):
        // they have neither an import nor a top-level declaration in this module.
        if import_src.is_none() && !is_top_level_local {
            return false;
        }

        if let Some(src) = import_src {
            if KNOWN_ICON_PACKAGES
                .iter()
                .any(|p| src == *p || src.starts_with(&format!("{p}/")) || src.starts_with(*p))
            {
                return true;
            }
            if self
                .extra_icon_packages
                .iter()
                .any(|p| glob_matches(p, src) || src.starts_with(p.as_str()))
            {
                return true;
            }
            if active.from.iter().any(|p| glob_matches(p, src)) {
                return true;
            }
            if src.contains("/icons/") || src.ends_with("/icons") {
                return true;
            }
        }
        if let Some(re) = &self.icon_name_re {
            if re.is_match(tag) {
                return true;
            }
        } else if tag.ends_with("Icon") || tag.ends_with("Svg") {
            return true;
        }
        if active.names.iter().any(|pat| glob_matches(pat, tag)) {
            return true;
        }
        false
    }

    fn effective_icon_stroke(&self, el: &JSXElement<'a>, host: &ActiveHost) -> StrokeValue {
        let opening = &el.opening_element;
        // 1. Inline style strokeWidth
        for obj in self
            .ctx
            .styles()
            .objects_of_element(opening, &self.ctx.styling.style_attributes)
        {
            for prop in &obj.properties {
                let ObjectPropertyKind::ObjectProperty(p) = prop else {
                    continue;
                };
                let Some(key) = property_key(p) else {
                    continue;
                };
                if to_camel_case(&key) == "strokeWidth" {
                    if let Some(val) = static_style_value(&p.value) {
                        if let Some(norm) = normalize_stroke_num(&val) {
                            return StrokeValue::Static(norm);
                        }
                    }
                    return StrokeValue::Dynamic;
                }
            }
        }
        // 2. Tailwind className stroke-*
        if let Some(class_attr) = class_attribute_of(opening, &self.ctx.styling.class_attributes) {
            let mut lits = Vec::new();
            collect_from_jsx_attribute(
                self.ctx.source,
                class_attr,
                &self.ctx.styling.class_helpers,
                Some(self.ctx.consts()),
                &mut lits,
            );
            let mut found = StrokeValue::Missing;
            for lit in &lits {
                for tok in split_classes(&lit.value) {
                    if !tok.variants.is_empty() {
                        continue;
                    }
                    if let Some(rest) = tok.utility.strip_prefix("stroke-") {
                        if let Some(norm) = normalize_stroke_num(rest) {
                            found = StrokeValue::Static(norm);
                        } else if let Some(inner) =
                            rest.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
                        {
                            let inner = inner
                                .strip_prefix("length:")
                                .or_else(|| inner.strip_prefix("number:"))
                                .unwrap_or(inner)
                                .trim();
                            if inner.contains("var(") || inner.contains("calc(") {
                                found = StrokeValue::Dynamic;
                            } else if let Some(norm) = normalize_stroke_num(inner) {
                                found = StrokeValue::Static(norm);
                            }
                        }
                    }
                }
            }
            if found != StrokeValue::Missing {
                return found;
            }
        }
        // 3. Direct JSX prop strokeWidth / stroke-width
        if let Some(val) = static_attr_value(opening, "strokeWidth")
            .or_else(|| static_attr_value(opening, "stroke-width"))
        {
            if let Some(norm) = normalize_stroke_num(&val) {
                return StrokeValue::Static(norm);
            }
            return StrokeValue::Static(val);
        }
        // 4. Inherited from host
        if let Some(hs) = &host.host_stroke {
            if *hs != StrokeValue::Missing {
                return hs.clone();
            }
        }
        // 5. Default stroke width option
        if let Some(def) = &self.default_stroke_width {
            if let Some(norm) = normalize_stroke_num(def) {
                return StrokeValue::Static(norm);
            }
            return StrokeValue::Static(def.clone());
        }
        StrokeValue::Missing
    }

    fn report(&mut self, span: oxc_span::Span, message: String) {
        let lc = self.ctx.line_col(span.start as usize);
        self.ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: self.ctx.severity,
            file: self.ctx.file.to_path_buf(),
            line: lc.line,
            column: lc.column,
            start: span.start as usize,
            end: span.end as usize,
            message,
            fix: None,
        });
    }

    fn check_icon_against_host(&mut self, el: &JSXElement<'a>, tag: &str, host: &ActiveHost) {
        let rule = &host.line;
        let span = el.opening_element.span();

        if rule.allow_all {
            return;
        }
        if rule.forbid_all {
            self.report(
                span,
                format!("`<`{host_tag}`>` does not allow icons.", host_tag = host.tag),
            );
            return;
        }

        if !rule.from.is_empty() {
            let src = self.import_source_of(tag);
            let ok = src
                .as_deref()
                .is_some_and(|s| rule.from.iter().any(|p| glob_matches(p, s)));
            if !ok {
                let expected = rule
                    .from
                    .iter()
                    .map(|p| format!("`{p}`"))
                    .collect::<Vec<_>>()
                    .join(" or ");
                self.report(
                    span,
                    format!(
                        "Icon `<{tag}>` inside `<{}>` must be imported from {expected}.",
                        host.tag
                    ),
                );
                return;
            }
        }

        if !rule.names.is_empty() && !rule.names.iter().any(|pat| glob_matches(pat, tag)) {
            let expected = rule
                .names
                .iter()
                .map(|n| format!("`<{n}>`"))
                .collect::<Vec<_>>()
                .join(", ");
            self.report(
                span,
                format!(
                    "Icon `<{tag}>` is not allowed inside `<{}>` (allowed: {expected}).",
                    host.tag
                ),
            );
            return;
        }

        for (prop_name, allowed_vals) in &rule.props {
            if prop_name == "strokeWidth" || prop_name == "stroke-width" {
                let effective = self.effective_icon_stroke(el, host);
                match effective {
                    StrokeValue::Dynamic => continue,
                    StrokeValue::Static(actual) => {
                        let ok = allowed_vals.iter().any(|v| {
                            normalize_stroke_num(v).as_deref() == Some(actual.as_str())
                                || v == &actual
                        });
                        if !ok {
                            self.report(
                                span,
                                format!(
                                    "Icon `<{tag}>` inside `<{}>` must have `strokeWidth` of {} (got `{actual}`).",
                                    host.tag,
                                    allowed_vals.join(" or ")
                                ),
                            );
                        }
                    }
                    StrokeValue::Missing => {
                        self.report(
                            span,
                            format!(
                                "Icon `<{tag}>` inside `<{}>` must specify `strokeWidth={}`.",
                                host.tag,
                                allowed_vals.join("|")
                            ),
                        );
                    }
                }
                continue;
            }

            // General prop check (e.g. `size=16|sm`)
            let has_spread = el
                .opening_element
                .attributes
                .iter()
                .any(|a| matches!(a, JSXAttributeItem::SpreadAttribute(_)));
            match attribute(&el.opening_element, prop_name) {
                None => {
                    if !has_spread {
                        self.report(
                            span,
                            format!(
                                "Icon `<{tag}>` inside `<{}>` requires `{prop_name}={}`.",
                                host.tag,
                                allowed_vals.join("|")
                            ),
                        );
                    }
                }
                Some(attr) => {
                    let static_val = match &attr.value {
                        None => Some("true".to_string()),
                        Some(JSXAttributeValue::StringLiteral(s)) => Some(s.value.to_string()),
                        Some(JSXAttributeValue::ExpressionContainer(c)) => c
                            .expression
                            .as_expression()
                            .and_then(static_expr_value),
                        _ => None,
                    };
                    if let Some(actual) = static_val {
                        if !allowed_vals.iter().any(|v| v == &actual) {
                            self.report(
                                span,
                                format!(
                                    "Icon `<{tag}>` inside `<{}>` must use `{prop_name}={}` (got `{actual}`).",
                                    host.tag,
                                    allowed_vals.join("|")
                                ),
                            );
                        }
                    }
                }
            }
        }
    }
}

fn host_inline_stroke(
    opening: &JSXOpeningElement<'_>,
    ctx: &JsRuleContext<'_, '_>,
) -> Option<StrokeValue> {
    let attr = class_attribute_of(opening, &ctx.styling.class_attributes)?;
    let mut lits = Vec::new();
    collect_from_jsx_attribute(
        ctx.source,
        attr,
        &ctx.styling.class_helpers,
        Some(ctx.consts()),
        &mut lits,
    );
    let mut found = None;
    for lit in &lits {
        for tok in split_classes(&lit.value) {
            if tok.variants.is_empty() {
                continue;
            }
            let is_host = tok.variants.iter().all(|v| {
                matches!(*v, "*" | "**" | "[&_*]" | "[&>*]")
                    || (v.starts_with("[&") && v.contains("svg") && v.ends_with(']'))
            });
            if !is_host {
                continue;
            }
            if let Some(rest) = tok.utility.strip_prefix("stroke-") {
                if let Some(norm) = normalize_stroke_num(rest) {
                    found = Some(StrokeValue::Static(norm));
                }
            }
        }
    }
    found
}

impl<'a, 'b, 'c> Visit<'a> for Visitor<'a, 'b, 'c> {
    fn visit_jsx_element(&mut self, el: &JSXElement<'a>) {
        let tag = jsx_name(&el.opening_element.name);

        // 1. Check if THIS element is itself an icon host (`@systomic-icons` — e.g. `SidebarRecordIcon` inside `SidebarItem`).
        //    An icon host is never treated as a leaf icon of an outer host.
        let own_host_spec = if tag.starts_with(|c: char| c.is_ascii_uppercase()) {
            self.host_spec(&tag)
        } else {
            None
        };

        // 2. If not itself an icon host and we're inside an active host, check if THIS element is an icon.
        if own_host_spec.is_none() {
            if let Some(active_host) = self.host_stack.last().cloned() {
                if self.is_icon_element(&tag, &active_host.line) {
                    self.check_icon_against_host(el, &tag, &active_host);
                    return;
                }
            }
        }

        // 3. Push this host onto the stack if it has an active `@systomic-icons` policy.
        let pushed = if let Some((lines, decl_stroke)) = own_host_spec {
            if let Some(active_line) = select_active_line(&lines, &el.opening_element) {
                let hs = host_inline_stroke(&el.opening_element, self.ctx)
                    .or_else(|| decl_stroke.and_then(|s| s.children_stroke));
                self.host_stack.push(ActiveHost {
                    tag: tag.clone(),
                    line: active_line.clone(),
                    host_stroke: hs,
                });
                true
            } else {
                false
            }
        } else {
            false
        };

        // Walk attributes (so `<ActionButton icon={<PlusIcon />} />` sees ActiveHost on stack!) AND children
        for attr in &el.opening_element.attributes {
            if let JSXAttributeItem::Attribute(a) = attr {
                if let JSXAttributeName::Identifier(_) = &a.name {
                    self.visit_jsx_attribute(a);
                }
            }
        }
        for child in &el.children {
            self.visit_jsx_child(child);
        }

        if pushed {
            self.host_stack.pop();
        }
    }
}
