use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use oxc_resolver::{ResolveOptions, Resolver, TsconfigDiscovery, TsconfigOptions, TsconfigReferences};
use systomic_config::ResolveConfig;

/// Project module resolver backed by `oxc_resolver` with automatic `tsconfig.json` discovery.
pub struct ModuleResolver {
    inner: Resolver,
    fallback_inner: Option<Resolver>,
    root_dir: PathBuf,
    fallback_aliases: Vec<(String, String)>,
    packages: Option<Vec<String>>,
    cache: RwLock<HashMap<(PathBuf, String), Option<PathBuf>>>,
    pkg_root_cache: RwLock<HashMap<PathBuf, PathBuf>>,
}

fn package_name_of(specifier: &str) -> &str {
    if specifier.starts_with('@') {
        let mut parts = specifier.splitn(3, '/');
        if let (Some(scope), Some(name)) = (parts.next(), parts.next()) {
            let len = scope.len() + 1 + name.len();
            return &specifier[..len];
        }
    }
    specifier.split('/').next().unwrap_or(specifier)
}

fn pkg_pattern_matches(pattern: &str, pkg: &str) -> bool {
    if pattern == pkg || pattern == "*" {
        return true;
    }
    if let Some(prefix) = pattern.strip_suffix("/*") {
        return pkg == prefix || pkg.starts_with(&format!("{prefix}/"));
    }
    if let Some(prefix) = pattern.strip_suffix('*') {
        return pkg.starts_with(prefix);
    }
    false
}

impl ModuleResolver {
    pub fn new(root_dir: PathBuf, config: &ResolveConfig) -> Self {
        let tsconfig = match &config.tsconfig {
            Some(rel) => Some(TsconfigDiscovery::Manual(TsconfigOptions {
                config_file: root_dir.join(rel),
                references: TsconfigReferences::Auto,
            })),
            None => Some(TsconfigDiscovery::Auto),
        };

        let mut alias = Vec::new();
        let mut fallback_aliases = Vec::new();
        for (prefix, target) in &config.alias {
            fallback_aliases.push((prefix.clone(), target.clone()));
            let clean_prefix = prefix.trim_end_matches('/').to_string();
            let abs_target = root_dir
                .join(target)
                .to_string_lossy()
                .trim_end_matches('/')
                .to_string();
            alias.push((clean_prefix, vec![oxc_resolver::AliasValue::Path(abs_target)]));
        }
        // Match systomic v0.x default `@/` -> `src/` fallback when no explicit `@/` alias is set.
        if !config.alias.contains_key("@/") && !config.alias.contains_key("@") {
            fallback_aliases.push(("@/".to_string(), "src/".to_string()));
        }

        let options = ResolveOptions {
            tsconfig,
            alias,
            extensions: vec![
                ".tsx".to_string(),
                ".ts".to_string(),
                ".d.ts".to_string(),
                ".jsx".to_string(),
                ".js".to_string(),
                ".mts".to_string(),
                ".d.mts".to_string(),
                ".mjs".to_string(),
                ".css".to_string(),
                ".scss".to_string(),
            ],
            extension_alias: vec![
                (
                    ".js".to_string(),
                    vec![
                        ".tsx".to_string(),
                        ".ts".to_string(),
                        ".d.ts".to_string(),
                        ".js".to_string(),
                    ],
                ),
                (
                    ".mjs".to_string(),
                    vec![".mts".to_string(), ".d.mts".to_string(), ".mjs".to_string()],
                ),
            ],
            condition_names: config.conditions.clone(),
            main_fields: vec![
                "source".to_string(),
                "types".to_string(),
                "typings".to_string(),
                "module".to_string(),
                "main".to_string(),
            ],
            ..ResolveOptions::default()
        };

        let fallback_inner = if config.conditions.iter().any(|c| c == "source") {
            let mut fb_opts = options.clone();
            fb_opts.condition_names.retain(|c| c != "source");
            fb_opts.main_fields.retain(|f| f != "source");
            Some(Resolver::new(fb_opts))
        } else {
            None
        };

        Self {
            inner: Resolver::new(options),
            fallback_inner,
            root_dir,
            fallback_aliases,
            packages: config.packages.clone(),
            cache: RwLock::new(HashMap::new()),
            pkg_root_cache: RwLock::new(HashMap::new()),
        }
    }

    /// Nearest directory containing `package.json`, falling back to `self.root_dir`.
    pub fn package_root(&self, from_dir: &Path) -> PathBuf {
        if let Ok(guard) = self.pkg_root_cache.read() {
            if let Some(hit) = guard.get(from_dir) {
                return hit.clone();
            }
        }
        let mut visited = Vec::new();
        let mut current = from_dir.to_path_buf();
        let found = loop {
            if let Ok(guard) = self.pkg_root_cache.read() {
                if let Some(hit) = guard.get(&current) {
                    break hit.clone();
                }
            }
            visited.push(current.clone());
            if current.join("package.json").is_file() {
                break current;
            }
            if !current.pop() {
                break self.root_dir.clone();
            }
        };
        if let Ok(mut guard) = self.pkg_root_cache.write() {
            for step in visited {
                guard.insert(step, found.clone());
            }
        }
        found
    }

    /// Resolve `specifier` imported from `from_file`.
    pub fn resolve(&self, from_file: &Path, specifier: &str) -> Option<PathBuf> {
        let dir = from_file.parent().unwrap_or(&self.root_dir);
        let is_relative = specifier.starts_with("./") || specifier.starts_with("../") || specifier == ".";
        let cache_scope = if is_relative {
            dir.to_path_buf()
        } else {
            self.package_root(dir)
        };
        let cache_key = (cache_scope.clone(), specifier.to_string());
        if let Ok(guard) = self.cache.read() {
            if let Some(hit) = guard.get(&cache_key) {
                return hit.clone();
            }
        }

        let resolved = self.resolve_uncached(dir, &cache_scope, specifier);

        if let Ok(mut guard) = self.cache.write() {
            guard.insert(cache_key, resolved.clone());
        }
        resolved
    }

    fn is_alias_specifier(&self, specifier: &str) -> bool {
        self.fallback_aliases
            .iter()
            .any(|(prefix, _)| specifier.starts_with(prefix.as_str()))
    }

    fn package_allowed(&self, specifier: &str) -> bool {
        let Some(allow) = &self.packages else {
            return true;
        };
        if specifier.starts_with("./")
            || specifier.starts_with("../")
            || specifier == "."
            || specifier.starts_with('/')
            || self.is_alias_specifier(specifier)
        {
            return true;
        }
        let pkg = package_name_of(specifier);
        allow.iter().any(|pat| pkg_pattern_matches(pat, pkg))
    }

    fn resolve_uncached(&self, dir: &Path, pkg_root: &Path, specifier: &str) -> Option<PathBuf> {
        if !self.package_allowed(specifier) {
            return None;
        }
        if let Ok(res) = self.inner.resolve(dir, specifier) {
            return Some(res.full_path());
        }
        if let Some(fb) = &self.fallback_inner {
            if let Ok(res) = fb.resolve(dir, specifier) {
                return Some(res.full_path());
            }
        }
        // Fallback prefix aliases (e.g. `@/` -> `src/`) relative to nearest package root or config root.
        for (prefix, target) in &self.fallback_aliases {
            if let Some(rest) = specifier.strip_prefix(prefix) {
                for base in [pkg_root, self.root_dir.as_path()] {
                    let candidate = base.join(target).join(rest);
                    if let Some(cand_str) = candidate.to_str() {
                        if let Ok(res) = self.inner.resolve(base, cand_str) {
                            return Some(res.full_path());
                        }
                    }
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn resolves_tsconfig_paths_and_relative_imports() {
        let tmp = TempDir::new().unwrap();
        fs::write(
            tmp.path().join("tsconfig.json"),
            r#"{
              "compilerOptions": {
                "baseUrl": ".",
                "paths": { "@/*": ["src/*"] }
              }
            }"#,
        )
        .unwrap();
        fs::create_dir_all(tmp.path().join("src/components")).unwrap();
        let button = tmp.path().join("src/components/button.tsx");
        fs::write(&button, "export function Button() { return null; }").unwrap();
        let page = tmp.path().join("src/page.tsx");
        fs::write(&page, "import { Button } from '@/components/button';").unwrap();

        let resolver = ModuleResolver::new(tmp.path().to_path_buf(), &ResolveConfig::default());
        let resolved = resolver.resolve(&page, "@/components/button").unwrap();
        assert_eq!(
            fs::canonicalize(resolved).unwrap(),
            fs::canonicalize(button).unwrap()
        );
    }
}
