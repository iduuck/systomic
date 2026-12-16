use std::collections::HashSet;
use std::sync::OnceLock;

use regex::Regex;
use serde::Deserialize;

use crate::helpers::jsx::kebab_name;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DurationCategory {
    Press,
    Tooltip,
    Dropdown,
    Default,
    Toast,
    Modal,
}

impl DurationCategory {
    pub fn default_limit(self) -> f64 {
        match self {
            Self::Press => 160.0,
            Self::Tooltip => 200.0,
            Self::Dropdown => 250.0,
            Self::Default => 300.0,
            Self::Toast => 400.0,
            Self::Modal => 500.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Press => "Press feedback",
            Self::Tooltip => "Tooltips",
            Self::Dropdown => "Dropdowns, selects and menus",
            Self::Default => "UI animations",
            Self::Toast => "Toasts",
            Self::Modal => "Modals, drawers and sheets",
        }
    }
}

fn toast_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(^|-)(toast|toaster|snackbar|sonner)(-|$)").unwrap())
}

fn tooltip_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(^|-)(tooltip|hover-card|hovercard|preview-card)(-|$)").unwrap())
}

fn modal_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(^|-)(dialog|modal|drawer|sheet|lightbox)(-|$)").unwrap())
}

fn dropdown_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(^|-)(dropdown|menu|menubar|select|combobox|listbox|autocomplete|command|popover)(-|$)",
        )
        .unwrap()
    })
}

fn list_name_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(^|-)(dropdown|menu|menubar|select|combobox|listbox|autocomplete|command)(-|$)")
            .unwrap()
    })
}

fn list_part_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(^|-)(item|trigger|label|group|separator|icon)(-|$)").unwrap())
}

fn popover_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(^|-)popover(-|$)").unwrap())
}

pub fn category_of_name(name: &str) -> Option<DurationCategory> {
    let kebab = kebab_name(name);
    if toast_re().is_match(&kebab) {
        Some(DurationCategory::Toast)
    } else if tooltip_re().is_match(&kebab) {
        Some(DurationCategory::Tooltip)
    } else if modal_re().is_match(&kebab) {
        Some(DurationCategory::Modal)
    } else if dropdown_re().is_match(&kebab) {
        Some(DurationCategory::Dropdown)
    } else {
        None
    }
}

pub fn category_of_role(role: &str) -> Option<DurationCategory> {
    match role {
        "dialog" | "alertdialog" => Some(DurationCategory::Modal),
        "tooltip" => Some(DurationCategory::Tooltip),
        "menu" | "listbox" => Some(DurationCategory::Dropdown),
        _ => None,
    }
}

pub fn is_popover_only(name: &str) -> bool {
    let kebab = kebab_name(name);
    if !popover_re().is_match(&kebab) {
        return false;
    }
    if !list_name_re().is_match(&kebab) {
        return true;
    }
    if let Some(m) = list_part_re().find(&kebab) {
        if let Some(pop_idx) = kebab.rfind("popover") {
            return pop_idx > m.start();
        }
    }
    false
}

pub fn is_list_part(name: &str) -> bool {
    let kebab = kebab_name(name);
    list_part_re().is_match(&kebab) && list_name_re().is_match(&kebab)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropdownLinkKind {
    List,
    Popover,
    Other,
}

#[derive(Debug, Clone, Copy)]
pub struct DropdownLink {
    pub kind: Option<DropdownLinkKind>,
    pub part: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedDropdown {
    List,
    Popover,
}

pub fn resolve_dropdown_kind(links: impl IntoIterator<Item = DropdownLink>) -> Option<ResolvedDropdown> {
    let mut popover = false;
    for link in links {
        if link.kind == Some(DropdownLinkKind::Popover) {
            if link.part {
                return Some(ResolvedDropdown::Popover);
            }
            popover = true;
            continue;
        }
        if popover && link.part {
            return Some(ResolvedDropdown::Popover);
        }
        if link.kind == Some(DropdownLinkKind::List) {
            return Some(ResolvedDropdown::List);
        }
        if link.kind == Some(DropdownLinkKind::Other) {
            return if popover {
                Some(ResolvedDropdown::Popover)
            } else {
                None
            };
        }
    }
    if popover {
        Some(ResolvedDropdown::Popover)
    } else {
        None
    }
}

pub fn time_to_ms(value: &str) -> Option<f64> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let caps = RE
        .get_or_init(|| Regex::new(r"(?i)^\s*(\d*\.?\d+)(ms|s)\s*$").unwrap())
        .captures(value)?;
    let num: f64 = caps[1].parse().ok()?;
    if !num.is_finite() {
        return None;
    }
    if caps[2].eq_ignore_ascii_case("s") {
        Some(num * 1000.0)
    } else {
        Some(num)
    }
}

pub fn is_looping_class(utility: &str) -> bool {
    matches!(
        utility,
        "animate-spin" | "animate-ping" | "animate-pulse" | "animate-bounce"
    )
}

pub fn is_duration_property(prop: &str) -> bool {
    matches!(
        prop,
        "transition"
            | "transition-duration"
            | "animation"
            | "animation-duration"
            | "transitionDuration"
            | "animationDuration"
    )
}

pub fn is_animation_property(prop: &str) -> bool {
    matches!(
        prop,
        "animation" | "animation-duration" | "animationDuration"
    )
}

/// Tailwind `duration-*` in ms (`duration-500`, `duration-[0.5s]`).
pub fn tailwind_duration(utility: &str) -> Option<f64> {
    let rest = utility.strip_prefix("duration-")?;
    if rest.starts_with('[') && rest.ends_with(']') {
        return time_to_ms(&rest[1..rest.len() - 1]);
    }
    if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
        return rest.parse::<f64>().ok();
    }
    None
}

pub fn format_ms(ms: f64) -> String {
    if ms.fract() == 0.0 {
        format!("{}ms", ms as i64)
    } else {
        let s = format!("{ms:.1}");
        format!("{}ms", s.trim_end_matches('0').trim_end_matches('.'))
    }
}

/// Splits a string at a byte predicate outside parentheses.
pub fn split_top_level(
    value: &str,
    is_sep: impl Fn(u8) -> bool,
) -> Vec<(&str, usize)> {
    let mut items = Vec::new();
    let mut depth = 0u32;
    let mut start = 0usize;
    for (i, b) in value.bytes().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            _ if depth == 0 && is_sep(b) => {
                items.push((&value[start..i], start));
                start = i + 1;
            }
            _ => {}
        }
    }
    items.push((&value[start..], start));
    items
}

#[derive(Debug, Clone, Default)]
pub struct AnimationCascade {
    pub names: Option<usize>,
    pub loops: Vec<bool>,
}

#[derive(Debug, Clone)]
pub enum DeclBranches<'a> {
    Unknown,
    Single(&'a str),
    Many(Vec<String>),
}

#[derive(Debug, Clone)]
pub struct AnimationDeclaration<'a> {
    pub property: &'a str,
    pub value: DeclBranches<'a>,
    pub important: bool,
}

fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        let t = b;
        b = a % b;
        a = t;
    }
    a
}

fn merge_branches(branches: &[Vec<bool>]) -> Vec<bool> {
    if branches.is_empty() || branches.iter().any(|b| b.is_empty()) {
        return Vec::new();
    }
    let mut length = 1usize;
    for b in branches {
        let g = gcd(length, b.len());
        length = (length / g).saturating_mul(b.len());
        if length > 1000 {
            return Vec::new();
        }
    }
    (0..length)
        .map(|idx| branches.iter().all(|b| b[idx % b.len()]))
        .collect()
}

fn is_infinite_word(s: &str) -> bool {
    s.trim().eq_ignore_ascii_case("infinite")
}

fn has_var_word(item: &str) -> bool {
    split_top_level(item, |b| b.is_ascii_whitespace())
        .iter()
        .any(|(w, _)| {
            let t = w.trim_start();
            t.len() >= 4 && t[..4].eq_ignore_ascii_case("var(")
        })
}

fn count_loops(value: &str) -> Vec<bool> {
    let items = split_top_level(value, |b| b == b',');
    if items.iter().any(|(text, _)| has_var_word(text)) {
        return Vec::new();
    }
    items
        .iter()
        .map(|(text, _)| is_infinite_word(text))
        .collect()
}

fn shorthand_loops(value: &str) -> Vec<bool> {
    split_top_level(value, |b| b == b',')
        .iter()
        .map(|(text, _)| {
            split_top_level(text, |b| b.is_ascii_whitespace())
                .iter()
                .any(|(w, _)| is_infinite_word(w))
        })
        .collect()
}

fn name_count(value: &str) -> Option<usize> {
    static VAR_RE: OnceLock<Regex> = OnceLock::new();
    if VAR_RE
        .get_or_init(|| Regex::new(r"(?i)\bvar\(").unwrap())
        .is_match(value)
    {
        return None;
    }
    Some(split_top_level(value, |b| b == b',').len())
}

pub fn animation_cascade(declarations: &[AnimationDeclaration<'_>]) -> AnimationCascade {
    let mut out = AnimationCascade::default();
    let mut names_important = false;
    let mut loops_important = false;

    for decl in declarations {
        let kind = kebab_name(decl.property);
        let sets_names = kind == "animation" || kind == "animation-name";
        let sets_loops = kind == "animation" || kind == "animation-iteration-count";
        if !sets_names && !sets_loops {
            continue;
        }
        let important = decl.important;

        let branch_strs: Option<Vec<&str>> = match &decl.value {
            DeclBranches::Unknown => None,
            DeclBranches::Single(s) => Some(vec![*s]),
            DeclBranches::Many(v) => Some(v.iter().map(String::as_str).collect()),
        };

        if sets_names && (important || !names_important) {
            out.names = match &branch_strs {
                Some(bs) if !bs.is_empty() => {
                    let counts: HashSet<Option<usize>> = bs.iter().map(|s| name_count(s)).collect();
                    if counts.len() == 1 {
                        counts.into_iter().next().flatten()
                    } else {
                        None
                    }
                }
                _ => None,
            };
            names_important |= important;
        }

        if sets_loops && (important || !loops_important) {
            out.loops = match &branch_strs {
                Some(bs) if !bs.is_empty() => {
                    let mapped: Vec<Vec<bool>> = bs
                        .iter()
                        .map(|s| {
                            if kind == "animation" {
                                shorthand_loops(s)
                            } else {
                                count_loops(s)
                            }
                        })
                        .collect();
                    merge_branches(&mapped)
                }
                _ => Vec::new(),
            };
            loops_important |= important;
        }
    }

    out
}

pub fn cascade_runs_once(cascade: &AnimationCascade) -> bool {
    if cascade.loops.is_empty() {
        return true;
    }
    let count = cascade.names.unwrap_or(cascade.loops.len()).max(1);
    for i in 0..count {
        if !cascade.loops[i % cascade.loops.len()] {
            return true;
        }
    }
    false
}

#[derive(Debug, Clone)]
pub struct FoundDuration {
    pub ms: f64,
    pub raw: String,
    pub offset: usize,
}

fn find_times(text: &str) -> Vec<(String, usize)> {
    static TIME_RE: OnceLock<Regex> = OnceLock::new();
    let re = TIME_RE.get_or_init(|| Regex::new(r"(?i)(\d*\.?\d+)(ms|s)").unwrap());
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    for m in re.find_iter(text) {
        let start = m.start();
        let end = m.end();
        let prev_bad = start > 0 && {
            let b = bytes[start - 1];
            b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-'
        };
        let next_bad = end < bytes.len() && {
            let b = bytes[end];
            b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
        };
        if !prev_bad && !next_bad {
            out.push((m.as_str().to_string(), start));
        }
    }
    out
}

pub fn durations_of(
    property: &str,
    value: &str,
    cascade: Option<&AnimationCascade>,
) -> Vec<FoundDuration> {
    let shorthand = property.eq_ignore_ascii_case("transition")
        || property.eq_ignore_ascii_case("animation");
    let items = split_top_level(value, |b| b == b',');
    let fallback;
    let effective = match cascade {
        Some(c) => c,
        None => {
            fallback = AnimationCascade {
                names: None,
                loops: if shorthand {
                    shorthand_loops(value)
                } else {
                    Vec::new()
                },
            };
            &fallback
        }
    };

    let count = effective.names.unwrap_or(items.len());
    let mut used = HashSet::new();
    for anim in 0..count {
        let is_loop = !effective.loops.is_empty() && effective.loops[anim % effective.loops.len()];
        if !is_loop && !items.is_empty() {
            used.insert(anim % items.len());
        }
    }

    let mut out = Vec::new();
    for (idx, (item_text, item_offset)) in items.iter().enumerate() {
        if !used.contains(&idx) {
            continue;
        }
        let times = find_times(item_text);
        let limit = if shorthand { times.len().min(1) } else { times.len() };
        for (raw, rel_off) in times.into_iter().take(limit) {
            if let Some(ms) = time_to_ms(&raw) {
                out.push(FoundDuration {
                    ms,
                    raw,
                    offset: item_offset + rel_off,
                });
            }
        }
    }
    out
}
