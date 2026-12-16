/// A single Tailwind / CSS utility class token parsed from a class string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassToken {
    /// Full class text as written (e.g. `md:hover:-mt-2!`).
    pub raw: String,
    /// UTF-8 byte offset of `raw` inside the enclosing class string.
    pub offset: usize,
    /// Variant segments (e.g. `["md", "hover"]`).
    pub variants: Vec<String>,
    /// Utility name without variants, `!`, and leading `-`.
    pub utility: String,
    pub important: bool,
    pub negative: bool,
}

/// Split a whitespace-separated class string into parsed tokens with byte offsets.
pub fn split_classes(value: &str) -> Vec<ClassToken> {
    let bytes = value.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut tokens = Vec::new();

    while i < len {
        while i < len && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }
        let start = i;
        while i < len && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        tokens.push(parse_class(&value[start..i], start));
    }

    tokens
}

/// Parse one Tailwind class into variants, utility, `!important`, and `-negative`.
/// Colons inside `[...]` or `(...)` do not split variants.
pub fn parse_class(raw: &str, offset: usize) -> ClassToken {
    let mut variants = Vec::new();
    let utility_slice = if !raw.contains(':') {
        raw
    } else {
        let mut depth = 0u32;
        let mut seg_start = 0usize;
        for (idx, b) in raw.bytes().enumerate() {
            match b {
                b'[' | b'(' => depth += 1,
                b']' | b')' => depth = depth.saturating_sub(1),
                b':' if depth == 0 => {
                    variants.push(raw[seg_start..idx].to_string());
                    seg_start = idx + 1;
                }
                _ => {}
            }
        }
        &raw[seg_start..]
    };

    let mut utility = utility_slice;
    let mut important = false;
    if let Some(rest) = utility.strip_prefix('!') {
        important = true;
        utility = rest;
    } else if let Some(rest) = utility.strip_suffix('!') {
        important = true;
        utility = rest;
    }

    let mut negative = false;
    if let Some(rest) = utility.strip_prefix('-') {
        negative = true;
        utility = rest;
    }

    ClassToken {
        raw: raw.to_string(),
        offset,
        variants,
        utility: utility.to_string(),
        important,
        negative,
    }
}

/// Format a `ClassToken` back into its class string representation.
pub fn format_class(token: &ClassToken) -> String {
    let mut out = String::with_capacity(token.raw.len() + 8);
    for v in &token.variants {
        out.push_str(v);
        out.push(':');
    }
    if token.important && token.raw.ends_with('!') {
        if token.negative {
            out.push('-');
        }
        out.push_str(&token.utility);
        out.push('!');
    } else {
        if token.important {
            out.push('!');
        }
        if token.negative {
            out.push('-');
        }
        out.push_str(&token.utility);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_variants_brackets_important_and_negative() {
        let tokens = split_classes("p-2 md:focus:outline-none [&:focus]:ring-2 peer-focus/item:-mt-2!");
        assert_eq!(tokens.len(), 4);
        assert_eq!(tokens[1].variants, vec!["md", "focus"]);
        assert_eq!(tokens[1].utility, "outline-none");
        assert_eq!(tokens[2].variants, vec!["[&:focus]"]);
        assert_eq!(tokens[2].utility, "ring-2");
        assert_eq!(tokens[3].variants, vec!["peer-focus/item"]);
        assert_eq!(tokens[3].utility, "mt-2");
        assert!(tokens[3].negative);
        assert!(tokens[3].important);
        assert_eq!(format_class(&tokens[3]), "peer-focus/item:-mt-2!");
    }
}
