use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use systomic_config::{Reporter, Severity};
use systomic_project::{LineIndex, relative_to_root};
use systomic_rules::{Diagnostic, LintReport};
use unicode_width::UnicodeWidthChar;

const TAB_WIDTH: usize = 4;
const MAX_MULTILINE_SPAN_LINES: usize = 5;

/// Detect whether ANSI colors should be emitted for stdout.
pub fn should_use_color() -> bool {
    if std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
        return false;
    }
    if std::env::var("CLICOLOR").ok().as_deref() == Some("0") {
        return false;
    }
    if std::env::var("FORCE_COLOR")
        .ok()
        .is_some_and(|v| !v.is_empty() && v != "0")
    {
        return true;
    }
    if std::env::var("CLICOLOR_FORCE")
        .ok()
        .is_some_and(|v| !v.is_empty() && v != "0")
    {
        return true;
    }
    std::io::stdout().is_terminal()
}

/// Format a lint report using the selected reporter.
pub fn format_report(
    reporter: Reporter,
    report: &LintReport,
    root_dir: &Path,
    elapsed_ms: f64,
    use_color: bool,
) -> String {
    match reporter {
        Reporter::Pretty => format_pretty(report, root_dir, elapsed_ms, use_color),
        Reporter::Plain => format_plain(report, root_dir, elapsed_ms),
        Reporter::Json => serde_json::to_string_pretty(report).expect("report serialization"),
        Reporter::Github => format_github(report, root_dir),
    }
}

struct CachedFile {
    source: String,
    index: LineIndex,
    line_count: usize,
}

impl CachedFile {
    fn from_source(source: String) -> Self {
        let index = LineIndex::new(&source);
        let line_count = source.lines().count().max(1);
        Self {
            source,
            index,
            line_count,
        }
    }
}

struct Palette {
    color: bool,
}

impl Palette {
    fn new(color: bool) -> Self {
        Self { color }
    }

    fn paint(&self, code: &str, text: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }

    fn red(&self, text: &str) -> String {
        self.paint("31", text)
    }

    fn bold_red(&self, text: &str) -> String {
        self.paint("1;31", text)
    }

    fn yellow(&self, text: &str) -> String {
        self.paint("33", text)
    }

    fn bold_yellow(&self, text: &str) -> String {
        self.paint("1;33", text)
    }

    fn cyan(&self, text: &str) -> String {
        self.paint("36", text)
    }

    fn magenta(&self, text: &str) -> String {
        self.paint("35", text)
    }

    fn dim(&self, text: &str) -> String {
        self.paint("2", text)
    }
}

fn format_pretty(
    report: &LintReport,
    root_dir: &Path,
    elapsed_ms: f64,
    use_color: bool,
) -> String {
    let p = Palette::new(use_color);
    let mut out = String::new();
    let mut file_cache: HashMap<PathBuf, Option<CachedFile>> = HashMap::new();

    for diag in &report.diagnostics {
        if diag.severity == Severity::Off {
            continue;
        }
        let rel = relative_to_root(root_dir, &diag.file);
        let cached = file_cache
            .entry(diag.file.clone())
            .or_insert_with(|| fs::read_to_string(&diag.file).ok().map(CachedFile::from_source));

        render_pretty_diagnostic(&mut out, diag, &rel, cached.as_ref(), &p);
        out.push('\n');
    }

    let errors = report.error_count();
    let warnings = report.warning_count();

    let warnings_word = if warnings == 1 { "warning" } else { "warnings" };
    let errors_word = if errors == 1 { "error" } else { "errors" };
    let files_word = if report.files_checked == 1 {
        "file"
    } else {
        "files"
    };

    let _ = writeln!(
        out,
        "Found {warnings} {warnings_word} and {errors} {errors_word}."
    );

    let duration = format_duration(elapsed_ms);
    if report.files_fixed > 0 {
        let fixed_word = if report.files_fixed == 1 {
            "file"
        } else {
            "files"
        };
        let _ = write!(
            out,
            "Finished in {duration} on {} {files_word} (fixed {} {fixed_word}).",
            report.files_checked, report.files_fixed
        );
    } else {
        let _ = write!(
            out,
            "Finished in {duration} on {} {files_word}.",
            report.files_checked
        );
    }

    out
}

fn render_pretty_diagnostic(
    out: &mut String,
    diag: &Diagnostic,
    rel_path: &Path,
    cached: Option<&CachedFile>,
    p: &Palette,
) {
    // Header: `  ⚠ rule-name: Message` or `  × rule-name: Message`
    match diag.severity {
        Severity::Error => {
            let _ = writeln!(
                out,
                "  {} {}: {}",
                p.red("×"),
                p.bold_red(&diag.rule),
                p.red(&diag.message)
            );
        }
        Severity::Warn => {
            let _ = writeln!(
                out,
                "  {} {}: {}",
                p.yellow("⚠"),
                p.bold_yellow(&diag.rule),
                p.yellow(&diag.message)
            );
        }
        Severity::Off => return,
    }

    let loc_path = rel_path.display().to_string();
    let loc_coords = format!(":{}:{}", diag.line, diag.column);

    let Some(file) = cached else {
        // Fallback when source file is unavailable on disk.
        let _ = writeln!(
            out,
            "   {}[{}{}]",
            p.dim("╭─"),
            p.cyan(&loc_path),
            loc_coords
        );
        let _ = writeln!(out, "   {}", p.dim("╰────"));
        if diag.fix.is_some() {
            let _ = writeln!(out, "  {} Auto-fixable with `--fix`.", p.dim("help:"));
        }
        return;
    };

    let start_line = diag.line.clamp(1, file.line_count);
    let end_line = compute_end_line(diag, file, start_line);

    let context_before = start_line.saturating_sub(1);
    let context_after = if end_line < file.line_count {
        end_line + 1
    } else {
        end_line
    };

    let max_displayed_line = context_after.max(end_line).max(start_line);
    let gutter_width = max_displayed_line.to_string().len().max(1);
    let blank_gutter = " ".repeat(gutter_width);

    // Top frame: `   ╭─[path:line:col]`
    let _ = writeln!(
        out,
        " {blank_gutter} {}[{}{}]",
        p.dim("╭─"),
        p.cyan(&loc_path),
        loc_coords
    );

    // Context line before
    if context_before >= 1 && context_before < start_line {
        let raw = file.index.line_text(&file.source, context_before);
        let expanded = format_source_line(raw);
        let num = format!("{context_before:>gutter_width$}");
        let _ = writeln!(out, " {} {} {expanded}", p.dim(&num), p.dim("│"));
    }

    if end_line <= start_line {
        // Single-line diagnostic
        let raw = file.index.line_text(&file.source, start_line);
        let expanded = format_source_line(raw);
        let num = format!("{start_line:>gutter_width$}");
        let _ = writeln!(out, " {} {} {expanded}", p.dim(&num), p.dim("│"));

        let (offset_cols, span_cols) = compute_single_line_underline(diag, file, start_line, raw);
        let padding = " ".repeat(offset_cols);
        let underline = "─".repeat(span_cols.max(1));
        let _ = writeln!(
            out,
            " {blank_gutter} {} {padding}{}",
            p.dim("·"),
            p.magenta(&underline)
        );
    } else {
        // Multi-line diagnostic
        let span_lines = end_line - start_line + 1;
        if span_lines <= MAX_MULTILINE_SPAN_LINES {
            for line_no in start_line..=end_line {
                let raw = file.index.line_text(&file.source, line_no);
                let expanded = format_source_line(raw);
                let num = format!("{line_no:>gutter_width$}");
                let marker = if line_no == start_line {
                    p.magenta("╭")
                } else if line_no == end_line {
                    p.magenta("╰")
                } else {
                    p.magenta("│")
                };
                let _ = writeln!(out, " {} {} {marker} {expanded}", p.dim(&num), p.dim("│"));
            }
        } else {
            // Show first 2 lines, ellipsis, last 2 lines.
            for line_no in [start_line, start_line + 1] {
                let raw = file.index.line_text(&file.source, line_no);
                let expanded = format_source_line(raw);
                let num = format!("{line_no:>gutter_width$}");
                let marker = if line_no == start_line {
                    p.magenta("╭")
                } else {
                    p.magenta("│")
                };
                let _ = writeln!(out, " {} {} {marker} {expanded}", p.dim(&num), p.dim("│"));
            }
            let _ = writeln!(
                out,
                " {blank_gutter} {} {}",
                p.dim("·"),
                p.magenta("│ ...")
            );
            for line_no in [end_line - 1, end_line] {
                let raw = file.index.line_text(&file.source, line_no);
                let expanded = format_source_line(raw);
                let num = format!("{line_no:>gutter_width$}");
                let marker = if line_no == end_line {
                    p.magenta("╰")
                } else {
                    p.magenta("│")
                };
                let _ = writeln!(out, " {} {} {marker} {expanded}", p.dim(&num), p.dim("│"));
            }
        }
    }

    // Context line after
    if context_after > end_line {
        let raw = file.index.line_text(&file.source, context_after);
        let expanded = format_source_line(raw);
        let num = format!("{context_after:>gutter_width$}");
        let _ = writeln!(out, " {} {} {expanded}", p.dim(&num), p.dim("│"));
    }

    // Bottom frame
    let _ = writeln!(out, " {blank_gutter} {}", p.dim("╰────"));

    if diag.fix.is_some() {
        let _ = writeln!(out, "  {} Auto-fixable with `--fix`.", p.dim("help:"));
    }
}

fn compute_end_line(diag: &Diagnostic, file: &CachedFile, start_line: usize) -> usize {
    if diag.end <= diag.start || diag.end > file.source.len() {
        return start_line;
    }
    // Step back to a valid UTF-8 character boundary so `line_col` never slices inside a
    // multi-byte character (e.g. a Unicode class name like `focus:自定义`).
    let start_bound = floor_char_boundary(&file.source, diag.start);
    let probe = floor_char_boundary(&file.source, diag.end.saturating_sub(1)).max(start_bound);
    let end_lc = file.index.line_col(&file.source, probe);
    end_lc.line.clamp(start_line, file.line_count)
}

fn floor_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn compute_single_line_underline(
    diag: &Diagnostic,
    file: &CachedFile,
    start_line: usize,
    raw_line: &str,
) -> (usize, usize) {
    let start_col_chars = diag.column.saturating_sub(1);
    let end_col_chars = if diag.end > diag.start && diag.end <= file.source.len() {
        let end_bound = floor_char_boundary(&file.source, diag.end);
        let end_lc = file.index.line_col(&file.source, end_bound);
        if end_lc.line == start_line {
            end_lc.column.saturating_sub(1)
        } else {
            raw_line.chars().count()
        }
    } else {
        start_col_chars + 1
    };

    let offset_cols = expanded_width_of_prefix(raw_line, start_col_chars);
    let end_cols = expanded_width_of_prefix(raw_line, end_col_chars.max(start_col_chars));
    let span_cols = end_cols.saturating_sub(offset_cols).max(1);
    (offset_cols, span_cols)
}

/// Sanitize a source line for terminal display: expand tabs to tab stops and escape
/// control characters so untrusted source text cannot inject terminal escape sequences.
fn format_source_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut col = 0usize;
    for ch in line.chars() {
        if ch == '\t' {
            let spaces = TAB_WIDTH - (col % TAB_WIDTH);
            for _ in 0..spaces {
                out.push(' ');
            }
            col += spaces;
        } else if ch.is_control() {
            for esc in ch.escape_default() {
                out.push(esc);
                col += 1;
            }
        } else {
            out.push(ch);
            col += ch.width().unwrap_or(0);
        }
    }
    out
}

/// Compute the terminal display column reached after `char_count` characters of `line`,
/// matching `format_source_line` for tabs, escaped control characters, and Unicode widths.
fn expanded_width_of_prefix(line: &str, char_count: usize) -> usize {
    let mut col = 0usize;
    for ch in line.chars().take(char_count) {
        if ch == '\t' {
            col += TAB_WIDTH - (col % TAB_WIDTH);
        } else if ch.is_control() {
            col += ch.escape_default().count();
        } else {
            col += ch.width().unwrap_or(0);
        }
    }
    col
}

fn format_duration(elapsed_ms: f64) -> String {
    if elapsed_ms >= 1000.0 {
        format!("{:.2}s", elapsed_ms / 1000.0)
    } else {
        format!("{elapsed_ms:.1}ms")
    }
}

fn format_plain(report: &LintReport, root_dir: &Path, elapsed_ms: f64) -> String {
    let mut out = String::new();
    for diag in &report.diagnostics {
        let rel = relative_to_root(root_dir, &diag.file);
        let level = match diag.severity {
            Severity::Error => "error",
            Severity::Warn => "warn",
            Severity::Off => "off",
        };
        let _ = writeln!(
            out,
            "{}:{}:{} [{}] {}  ({})",
            rel.display(),
            diag.line,
            diag.column,
            level,
            diag.message,
            diag.rule
        );
    }

    let errors = report.error_count();
    let warnings = report.warning_count();
    let fixed_suffix = if report.files_fixed > 0 {
        format!(", fixed {} file(s)", report.files_fixed)
    } else {
        String::new()
    };
    let _ = write!(
        out,
        "\nChecked {} file(s) in {:.1}ms: {} error(s), {} warning(s){}",
        report.files_checked, elapsed_ms, errors, warnings, fixed_suffix
    );
    out
}

fn format_github(report: &LintReport, root_dir: &Path) -> String {
    let mut out = String::new();
    for diag in &report.diagnostics {
        let rel = relative_to_root(root_dir, &diag.file);
        let level = match diag.severity {
            Severity::Error => "error",
            Severity::Warn => "warning",
            Severity::Off => continue,
        };
        let _ = writeln!(
            out,
            "::{level} file={},line={},col={},title={}::{}",
            rel.display(),
            diag.line,
            diag.column,
            diag.rule,
            diag.message
        );
    }
    if out.ends_with('\n') {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use systomic_rules::TextEdit;
    use tempfile::TempDir;

    fn sample_report(file: PathBuf, source: &str) -> LintReport {
        let start = source.find("focus:ring-2").unwrap();
        let end = start + "focus:ring-2".len();
        let idx = LineIndex::new(source);
        let lc = idx.line_col(source, start);
        LintReport {
            files_checked: 1,
            files_fixed: 0,
            diagnostics: vec![Diagnostic {
                rule: "prefer-focus-visible".to_string(),
                severity: Severity::Warn,
                message: "Use `focus-visible:` instead of `focus:`.".to_string(),
                file,
                start,
                end,
                line: lc.line,
                column: lc.column,
                fix: Some(TextEdit {
                    start,
                    end,
                    replacement: "focus-visible:ring-2".to_string(),
                }),
            }],
        }
    }

    #[test]
    fn pretty_reporter_renders_oxlint_style_frame_and_underline() {
        let tmp = TempDir::new().unwrap();
        let src = "export function Button() {\n  return <button className=\"focus:ring-2\">Save</button>;\n}\n";
        let file = tmp.path().join("src/Button.tsx");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, src).unwrap();

        let report = sample_report(file, src);
        let output = format_report(Reporter::Pretty, &report, tmp.path(), 12.4, false);

        assert!(output.contains("⚠ prefer-focus-visible: Use `focus-visible:` instead of `focus:`."), "{output}");
        assert!(output.contains("╭─[src/Button.tsx:2:29]"), "{output}");
        assert!(output.contains("1 │ export function Button() {"), "{output}");
        assert!(output.contains("2 │   return <button className=\"focus:ring-2\">Save</button>;"), "{output}");
        assert!(output.contains("·                             ────────────"), "{output}");
        assert!(output.contains("3 │ }"), "{output}");
        assert!(output.contains("╰────"), "{output}");
        assert!(output.contains("help: Auto-fixable with `--fix`."), "{output}");
        assert!(output.contains("Found 1 warning and 0 errors."), "{output}");
        assert!(output.contains("Finished in 12.4ms on 1 file."), "{output}");
    }

    #[test]
    fn pretty_reporter_emits_ansi_when_color_enabled() {
        let tmp = TempDir::new().unwrap();
        let src = "<button className=\"focus:ring-2\" />\n";
        let file = tmp.path().join("Button.tsx");
        fs::write(&file, src).unwrap();

        let report = sample_report(file, src);
        let output = format_report(Reporter::Pretty, &report, tmp.path(), 5.0, true);
        assert!(output.contains("\x1b["));
        assert!(output.contains("prefer-focus-visible"));
    }

    #[test]
    fn plain_reporter_matches_legacy_single_line_format() {
        let tmp = TempDir::new().unwrap();
        let src = "<button className=\"focus:ring-2\" />\n";
        let file = tmp.path().join("Button.tsx");
        fs::write(&file, src).unwrap();

        let report = sample_report(file, src);
        let output = format_report(Reporter::Plain, &report, tmp.path(), 3.2, false);

        assert!(output.contains("Button.tsx:1:20 [warn] Use `focus-visible:` instead of `focus:`.  (prefer-focus-visible)"), "{output}");
        assert!(output.contains("Checked 1 file(s) in 3.2ms: 0 error(s), 1 warning(s)"), "{output}");
    }

    #[test]
    fn json_reporter_outputs_valid_json() {
        let tmp = TempDir::new().unwrap();
        let src = "<button className=\"focus:ring-2\" />\n";
        let file = tmp.path().join("Button.tsx");
        fs::write(&file, src).unwrap();

        let report = sample_report(file, src);
        let output = format_report(Reporter::Json, &report, tmp.path(), 1.0, false);
        let parsed: serde_json::Value = serde_json::from_str(&output).unwrap();
        assert_eq!(parsed["files_checked"], 1);
        assert_eq!(parsed["diagnostics"][0]["rule"], "prefer-focus-visible");
    }

    #[test]
    fn github_reporter_outputs_workflow_command() {
        let tmp = TempDir::new().unwrap();
        let src = "<button className=\"focus:ring-2\" />\n";
        let file = tmp.path().join("Button.tsx");
        fs::write(&file, src).unwrap();

        let report = sample_report(file, src);
        let output = format_report(Reporter::Github, &report, tmp.path(), 1.0, false);
        assert_eq!(
            output,
            "::warning file=Button.tsx,line=1,col=20,title=prefer-focus-visible::Use `focus-visible:` instead of `focus:`."
        );
    }

    #[test]
    fn pretty_reporter_handles_multiline_spans_and_tabs() {
        let tmp = TempDir::new().unwrap();
        let src = "\tconst a = 1;\n\tconst b = 2;\n\tconst c = 3;\n";
        let file = tmp.path().join("multi.ts");
        fs::write(&file, src).unwrap();

        let report = LintReport {
            files_checked: 1,
            files_fixed: 1,
            diagnostics: vec![Diagnostic {
                rule: "test-rule".to_string(),
                severity: Severity::Error,
                message: "Multi-line error".to_string(),
                file,
                start: 1,
                end: src.len() - 1,
                line: 1,
                column: 2,
                fix: None,
            }],
        };

        let output = format_report(Reporter::Pretty, &report, tmp.path(), 1500.0, false);
        assert!(output.contains("× test-rule: Multi-line error"), "{output}");
        assert!(output.contains("1 │ ╭     const a = 1;"), "{output}");
        assert!(output.contains("2 │ │     const b = 2;"), "{output}");
        assert!(output.contains("3 │ ╰     const c = 3;"), "{output}");
        assert!(output.contains("Found 0 warnings and 1 error."), "{output}");
        assert!(output.contains("Finished in 1.50s on 1 file (fixed 1 file)."), "{output}");
    }

    #[test]
    fn pretty_reporter_handles_multibyte_unicode_span_end() {
        let tmp = TempDir::new().unwrap();
        let src = "<button className=\"focus:自定义\" />\n";
        let file = tmp.path().join("unicode.tsx");
        fs::write(&file, src).unwrap();

        let token = "focus:自定义";
        let start = src.find(token).unwrap();
        let end = start + token.len();
        let idx = LineIndex::new(src);
        let lc = idx.line_col(src, start);

        let report = LintReport {
            files_checked: 1,
            files_fixed: 0,
            diagnostics: vec![Diagnostic {
                rule: "prefer-focus-visible".to_string(),
                severity: Severity::Error,
                message: "Use `focus-visible:`.".to_string(),
                file,
                start,
                end,
                line: lc.line,
                column: lc.column,
                fix: None,
            }],
        };

        let output = format_report(Reporter::Pretty, &report, tmp.path(), 1.0, false);
        // `focus:` = 6 cols, `自定义` = 3 * 2 = 6 cols -> 12 underline cols.
        assert!(
            output.contains(&format!("· {}{}", " ".repeat(19), "─".repeat(12))),
            "{output}"
        );
    }

    #[test]
    fn pretty_reporter_escapes_terminal_control_characters() {
        let tmp = TempDir::new().unwrap();
        let src = "// \x1b[2J\x1b[H\n<button data-x=\"\x1b\" className=\"focus:ring-2\" />\n";
        let file = tmp.path().join("escape.tsx");
        fs::write(&file, src).unwrap();

        let report = sample_report(file, src);
        let output = format_report(Reporter::Pretty, &report, tmp.path(), 1.0, false);

        assert!(!output.contains('\x1b'), "raw ESC leaked into output:\n{output}");
        assert!(output.contains("\\u{1b}[2J\\u{1b}[H"), "{output}");
        // Prefix `<button data-x="\u{1b}" className="` is 16 + 6 + 13 = 35 display columns.
        assert!(
            output.contains(&format!("· {}{}", " ".repeat(35), "─".repeat(12))),
            "{output}"
        );
    }

    #[test]
    fn pretty_reporter_aligns_underline_after_wide_cjk_characters() {
        let tmp = TempDir::new().unwrap();
        let src = "<button title=\"保存\" className=\"focus:ring-2\" />\n";
        let file = tmp.path().join("cjk.tsx");
        fs::write(&file, src).unwrap();

        let report = sample_report(file, src);
        let output = format_report(Reporter::Pretty, &report, tmp.path(), 1.0, false);

        // `<button title="` (15) + `保存` (4) + `" className="` (13) = 32 display columns.
        assert!(
            output.contains(&format!("· {}{}", " ".repeat(32), "─".repeat(12))),
            "{output}"
        );
    }
}
