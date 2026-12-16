use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;

use crate::classes::ClassToken;

pub const TAILWIND_RADII: &[(&str, f64)] = &[
    ("xs", 2.0),
    ("sm", 4.0),
    ("md", 6.0),
    ("lg", 8.0),
    ("xl", 12.0),
    ("2xl", 16.0),
    ("3xl", 24.0),
    ("4xl", 32.0),
];

pub const TAILWIND_FONT_SIZES: &[(&str, f64)] = &[
    ("xs", 12.0),
    ("sm", 14.0),
    ("base", 16.0),
    ("lg", 18.0),
    ("xl", 20.0),
    ("2xl", 24.0),
    ("3xl", 30.0),
    ("4xl", 36.0),
    ("5xl", 48.0),
    ("6xl", 60.0),
    ("7xl", 72.0),
    ("8xl", 96.0),
    ("9xl", 128.0),
];

/// Absolute CSS length in px (`px`, `rem`, `pt`, or unitless). Returns `None` for `em`, `%`, `var()`, `calc()`, etc.
pub fn css_length_to_px(value: &str) -> Option<f64> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let caps = RE
        .get_or_init(|| Regex::new(r"^\s*(-?\d*\.?\d+)(px|rem|pt)?\s*$").unwrap())
        .captures(value)?;
    let num: f64 = caps[1].parse().ok()?;
    if !num.is_finite() {
        return None;
    }
    match caps.get(2).map(|m| m.as_str()) {
        Some("rem") => Some(num * 16.0),
        Some("pt") => Some((num * 4.0) / 3.0),
        Some("px") | None => Some(num),
        _ => None,
    }
}

/// Font size from CSS `font` shorthand (e.g. `600 14px/1.5 Inter`).
pub fn font_shorthand_size(value: &str) -> Option<f64> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let caps = RE
        .get_or_init(|| Regex::new(r"(?:^|\s)(\d*\.?\d+(?:px|rem|pt))(?:/\S+)?(?:\s|$)").unwrap())
        .captures(value)?;
    css_length_to_px(&caps[1])
}

/// Tailwind `text-*` font size in px.
/// Returns `Some(Some(px))` for known size, `Some(None)` for dynamic size, `None` if not a font-size utility.
pub fn tailwind_font_size(utility: &str, custom: &HashMap<String, f64>) -> Option<Option<f64>> {
    let rest = utility.strip_prefix("text-")?;
    let value = match rest.rfind('/') {
        Some(idx) if !rest[idx + 1..].contains(']') => &rest[..idx],
        _ => rest,
    };
    if let Some(&px) = custom.get(value) {
        return Some(Some(px));
    }
    if let Some(&(_, px)) = TAILWIND_FONT_SIZES.iter().find(|&&(k, _)| k == value) {
        return Some(Some(px));
    }
    if value.starts_with('[') && value.ends_with(']') {
        let inner = &value[1..value.len() - 1];
        let inner = inner.strip_prefix("length:").unwrap_or(inner);
        if let Some(px) = css_length_to_px(inner) {
            return Some(Some(px));
        }
        if inner.starts_with("clamp")
            || inner.starts_with("calc")
            || inner.starts_with("min(")
            || inner.starts_with("max(")
        {
            return Some(None);
        }
        return None;
    }
    if value.starts_with("(length:") {
        return Some(None);
    }
    None
}

/// `4` -> `4 * spacing`, `px` -> `1.0`, `[6px]` -> `6.0`, `(--x)` -> `None`.
pub fn spacing_to_px(value: &str, spacing: f64) -> Option<f64> {
    if value == "px" {
        return Some(1.0);
    }
    if value.starts_with('[') && value.ends_with(']') {
        return css_length_to_px(&value[1..value.len() - 1]);
    }
    if !value.is_empty()
        && value.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && value.as_bytes()[0].is_ascii_digit()
    {
        return value.parse::<f64>().ok().filter(|n| n.is_finite()).map(|n| n * spacing);
    }
    None
}

pub fn format_px(px: f64) -> String {
    if px.fract() == 0.0 {
        format!("{}px", px as i64)
    } else {
        let s = format!("{px:.2}");
        format!("{}px", s.trim_end_matches('0').trim_end_matches('.'))
    }
}

pub const DEFAULT_BREAKPOINTS: &[&str] = &["sm", "md", "lg", "xl", "2xl"];

const PSEUDO_ELEMENT_VARIANTS: &[&str] = &[
    "placeholder",
    "file",
    "before",
    "after",
    "selection",
    "marker",
    "first-letter",
    "first-line",
    "backdrop",
];

/// Font size a list of classes gives at phone width (index of winning token + px).
pub fn mobile_font_size(
    tokens: &[ClassToken<'_>],
    custom: &HashMap<String, f64>,
    breakpoints: Option<&[String]>,
) -> Option<(usize, f64)> {
    let mut base: Option<(usize, f64)> = None;
    let mut max_v: Option<(usize, f64)> = None;
    let mut smallest: Option<(usize, f64)> = None;

    for (idx, token) in tokens.iter().enumerate() {
        let Some(maybe_px) = tailwind_font_size(token.utility, custom) else {
            continue;
        };
        let is_desktop = token.variants.iter().any(|v| {
            v.starts_with("min-")
                || v.starts_with('@')
                || match breakpoints {
                    Some(bps) => bps.iter().any(|b| b == v),
                    None => DEFAULT_BREAKPOINTS.contains(v),
                }
        });
        if is_desktop {
            continue;
        }
        if token
            .variants
            .iter()
            .any(|v| PSEUDO_ELEMENT_VARIANTS.contains(v))
        {
            continue;
        }
        let Some(px) = maybe_px else {
            if token.variants.is_empty() {
                base = None;
            }
            continue;
        };
        if token.variants.iter().any(|v| v.starts_with("max-")) {
            max_v = Some((idx, px));
        } else if token.variants.is_empty() {
            base = Some((idx, px));
        } else if smallest.is_none_or(|(_, s_px)| px < s_px) {
            smallest = Some((idx, px));
        }
    }

    let resolved = max_v.or(base);
    if let Some((s_idx, s_px)) = smallest {
        if resolved.is_none_or(|(_, r_px)| s_px < r_px) {
            return Some((s_idx, s_px));
        }
    }
    resolved
}
