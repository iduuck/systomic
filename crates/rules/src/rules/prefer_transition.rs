use std::collections::HashSet;
use std::sync::OnceLock;

use oxc_ast::ast::{
    CallExpression, ConditionalExpression, Expression, JSXAttribute, JSXAttributeItem,
    JSXAttributeName, JSXOpeningElement, LogicalExpression, LogicalOperator, ObjectExpression,
    ObjectProperty, ObjectPropertyKind,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use regex::Regex;
use serde::Deserialize;

use crate::classes::{
    ClassLiteral, ClassToken, collect_from_arg, collect_from_jsx_attribute, is_class_helper_call,
    parse_class, split_classes,
};
use crate::diagnostic::Diagnostic;
use crate::helpers::css_walk::CssRuleInfo;
use crate::helpers::durations::{
    AnimationDeclaration, DeclBranches, animation_cascade, cascade_runs_once, is_looping_class,
    split_top_level,
};
use crate::helpers::jsx::file_matches_ignore;
use crate::helpers::styles::{StyleResolver, property_key, static_style_value, to_camel_case};
use crate::{CssRuleContext, JsRuleContext};

pub const RULE_NAME: &str = "prefer-transition";

const MAX_CONDITION: usize = 40;
const MAX_VALUE: usize = 80;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    ignore: Option<Vec<String>>,
    attributes: Option<Vec<String>>,
    callees: Option<Vec<String>>,
    style_attributes: Option<Vec<String>>,
}

fn anim_modifier_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^animate-(once|twice|thrice|infinite|iteration-.+|duration-.+|delay-.+|ease-.+|fill-.+|normal|reverse|alternate|alternate-reverse|play|run|paused|running|stop)$")
            .unwrap()
    })
}

fn loop_modifier_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(animate-infinite|animate-iteration-\[infinite\]|repeat-infinite)$").unwrap()
    })
}

fn state_variant_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let sv = r"[\w-]*(?:open|closed|expanded|collapsed)[\w-]*";
        Regex::new(&format!(
            r"^(?:(?:group|peer|in)-)?(?:data-\[state={sv}\]|data-\[(?:open|closed|expanded|collapsed|panel-open)\]|data-(?:open|closed|expanded|collapsed|panel-open)|aria-expanded|aria-\[expanded=(?:true|false)\])(?:/[\w-]+)?$"
        ))
        .unwrap()
    })
}

fn state_selector_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let sv = r"[\w-]*(?:open|closed|expanded|collapsed)[\w-]*";
        Regex::new(&format!(
            r#"\[\s*data-state\s*[~|^$*]?=\s*(?:"{sv}"|'{sv}'|{sv})\s*(?:[is]\s*)?\]|\[\s*(?:data-(?:open|closed|expanded|collapsed|panel-open)|aria-expanded)\s*(?:[~|^$*]?=\s*(?:"[^"]*"|'[^']*'|[^\]\s]*)\s*(?:[is]\s*)?)?\]|\.(?:is-)?(?:open|closed|expanded|collapsed)(?:[^\w-]|$)"#
        ))
        .unwrap()
    })
}

fn css_wide_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(none|initial|inherit|unset|revert(-layer)?)$").unwrap())
}

fn shorthand_kw_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)^(infinite|normal|reverse|alternate|alternate-reverse|forwards|backwards|both|running|paused|ease|ease-in|ease-out|ease-in-out|linear|step-start|step-end)$")
            .unwrap()
    })
}

fn time_or_num_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^-?[\d.]+(m?s)?$").unwrap())
}

fn ident_word_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[A-Za-z_$][\w$-]*").unwrap())
}

pub fn is_keyframe_class(utility: &str) -> bool {
    if !utility.starts_with("animate-")
        || utility == "animate-none"
        || is_looping_class(utility)
        || anim_modifier_re().is_match(utility)
    {
        return false;
    }
    if let Some(rest) = utility.strip_prefix("animate-[") {
        if let Some(inner) = rest.strip_suffix(']') {
            return split_top_level(inner, |b| b == b',').iter().any(|(item, _)| {
                let t = item.trim();
                !t.split('_').any(|part| part == "infinite")
            });
        }
    }
    true
}

pub fn is_loop_modifier(utility: &str) -> bool {
    loop_modifier_re().is_match(utility)
}

pub fn state_variant<'a>(variants: &[&'a str]) -> Option<&'a str> {
    let re = state_variant_re();
    variants.iter().copied().find(|v| re.is_match(v))
}

pub fn state_in_selector(selector: &str) -> Option<&str> {
    let m = state_selector_re().find(selector)?;
    let s = m.as_str();
    // Trim trailing non-word char captured by `(?:[^\w-]|$)` for class selectors like `.open `.
    if s.starts_with('.') {
        let trimmed = s.trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-');
        Some(trimmed)
    } else {
        Some(s)
    }
}

fn shorthand_names_keyframes(item: &str) -> bool {
    static WORD_RE: OnceLock<Regex> = OnceLock::new();
    let re = WORD_RE.get_or_init(|| Regex::new(r"[\w-]+\([^)]*\)|\S+").unwrap());
    for m in re.find_iter(item.trim()) {
        let word = m.as_str();
        if word.contains('(') {
            if word.len() >= 4 && word[..4].eq_ignore_ascii_case("var(") {
                return true;
            }
            continue;
        }
        if time_or_num_re().is_match(word) {
            continue;
        }
        if !shorthand_kw_re().is_match(word) && !css_wide_re().is_match(word) {
            return true;
        }
    }
    false
}

pub fn names_keyframes(value: &str, shorthand: bool) -> bool {
    split_top_level(value, |b| b == b',').iter().any(|(item, _)| {
        let trimmed = item.trim();
        if trimmed.is_empty() || css_wide_re().is_match(trimmed) {
            return false;
        }
        !shorthand || shorthand_names_keyframes(trimmed)
    })
}

fn is_state_word(w: &str) -> bool {
    matches!(
        w,
        "open"
            | "opened"
            | "opening"
            | "closed"
            | "closing"
            | "expanded"
            | "expanding"
            | "collapsed"
            | "collapsing"
    )
}

fn is_not_a_state_prefix(w: &str) -> bool {
    matches!(
        w,
        "default"
            | "initial"
            | "can"
            | "should"
            | "will"
            | "allow"
            | "auto"
            | "on"
            | "handle"
            | "to"
            | "set"
    )
}

pub fn is_state_condition(source: &str) -> bool {
    for m in ident_word_re().find_iter(source) {
        let name = m.as_str();
        let mut words: Vec<String> = Vec::new();
        let mut cur = String::new();
        let mut prev_lower_or_digit = false;
        for c in name.chars() {
            if c.is_ascii_alphanumeric() {
                if c.is_ascii_uppercase() && prev_lower_or_digit && !cur.is_empty() {
                    words.push(std::mem::take(&mut cur));
                }
                cur.push(c.to_ascii_lowercase());
                prev_lower_or_digit = c.is_ascii_lowercase() || c.is_ascii_digit();
            } else {
                if !cur.is_empty() {
                    words.push(std::mem::take(&mut cur));
                }
                prev_lower_or_digit = false;
            }
        }
        if !cur.is_empty() {
            words.push(cur);
        }
        if let (Some(first), Some(last)) = (words.first(), words.last()) {
            if !is_not_a_state_prefix(first) && is_state_word(last) {
                return true;
            }
        }
    }
    false
}

fn compact_text(source: &str, start: usize, end: usize, max: usize) -> String {
    let raw = source.get(start..end).unwrap_or("");
    let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > max {
        let truncated: String = collapsed.chars().take(max.saturating_sub(1)).collect();
        format!("{truncated}…")
    } else {
        collapsed
    }
}

fn state_condition_text(source: &str, start: usize, end: usize) -> Option<String> {
    let raw = source.get(start..end)?;
    if is_state_condition(raw) {
        Some(format!("`{}`", compact_text(source, start, end, MAX_CONDITION)))
    } else {
        None
    }
}

fn unwrap_parens<'e, 'a>(mut expr: &'e Expression<'a>) -> &'e Expression<'a> {
    while let Expression::ParenthesizedExpression(p) = expr {
        expr = &p.expression;
    }
    expr
}

fn collect_branches<'e, 'a>(expr: &'e Expression<'a>, out: &mut Vec<&'e Expression<'a>>) {
    match unwrap_parens(expr) {
        Expression::ConditionalExpression(c) => {
            collect_branches(&c.consequent, out);
            collect_branches(&c.alternate, out);
        }
        Expression::LogicalExpression(l) => {
            collect_branches(&l.right, out);
        }
        other => out.push(other),
    }
}

fn state_test_of(source: &str, expr: &Expression<'_>) -> Option<String> {
    match unwrap_parens(expr) {
        Expression::ConditionalExpression(c) => {
            let s = c.test.span();
            state_condition_text(source, s.start as usize, s.end as usize)
                .or_else(|| state_test_of(source, &c.consequent))
                .or_else(|| state_test_of(source, &c.alternate))
        }
        Expression::LogicalExpression(l) => {
            let left = if l.operator == LogicalOperator::Coalesce {
                None
            } else {
                let s = l.left.span();
                state_condition_text(source, s.start as usize, s.end as usize)
            };
            left.or_else(|| state_test_of(source, &l.right))
        }
        _ => None,
    }
}

fn static_values_of_expr(expr: &Expression<'_>, condition: Option<&str>) -> Option<Vec<String>> {
    let Expression::ObjectExpression(obj) = expr else {
        return static_style_value(expr).map(|v| vec![v]);
    };
    if let Some(cond) = condition {
        let mut default_val = None;
        for prop in &obj.properties {
            let ObjectPropertyKind::ObjectProperty(p) = prop else {
                continue;
            };
            let Some(k) = property_key(p) else { continue };
            if k == cond {
                return static_style_value(&p.value).map(|v| vec![v]);
            }
            if k == "default" {
                default_val = Some(&p.value);
            }
        }
        if let Some(dv) = default_val {
            return static_style_value(dv).map(|v| vec![v]);
        }
    }
    let mut values = Vec::new();
    for prop in &obj.properties {
        let ObjectPropertyKind::ObjectProperty(p) = prop else {
            continue;
        };
        let v = static_style_value(&p.value)?;
        values.push(v);
    }
    Some(values)
}

fn leaf_runs_once(
    obj: &ObjectExpression<'_>,
    target_prop: &ObjectProperty<'_>,
    leaf: &Expression<'_>,
    condition: Option<&str>,
) -> bool {
    match leaf {
        Expression::Identifier(id) if id.name.as_str() == "undefined" => return false,
        Expression::NullLiteral(_) | Expression::BooleanLiteral(_) => return false,
        _ => {}
    }
    let leaf_val = static_style_value(leaf);
    let prop_name = property_key(target_prop)
        .map(|k| to_camel_case(&k))
        .unwrap_or_default();
    if let Some(ref val) = leaf_val {
        if !names_keyframes(val, prop_name == "animation") {
            return false;
        }
    }
    let target_ptr = target_prop as *const ObjectProperty;
    let mut keys: Vec<String> = Vec::new();
    let mut vals: Vec<Option<Vec<String>>> = Vec::new();
    for sibling in &obj.properties {
        let ObjectPropertyKind::ObjectProperty(p) = sibling else {
            continue;
        };
        let Some(k) = property_key(p) else { continue };
        keys.push(to_camel_case(&k));
        if std::ptr::eq(p.as_ref(), target_ptr) {
            vals.push(leaf_val.clone().map(|v| vec![v]));
        } else {
            vals.push(static_values_of_expr(&p.value, condition));
        }
    }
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
    cascade_runs_once(&animation_cascade(&decls))
}

#[derive(Clone)]
struct LoopMod {
    variants: Vec<String>,
    span_start: usize,
    span_end: usize,
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains("animate-") && !ctx.source.contains("animation") {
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
    let style_attrs: &[String] = raw
        .style_attributes
        .as_deref()
        .unwrap_or(&styling.style_attributes);
    let styles = ctx.styles();
    let consts = ctx.consts();
    let program = ctx.program;

    let mut visitor = JsVisitor {
        ctx,
        class_attrs,
        class_helpers,
        style_attrs,
        styles,
        consts,
        style_depth: 0,
        state_key_stack: Vec::new(),
        cond_stack: Vec::new(),
        reported: HashSet::new(),
    };
    visitor.visit_program(program);
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    class_attrs: &'c [String],
    class_helpers: &'c [String],
    style_attrs: &'c [String],
    styles: &'a StyleResolver<'a, 'a>,
    consts: &'a crate::classes::LocalConsts<'a, 'a>,
    style_depth: usize,
    state_key_stack: Vec<String>,
    /// Stack of enclosing state conditions (e.g. `open ? ... : ...`, `open && ...`) active in the current expression.
    cond_stack: Vec<String>,
    reported: HashSet<(usize, String)>,
}

impl<'a, 'b, 'c> JsVisitor<'a, 'b, 'c> {
    fn report(&mut self, found: &str, trigger: &str, start: usize, end: usize) {
        if !self.reported.insert((start, found.to_string())) {
            return;
        }
        let lc = self.ctx.line_col(start);
        self.ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: self.ctx.severity,
            message: format!(
                "`{found}` runs keyframes when {trigger} changes. Keyframes always start from their first frame, so changing it mid-animation (closing a drawer while it opens) makes the element jump. Consider a transition: it starts from where the element is."
            ),
            file: self.ctx.file.to_path_buf(),
            start,
            end,
            line: lc.line,
            column: lc.column,
            fix: None,
        });
    }

    fn check_class_expr(
        &mut self,
        expr: &Expression<'a>,
        active_cond: Option<&str>,
        loop_mods: &[LoopMod],
        depth: u8,
    ) {
        if depth > 6 {
            return;
        }
        match expr {
            Expression::StringLiteral(lit) => {
                let cl = crate::classes::literal_from_string(self.ctx.source, lit);
                self.check_literal(&cl, active_cond, loop_mods, None);
            }
            Expression::TemplateLiteral(tpl) => {
                for q in &tpl.quasis {
                    let cl = crate::classes::literal_from_template(self.ctx.source, q);
                    self.check_literal(&cl, active_cond, loop_mods, None);
                }
                for e in &tpl.expressions {
                    self.check_class_expr(e, active_cond, loop_mods, depth + 1);
                }
            }
            Expression::ConditionalExpression(c) => {
                let ts = c.test.span();
                let next_cond = state_condition_text(self.ctx.source, ts.start as usize, ts.end as usize);
                let eff = next_cond.as_deref().or(active_cond);
                // Filter out loop modifiers in the opposite branch.
                let cons_span = c.consequent.span();
                let alt_span = c.alternate.span();
                let cons_mods: Vec<LoopMod> = loop_mods
                    .iter()
                    .filter(|m| {
                        !(m.span_start >= alt_span.start as usize
                            && m.span_end <= alt_span.end as usize)
                    })
                    .cloned()
                    .collect();
                let alt_mods: Vec<LoopMod> = loop_mods
                    .iter()
                    .filter(|m| {
                        !(m.span_start >= cons_span.start as usize
                            && m.span_end <= cons_span.end as usize)
                    })
                    .cloned()
                    .collect();
                self.check_class_expr(&c.consequent, eff, &cons_mods, depth + 1);
                self.check_class_expr(&c.alternate, eff, &alt_mods, depth + 1);
            }
            Expression::LogicalExpression(l) => {
                let next_cond = if l.operator == LogicalOperator::Coalesce {
                    None
                } else {
                    let ls = l.left.span();
                    state_condition_text(self.ctx.source, ls.start as usize, ls.end as usize)
                };
                self.check_class_expr(&l.left, active_cond, loop_mods, depth + 1);
                self.check_class_expr(
                    &l.right,
                    next_cond.as_deref().or(active_cond),
                    loop_mods,
                    depth + 1,
                );
            }
            Expression::ArrayExpression(arr) => {
                for el in &arr.elements {
                    if let Some(inner) = el.as_expression() {
                        self.check_class_expr(inner, active_cond, loop_mods, depth + 1);
                    }
                }
            }
            Expression::ObjectExpression(obj) => {
                for prop in &obj.properties {
                    if let ObjectPropertyKind::ObjectProperty(p) = prop {
                        if let oxc_ast::ast::PropertyKey::StringLiteral(key_lit) = &p.key {
                            let vs = p.value.span();
                            let next_cond = state_condition_text(
                                self.ctx.source,
                                vs.start as usize,
                                vs.end as usize,
                            );
                            let cl = crate::classes::literal_from_string(self.ctx.source, key_lit);
                            self.check_literal(
                                &cl,
                                next_cond.as_deref().or(active_cond),
                                loop_mods,
                                None,
                            );
                        }
                    }
                }
            }
            Expression::CallExpression(call) if is_class_helper_call(call, self.class_helpers) => {
                for arg in &call.arguments {
                    if let Some(inner) = arg.as_expression() {
                        self.check_class_expr(inner, active_cond, loop_mods, depth + 1);
                    }
                }
            }
            Expression::Identifier(id) => {
                if let Some(target) = self.consts.get(id.name.as_str()) {
                    let via = (id.span.start as usize, id.span.end as usize);
                    let mut lits = Vec::new();
                    let mut seen = HashSet::new();
                    crate::classes::collect_from_expr(
                        self.ctx.source,
                        target,
                        self.class_helpers,
                        Some(self.consts),
                        depth + 1,
                        &mut seen,
                        &mut lits,
                    );
                    for cl in &lits {
                        self.check_literal(cl, active_cond, loop_mods, Some(via));
                    }
                }
            }
            Expression::ParenthesizedExpression(p) => {
                self.check_class_expr(&p.expression, active_cond, loop_mods, depth);
            }
            Expression::TSAsExpression(a) => {
                self.check_class_expr(&a.expression, active_cond, loop_mods, depth);
            }
            Expression::TSSatisfiesExpression(s) => {
                self.check_class_expr(&s.expression, active_cond, loop_mods, depth);
            }
            Expression::TSNonNullExpression(n) => {
                self.check_class_expr(&n.expression, active_cond, loop_mods, depth);
            }
            _ => {}
        }
    }

    fn check_literal(
        &mut self,
        literal: &ClassLiteral<'a>,
        active_cond: Option<&str>,
        loop_mods: &[LoopMod],
        via: Option<(usize, usize)>,
    ) {
        if !literal.value.contains("animate-") {
            return;
        }
        for token in split_classes(&literal.value) {
            if !is_keyframe_class(token.utility) {
                continue;
            }
            let loops = loop_mods.iter().any(|m| {
                m.variants.is_empty()
                    || (m.variants.len() == token.variants.len()
                        && m.variants
                            .iter()
                            .zip(token.variants.iter())
                            .all(|(a, b)| a == b))
            });
            if loops {
                continue;
            }
            let sv = state_variant(&token.variants);
            let trigger = if let Some(v) = sv {
                format!("`{v}`")
            } else if let Some(c) = active_cond {
                c.to_string()
            } else {
                continue;
            };
            let (start, end) = if sv.is_none() {
                via.unwrap_or_else(|| literal.token_span(&token))
            } else {
                literal.token_span(&token)
            };
            self.report(token.raw, &trigger, start, end);
        }
    }

    fn collect_loop_mods_from_lits(lits: &[ClassLiteral<'_>]) -> Vec<LoopMod> {
        let mut out = Vec::new();
        for lit in lits {
            for token in split_classes(&lit.value) {
                if is_loop_modifier(token.utility) {
                    out.push(LoopMod {
                        variants: token.variants.iter().map(|s| (*s).to_string()).collect(),
                        span_start: lit.span_start,
                        span_end: lit.span_end,
                    });
                }
            }
        }
        out
    }

    fn check_style_object_animations(&mut self, obj: &ObjectExpression<'a>) {
        let props: Vec<&ObjectProperty<'a>> = obj
            .properties
            .iter()
            .filter_map(|p| match p {
                ObjectPropertyKind::ObjectProperty(prop) => Some(prop.as_ref()),
                _ => None,
            })
            .collect();

        for (idx, prop) in props.iter().enumerate() {
            let Some(raw_key) = property_key(prop) else {
                continue;
            };
            let name = to_camel_case(&raw_key);
            if name != "animation" && name != "animationName" {
                continue;
            }
            // Skip if overridden by a later `animation` / `animationName` in the same object.
            let is_overridden = props[idx + 1..].iter().any(|sib| {
                property_key(sib)
                    .map(|k| to_camel_case(&k))
                    .is_some_and(|n| n == "animation" || n == "animationName")
            });
            if is_overridden {
                continue;
            }

            let val = &prop.value;
            match val {
                Expression::ObjectExpression(cond_obj) => {
                    let around = self.state_key_stack.last().cloned();
                    for entry in &cond_obj.properties {
                        let ObjectPropertyKind::ObjectProperty(ep) = entry else {
                            continue;
                        };
                        let key = property_key(ep).unwrap_or_default();
                        let trigger = state_in_selector(&key)
                            .map(|s| format!("`{s}`"))
                            .or_else(|| around.clone());
                        let Some(trigger) = trigger else { continue };
                        if !leaf_runs_once(obj, prop, &ep.value, Some(&key)) {
                            continue;
                        }
                        let span = ep.value.span();
                        let start = span.start as usize;
                        let end = span.end as usize;
                        let found =
                            format!("{name}: {}", compact_text(self.ctx.source, start, end, MAX_VALUE));
                        self.report(&found, &trigger, start, end);
                    }
                }
                Expression::ConditionalExpression(_) | Expression::LogicalExpression(_) => {
                    let mut leaves = Vec::new();
                    collect_branches(val, &mut leaves);
                    if !leaves.iter().any(|leaf| leaf_runs_once(obj, prop, leaf, None)) {
                        continue;
                    }
                    let trigger = state_test_of(self.ctx.source, val)
                        .or_else(|| self.cond_stack.last().cloned());
                    if let Some(trigger) = trigger {
                        let span = val.span();
                        let start = span.start as usize;
                        let end = span.end as usize;
                        let found =
                            format!("{name}: {}", compact_text(self.ctx.source, start, end, MAX_VALUE));
                        self.report(&found, &trigger, start, end);
                    }
                }
                _ => {
                    if !leaf_runs_once(obj, prop, val, None) {
                        continue;
                    }
                    let trigger = self
                        .state_key_stack
                        .last()
                        .cloned()
                        .or_else(|| self.cond_stack.last().cloned());
                    if let Some(trigger) = trigger {
                        let span = val.span();
                        let start = span.start as usize;
                        let end = span.end as usize;
                        let found =
                            format!("{name}: {}", compact_text(self.ctx.source, start, end, MAX_VALUE));
                        self.report(&found, &trigger, start, end);
                    }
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
            let attr_name = id.name.as_str();
            if self.class_attrs.iter().any(|a| a == attr_name) {
                let mut lits = Vec::new();
                collect_from_jsx_attribute(
                    self.ctx.source,
                    attr,
                    self.class_helpers,
                    Some(self.consts),
                    &mut lits,
                );
                let loop_mods = Self::collect_loop_mods_from_lits(&lits);
                match &attr.value {
                    Some(oxc_ast::ast::JSXAttributeValue::StringLiteral(lit)) => {
                        let cl = crate::classes::literal_from_string(self.ctx.source, lit);
                        self.check_literal(&cl, None, &loop_mods, None);
                    }
                    Some(oxc_ast::ast::JSXAttributeValue::ExpressionContainer(c)) => {
                        if let Some(expr) = c.expression.as_expression() {
                            self.check_class_expr(expr, None, &loop_mods, 0);
                        }
                    }
                    _ => {}
                }
            }
        }
        walk::walk_jsx_opening_element(self, elem);
    }

    fn visit_jsx_attribute(&mut self, attr: &JSXAttribute<'a>) {
        let is_style = matches!(&attr.name, JSXAttributeName::Identifier(id) if self.style_attrs.iter().any(|a| a == id.name.as_str()));
        if is_style {
            self.style_depth += 1;
            walk::walk_jsx_attribute(self, attr);
            self.style_depth -= 1;
        } else {
            walk::walk_jsx_attribute(self, attr);
        }
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if self.styles.imports.is_create(call) || self.styles.imports.is_props(call) {
            self.style_depth += 1;
            walk::walk_call_expression(self, call);
            self.style_depth -= 1;
            return;
        }
        if is_class_helper_call(call, self.class_helpers) {
            let mut lits = Vec::new();
            let mut seen = HashSet::new();
            for arg in &call.arguments {
                collect_from_arg(
                    self.ctx.source,
                    arg,
                    self.class_helpers,
                    Some(self.consts),
                    0,
                    &mut seen,
                    &mut lits,
                );
            }
            let loop_mods = Self::collect_loop_mods_from_lits(&lits);
            let active = self.cond_stack.last().cloned();
            for arg in &call.arguments {
                if let Some(expr) = arg.as_expression() {
                    self.check_class_expr(expr, active.as_deref(), &loop_mods, 0);
                }
            }
        }
        walk::walk_call_expression(self, call);
    }

    fn visit_conditional_expression(&mut self, expr: &ConditionalExpression<'a>) {
        self.visit_expression(&expr.test);
        let ts = expr.test.span();
        let cond = state_condition_text(self.ctx.source, ts.start as usize, ts.end as usize);
        if let Some(c) = cond {
            self.cond_stack.push(c);
            self.visit_expression(&expr.consequent);
            self.visit_expression(&expr.alternate);
            self.cond_stack.pop();
        } else {
            self.visit_expression(&expr.consequent);
            self.visit_expression(&expr.alternate);
        }
    }

    fn visit_logical_expression(&mut self, expr: &LogicalExpression<'a>) {
        self.visit_expression(&expr.left);
        let cond = if expr.operator == LogicalOperator::Coalesce {
            None
        } else {
            let ls = expr.left.span();
            state_condition_text(self.ctx.source, ls.start as usize, ls.end as usize)
        };
        if let Some(c) = cond {
            self.cond_stack.push(c);
            self.visit_expression(&expr.right);
            self.cond_stack.pop();
        } else {
            self.visit_expression(&expr.right);
        }
    }

    fn visit_object_property(&mut self, prop: &ObjectProperty<'a>) {
        let state_key = if self.style_depth > 0 {
            property_key(prop).and_then(|k| state_in_selector(&k).map(|s| format!("`{s}`")))
        } else {
            None
        };
        if let Some(sk) = state_key {
            self.state_key_stack.push(sk);
            walk::walk_object_property(self, prop);
            self.state_key_stack.pop();
        } else {
            walk::walk_object_property(self, prop);
        }
    }

    fn visit_object_expression(&mut self, obj: &ObjectExpression<'a>) {
        if self.style_depth > 0 {
            self.check_style_object_animations(obj);
        }
        walk::walk_object_expression(self, obj);
    }
}

enum WinningSetter<'a> {
    Decl(usize),
    Apply(usize, &'a str),
}

fn winning_setter<'a>(rule: &CssRuleInfo<'a>) -> Option<WinningSetter<'a>> {
    let mut best_imp: Option<(usize, WinningSetter<'a>)> = None;
    let mut best_norm: Option<(usize, WinningSetter<'a>)> = None;

    for (idx, d) in rule.decls.iter().enumerate() {
        if d.prop.eq_ignore_ascii_case("animation") || d.prop.eq_ignore_ascii_case("animation-name") {
            let slot = if d.important { &mut best_imp } else { &mut best_norm };
            if slot.as_ref().is_none_or(|(pos, _)| d.stmt_index >= *pos) {
                *slot = Some((d.stmt_index, WinningSetter::Decl(idx)));
            }
        }
    }
    for (idx, a) in rule.applies.iter().enumerate() {
        let apply_imp = a.params.contains("!important");
        let last_anim = a
            .params
            .split_whitespace()
            .map(|r| parse_class(r, 0))
            .filter(|t| {
                t.variants.is_empty()
                    && (is_keyframe_class(t.utility) || t.utility == "animate-none")
            })
            .next_back();
        if let Some(tok) = last_anim {
            let imp = apply_imp || tok.important;
            let slot = if imp { &mut best_imp } else { &mut best_norm };
            if slot.as_ref().is_none_or(|(pos, _)| a.stmt_index >= *pos) {
                *slot = Some((a.stmt_index, WinningSetter::Apply(idx, tok.raw)));
            }
        }
    }

    best_imp.or(best_norm).map(|(_, w)| w)
}

pub fn check_css(ctx: &mut CssRuleContext<'_, '_>) {
    if !ctx.block_source.contains("animation") && !ctx.block_source.contains("animate-") {
        return;
    }

    for rule in ctx.css_rules {
        let selector_state = state_in_selector(&rule.resolved_selector);
        let winner = winning_setter(rule);

        // Compute rule-wide animation cascade once if needed.
        let rule_decls_cascade = || {
            let decls: Vec<AnimationDeclaration<'_>> = rule
                .decls
                .iter()
                .map(|d| AnimationDeclaration {
                    property: d.prop,
                    value: DeclBranches::Single(d.value),
                    important: d.important,
                })
                .collect();
            animation_cascade(&decls)
        };

        if let Some(WinningSetter::Decl(win_idx)) = &winner {
            let decl = &rule.decls[*win_idx];
            let is_shorthand = decl.prop.eq_ignore_ascii_case("animation");
            if let Some(trigger) = selector_state {
                if names_keyframes(decl.value, is_shorthand)
                    && cascade_runs_once(&rule_decls_cascade())
                {
                    let lc = ctx.line_col(decl.decl_start);
                    ctx.diagnostics.push(Diagnostic {
                        rule: RULE_NAME.to_string(),
                        severity: ctx.severity,
                        message: format!(
                            "`{}: {}` runs keyframes when `{trigger}` changes. Keyframes always start from their first frame, so changing it mid-animation (closing a drawer while it opens) makes the element jump. Consider a transition: it starts from where the element is.",
                            decl.prop, decl.value
                        ),
                        file: ctx.file.to_path_buf(),
                        start: decl.decl_start,
                        end: decl.decl_end,
                        line: lc.line,
                        column: lc.column,
                        fix: None,
                    });
                }
            }
        }

        for (apply_idx, apply) in rule.applies.iter().enumerate() {
            if !apply.params.contains("animate-") {
                continue;
            }
            let tokens = split_classes(apply.params);
            let modifiers: Vec<&ClassToken<'_>> = tokens
                .iter()
                .filter(|t| is_loop_modifier(t.utility))
                .collect();
            let after_decls: Vec<AnimationDeclaration<'_>> = rule
                .decls
                .iter()
                .filter(|d| d.stmt_index > apply.stmt_index)
                .map(|d| AnimationDeclaration {
                    property: d.prop,
                    value: DeclBranches::Single(d.value),
                    important: d.important,
                })
                .collect();
            let loops_after = !cascade_runs_once(&animation_cascade(&after_decls));

            for token in &tokens {
                if !is_keyframe_class(token.utility) {
                    continue;
                }
                let sv = state_variant(&token.variants);
                let has_mod = modifiers
                    .iter()
                    .any(|m| m.variants.is_empty() || m.variants == token.variants);
                let trigger = if let Some(v) = sv {
                    if has_mod {
                        continue;
                    }
                    v
                } else {
                    let wins = matches!(
                        &winner,
                        Some(WinningSetter::Apply(idx, raw)) if *idx == apply_idx && *raw == token.raw
                    );
                    let Some(st) = selector_state else {
                        continue;
                    };
                    if !wins || loops_after || has_mod {
                        continue;
                    }
                    st
                };
                let start = apply.params_start + token.offset;
                let end = start + token.raw.len();
                let lc = ctx.line_col(start);
                ctx.diagnostics.push(Diagnostic {
                    rule: RULE_NAME.to_string(),
                    severity: ctx.severity,
                    message: format!(
                        "`@apply {}` runs keyframes when `{trigger}` changes. Keyframes always start from their first frame, so changing it mid-animation (closing a drawer while it opens) makes the element jump. Consider a transition: it starts from where the element is.",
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
