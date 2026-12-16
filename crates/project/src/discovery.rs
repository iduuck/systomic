use std::path::{Path, PathBuf};

use ignore::WalkBuilder;
use systomic_config::ResolvedConfig;

use crate::relative_to_root;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Js,
    Css,
    Scss,
    EmbeddedHtml,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFile {
    pub path: PathBuf,
    pub rel_path: PathBuf,
    pub kind: FileKind,
}

pub fn classify_file(path: &Path) -> Option<FileKind> {
    let ext = path.extension()?.to_str()?;
    match ext {
        "ts" | "tsx" | "js" | "jsx" | "mts" | "cts" | "mjs" | "cjs" => Some(FileKind::Js),
        "css" => Some(FileKind::Css),
        "scss" => Some(FileKind::Scss),
        "astro" | "vue" | "svelte" => Some(FileKind::EmbeddedHtml),
        _ => None,
    }
}

/// Discover all lintable JS/TS/JSX/TSX/CSS/SCSS/embedded-style files under `targets`,
/// respecting `.gitignore` and `config.ignore`.
pub fn discover_files(config: &ResolvedConfig, targets: &[PathBuf]) -> Vec<ProjectFile> {
    let roots: Vec<PathBuf> = if targets.is_empty() {
        vec![config.root_dir.clone()]
    } else {
        targets.to_vec()
    };

    let mut files = Vec::new();
    for root in roots {
        let canonical_root = std::fs::canonicalize(&root).unwrap_or(root);
        if canonical_root.is_file() {
            if let Some(kind) = classify_file(&canonical_root) {
                let rel_path = relative_to_root(&config.root_dir, &canonical_root);
                if !config.is_ignored(&rel_path) {
                    files.push(ProjectFile {
                        path: canonical_root,
                        rel_path,
                        kind,
                    });
                }
            }
            continue;
        }

        let mut walker = WalkBuilder::new(&canonical_root);
        walker
            .hidden(true)
            .git_ignore(true)
            .git_global(true)
            .git_exclude(true)
            .filter_entry(|entry| {
                if entry.file_type().is_some_and(|ft| ft.is_dir()) {
                    let name = entry.file_name().to_str().unwrap_or("");
                    if matches!(name, "node_modules" | ".git" | "target" | "dist" | ".next" | ".astro") {
                        return false;
                    }
                }
                true
            });

        for entry in walker.build().flatten() {
            if !entry.file_type().is_some_and(|ft| ft.is_file()) {
                continue;
            }
            let path = entry.into_path();
            let Some(kind) = classify_file(&path) else {
                continue;
            };
            let rel_path = relative_to_root(&config.root_dir, &path);
            if config.is_ignored(&rel_path) {
                continue;
            }
            files.push(ProjectFile {
                path,
                rel_path,
                kind,
            });
        }
    }

    files.sort_by(|a, b| a.path.cmp(&b.path));
    files.dedup_by(|a, b| a.path == b.path);
    files
}
