use std::path::PathBuf;

use serde::Serialize;
use systomic_config::Severity;

/// A single byte-range replacement in a source file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TextEdit {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub rule: String,
    pub severity: Severity,
    pub message: String,
    pub file: PathBuf,
    pub start: usize,
    pub end: usize,
    /// 1-based line number.
    pub line: usize,
    /// 1-based column number.
    pub column: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<TextEdit>,
}

/// Apply non-overlapping byte-range edits to `source`. Returns `(new_source, applied_count)`.
pub fn apply_edits(source: &str, edits: &[TextEdit]) -> (String, usize) {
    if edits.is_empty() {
        return (source.to_string(), 0);
    }

    let mut sorted: Vec<&TextEdit> = edits
        .iter()
        .filter(|e| e.start <= e.end && e.end <= source.len())
        .collect();
    // Sort stably by start offset so earlier-reported edits win on ties.
    sorted.sort_by_key(|e| e.start);

    let mut out = String::with_capacity(source.len());
    let mut cursor = 0usize;
    let mut applied = 0usize;

    for edit in sorted {
        if edit.start < cursor {
            // Overlapping edit — defer to a subsequent autofix pass.
            continue;
        }
        out.push_str(&source[cursor..edit.start]);
        out.push_str(&edit.replacement);
        cursor = edit.end;
        applied += 1;
    }

    out.push_str(&source[cursor..]);
    (out, applied)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applies_non_overlapping_edits_and_skips_overlaps() {
        let src = "focus:ring-2 focus:outline-none";
        let edits = vec![
            TextEdit {
                start: 13,
                end: 31,
                replacement: "focus-visible:outline-none".into(),
            },
            TextEdit {
                start: 0,
                end: 12,
                replacement: "focus-visible:ring-2".into(),
            },
            // Overlaps first edit; must be skipped safely.
            TextEdit {
                start: 0,
                end: 5,
                replacement: "NOPE".into(),
            },
        ];
        let (fixed, count) = apply_edits(src, &edits);
        assert_eq!(count, 2);
        assert_eq!(fixed, "focus-visible:ring-2 focus-visible:outline-none");
    }
}
