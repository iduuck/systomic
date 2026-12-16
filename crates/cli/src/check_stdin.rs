use std::collections::HashMap;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use systomic_config::{ResolvedConfig, RuleSetting, Severity, find_by_legacy_name};
use systomic_project::FileKind;
use systomic_rules::{Diagnostic, lint_and_fix_source, lint_source};

#[derive(Debug, Deserialize)]
struct BatchRequest {
    cases: Vec<BatchCase>,
}

#[derive(Debug, Deserialize)]
struct BatchRuleSpec {
    severity: String,
    #[serde(default)]
    options: Value,
}

#[derive(Debug, Deserialize)]
struct BatchCase {
    id: usize,
    filename: String,
    code: String,
    #[serde(default)]
    rule: Option<String>,
    #[serde(default)]
    rules: Option<HashMap<String, BatchRuleSpec>>,
    #[serde(default)]
    options: Value,
    #[serde(default)]
    settings: Value,
    #[serde(default)]
    fix: bool,
}

#[derive(Debug, Serialize)]
struct BatchResponse {
    results: Vec<BatchResult>,
}

#[derive(Debug, Serialize)]
struct BatchResult {
    id: usize,
    diagnostics: Vec<Diagnostic>,
    output: Option<String>,
}

fn find_package_root(path: &Path) -> PathBuf {
    let mut cur = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let fallback = cur.clone();
    loop {
        if cur.join("package.json").is_file() {
            return cur;
        }
        if !cur.pop() {
            return fallback;
        }
    }
}

fn apply_settings_to_config(cfg: &mut ResolvedConfig, settings: &Value) {
    let sys = settings.get("systomic").unwrap_or(settings);
    let Some(obj) = sys.as_object() else {
        return;
    };
    if let Some(arr) = obj.get("stylesheets").and_then(|v| v.as_array()) {
        cfg.styling.stylesheets = arr
            .iter()
            .filter_map(|v| v.as_str().map(ToString::to_string))
            .collect();
    }
    if let Some(arr) = obj
        .get("attributes")
        .or_else(|| obj.get("classAttributes"))
        .and_then(|v| v.as_array())
    {
        cfg.styling.class_attributes = arr
            .iter()
            .filter_map(|v| v.as_str().map(ToString::to_string))
            .collect();
    }
    if let Some(arr) = obj
        .get("callees")
        .or_else(|| obj.get("classHelpers"))
        .and_then(|v| v.as_array())
    {
        cfg.styling.class_helpers = arr
            .iter()
            .filter_map(|v| v.as_str().map(ToString::to_string))
            .collect();
    }
    if let Some(arr) = obj.get("styleAttributes").and_then(|v| v.as_array()) {
        cfg.styling.style_attributes = arr
            .iter()
            .filter_map(|v| v.as_str().map(ToString::to_string))
            .collect();
    }
    if let Some(arr) = obj.get("overlays").and_then(|v| v.as_array()) {
        cfg.overlays.include = arr
            .iter()
            .filter_map(|v| v.as_str().map(ToString::to_string))
            .collect();
    }
    if let Some(arr) = obj.get("ignoreOverlays").and_then(|v| v.as_array()) {
        cfg.overlays.exclude = arr
            .iter()
            .filter_map(|v| v.as_str().map(ToString::to_string))
            .collect();
    }
    if let Some(alias) = obj
        .get("alias")
        .or_else(|| obj.get("resolve").and_then(|r| r.get("alias")))
        .and_then(|v| v.as_object())
    {
        for (k, v) in alias {
            if let Some(s) = v.as_str() {
                cfg.resolve.alias.insert(k.clone(), s.to_string());
            }
        }
    }
    if let Some(pkgs) = obj
        .get("packages")
        .or_else(|| obj.get("resolve").and_then(|r| r.get("packages")))
        .and_then(|v| v.as_array())
    {
        cfg.resolve.packages = Some(
            pkgs.iter()
                .filter_map(|v| v.as_str().map(ToString::to_string))
                .collect(),
        );
    }
    if let Some(conds) = obj
        .get("conditions")
        .or_else(|| obj.get("resolve").and_then(|r| r.get("conditions")))
        .and_then(|v| v.as_array())
    {
        cfg.resolve.conditions = conds
            .iter()
            .filter_map(|v| v.as_str().map(ToString::to_string))
            .collect();
    }
}

fn kind_for_filename(path: &Path) -> FileKind {
    match path.extension().and_then(|e| e.to_str()) {
        Some("css") => FileKind::Css,
        Some("scss") => FileKind::Scss,
        Some("astro" | "vue" | "svelte" | "html") => FileKind::EmbeddedHtml,
        _ => FileKind::Js,
    }
}

pub fn run_check_stdin() -> ExitCode {
    let mut input = String::new();
    if let Err(err) = io::stdin().read_to_string(&mut input) {
        eprintln!("failed to read stdin: {err}");
        return ExitCode::from(2);
    }

    let req: BatchRequest = match serde_json::from_str(&input) {
        Ok(r) => r,
        Err(err) => {
            eprintln!("invalid batch JSON on stdin: {err}");
            return ExitCode::from(2);
        }
    };

    let mut results: Vec<BatchResult> = req
        .cases
        .into_par_iter()
        .map(|case| {
            let path = PathBuf::from(&case.filename);
            let root_dir = if path.is_absolute() {
                find_package_root(&path)
            } else {
                std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
            };
            let rel_path = path
                .strip_prefix(&root_dir)
                .map(Path::to_path_buf)
                .unwrap_or_else(|_| path.clone());

            let mut cfg = ResolvedConfig::default_recommended(root_dir);
            cfg.rules.clear();
            if let Some(rules_map) = case.rules {
                for (rule_name, spec) in rules_map {
                    let bare = rule_name.strip_prefix("systomic/").unwrap_or(&rule_name);
                    let canonical = find_by_legacy_name(bare).map(|m| m.name).unwrap_or(bare);
                    let severity = match spec.severity.as_str() {
                        "warn" | "warning" => Severity::Warn,
                        "off" => Severity::Off,
                        _ => Severity::Error,
                    };
                    let options = if spec.options.is_object() {
                        spec.options
                    } else {
                        Value::Object(Default::default())
                    };
                    cfg.rules.insert(
                        canonical.to_string(),
                        RuleSetting { severity, options },
                    );
                }
            } else if let Some(rule_name) = case.rule {
                let bare = rule_name.strip_prefix("systomic/").unwrap_or(&rule_name);
                let canonical = find_by_legacy_name(bare).map(|m| m.name).unwrap_or(bare);
                let options = if case.options.is_object() {
                    case.options
                } else {
                    Value::Object(Default::default())
                };
                cfg.rules.insert(
                    canonical.to_string(),
                    RuleSetting {
                        severity: Severity::Error,
                        options,
                    },
                );
            }
            apply_settings_to_config(&mut cfg, &case.settings);

            let kind = kind_for_filename(&path);
            if case.fix {
                // First capture initial diagnostics (before fix), then apply autofix
                let initial_diags = lint_source(&path, &rel_path, kind, &case.code, &cfg);
                let (_remaining, output) =
                    lint_and_fix_source(&path, &rel_path, kind, &case.code, &cfg);
                BatchResult {
                    id: case.id,
                    diagnostics: initial_diags,
                    output,
                }
            } else {
                let diagnostics = lint_source(&path, &rel_path, kind, &case.code, &cfg);
                BatchResult {
                    id: case.id,
                    diagnostics,
                    output: None,
                }
            }
        })
        .collect();

    results.sort_by_key(|r| r.id);
    let resp = BatchResponse { results };
    println!(
        "{}",
        serde_json::to_string(&resp).expect("serialize batch response")
    );
    ExitCode::SUCCESS
}
