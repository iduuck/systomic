use std::collections::HashMap;
use std::sync::OnceLock;

use oxc_ast::Comment;
use regex::Regex;

/// Policy for one component prop derived from `@systomic-allow` / `@systomic-disallow`.
#[derive(Debug, Clone, Default)]
pub struct PropPolicy {
    /// Values of `@systomic-allow`, or `None` without such a line (everything is allowed).
    pub allow: Option<Vec<String>>,
    /// Values of `@systomic-disallow`.
    pub disallow: Vec<String>,
}

pub type Policy = HashMap<String, PropPolicy>;

/// `@systomic-replaces` exception (`type=hidden` or `prop=value`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplaceException {
    pub prop: String,
    pub value: String,
}

fn policy_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"@systomic-(allow|disallow)\s+([\w:-]+)([^\n]*)").unwrap())
}

fn child_policy_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"@systomic-child-(allow|disallow)\s+([\w.|-]+)\s+([\w:-]+)([^\n]*)").unwrap()
    })
}

fn element_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$").unwrap())
}

fn placement_class_res() -> &'static [Regex] {
    static RES: OnceLock<Vec<Regex>> = OnceLock::new();
    RES.get_or_init(|| {
        vec![
            Regex::new(r"^m[xytrblse]?-").unwrap(),
            Regex::new(r"^(static|fixed|absolute|relative|sticky)$").unwrap(),
            Regex::new(r"^(inset|inset-x|inset-y|inset-s|inset-e|top|right|bottom|left|start|end)-").unwrap(),
            Regex::new(r"^z-").unwrap(),
            Regex::new(r"^(self|justify-self|place-self)-").unwrap(),
            Regex::new(r"^order-").unwrap(),
            Regex::new(r"^(col|row)-(span|start|end)-").unwrap(),
            Regex::new(r"^(col|row)-(auto|span-full)$").unwrap(),
            Regex::new(r"^(grow|shrink)(-\d+)?$").unwrap(),
            Regex::new(r"^basis-").unwrap(),
            Regex::new(r"^flex-(1|auto|initial|none)$").unwrap(),
            Regex::new(r"^(hidden|block|inline-block|inline|contents)$").unwrap(),
        ]
    })
}

fn sizing_class_res() -> &'static [Regex] {
    static RES: OnceLock<Vec<Regex>> = OnceLock::new();
    RES.get_or_init(|| {
        vec![
            Regex::new(r"^(w|h|size|min-w|min-h|max-w|max-h)-").unwrap(),
            Regex::new(r"^aspect-").unwrap(),
        ]
    })
}

fn placement_style_res() -> &'static [Regex] {
    static RES: OnceLock<Vec<Regex>> = OnceLock::new();
    RES.get_or_init(|| {
        vec![
            Regex::new(r"^margin").unwrap(),
            Regex::new(r"^(position|zIndex|order|display)$").unwrap(),
            Regex::new(r"^(inset|top|right|bottom|left)").unwrap(),
            Regex::new(r"^(alignSelf|justifySelf|placeSelf)$").unwrap(),
            Regex::new(r"^grid(Area|Column|Row)").unwrap(),
            Regex::new(r"^flex(Grow|Shrink|Basis)?$").unwrap(),
        ]
    })
}

fn sizing_style_res() -> &'static [Regex] {
    static RES: OnceLock<Vec<Regex>> = OnceLock::new();
    RES.get_or_init(|| {
        vec![
            Regex::new(r"(?i)^(min|max)?(Width|Height|InlineSize|BlockSize)$").unwrap(),
            Regex::new(r"^aspectRatio$").unwrap(),
        ]
    })
}

/// Content of the block comment directly above `offset` (only whitespace in between).
pub fn comment_above<'a>(source: &'a str, comments: &[Comment], offset: u32) -> Option<&'a str> {
    let mut best: Option<&Comment> = None;
    for comment in comments {
        if comment.span.end <= offset
            && best.is_none_or(|b| comment.span.end > b.span.end)
        {
            best = Some(comment);
        }
    }
    let best = best?;
    if !best.is_block() {
        return None;
    }
    let between = source.get(best.span.end as usize..offset as usize)?;
    if !between.trim().is_empty() {
        return None;
    }
    let content_span = best.content_span();
    source.get(content_span.start as usize..content_span.end as usize)
}

/// Parse `@systomic-allow` / `@systomic-disallow` directives from a comment body.
pub fn parse_policy(comment: &str) -> Policy {
    let mut policy: Policy = HashMap::new();
    for caps in policy_tag_re().captures_iter(comment) {
        let kind = &caps[1];
        let prop = caps[2].to_string();
        let rest = caps.get(3).map_or("", |m| m.as_str());
        let cleaned = rest.split("*/").next().unwrap_or(rest);
        let values: Vec<String> = cleaned
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();
        let entry = policy.entry(prop).or_default();
        if kind == "allow" {
            entry.allow.get_or_insert_with(Vec::new).extend(values);
        } else {
            entry.disallow.extend(values);
        }
    }
    policy
}

/// Policies a parent sets for components inside it, from `@systomic-child-allow` /
/// `@systomic-child-disallow <Child|Child> <prop> <values...>`. Keyed by child component name.
pub type ChildPolicies = HashMap<String, Policy>;

/// Parse `@systomic-child-allow` / `@systomic-child-disallow` directives from a comment body.
pub fn parse_child_policies(comment: &str) -> ChildPolicies {
    let mut out: ChildPolicies = HashMap::new();
    for caps in child_policy_tag_re().captures_iter(comment) {
        let kind = &caps[1];
        let prop = &caps[3];
        let rest = caps.get(4).map_or("", |m| m.as_str());
        let cleaned = rest.split("*/").next().unwrap_or(rest);
        let values: Vec<String> = cleaned
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();
        for child in caps[2].split('|').map(str::trim).filter(|s| !s.is_empty()) {
            let entry = out
                .entry(child.to_string())
                .or_default()
                .entry(prop.to_string())
                .or_default();
            if kind == "allow" {
                entry.allow.get_or_insert_with(Vec::new).extend(values.iter().cloned());
            } else {
                entry.disallow.extend(values.iter().cloned());
            }
        }
    }
    out
}

pub fn forbids_prop(rule: &PropPolicy) -> bool {
    if let Some(allow) = &rule.allow {
        if allow.is_empty() || allow.iter().any(|v| v == "none") {
            return true;
        }
    }
    rule.disallow.iter().any(|v| v == "*")
}

pub fn allows_all(rule: &PropPolicy) -> bool {
    let allow_ok = match &rule.allow {
        None => true,
        Some(list) => list.iter().any(|v| v == "*"),
    };
    allow_ok && rule.disallow.iter().all(|v| v == "none")
}

pub fn describe_policy(rule: &PropPolicy) -> String {
    let list = |values: &[String]| -> String {
        values
            .iter()
            .map(|v| format!("`{v}`"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let allow = rule
        .allow
        .as_ref()
        .filter(|a| !a.iter().any(|v| v == "*"))
        .map(|a| list(a));
    let disallow: Vec<String> = rule
        .disallow
        .iter()
        .filter(|v| v.as_str() != "none")
        .cloned()
        .collect();
    if disallow.is_empty() {
        return allow.unwrap_or_else(|| "anything".to_string());
    }
    match allow {
        Some(a) => format!("{a} but not {}", list(&disallow)),
        None => format!("anything but {}", list(&disallow)),
    }
}

/// Simple wildcard glob match where `*` matches zero or more characters.
pub fn glob_matches(pattern: &str, input: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if !pattern.contains('*') {
        return pattern == input;
    }
    let parts: Vec<&str> = pattern.split('*').collect();
    let mut pos = 0usize;
    let first = parts[0];
    if !first.is_empty() {
        if !input.starts_with(first) {
            return false;
        }
        pos = first.len();
    }
    let last = parts[parts.len() - 1];
    let middle = &parts[1..parts.len() - 1];
    let end_limit = if !last.is_empty() {
        if !input.ends_with(last) || input.len() < pos + last.len() {
            return false;
        }
        input.len() - last.len()
    } else {
        input.len()
    };
    for part in middle {
        if part.is_empty() {
            continue;
        }
        let Some(found) = input[pos..end_limit].find(part) else {
            return false;
        };
        pos += found + part.len();
    }
    true
}

fn match_class_value(value: &str, utility: &str) -> bool {
    match value {
        "placement" => placement_class_res().iter().any(|re| re.is_match(utility)),
        "sizing" => sizing_class_res().iter().any(|re| re.is_match(utility)),
        "layout" => {
            placement_class_res().iter().any(|re| re.is_match(utility))
                || sizing_class_res().iter().any(|re| re.is_match(utility))
        }
        _ => glob_matches(value, utility),
    }
}

fn match_style_value(value: &str, prop: &str) -> bool {
    match value {
        "placement" => placement_style_res().iter().any(|re| re.is_match(prop)),
        "sizing" => sizing_style_res().iter().any(|re| re.is_match(prop)),
        "layout" => {
            placement_style_res().iter().any(|re| re.is_match(prop))
                || sizing_style_res().iter().any(|re| re.is_match(prop))
        }
        _ => glob_matches(value, prop),
    }
}

pub fn policy_matches_class(rule: &PropPolicy, utility: &str) -> bool {
    let allowed = match &rule.allow {
        None => true,
        Some(list) => list.iter().any(|v| {
            if v == "*" {
                true
            } else if v == "none" {
                false
            } else {
                match_class_value(v, utility)
            }
        }),
    };
    if !allowed {
        return false;
    }
    let disallowed = rule.disallow.iter().any(|v| {
        if v == "*" {
            true
        } else if v == "none" {
            false
        } else {
            match_class_value(v, utility)
        }
    });
    !disallowed
}

pub fn policy_matches_style(rule: &PropPolicy, prop: &str) -> bool {
    let allowed = match &rule.allow {
        None => true,
        Some(list) => list.iter().any(|v| {
            if v == "*" {
                true
            } else if v == "none" {
                false
            } else {
                match_style_value(v, prop)
            }
        }),
    };
    if !allowed {
        return false;
    }
    let disallowed = rule.disallow.iter().any(|v| {
        if v == "*" {
            true
        } else if v == "none" {
            false
        } else {
            match_style_value(v, prop)
        }
    });
    !disallowed
}

pub fn policy_matches_literal(rule: &PropPolicy, value: &str) -> bool {
    let allowed = match &rule.allow {
        None => true,
        Some(list) => list.iter().any(|v| {
            if v == "*" {
                true
            } else if v == "none" {
                false
            } else {
                glob_matches(v, value)
            }
        }),
    };
    if !allowed {
        return false;
    }
    let disallowed = rule.disallow.iter().any(|v| {
        if v == "*" {
            true
        } else if v == "none" {
            false
        } else {
            glob_matches(v, value)
        }
    });
    !disallowed
}

/// Whether `comment` contains a standalone tag like `@systomic-overlay`.
pub fn comment_has_tag(comment: &str, tag: &str) -> bool {
    let bytes = comment.as_bytes();
    let mut start = 0;
    while let Some(rel) = comment[start..].find(tag) {
        let end = start + rel + tag.len();
        let next_is_word = bytes
            .get(end)
            .is_some_and(|&b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if !next_is_word {
            return true;
        }
        start = end;
    }
    false
}

/// Extract raw lines following a tag like `@systomic-icons ...` or `@systomic-replaces ...`.
pub fn comment_tag_lines(comment: &str, tag: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let bytes = comment.as_bytes();
    let mut start = 0;
    while let Some(rel) = comment[start..].find(tag) {
        let end = start + rel + tag.len();
        let next_is_word = bytes
            .get(end)
            .is_some_and(|&b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if !next_is_word {
            let line_rest = comment[end..].split('\n').next().unwrap_or("");
            let cleaned = line_rest.split("*/").next().unwrap_or(line_rest).trim();
            if !cleaned.is_empty() {
                lines.push(cleaned.to_string());
            }
        }
        start = end;
    }
    lines
}

/// Extract whitespace/comma-separated values from all occurrences of a tag (e.g. `@systomic-parts`, `@systomic-inside`).
pub fn comment_tag_values(comment: &str, tag: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in comment_tag_lines(comment, tag) {
        let stripped = line.trim_start_matches(|c: char| c.is_whitespace() || c == '*');
        for tok in stripped.split(|c: char| c.is_whitespace() || c == ',') {
            if !tok.is_empty() {
                out.push(tok.to_string());
            }
        }
    }
    out
}

/// Parse `hidden` -> `type=hidden` or `rel=noopener` -> `rel=noopener`.
pub fn parse_replace_exception(raw: &str) -> Option<ReplaceException> {
    let value = raw.trim();
    if value.is_empty() {
        return None;
    }
    if let Some((prop, val)) = value.split_once('=') {
        let prop = prop.trim();
        if prop.is_empty() {
            return None;
        }
        Some(ReplaceException {
            prop: prop.to_string(),
            value: val.trim().to_string(),
        })
    } else {
        Some(ReplaceException {
            prop: "type".to_string(),
            value: value.to_string(),
        })
    }
}

/// Parse one `@systomic-replaces` line into `(tags, except)`.
pub fn parse_replaces_line(line: &str) -> (Vec<String>, Vec<ReplaceException>) {
    let mut tags = Vec::new();
    let mut except = Vec::new();
    for token in line.split_whitespace() {
        if let Some(rest) = token.strip_prefix("except:") {
            for raw in rest.split(',') {
                if let Some(ex) = parse_replace_exception(raw) {
                    except.push(ex);
                }
            }
            continue;
        }
        let tag = token.trim_end_matches(',');
        if element_tag_re().is_match(tag) {
            tags.push(tag.to_string());
        }
    }
    (tags, except)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_child_policies_per_child() {
        let comment = "*\n * @systomic-child-allow Button|AlertDialogAction size 28\n * @systomic-child-disallow Button className sizing\n * @systomic-child-allow Button size 24 */";
        let policies = parse_child_policies(comment);
        assert_eq!(policies.len(), 2);
        let button = &policies["Button"];
        assert_eq!(button["size"].allow, Some(vec!["28".to_string(), "24".to_string()]));
        assert_eq!(button["className"].allow, None);
        assert_eq!(button["className"].disallow, vec!["sizing".to_string()]);
        assert_eq!(policies["AlertDialogAction"]["size"].allow, Some(vec!["28".to_string()]));
    }

    #[test]
    fn child_tags_are_not_read_as_own_policy() {
        let comment = "* @systomic-child-allow Button size 28 */";
        assert!(parse_policy(comment).is_empty());
        assert!(parse_child_policies("* @systomic-allow size 28 */").is_empty());
    }
}
