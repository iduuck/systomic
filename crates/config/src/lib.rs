pub mod registry;
pub mod schema;

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use globset::{Glob, GlobSet, GlobSetBuilder};
use oxc_resolver::{ResolveOptions, Resolver};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

pub use registry::{Preset, RuleCategory, RuleMeta, RuleStatus, Severity, all_rules, find_by_legacy_name, find_rule};
pub use schema::generate_schema;

pub const CONFIG_FILES: &[&str] = &["systomic.json", "systomic.jsonc"];
pub const DEFAULTS_TOKEN: &str = "...defaults";

pub const DEFAULT_CLASS_ATTRIBUTES: &[&str] = &["className", "class"];
pub const DEFAULT_CLASS_HELPERS: &[&str] = &[
    "cn",
    "clsx",
    "cx",
    "classnames",
    "twMerge",
    "twJoin",
    "cva",
    "tv",
];
pub const DEFAULT_STYLE_ATTRIBUTES: &[&str] = &["style", "xstyle"];
pub const DEFAULT_CONDITIONS: &[&str] = &[
    "source", "types", "import", "module", "default", "require",
];

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to read config file {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse JSONC in {path}: {message}")]
    Parse { path: PathBuf, message: String },
    #[error("invalid configuration in {path}: {message}")]
    Deserialize { path: PathBuf, message: String },
    #[error("failed to resolve `extends` specifier \"{specifier}\" from {from}: {reason}")]
    ExtendResolve {
        specifier: String,
        from: PathBuf,
        reason: String,
    },
    #[error("circular `extends` detected: {chain}")]
    CircularExtends { chain: String },
    #[error("invalid glob pattern \"{pattern}\": {source}")]
    InvalidGlob {
        pattern: String,
        #[source]
        source: globset::Error,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reporter {
    #[default]
    Pretty,
    Plain,
    Json,
    Github,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum ExtendsField {
    Single(String),
    List(Vec<String>),
}

impl ExtendsField {
    fn into_vec(self) -> Vec<String> {
        match self {
            Self::Single(s) => vec![s],
            Self::List(list) => list,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RawRuleEntry {
    Severity(Severity),
    Tuple(Vec<Value>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuleSetting {
    pub severity: Severity,
    pub options: Value,
}

impl RuleSetting {
    pub fn from_raw(rule_name: &str, raw: RawRuleEntry, path: &Path) -> Result<Self, ConfigError> {
        match raw {
            RawRuleEntry::Severity(severity) => Ok(Self {
                severity,
                options: Value::Object(Default::default()),
            }),
            RawRuleEntry::Tuple(items) => {
                let Some(first) = items.first() else {
                    return Err(ConfigError::Deserialize {
                        path: path.to_path_buf(),
                        message: format!("rule \"{rule_name}\" tuple cannot be empty"),
                    });
                };
                if items.len() > 2 {
                    return Err(ConfigError::Deserialize {
                        path: path.to_path_buf(),
                        message: format!("rule \"{rule_name}\" tuple accepts at most 2 items ([severity, options])"),
                    });
                }
                let severity: Severity = serde_json::from_value(first.clone()).map_err(|err| {
                    ConfigError::Deserialize {
                        path: path.to_path_buf(),
                        message: format!("rule \"{rule_name}\" has invalid severity: {err}"),
                    }
                })?;
                let options = items
                    .get(1)
                    .cloned()
                    .unwrap_or_else(|| Value::Object(Default::default()));
                if !options.is_object() {
                    return Err(ConfigError::Deserialize {
                        path: path.to_path_buf(),
                        message: format!("rule \"{rule_name}\" options must be a JSON object"),
                    });
                }
                Ok(Self { severity, options })
            }
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawStylingConfig {
    stylesheets: Option<Vec<String>>,
    class_attributes: Option<Vec<String>>,
    class_helpers: Option<Vec<String>>,
    style_attributes: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawResolveConfig {
    tsconfig: Option<String>,
    alias: Option<BTreeMap<String, String>>,
    packages: Option<Vec<String>>,
    conditions: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawOverlaysConfig {
    include: Option<Vec<String>>,
    exclude: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawOverride {
    files: Vec<String>,
    #[serde(default)]
    rules: BTreeMap<String, RawRuleEntry>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawConfig {
    #[serde(rename = "$schema")]
    _schema: Option<String>,
    extends: Option<ExtendsField>,
    reporter: Option<Reporter>,
    ignore: Option<Vec<String>>,
    styling: Option<RawStylingConfig>,
    resolve: Option<RawResolveConfig>,
    overlays: Option<RawOverlaysConfig>,
    #[serde(default)]
    rules: BTreeMap<String, RawRuleEntry>,
    #[serde(default)]
    overrides: Vec<RawOverride>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StylingConfig {
    pub stylesheets: Vec<String>,
    pub class_attributes: Vec<String>,
    pub class_helpers: Vec<String>,
    pub style_attributes: Vec<String>,
}

impl Default for StylingConfig {
    fn default() -> Self {
        Self {
            stylesheets: Vec::new(),
            class_attributes: DEFAULT_CLASS_ATTRIBUTES.iter().map(|s| (*s).to_string()).collect(),
            class_helpers: DEFAULT_CLASS_HELPERS.iter().map(|s| (*s).to_string()).collect(),
            style_attributes: DEFAULT_STYLE_ATTRIBUTES.iter().map(|s| (*s).to_string()).collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveConfig {
    pub tsconfig: Option<String>,
    pub alias: BTreeMap<String, String>,
    pub packages: Option<Vec<String>>,
    pub conditions: Vec<String>,
}

impl Default for ResolveConfig {
    fn default() -> Self {
        Self {
            tsconfig: None,
            alias: BTreeMap::new(),
            packages: None,
            conditions: DEFAULT_CONDITIONS.iter().map(|s| (*s).to_string()).collect(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlaysConfig {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct CompiledOverride {
    pub files: Vec<String>,
    matcher: GlobSet,
    pub rules: BTreeMap<String, RuleSetting>,
}

impl CompiledOverride {
    pub fn matches(&self, rel_path: &Path) -> bool {
        self.matcher.is_match(rel_path)
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedConfig {
    /// Directory of the root config file (or cwd for zero-config runs).
    pub root_dir: PathBuf,
    /// Path to the loaded config file, if one existed.
    pub config_path: Option<PathBuf>,
    pub reporter: Reporter,
    pub ignore: Vec<String>,
    ignore_matcher: GlobSet,
    pub styling: StylingConfig,
    pub resolve: ResolveConfig,
    pub overlays: OverlaysConfig,
    pub rules: BTreeMap<String, RuleSetting>,
    pub overrides: Vec<CompiledOverride>,
    /// Non-fatal warnings (e.g. legacy rule name used or unknown rule name).
    pub warnings: Vec<String>,
}

impl ResolvedConfig {
    /// Zero-config default: `recommended` preset anchored at `root_dir`.
    pub fn default_recommended(root_dir: PathBuf) -> Self {
        let mut acc = ConfigAccumulator::default();
        acc.apply_preset(Preset::Recommended);
        acc.finalize(root_dir, None).expect("built-in defaults must be valid")
    }

    /// Whether a file path (relative to `root_dir`) matches any configured `ignore` pattern.
    pub fn is_ignored(&self, rel_path: &Path) -> bool {
        self.ignore_matcher.is_match(rel_path)
    }

    /// Compute the effective rule map for a file relative to `root_dir`.
    /// Borrows `self.rules` with zero allocations when no overrides match.
    pub fn rules_for_file(&self, rel_path: &Path) -> Cow<'_, BTreeMap<String, RuleSetting>> {
        if self.overrides.is_empty() {
            return Cow::Borrowed(&self.rules);
        }
        let mut owned: Option<BTreeMap<String, RuleSetting>> = None;
        for ov in &self.overrides {
            if ov.matches(rel_path) {
                let map = owned.get_or_insert_with(|| self.rules.clone());
                for (name, setting) in &ov.rules {
                    map.insert(name.clone(), setting.clone());
                }
            }
        }
        match owned {
            Some(map) => Cow::Owned(map),
            None => Cow::Borrowed(&self.rules),
        }
    }

    /// Return the effective setting for a single rule on a file relative to `root_dir`.
    pub fn rule_for_file(&self, rel_path: &Path, rule_name: &str) -> Option<RuleSetting> {
        let mut current = self.rules.get(rule_name).cloned();
        for ov in &self.overrides {
            if ov.matches(rel_path) {
                if let Some(setting) = ov.rules.get(rule_name) {
                    current = Some(setting.clone());
                }
            }
        }
        current
    }
}

#[derive(Default)]
struct ConfigAccumulator {
    reporter: Option<Reporter>,
    ignore: Vec<String>,
    styling: StylingConfig,
    resolve: ResolveConfig,
    overlays: OverlaysConfig,
    rules: BTreeMap<String, RuleSetting>,
    overrides: Vec<(Vec<String>, BTreeMap<String, RuleSetting>)>,
    warnings: Vec<String>,
}

impl ConfigAccumulator {
    fn apply_preset(&mut self, preset: Preset) {
        for rule in all_rules() {
            if rule.preset == preset {
                self.rules.insert(
                    rule.name.to_string(),
                    RuleSetting {
                        severity: rule.default_severity,
                        options: Value::Object(Default::default()),
                    },
                );
            }
        }
    }

    fn merge_raw(&mut self, raw: RawConfig, path: &Path) -> Result<(), ConfigError> {
        if let Some(reporter) = raw.reporter {
            self.reporter = Some(reporter);
        }

        if let Some(ignore) = raw.ignore {
            for pattern in ignore {
                if !self.ignore.contains(&pattern) {
                    self.ignore.push(pattern);
                }
            }
        }

        if let Some(styling) = raw.styling {
            if let Some(sheets) = styling.stylesheets {
                self.styling.stylesheets = sheets;
            }
            if let Some(attrs) = styling.class_attributes {
                self.styling.class_attributes =
                    expand_list_with_defaults(&attrs, DEFAULT_CLASS_ATTRIBUTES);
            }
            if let Some(helpers) = styling.class_helpers {
                self.styling.class_helpers =
                    expand_list_with_defaults(&helpers, DEFAULT_CLASS_HELPERS);
            }
            if let Some(style_attrs) = styling.style_attributes {
                self.styling.style_attributes =
                    expand_list_with_defaults(&style_attrs, DEFAULT_STYLE_ATTRIBUTES);
            }
        }

        if let Some(resolve) = raw.resolve {
            if let Some(tsconfig) = resolve.tsconfig {
                self.resolve.tsconfig = Some(tsconfig);
            }
            if let Some(alias) = resolve.alias {
                for (prefix, target) in alias {
                    self.resolve.alias.insert(prefix, target);
                }
            }
            if let Some(packages) = resolve.packages {
                self.resolve.packages = Some(packages);
            }
            if let Some(conditions) = resolve.conditions {
                self.resolve.conditions =
                    expand_list_with_defaults(&conditions, DEFAULT_CONDITIONS);
            }
        }

        if let Some(overlays) = raw.overlays {
            if let Some(include) = overlays.include {
                for name in include {
                    if !self.overlays.include.contains(&name) {
                        self.overlays.include.push(name);
                    }
                }
            }
            if let Some(exclude) = overlays.exclude {
                for name in exclude {
                    if !self.overlays.exclude.contains(&name) {
                        self.overlays.exclude.push(name);
                    }
                }
            }
        }

        for (name, entry) in raw.rules {
            self.warn_if_unknown_rule(&name, path);
            let setting = RuleSetting::from_raw(&name, entry, path)?;
            self.rules.insert(name, setting);
        }

        for ov in raw.overrides {
            let mut parsed = BTreeMap::new();
            for (name, entry) in ov.rules {
                self.warn_if_unknown_rule(&name, path);
                let setting = RuleSetting::from_raw(&name, entry, path)?;
                parsed.insert(name, setting);
            }
            self.overrides.push((ov.files, parsed));
        }

        Ok(())
    }

    fn warn_if_unknown_rule(&mut self, name: &str, path: &Path) {
        if find_rule(name).is_some() {
            return;
        }
        let stripped = name.strip_prefix("systomic/").unwrap_or(name);
        if let Some(meta) = find_rule(stripped) {
            self.warnings.push(format!(
                "{}: rule \"{name}\" does not need the `systomic/` prefix — use \"{}\"",
                path.display(),
                meta.name
            ));
        } else if let Some(meta) = find_by_legacy_name(stripped) {
            self.warnings.push(format!(
                "{}: rule \"{name}\" was renamed to \"{}\" in systomic v1",
                path.display(),
                meta.name
            ));
        } else {
            self.warnings.push(format!(
                "{}: unknown rule \"{name}\"",
                path.display()
            ));
        }
    }

    fn finalize(
        self,
        root_dir: PathBuf,
        config_path: Option<PathBuf>,
    ) -> Result<ResolvedConfig, ConfigError> {
        let ignore_matcher = compile_globset(&self.ignore)?;
        let mut overrides = Vec::with_capacity(self.overrides.len());
        for (files, rules) in self.overrides {
            let matcher = compile_globset(&files)?;
            overrides.push(CompiledOverride {
                files,
                matcher,
                rules,
            });
        }

        Ok(ResolvedConfig {
            root_dir,
            config_path,
            reporter: self.reporter.unwrap_or_default(),
            ignore: self.ignore,
            ignore_matcher,
            styling: self.styling,
            resolve: self.resolve,
            overlays: self.overlays,
            rules: self.rules,
            overrides,
            warnings: self.warnings,
        })
    }
}

fn expand_list_with_defaults(items: &[String], defaults: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        if item == DEFAULTS_TOKEN {
            for &d in defaults {
                if seen.insert(d.to_string()) {
                    out.push(d.to_string());
                }
            }
        } else if seen.insert(item.clone()) {
            out.push(item.clone());
        }
    }
    out
}

fn compile_globset(patterns: &[String]) -> Result<GlobSet, ConfigError> {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        let glob = Glob::new(pattern).map_err(|source| ConfigError::InvalidGlob {
            pattern: pattern.clone(),
            source,
        })?;
        builder.add(glob);
    }
    builder.build().map_err(|source| ConfigError::InvalidGlob {
        pattern: patterns.join(", "),
        source,
    })
}

/// Walk up from `start_dir` looking for `systomic.json` or `systomic.jsonc`.
pub fn discover_config(start_dir: &Path) -> Option<PathBuf> {
    let mut current = if start_dir.is_file() {
        start_dir.parent()?.to_path_buf()
    } else {
        start_dir.to_path_buf()
    };

    loop {
        for name in CONFIG_FILES {
            let candidate = current.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        if !current.pop() {
            return None;
        }
    }
}

/// Load a `systomic.json` / `systomic.jsonc` file (resolving all `extends`), or fall back to
/// zero-config `recommended` when `explicit_path` is `None` and no config file is found.
pub fn load_config(start_dir: &Path, explicit_path: Option<&Path>) -> Result<ResolvedConfig, ConfigError> {
    let config_path = match explicit_path {
        Some(p) => Some(p.to_path_buf()),
        None => discover_config(start_dir),
    };

    let Some(path) = config_path else {
        let root_dir = if start_dir.is_file() {
            start_dir.parent().unwrap_or(start_dir).to_path_buf()
        } else {
            start_dir.to_path_buf()
        };
        return Ok(ResolvedConfig::default_recommended(root_dir));
    };

    load_config_file(&path)
}

/// Load a specific config file and recursively resolve all `extends` entries
/// (presets, relative files, and npm packages).
pub fn load_config_file(path: &Path) -> Result<ResolvedConfig, ConfigError> {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let root_dir = canonical
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();

    let mut acc = ConfigAccumulator::default();
    let mut stack = Vec::new();
    let resolver = build_config_resolver();

    load_recursive(&canonical, &resolver, &mut stack, &mut acc)?;
    acc.finalize(root_dir, Some(canonical))
}

fn load_recursive(
    path: &Path,
    resolver: &Resolver,
    stack: &mut Vec<PathBuf>,
    acc: &mut ConfigAccumulator,
) -> Result<(), ConfigError> {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Some(pos) = stack.iter().position(|p| p == &canonical) {
        let mut chain: Vec<String> = stack[pos..]
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        chain.push(canonical.display().to_string());
        return Err(ConfigError::CircularExtends {
            chain: chain.join(" -> "),
        });
    }

    let text = fs::read_to_string(&canonical).map_err(|source| ConfigError::Io {
        path: canonical.clone(),
        source,
    })?;
    let parsed_value = jsonc_parser::parse_to_serde_value::<Value>(&text, &Default::default())
        .map_err(|err| ConfigError::Parse {
            path: canonical.clone(),
            message: err.to_string(),
        })?;
    let parsed_value = if parsed_value.is_null() {
        Value::Object(Default::default())
    } else {
        parsed_value
    };

    let mut raw: RawConfig =
        serde_json::from_value(parsed_value).map_err(|err| ConfigError::Deserialize {
            path: canonical.clone(),
            message: err.to_string(),
        })?;

    stack.push(canonical.clone());

    if let Some(extends) = raw.extends.take() {
        let from_dir = canonical.parent().unwrap_or_else(|| Path::new("."));
        for specifier in extends.into_vec() {
            match specifier.as_str() {
                "recommended" | "systomic/recommended" => acc.apply_preset(Preset::Recommended),
                "suggestions" | "systomic/suggestions" => acc.apply_preset(Preset::Suggestions),
                _ => {
                    let target = resolve_extend_target(from_dir, &canonical, &specifier, resolver)?;
                    load_recursive(&target, resolver, stack, acc)?;
                }
            }
        }
    }

    acc.merge_raw(raw, &canonical)?;
    stack.pop();
    Ok(())
}

fn build_config_resolver() -> Resolver {
    Resolver::new(ResolveOptions {
        extensions: vec![".json".to_string(), ".jsonc".to_string()],
        condition_names: vec![
            "systomic".to_string(),
            "import".to_string(),
            "default".to_string(),
            "require".to_string(),
        ],
        main_fields: vec!["systomic".to_string(), "main".to_string()],
        main_files: vec!["systomic".to_string(), "index".to_string()],
        ..ResolveOptions::default()
    })
}

fn is_json_config_file(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("json" | "jsonc")
    )
}

fn resolve_extend_target(
    from_dir: &Path,
    from_file: &Path,
    specifier: &str,
    resolver: &Resolver,
) -> Result<PathBuf, ConfigError> {
    // 1. Relative or absolute file path
    if specifier.starts_with("./") || specifier.starts_with("../") || Path::new(specifier).is_absolute() {
        let base = if Path::new(specifier).is_absolute() {
            PathBuf::from(specifier)
        } else {
            from_dir.join(specifier)
        };
        for candidate in [
            base.clone(),
            PathBuf::from(format!("{}.json", base.display())),
            PathBuf::from(format!("{}.jsonc", base.display())),
        ] {
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
        return Err(ConfigError::ExtendResolve {
            specifier: specifier.to_string(),
            from: from_file.to_path_buf(),
            reason: format!("file not found at {}", base.display()),
        });
    }

    // 2. Package specifier resolved via oxc_resolver (handles node_modules, workspace symlinks,
    //    `package.json` `exports` with `"systomic"` condition, and subpath imports like
    //    `@acme/design-system/systomic.json`).
    if let Ok(resolution) = resolver.resolve(from_dir, specifier) {
        let resolved_path = resolution.full_path();
        if resolved_path.is_file() && is_json_config_file(&resolved_path) {
            return Ok(resolved_path);
        }
        // Package root resolved to JS/TS entry (e.g. a component library whose `main` is JS):
        // check `package.json`'s `systomic` field or `systomic.json(c)` in that package root.
        if let Some(pkg) = resolution.package_json() {
            let pkg_dir = pkg.directory();
            if let Some(found) = find_config_in_package_dir(pkg_dir) {
                return Ok(found);
            }
        }
    }

    // 3. Fallback for bare package names whose `exports` doesn't expose `./systomic.json` directly:
    //    try resolving `<specifier>/package.json` or walking `node_modules/<pkg>`.
    if let Some((pkg_name, subpath)) = split_package_specifier(specifier) {
        if let Some(pkg_dir) = find_node_modules_package(from_dir, &pkg_name) {
            if let Some(sub) = subpath {
                let base = pkg_dir.join(sub);
                for candidate in [
                    base.clone(),
                    PathBuf::from(format!("{}.json", base.display())),
                    PathBuf::from(format!("{}.jsonc", base.display())),
                ] {
                    if candidate.is_file() && is_json_config_file(&candidate) {
                        return Ok(candidate);
                    }
                }
            } else if let Some(found) = find_config_in_package_dir(&pkg_dir) {
                return Ok(found);
            }
        }
    }

    Err(ConfigError::ExtendResolve {
        specifier: specifier.to_string(),
        from: from_file.to_path_buf(),
        reason: "could not find a JSON/JSONC systomic config for this package or specifier".to_string(),
    })
}

fn find_config_in_package_dir(pkg_dir: &Path) -> Option<PathBuf> {
    let pkg_json_path = pkg_dir.join("package.json");
    if let Ok(text) = fs::read_to_string(&pkg_json_path) {
        if let Ok(val) = serde_json::from_str::<Value>(&text) {
            if let Some(field) = val.get("systomic").and_then(|v| v.as_str()) {
                let candidate = pkg_dir.join(field);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    for name in CONFIG_FILES {
        let candidate = pkg_dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn split_package_specifier(specifier: &str) -> Option<(String, Option<String>)> {
    if specifier.starts_with('.') || specifier.starts_with('/') {
        return None;
    }
    let parts: Vec<&str> = specifier.split('/').collect();
    let pkg_parts = if specifier.starts_with('@') { 2 } else { 1 };
    if parts.len() < pkg_parts {
        return None;
    }
    let name = parts[..pkg_parts].join("/");
    let subpath = if parts.len() > pkg_parts {
        Some(parts[pkg_parts..].join("/"))
    } else {
        None
    };
    Some((name, subpath))
}

fn find_node_modules_package(start_dir: &Path, pkg_name: &str) -> Option<PathBuf> {
    let mut current = start_dir.to_path_buf();
    loop {
        let candidate = current.join("node_modules").join(pkg_name);
        if candidate.join("package.json").is_file() {
            return Some(fs::canonicalize(&candidate).unwrap_or(candidate));
        }
        if !current.pop() {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn write_file(dir: &Path, rel: &str, content: &str) -> PathBuf {
        let full = dir.join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&full, content).unwrap();
        full
    }

    #[test]
    fn loads_jsonc_with_presets_and_defaults_expansion() {
        let tmp = TempDir::new().unwrap();
        let cfg_path = write_file(
            tmp.path(),
            "systomic.jsonc",
            r#"{
              // Comments and trailing commas work
              "extends": ["recommended", "suggestions"],
              "styling": {
                "classHelpers": ["...defaults", "sx"],
                "classAttributes": ["...defaults", "contentClassName"],
              },
              "rules": {
                "prefer-focus-visible": ["error", { "ignoreElements": ["Field"] }],
                "prefer-temporal": "off",
              },
              "overrides": [
                {
                  "files": ["packages/ui/**"],
                  "rules": {
                    "prefer-focus-visible": "off",
                  }
                }
              ]
            }"#,
        );

        let cfg = load_config_file(&cfg_path).unwrap();
        assert!(cfg.warnings.is_empty());
        assert_eq!(cfg.rules["prefer-focus-visible"].severity, Severity::Error);
        assert_eq!(cfg.rules["prefer-temporal"].severity, Severity::Off);
        assert_eq!(cfg.rules["prefer-dvh"].severity, Severity::Warn);
        assert!(cfg.styling.class_helpers.contains(&"cn".to_string()));
        assert!(cfg.styling.class_helpers.contains(&"sx".to_string()));
        assert_eq!(
            cfg.styling.class_attributes,
            vec!["className", "class", "contentClassName"]
        );

        let ui_rule = cfg
            .rule_for_file(Path::new("packages/ui/button.tsx"), "prefer-focus-visible")
            .unwrap();
        assert_eq!(ui_rule.severity, Severity::Off);

        let app_rule = cfg
            .rule_for_file(Path::new("src/app.tsx"), "prefer-focus-visible")
            .unwrap();
        assert_eq!(app_rule.severity, Severity::Error);
    }

    #[test]
    fn extends_from_installed_design_system_package() {
        let tmp = TempDir::new().unwrap();
        // Design system package with `exports` exposing `./systomic.json` AND a `systomic` field.
        write_file(
            tmp.path(),
            "node_modules/@acme/design-system/package.json",
            r#"{
              "name": "@acme/design-system",
              "version": "1.0.0",
              "main": "./dist/index.js",
              "systomic": "./configs/systomic.json",
              "exports": {
                ".": "./dist/index.js",
                "./systomic": "./configs/systomic.json",
                "./systomic.json": "./configs/systomic.json"
              }
            }"#,
        );
        write_file(
            tmp.path(),
            "node_modules/@acme/design-system/dist/index.js",
            "export const Button = () => null;\n",
        );
        write_file(
            tmp.path(),
            "node_modules/@acme/design-system/configs/systomic.json",
            r#"{
              "extends": ["recommended"],
              "styling": {
                "classHelpers": ["...defaults", "acmeCx"]
              },
              "rules": {
                "interactive-cursor": ["error", { "cursor": "default" }]
              }
            }"#,
        );

        // 1. Extending via subpath `@acme/design-system/systomic`
        let app_a = write_file(
            tmp.path(),
            "apps/web/systomic.json",
            r#"{
              "extends": ["@acme/design-system/systomic"],
              "rules": {
                "prefer-temporal": "off"
              }
            }"#,
        );
        let cfg_a = load_config_file(&app_a).unwrap();
        assert_eq!(cfg_a.rules["interactive-cursor"].severity, Severity::Error);
        assert_eq!(cfg_a.rules["prefer-temporal"].severity, Severity::Off);
        assert!(cfg_a.styling.class_helpers.contains(&"acmeCx".to_string()));

        // 2. Extending via bare package name `@acme/design-system` (resolves via `package.json` `systomic` field)
        let app_b = write_file(
            tmp.path(),
            "apps/admin/systomic.json",
            r#"{
              "extends": ["@acme/design-system"]
            }"#,
        );
        let cfg_b = load_config_file(&app_b).unwrap();
        assert_eq!(cfg_b.rules["interactive-cursor"].severity, Severity::Error);
        assert!(cfg_b.styling.class_helpers.contains(&"acmeCx".to_string()));
    }

    #[test]
    fn detects_circular_extends() {
        let tmp = TempDir::new().unwrap();
        let a = write_file(tmp.path(), "a.json", r#"{ "extends": "./b.json" }"#);
        write_file(tmp.path(), "b.json", r#"{ "extends": "./a.json" }"#);
        let err = load_config_file(&a).unwrap_err();
        assert!(matches!(err, ConfigError::CircularExtends { .. }));
    }

    #[test]
    fn warns_on_legacy_or_prefixed_rule_names() {
        let tmp = TempDir::new().unwrap();
        let cfg_path = write_file(
            tmp.path(),
            "systomic.json",
            r#"{
              "rules": {
                "focus-visible": "error",
                "systomic/prefer-dvh": "warn"
              }
            }"#,
        );
        let cfg = load_config_file(&cfg_path).unwrap();
        assert_eq!(cfg.warnings.len(), 2);
        assert!(cfg.warnings[0].contains("prefer-focus-visible"));
        assert!(cfg.warnings[1].contains("prefer-dvh"));
    }

    #[test]
    fn schema_contains_all_30_rules() {
        let schema = generate_schema();
        let props = schema["properties"]["rules"]["properties"]
            .as_object()
            .unwrap();
        assert_eq!(props.len(), 30);
        assert!(props.contains_key("allowed-children"));
        assert!(props.contains_key("prefer-focus-visible"));
        assert!(props.contains_key("interactive-cursor"));

        let reporter_enum = schema["properties"]["reporter"]["enum"]
            .as_array()
            .unwrap();
        assert_eq!(
            reporter_enum,
            &vec!["pretty", "plain", "json", "github"]
        );
    }

    #[test]
    fn loads_and_inherits_reporter_config() {
        let tmp = TempDir::new().unwrap();
        write_file(
            tmp.path(),
            "base.json",
            r#"{
              "extends": ["recommended"],
              "reporter": "plain"
            }"#,
        );
        let inherit_cfg = write_file(
            tmp.path(),
            "inherit.json",
            r#"{
              "extends": ["./base.json"]
            }"#,
        );
        let override_cfg = write_file(
            tmp.path(),
            "override.json",
            r#"{
              "extends": ["./base.json"],
              "reporter": "json"
            }"#,
        );

        let default_cfg = ResolvedConfig::default_recommended(tmp.path().to_path_buf());
        assert_eq!(default_cfg.reporter, Reporter::Pretty);

        let inherited = load_config_file(&inherit_cfg).unwrap();
        assert_eq!(inherited.reporter, Reporter::Plain);

        let overridden = load_config_file(&override_cfg).unwrap();
        assert_eq!(overridden.reporter, Reporter::Json);
    }
}
