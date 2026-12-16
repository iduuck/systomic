use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use regex::Regex;

#[derive(Debug, Default)]
pub struct Suppressions {
    /// 1-based line number -> `None` (suppress all rules) or `Some(rule names)`.
    by_line: HashMap<usize, Option<HashSet<String>>>,
}

impl Suppressions {
    pub fn parse(source: &str) -> Self {
        if !source.contains("systomic-disable") {
            return Self::default();
        }
        static DIRECTIVE: OnceLock<Regex> = OnceLock::new();
        let re = DIRECTIVE.get_or_init(|| {
            Regex::new(r"systomic-disable(-next-line|-line)\b([^\r\n*]*)").unwrap()
        });

        let mut by_line: HashMap<usize, Option<HashSet<String>>> = HashMap::new();

        for (idx, line) in source.lines().enumerate() {
            let line_num = idx + 1;
            for caps in re.captures_iter(line) {
                let target_line = match &caps[1] {
                    "-next-line" => line_num + 1,
                    _ => line_num,
                };
                let rest = caps
                    .get(2)
                    .map(|m| m.as_str())
                    .unwrap_or("")
                    .split("--")
                    .next()
                    .unwrap_or("");
                let rules: Vec<String> = rest
                    .split(|c: char| c.is_whitespace() || c == ',' || c == '}')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.strip_prefix("systomic/").unwrap_or(s).to_string())
                    .collect();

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
        }

        Self { by_line }
    }

    pub fn is_suppressed(&self, line: usize, rule: &str) -> bool {
        match self.by_line.get(&line) {
            None => false,
            Some(None) => true,
            Some(Some(rules)) => rules.contains(rule),
        }
    }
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
";
        let s = Suppressions::parse(src);
        assert!(s.is_suppressed(2, "prefer-focus-visible"));
        assert!(!s.is_suppressed(2, "prefer-dvh"));
        assert!(s.is_suppressed(4, "anything"));
        assert!(s.is_suppressed(6, "prefer-focus-visible"));
    }
}
