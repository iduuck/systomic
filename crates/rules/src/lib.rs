pub mod classes;
pub mod diagnostic;
pub mod rules;
pub mod suppressions;

use std::fs;
use std::path::{Path, PathBuf};

use oxc_allocator::Allocator;
use oxc_ast::ast::Program;
use raffia::ast::Stylesheet;
use rayon::prelude::*;
use serde::Serialize;
use serde_json::Value;
use systomic_config::{ResolvedConfig, Severity, StylingConfig};
use systomic_project::{
    CssSyntax, FileKind, LineIndex, ProjectFile, discover_files, extract_embedded_styles,
    parse_css, parse_js, source_type_for_path,
};

pub use diagnostic::{Diagnostic, TextEdit, apply_edits};
pub use suppressions::Suppressions;

const MAX_FIX_PASSES: usize = 10;

/// Shared context passed to JS/TS/JSX rules for a single file.
pub struct JsRuleContext<'a, 'b> {
    pub file: &'b Path,
    pub source: &'a str,
    pub line_index: &'b LineIndex,
    pub program: &'b Program<'a>,
    pub severity: Severity,
    pub options: &'b Value,
    pub styling: &'b StylingConfig,
    pub diagnostics: &'b mut Vec<Diagnostic>,
}

/// Shared context passed to CSS/SCSS/`<style>` rules for a single stylesheet block.
pub struct CssRuleContext<'a, 'b> {
    pub file: &'b Path,
    pub host_source: &'a str,
    pub block_source: &'a str,
    pub block_offset: usize,
    pub line_index: &'b LineIndex,
    pub stylesheet: &'b Stylesheet<'a>,
    pub severity: Severity,
    pub options: &'b Value,
    pub styling: &'b StylingConfig,
    pub diagnostics: &'b mut Vec<Diagnostic>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LintReport {
    pub files_checked: usize,
    pub files_fixed: usize,
    pub diagnostics: Vec<Diagnostic>,
}

impl LintReport {
    pub fn error_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Warn)
            .count()
    }
}

/// Lint a single in-memory source string.
pub fn lint_source(
    path: &Path,
    rel_path: &Path,
    kind: FileKind,
    source: &str,
    config: &ResolvedConfig,
) -> Vec<Diagnostic> {
    let line_index = LineIndex::new(source);
    let suppressions = Suppressions::parse(source);
    let mut diagnostics = Vec::new();

    match kind {
        FileKind::Js => {
            if let Some(source_type) = source_type_for_path(path) {
                let allocator = Allocator::default();
                let parsed = parse_js(&allocator, source, source_type);

                if let Some(setting) =
                    config.rule_for_file(rel_path, rules::prefer_focus_visible::RULE_NAME)
                {
                    if setting.severity != Severity::Off {
                        let mut ctx = JsRuleContext {
                            file: path,
                            source,
                            line_index: &line_index,
                            program: &parsed.program,
                            severity: setting.severity,
                            options: &setting.options,
                            styling: &config.styling,
                            diagnostics: &mut diagnostics,
                        };
                        rules::prefer_focus_visible::check_js(&mut ctx);
                    }
                }
            }
        }
        FileKind::Css | FileKind::Scss => {
            let syntax = if kind == FileKind::Scss {
                CssSyntax::Scss
            } else {
                CssSyntax::Css
            };
            if let Ok(sheet) = parse_css(source, syntax) {
                if let Some(setting) =
                    config.rule_for_file(rel_path, rules::prefer_focus_visible::RULE_NAME)
                {
                    if setting.severity != Severity::Off {
                        let mut ctx = CssRuleContext {
                            file: path,
                            host_source: source,
                            block_source: source,
                            block_offset: 0,
                            line_index: &line_index,
                            stylesheet: &sheet,
                            severity: setting.severity,
                            options: &setting.options,
                            styling: &config.styling,
                            diagnostics: &mut diagnostics,
                        };
                        rules::prefer_focus_visible::check_css(&mut ctx);
                    }
                }
            }
        }
        FileKind::EmbeddedHtml => {
            for block in extract_embedded_styles(source) {
                if let Ok(sheet) = parse_css(block.source, block.syntax) {
                    if let Some(setting) =
                        config.rule_for_file(rel_path, rules::prefer_focus_visible::RULE_NAME)
                    {
                        if setting.severity != Severity::Off {
                            let mut ctx = CssRuleContext {
                                file: path,
                                host_source: source,
                                block_source: block.source,
                                block_offset: block.offset,
                                line_index: &line_index,
                                stylesheet: &sheet,
                                severity: setting.severity,
                                options: &setting.options,
                                styling: &config.styling,
                                diagnostics: &mut diagnostics,
                            };
                            rules::prefer_focus_visible::check_css(&mut ctx);
                        }
                    }
                }
            }
        }
    }

    diagnostics.retain(|d| !suppressions.is_suppressed(d.line, &d.rule));
    diagnostics.sort_by_key(|d| (d.line, d.column, d.start));
    diagnostics
}

/// Run multi-pass autofixing on an in-memory source string.
/// Returns `(remaining_diagnostics, Some(fixed_source))` if at least one edit was applied.
pub fn lint_and_fix_source(
    path: &Path,
    rel_path: &Path,
    kind: FileKind,
    source: &str,
    config: &ResolvedConfig,
) -> (Vec<Diagnostic>, Option<String>) {
    let mut current = source.to_string();
    let mut modified = false;

    for _ in 0..MAX_FIX_PASSES {
        let diags = lint_source(path, rel_path, kind, &current, config);
        let edits: Vec<TextEdit> = diags.iter().filter_map(|d| d.fix.clone()).collect();
        if edits.is_empty() {
            return (diags, if modified { Some(current) } else { None });
        }
        let (next, applied) = apply_edits(&current, &edits);
        if applied == 0 || next == current {
            return (diags, if modified { Some(current) } else { None });
        }
        current = next;
        modified = true;
    }

    let final_diags = lint_source(path, rel_path, kind, &current, config);
    (final_diags, if modified { Some(current) } else { None })
}

/// Lint (and optionally autofix) an entire project in parallel using `rayon`.
pub fn lint_project(config: &ResolvedConfig, targets: &[PathBuf], fix: bool) -> LintReport {
    let files: Vec<ProjectFile> = discover_files(config, targets);
    let files_checked = files.len();

    let results: Vec<(Vec<Diagnostic>, bool)> = files
        .par_iter()
        .map(|file| {
            let Ok(source) = fs::read_to_string(&file.path) else {
                return (Vec::new(), false);
            };
            if fix {
                let (diags, updated) =
                    lint_and_fix_source(&file.path, &file.rel_path, file.kind, &source, config);
                if let Some(new_source) = updated {
                    let _ = fs::write(&file.path, new_source);
                    return (diags, true);
                }
                (diags, false)
            } else {
                let diags = lint_source(&file.path, &file.rel_path, file.kind, &source, config);
                (diags, false)
            }
        })
        .collect();

    let mut diagnostics = Vec::new();
    let mut files_fixed = 0usize;
    for (diags, fixed) in results {
        if fixed {
            files_fixed += 1;
        }
        diagnostics.extend(diags);
    }

    diagnostics.sort_by(|a, b| {
        a.file
            .cmp(&b.file)
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.column.cmp(&b.column))
    });

    LintReport {
        files_checked,
        files_fixed,
        diagnostics,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use systomic_config::RuleSetting;

    fn default_cfg() -> ResolvedConfig {
        ResolvedConfig::default_recommended(PathBuf::from("."))
    }

    #[test]
    fn focus_visible_js_and_autofix_parity() {
        let cfg = default_cfg();

        for valid in [
            r#"<button className="focus-visible:ring-2" />"#,
            r#"<div className="focus-within:ring-2" />"#,
            r#"<input className="focus:ring-2" />"#,
            r#"<a className={cn("group-focus-visible:underline", active && "peer-focus-visible:text-primary")} />"#,
            r#"const label = "focus:ring-2";"#,
        ] {
            let diags = lint_source(
                Path::new("test.tsx"),
                Path::new("test.tsx"),
                FileKind::Js,
                valid,
                &cfg,
            );
            assert!(diags.is_empty(), "expected clean for `{valid}`, got {diags:?}");
        }

        let src = r#"<a className={cn("md:focus:outline-none", open ? "group-focus:underline" : "peer-focus/item:text-primary")} />"#;
        let (remaining, fixed) = lint_and_fix_source(
            Path::new("test.tsx"),
            Path::new("test.tsx"),
            FileKind::Js,
            src,
            &cfg,
        );
        assert!(remaining.is_empty());
        assert_eq!(
            fixed.unwrap(),
            r#"<a className={cn("md:focus-visible:outline-none", open ? "group-focus-visible:underline" : "peer-focus-visible/item:text-primary")} />"#
        );

        let cva_src = "const styles = cva(`focus:ring-2 ${base}`, { variants: { tone: { ghost: \"focus:bg-muted\" } } });";
        let (remaining, fixed) = lint_and_fix_source(
            Path::new("test.tsx"),
            Path::new("test.tsx"),
            FileKind::Js,
            cva_src,
            &cfg,
        );
        assert!(remaining.is_empty());
        assert_eq!(
            fixed.unwrap(),
            "const styles = cva(`focus-visible:ring-2 ${base}`, { variants: { tone: { ghost: \"focus-visible:bg-muted\" } } });"
        );

        let stylex_src = "import * as stylex from \"@stylexjs/stylex\";\nconst styles = stylex.create({ button: { outline: { default: \"none\", \":focus\": \"2px solid\" } } });";
        let (remaining, fixed) = lint_and_fix_source(
            Path::new("test.tsx"),
            Path::new("test.tsx"),
            FileKind::Js,
            stylex_src,
            &cfg,
        );
        assert!(remaining.is_empty());
        assert_eq!(
            fixed.unwrap(),
            "import * as stylex from \"@stylexjs/stylex\";\nconst styles = stylex.create({ button: { outline: { default: \"none\", \":focus-visible\": \"2px solid\" } } });"
        );

        let mut custom_cfg = default_cfg();
        custom_cfg.rules.insert(
            "prefer-focus-visible".to_string(),
            RuleSetting {
                severity: Severity::Error,
                options: json!({ "ignoreElements": [] }),
            },
        );
        let (_, fixed) = lint_and_fix_source(
            Path::new("test.tsx"),
            Path::new("test.tsx"),
            FileKind::Js,
            r#"<input className="focus:ring-2" />"#,
            &custom_cfg,
        );
        assert_eq!(fixed.unwrap(), r#"<input className="focus-visible:ring-2" />"#);
    }

    #[test]
    fn focus_visible_css_scss_and_astro_parity() {
        let cfg = default_cfg();

        let css = ".btn:focus { outline: none; }\ninput:focus { border-color: blue; }\n.chip { @apply focus:ring-2; }\n";
        let (remaining, fixed) = lint_and_fix_source(
            Path::new("styles.css"),
            Path::new("styles.css"),
            FileKind::Css,
            css,
            &cfg,
        );
        assert!(remaining.is_empty());
        assert_eq!(
            fixed.unwrap(),
            ".btn:focus-visible { outline: none; }\ninput:focus { border-color: blue; }\n.chip { @apply focus-visible:ring-2; }\n"
        );

        let astro = "<button>Hi</button>\n<style>\n.card:focus { outline: 2px solid; }\n</style>\n";
        let (remaining, fixed) = lint_and_fix_source(
            Path::new("Card.astro"),
            Path::new("Card.astro"),
            FileKind::EmbeddedHtml,
            astro,
            &cfg,
        );
        assert!(remaining.is_empty());
        assert_eq!(
            fixed.unwrap(),
            "<button>Hi</button>\n<style>\n.card:focus-visible { outline: 2px solid; }\n</style>\n"
        );
    }
}
