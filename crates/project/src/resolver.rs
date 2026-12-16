use std::path::{Path, PathBuf};

use oxc_resolver::{ResolveOptions, Resolver, TsconfigDiscovery, TsconfigOptions, TsconfigReferences};
use systomic_config::ResolveConfig;

/// Project module resolver backed by `oxc_resolver` with automatic `tsconfig.json` discovery.
pub struct ModuleResolver {
    inner: Resolver,
    root_dir: PathBuf,
    fallback_aliases: Vec<(String, String)>,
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

        Self {
            inner: Resolver::new(options),
            root_dir,
            fallback_aliases,
        }
    }

    /// Resolve `specifier` imported from `from_file`.
    pub fn resolve(&self, from_file: &Path, specifier: &str) -> Option<PathBuf> {
        let canonical_file =
            std::fs::canonicalize(from_file).unwrap_or_else(|_| from_file.to_path_buf());
        if let Ok(res) = self.inner.resolve_file(&canonical_file, specifier) {
            return Some(res.full_path());
        }
        // Fallback prefix aliases (e.g. `@/` -> `src/`) if not resolved via tsconfig.
        for (prefix, target) in &self.fallback_aliases {
            if let Some(rest) = specifier.strip_prefix(prefix) {
                let candidate = self.root_dir.join(target).join(rest);
                if let Ok(res) = self.inner.resolve(&self.root_dir, candidate.to_str()?) {
                    return Some(res.full_path());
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
