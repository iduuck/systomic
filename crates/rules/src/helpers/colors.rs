use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::OnceLock;

use regex::Regex;

pub const COLOR_PROPERTIES: &[&str] = &[
    "color",
    "background",
    "backgroundColor",
    "borderColor",
    "borderTopColor",
    "borderRightColor",
    "borderBottomColor",
    "borderLeftColor",
    "outlineColor",
    "fill",
    "stroke",
    "caretColor",
    "accentColor",
    "textDecorationColor",
    "stopColor",
];

pub const COLOR_ATTRIBUTES: &[&str] = &[
    "color",
    "fill",
    "stroke",
    "stopColor",
    "floodColor",
    "lightingColor",
    "bgcolor",
];

const COLOR_SHORTHANDS: &[&str] = &[
    "border",
    "borderTop",
    "borderRight",
    "borderBottom",
    "borderLeft",
    "borderBlock",
    "borderInline",
    "borderBlockStart",
    "borderBlockEnd",
    "borderInlineStart",
    "borderInlineEnd",
    "outline",
    "boxShadow",
    "textShadow",
    "textDecoration",
    "columnRule",
];

const NAMED_COLORS: &[&str] = &[
    "aliceblue", "antiquewhite", "aqua", "aquamarine", "azure", "beige", "bisque", "black",
    "blanchedalmond", "blue", "blueviolet", "brown", "burlywood", "cadetblue", "chartreuse",
    "chocolate", "coral", "cornflowerblue", "cornsilk", "crimson", "cyan", "darkblue", "darkcyan",
    "darkgoldenrod", "darkgray", "darkgreen", "darkgrey", "darkkhaki", "darkmagenta",
    "darkolivegreen", "darkorange", "darkorchid", "darkred", "darksalmon", "darkseagreen",
    "darkslateblue", "darkslategray", "darkslategrey", "darkturquoise", "darkviolet", "deeppink",
    "deepskyblue", "dimgray", "dimgrey", "dodgerblue", "firebrick", "floralwhite", "forestgreen",
    "fuchsia", "gainsboro", "ghostwhite", "gold", "goldenrod", "gray", "green", "greenyellow",
    "grey", "honeydew", "hotpink", "indianred", "indigo", "ivory", "khaki", "lavender",
    "lavenderblush", "lawngreen", "lemonchiffon", "lightblue", "lightcoral", "lightcyan",
    "lightgoldenrodyellow", "lightgray", "lightgreen", "lightgrey", "lightpink", "lightsalmon",
    "lightseagreen", "lightskyblue", "lightslategray", "lightslategrey", "lightsteelblue",
    "lightyellow", "lime", "limegreen", "linen", "magenta", "maroon", "mediumaquamarine",
    "mediumblue", "mediumorchid", "mediumpurple", "mediumseagreen", "mediumslateblue",
    "mediumspringgreen", "mediumturquoise", "mediumvioletred", "midnightblue", "mintcream",
    "mistyrose", "moccasin", "navajowhite", "navy", "oldlace", "olive", "olivedrab", "orange",
    "orangered", "orchid", "palegoldenrod", "palegreen", "paleturquoise", "palevioletred",
    "papayawhip", "peachpuff", "peru", "pink", "plum", "powderblue", "purple", "rebeccapurple",
    "red", "rosybrown", "royalblue", "saddlebrown", "salmon", "sandybrown", "seagreen", "seashell",
    "sienna", "silver", "skyblue", "slateblue", "slategray", "slategrey", "snow", "springgreen",
    "steelblue", "tan", "teal", "thistle", "tomato", "turquoise", "violet", "wheat", "white",
    "whitesmoke", "yellow", "yellowgreen",
];

pub const TAILWIND_COLOR_FAMILIES: &[&str] = &[
    "slate", "gray", "zinc", "neutral", "stone", "red", "orange", "amber", "yellow", "lime",
    "green", "emerald", "teal", "cyan", "sky", "blue", "indigo", "violet", "purple", "fuchsia",
    "pink", "rose", "mauve", "olive", "mist", "taupe",
];

pub const TAILWIND_SINGLE_COLORS: &[&str] = &["white", "black"];

const COLOR_UTILITY: &str = "bg|text|border(?:-[xytrblse]|-b[se])?|outline|ring|ring-offset|inset-ring|shadow|inset-shadow|drop-shadow|text-shadow|divide|fill|stroke|from|via|to|decoration|placeholder|caret|accent";

pub fn color_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)#[\da-f]{3,8}\b|\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)\(")
            .unwrap()
    })
}

pub fn has_token_reference(value: &str) -> bool {
    value.contains("var(") || value.contains("theme(") || value.contains("--")
}

fn strip_quoted_and_urls(value: &str) -> Cow<'_, str> {
    if !value.contains('"')
        && !value.contains('\'')
        && !value.contains("url(")
        && !value.contains("URL(")
    {
        return Cow::Borrowed(value);
    }
    static URL_RE: OnceLock<Regex> = OnceLock::new();
    let mut out = String::with_capacity(value.len());
    let bytes = value.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
        } else {
            let ch = value[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    Cow::Owned(
        URL_RE
            .get_or_init(|| Regex::new(r"(?i)url\([^)]*\)").unwrap())
            .replace_all(&out, "")
            .into_owned(),
    )
}

fn named_colors_set() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| NAMED_COLORS.iter().copied().collect())
}

fn has_named_color(value: &str) -> bool {
    let set = named_colors_set();
    value
        .split(|c: char| c.is_ascii_whitespace() || matches!(c, ',' | '(' | ')' | '/'))
        .any(|word| !word.is_empty() && set.contains(word.to_ascii_lowercase().as_str()))
}

pub fn hardcodes_color(property: &str, raw: &str) -> bool {
    let value = strip_quoted_and_urls(raw);
    let takes_color = COLOR_PROPERTIES.contains(&property);
    if (takes_color || COLOR_SHORTHANDS.contains(&property)) && has_named_color(&value) {
        return true;
    }
    if takes_color {
        return color_regex().is_match(&value);
    }
    color_regex().is_match(&value) && !has_token_reference(&value)
}

pub struct Palette {
    class_re: Regex,
    ref_re: Regex,
    theme_re: Regex,
    name_re: Regex,
    families: HashSet<String>,
    singles: HashSet<String>,
    pub empty: bool,
}

impl Palette {
    /// Cached default Tailwind palette (27 families + white/black), compiled once per process.
    pub fn default_tailwind() -> &'static Self {
        static DEFAULT: OnceLock<Palette> = OnceLock::new();
        DEFAULT.get_or_init(|| Self::new(None, true))
    }

    pub fn new(extra_palette: Option<&[String]>, extend_tailwind: bool) -> Self {
        let mut families: Vec<String> = if extend_tailwind {
            TAILWIND_COLOR_FAMILIES.iter().map(|s| (*s).to_string()).collect()
        } else {
            Vec::new()
        };
        if let Some(extra) = extra_palette {
            families.extend(extra.iter().cloned());
        }
        let singles: Vec<String> = if extend_tailwind {
            TAILWIND_SINGLE_COLORS.iter().map(|s| (*s).to_string()).collect()
        } else {
            Vec::new()
        };

        let empty = families.is_empty() && singles.is_empty();
        let fam_set: HashSet<String> = families.iter().map(|s| s.to_ascii_lowercase()).collect();
        let single_set: HashSet<String> = singles.iter().cloned().collect();

        // Longest first so `blue-gray` wins over `blue`.
        families.sort_by_key(|f| std::cmp::Reverse(f.len()));
        let family_alt = if families.is_empty() {
            "(?:a^)".to_string()
        } else {
            families.iter().map(|f| regex::escape(f)).collect::<Vec<_>>().join("|")
        };
        let single_alt = if singles.is_empty() {
            "(?:a^)".to_string()
        } else {
            singles.iter().map(|s| regex::escape(s)).collect::<Vec<_>>().join("|")
        };

        let color = format!("(?:(?:{family_alt})-\\d+|(?:{single_alt}))");
        let class_re = Regex::new(&format!("^(?:{COLOR_UTILITY})-({color})(?:/.+)?$")).unwrap();
        let ref_re = Regex::new(&format!("--(?:colors?-)?({color})(?:[^\\w-]|$)")).unwrap();
        let theme_re = Regex::new(&format!(
            r#"theme\(\s*['"]?colors\.((?:{family_alt})\.\d+|(?:{single_alt}))(?:[^\w.-]|$)"#
        ))
        .unwrap();
        let name_re = Regex::new(&format!("(?i)^({family_alt})[-_]?(\\d+)$")).unwrap();

        Self {
            class_re,
            ref_re,
            theme_re,
            name_re,
            families: fam_set,
            singles: single_set,
            empty,
        }
    }

    pub fn of_utility(&self, utility: &str) -> Option<String> {
        if self.empty || !utility.contains('-') {
            return None;
        }
        self.class_re.captures(utility).map(|c| c[1].to_string())
    }

    pub fn references_in(&self, value: &str) -> Vec<String> {
        if self.empty || (!value.contains("--") && !value.contains("theme(")) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for caps in self.ref_re.captures_iter(value) {
            out.push(caps[1].to_string());
        }
        for caps in self.theme_re.captures_iter(value) {
            out.push(caps[1].replace('.', "-"));
        }
        out
    }

    pub fn of_path(&self, path: &[String]) -> Option<String> {
        if self.empty || path.len() < 2 {
            return None;
        }
        let last = path.last()?;
        let prev = &path[path.len() - 2];
        if last.chars().all(|c| c.is_ascii_digit()) && !last.is_empty() && self.families.contains(&prev.to_ascii_lowercase()) {
            return Some(format!("{}-{last}", prev.to_ascii_lowercase()));
        }
        if let Some(caps) = self.name_re.captures(last) {
            return Some(format!("{}-{}", caps[1].to_ascii_lowercase(), &caps[2]));
        }
        if self.singles.contains(&last.to_ascii_lowercase()) {
            return Some(last.to_ascii_lowercase());
        }
        None
    }
}
