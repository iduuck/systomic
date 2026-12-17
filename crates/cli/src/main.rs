mod check_stdin;
mod hook;
mod migrate;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use check_stdin::run_check_stdin;
use clap::{Parser, Subcommand, ValueEnum};
use hook::{HookArgs, run_hook};
use migrate::{MigrateArgs, run_migrate};
use systomic_config::{
    RuleStatus, Severity, all_rules, generate_schema, load_config,
};
use systomic_project::relative_to_root;
use systomic_rules::{LintReport, lint_project};

#[derive(Debug, Parser)]
#[command(
    name = "systomic",
    version,
    about = "Design-system enforcement for JS/TS/JSX and CSS/SCSS — powered by Oxc and Raffia."
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// Files or directories to check when no subcommand is given.
    #[arg(value_name = "PATH")]
    paths: Vec<PathBuf>,

    /// Path to a systomic.json / systomic.jsonc config file.
    #[arg(short, long, global = true)]
    config: Option<PathBuf>,

    /// Automatically apply safe fixes.
    #[arg(long, global = true)]
    fix: bool,

    /// Output format.
    #[arg(short, long, value_enum, default_value_t = OutputFormat::Pretty, global = true)]
    format: OutputFormat,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Lint files against your design-system rules.
    Check {
        /// Files or directories to check.
        #[arg(value_name = "PATH")]
        paths: Vec<PathBuf>,
    },
    /// List all v1 rules, legacy names, and Rust migration status.
    Rules {
        /// Output as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Print the JSON Schema for systomic.json / systomic.jsonc.
    Schema,
    /// Create a starter systomic.json in the current directory.
    Init {
        /// Overwrite an existing systomic.json.
        #[arg(long)]
        force: bool,
    },
    /// Migrate an existing Oxlint / Stylelint systomic v0.x setup to systomic.json.
    Migrate {
        /// Path to .oxlintrc.json / .oxlintrc.jsonc (auto-detected if omitted).
        #[arg(long)]
        from: Option<PathBuf>,
        /// Path to Stylelint config (auto-detected if omitted).
        #[arg(long)]
        stylelint: Option<PathBuf>,
        /// Output config file path.
        #[arg(short, long, default_value = "systomic.json")]
        output: PathBuf,
        /// Print generated config and planned changes without writing files.
        #[arg(long)]
        dry_run: bool,
        /// Overwrite an existing systomic.json.
        #[arg(long)]
        force: bool,
        /// Strip systomic plugin, rules, and settings from the source .oxlintrc.json.
        #[arg(long)]
        clean_oxlint: bool,
        /// Rewrite inline oxlint/stylelint disable comments for systomic/* rules to systomic-disable*.
        #[arg(long)]
        comments: bool,
    },
    /// Agent lifecycle hook handler & installer for Claude Code, Cursor / Grok Build, Codex, Antigravity, Grok CLI, and Gemini CLI.
    Hook(HookArgs),
    /// Internal batch lint mode reading JSON test cases from stdin.
    #[command(hide = true)]
    CheckStdin,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    Pretty,
    Json,
    Github,
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    match cli.command {
        Some(Commands::Rules { json }) => {
            print_rules(json);
            ExitCode::SUCCESS
        }
        Some(Commands::Schema) => {
            let schema = generate_schema();
            println!(
                "{}",
                serde_json::to_string_pretty(&schema).expect("schema serialization")
            );
            ExitCode::SUCCESS
        }
        Some(Commands::Init { force }) => run_init(force),
        Some(Commands::Migrate {
            from,
            stylelint,
            output,
            dry_run,
            force,
            clean_oxlint,
            comments,
        }) => run_migrate(MigrateArgs {
            from,
            stylelint,
            output,
            dry_run,
            force,
            clean_oxlint,
            comments,
        }),
        Some(Commands::Hook(hook_args)) => run_hook(hook_args, cli.config.as_deref()),
        Some(Commands::CheckStdin) => run_check_stdin(),
        Some(Commands::Check { paths }) => {
            run_check(&paths, cli.config.as_deref(), cli.fix, cli.format)
        }
        None => run_check(&cli.paths, cli.config.as_deref(), cli.fix, cli.format),
    }
}

fn run_check(
    paths: &[PathBuf],
    config_path: Option<&Path>,
    fix: bool,
    format: OutputFormat,
) -> ExitCode {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let start_dir = paths.first().map(|p| cwd.join(p)).unwrap_or_else(|| cwd.clone());

    let config = match load_config(&start_dir, config_path) {
        Ok(cfg) => cfg,
        Err(err) => {
            eprintln!("systomic config error: {err}");
            return ExitCode::from(2);
        }
    };

    for warning in &config.warnings {
        eprintln!("warning: {warning}");
    }

    let started = Instant::now();
    let targets: Vec<PathBuf> = paths.iter().map(|p| cwd.join(p)).collect();
    let report = lint_project(&config, &targets, fix);
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;

    match format {
        OutputFormat::Pretty => print_pretty(&report, &config.root_dir, elapsed_ms),
        OutputFormat::Json => {
            println!(
                "{}",
                serde_json::to_string_pretty(&report).expect("report serialization")
            );
        }
        OutputFormat::Github => print_github(&report, &config.root_dir),
    }

    if report.error_count() > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn print_pretty(report: &LintReport, root_dir: &Path, elapsed_ms: f64) {
    for diag in &report.diagnostics {
        let rel = relative_to_root(root_dir, &diag.file);
        let level = match diag.severity {
            Severity::Error => "error",
            Severity::Warn => "warn",
            Severity::Off => "off",
        };
        println!(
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
    println!(
        "\nChecked {} file(s) in {:.1}ms: {} error(s), {} warning(s){}",
        report.files_checked, elapsed_ms, errors, warnings, fixed_suffix
    );
}

fn print_github(report: &LintReport, root_dir: &Path) {
    for diag in &report.diagnostics {
        let rel = relative_to_root(root_dir, &diag.file);
        let level = match diag.severity {
            Severity::Error => "error",
            Severity::Warn => "warning",
            Severity::Off => continue,
        };
        println!(
            "::{level} file={},line={},col={},title={}::{}",
            rel.display(),
            diag.line,
            diag.column,
            diag.rule,
            diag.message
        );
    }
}

fn print_rules(as_json: bool) {
    if as_json {
        let rows: Vec<_> = all_rules()
            .iter()
            .map(|r| {
                serde_json::json!({
                    "name": r.name,
                    "legacyName": r.legacy_name,
                    "category": r.category,
                    "preset": r.preset,
                    "defaultSeverity": r.default_severity,
                    "js": r.supports_js,
                    "css": r.supports_css,
                    "fixable": r.fixable,
                    "status": r.status,
                    "wave": r.wave,
                    "description": r.description,
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&rows).expect("rules json")
        );
        return;
    }

    println!(
        "{:<34} {:<12} {:<6} {:<6} {:<6} Legacy (v0.x)",
        "Rule", "Status", "Wave", "JS", "CSS"
    );
    println!("{}", "-".repeat(92));
    for r in all_rules() {
        let status = match r.status {
            RuleStatus::Implemented => "implemented",
            RuleStatus::Planned => "planned",
        };
        let legacy = if r.legacy_name == r.name {
            "—"
        } else {
            r.legacy_name
        };
        println!(
            "{:<34} {:<12} {:<6} {:<6} {:<6} {}",
            r.name,
            status,
            r.wave,
            if r.supports_js { "yes" } else { "-" },
            if r.supports_css { "yes" } else { "-" },
            legacy
        );
    }
}

fn run_init(force: bool) -> ExitCode {
    let target = PathBuf::from("systomic.json");
    if target.exists() && !force {
        eprintln!("systomic.json already exists (pass --force to overwrite)");
        return ExitCode::from(1);
    }
    let starter = r#"{
  "$schema": "https://next.systomic.dev/schema.json",
  "extends": ["recommended"]
}
"#;
    if let Err(err) = fs::write(&target, starter) {
        eprintln!("failed to write systomic.json: {err}");
        return ExitCode::from(1);
    }
    println!("Created systomic.json");
    ExitCode::SUCCESS
}
