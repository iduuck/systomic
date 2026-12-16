use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::json;
use systomic_config::{ResolvedConfig, RuleSetting, RuleStatus, all_rules, find_by_legacy_name};
use systomic_rules::lint_project;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

/// Parse `expect-next-line:` annotations in an example file into `(relative_file:line, v1_rule_name)`.
fn expected_in_file(examples_root: &Path, file: &Path, rule_filter: &str) -> Vec<String> {
    let re = Regex::new(r"expect-next-line:\s*([^*}\n]+)").unwrap();
    let text = fs::read_to_string(file).unwrap();
    let rel = file.strip_prefix(examples_root).unwrap();
    let rel_str = rel.to_string_lossy().replace('\\', "/");

    let mut out = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let Some(caps) = re.captures(line) else {
            continue;
        };
        let raw_rules = caps[1].trim();
        for token in raw_rules.split(|c: char| c.is_whitespace() || c == ',') {
            let token = token.trim();
            if token.is_empty() {
                continue;
            }
            let bare = token.strip_prefix("systomic/").unwrap_or(token);
            let canonical = find_by_legacy_name(bare).map(|m| m.name).unwrap_or(bare);
            if canonical == rule_filter {
                out.push(format!("{rel_str}:{} {canonical}", idx + 2));
            }
        }
    }
    out
}

#[test]
fn implemented_rules_match_examples_directory() {
    let root = repo_root();
    let examples_root = root.join("examples");
    let rules_dir = examples_root.join("src/rules");
    let mut config = ResolvedConfig::default_recommended(examples_root.clone());
    // Enable suggestions too so every implemented rule (recommended + suggestions) is checked.
    for r in all_rules() {
        let options = if r.name == "prefer-component" {
            json!({ "replace": { "a": "Link" } })
        } else {
            json!({})
        };
        config.rules.insert(
            r.name.to_string(),
            RuleSetting {
                severity: r.default_severity,
                options,
            },
        );
    }

    let implemented: Vec<_> = all_rules()
        .iter()
        .filter(|r| r.status == RuleStatus::Implemented)
        .collect();
    assert!(
        !implemented.is_empty(),
        "at least one rule must be implemented"
    );

    for rule in implemented {
        let rule_folder = rules_dir.join(rule.legacy_name);
        assert!(
            rule_folder.is_dir(),
            "missing examples folder for {} at {}",
            rule.name,
            rule_folder.display()
        );

        let mut expected = Vec::new();
        for entry in fs::read_dir(&rule_folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                expected.extend(expected_in_file(&examples_root, &path, rule.name));
            }
        }
        assert!(
            !expected.is_empty(),
            "expected at least one diagnostic in {}",
            rule_folder.display()
        );
        expected.sort();

        let report = lint_project(&config, std::slice::from_ref(&rule_folder), false);
        let mut actual: Vec<String> = report
            .diagnostics
            .iter()
            .filter(|d| d.rule == rule.name)
            .map(|d| {
                let rel = d
                    .file
                    .strip_prefix(&examples_root)
                    .unwrap_or(&d.file)
                    .to_string_lossy()
                    .replace('\\', "/");
                format!("{rel}:{} {}", d.line, d.rule)
            })
            .collect();
        actual.sort();

        assert_eq!(
            actual, expected,
            "parity mismatch for rule `{}` (legacy `{}`)",
            rule.name, rule.legacy_name
        );
    }
}
