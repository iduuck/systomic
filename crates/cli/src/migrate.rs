use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::OnceLock;

use ignore::WalkBuilder;
use regex::Regex;
use serde_json::{Map, Value, json};
use systomic_config::{Severity, find_by_legacy_name, find_rule};

#[derive(Debug, Clone)]
pub struct MigrateArgs {
    pub from: Option<PathBuf>,
    pub stylelint: Option<PathBuf>,
    pub output: PathBuf,
    pub dry_run: bool,
    pub force: bool,
    pub clean_oxlint: bool,
    pub comments: bool,
}

#[derive(Debug, Default)]
pub struct MigrateResult {
    pub generated_config: Value,
    pub oxlint_source: Option<PathBuf>,
    pub stylelint_source: Option<PathBuf>,
    pub cleaned_oxlint: Option<Value>,
    pub migrated_rules: usize,
    pub renamed_rules: Vec<(String, String)>,
    pub migrated_overrides: usize,
    pub notes: Vec<String>,
    pub comment_files_updated: usize,
    pub comment_lines_rewritten: usize,
}

const OXLINT_CANDIDATES: &[&str] = &[".oxlintrc.json", ".oxlintrc.jsonc", "oxlintrc.json"];
const STYLELINT_JSON_CANDIDATES: &[&str] = &[".stylelintrc.json", ".stylelintrc", "stylelint.config.json"];
const STYLELINT_JS_CANDIDATES: &[&str] = &[
    "stylelint.config.mjs",
    "stylelint.config.js",
    "stylelint.config.cjs",
    ".stylelintrc.mjs",
    ".stylelintrc.js",
    ".stylelintrc.cjs",
];

pub fn run_migrate(args: MigrateArgs) -> ExitCode {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    match execute_migrate(&cwd, &args) {
        Ok(res) => {
            let pretty = serde_json::to_string_pretty(&res.generated_config)
                .expect("serialize generated systomic.json");
            let out_path = if args.output.is_absolute() {
                args.output.clone()
            } else {
                cwd.join(&args.output)
            };

            if args.dry_run {
                println!("--- {} (dry-run) ---\n{pretty}\n", args.output.display());
            } else {
                if out_path.exists() && !args.force {
                    eprintln!(
                        "{} already exists (pass --force to overwrite or --dry-run to preview)",
                        args.output.display()
                    );
                    return ExitCode::from(1);
                }
                if let Err(err) = fs::write(&out_path, format!("{pretty}\n")) {
                    eprintln!("failed to write {}: {err}", out_path.display());
                    return ExitCode::from(1);
                }
                println!("Wrote {}", args.output.display());
            }

            if let Some(src) = &res.oxlint_source {
                println!("  Source Oxlint config: {}", display_rel(&cwd, src));
            }
            if let Some(src) = &res.stylelint_source {
                println!("  Source Stylelint config: {}", display_rel(&cwd, src));
            }
            println!(
                "  Migrated {} rule setting(s), {} override block(s)",
                res.migrated_rules, res.migrated_overrides
            );
            if !res.renamed_rules.is_empty() {
                println!("  Renamed rules:");
                for (old, new) in &res.renamed_rules {
                    println!("    {old} -> {new}");
                }
            }
            if args.clean_oxlint {
                if let (Some(src), Some(cleaned)) = (&res.oxlint_source, &res.cleaned_oxlint) {
                    let cleaned_str = format!(
                        "{}\n",
                        serde_json::to_string_pretty(cleaned).expect("serialize cleaned oxlint")
                    );
                    if args.dry_run {
                        println!(
                            "--- {} (cleaned, dry-run) ---\n{cleaned_str}",
                            display_rel(&cwd, src)
                        );
                    } else if let Err(err) = fs::write(src, cleaned_str) {
                        eprintln!("failed to update {}: {err}", src.display());
                        return ExitCode::from(1);
                    } else {
                        println!("  Cleaned systomic entries from {}", display_rel(&cwd, src));
                    }
                }
            }
            if args.comments {
                let verb = if args.dry_run {
                    "Would rewrite"
                } else {
                    "Rewrote"
                };
                println!(
                    "  {verb} {} disable comment(s) across {} file(s)",
                    res.comment_lines_rewritten, res.comment_files_updated
                );
            }
            for note in &res.notes {
                println!("  Note: {note}");
            }
            ExitCode::SUCCESS
        }
        Err(msg) => {
            eprintln!("systomic migrate error: {msg}");
            ExitCode::from(1)
        }
    }
}

fn display_rel(cwd: &Path, path: &Path) -> String {
    path.strip_prefix(cwd)
        .unwrap_or(path)
        .display()
        .to_string()
}

pub fn execute_migrate(cwd: &Path, args: &MigrateArgs) -> Result<MigrateResult, String> {
    let mut res = MigrateResult::default();

    let oxlint_path = match &args.from {
        Some(p) => {
            let full = if p.is_absolute() {
                p.clone()
            } else {
                cwd.join(p)
            };
            if !full.is_file() {
                return Err(format!("Oxlint config not found at {}", full.display()));
            }
            Some(full)
        }
        None => OXLINT_CANDIDATES
            .iter()
            .map(|c| cwd.join(c))
            .find(|p| p.is_file()),
    };

    let stylelint_path = match &args.stylelint {
        Some(p) => {
            let full = if p.is_absolute() {
                p.clone()
            } else {
                cwd.join(p)
            };
            if !full.is_file() {
                return Err(format!("Stylelint config not found at {}", full.display()));
            }
            Some(full)
        }
        None => STYLELINT_JSON_CANDIDATES
            .iter()
            .chain(STYLELINT_JS_CANDIDATES.iter())
            .map(|c| cwd.join(c))
            .find(|p| p.is_file()),
    };

    if oxlint_path.is_none() && stylelint_path.is_none() {
        return Err(
            "no .oxlintrc.json(c) or Stylelint config found in this directory (pass --from <path>)"
                .to_string(),
        );
    }

    let mut extends: Vec<String> = Vec::new();
    let mut ignore: Vec<String> = Vec::new();
    let mut styling = Map::new();
    let mut resolve = Map::new();
    let mut overlays = Map::new();
    let mut rules: BTreeMap<String, Value> = BTreeMap::new();
    let mut overrides: Vec<Value> = Vec::new();
    let mut renamed_set: BTreeMap<String, String> = BTreeMap::new();

    if let Some(ref ox_path) = oxlint_path {
        res.oxlint_source = Some(ox_path.clone());
        let text = fs::read_to_string(ox_path)
            .map_err(|e| format!("failed to read {}: {e}", ox_path.display()))?;
        let mut ox_val = jsonc_parser::parse_to_serde_value::<Value>(&text, &Default::default())
            .map_err(|e| format!("failed to parse JSONC in {}: {e}", ox_path.display()))?;
        if ox_val.is_null() {
            ox_val = json!({});
        }
        let Some(ox_obj) = ox_val.as_object_mut() else {
            return Err(format!("{} must contain a JSON object", ox_path.display()));
        };

        // 1. Extends
        if let Some(ext) = ox_obj.get("extends") {
            let list: Vec<String> = match ext {
                Value::String(s) => vec![s.clone()],
                Value::Array(arr) => arr
                    .iter()
                    .filter_map(|v| v.as_str().map(ToString::to_string))
                    .collect(),
                _ => Vec::new(),
            };
            for item in &list {
                if is_systomic_recommended_extend(item) && !extends.iter().any(|e| e == "recommended")
                {
                    extends.push("recommended".to_string());
                } else if is_systomic_suggestions_extend(item)
                    && !extends.iter().any(|e| e == "suggestions")
                {
                    extends.push("suggestions".to_string());
                }
            }
        }

        // 1b. ignorePatterns -> ignore
        if let Some(arr) = ox_obj.get("ignorePatterns").and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(pat) = item.as_str() {
                    if !ignore.iter().any(|s| s == pat) {
                        ignore.push(pat.to_string());
                    }
                }
            }
        }

        // 2. settings.systomic
        if let Some(sys) = ox_obj
            .get("settings")
            .and_then(|s| s.get("systomic"))
            .and_then(|s| s.as_object())
        {
            migrate_settings(sys, &mut styling, &mut resolve, &mut overlays, &mut res.notes);
        }

        // 3. rules
        if let Some(ox_rules) = ox_obj.get("rules").and_then(|r| r.as_object()) {
            for (key, val) in ox_rules {
                let Some(bare) = key.strip_prefix("systomic/") else {
                    continue;
                };
                let v1_name = map_rule_name(bare, &mut renamed_set, &mut res.notes);
                if let Some(entry) = convert_oxlint_rule_entry(val) {
                    rules.insert(v1_name, entry);
                    res.migrated_rules += 1;
                }
            }
        }

        // 4. overrides
        if let Some(ox_overrides) = ox_obj.get("overrides").and_then(|o| o.as_array()) {
            for ov in ox_overrides {
                let Some(ov_obj) = ov.as_object() else {
                    continue;
                };
                let Some(files) = ov_obj.get("files").and_then(|f| f.as_array()) else {
                    continue;
                };
                let Some(ov_rules) = ov_obj.get("rules").and_then(|r| r.as_object()) else {
                    continue;
                };
                let mut migrated_ov_rules = Map::new();
                for (key, val) in ov_rules {
                    let Some(bare) = key.strip_prefix("systomic/") else {
                        continue;
                    };
                    let v1_name = map_rule_name(bare, &mut renamed_set, &mut res.notes);
                    if let Some(entry) = convert_oxlint_rule_entry(val) {
                        migrated_ov_rules.insert(v1_name, entry);
                        res.migrated_rules += 1;
                    }
                }
                if !migrated_ov_rules.is_empty() {
                    overrides.push(json!({
                        "files": files,
                        "rules": Value::Object(migrated_ov_rules),
                    }));
                    res.migrated_overrides += 1;
                }
            }
        }

        if args.clean_oxlint {
            clean_oxlint_object(ox_obj);
            res.cleaned_oxlint = Some(Value::Object(ox_obj.clone()));
        }
    }

    // 5. Stylelint config (JSON/JSONC parsed directly; JS/MJS/CJS noted for manual review)
    if let Some(ref sl_path) = stylelint_path {
        res.stylelint_source = Some(sl_path.clone());
        let is_json = matches!(
            sl_path.extension().and_then(|e| e.to_str()),
            Some("json" | "jsonc") | None
        );
        if is_json {
            let text = fs::read_to_string(sl_path)
                .map_err(|e| format!("failed to read {}: {e}", sl_path.display()))?;
            if let Ok(sl_val) =
                jsonc_parser::parse_to_serde_value::<Value>(&text, &Default::default())
            {
                if let Some(sl_obj) = sl_val.as_object() {
                    if let Some(sl_rules) = sl_obj.get("rules").and_then(|r| r.as_object()) {
                        for (key, val) in sl_rules {
                            let Some(bare) = key.strip_prefix("systomic/") else {
                                continue;
                            };
                            let v1_name = map_rule_name(bare, &mut renamed_set, &mut res.notes);
                            if let std::collections::btree_map::Entry::Vacant(slot) =
                                rules.entry(v1_name)
                            {
                                if let Some(entry) = convert_stylelint_rule_entry(slot.key(), val) {
                                    slot.insert(entry);
                                    res.migrated_rules += 1;
                                }
                            }
                        }
                    }
                    if let Some(sl_overrides) = sl_obj.get("overrides").and_then(|o| o.as_array()) {
                        for ov in sl_overrides {
                            let Some(ov_obj) = ov.as_object() else {
                                continue;
                            };
                            let Some(files) = ov_obj.get("files").and_then(|f| f.as_array()) else {
                                continue;
                            };
                            let Some(ov_rules) = ov_obj.get("rules").and_then(|r| r.as_object())
                            else {
                                continue;
                            };
                            let mut migrated_ov_rules = Map::new();
                            for (key, val) in ov_rules {
                                let Some(bare) = key.strip_prefix("systomic/") else {
                                    continue;
                                };
                                let v1_name = map_rule_name(bare, &mut renamed_set, &mut res.notes);
                                if let Some(entry) = convert_stylelint_rule_entry(&v1_name, val) {
                                    migrated_ov_rules.insert(v1_name, entry);
                                    res.migrated_rules += 1;
                                }
                            }
                            if !migrated_ov_rules.is_empty() {
                                overrides.push(json!({
                                    "files": files,
                                    "rules": Value::Object(migrated_ov_rules),
                                }));
                                res.migrated_overrides += 1;
                            }
                        }
                    }
                }
            }
        } else {
            res.notes.push(format!(
                "Found JS Stylelint config ({}). Systomic v1 lints CSS/SCSS/<style> natively — remove `systomic/stylelint` from that file and copy any custom CSS rule overrides into `systomic.json`.",
                display_rel(cwd, sl_path)
            ));
        }
    }

    if extends.is_empty() {
        extends.push("recommended".to_string());
    }

    // Hoist repeated identical per-rule `attributes` / `callees` / `styleAttributes` arrays
    // into top-level `styling.*` (v1 shares them across all rules automatically).
    hoist_shared_styling_option(&mut rules, &mut styling, "attributes", "classAttributes");
    hoist_shared_styling_option(&mut rules, &mut styling, "callees", "classHelpers");
    hoist_shared_styling_option(&mut rules, &mut styling, "styleAttributes", "styleAttributes");

    let mut out = Map::new();
    out.insert(
        "$schema".to_string(),
        Value::String("https://next.systomic.dev/schema.json".to_string()),
    );
    out.insert(
        "extends".to_string(),
        Value::Array(extends.into_iter().map(Value::String).collect()),
    );
    if !ignore.is_empty() {
        out.insert(
            "ignore".to_string(),
            Value::Array(ignore.into_iter().map(Value::String).collect()),
        );
    }
    if !styling.is_empty() {
        out.insert("styling".to_string(), Value::Object(styling));
    }
    if !resolve.is_empty() {
        out.insert("resolve".to_string(), Value::Object(resolve));
    }
    if !overlays.is_empty() {
        out.insert("overlays".to_string(), Value::Object(overlays));
    }
    if !rules.is_empty() {
        let mut rmap = Map::new();
        for (k, v) in rules {
            rmap.insert(k, v);
        }
        out.insert("rules".to_string(), Value::Object(rmap));
    }
    if !overrides.is_empty() {
        out.insert("overrides".to_string(), Value::Array(overrides));
    }

    res.generated_config = Value::Object(out);
    res.renamed_rules = renamed_set.into_iter().collect();

    if args.comments {
        let (files_updated, lines_rewritten, comment_notes) =
            rewrite_disable_comments(cwd, args.dry_run);
        res.comment_files_updated = files_updated;
        res.comment_lines_rewritten = lines_rewritten;
        res.notes.extend(comment_notes);
    }

    Ok(res)
}

fn is_systomic_recommended_extend(spec: &str) -> bool {
    spec.contains("systomic") && spec.contains("recommended")
        || spec.ends_with("/configs/recommended.json")
        || spec == "recommended"
}

fn is_systomic_suggestions_extend(spec: &str) -> bool {
    spec.contains("systomic") && spec.contains("suggestions")
        || spec.ends_with("/configs/suggestions.json")
        || spec == "suggestions"
}

fn map_rule_name(
    bare: &str,
    renamed: &mut BTreeMap<String, String>,
    notes: &mut Vec<String>,
) -> String {
    if let Some(meta) = find_by_legacy_name(bare) {
        if meta.name != bare {
            renamed.insert(format!("systomic/{bare}"), meta.name.to_string());
        }
        return meta.name.to_string();
    }
    if let Some(meta) = find_rule(bare) {
        return meta.name.to_string();
    }
    notes.push(format!(
        "Unknown systomic rule `systomic/{bare}` kept as `{bare}` — verify manually."
    ));
    bare.to_string()
}

fn parse_oxlint_severity(val: &Value) -> Option<&'static str> {
    match val {
        Value::String(s) => match s.as_str() {
            "off" => Some("off"),
            "warn" | "warning" => Some("warn"),
            "error" => Some("error"),
            _ => None,
        },
        Value::Number(n) => match n.as_u64() {
            Some(0) => Some("off"),
            Some(1) => Some("warn"),
            Some(2) => Some("error"),
            _ => None,
        },
        _ => None,
    }
}

fn convert_oxlint_rule_entry(val: &Value) -> Option<Value> {
    if let Some(sev) = parse_oxlint_severity(val) {
        return Some(Value::String(sev.to_string()));
    }
    if let Some(arr) = val.as_array() {
        let sev = parse_oxlint_severity(arr.first()?)?;
        if let Some(opts) = arr.get(1) {
            if opts.as_object().is_some_and(|m| !m.is_empty()) {
                return Some(json!([sev, opts]));
            }
        }
        return Some(Value::String(sev.to_string()));
    }
    None
}

fn convert_stylelint_rule_entry(v1_name: &str, val: &Value) -> Option<Value> {
    if val.is_null() || val == &Value::Bool(false) {
        return Some(Value::String("off".to_string()));
    }
    let default_sev = find_rule(v1_name)
        .map(|m| match m.default_severity {
            Severity::Error => "error",
            Severity::Warn => "warn",
            Severity::Off => "off",
        })
        .unwrap_or("warn");

    if val == &Value::Bool(true) {
        return Some(Value::String(default_sev.to_string()));
    }
    if let Some(arr) = val.as_array() {
        let primary = arr.first()?;
        if primary.is_null() || primary == &Value::Bool(false) {
            return Some(Value::String("off".to_string()));
        }
        let mut sev = default_sev;
        let mut opts = Map::new();
        if let Some(sec) = arr.get(1).and_then(|v| v.as_object()) {
            for (k, v) in sec {
                if k == "severity" {
                    if let Some(s) = v.as_str() {
                        sev = match s {
                            "warning" | "warn" => "warn",
                            "error" => "error",
                            _ => default_sev,
                        };
                    }
                } else {
                    opts.insert(k.clone(), v.clone());
                }
            }
        }
        if opts.is_empty() {
            return Some(Value::String(sev.to_string()));
        }
        return Some(json!([sev, Value::Object(opts)]));
    }
    None
}

fn migrate_settings(
    sys: &Map<String, Value>,
    styling: &mut Map<String, Value>,
    resolve: &mut Map<String, Value>,
    overlays: &mut Map<String, Value>,
    notes: &mut Vec<String>,
) {
    for (k, v) in sys {
        match k.as_str() {
            "stylesheets" => {
                styling.insert("stylesheets".to_string(), v.clone());
            }
            "attributes" | "classAttributes" => {
                styling.insert("classAttributes".to_string(), v.clone());
            }
            "callees" | "classHelpers" => {
                styling.insert("classHelpers".to_string(), v.clone());
            }
            "styleAttributes" => {
                styling.insert("styleAttributes".to_string(), v.clone());
            }
            "overlays" => {
                overlays.insert("include".to_string(), v.clone());
            }
            "ignoreOverlays" => {
                overlays.insert("exclude".to_string(), v.clone());
            }
            "alias" | "aliases" => {
                resolve.insert("alias".to_string(), v.clone());
            }
            "packages" => {
                resolve.insert("packages".to_string(), v.clone());
            }
            "conditions" => {
                resolve.insert("conditions".to_string(), v.clone());
            }
            "tsconfig" => {
                resolve.insert("tsconfig".to_string(), v.clone());
            }
            "resolve" => {
                if let Some(rm) = v.as_object() {
                    for (rk, rv) in rm {
                        match rk.as_str() {
                            "alias" | "packages" | "conditions" | "tsconfig" => {
                                resolve.insert(rk.clone(), rv.clone());
                            }
                            _ => notes.push(format!(
                                "Unrecognized `settings.systomic.resolve.{rk}` was skipped."
                            )),
                        }
                    }
                }
            }
            _ => {
                notes.push(format!(
                    "Unrecognized `settings.systomic.{k}` was skipped — verify if still needed."
                ));
            }
        }
    }
}

fn clean_oxlint_object(ox_obj: &mut Map<String, Value>) {
    // Strip systomic from `jsPlugins`
    if let Some(Value::Array(plugins)) = ox_obj.get_mut("jsPlugins") {
        plugins.retain(|v| !v.as_str().is_some_and(|s| s.contains("systomic")));
        if plugins.is_empty() {
            ox_obj.remove("jsPlugins");
        }
    }
    // Strip systomic presets from `extends`
    if let Some(ext) = ox_obj.get_mut("extends") {
        match ext {
            Value::Array(arr) => {
                arr.retain(|v| {
                    !v.as_str().is_some_and(|s| {
                        is_systomic_recommended_extend(s) || is_systomic_suggestions_extend(s)
                    })
                });
                if arr.is_empty() {
                    ox_obj.remove("extends");
                }
            }
            Value::String(s)
                if is_systomic_recommended_extend(s) || is_systomic_suggestions_extend(s) =>
            {
                ox_obj.remove("extends");
            }
            _ => {}
        }
    }
    // Strip `settings.systomic`
    if let Some(Value::Object(settings)) = ox_obj.get_mut("settings") {
        settings.remove("systomic");
        if settings.is_empty() {
            ox_obj.remove("settings");
        }
    }
    // Strip `systomic/*` from `rules`
    if let Some(Value::Object(rules)) = ox_obj.get_mut("rules") {
        rules.retain(|k, _| !k.starts_with("systomic/"));
        if rules.is_empty() {
            ox_obj.remove("rules");
        }
    }
    // Strip `systomic/*` from `overrides`
    if let Some(Value::Array(overrides)) = ox_obj.get_mut("overrides") {
        overrides.retain_mut(|ov| {
            let Some(ov_obj) = ov.as_object_mut() else {
                return true;
            };
            if let Some(Value::Object(ov_rules)) = ov_obj.get_mut("rules") {
                ov_rules.retain(|k, _| !k.starts_with("systomic/"));
                return !ov_rules.is_empty();
            }
            true
        });
        if overrides.is_empty() {
            ox_obj.remove("overrides");
        }
    }
}

fn hoist_shared_styling_option(
    rules: &mut BTreeMap<String, Value>,
    styling: &mut Map<String, Value>,
    per_rule_key: &str,
    styling_key: &str,
) {
    if styling.contains_key(styling_key) {
        return;
    }
    let mut candidate: Option<Value> = None;
    let mut count = 0usize;
    for entry in rules.values() {
        let Some(arr) = entry.as_array() else {
            continue;
        };
        let Some(val) = arr.get(1).and_then(|o| o.get(per_rule_key)) else {
            continue;
        };
        if !val.is_array() {
            continue;
        }
        match &candidate {
            None => {
                candidate = Some(val.clone());
                count = 1;
            }
            Some(prev) if prev == val => count += 1,
            Some(_) => return, // Differing per-rule values: keep per-rule overrides intact.
        }
    }
    let Some(shared) = candidate else {
        return;
    };
    if count < 2 {
        return;
    }
    styling.insert(styling_key.to_string(), shared);
    for entry in rules.values_mut() {
        let collapse_to = if let Some(arr) = entry.as_array_mut() {
            if let Some(opts) = arr.get_mut(1).and_then(|o| o.as_object_mut()) {
                opts.remove(per_rule_key);
                if opts.is_empty() {
                    arr.first().cloned()
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        if let Some(sev) = collapse_to {
            *entry = sev;
        }
    }
}

fn disable_comment_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?P<tool>oxlint|eslint|stylelint)-(?P<verb>disable|enable)(?P<kind>-next-line|-line)?(?P<sep>\s+)(?P<rules>systomic/[\w-]+(?:\s*,\s*systomic/[\w-]+)*)",
        )
        .unwrap()
    })
}

fn rewrite_disable_comments_in_str(source: &str) -> (String, usize) {
    let re = disable_comment_re();
    if !source.contains("systomic/") {
        return (source.to_string(), 0);
    }
    let mut count = 0usize;
    let replaced = re.replace_all(source, |caps: &regex::Captures<'_>| {
        count += 1;
        let verb = &caps["verb"];
        let kind = caps.name("kind").map_or("", |m| m.as_str());
        let sep = &caps["sep"];
        let raw_rules = &caps["rules"];
        let mapped: Vec<String> = raw_rules
            .split(',')
            .map(|r| {
                let bare = r.trim().strip_prefix("systomic/").unwrap_or(r.trim());
                find_by_legacy_name(bare)
                    .map(|m| m.name.to_string())
                    .unwrap_or_else(|| bare.to_string())
            })
            .collect();
        format!("systomic-{verb}{kind}{sep}{}", mapped.join(", "))
    });
    (replaced.into_owned(), count)
}

fn is_comment_rewrite_file(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("ts" | "tsx" | "js" | "jsx" | "mts" | "cts" | "mjs" | "cjs" | "css" | "scss" | "html" | "vue" | "svelte" | "astro")
    )
}

fn rewrite_disable_comments(root: &Path, dry_run: bool) -> (usize, usize, Vec<String>) {
    let mut files_updated = 0usize;
    let mut lines_rewritten = 0usize;
    let notes = Vec::new();

    let walker = WalkBuilder::new(root)
        .hidden(false)
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            !matches!(
                name.as_ref(),
                "node_modules" | ".git" | "target" | "dist" | "build" | ".next"
            )
        })
        .build();

    for entry in walker.flatten() {
        if !entry.file_type().is_some_and(|ft| ft.is_file()) {
            continue;
        }
        let path = entry.path();
        if !is_comment_rewrite_file(path) {
            continue;
        }
        let Ok(content) = fs::read_to_string(path) else {
            continue;
        };
        if !content.contains("systomic/") {
            continue;
        }
        let (updated, count) = rewrite_disable_comments_in_str(&content);
        if count > 0 && updated != content {
            files_updated += 1;
            lines_rewritten += count;
            if !dry_run {
                let _ = fs::write(path, updated);
            }
        }
    }

    (files_updated, lines_rewritten, notes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use systomic_config::load_config_file;
    use tempfile::TempDir;

    #[test]
    fn migrates_oxlint_config_with_settings_renames_and_overrides() {
        let tmp = TempDir::new().unwrap();
        let oxlint = r#"{
  // JSONC comments and trailing commas supported
  "extends": ["systomic/recommended", "systomic/suggestions"],
  "jsPlugins": ["systomic"],
  "settings": {
    "systomic": {
      "stylesheets": ["src/styles/app.css"],
      "attributes": ["...defaults", "contentClassName"],
      "callees": ["...defaults", "sx"],
      "overlays": ["CustomSheet"],
      "ignoreOverlays": ["LegacyModal"],
      "resolve": {
        "alias": { "@/": "src/" }
      }
    }
  },
  "rules": {
    "no-console": "warn",
    "systomic/focus-visible": ["error", { "ignoreElements": ["Field"] }],
    "systomic/tabular-nums": "warn",
    "systomic/hit-slop": 2,
    "systomic/prefer-component": ["error", { "replace": { "a": "Link" } }],
  },
  "overrides": [
    {
      "files": ["src/legacy/**"],
      "rules": {
        "systomic/enforce-skeleton": "off",
        "no-console": "off"
      }
    }
  ]
}"#;
        fs::write(tmp.path().join(".oxlintrc.json"), oxlint).unwrap();
        fs::write(
            tmp.path().join("demo.tsx"),
            "// oxlint-disable-next-line systomic/focus-visible, systomic/hit-slop\n<button className=\"focus:ring-2\" />\n/* oxlint-disable systomic/no-hardcoded-values */\nconst x = \"p-[3px]\";\n/* oxlint-enable systomic/no-hardcoded-values */\n",
        )
        .unwrap();

        let args = MigrateArgs {
            from: None,
            stylelint: None,
            output: PathBuf::from("systomic.json"),
            dry_run: false,
            force: true,
            clean_oxlint: true,
            comments: true,
        };

        let res = execute_migrate(tmp.path(), &args).unwrap();
        let cfg_path = tmp.path().join("systomic.json");
        fs::write(
            &cfg_path,
            serde_json::to_string_pretty(&res.generated_config).unwrap(),
        )
        .unwrap();

        // The generated systomic.json must load cleanly with ZERO warnings!
        let loaded = load_config_file(&cfg_path).unwrap();
        assert!(
            loaded.warnings.is_empty(),
            "unexpected warnings: {:?}",
            loaded.warnings
        );
        assert_eq!(loaded.styling.stylesheets, vec!["src/styles/app.css"]);
        assert!(loaded.styling.class_attributes.contains(&"contentClassName".to_string()));
        assert!(loaded.styling.class_helpers.contains(&"sx".to_string()));
        assert_eq!(loaded.overlays.include, vec!["CustomSheet"]);
        assert_eq!(loaded.overlays.exclude, vec!["LegacyModal"]);
        assert!(loaded.rules.contains_key("prefer-focus-visible"));
        assert!(loaded.rules.contains_key("require-tabular-nums"));
        assert!(loaded.rules.contains_key("min-hit-area"));
        assert_eq!(loaded.overrides.len(), 1);
        assert!(loaded.overrides[0].rules.contains_key("require-skeleton"));

        // Cleaned oxlint config preserves non-systomic rules and strips systomic entries
        let cleaned = res.cleaned_oxlint.unwrap();
        assert!(cleaned.get("jsPlugins").is_none());
        assert!(cleaned.get("settings").is_none());
        assert!(cleaned["rules"].get("no-console").is_some());
        assert!(cleaned["rules"].get("systomic/focus-visible").is_none());

        // Comment rewriting mapped legacy names to v1 names (both disable and enable)
        assert_eq!(res.comment_files_updated, 1);
        assert_eq!(res.comment_lines_rewritten, 3);
        let rewritten = fs::read_to_string(tmp.path().join("demo.tsx")).unwrap();
        assert!(rewritten.contains("// systomic-disable-next-line prefer-focus-visible, min-hit-area"));
        assert!(rewritten.contains("/* systomic-disable no-hardcoded-values */"));
        assert!(rewritten.contains("/* systomic-enable no-hardcoded-values */"));
    }

    #[test]
    fn migrates_examples_oxlintrc_cleanly() {
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let examples_dir = repo_root.join("examples");
        let args = MigrateArgs {
            from: None,
            stylelint: None,
            output: PathBuf::from("systomic.json"),
            dry_run: true,
            force: false,
            clean_oxlint: false,
            comments: false,
        };
        let res = execute_migrate(&examples_dir, &args).unwrap();
        assert!(res.migrated_rules > 0);
        assert!(res.migrated_overrides > 0);
        let tmp = TempDir::new().unwrap();
        let out = tmp.path().join("systomic.json");
        fs::write(&out, serde_json::to_string_pretty(&res.generated_config).unwrap()).unwrap();
        let loaded = load_config_file(&out).unwrap();
        assert!(
            loaded.warnings.is_empty(),
            "examples migration produced warnings: {:?}",
            loaded.warnings
        );
    }
}
