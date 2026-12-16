use std::collections::{HashMap, HashSet};

use oxc_ast::ast::{
    ArrowFunctionExpression, BindingPatternKind, Expression, Function, JSXAttributeItem,
    JSXAttributeName, JSXAttributeValue, JSXElement, JSXOpeningElement, ObjectPropertyKind,
    VariableDeclarator,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use serde::Deserialize;
use serde_json::Value;

use crate::JsRuleContext;
use crate::classes::{collect_from_jsx_attribute, split_classes};
use crate::diagnostic::Diagnostic;
use crate::helpers::annotations::{comment_tag_lines, glob_matches};
use crate::helpers::jsx::{
    JsRegex, attribute, class_attribute_of, expr_static_string, jsx_name, unwrap_parens,
};
use crate::helpers::project_index::{
    HostStrokeSummary, StrokeValue, extract_host_stroke_from_class_str, normalize_stroke_num,
    parse_stroke_utility,
};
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

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum ScalarOrVec {
    Many(Vec<Value>),
    One(Value),
}

impl ScalarOrVec {
    fn into_strings(self) -> Vec<String> {
        let items = match self {
            Self::Many(v) => v,
            Self::One(v) => vec![v],
        };
        items.into_iter().filter_map(json_val_to_string).collect()
    }
}

fn json_val_to_string(v: Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(if b { "true" } else { "false" }.to_string()),
        _ => None,
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct MatcherOption {
    when: HashMap<String, ScalarOrVec>,
    none: bool,
    sources: Vec<String>,
    names: Vec<String>,
    name_pattern: Option<String>,
    props: HashMap<String, ScalarOrVec>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum ComponentOption {
    Keyword(String),
    Many(Vec<MatcherOption>),
    One(MatcherOption),
}

impl ComponentOption {
    fn into_lines(self) -> Vec<IconRuleLine> {
        match self {
            Self::Keyword(k) => {
                if k == "none" {
                    vec![IconRuleLine {
                        forbid_all: true,
                        ..Default::default()
                    }]
                } else if k == "*" {
                    vec![IconRuleLine {
                        allow_all: true,
                        ..Default::default()
                    }]
                } else {
                    Vec::new()
                }
            }
            Self::One(m) => vec![matcher_to_line(m)],
            Self::Many(ms) => ms.into_iter().map(matcher_to_line).collect(),
        }
    }
}

fn matcher_to_line(m: MatcherOption) -> IconRuleLine {
    let when = m
        .when
        .into_iter()
        .map(|(prop, vals)| WhenCond {
            prop,
            values: vals.into_strings(),
        })
        .collect();
    let props = m
        .props
        .into_iter()
        .map(|(prop, vals)| (prop, vals.into_strings()))
        .collect();
    IconRuleLine {
        when,
        forbid_all: m.none,
        allow_all: false,
        from: m.sources,
        names: m.names,
        name_pattern: m.name_pattern,
        props,
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Options {
    components: HashMap<String, Option<ComponentOption>>,
    icon_packages: Vec<String>,
    icon_sources: Vec<String>,
    icon_name_pattern: Option<String>,
    default_stroke_width: Option<Value>,
    default_props: HashMap<String, Value>,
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
    name_pattern: Option<String>,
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

fn attr_overridden_by_spread(opening: &JSXOpeningElement<'_>, prop_name: &str) -> bool {
    let mut prop_idx: Option<usize> = None;
    let mut spread_idx: Option<usize> = None;
    for (idx, item) in opening.attributes.iter().enumerate() {
        match item {
            JSXAttributeItem::SpreadAttribute(_) => spread_idx = Some(idx),
            JSXAttributeItem::Attribute(a) => {
                if matches!(&a.name, JSXAttributeName::Identifier(id) if id.name.as_str() == prop_name)
                {
                    prop_idx = Some(idx);
                }
            }
        }
    }
    match (prop_idx, spread_idx) {
        (Some(p), Some(s)) => s > p,
        (None, Some(_)) => true,
        _ => false,
    }
}

/// Select ALL active matching lines at the highest `when:` specificity (OR alternatives).
fn select_active_lines<'a>(
    lines: &'a [IconRuleLine],
    host_opening: &JSXOpeningElement<'_>,
) -> Vec<&'a IconRuleLine> {
    // If ANY `when:` prop is dynamically passed (present but non-static) or overridden by a trailing spread,
    // we cannot safely determine which conditional branch applies.
    for line in lines {
        for cond in &line.when {
            if attr_overridden_by_spread(host_opening, &cond.prop) {
                return Vec::new();
            }
            if attribute(host_opening, &cond.prop).is_some()
                && static_attr_value(host_opening, &cond.prop).is_none()
            {
                return Vec::new();
            }
        }
    }

    let matching: Vec<&'a IconRuleLine> = lines
        .iter()
        .filter(|l| line_matches_host(l, host_opening))
        .collect();
    let Some(max_when) = matching.iter().map(|l| l.when.len()).max() else {
        return Vec::new();
    };
    matching
        .into_iter()
        .filter(|l| l.when.len() == max_when)
        .collect()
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

    let option_components: HashMap<String, Option<Vec<IconRuleLine>>> = opts
        .components
        .into_iter()
        .map(|(k, v)| (k, v.map(ComponentOption::into_lines)))
        .collect();

    let mut extra_icon_packages = opts.icon_packages;
    extra_icon_packages.extend(opts.icon_sources);
    let icon_name_re = opts
        .icon_name_pattern
        .as_deref()
        .and_then(JsRegex::compile);

    let mut default_props: HashMap<String, String> = HashMap::new();
    for (k, v) in opts.default_props {
        if let Some(s) = json_val_to_string(v) {
            default_props.insert(k, s);
        }
    }
    let default_stroke_width = opts
        .default_stroke_width
        .and_then(json_val_to_string)
        .or_else(|| default_props.get("strokeWidth").cloned())
        .or_else(|| default_props.get("stroke-width").cloned());

    let program = ctx.program;
    let mut visitor = Visitor {
        ctx,
        option_components,
        extra_icon_packages,
        icon_name_re,
        default_stroke_width,
        default_props,
        host_cache: HashMap::new(),
        host_stack: Vec::new(),
        fn_locals_stack: Vec::new(),
    };
    visitor.visit_program(program);
}

#[derive(Debug, Clone)]
struct ActiveHost {
    tag: String,
    lines: Vec<IconRuleLine>,
    host_stroke: Option<StrokeValue>,
    prop_strokes: HashMap<String, StrokeValue>,
}

type HostSpecEntry = Option<(Vec<IconRuleLine>, Option<HostStrokeSummary>)>;

struct Visitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    option_components: HashMap<String, Option<Vec<IconRuleLine>>>,
    extra_icon_packages: Vec<String>,
    icon_name_re: Option<JsRegex>,
    default_stroke_width: Option<String>,
    default_props: HashMap<String, String>,
    host_cache: HashMap<String, HostSpecEntry>,
    host_stack: Vec<ActiveHost>,
    fn_locals_stack: Vec<HashSet<String>>,
}

fn collect_binding_names(kind: &BindingPatternKind<'_>, out: &mut HashSet<String>) {
    match kind {
        BindingPatternKind::BindingIdentifier(id) => {
            out.insert(id.name.to_string());
        }
        BindingPatternKind::ObjectPattern(obj) => {
            for prop in &obj.properties {
                collect_binding_names(&prop.value.kind, out);
            }
            if let Some(rest) = &obj.rest {
                collect_binding_names(&rest.argument.kind, out);
            }
        }
        BindingPatternKind::ArrayPattern(arr) => {
            for elem in arr.elements.iter().flatten() {
                collect_binding_names(&elem.kind, out);
            }
            if let Some(rest) = &arr.rest {
                collect_binding_names(&rest.argument.kind, out);
            }
        }
        BindingPatternKind::AssignmentPattern(ap) => {
            collect_binding_names(&ap.left.kind, out);
        }
    }
}

fn resolve_host_decl_stroke(
    decl_stroke: &HostStrokeSummary,
    host_opening: &JSXOpeningElement<'_>,
) -> Option<StrokeValue> {
    let has_spread = host_opening
        .attributes
        .iter()
        .any(|a| matches!(a, JSXAttributeItem::SpreadAttribute(_)));

    if decl_stroke.has_variant_strokes {
        // Check each variant prop referenced by `variant_strokes`
        let mut variant_props: Vec<&str> = Vec::new();
        for (prop, _, _) in &decl_stroke.variant_strokes {
            if !variant_props.contains(&prop.as_str()) {
                variant_props.push(prop.as_str());
            }
        }
        for prop in &variant_props {
            if let Some(attr) = attribute(host_opening, prop) {
                match static_attr_value(host_opening, prop) {
                    Some(val) => {
                        if let Some((_, _, sv)) = decl_stroke
                            .variant_strokes
                            .iter()
                            .rev()
                            .find(|(p, v, _)| p == prop && v == &val)
                        {
                            return Some(sv.clone());
                        }
                    }
                    None => {
                        let _ = attr;
                        return Some(StrokeValue::Dynamic);
                    }
                }
            } else if has_spread {
                return Some(StrokeValue::Dynamic);
            } else if let Some(def_val) = decl_stroke.default_variants.get(*prop) {
                if let Some((_, _, sv)) = decl_stroke
                    .variant_strokes
                    .iter()
                    .rev()
                    .find(|(p, v, _)| p == prop && v == def_val)
                {
                    return Some(sv.clone());
                }
            }
        }
    }

    decl_stroke.children_stroke.clone()
}

/// Evaluate stroke width from a class expression, respecting static boolean ternaries
/// (`true ? "stroke-[1.5]" : "stroke-2"`) and dynamic disagreements (`thin ? "stroke-[1.5]" : "stroke-2"`).
fn eval_icon_class_expr_stroke(
    expr: &Expression<'_>,
    ctx: &JsRuleContext<'_, '_>,
    depth: u8,
) -> StrokeValue {
    if depth > 8 {
        return StrokeValue::Missing;
    }
    match unwrap_parens(expr) {
        Expression::StringLiteral(s) => stroke_from_class_str(s.value.as_str()),
        Expression::ConditionalExpression(c) => {
            if let Expression::BooleanLiteral(b) = unwrap_parens(&c.test) {
                return if b.value {
                    eval_icon_class_expr_stroke(&c.consequent, ctx, depth + 1)
                } else {
                    eval_icon_class_expr_stroke(&c.alternate, ctx, depth + 1)
                };
            }
            let a = eval_icon_class_expr_stroke(&c.consequent, ctx, depth + 1);
            let b = eval_icon_class_expr_stroke(&c.alternate, ctx, depth + 1);
            if a == b {
                a
            } else if a != StrokeValue::Missing || b != StrokeValue::Missing {
                StrokeValue::Dynamic
            } else {
                StrokeValue::Missing
            }
        }
        Expression::LogicalExpression(l) => {
            let r = eval_icon_class_expr_stroke(&l.right, ctx, depth + 1);
            if l.operator == oxc_ast::ast::LogicalOperator::And {
                if r != StrokeValue::Missing {
                    StrokeValue::Dynamic
                } else {
                    StrokeValue::Missing
                }
            } else {
                let left = eval_icon_class_expr_stroke(&l.left, ctx, depth + 1);
                if left != StrokeValue::Missing { left } else { r }
            }
        }
        other => {
            let mut lits = Vec::new();
            let mut seen = HashSet::new();
            crate::classes::collect_from_expr(
                ctx.source,
                other,
                &ctx.styling.class_helpers,
                Some(ctx.consts()),
                0,
                &mut seen,
                &mut lits,
            );
            let mut found = StrokeValue::Missing;
            for lit in &lits {
                let sv = stroke_from_class_str(&lit.value);
                if sv != StrokeValue::Missing {
                    found = sv;
                }
            }
            found
        }
    }
}

fn stroke_from_class_str(text: &str) -> StrokeValue {
    let mut found = StrokeValue::Missing;
    for tok in split_classes(text) {
        let allowed_variant = tok.variants.is_empty()
            || tok.variants.iter().all(|v| {
                matches!(*v, "*" | "**" | "[&_*]" | "[&>*]")
                    || (v.starts_with("[&")
                        && v.ends_with(']')
                        && (v.contains("path") || v.contains("svg") || v.contains("circle") || v.contains("line")))
            });
        if !allowed_variant {
            continue;
        }
        if let Some(sv) = parse_stroke_utility(tok.utility) {
            found = sv;
        }
    }
    found
}

impl<'a, 'b, 'c> Visitor<'a, 'b, 'c> {
    fn is_fn_local(&self, name: &str) -> bool {
        self.fn_locals_stack.iter().any(|s| s.contains(name))
    }

    fn host_spec(
        &mut self,
        tag: &str,
    ) -> Option<(Vec<IconRuleLine>, Option<HostStrokeSummary>)> {
        if let Some(cached) = self.host_cache.get(tag) {
            return cached.clone();
        }
        // Check config overrides (including aliased hosts like `Menu as M` -> `M.Item` matches `Menu.Item`)
        let canon = {
            let mut parts = tag.splitn(2, '.');
            let root = parts.next().unwrap_or(tag);
            let rest = parts.next();
            if let Some(imp) = self.ctx.module_summary().imports.get(root) {
                if !imp.is_namespace && imp.imported != "default" {
                    match rest {
                        Some(r) => format!("{}.{r}", imp.imported),
                        None => imp.imported.clone(),
                    }
                } else {
                    tag.to_string()
                }
            } else {
                tag.to_string()
            }
        };
        if let Some(opt_entry) = self
            .option_components
            .get(tag)
            .or_else(|| self.option_components.get(&canon))
        {
            let res = opt_entry
                .as_ref()
                .filter(|lines| !lines.is_empty())
                .map(|lines| (lines.clone(), None));
            self.host_cache.insert(tag.to_string(), res.clone());
            return res;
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
        let mut parts = tag.splitn(2, '.');
        let root_ident = parts.next().unwrap_or(tag);
        let member = parts.next();
        if self.is_fn_local(root_ident) {
            return None;
        }
        let imp = self.ctx.module_summary().imports.get(root_ident)?;
        if imp.is_namespace {
            if let Some(m) = member {
                return Some(format!("{}/{}", imp.source.trim_end_matches('/'), m));
            }
        }
        Some(imp.source.clone())
    }

    fn canonical_icon_name(&self, tag: &str) -> String {
        let root_ident = tag.split('.').next().unwrap_or(tag);
        if self.is_fn_local(root_ident) {
            return tag.to_string();
        }
        if let Some(imp) = self.ctx.module_summary().imports.get(root_ident) {
            if !imp.is_namespace && imp.imported != "default" && !tag.contains('.') {
                return imp.imported.clone();
            }
        }
        tag.to_string()
    }

    fn is_icon_name(&self, tag: &str, lines: &[IconRuleLine], has_children: bool) -> bool {
        if tag == "svg" {
            return true;
        }
        if tag.starts_with(|c: char| c.is_ascii_lowercase()) {
            return false;
        }
        // Wrapper components with JSX children (e.g. `<IconSwap><HomeIcon /></IconSwap>`) are not leaf icons.
        if has_children {
            return false;
        }
        let root_ident = tag.split('.').next().unwrap_or(tag);
        let summary = self.ctx.module_summary();
        let is_local = self.is_fn_local(root_ident);
        let import_src = if is_local {
            None
        } else {
            summary.imports.get(root_ident).map(|imp| imp.source.as_str())
        };

        // Skip function parameters and local dynamic variables (e.g. `{ iconStart: IconStart }`, `const StatusIcon = ...`).
        // Local component declarations inside a function (e.g. `function InfoIcon()`) shadow imports and are checked by name!
        if import_src.is_none() && is_local {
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
            if lines
                .iter()
                .any(|l| l.from.iter().any(|p| glob_matches(p, src)))
            {
                return true;
            }
            if src.contains("/icons/") || src.ends_with("/icons") {
                return true;
            }
        }
        let canon = self.canonical_icon_name(tag);
        if let Some(re) = &self.icon_name_re {
            if re.is_match(tag) || re.is_match(&canon) {
                return true;
            }
        } else if tag.ends_with("Icon")
            || tag.ends_with("Svg")
            || canon.ends_with("Icon")
            || canon.ends_with("Svg")
        {
            return true;
        }
        if lines
            .iter()
            .any(|l| l.names.iter().any(|pat| glob_matches(pat, &canon) || glob_matches(pat, tag)))
        {
            return true;
        }
        false
    }

    fn effective_icon_stroke(
        &self,
        el: Option<&JSXElement<'a>>,
        host: &ActiveHost,
        via_prop: Option<&str>,
    ) -> StrokeValue {
        if let Some(el) = el {
            let opening = &el.opening_element;
            let styles = self.ctx.styles();

            // Check if a non-stylex `{...spread}` appears after style/class/strokeWidth
            let mut last_stroke_source_idx: Option<usize> = None;
            let mut last_unknown_spread_idx: Option<usize> = None;
            let mut stylex_has_trailing_unknown = false;
            for (idx, item) in opening.attributes.iter().enumerate() {
                match item {
                    JSXAttributeItem::SpreadAttribute(s) => {
                        if !styles.is_stylex_props_expr(&s.argument) {
                            last_unknown_spread_idx = Some(idx);
                        } else {
                            last_stroke_source_idx = Some(idx);
                            if let Expression::CallExpression(call) = unwrap_parens(&s.argument) {
                                let mut saw_known = false;
                                let mut trailing_unknown = false;
                                for arg in &call.arguments {
                                    let mut tmp = Vec::new();
                                    if let Some(e) = arg.as_expression() {
                                        styles.objects_of(e, &mut tmp);
                                    } else if let oxc_ast::ast::Argument::SpreadElement(sp) = arg {
                                        styles.objects_of(&sp.argument, &mut tmp);
                                    }
                                    if tmp.is_empty() {
                                        if saw_known {
                                            trailing_unknown = true;
                                        }
                                    } else {
                                        saw_known = true;
                                        trailing_unknown = false;
                                    }
                                }
                                if trailing_unknown {
                                    stylex_has_trailing_unknown = true;
                                }
                            }
                        }
                    }
                    JSXAttributeItem::Attribute(a) => {
                        if let JSXAttributeName::Identifier(id) = &a.name {
                            let n = id.name.as_str();
                            if matches!(n, "strokeWidth" | "stroke-width")
                                || self.ctx.styling.style_attributes.iter().any(|s| s == n)
                                || self.ctx.styling.class_attributes.iter().any(|c| c == n)
                            {
                                last_stroke_source_idx = Some(idx);
                            }
                        }
                    }
                }
            }
            if stylex_has_trailing_unknown {
                return StrokeValue::Dynamic;
            }
            if let (Some(spread_i), Some(src_i)) = (last_unknown_spread_idx, last_stroke_source_idx)
            {
                if spread_i > src_i {
                    return StrokeValue::Dynamic;
                }
            }

            // 1. Inline style / StyleX strokeWidth (checking for trailing spread inside style object)
            let mut style_stroke = StrokeValue::Missing;
            for obj in styles.objects_of_element(opening, &self.ctx.styling.style_attributes) {
                let mut seen_in_obj = false;
                for prop in &obj.properties {
                    match prop {
                        ObjectPropertyKind::SpreadProperty(_) => {
                            if seen_in_obj {
                                style_stroke = StrokeValue::Dynamic;
                            }
                        }
                        ObjectPropertyKind::ObjectProperty(p) => {
                            let Some(key) = property_key(p) else {
                                continue;
                            };
                            if to_camel_case(&key) == "strokeWidth" {
                                seen_in_obj = true;
                                if let Some(val) = static_style_value(&p.value) {
                                    if let Some(norm) = normalize_stroke_num(&val) {
                                        style_stroke = StrokeValue::Static(norm);
                                    } else {
                                        style_stroke = StrokeValue::Dynamic;
                                    }
                                } else {
                                    style_stroke = StrokeValue::Dynamic;
                                }
                            }
                        }
                    }
                }
            }
            if style_stroke != StrokeValue::Missing {
                return style_stroke;
            }

            // 2. Tailwind className stroke-* & CSS module base `stroke-width` (e.g. `svg.svgIcon { stroke-width: 1.5; }`)
            if let Some(class_attr) = class_attribute_of(opening, &self.ctx.styling.class_attributes)
            {
                let sv = match &class_attr.value {
                    Some(JSXAttributeValue::StringLiteral(s)) => {
                        stroke_from_class_str(s.value.as_str())
                    }
                    Some(JSXAttributeValue::ExpressionContainer(c)) => c
                        .expression
                        .as_expression()
                        .map(|e| eval_icon_class_expr_stroke(e, self.ctx, 0))
                        .unwrap_or(StrokeValue::Missing),
                    _ => StrokeValue::Missing,
                };
                if sv != StrokeValue::Missing {
                    return sv;
                }
                let sheets = self.ctx.stylesheets();
                if !sheets.is_empty() {
                    let matches = sheets.lookup_for_class_attr(
                        self.ctx.source,
                        class_attr,
                        &self.ctx.styling.class_helpers,
                        Some(self.ctx.consts()),
                        self.ctx.project,
                    );
                    let mut css_stroke = StrokeValue::Missing;
                    for rule in &matches.rules {
                        if rule.conditional
                            || rule.target != crate::helpers::css_lookup::SelectorTarget::Base
                        {
                            continue;
                        }
                        for decl in &rule.decls {
                            if decl.prop.eq_ignore_ascii_case("stroke-width") {
                                if let Some(norm) = normalize_stroke_num(&decl.value) {
                                    css_stroke = StrokeValue::Static(norm);
                                } else {
                                    css_stroke = StrokeValue::Dynamic;
                                }
                            }
                        }
                    }
                    if css_stroke != StrokeValue::Missing {
                        return css_stroke;
                    }
                }
            }

            // 3. Direct JSX prop strokeWidth / stroke-width
            if let Some(attr) = attribute(opening, "strokeWidth")
                .or_else(|| attribute(opening, "stroke-width"))
            {
                match &attr.value {
                    Some(JSXAttributeValue::StringLiteral(s)) => {
                        if let Some(norm) = normalize_stroke_num(s.value.as_str()) {
                            return StrokeValue::Static(norm);
                        }
                        return StrokeValue::Static(s.value.to_string());
                    }
                    Some(JSXAttributeValue::ExpressionContainer(c)) => {
                        if let Some(val) = c.expression.as_expression().and_then(static_expr_value)
                        {
                            if let Some(norm) = normalize_stroke_num(&val) {
                                return StrokeValue::Static(norm);
                            }
                            return StrokeValue::Static(val);
                        }
                        return StrokeValue::Dynamic;
                    }
                    _ => {}
                }
            }
            if last_unknown_spread_idx.is_some() && last_stroke_source_idx.is_none() {
                return StrokeValue::Dynamic;
            }
        }

        // 4. Inherited from host (variant/inline host stroke first, then prop-specific fallback stroke)
        if let Some(hs) = &host.host_stroke {
            if *hs != StrokeValue::Missing {
                return hs.clone();
            }
        }
        if let Some(prop_name) = via_prop {
            if let Some(ps) = host.prop_strokes.get(prop_name) {
                if *ps != StrokeValue::Missing {
                    return ps.clone();
                }
            }
        }

        // 5. Global stylesheet `svg { stroke-width: ... }`
        let sheets = self.ctx.stylesheets();
        if !sheets.is_empty() {
            if let Some(val) = sheets.lookup_tag_decl("svg", "stroke-width", self.ctx.project) {
                if let Some(norm) = normalize_stroke_num(&val) {
                    return StrokeValue::Static(norm);
                }
                return StrokeValue::Dynamic;
            }
        }

        // 6. Default stroke width option / defaultProps
        if let Some(def) = &self.default_stroke_width {
            if let Some(norm) = normalize_stroke_num(def) {
                return StrokeValue::Static(norm);
            }
            return StrokeValue::Static(def.clone());
        }

        StrokeValue::Missing
    }

    fn line_accepts_icon(
        &self,
        rule: &IconRuleLine,
        el: Option<&JSXElement<'a>>,
        tag: &str,
        host: &ActiveHost,
        via_prop: Option<&str>,
    ) -> Result<(), String> {
        if rule.allow_all {
            return Ok(());
        }
        if rule.forbid_all {
            return Err(format!("`<{}>` does not allow icons.", host.tag));
        }

        let canon = self.canonical_icon_name(tag);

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
                return Err(format!(
                    "Icon `<{tag}>` inside `<{}>` must be imported from {expected}.",
                    host.tag
                ));
            }
        }

        if !rule.names.is_empty()
            && !rule.names.iter().any(|pat| glob_matches(pat, &canon))
        {
            let expected = rule
                .names
                .iter()
                .map(|n| format!("`<{n}>`"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "Icon `<{tag}>` is not allowed inside `<{}>` (allowed: {expected}).",
                host.tag
            ));
        }

        if let Some(pat) = &rule.name_pattern {
            if let Some(re) = JsRegex::compile(pat) {
                if !re.is_match(&canon) {
                    return Err(format!(
                        "Icon `<{tag}>` inside `<{}>` does not match `{pat}`.",
                        host.tag
                    ));
                }
            }
        }

        for (prop_name, allowed_vals) in &rule.props {
            if prop_name == "strokeWidth" || prop_name == "stroke-width" {
                let effective = self.effective_icon_stroke(el, host, via_prop);
                match effective {
                    StrokeValue::Dynamic => continue,
                    StrokeValue::Static(actual) => {
                        let ok = allowed_vals.iter().any(|v| {
                            normalize_stroke_num(v).as_deref() == Some(actual.as_str())
                                || v == &actual
                        });
                        if !ok {
                            return Err(format!(
                                "Icon `<{tag}>` inside `<{}>` must have `strokeWidth` of {} (got `{actual}`).",
                                host.tag,
                                allowed_vals.join(" or ")
                            ));
                        }
                    }
                    StrokeValue::Missing => {
                        return Err(format!(
                            "Icon `<{tag}>` inside `<{}>` must specify `strokeWidth={}`.",
                            host.tag,
                            allowed_vals.join("|")
                        ));
                    }
                }
                continue;
            }

            // General prop check (only applies to JSX element icons, not bare component references)
            let Some(el) = el else {
                continue;
            };
            if attr_overridden_by_spread(&el.opening_element, prop_name) {
                continue;
            }
            match attribute(&el.opening_element, prop_name) {
                None => {
                    if let Some(def) = self.default_props.get(prop_name) {
                        if allowed_vals.iter().any(|v| v == def) {
                            continue;
                        }
                    }
                    return Err(format!(
                        "Icon `<{tag}>` inside `<{}>` requires `{prop_name}={}`.",
                        host.tag,
                        allowed_vals.join("|")
                    ));
                }
                Some(attr) => {
                    let is_nullish = matches!(
                        &attr.value,
                        Some(JSXAttributeValue::ExpressionContainer(c))
                            if c.expression.as_expression().is_some_and(|e| match unwrap_parens(e) {
                                Expression::NullLiteral(_) => true,
                                Expression::Identifier(id) => id.name.as_str() == "undefined",
                                _ => false,
                            })
                    );
                    if is_nullish {
                        return Err(format!(
                            "Icon `<{tag}>` inside `<{}>` requires `{prop_name}={}`.",
                            host.tag,
                            allowed_vals.join("|")
                        ));
                    }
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
                            return Err(format!(
                                "Icon `<{tag}>` inside `<{}>` must use `{prop_name}={}` (got `{actual}`).",
                                host.tag,
                                allowed_vals.join("|")
                            ));
                        }
                    }
                }
            }
        }

        Ok(())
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

    fn check_icon_against_host(
        &mut self,
        el: Option<&JSXElement<'a>>,
        span: oxc_span::Span,
        tag: &str,
        host: &ActiveHost,
        via_prop: Option<&str>,
    ) {
        let mut first_err: Option<String> = None;
        for line in &host.lines {
            match self.line_accepts_icon(line, el, tag, host, via_prop) {
                Ok(()) => return,
                Err(msg) => {
                    if first_err.is_none() {
                        first_err = Some(msg);
                    }
                }
            }
        }
        if let Some(msg) = first_err {
            self.report(span, msg);
        }
    }

    fn check_prop_icon_refs(
        &mut self,
        expr: &Expression<'a>,
        prop_name: &str,
        host: &ActiveHost,
    ) {
        match unwrap_parens(expr) {
            Expression::Identifier(id) => {
                let name = id.name.as_str();
                if self.is_icon_name(name, &host.lines, false) {
                    self.check_icon_against_host(None, id.span, name, host, Some(prop_name));
                }
            }
            Expression::StaticMemberExpression(m) => {
                if let Expression::Identifier(obj) = unwrap_parens(&m.object) {
                    let full = format!("{}.{}", obj.name.as_str(), m.property.name.as_str());
                    if self.is_icon_name(&full, &host.lines, false) {
                        self.check_icon_against_host(None, m.span, &full, host, Some(prop_name));
                    }
                }
            }
            Expression::ConditionalExpression(c) => {
                self.check_prop_icon_refs(&c.consequent, prop_name, host);
                self.check_prop_icon_refs(&c.alternate, prop_name, host);
            }
            Expression::LogicalExpression(l) => {
                self.check_prop_icon_refs(&l.right, prop_name, host);
            }
            _ => {}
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
        if let Some(sv) = extract_host_stroke_from_class_str(&lit.value) {
            found = Some(sv);
        }
    }
    found
}

impl<'a, 'b, 'c> Visit<'a> for Visitor<'a, 'b, 'c> {
    fn visit_function(&mut self, func: &Function<'a>, flags: oxc_semantic::ScopeFlags) {
        if let (Some(id), Some(parent_locals)) = (&func.id, self.fn_locals_stack.last_mut()) {
            parent_locals.insert(id.name.to_string());
        }
        let mut locals = HashSet::new();
        for p in &func.params.items {
            collect_binding_names(&p.pattern.kind, &mut locals);
        }
        self.fn_locals_stack.push(locals);
        walk::walk_function(self, func, flags);
        self.fn_locals_stack.pop();
    }

    fn visit_arrow_function_expression(&mut self, arrow: &ArrowFunctionExpression<'a>) {
        let mut locals = HashSet::new();
        for p in &arrow.params.items {
            collect_binding_names(&p.pattern.kind, &mut locals);
        }
        self.fn_locals_stack.push(locals);
        walk::walk_arrow_function_expression(self, arrow);
        self.fn_locals_stack.pop();
    }

    fn visit_variable_declarator(&mut self, decl: &VariableDeclarator<'a>) {
        if let Some(top) = self.fn_locals_stack.last_mut() {
            collect_binding_names(&decl.id.kind, top);
        }
        walk::walk_variable_declarator(self, decl);
    }

    fn visit_jsx_element(&mut self, el: &JSXElement<'a>) {
        let tag = jsx_name(&el.opening_element.name);

        let own_host_spec = if tag.starts_with(|c: char| c.is_ascii_uppercase()) {
            self.host_spec(&tag)
        } else {
            None
        };

        let has_jsx_children = el.children.iter().any(|c| match c {
            oxc_ast::ast::JSXChild::Text(t) => !t.value.trim().is_empty(),
            _ => true,
        });

        if own_host_spec.is_none() {
            if let Some(active_host) = self.host_stack.last().cloned() {
                if self.is_icon_name(&tag, &active_host.lines, has_jsx_children) {
                    self.check_icon_against_host(
                        Some(el),
                        el.opening_element.span(),
                        &tag,
                        &active_host,
                        None,
                    );
                    return;
                }
            }
        }

        let pushed_host = if let Some((lines, decl_stroke)) = own_host_spec {
            let active_lines = select_active_lines(&lines, &el.opening_element);
            if !active_lines.is_empty() {
                let inline = host_inline_stroke(&el.opening_element, self.ctx);
                let decl_resolved = decl_stroke
                    .as_ref()
                    .and_then(|ds| resolve_host_decl_stroke(ds, &el.opening_element));
                let prop_strokes = decl_stroke
                    .map(|ds| ds.prop_strokes)
                    .unwrap_or_default();
                let hs = inline.or(decl_resolved);
                let host = ActiveHost {
                    tag: tag.clone(),
                    lines: active_lines.into_iter().cloned().collect(),
                    host_stroke: hs,
                    prop_strokes,
                };
                self.host_stack.push(host.clone());
                Some(host)
            } else {
                None
            }
        } else {
            None
        };

        // Walk attributes (checking component-ref icon props AND descending into JSX prop slots!)
        for attr in &el.opening_element.attributes {
            if let JSXAttributeItem::Attribute(a) = attr {
                if let JSXAttributeName::Identifier(id) = &a.name {
                    let prop_name = id.name.as_str();
                    if let Some(ref host) = pushed_host {
                        if !self.ctx.styling.class_attributes.iter().any(|c| c == prop_name)
                            && !self.ctx.styling.style_attributes.iter().any(|s| s == prop_name)
                        {
                            if let Some(JSXAttributeValue::ExpressionContainer(c)) = &a.value {
                                if let Some(expr) = c.expression.as_expression() {
                                    self.check_prop_icon_refs(expr, prop_name, host);
                                }
                            }
                        }
                    }
                    self.visit_jsx_attribute(a);
                }
            }
        }
        for child in &el.children {
            self.visit_jsx_child(child);
        }

        if pushed_host.is_some() {
            self.host_stack.pop();
        }
    }
}
