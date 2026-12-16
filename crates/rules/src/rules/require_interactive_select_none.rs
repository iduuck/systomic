use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use oxc_ast::ast::{
    Expression, JSXElementName, JSXOpeningElement, ObjectExpression, ObjectPropertyKind,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use regex::Regex;
use serde::Deserialize;

use crate::classes::{
    LocalConsts, collect_from_jsx_attribute_checked, parse_class, split_classes,
};
use crate::diagnostic::{Diagnostic, TextEdit};
use crate::helpers::jsx::{
    append_class_fix, attribute, class_attribute_of, file_matches_ignore, is_interactive_name,
    is_interactive_role, kebab_name, may_carry_classes, string_attribute,
};
use crate::helpers::styles::{StyleResolver, property_key};
use crate::{CssRuleContext, JsRuleContext};

pub const RULE_NAME: &str = "require-interactive-select-none";

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    ignore: Option<Vec<String>>,
    attributes: Option<Vec<String>>,
    callees: Option<Vec<String>>,
    style_attributes: Option<Vec<String>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClickKind {
    Control,
    Handler,
}

fn clickable_kind(elem: &JSXOpeningElement<'_>) -> Option<ClickKind> {
    let JSXElementName::Identifier(id) = &elem.name else {
        return None;
    };
    let tag = id.name.as_str();
    if !tag.starts_with(|c: char| c.is_ascii_lowercase()) {
        return None;
    }
    if string_attribute(elem, "aria-hidden") == Some("true") {
        return None;
    }
    if matches!(tag, "input" | "select" | "textarea" | "option") {
        return None;
    }
    if let Some(role) = string_attribute(elem, "role") {
        if is_interactive_role(role) {
            return if matches!(role, "link" | "scrollbar" | "spinbutton") {
                None
            } else {
                Some(ClickKind::Control)
            };
        }
    }
    if tag == "a" {
        return if attribute(elem, "href").is_none() && attribute(elem, "onClick").is_some() {
            Some(ClickKind::Control)
        } else {
            None
        };
    }
    if matches!(tag, "button" | "summary") {
        return Some(ClickKind::Control);
    }
    if attribute(elem, "onClick").is_some() {
        Some(ClickKind::Handler)
    } else {
        None
    }
}

fn is_select_utility(utility: &str) -> bool {
    matches!(
        utility,
        "select-none" | "select-text" | "select-all" | "select-auto"
    )
}

fn is_user_select_prop(key: &str) -> bool {
    matches!(
        key,
        "userSelect" | "WebkitUserSelect" | "webkitUserSelect" | "user-select" | "-webkit-user-select"
    )
}

fn object_sets_user_select(obj: &ObjectExpression<'_>) -> bool {
    for prop in &obj.properties {
        let ObjectPropertyKind::ObjectProperty(p) = prop else {
            continue;
        };
        let Some(key) = property_key(p) else { continue };
        if is_user_select_prop(&key) {
            return true;
        }
        if (key.starts_with(':') || key.starts_with('@'))
            && matches!(&p.value, Expression::ObjectExpression(nested) if object_sets_user_select(nested))
        {
            return true;
        }
    }
    false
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

    let styles = ctx.styles();
    let consts = ctx.consts();
    let program = ctx.program;

    let mut visitor = JsVisitor {
        ctx,
        class_attributes,
        class_helpers,
        style_attributes,
        styles,
        consts,
    };
    visitor.visit_program(program);
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    class_attributes: &'c [String],
    class_helpers: &'c [String],
    style_attributes: &'c [String],
    styles: &'a StyleResolver<'a, 'a>,
    consts: &'a LocalConsts<'a, 'a>,
}

impl<'a, 'b, 'c> Visit<'a> for JsVisitor<'a, 'b, 'c> {
    fn visit_jsx_opening_element(&mut self, elem: &JSXOpeningElement<'a>) {
        if let Some(kind) = clickable_kind(elem) {
            let JSXElementName::Identifier(id) = &elem.name else {
                walk::walk_jsx_opening_element(self, elem);
                return;
            };
            let name = id.name.as_str();
            let class_attr = class_attribute_of(elem, self.class_attributes);
            let mut literals = Vec::new();
            let has_unresolved = if let Some(attr) = class_attr {
                collect_from_jsx_attribute_checked(
                    self.ctx.source,
                    attr,
                    self.class_helpers,
                    Some(self.consts),
                    &mut literals,
                )
            } else {
                false
            };

            let has_select_class = literals
                .iter()
                .any(|lit| split_classes(&lit.value).iter().any(|t| is_select_utility(t.utility)));
            let has_style = self
                .styles
                .objects_of_element(elem, self.style_attributes)
                .iter()
                .any(|obj| object_sets_user_select(obj));

            if !has_select_class
                && !has_unresolved
                && !has_style
                && !may_carry_classes(elem, class_attr, self.styles)
            {
                let span = elem.name.span();
                let start = span.start as usize;
                let end = span.end as usize;
                let lc = self.ctx.line_col(start);
                let fix = if kind == ClickKind::Control {
                    append_class_fix(elem, class_attr, self.class_attributes, "select-none")
                } else {
                    None
                };
                self.ctx.diagnostics.push(Diagnostic {
                    rule: RULE_NAME.to_string(),
                    severity: self.ctx.severity,
                    message: format!(
                        "`<{name}>` is clickable but has no `select-none`. A double click or a drag across it selects its label."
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
        walk::walk_jsx_opening_element(self, elem);
    }
}

fn select_none_control(compound: &str) -> Option<String> {
    static CLASS_RE: OnceLock<Regex> = OnceLock::new();
    for caps in CLASS_RE
        .get_or_init(|| Regex::new(r"\.([\w-]+)").unwrap())
        .captures_iter(compound)
    {
        let name = &caps[1];
        let kebab = kebab_name(name);
        let without_link = kebab
            .split('-')
            .map(|part| if part == "link" { "x" } else { part })
            .collect::<Vec<_>>()
            .join("-");
        if is_interactive_name(&without_link) {
            let base = name.split("--").next().unwrap_or(name);
            return Some(format!(".{base}"));
        }
    }
    None
}

pub fn check_css(ctx: &mut CssRuleContext<'_, '_>) {
    static PSEUDO_RE: OnceLock<Regex> = OnceLock::new();
    static ATTR_RE: OnceLock<Regex> = OnceLock::new();

    let raw: RawOptions = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        RawOptions::default()
    };
    if file_matches_ignore(ctx.rel_path, raw.ignore.as_deref()) {
        return;
    }

    let pseudo_re = PSEUDO_RE.get_or_init(|| Regex::new(r"::?[\w-]+(?:\([^)]*\))?").unwrap());
    let attr_re = ATTR_RE.get_or_init(|| Regex::new(r"\[[^\]]*\]").unwrap());
    let rules = ctx.css_rules;

    // base -> (best_rule_idx, best_rank, has_user_select)
    let mut controls: HashMap<String, (Option<usize>, i32, bool)> = HashMap::new();
    let mut mixed_rules: HashSet<usize> = HashSet::new();
    let mut rule_controls: HashMap<usize, Vec<String>> = HashMap::new();

    for (idx, rule) in rules.iter().enumerate() {
        let declared = rule.decls.iter().any(|d| {
            d.prop.eq_ignore_ascii_case("user-select")
                || d.prop.eq_ignore_ascii_case("-webkit-user-select")
        });
        let applied = rule.applies.iter().any(|a| {
            a.params
                .split_whitespace()
                .any(|t| is_select_utility(parse_class(t, 0).utility))
        });

        for raw_sel in rule.resolved_selector.split(',') {
            let trimmed = raw_sel.trim();
            let compound = trimmed
                .split(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '+' | '~'))
                .rfind(|s| !s.is_empty())
                .unwrap_or("");
            let no_pseudo = pseudo_re.replace_all(compound, "");
            let cleaned = attr_re.replace_all(&no_pseudo, "");
            let Some(base) = select_none_control(&cleaned) else {
                mixed_rules.insert(idx);
                continue;
            };
            rule_controls.entry(idx).or_default().push(base.clone());
            let rank = if rule.conditional { 0 } else { 2 } + if trimmed == compound { 1 } else { 0 };
            let entry = controls.entry(base.clone()).or_insert((None, -1, false));
            if base == compound && rank > entry.1 {
                entry.0 = Some(idx);
                entry.1 = rank;
            }
            entry.2 |= declared || applied;
        }
    }

    let mut missing_by_rule: HashMap<usize, Vec<String>> = HashMap::new();
    for (selector, (best_idx, _, has_us)) in &controls {
        if *has_us {
            continue;
        }
        if let Some(idx) = best_idx {
            missing_by_rule.entry(*idx).or_default().push(selector.clone());
        }
    }

    let mut sorted: Vec<_> = missing_by_rule.into_iter().collect();
    sorted.sort_by_key(|(idx, _)| *idx);

    for (idx, mut selectors) in sorted {
        selectors.sort();
        let rule = &rules[idx];
        let others = mixed_rules.contains(&idx)
            || rule_controls
                .get(&idx)
                .is_some_and(|list| list.iter().any(|b| controls.get(b).is_some_and(|e| e.2)));
        let rule_slice = ctx
            .host_source
            .get(rule.rule_start..rule.rule_end)
            .unwrap_or("");
        let is_single_line = !rule_slice.contains('\n');
        let fix = if others {
            None
        } else if is_single_line {
            let mut insert_at = rule.block_close_offset;
            while insert_at > rule.rule_start
                && ctx.host_source.as_bytes().get(insert_at - 1) == Some(&b' ')
            {
                insert_at -= 1;
            }
            Some(TextEdit {
                start: insert_at,
                end: insert_at,
                replacement: " -webkit-user-select: none; user-select: none;".to_string(),
            })
        } else {
            Some(TextEdit {
                start: rule.block_close_offset,
                end: rule.block_close_offset,
                replacement: "  -webkit-user-select: none;\n  user-select: none;\n".to_string(),
            })
        };
        let lc = ctx.line_col(rule.rule_start);
        ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: ctx.severity,
            message: format!(
                "`{}` styles a clickable element but sets no `user-select`. A double click or a drag across it selects its label: add `-webkit-user-select: none; user-select: none` (Safari needs the prefix).",
                selectors.join(", ")
            ),
            file: ctx.file.to_path_buf(),
            start: rule.rule_start,
            end: rule.rule_end,
            line: lc.line,
            column: lc.column,
            fix,
        });
    }
}
