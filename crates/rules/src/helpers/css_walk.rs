use std::collections::HashMap;
use std::sync::OnceLock;

use raffia::Spanned;
use raffia::ast::{Declaration, SimpleBlock, Statement as CssStatement, Stylesheet};
use regex::Regex;

#[derive(Debug, Clone)]
pub struct CssDeclInfo<'a> {
    pub prop: &'a str,
    pub value: &'a str,
    pub important: bool,
    pub prop_start: usize,
    pub value_start: usize,
    pub value_end: usize,
    pub decl_start: usize,
    pub decl_end: usize,
    /// Index of this statement inside its enclosing rule block (comparable across `decls` and `applies`).
    pub stmt_index: usize,
}

#[derive(Debug, Clone)]
pub struct CssApplyInfo<'a> {
    pub params: &'a str,
    pub params_start: usize,
    pub at_rule_start: usize,
    pub at_rule_end: usize,
    /// Index of this statement inside its enclosing rule block (comparable across `decls` and `applies`).
    pub stmt_index: usize,
}

#[derive(Debug, Clone)]
pub struct CssRuleInfo<'a> {
    pub raw_selector: &'a str,
    pub resolved_selector: String,
    /// Raw selectors of enclosing rules, innermost first (does not include `raw_selector`).
    pub ancestor_selectors: Vec<&'a str>,
    pub selector_start: usize,
    pub selector_end: usize,
    pub rule_start: usize,
    pub rule_end: usize,
    /// Byte offset just before the closing `}` of this rule's block.
    pub block_close_offset: usize,
    pub conditional: bool,
    pub layered: bool,
    /// Inside `@container` or `@media (min-width: ...)` / `width >=`.
    pub desktop_only: bool,
    pub decls: Vec<CssDeclInfo<'a>>,
    pub applies: Vec<CssApplyInfo<'a>>,
}

#[derive(Debug, Clone)]
pub struct CssKeyframeDecl<'a> {
    pub prop: &'a str,
    pub value: &'a str,
}

#[derive(Debug, Default)]
pub struct CssSheetData<'a> {
    pub rules: Vec<CssRuleInfo<'a>>,
    pub keyframes: HashMap<&'a str, Vec<CssKeyframeDecl<'a>>>,
}

#[derive(Clone, Copy)]
struct WalkState {
    conditional: bool,
    layered: bool,
    desktop_only: bool,
}

fn desktop_media_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)min-width|width\s*>=?").unwrap())
}

/// Flatten all qualified rules (with CSS/SCSS nesting resolved), declarations, `@apply`
/// at-rules, and `@keyframes` from a `raffia` stylesheet in a single pass with exact host-file byte offsets.
pub fn collect_css_sheet<'a>(
    stylesheet: &Stylesheet<'_>,
    block_source: &'a str,
    block_offset: usize,
) -> CssSheetData<'a> {
    let mut data = CssSheetData::default();
    let mut ancestors = Vec::new();
    walk_statements(
        &stylesheet.statements,
        block_source,
        block_offset,
        None,
        &mut ancestors,
        WalkState {
            conditional: false,
            layered: false,
            desktop_only: false,
        },
        &mut data,
    );
    data
}

fn collect_keyframe_decls<'a>(
    statements: &[CssStatement<'_>],
    src: &'a str,
    out: &mut Vec<CssKeyframeDecl<'a>>,
) {
    for stmt in statements {
        match stmt {
            CssStatement::Declaration(decl) => {
                let prop_span = decl.name.span();
                let Some(prop) = src.get(prop_span.start..prop_span.end).map(str::trim) else {
                    continue;
                };
                if let (Some(first), Some(last)) = (decl.value.first(), decl.value.last()) {
                    if let Some(val) = src.get(first.span().start..last.span().end).map(str::trim) {
                        out.push(CssKeyframeDecl { prop, value: val });
                    }
                }
            }
            CssStatement::QualifiedRule(rule) => {
                collect_keyframe_decls(&rule.block.statements, src, out);
            }
            CssStatement::KeyframeBlock(kf) => {
                collect_keyframe_decls(&kf.block.statements, src, out);
            }
            CssStatement::AtRule(at) => {
                if let Some(block) = &at.block {
                    collect_keyframe_decls(&block.statements, src, out);
                }
            }
            _ => {}
        }
    }
}

fn walk_statements<'a>(
    statements: &[CssStatement<'_>],
    src: &'a str,
    offset: usize,
    parent_selector: Option<&str>,
    ancestor_selectors: &mut Vec<&'a str>,
    state: WalkState,
    data: &mut CssSheetData<'a>,
) {
    for stmt in statements {
        match stmt {
            CssStatement::QualifiedRule(rule) => {
                let sel_span = rule.selector.span();
                let raw_sel = src.get(sel_span.start..sel_span.end).unwrap_or("");
                let resolved_selector = resolve_selector(parent_selector, raw_sel);

                let (decls, applies) = extract_direct_members(&rule.block, src, offset);
                let block_span = rule.block.span();
                let block_close_offset = offset + block_span.end.saturating_sub(1);
                let rule_span = rule.span();

                data.rules.push(CssRuleInfo {
                    raw_selector: raw_sel,
                    resolved_selector: resolved_selector.clone(),
                    ancestor_selectors: ancestor_selectors.iter().rev().copied().collect(),
                    selector_start: offset + sel_span.start,
                    selector_end: offset + sel_span.end,
                    rule_start: offset + rule_span.start,
                    rule_end: offset + rule_span.end,
                    block_close_offset,
                    conditional: state.conditional,
                    layered: state.layered,
                    desktop_only: state.desktop_only,
                    decls,
                    applies,
                });

                ancestor_selectors.push(raw_sel);
                walk_statements(
                    &rule.block.statements,
                    src,
                    offset,
                    Some(&resolved_selector),
                    ancestor_selectors,
                    state,
                    data,
                );
                ancestor_selectors.pop();
            }
            CssStatement::AtRule(at_rule) => {
                let name_span = at_rule.name.span();
                let name = src.get(name_span.start..name_span.end).unwrap_or("");
                let lower = name.to_ascii_lowercase();
                if lower.ends_with("keyframes") {
                    if let (Some(prelude), Some(block)) = (&at_rule.prelude, &at_rule.block) {
                        let p_span = prelude.span();
                        let kf_name = src.get(p_span.start..p_span.end).unwrap_or("").trim();
                        if !kf_name.is_empty() {
                            let entry = data.keyframes.entry(kf_name).or_default();
                            collect_keyframe_decls(&block.statements, src, entry);
                        }
                    }
                    continue;
                }

                let prelude_text = at_rule
                    .prelude
                    .as_ref()
                    .and_then(|p| src.get(p.span().start..p.span().end))
                    .unwrap_or("");
                let next_state = WalkState {
                    conditional: state.conditional
                        || matches!(
                            lower.as_str(),
                            "media" | "supports" | "container" | "starting-style"
                        ),
                    layered: state.layered || matches!(lower.as_str(), "layer" | "utility"),
                    desktop_only: state.desktop_only
                        || lower == "container"
                        || (lower == "media" && desktop_media_regex().is_match(prelude_text)),
                };

                if let Some(block) = &at_rule.block {
                    // For `@utility name { ... }`, treat as a rule for `.name` if simple ident.
                    if lower == "utility" {
                        if let Some(prelude) = &at_rule.prelude {
                            let p_span = prelude.span();
                            let util_name = src.get(p_span.start..p_span.end).unwrap_or("").trim();
                            if !util_name.is_empty()
                                && util_name
                                    .chars()
                                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                            {
                                let util_sel = format!(".{util_name}");
                                let (decls, applies) = extract_direct_members(block, src, offset);
                                let b_span = block.span();
                                let r_span = at_rule.span();
                                data.rules.push(CssRuleInfo {
                                    raw_selector: util_name,
                                    resolved_selector: util_sel.clone(),
                                    ancestor_selectors: ancestor_selectors.iter().rev().copied().collect(),
                                    selector_start: offset + p_span.start,
                                    selector_end: offset + p_span.end,
                                    rule_start: offset + r_span.start,
                                    rule_end: offset + r_span.end,
                                    block_close_offset: offset + b_span.end.saturating_sub(1),
                                    conditional: next_state.conditional,
                                    layered: true,
                                    desktop_only: next_state.desktop_only,
                                    decls,
                                    applies,
                                });
                                walk_statements(
                                    &block.statements,
                                    src,
                                    offset,
                                    Some(&util_sel),
                                    ancestor_selectors,
                                    next_state,
                                    data,
                                );
                                continue;
                            }
                        }
                    }
                    if let Some(parent) = parent_selector {
                        let (decls, applies) = extract_direct_members(block, src, offset);
                        if !decls.is_empty() || !applies.is_empty() {
                            let b_span = block.span();
                            let r_span = at_rule.span();
                            let raw_sel = ancestor_selectors.last().copied().unwrap_or("");
                            let anc = ancestor_selectors
                                .iter()
                                .rev()
                                .skip(1)
                                .copied()
                                .collect();
                            data.rules.push(CssRuleInfo {
                                raw_selector: raw_sel,
                                resolved_selector: parent.to_string(),
                                ancestor_selectors: anc,
                                selector_start: offset + r_span.start,
                                selector_end: offset + r_span.end,
                                rule_start: offset + r_span.start,
                                rule_end: offset + r_span.end,
                                block_close_offset: offset + b_span.end.saturating_sub(1),
                                conditional: next_state.conditional,
                                layered: next_state.layered,
                                desktop_only: next_state.desktop_only,
                                decls,
                                applies,
                            });
                        }
                    }
                    walk_statements(
                        &block.statements,
                        src,
                        offset,
                        parent_selector,
                        ancestor_selectors,
                        next_state,
                        data,
                    );
                }
            }
            _ => {}
        }
    }
}

fn extract_direct_members<'a>(
    block: &SimpleBlock<'_>,
    src: &'a str,
    offset: usize,
) -> (Vec<CssDeclInfo<'a>>, Vec<CssApplyInfo<'a>>) {
    let mut decls = Vec::new();
    let mut applies = Vec::new();

    for (stmt_index, stmt) in block.statements.iter().enumerate() {
        match stmt {
            CssStatement::Declaration(decl) => {
                if let Some(info) = extract_decl(decl, src, offset, stmt_index) {
                    decls.push(info);
                }
            }
            CssStatement::AtRule(at_rule) => {
                let n_span = at_rule.name.span();
                let name = src.get(n_span.start..n_span.end).unwrap_or("");
                if name.eq_ignore_ascii_case("apply") {
                    if let Some(prelude) = &at_rule.prelude {
                        let p_span = prelude.span();
                        let params = src.get(p_span.start..p_span.end).unwrap_or("");
                        let r_span = at_rule.span();
                        applies.push(CssApplyInfo {
                            params,
                            params_start: offset + p_span.start,
                            at_rule_start: offset + r_span.start,
                            at_rule_end: offset + r_span.end,
                            stmt_index,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    (decls, applies)
}

fn extract_decl<'a>(
    decl: &Declaration<'_>,
    src: &'a str,
    offset: usize,
    stmt_index: usize,
) -> Option<CssDeclInfo<'a>> {
    let prop_span = decl.name.span();
    let prop = src.get(prop_span.start..prop_span.end)?.trim();
    let decl_span = decl.span();
    let (val_start, val_end) = match (decl.value.first(), decl.value.last()) {
        (Some(first), Some(last)) => (first.span().start, last.span().end),
        _ => return None,
    };
    let value = src.get(val_start..val_end)?.trim();
    Some(CssDeclInfo {
        prop,
        value,
        important: decl.important.is_some(),
        prop_start: offset + prop_span.start,
        value_start: offset + val_start,
        value_end: offset + val_end,
        decl_start: offset + decl_span.start,
        decl_end: offset + decl_span.end,
        stmt_index,
    })
}

fn resolve_selector(parent: Option<&str>, current: &str) -> String {
    let Some(parent) = parent else {
        return current.to_string();
    };
    current
        .split(',')
        .map(|part| {
            let trimmed = part.trim();
            if trimmed.contains('&') {
                trimmed.replace('&', parent)
            } else {
                format!("{parent} {trimmed}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}
