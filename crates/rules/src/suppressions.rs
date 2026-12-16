use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use regex::Regex;

#[derive(Debug, Default)]
pub struct Suppressions {
    /// 1-based line number -> `None` (suppress all rules) or `Some(rule names)`.
    by_line: HashMap<usize, Option<HashSet<String>>>,
    /// Block ranges `[start_line, end_line]` -> `None` (all rules) or `Some(rule names)`.
    ranges: Vec<(usize, usize, Option<HashSet<String>>)>,
}

impl Suppressions {
    pub fn parse(source: &str) -> Self {
        if !source.contains("systomic-disable") {
            return Self::default();
        }
        static LINE_RE: OnceLock<Regex> = OnceLock::new();
        let line_re = LINE_RE.get_or_init(|| {
            Regex::new(r"systomic-disable(-next-line|-line)\b([^\r\n*]*)").unwrap()
        });
        static BLOCK_DISABLE_RE: OnceLock<Regex> = OnceLock::new();
        let block_disable_re = BLOCK_DISABLE_RE.get_or_init(|| {
            Regex::new(r"systomic-disable\b([^-][^\r\n*]*)?").unwrap()
        });
        static BLOCK_ENABLE_RE: OnceLock<Regex> = OnceLock::new();
        let block_enable_re = BLOCK_ENABLE_RE.get_or_init(|| {
            Regex::new(r"systomic-enable\b([^\r\n*]*)").unwrap()
        });

        let mut by_line: HashMap<usize, Option<HashSet<String>>> = HashMap::new();
        let mut ranges: Vec<(usize, usize, Option<HashSet<String>>)> = Vec::new();
        // Active open block disables: `None` means all rules, `Some(rule)` means a specific rule.
        let mut open_all: Option<usize> = None;
        let mut open_rules: HashMap<String, usize> = HashMap::new();
        let mut total_lines = 0usize;

        for (idx, line) in source.lines().enumerate() {
            let line_num = idx + 1;
            total_lines = line_num;

            if line.contains("systomic-disable-next-line") || line.contains("systomic-disable-line")
            {
                for caps in line_re.captures_iter(line) {
                    let target_line = match &caps[1] {
                        "-next-line" => line_num + 1,
                        _ => line_num,
                    };
                    let rules = parse_rule_list(caps.get(2).map_or("", |m| m.as_str()));
                    if rules.is_empty() {
                        by_line.insert(target_line, None);
                    } else {
                        match by_line.entry(target_line) {
                            std::collections::hash_map::Entry::Vacant(v) => {
                                v.insert(Some(rules.into_iter().collect()));
                            }
                            std::collections::hash_map::Entry::Occupied(mut o) => {
                                if let Some(set) = o.get_mut() {
                                    set.extend(rules);
                                }
                            }
                        }
                    }
                }
            } else if line.contains("systomic-disable") {
                for caps in block_disable_re.captures_iter(line) {
                    let rules = parse_rule_list(caps.get(1).map_or("", |m| m.as_str()));
                    if rules.is_empty() {
                        open_all.get_or_insert(line_num);
                    } else {
                        for r in rules {
                            open_rules.entry(r).or_insert(line_num);
                        }
                    }
                }
            }

            if line.contains("systomic-enable") {
                for caps in block_enable_re.captures_iter(line) {
                    let rules = parse_rule_list(caps.get(1).map_or("", |m| m.as_str()));
                    if rules.is_empty() {
                        if let Some(start) = open_all.take() {
                            ranges.push((start, line_num, None));
                        }
                        for (r, start) in open_rules.drain() {
                            let mut set = HashSet::new();
                            set.insert(r);
                            ranges.push((start, line_num, Some(set)));
                        }
                    } else {
                        for r in rules {
                            if let Some(start) = open_rules.remove(&r) {
                                let mut set = HashSet::new();
                                set.insert(r);
                                ranges.push((start, line_num, Some(set)));
                            }
                        }
                    }
                }
            }
        }

        // Unclosed block disables suppress until EOF.
        let eof = total_lines.max(1);
        if let Some(start) = open_all {
            ranges.push((start, eof, None));
        }
        for (r, start) in open_rules {
            let mut set = HashSet::new();
            set.insert(r);
            ranges.push((start, eof, Some(set)));
        }

        Self { by_line, ranges }
    }

    pub fn is_suppressed(&self, line: usize, rule: &str) -> bool {
        if let Some(entry) = self.by_line.get(&line) {
            match entry {
                None => return true,
                Some(rules) if rules.contains(rule) => return true,
                _ => {}
            }
        }
        for (start, end, rules) in &self.ranges {
            if line >= *start && line <= *end {
                match rules {
                    None => return true,
                    Some(set) if set.contains(rule) => return true,
                    _ => {}
                }
            }
        }
        false
    }
}

fn parse_rule_list(raw: &str) -> Vec<String> {
    let rest = raw.split("--").next().unwrap_or("");
    rest.split(|c: char| c.is_whitespace() || c == ',' || c == '}')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.strip_prefix("systomic/").unwrap_or(s).to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_js_jsx_and_css_disable_comments() {
        let src = "\
// systomic-disable-next-line prefer-focus-visible
<button className=\"focus:ring-2\" />
{/* systomic-disable-next-line */}
<button className=\"focus:ring-2\" />
/* systomic-disable-next-line prefer-focus-visible -- intentional */
.btn:focus { outline: none; }
/* systomic-disable no-hardcoded-values -- custom geometry */
const a = \"border-l-[1.5px]\";
const b = \"border-b-[1.5px]\";
/* systomic-enable no-hardcoded-values */
const c = \"border-t-[1.5px]\";
";
        let s = Suppressions::parse(src);
        assert!(s.is_suppressed(2, "prefer-focus-visible"));
        assert!(!s.is_suppressed(2, "prefer-dvh"));
        assert!(s.is_suppressed(4, "anything"));
        assert!(s.is_suppressed(6, "prefer-focus-visible"));
        assert!(s.is_suppressed(8, "no-hardcoded-values"));
        assert!(s.is_suppressed(9, "no-hardcoded-values"));
        assert!(!s.is_suppressed(8, "prefer-focus-visible"));
        assert!(!s.is_suppressed(11, "no-hardcoded-values"));
    }
}
