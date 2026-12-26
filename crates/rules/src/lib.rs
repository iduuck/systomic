pub mod classes;
pub mod diagnostic;
pub mod helpers;
pub mod rules;
pub mod suppressions;

use std::cell::OnceCell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use oxc_allocator::Allocator;
use oxc_ast::ast::Program;
use oxc_semantic::{Semantic, SemanticBuilder};
use raffia::ast::Stylesheet;
use rayon::prelude::*;
use serde::Serialize;
use serde_json::Value;
use systomic_config::{OverlaysConfig, ResolvedConfig, Severity, StylingConfig};
use systomic_project::{
    CssSyntax, FileKind, LineCol, LineIndex, ProjectFile, discover_files, extract_embedded_styles,
    parse_css, parse_js, source_type_for_path,
};

use crate::classes::LocalConsts;
use crate::helpers::css_lookup::FileStylesheets;
use crate::helpers::css_walk::{CssKeyframeDecl, CssRuleInfo, collect_css_sheet};
use crate::helpers::project_index::{ModuleSummary, ProjectIndex};
use crate::helpers::styles::StyleResolver;

pub use diagnostic::{Diagnostic, TextEdit, apply_edits};
pub use suppressions::Suppressions;

const MAX_FIX_PASSES: usize = 10;

/// Shared per-file lazy caches for JS/TS/JSX rules so heavy analyses run at most once per file.
pub struct JsFileCache<'a> {
    line_index: OnceCell<LineIndex>,
    semantic: OnceCell<Semantic<'a>>,
    styles: OnceCell<StyleResolver<'a, 'a>>,
    consts: OnceCell<LocalConsts<'a, 'a>>,
    module_summary: OnceCell<Arc<ModuleSummary>>,
    stylesheets: OnceCell<FileStylesheets>,
}

impl<'a> JsFileCache<'a> {
    fn new() -> Self {
        Self {
            line_index: OnceCell::new(),
            semantic: OnceCell::new(),
            styles: OnceCell::new(),
            consts: OnceCell::new(),
            module_summary: OnceCell::new(),
            stylesheets: OnceCell::new(),
        }
    }
}

/// Shared context passed to JS/TS/JSX rules for a single file.
pub struct JsRuleContext<'a, 'b> {
    pub file: &'b Path,
    pub rel_path: &'b Path,
    pub source: &'a str,
    pub program: &'a Program<'a>,
    cache: &'a JsFileCache<'a>,
    pub project: &'b ProjectIndex,
    pub overlays: &'b OverlaysConfig,
    pub severity: Severity,
    pub options: &'b Value,
    pub styling: &'b StylingConfig,
    pub diagnostics: &'b mut Vec<Diagnostic>,
}

impl<'a, 'b> JsRuleContext<'a, 'b> {
    #[inline]
    pub fn has_custom_options(&self) -> bool {
        self.options.as_object().is_some_and(|m| !m.is_empty())
    }

    #[inline]
    pub fn line_col(&self, byte_offset: usize) -> LineCol {
        let idx = self.cache.line_index.get_or_init(|| LineIndex::new(self.source));
        idx.line_col(self.source, byte_offset)
    }

    #[inline]
    pub fn semantic(&self) -> &'a Semantic<'a> {
        self.cache
            .semantic
            .get_or_init(|| SemanticBuilder::new().build(self.program).semantic)
    }

    #[inline]
    pub fn styles(&self) -> &'a StyleResolver<'a, 'a> {
        self.cache
            .styles
            .get_or_init(|| StyleResolver::new(self.program))
    }

    #[inline]
    pub fn consts(&self) -> &'a LocalConsts<'a, 'a> {
        self.cache
            .consts
            .get_or_init(|| LocalConsts::collect(self.program))
    }

    #[inline]
    pub fn module_summary(&self) -> &'a Arc<ModuleSummary> {
        self.cache.module_summary.get_or_init(|| {
            Arc::new(ProjectIndex::summarize_program(
                self.file,
                self.source,
                self.program,
            ))
        })
    }

    #[inline]
    pub fn stylesheets(&self) -> &'a FileStylesheets {
        self.cache.stylesheets.get_or_init(|| {
            FileStylesheets::collect(
                self.file,
                self.program,
                &self.styling.stylesheets,
                self.project,
            )
        })
    }
}

/// Shared context passed to CSS/SCSS/`<style>` rules for a single stylesheet block.
pub struct CssRuleContext<'a, 'b> {
    pub file: &'b Path,
    pub rel_path: &'b Path,
    pub host_source: &'a str,
    pub block_source: &'a str,
    pub block_offset: usize,
    line_index: &'b OnceCell<LineIndex>,
    pub stylesheet: &'b Stylesheet<'a>,
    pub css_rules: &'b [CssRuleInfo<'a>],
    pub css_keyframes: &'b HashMap<&'a str, Vec<CssKeyframeDecl<'a>>>,
    pub severity: Severity,
    pub options: &'b Value,
    pub styling: &'b StylingConfig,
    pub diagnostics: &'b mut Vec<Diagnostic>,
}

impl<'a, 'b> CssRuleContext<'a, 'b> {
    #[inline]
    pub fn has_custom_options(&self) -> bool {
        self.options.as_object().is_some_and(|m| !m.is_empty())
    }

    #[inline]
    pub fn line_col(&self, byte_offset: usize) -> LineCol {
        let idx = self
            .line_index
            .get_or_init(|| LineIndex::new(self.host_source));
        idx.line_col(self.host_source, byte_offset)
    }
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

type JsRuleFn = fn(&mut JsRuleContext<'_, '_>);
type CssRuleFn = fn(&mut CssRuleContext<'_, '_>);

const JS_RULES: &[(&str, JsRuleFn)] = &[
    (rules::prefer_focus_visible::RULE_NAME, rules::prefer_focus_visible::check_js),
    (rules::prefer_dvh::RULE_NAME, rules::prefer_dvh::check_js),
    (rules::max_blur::RULE_NAME, rules::max_blur::check_js),
    (rules::prefer_temporal_over_libraries::RULE_NAME, rules::prefer_temporal_over_libraries::check_js),
    (rules::prefer_temporal::RULE_NAME, rules::prefer_temporal::check_js),
    (rules::interactive_cursor::RULE_NAME, rules::interactive_cursor::check_js),
    (rules::require_interactive_select_none::RULE_NAME, rules::require_interactive_select_none::check_js),
    (rules::require_animated_icon_swap::RULE_NAME, rules::require_animated_icon_swap::check_js),
    (rules::require_animated_text_swap::RULE_NAME, rules::require_animated_text_swap::check_js),
    (rules::letter_spacing::RULE_NAME, rules::letter_spacing::check_js),
    (rules::no_hardcoded_values::RULE_NAME, rules::no_hardcoded_values::check_js),
    (rules::prefer_semantic_colors::RULE_NAME, rules::prefer_semantic_colors::check_js),
    (rules::no_native_scrollbar::RULE_NAME, rules::no_native_scrollbar::check_js),
    (rules::prefer_transition::RULE_NAME, rules::prefer_transition::check_js),
    (rules::min_input_font_size::RULE_NAME, rules::min_input_font_size::check_js),
    (rules::min_hit_area::RULE_NAME, rules::min_hit_area::check_js),
    (rules::require_concentric_radius::RULE_NAME, rules::require_concentric_radius::check_js),
    (rules::require_origin_aware_scale::RULE_NAME, rules::require_origin_aware_scale::check_js),
    (rules::require_dropdown_scroll_padding::RULE_NAME, rules::require_dropdown_scroll_padding::check_js),
    (rules::max_animation_duration::RULE_NAME, rules::max_animation_duration::check_js),
    (rules::require_tabular_nums::RULE_NAME, rules::require_tabular_nums::check_js),
    (rules::require_skeleton::RULE_NAME, rules::require_skeleton::check_js),
    (rules::no_conditional_overlay::RULE_NAME, rules::no_conditional_overlay::check_js),
    (rules::no_conditional_exit_content::RULE_NAME, rules::no_conditional_exit_content::check_js),
    (rules::prefer_component::RULE_NAME, rules::prefer_component::check_js),
    (rules::require_parent::RULE_NAME, rules::require_parent::check_js),
    (rules::require_parts::RULE_NAME, rules::require_parts::check_js),
    (rules::component_icons::RULE_NAME, rules::component_icons::check_js),
    (rules::component_overrides::RULE_NAME, rules::component_overrides::check_js),
    (rules::allowed_children::RULE_NAME, rules::allowed_children::check_js),
];

const CSS_RULES: &[(&str, CssRuleFn)] = &[
    (rules::prefer_focus_visible::RULE_NAME, rules::prefer_focus_visible::check_css),
    (rules::prefer_dvh::RULE_NAME, rules::prefer_dvh::check_css),
    (rules::max_blur::RULE_NAME, rules::max_blur::check_css),
    (rules::interactive_cursor::RULE_NAME, rules::interactive_cursor::check_css),
    (rules::require_interactive_select_none::RULE_NAME, rules::require_interactive_select_none::check_css),
    (rules::letter_spacing::RULE_NAME, rules::letter_spacing::check_css),
    (rules::prefer_semantic_colors::RULE_NAME, rules::prefer_semantic_colors::check_css),
    (rules::no_native_scrollbar::RULE_NAME, rules::no_native_scrollbar::check_css),
    (rules::prefer_transition::RULE_NAME, rules::prefer_transition::check_css),
    (rules::min_input_font_size::RULE_NAME, rules::min_input_font_size::check_css),
    (rules::min_hit_area::RULE_NAME, rules::min_hit_area::check_css),
    (rules::require_concentric_radius::RULE_NAME, rules::require_concentric_radius::check_css),
    (rules::require_origin_aware_scale::RULE_NAME, rules::require_origin_aware_scale::check_css),
    (rules::require_dropdown_scroll_padding::RULE_NAME, rules::require_dropdown_scroll_padding::check_css),
    (rules::max_animation_duration::RULE_NAME, rules::max_animation_duration::check_css),
];

#[allow(clippy::too_many_arguments)]
fn run_css_block(
    path: &Path,
    rel_path: &Path,
    host_source: &str,
    block_source: &str,
    block_offset: usize,
    syntax: CssSyntax,
    line_index: &OnceCell<LineIndex>,
    config: &ResolvedConfig,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Ok(sheet) = parse_css(block_source, syntax) else {
        return;
    };
    let css_sheet = collect_css_sheet(&sheet, block_source, block_offset);
    let effective = config.rules_for_file(rel_path);
    for &(name, runner) in CSS_RULES {
        let Some(setting) = effective.get(name) else {
            continue;
        };
        if setting.severity == Severity::Off {
            continue;
        }
        let mut ctx = CssRuleContext {
            file: path,
            rel_path,
            host_source,
            block_source,
            block_offset,
            line_index,
            stylesheet: &sheet,
            css_rules: &css_sheet.rules,
            css_keyframes: &css_sheet.keyframes,
            severity: setting.severity,
            options: &setting.options,
            styling: &config.styling,
            diagnostics,
        };
        runner(&mut ctx);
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
    let project = ProjectIndex::new(config.root_dir.clone(), &config.resolve);
    lint_source_with_index(path, rel_path, kind, source, config, &project)
}

fn lint_source_with_index(
    path: &Path,
    rel_path: &Path,
    kind: FileKind,
    source: &str,
    config: &ResolvedConfig,
    project: &ProjectIndex,
) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();

    match kind {
        FileKind::Js => {
            if let Some(source_type) = source_type_for_path(path) {
                let allocator = Allocator::default();
                let parsed = parse_js(&allocator, source, source_type);
                let cache = JsFileCache::new();
                let effective = config.rules_for_file(rel_path);

                for &(name, runner) in JS_RULES {
                    let Some(setting) = effective.get(name) else {
                        continue;
                    };
                    if setting.severity == Severity::Off {
                        continue;
                    }
                    let mut ctx = JsRuleContext {
                        file: path,
                        rel_path,
                        source,
                        program: &parsed.program,
                        cache: &cache,
                        project,
                        overlays: &config.overlays,
                        severity: setting.severity,
                        options: &setting.options,
                        styling: &config.styling,
                        diagnostics: &mut diagnostics,
                    };
                    runner(&mut ctx);
                }
            }
        }
        FileKind::Css | FileKind::Scss => {
            let syntax = if kind == FileKind::Scss {
                CssSyntax::Scss
            } else {
                CssSyntax::Css
            };
            let line_index = OnceCell::new();
            run_css_block(
                path,
                rel_path,
                source,
                source,
                0,
                syntax,
                &line_index,
                config,
                &mut diagnostics,
            );
        }
        FileKind::EmbeddedHtml => {
            let line_index = OnceCell::new();
            for block in extract_embedded_styles(source) {
                run_css_block(
                    path,
                    rel_path,
                    source,
                    block.source,
                    block.offset,
                    block.syntax,
                    &line_index,
                    config,
                    &mut diagnostics,
                );
            }
        }
    }

    if !diagnostics.is_empty() {
        let suppressions = Suppressions::parse(source);
        diagnostics.retain(|d| !suppressions.is_suppressed(d.line, &d.rule));
        diagnostics.sort_by_key(|d| (d.line, d.column, d.start));
    }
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
    let project = ProjectIndex::new(config.root_dir.clone(), &config.resolve);
    lint_and_fix_source_with_index(path, rel_path, kind, source, config, &project)
}

fn lint_and_fix_source_with_index(
    path: &Path,
    rel_path: &Path,
    kind: FileKind,
    source: &str,
    config: &ResolvedConfig,
    project: &ProjectIndex,
) -> (Vec<Diagnostic>, Option<String>) {
    let mut current = source.to_string();
    let mut modified = false;

    for _ in 0..MAX_FIX_PASSES {
        let diags = lint_source_with_index(path, rel_path, kind, &current, config, project);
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

    let final_diags = lint_source_with_index(path, rel_path, kind, &current, config, project);
    (final_diags, if modified { Some(current) } else { None })
}

/// Lint (and optionally autofix) an entire project in parallel using `rayon`.
pub fn lint_project(config: &ResolvedConfig, targets: &[PathBuf], fix: bool) -> LintReport {
    let files: Vec<ProjectFile> = discover_files(config, targets);
    let files_checked = files.len();
    let project = ProjectIndex::new(config.root_dir.clone(), &config.resolve);

    let results: Vec<(Vec<Diagnostic>, bool)> = files
        .par_iter()
        .map(|file| {
            let Ok(source) = fs::read_to_string(&file.path) else {
                return (Vec::new(), false);
            };
            if fix {
                let (diags, updated) = lint_and_fix_source_with_index(
                    &file.path,
                    &file.rel_path,
                    file.kind,
                    &source,
                    config,
                    &project,
                );
                if let Some(new_source) = updated {
                    let _ = fs::write(&file.path, new_source);
                    return (diags, true);
                }
                (diags, false)
            } else {
                let diags = lint_source_with_index(
                    &file.path,
                    &file.rel_path,
                    file.kind,
                    &source,
                    config,
                    &project,
                );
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

    fn single_rule_cfg(rule: &str, options: Value) -> ResolvedConfig {
        let mut cfg = ResolvedConfig::default_recommended(PathBuf::from("."));
        cfg.rules.clear();
        cfg.rules.insert(
            rule.to_string(),
            RuleSetting {
                severity: Severity::Error,
                options,
            },
        );
        cfg
    }

    #[test]
    fn focus_visible_js_and_autofix_parity() {
        let cfg = single_rule_cfg("prefer-focus-visible", json!({}));

        for valid in [
            r#"<button className="focus-visible:ring-2" />"#,
            r#"<div className="focus-within:ring-2" />"#,
            r#"<input className="focus:ring-2" />"#,
            r#"<a className={cn("group-focus-visible:underline", active && "peer-focus-visible:text-primary")} />"#,
            r#"const label = "focus:ring-2";"#,
        ] {
            let diags = lint_source(Path::new("test.tsx"), Path::new("test.tsx"), FileKind::Js, valid, &cfg);
            assert!(diags.is_empty(), "expected clean for `{valid}`, got {diags:?}");
        }

        let src = r#"<a className={cn("md:focus:outline-none", open ? "group-focus:underline" : "peer-focus/item:text-primary")} />"#;
        let (remaining, fixed) = lint_and_fix_source(Path::new("test.tsx"), Path::new("test.tsx"), FileKind::Js, src, &cfg);
        assert!(remaining.is_empty());
        assert_eq!(
            fixed.unwrap(),
            r#"<a className={cn("md:focus-visible:outline-none", open ? "group-focus-visible:underline" : "peer-focus-visible/item:text-primary")} />"#
        );

        let custom_cfg = single_rule_cfg("prefer-focus-visible", json!({ "ignoreElements": [] }));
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
        let cfg = single_rule_cfg("prefer-focus-visible", json!({}));

        let css = ".btn:focus { outline: none; }\ninput:focus { border-color: blue; }\n.chip { @apply focus:ring-2; }\n";
        let (remaining, fixed) = lint_and_fix_source(Path::new("styles.css"), Path::new("styles.css"), FileKind::Css, css, &cfg);
        assert!(remaining.is_empty());
        assert_eq!(
            fixed.unwrap(),
            ".btn:focus-visible { outline: none; }\ninput:focus { border-color: blue; }\n.chip { @apply focus-visible:ring-2; }\n"
        );

        let astro = "<button>Hi</button>\n<style>\n.card:focus { outline: 2px solid; }\n</style>\n";
        let (remaining, fixed) = lint_and_fix_source(Path::new("Card.astro"), Path::new("Card.astro"), FileKind::EmbeddedHtml, astro, &cfg);
        assert!(remaining.is_empty());
        assert_eq!(
            fixed.unwrap(),
            "<button>Hi</button>\n<style>\n.card:focus-visible { outline: 2px solid; }\n</style>\n"
        );
    }

    #[test]
    fn wave1_autofix_smoke_tests() {
        let cfg = single_rule_cfg("no-hardcoded-values", json!({}));
        let (rem, fixed) = lint_and_fix_source(
            Path::new("a.tsx"),
            Path::new("a.tsx"),
            FileKind::Js,
            r#"<div className="p-[12px] rounded-[8px] text-[14px]" />"#,
            &cfg,
        );
        assert!(rem.is_empty());
        assert_eq!(fixed.unwrap(), r#"<div className="p-3 rounded-lg text-sm" />"#);

        let ptr_cfg = single_rule_cfg("interactive-cursor", json!({}));
        let (rem, fixed) = lint_and_fix_source(
            Path::new("a.tsx"),
            Path::new("a.tsx"),
            FileKind::Js,
            r#"<button className="px-3">Save</button>"#,
            &ptr_cfg,
        );
        assert!(rem.is_empty());
        assert_eq!(fixed.unwrap(), r#"<button className="px-3 cursor-pointer">Save</button>"#);

        let def_cfg = single_rule_cfg("interactive-cursor", json!({ "cursor": "default" }));
        let (rem, fixed) = lint_and_fix_source(
            Path::new("a.tsx"),
            Path::new("a.tsx"),
            FileKind::Js,
            r#"<button className="px-3 cursor-pointer">Save</button>"#,
            &def_cfg,
        );
        assert!(rem.is_empty());
        assert_eq!(fixed.unwrap(), r#"<button className="px-3">Save</button>"#);

        let ls_cfg = single_rule_cfg("letter-spacing", json!({}));
        let (rem, fixed) = lint_and_fix_source(
            Path::new("a.css"),
            Path::new("a.css"),
            FileKind::Css,
            ".title { letter-spacing: 0.05em; }\n",
            &ls_cfg,
        );
        assert!(rem.is_empty());
        assert_eq!(fixed.unwrap(), ".title { letter-spacing: 0; }\n");

        let blur_cfg = single_rule_cfg("max-blur", json!({}));
        let (rem, fixed) = lint_and_fix_source(
            Path::new("a.css"),
            Path::new("a.css"),
            FileKind::Css,
            ".glass { backdrop-filter: blur(40px); }\n",
            &blur_cfg,
        );
        assert!(rem.is_empty());
        assert_eq!(fixed.unwrap(), ".glass { backdrop-filter: blur(20px); }\n");

        let tmp_cfg = single_rule_cfg("prefer-temporal", json!({ "source": "temporal-polyfill" }));
        let (rem, fixed) = lint_and_fix_source(
            Path::new("a.ts"),
            Path::new("a.ts"),
            FileKind::Js,
            "const now = Temporal.Now.instant();\n",
            &tmp_cfg,
        );
        assert!(rem.is_empty());
        assert_eq!(
            fixed.unwrap(),
            "import { Temporal } from \"temporal-polyfill\";\nconst now = Temporal.Now.instant();\n"
        );
        let shadowed = lint_source(
            Path::new("a.ts"),
            Path::new("a.ts"),
            FileKind::Js,
            "function f(Date: any) { return new Date(); }",
            &single_rule_cfg("prefer-temporal", json!({})),
        );
        assert!(shadowed.is_empty());
    }

    #[test]
    fn wave2_autofix_smoke_tests() {
        let sb_cfg = single_rule_cfg("no-native-scrollbar", json!({}));
        let (rem, fixed) = lint_and_fix_source(
            Path::new("a.tsx"),
            Path::new("a.tsx"),
            FileKind::Js,
            r#"<ol className="max-h-80 overflow-y-auto"><li /></ol>"#,
            &sb_cfg,
        );
        assert!(rem.is_empty());
        assert_eq!(
            fixed.unwrap(),
            r#"<ol className="max-h-80 overflow-y-auto scrollbar-thin"><li /></ol>"#
        );

        let sp_cfg = single_rule_cfg("require-dropdown-scroll-padding", json!({}));
        let (rem, fixed) = lint_and_fix_source(
            Path::new("a.tsx"),
            Path::new("a.tsx"),
            FileKind::Js,
            r#"<Select.Content className="max-h-64 overflow-y-auto p-1"><Select.Item /></Select.Content>"#,
            &sp_cfg,
        );
        assert!(rem.is_empty());
        assert_eq!(
            fixed.unwrap(),
            r#"<Select.Content className="max-h-64 overflow-y-auto p-1 scroll-py-1"><Select.Item /></Select.Content>"#
        );
    }

    #[test]
    fn wave3_autofix_and_contract_smoke_tests() {
        let tab_cfg = single_rule_cfg("require-tabular-nums", json!({}));
        let (rem, fixed) = lint_and_fix_source(
            Path::new("a.tsx"),
            Path::new("a.tsx"),
            FileKind::Js,
            "export function Stat({ count }: { count: number }) { return <span className=\"font-medium\">{count}</span>; }",
            &tab_cfg,
        );
        assert!(rem.is_empty());
        assert_eq!(
            fixed.unwrap(),
            "export function Stat({ count }: { count: number }) { return <span className=\"font-medium tabular-nums\">{count}</span>; }"
        );

        let ov_cfg = single_rule_cfg("component-overrides", json!({}));
        let diags = lint_source(
            Path::new("a.tsx"),
            Path::new("a.tsx"),
            FileKind::Js,
            "/** @systomic-allow className placement */\nfunction Btn(props: { className?: string }) { return <button {...props} />; }\nexport const x = <Btn className=\"mt-2 bg-red-500\" />;",
            &ov_cfg,
        );
        assert_eq!(diags.len(), 1);
        assert!(diags[0].message.contains("bg-red-500"));
    }
}
