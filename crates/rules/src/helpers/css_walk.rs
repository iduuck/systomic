use raffia::Spanned;
use raffia::ast::{Declaration, SimpleBlock, Statement as CssStatement, Stylesheet};

#[derive(Debug, Clone)]
pub struct CssDeclInfo<'a> {
    pub prop: &'a str,
    pub value: &'a str,
    pub prop_start: usize,
    pub value_start: usize,
    pub value_end: usize,
    pub decl_start: usize,
    pub decl_end: usize,
}

#[derive(Debug, Clone)]
pub struct CssApplyInfo<'a> {
    pub params: &'a str,
    pub params_start: usize,
    pub at_rule_start: usize,
    pub at_rule_end: usize,
}

#[derive(Debug, Clone)]
pub struct CssRuleInfo<'a> {
    pub resolved_selector: String,
    pub selector_start: usize,
    pub selector_end: usize,
    pub rule_start: usize,
    pub rule_end: usize,
    /// Byte offset just before the closing `}` of this rule's block.
    pub block_close_offset: usize,
    pub conditional: bool,
    pub decls: Vec<CssDeclInfo<'a>>,
    pub applies: Vec<CssApplyInfo<'a>>,
}

/// Flatten all qualified rules (with CSS/SCSS nesting resolved), declarations, and `@apply`
/// at-rules from a `raffia` stylesheet into structured slices with exact host-file byte offsets.
pub fn collect_css_rules<'a>(
    stylesheet: &Stylesheet<'_>,
    block_source: &'a str,
    block_offset: usize,
) -> Vec<CssRuleInfo<'a>> {
    let mut out = Vec::new();
    walk_statements(
        &stylesheet.statements,
        block_source,
        block_offset,
        None,
        false,
        &mut out,
    );
    out
}

fn walk_statements<'a>(
    statements: &[CssStatement<'_>],
    src: &'a str,
    offset: usize,
    parent_selector: Option<&str>,
    conditional: bool,
    out: &mut Vec<CssRuleInfo<'a>>,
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

                out.push(CssRuleInfo {
                    resolved_selector: resolved_selector.clone(),
                    selector_start: offset + sel_span.start,
                    selector_end: offset + sel_span.end,
                    rule_start: offset + rule_span.start,
                    rule_end: offset + rule_span.end,
                    block_close_offset,
                    conditional,
                    decls,
                    applies,
                });

                // Recurse for nested rules / at-rules inside this rule block.
                walk_statements(
                    &rule.block.statements,
                    src,
                    offset,
                    Some(&resolved_selector),
                    conditional,
                    out,
                );
            }
            CssStatement::AtRule(at_rule) => {
                let name_span = at_rule.name.span();
                let name = src.get(name_span.start..name_span.end).unwrap_or("");
                let is_cond = conditional
                    || matches!(
                        name.to_ascii_lowercase().as_str(),
                        "media" | "supports" | "container" | "starting-style"
                    );
                if name.to_ascii_lowercase().ends_with("keyframes") {
                    continue;
                }
                if let Some(block) = &at_rule.block {
                    // For `@utility name { ... }`, treat as a rule for `.name` if simple ident.
                    if name.eq_ignore_ascii_case("utility") {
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
                                out.push(CssRuleInfo {
                                    resolved_selector: util_sel.clone(),
                                    selector_start: offset + p_span.start,
                                    selector_end: offset + p_span.end,
                                    rule_start: offset + r_span.start,
                                    rule_end: offset + r_span.end,
                                    block_close_offset: offset + b_span.end.saturating_sub(1),
                                    conditional: is_cond,
                                    decls,
                                    applies,
                                });
                                walk_statements(
                                    &block.statements,
                                    src,
                                    offset,
                                    Some(&util_sel),
                                    is_cond,
                                    out,
                                );
                                continue;
                            }
                        }
                    }
                    walk_statements(
                        &block.statements,
                        src,
                        offset,
                        parent_selector,
                        is_cond,
                        out,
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

    for stmt in &block.statements {
        match stmt {
            CssStatement::Declaration(decl) => {
                if let Some(info) = extract_decl(decl, src, offset) {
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
) -> Option<CssDeclInfo<'a>> {
    let prop_span = decl.name.span();
    let prop = src.get(prop_span.start..prop_span.end)?.trim();
    let decl_span = decl.span();
    // Value spans from first value component to last value component (excluding `!important`).
    let (val_start, val_end) = match (decl.value.first(), decl.value.last()) {
        (Some(first), Some(last)) => (first.span().start, last.span().end),
        _ => return None,
    };
    let value = src.get(val_start..val_end)?.trim();
    Some(CssDeclInfo {
        prop,
        value,
        prop_start: offset + prop_span.start,
        value_start: offset + val_start,
        value_end: offset + val_end,
        decl_start: offset + decl_span.start,
        decl_end: offset + decl_span.end,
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
