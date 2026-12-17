use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::UNIX_EPOCH;

use clap::{Args, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use systomic_config::{Severity, discover_config, load_config};
use systomic_project::{discovery::classify_file, relative_to_root};
use systomic_rules::lint_project;

const MAX_REPORTED_DIAGNOSTICS: usize = 20;

const ALL_AGENTS: &[HookAgent] = &[
    HookAgent::Claude,
    HookAgent::Cursor,
    HookAgent::Codex,
    HookAgent::Antigravity,
    HookAgent::Grok,
    HookAgent::Gemini,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, ValueEnum)]
pub enum HookAgent {
    Claude,
    Codex,
    Antigravity,
    Cursor,
    Grok,
    Gemini,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum HookInstallTarget {
    Claude,
    Codex,
    Antigravity,
    Cursor,
    Grok,
    Gemini,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Default)]
pub enum HookMode {
    /// Turn-start snapshots git baseline; PostToolUse tracks edits silently; Stop lints all files touched in the turn.
    #[default]
    Stop,
    /// PostToolUse / AfterTool also returns immediate diagnostics for the edited file (Claude, Codex, Grok, Gemini).
    Live,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Default)]
pub enum FailOn {
    #[default]
    Error,
    Warn,
}

#[derive(Debug, Args)]
pub struct HookArgs {
    #[command(subcommand)]
    pub action: Option<HookAction>,

    /// Explicitly choose the calling agent protocol instead of auto-detecting from stdin.
    #[arg(long, value_enum)]
    pub agent: Option<HookAgent>,

    /// Hook behavior mode.
    #[arg(long, value_enum, default_value_t = HookMode::Stop)]
    pub mode: HookMode,

    /// Minimum diagnostic severity that triggers a Stop continuation / PostToolUse notice.
    #[arg(long, value_enum, default_value_t = FailOn::Error)]
    pub fail_on: FailOn,

    /// Maximum consecutive Stop continuations per turn before letting the agent stop.
    #[arg(long, default_value_t = 2)]
    pub max_retries: u32,

    /// Fall back to `git status` on Stop when neither PostToolUse nor a turn-start baseline recorded files.
    #[arg(long)]
    pub fallback_git: bool,
}

#[derive(Debug, Subcommand)]
pub enum HookAction {
    /// Install systomic hooks into agent config files (interactive picker in a TTY when no agents are passed).
    Install {
        /// Agents to configure (interactive picker in a TTY if omitted).
        #[arg(value_enum)]
        agents: Vec<HookInstallTarget>,
        /// Install into user-global agent configs instead of the current project.
        #[arg(long)]
        global: bool,
        /// For Claude Code, write to `.claude/settings.local.json` instead of `.claude/settings.json`.
        #[arg(long)]
        local: bool,
        /// Hook mode written into the installed command.
        #[arg(long, value_enum, default_value_t = HookMode::Stop)]
        mode: HookMode,
        /// Minimum severity written into the installed command.
        #[arg(long, value_enum, default_value_t = FailOn::Error)]
        fail_on: FailOn,
        /// Override the command string written into the hook config.
        #[arg(long)]
        command: Option<String>,
    },
    /// Remove systomic hooks from agent config files while keeping all other hooks intact.
    Uninstall {
        /// Agents to clean up (defaults to all installed systomic hooks).
        #[arg(value_enum)]
        agents: Vec<HookInstallTarget>,
        /// Remove from user-global agent configs instead of the current project.
        #[arg(long)]
        global: bool,
        /// For Claude Code, clean `.claude/settings.local.json` instead of `.claude/settings.json`.
        #[arg(long)]
        local: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FileStamp {
    mtime_secs: i64,
    mtime_nanos: u32,
    len: u64,
}

pub fn run_hook(args: HookArgs, explicit_config: Option<&Path>) -> ExitCode {
    match args.action {
        Some(HookAction::Install {
            agents,
            global,
            local,
            mode,
            fail_on,
            command,
        }) => run_install(&agents, global, local, mode, fail_on, command.as_deref()),
        Some(HookAction::Uninstall {
            agents,
            global,
            local,
        }) => run_uninstall(&agents, global, local),
        None => run_hook_stdin(&args, explicit_config),
    }
}

fn run_hook_stdin(args: &HookArgs, explicit_config: Option<&Path>) -> ExitCode {
    let mut input = String::new();
    if io::stdin().read_to_string(&mut input).is_err() || input.trim().is_empty() {
        println!("{{}}");
        return ExitCode::SUCCESS;
    }

    let payload: Value = match serde_json::from_str(&input) {
        Ok(v) => v,
        Err(_) => {
            println!("{{}}");
            return ExitCode::SUCCESS;
        }
    };

    let state_dir = default_state_dir();
    let response = process_hook_payload(&payload, args, explicit_config, &state_dir);
    println!(
        "{}",
        serde_json::to_string(&response).unwrap_or_else(|_| "{}".to_string())
    );
    ExitCode::SUCCESS
}

fn default_state_dir() -> PathBuf {
    std::env::temp_dir().join("systomic-hooks")
}

fn detect_agent(payload: &Value, explicit: Option<HookAgent>) -> HookAgent {
    if let Some(agent) = explicit {
        return agent;
    }

    // Antigravity: strict camelCase keys (`hookEventName`, `toolCall`, `conversationId`, `continuationActive`).
    if payload.get("hookEventName").is_some()
        || payload.get("toolCall").is_some()
        || payload.get("conversationId").is_some()
        || payload.get("continuationActive").is_some()
    {
        return HookAgent::Antigravity;
    }

    let event = payload
        .get("hook_event_name")
        .and_then(Value::as_str)
        .unwrap_or("");

    // Gemini CLI: `BeforeAgent`, `AfterTool`, `AfterAgent`, `BeforeTool`.
    if matches!(event, "BeforeAgent" | "AfterTool" | "AfterAgent" | "BeforeTool") {
        return HookAgent::Gemini;
    }

    // Cursor / Grok Build Desktop: lowercase/camelCase event names (`beforeSubmitPrompt`, `afterFileEdit`, `postToolUse`, `stop`) or `loop_count`.
    if matches!(
        event,
        "beforeSubmitPrompt"
            | "afterFileEdit"
            | "postToolUse"
            | "stop"
            | "beforeShellExecution"
            | "afterShellExecution"
    ) || payload.get("loop_count").is_some()
    {
        return HookAgent::Cursor;
    }

    // Grok Build CLI sets `GROK_EVENT` / `GROK_SESSION_ID` env vars.
    if std::env::var_os("GROK_EVENT").is_some() || std::env::var_os("GROK_SESSION_ID").is_some() {
        return HookAgent::Grok;
    }

    // Codex CLI: `turn_id`, `last_assistant_message`, or `apply_patch`.
    if payload.get("turn_id").is_some()
        || payload.get("last_assistant_message").is_some()
        || payload
            .get("tool_name")
            .and_then(Value::as_str)
            .is_some_and(|n| n == "apply_patch")
    {
        return HookAgent::Codex;
    }

    HookAgent::Claude
}

fn extract_event_name(payload: &Value) -> Option<&str> {
    payload
        .get("hookEventName")
        .or_else(|| payload.get("hook_event_name"))
        .and_then(Value::as_str)
}

fn extract_cwd(payload: &Value) -> PathBuf {
    if let Some(cwd) = payload.get("cwd").and_then(Value::as_str) {
        if !cwd.is_empty() {
            return PathBuf::from(cwd);
        }
    }
    if let Some(first) = payload
        .get("workspace_roots")
        .or_else(|| payload.get("workspacePaths"))
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(Value::as_str)
    {
        if !first.is_empty() {
            return PathBuf::from(first);
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn sanitize_session_id(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(96)
        .collect();
    if cleaned.is_empty() {
        "default".to_string()
    } else {
        cleaned
    }
}

fn extract_session_id(payload: &Value, cwd: &Path) -> String {
    if let Some(id) = payload
        .get("conversationId")
        .or_else(|| payload.get("conversation_id"))
        .or_else(|| payload.get("session_id"))
        .and_then(Value::as_str)
    {
        if !id.is_empty() {
            return sanitize_session_id(id);
        }
    }
    if let Ok(grok_id) = std::env::var("GROK_SESSION_ID") {
        if !grok_id.is_empty() {
            return sanitize_session_id(&grok_id);
        }
    }
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in cwd.to_string_lossy().as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("cwd-{hash:016x}")
}

fn is_continuation(payload: &Value) -> bool {
    if let Some(active) = payload
        .get("continuationActive")
        .or_else(|| payload.get("stop_hook_active"))
        .and_then(Value::as_bool)
    {
        return active;
    }
    if let Some(loop_count) = payload.get("loop_count").and_then(Value::as_u64) {
        return loop_count > 0;
    }
    false
}

fn resolve_file_path(cwd: &Path, raw: &str) -> PathBuf {
    let p = PathBuf::from(raw.trim());
    if p.is_absolute() { p } else { cwd.join(p) }
}

fn normalize_path(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn extract_patch_paths(patch: &str, cwd: &Path, out: &mut Vec<PathBuf>) {
    for line in patch.lines() {
        let trimmed = line.trim();
        for prefix in ["*** Update File:", "*** Add File:", "*** Move to:"] {
            if let Some(rest) = trimmed.strip_prefix(prefix) {
                let candidate = rest.trim();
                if !candidate.is_empty() {
                    out.push(resolve_file_path(cwd, candidate));
                }
            }
        }
    }
}

fn extract_paths_from_obj(obj: &Map<String, Value>, cwd: &Path, out: &mut Vec<PathBuf>) {
    for key in ["file_path", "path", "Path", "TargetFile", "notebook_path"] {
        if let Some(s) = obj.get(key).and_then(Value::as_str) {
            if !s.is_empty() {
                out.push(resolve_file_path(cwd, s));
            }
        }
    }
    if let Some(edits) = obj.get("edits").and_then(Value::as_array) {
        for item in edits {
            if let Some(edit_obj) = item.as_object() {
                extract_paths_from_obj(edit_obj, cwd, out);
            }
        }
    }
    for patch_key in ["patch", "input", "content", "command"] {
        if let Some(s) = obj.get(patch_key).and_then(Value::as_str) {
            if s.contains("*** ") {
                extract_patch_paths(s, cwd, out);
            }
        }
    }
}

fn extract_edited_paths(payload: &Value, cwd: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();

    // Cursor `afterFileEdit`: top-level `file_path`.
    if let Some(fp) = payload.get("file_path").and_then(Value::as_str) {
        if !fp.is_empty() {
            paths.push(resolve_file_path(cwd, fp));
        }
    }

    // Antigravity: { toolCall: { name: "edit_file", args: { Path: "..." } } }
    if let Some(tool_call) = payload.get("toolCall") {
        let tool_name = tool_call.get("name").and_then(Value::as_str).unwrap_or("");
        let is_edit_tool = matches!(
            tool_name,
            "edit_file"
                | "write_file"
                | "replace_file_content"
                | "multi_replace_file_content"
                | "write_to_file"
        );
        if is_edit_tool {
            if let Some(args) = tool_call.get("args").and_then(Value::as_object) {
                extract_paths_from_obj(args, cwd, &mut paths);
            }
        }
    }

    // Claude Code, Codex, Grok CLI, Cursor `postToolUse`, Gemini CLI `AfterTool`.
    if let Some(tool_name) = payload.get("tool_name").and_then(Value::as_str) {
        let is_edit_tool = matches!(
            tool_name,
            "Edit"
                | "Write"
                | "MultiEdit"
                | "NotebookEdit"
                | "StrReplace"
                | "apply_patch"
                | "file_write"
                | "write_file"
                | "edit_file"
                | "create_file"
                | "replace"
        );
        if is_edit_tool {
            if let Some(tool_input) = payload.get("tool_input") {
                if let Some(s) = tool_input.as_str() {
                    extract_patch_paths(s, cwd, &mut paths);
                } else if let Some(obj) = tool_input.as_object() {
                    extract_paths_from_obj(obj, cwd, &mut paths);
                }
            }
        }
    }

    let mut seen = BTreeSet::new();
    paths
        .into_iter()
        .filter(|p| classify_file(p).is_some())
        .map(|p| normalize_path(&p))
        .filter(|p| seen.insert(p.clone()))
        .collect()
}

// ---------------------------------------------------------------------------
// Session state & Turn-Start git baseline (catches Bash edits with 0ms Bash overhead)
// ---------------------------------------------------------------------------

fn paths_file(state_dir: &Path, session_id: &str) -> PathBuf {
    state_dir.join(format!("{session_id}.paths"))
}

fn retries_file(state_dir: &Path, session_id: &str) -> PathBuf {
    state_dir.join(format!("{session_id}.retries"))
}

fn baseline_file(state_dir: &Path, session_id: &str) -> PathBuf {
    state_dir.join(format!("{session_id}.baseline.json"))
}

fn record_session_paths(state_dir: &Path, session_id: &str, new_paths: &[PathBuf]) {
    if new_paths.is_empty() {
        return;
    }
    let _ = fs::create_dir_all(state_dir);
    let file = paths_file(state_dir, session_id);
    let mut set: BTreeSet<String> = fs::read_to_string(&file)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(ToString::to_string)
        .collect();
    for p in new_paths {
        set.insert(p.to_string_lossy().to_string());
    }
    let content = set.into_iter().collect::<Vec<_>>().join("\n");
    let _ = fs::write(&file, content);
}

fn read_session_paths(state_dir: &Path, session_id: &str) -> Vec<PathBuf> {
    let file = paths_file(state_dir, session_id);
    fs::read_to_string(&file)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(PathBuf::from)
        .collect()
}

fn clear_session_paths(state_dir: &Path, session_id: &str) {
    let _ = fs::remove_file(paths_file(state_dir, session_id));
}

fn read_retries(state_dir: &Path, session_id: &str) -> u32 {
    fs::read_to_string(retries_file(state_dir, session_id))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

fn write_retries(state_dir: &Path, session_id: &str, count: u32) {
    let _ = fs::create_dir_all(state_dir);
    let _ = fs::write(retries_file(state_dir, session_id), count.to_string());
}

fn clear_retries(state_dir: &Path, session_id: &str) {
    let _ = fs::remove_file(retries_file(state_dir, session_id));
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let modified = meta.modified().ok()?;
    let (secs, nanos) = match modified.duration_since(UNIX_EPOCH) {
        Ok(d) => (d.as_secs() as i64, d.subsec_nanos()),
        Err(e) => (-(e.duration().as_secs() as i64), e.duration().subsec_nanos()),
    };
    Some(FileStamp {
        mtime_secs: secs,
        mtime_nanos: nanos,
        len: meta.len(),
    })
}

fn git_repo_root(cwd: &Path) -> Option<PathBuf> {
    let output = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(cwd)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let root = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if root.is_empty() {
        None
    } else {
        Some(PathBuf::from(root))
    }
}

/// Snapshot all currently dirty/untracked lintable files in the git repo with their `(mtime, len)`.
/// Returns `None` if `cwd` is not inside a git worktree.
fn snapshot_git_dirty(cwd: &Path) -> Option<BTreeMap<String, FileStamp>> {
    let repo_root = git_repo_root(cwd)?;
    let output = Command::new("git")
        .args(["status", "--porcelain", "-uall"])
        .current_dir(&repo_root)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut map = BTreeMap::new();
    for line in stdout.lines() {
        if line.len() < 4 {
            continue;
        }
        let raw = line[3..].trim();
        let path_part = raw.rsplit(" -> ").next().unwrap_or(raw).trim_matches('"');
        let full = normalize_path(&repo_root.join(path_part));
        if classify_file(&full).is_none() {
            continue;
        }
        if let Some(stamp) = file_stamp(&full) {
            map.insert(full.to_string_lossy().to_string(), stamp);
        }
    }
    Some(map)
}

fn save_git_baseline(state_dir: &Path, session_id: &str, cwd: &Path) {
    let Some(snapshot) = snapshot_git_dirty(cwd) else {
        let _ = fs::remove_file(baseline_file(state_dir, session_id));
        return;
    };
    let _ = fs::create_dir_all(state_dir);
    if let Ok(json) = serde_json::to_string(&snapshot) {
        let _ = fs::write(baseline_file(state_dir, session_id), json);
    }
}

fn read_git_baseline(state_dir: &Path, session_id: &str) -> Option<BTreeMap<String, FileStamp>> {
    let raw = fs::read_to_string(baseline_file(state_dir, session_id)).ok()?;
    serde_json::from_str(&raw).ok()
}

fn clear_git_baseline(state_dir: &Path, session_id: &str) {
    let _ = fs::remove_file(baseline_file(state_dir, session_id));
}

/// Return files newly modified/created in git since the turn-start baseline.
/// Pre-existing dirty files whose `(mtime, len)` did not change are skipped!
fn git_changed_since_baseline(state_dir: &Path, session_id: &str, cwd: &Path) -> Vec<PathBuf> {
    let Some(baseline) = read_git_baseline(state_dir, session_id) else {
        return Vec::new();
    };
    let Some(current) = snapshot_git_dirty(cwd) else {
        return Vec::new();
    };
    current
        .into_iter()
        .filter(|(path, stamp)| baseline.get(path) != Some(stamp))
        .map(|(path, _)| PathBuf::from(path))
        .collect()
}

fn git_dirty_paths(cwd: &Path) -> Vec<PathBuf> {
    snapshot_git_dirty(cwd)
        .map(|m| m.into_keys().map(PathBuf::from).collect())
        .unwrap_or_default()
}

fn lint_targets_and_format(
    cwd: &Path,
    targets: &[PathBuf],
    explicit_config: Option<&Path>,
    fail_on: FailOn,
) -> Option<String> {
    let existing: Vec<PathBuf> = targets
        .iter()
        .filter(|p| p.is_file() && classify_file(p).is_some())
        .cloned()
        .collect();
    if existing.is_empty() {
        return None;
    }

    let start_dir = existing.first().and_then(|p| p.parent()).unwrap_or(cwd);
    if explicit_config.is_none()
        && discover_config(start_dir).is_none()
        && discover_config(cwd).is_none()
    {
        return None;
    }

    let config = load_config(start_dir, explicit_config)
        .or_else(|_| load_config(cwd, explicit_config))
        .ok()?;

    let filtered: Vec<PathBuf> = existing
        .into_iter()
        .filter(|p| {
            let rel = relative_to_root(&config.root_dir, p);
            !config.is_ignored(&rel)
        })
        .collect();
    if filtered.is_empty() {
        return None;
    }

    let report = lint_project(&config, &filtered, false);
    let blocking_count = report
        .diagnostics
        .iter()
        .filter(|d| match fail_on {
            FailOn::Error => d.severity == Severity::Error,
            FailOn::Warn => matches!(d.severity, Severity::Error | Severity::Warn),
        })
        .count();

    if blocking_count == 0 {
        return None;
    }

    let errors = report.error_count();
    let warnings = report.warning_count();
    let has_fixable = report.diagnostics.iter().any(|d| d.fix.is_some());

    let mut lines = Vec::new();
    let summary = match (errors, warnings) {
        (e, 0) => format!("{e} error{}", if e == 1 { "" } else { "s" }),
        (0, w) => format!("{w} warning{}", if w == 1 { "" } else { "s" }),
        (e, w) => format!(
            "{e} error{} and {w} warning{}",
            if e == 1 { "" } else { "s" },
            if w == 1 { "" } else { "s" }
        ),
    };
    lines.push(format!("systomic found {summary} in files you edited:"));

    for diag in report.diagnostics.iter().take(MAX_REPORTED_DIAGNOSTICS) {
        let rel = relative_to_root(&config.root_dir, &diag.file);
        let sev = match diag.severity {
            Severity::Error => "error",
            Severity::Warn => "warn",
            Severity::Off => continue,
        };
        lines.push(format!(
            "- {}:{}:{} [{}] {} ({})",
            rel.display(),
            diag.line,
            diag.column,
            sev,
            diag.message,
            diag.rule
        ));
    }

    if report.diagnostics.len() > MAX_REPORTED_DIAGNOSTICS {
        lines.push(format!(
            "... and {} more diagnostic(s).",
            report.diagnostics.len() - MAX_REPORTED_DIAGNOSTICS
        ));
    }

    if has_fixable {
        lines.push(
            "Fix these issues (or run `systomic check --fix`) before finishing.".to_string(),
        );
    } else {
        lines.push("Fix these issues before finishing.".to_string());
    }

    Some(lines.join("\n"))
}

pub fn process_hook_payload(
    payload: &Value,
    args: &HookArgs,
    explicit_config: Option<&Path>,
    state_dir: &Path,
) -> Value {
    let agent = detect_agent(payload, args.agent);
    let Some(event) = extract_event_name(payload) else {
        return json!({});
    };
    let cwd = extract_cwd(payload);
    let session_id = extract_session_id(payload, &cwd);

    match event {
        // Turn-start events: snapshot git dirty baseline once per user turn (0ms overhead on shell tools!).
        "UserPromptSubmit" | "beforeSubmitPrompt" | "BeforeAgent" | "PreInvocation" => {
            // Antigravity fires `PreInvocation` before every model call in a turn; only snapshot on `invocationNum == 0`.
            if event == "PreInvocation" {
                let invocation_num = payload
                    .get("invocationNum")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                if invocation_num > 0 {
                    return json!({});
                }
            }

            // Skip work altogether when this repo has no systomic config (unless explicit --config was passed).
            if explicit_config.is_some() || discover_config(&cwd).is_some() {
                clear_session_paths(state_dir, &session_id);
                clear_retries(state_dir, &session_id);
                save_git_baseline(state_dir, &session_id, &cwd);
            }

            match agent {
                HookAgent::Cursor => json!({ "continue": true }),
                HookAgent::Gemini => json!({ "decision": "allow" }),
                HookAgent::Claude
                | HookAgent::Codex
                | HookAgent::Antigravity
                | HookAgent::Grok => json!({}),
            }
        }

        // File-edit observation events: record paths for non-git dirs and optional `--mode live`.
        "PostToolUse" | "postToolUse" | "afterFileEdit" | "AfterTool" => {
            let edited = extract_edited_paths(payload, &cwd);
            if edited.is_empty() {
                return match agent {
                    HookAgent::Gemini => json!({ "decision": "allow" }),
                    _ => json!({}),
                };
            }
            record_session_paths(state_dir, &session_id, &edited);

            // In `--mode live`, return immediate non-destructive context for agents that support it.
            // Antigravity's PostToolUse only supports `overwriteResult` and Cursor's `afterFileEdit`
            // is observation-only, so both stay silent until Stop.
            if args.mode == HookMode::Live
                && !matches!(agent, HookAgent::Antigravity)
                && event != "afterFileEdit"
            {
                if let Some(feedback) =
                    lint_targets_and_format(&cwd, &edited, explicit_config, args.fail_on)
                {
                    return match agent {
                        HookAgent::Gemini => json!({
                            "decision": "allow",
                            "hookSpecificOutput": {
                                "additionalContext": feedback
                            }
                        }),
                        HookAgent::Cursor => json!({
                            "additional_context": feedback
                        }),
                        HookAgent::Claude | HookAgent::Codex | HookAgent::Grok => json!({
                            "hookSpecificOutput": {
                                "hookEventName": "PostToolUse",
                                "additionalContext": feedback
                            }
                        }),
                        HookAgent::Antigravity => json!({}),
                    };
                }
            }

            match agent {
                HookAgent::Gemini => json!({ "decision": "allow" }),
                _ => json!({}),
            }
        }

        // Turn-end quality gate: union of tracked edit paths + git files changed since turn-start baseline.
        "Stop" | "stop" | "AfterAgent" => {
            let continuation = is_continuation(payload);
            let cursor_loops = payload
                .get("loop_count")
                .and_then(Value::as_u64)
                .unwrap_or(0) as u32;

            if !continuation {
                clear_retries(state_dir, &session_id);
            } else if read_retries(state_dir, &session_id) >= args.max_retries
                || cursor_loops >= args.max_retries
            {
                clear_session_paths(state_dir, &session_id);
                clear_retries(state_dir, &session_id);
                clear_git_baseline(state_dir, &session_id);
                return match agent {
                    HookAgent::Gemini => json!({ "decision": "allow" }),
                    _ => json!({}),
                };
            }

            let mut target_set: BTreeSet<PathBuf> = BTreeSet::new();
            for p in read_session_paths(state_dir, &session_id) {
                target_set.insert(normalize_path(&p));
            }
            for p in git_changed_since_baseline(state_dir, &session_id, &cwd) {
                target_set.insert(p);
            }
            if target_set.is_empty() && args.fallback_git && !continuation {
                for p in git_dirty_paths(&cwd) {
                    target_set.insert(p);
                }
            }

            let targets: Vec<PathBuf> = target_set.into_iter().collect();
            if targets.is_empty() {
                clear_retries(state_dir, &session_id);
                clear_git_baseline(state_dir, &session_id);
                return match agent {
                    HookAgent::Gemini => json!({ "decision": "allow" }),
                    _ => json!({}),
                };
            }

            if let Some(feedback) =
                lint_targets_and_format(&cwd, &targets, explicit_config, args.fail_on)
            {
                let next_retry = read_retries(state_dir, &session_id) + 1;
                write_retries(state_dir, &session_id, next_retry);
                return match agent {
                    HookAgent::Antigravity => json!({
                        "decision": "continue",
                        "reason": feedback
                    }),
                    HookAgent::Cursor => json!({
                        "followup_message": feedback
                    }),
                    HookAgent::Gemini => json!({
                        "decision": "deny",
                        "reason": feedback
                    }),
                    HookAgent::Claude | HookAgent::Codex | HookAgent::Grok => json!({
                        "decision": "block",
                        "reason": feedback
                    }),
                };
            }

            clear_session_paths(state_dir, &session_id);
            clear_retries(state_dir, &session_id);
            clear_git_baseline(state_dir, &session_id);
            match agent {
                HookAgent::Gemini => json!({ "decision": "allow" }),
                _ => json!({}),
            }
        }

        _ => json!({}),
    }
}

// ---------------------------------------------------------------------------
// `systomic hook install` / `systomic hook uninstall`
// ---------------------------------------------------------------------------

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn agent_label(agent: HookAgent) -> &'static str {
    match agent {
        HookAgent::Claude => "Claude Code",
        HookAgent::Cursor => "Cursor / Grok Build",
        HookAgent::Codex => "Codex CLI",
        HookAgent::Antigravity => "Antigravity",
        HookAgent::Grok => "Grok Build CLI",
        HookAgent::Gemini => "Gemini CLI",
    }
}

fn agent_hint(agent: HookAgent, global: bool, local: bool) -> &'static str {
    match (agent, global, local) {
        (HookAgent::Claude, true, _) => "~/.claude/settings.json",
        (HookAgent::Claude, false, true) => ".claude/settings.local.json",
        (HookAgent::Claude, false, false) => ".claude/settings.json",
        (HookAgent::Cursor, true, _) => "~/.cursor/hooks.json",
        (HookAgent::Cursor, false, _) => ".cursor/hooks.json",
        (HookAgent::Codex, true, _) => "~/.codex/hooks.json",
        (HookAgent::Codex, false, _) => ".codex/hooks.json",
        (HookAgent::Antigravity, true, _) => "~/.gemini/config/hooks.json",
        (HookAgent::Antigravity, false, _) => ".agents/hooks.json",
        (HookAgent::Grok, true, _) => "~/.grok/hooks/systomic.json",
        (HookAgent::Grok, false, _) => ".grok/hooks/systomic.json",
        (HookAgent::Gemini, true, _) => "~/.gemini/settings.json",
        (HookAgent::Gemini, false, _) => ".gemini/settings.json",
    }
}

fn detect_existing_agents(base: &Path, global: bool) -> Vec<HookAgent> {
    let mut detected = Vec::new();
    if base.join(".claude").exists() {
        detected.push(HookAgent::Claude);
    }
    if base.join(".cursor").exists() {
        detected.push(HookAgent::Cursor);
    }
    if base.join(".codex").exists() {
        detected.push(HookAgent::Codex);
    }
    let agy_exists = if global {
        base.join(".gemini").join("config").exists()
    } else {
        base.join(".agents").exists()
    };
    if agy_exists {
        detected.push(HookAgent::Antigravity);
    }
    if base.join(".grok").exists() {
        detected.push(HookAgent::Grok);
    }
    if base.join(".gemini").exists() {
        detected.push(HookAgent::Gemini);
    }
    detected
}

fn expand_requested_targets(requested: &[HookInstallTarget]) -> Vec<HookAgent> {
    let mut out = Vec::new();
    for &target in requested {
        match target {
            HookInstallTarget::All => {
                for &a in ALL_AGENTS {
                    if !out.contains(&a) {
                        out.push(a);
                    }
                }
            }
            HookInstallTarget::Claude => push_unique(&mut out, HookAgent::Claude),
            HookInstallTarget::Codex => push_unique(&mut out, HookAgent::Codex),
            HookInstallTarget::Antigravity => push_unique(&mut out, HookAgent::Antigravity),
            HookInstallTarget::Cursor => push_unique(&mut out, HookAgent::Cursor),
            HookInstallTarget::Grok => push_unique(&mut out, HookAgent::Grok),
            HookInstallTarget::Gemini => push_unique(&mut out, HookAgent::Gemini),
        }
    }
    out
}

fn push_unique<T: PartialEq>(vec: &mut Vec<T>, item: T) {
    if !vec.contains(&item) {
        vec.push(item);
    }
}

fn config_path_for(agent: HookAgent, base: &Path, global: bool, local: bool) -> PathBuf {
    match (agent, global, local) {
        (HookAgent::Claude, true, _) => base.join(".claude").join("settings.json"),
        (HookAgent::Claude, false, true) => base.join(".claude").join("settings.local.json"),
        (HookAgent::Claude, false, false) => base.join(".claude").join("settings.json"),
        (HookAgent::Cursor, _, _) => base.join(".cursor").join("hooks.json"),
        (HookAgent::Codex, _, _) => base.join(".codex").join("hooks.json"),
        (HookAgent::Antigravity, true, _) => base.join(".gemini").join("config").join("hooks.json"),
        (HookAgent::Antigravity, false, _) => base.join(".agents").join("hooks.json"),
        (HookAgent::Grok, _, _) => base.join(".grok").join("hooks").join("systomic.json"),
        (HookAgent::Gemini, _, _) => base.join(".gemini").join("settings.json"),
    }
}

fn build_hook_command(
    global: bool,
    mode: HookMode,
    fail_on: FailOn,
    override_cmd: Option<&str>,
) -> String {
    if let Some(cmd) = override_cmd {
        return cmd.to_string();
    }
    // Avoid `npx` startup overhead (~150-300ms per call): invoke the local bin directly in projects,
    // or the global `systomic` binary on PATH for `--global`.
    let mut cmd = if global {
        "systomic hook".to_string()
    } else {
        "./node_modules/.bin/systomic hook".to_string()
    };
    if mode == HookMode::Live {
        cmd.push_str(" --mode live");
    }
    if fail_on == FailOn::Warn {
        cmd.push_str(" --fail-on warn");
    }
    cmd
}

fn is_systomic_hook_entry(entry: &Value) -> bool {
    if let Some(cmd) = entry.get("command").and_then(Value::as_str) {
        if cmd.contains("systomic hook") {
            return true;
        }
    }
    if let Some(hooks) = entry.get("hooks").and_then(Value::as_array) {
        return hooks.iter().any(|h| {
            h.get("command")
                .and_then(Value::as_str)
                .is_some_and(|c| c.contains("systomic hook"))
        });
    }
    false
}

fn read_json_object(path: &Path) -> Result<Map<String, Value>, String> {
    if !path.exists() {
        return Ok(Map::new());
    }
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    if raw.trim().is_empty() {
        return Ok(Map::new());
    }
    let val: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("failed to parse JSON in {}: {e}", path.display()))?;
    val.as_object()
        .cloned()
        .ok_or_else(|| format!("expected top-level JSON object in {}", path.display()))
}

fn write_json_object(path: &Path, obj: &Map<String, Value>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create directory {}: {e}", parent.display()))?;
    }
    let serialized = serde_json::to_string_pretty(&Value::Object(obj.clone()))
        .map_err(|e| format!("failed to serialize JSON: {e}"))?;
    fs::write(path, format!("{serialized}\n"))
        .map_err(|e| format!("failed to write {}: {e}", path.display()))
}

fn upsert_event_entry(hooks_obj: &mut Map<String, Value>, event: &str, entry: Value) {
    let arr = hooks_obj
        .entry(event.to_string())
        .or_insert_with(|| Value::Array(Vec::new()));
    let Some(list) = arr.as_array_mut() else {
        *arr = Value::Array(vec![entry]);
        return;
    };
    list.retain(|item| !is_systomic_hook_entry(item));
    list.push(entry);
}

fn remove_event_entry(hooks_obj: &mut Map<String, Value>, event: &str) -> bool {
    let Some(arr) = hooks_obj.get_mut(event).and_then(Value::as_array_mut) else {
        return false;
    };
    let before = arr.len();
    arr.retain(|item| !is_systomic_hook_entry(item));
    let removed = arr.len() != before;
    if arr.is_empty() {
        hooks_obj.remove(event);
    }
    removed
}

pub fn install_for_agent(agent: HookAgent, path: &Path, command: &str) -> Result<(), String> {
    let mut root = read_json_object(path)?;

    match agent {
        HookAgent::Claude => {
            let hooks = root
                .entry("hooks".to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            let hooks_obj = hooks
                .as_object_mut()
                .ok_or_else(|| format!("`hooks` in {} must be a JSON object", path.display()))?;
            upsert_event_entry(
                hooks_obj,
                "UserPromptSubmit",
                json!({
                    "hooks": [{ "type": "command", "command": command }]
                }),
            );
            upsert_event_entry(
                hooks_obj,
                "PostToolUse",
                json!({
                    "matcher": "Edit|Write|MultiEdit",
                    "hooks": [{ "type": "command", "command": command }]
                }),
            );
            upsert_event_entry(
                hooks_obj,
                "Stop",
                json!({
                    "matcher": "",
                    "hooks": [{ "type": "command", "command": command }]
                }),
            );
        }
        HookAgent::Codex => {
            let hooks = root
                .entry("hooks".to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            let hooks_obj = hooks
                .as_object_mut()
                .ok_or_else(|| format!("`hooks` in {} must be a JSON object", path.display()))?;
            upsert_event_entry(
                hooks_obj,
                "UserPromptSubmit",
                json!({
                    "hooks": [{ "type": "command", "command": command }]
                }),
            );
            upsert_event_entry(
                hooks_obj,
                "PostToolUse",
                json!({
                    "matcher": "apply_patch|file_write",
                    "hooks": [{ "type": "command", "command": command }]
                }),
            );
            upsert_event_entry(
                hooks_obj,
                "Stop",
                json!({
                    "hooks": [{ "type": "command", "command": command }]
                }),
            );
        }
        HookAgent::Antigravity => {
            root.insert(
                "systomic".to_string(),
                json!({
                    "PreInvocation": [
                        { "type": "command", "command": command, "timeout": 10 }
                    ],
                    "PostToolUse": [
                        {
                            "matcher": "edit_file|write_file",
                            "hooks": [{ "type": "command", "command": command, "timeout": 10 }]
                        }
                    ],
                    "Stop": [
                        { "type": "command", "command": command, "timeout": 30 }
                    ]
                }),
            );
        }
        HookAgent::Cursor => {
            root.entry("version".to_string()).or_insert_with(|| json!(1));
            let hooks = root
                .entry("hooks".to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            let hooks_obj = hooks
                .as_object_mut()
                .ok_or_else(|| format!("`hooks` in {} must be a JSON object", path.display()))?;
            upsert_event_entry(
                hooks_obj,
                "beforeSubmitPrompt",
                json!({ "command": command, "timeout": 10 }),
            );
            upsert_event_entry(
                hooks_obj,
                "afterFileEdit",
                json!({ "command": command, "timeout": 10 }),
            );
            upsert_event_entry(
                hooks_obj,
                "stop",
                json!({ "command": command, "timeout": 30 }),
            );
        }
        HookAgent::Grok => {
            root.entry("version".to_string()).or_insert_with(|| json!(1));
            let hooks = root
                .entry("hooks".to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            let hooks_obj = hooks
                .as_object_mut()
                .ok_or_else(|| format!("`hooks` in {} must be a JSON object", path.display()))?;
            upsert_event_entry(
                hooks_obj,
                "UserPromptSubmit",
                json!({
                    "hooks": [{ "type": "command", "command": command, "timeout": 10 }]
                }),
            );
            upsert_event_entry(
                hooks_obj,
                "PostToolUse",
                json!({
                    "matcher": "Edit|Write",
                    "hooks": [{ "type": "command", "command": command, "timeout": 10 }]
                }),
            );
            upsert_event_entry(
                hooks_obj,
                "Stop",
                json!({
                    "hooks": [{ "type": "command", "command": command, "timeout": 30 }]
                }),
            );
        }
        HookAgent::Gemini => {
            let hooks = root
                .entry("hooks".to_string())
                .or_insert_with(|| Value::Object(Map::new()));
            let hooks_obj = hooks
                .as_object_mut()
                .ok_or_else(|| format!("`hooks` in {} must be a JSON object", path.display()))?;
            upsert_event_entry(
                hooks_obj,
                "BeforeAgent",
                json!({
                    "matcher": "*",
                    "hooks": [{ "name": "systomic", "type": "command", "command": command, "timeout": 10000 }]
                }),
            );
            upsert_event_entry(
                hooks_obj,
                "AfterTool",
                json!({
                    "matcher": "write_file|replace",
                    "hooks": [{ "name": "systomic", "type": "command", "command": command, "timeout": 10000 }]
                }),
            );
            upsert_event_entry(
                hooks_obj,
                "AfterAgent",
                json!({
                    "matcher": "*",
                    "hooks": [{ "name": "systomic", "type": "command", "command": command, "timeout": 30000 }]
                }),
            );
        }
    }

    write_json_object(path, &root)
}

pub fn uninstall_for_agent(agent: HookAgent, path: &Path) -> Result<bool, String> {
    if !path.exists() {
        return Ok(false);
    }
    let mut root = read_json_object(path)?;
    let changed = match agent {
        HookAgent::Claude | HookAgent::Codex | HookAgent::Grok => {
            let mut removed = false;
            if let Some(hooks_obj) = root.get_mut("hooks").and_then(Value::as_object_mut) {
                removed |= remove_event_entry(hooks_obj, "UserPromptSubmit");
                removed |= remove_event_entry(hooks_obj, "PostToolUse");
                removed |= remove_event_entry(hooks_obj, "Stop");
                if hooks_obj.is_empty() {
                    root.remove("hooks");
                }
            }
            removed
        }
        HookAgent::Cursor => {
            let mut removed = false;
            if let Some(hooks_obj) = root.get_mut("hooks").and_then(Value::as_object_mut) {
                removed |= remove_event_entry(hooks_obj, "beforeSubmitPrompt");
                removed |= remove_event_entry(hooks_obj, "afterFileEdit");
                removed |= remove_event_entry(hooks_obj, "postToolUse");
                removed |= remove_event_entry(hooks_obj, "stop");
                if hooks_obj.is_empty() {
                    root.remove("hooks");
                }
            }
            removed
        }
        HookAgent::Gemini => {
            let mut removed = false;
            if let Some(hooks_obj) = root.get_mut("hooks").and_then(Value::as_object_mut) {
                removed |= remove_event_entry(hooks_obj, "BeforeAgent");
                removed |= remove_event_entry(hooks_obj, "AfterTool");
                removed |= remove_event_entry(hooks_obj, "AfterAgent");
                if hooks_obj.is_empty() {
                    root.remove("hooks");
                }
            }
            removed
        }
        HookAgent::Antigravity => root.remove("systomic").is_some(),
    };

    if changed {
        // For dedicated `.grok/hooks/systomic.json`, remove the file if only `"version"` (or nothing) remains.
        if agent == HookAgent::Grok
            && path.file_name().and_then(|n| n.to_str()) == Some("systomic.json")
            && root.keys().all(|k| k == "version")
        {
            fs::remove_file(path)
                .map_err(|e| format!("failed to remove {}: {e}", path.display()))?;
        } else {
            write_json_object(path, &root)?;
        }
    }
    Ok(changed)
}

fn prompt_interactive_install(
    cwd: &Path,
    explicit_global: bool,
    local: bool,
) -> Result<(bool, Vec<HookAgent>), String> {
    cliclack::intro("systomic hook install").map_err(|e| e.to_string())?;

    let global = if explicit_global || local {
        explicit_global
    } else {
        cliclack::select("Where should the hooks be installed?")
            .item(false, "Project (current repository)", "checked in for your team")
            .item(true, "Global (your user home)", "auto-skips repos without systomic.json")
            .interact()
            .map_err(|e| e.to_string())?
    };

    let base = if global {
        home_dir().ok_or_else(|| "could not determine home directory".to_string())?
    } else {
        cwd.to_path_buf()
    };

    let detected = detect_existing_agents(&base, global);
    let mut prompt = cliclack::multiselect("Which coding agents do you use?")
        .required(true);

    for &agent in ALL_AGENTS {
        prompt = prompt.item(agent, agent_label(agent), agent_hint(agent, global, local));
    }
    if !detected.is_empty() {
        prompt = prompt.initial_values(detected);
    }

    let selected: Vec<HookAgent> = prompt.interact().map_err(|e| e.to_string())?;
    Ok((global, selected))
}

fn run_install(
    requested: &[HookInstallTarget],
    global_flag: bool,
    local: bool,
    mode: HookMode,
    fail_on: FailOn,
    override_cmd: Option<&str>,
) -> ExitCode {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let interactive = requested.is_empty() && io::stdin().is_terminal() && io::stdout().is_terminal();

    let (global, agents) = if !requested.is_empty() {
        (global_flag, expand_requested_targets(requested))
    } else if interactive {
        match prompt_interactive_install(&cwd, global_flag, local) {
            Ok(pair) => pair,
            Err(err) => {
                let _ = cliclack::outro_cancel(format!("Cancelled: {err}"));
                return ExitCode::from(1);
            }
        }
    } else {
        // Non-interactive shell without explicit agent args: never silently dump all 6 agent folders!
        let base = if global_flag {
            match home_dir() {
                Some(h) => h,
                None => {
                    eprintln!("could not determine home directory for --global install");
                    return ExitCode::from(1);
                }
            }
        } else {
            cwd.clone()
        };
        let detected = if global_flag {
            Vec::new()
        } else {
            detect_existing_agents(&base, false)
        };
        if detected.is_empty() {
            eprintln!(
                "No agents specified in non-interactive mode.\nPass one or more agents explicitly, e.g.:\n  systomic hook install claude cursor\nAvailable: claude, cursor, codex, antigravity, grok, gemini, all"
            );
            return ExitCode::from(1);
        }
        (global_flag, detected)
    };

    let base = if global {
        let Some(home) = home_dir() else {
            eprintln!("could not determine home directory for --global install");
            return ExitCode::from(1);
        };
        home
    } else {
        cwd
    };

    let command = build_hook_command(global, mode, fail_on, override_cmd);
    let mut installed_paths = Vec::new();

    for agent in agents {
        let target = config_path_for(agent, &base, global, local);
        if let Err(err) = install_for_agent(agent, &target, &command) {
            if interactive {
                let _ = cliclack::outro_cancel(format!(
                    "Failed installing {} hook: {err}",
                    agent_label(agent)
                ));
            } else {
                eprintln!("error installing {} hook: {err}", agent_label(agent));
            }
            return ExitCode::from(1);
        }
        installed_paths.push(format!("{} ({})", agent_label(agent), target.display()));
    }

    if interactive {
        let _ = cliclack::outro(format!(
            "Installed systomic hooks:\n  {}",
            installed_paths.join("\n  ")
        ));
    } else {
        for line in installed_paths {
            println!("Installed {line}");
        }
    }
    ExitCode::SUCCESS
}

fn run_uninstall(requested: &[HookInstallTarget], global: bool, local: bool) -> ExitCode {
    let base = if global {
        let Some(home) = home_dir() else {
            eprintln!("could not determine home directory for --global uninstall");
            return ExitCode::from(1);
        };
        home
    } else {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    };

    let targets = if requested.is_empty() {
        ALL_AGENTS.to_vec()
    } else {
        expand_requested_targets(requested)
    };

    let mut any_removed = false;
    for agent in targets {
        let target = config_path_for(agent, &base, global, local);
        match uninstall_for_agent(agent, &target) {
            Ok(true) => {
                any_removed = true;
                println!(
                    "Removed {} hook from {}",
                    agent_label(agent),
                    target.display()
                );
            }
            Ok(false) => {}
            Err(err) => {
                eprintln!("error removing {} hook: {err}", agent_label(agent));
                return ExitCode::from(1);
            }
        }
    }
    if !any_removed {
        println!("No systomic hooks found to remove.");
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn default_args() -> HookArgs {
        HookArgs {
            action: None,
            agent: None,
            mode: HookMode::Stop,
            fail_on: FailOn::Error,
            max_retries: 2,
            fallback_git: false,
        }
    }

    fn setup_project() -> TempDir {
        let dir = TempDir::new().expect("tempdir");
        fs::write(
            dir.path().join("systomic.json"),
            r#"{ "extends": ["recommended"] }"#,
        )
        .unwrap();
        dir
    }

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .status()
            .expect("git command");
        assert!(status.success(), "git {args:?} failed");
    }

    #[test]
    fn claude_post_tool_use_tracks_and_stop_blocks_until_fixed() {
        let dir = setup_project();
        let state_dir = TempDir::new().unwrap();
        let bad_file = dir.path().join("Button.tsx");
        fs::write(
            &bad_file,
            r#"export const B = () => <button className="focus:ring-2" />;"#,
        )
        .unwrap();

        let args = default_args();

        let post = json!({
            "hook_event_name": "PostToolUse",
            "session_id": "claude-s1",
            "cwd": dir.path().to_string_lossy(),
            "tool_name": "Edit",
            "tool_input": { "file_path": bad_file.to_string_lossy() }
        });
        assert_eq!(
            process_hook_payload(&post, &args, None, state_dir.path()),
            json!({})
        );

        let stop = json!({
            "hook_event_name": "Stop",
            "session_id": "claude-s1",
            "cwd": dir.path().to_string_lossy(),
            "stop_hook_active": false
        });
        let res = process_hook_payload(&stop, &args, None, state_dir.path());
        assert_eq!(res["decision"], "block");
        let reason = res["reason"].as_str().unwrap();
        assert!(reason.contains("prefer-focus-visible"), "reason: {reason}");
        assert!(reason.contains("Button.tsx"), "reason: {reason}");

        fs::write(
            &bad_file,
            r#"export const B = () => <button className="focus-visible:ring-2" />;"#,
        )
        .unwrap();
        let stop_after_fix = json!({
            "hook_event_name": "Stop",
            "session_id": "claude-s1",
            "cwd": dir.path().to_string_lossy(),
            "stop_hook_active": true
        });
        assert_eq!(
            process_hook_payload(&stop_after_fix, &args, None, state_dir.path()),
            json!({})
        );
    }

    #[test]
    fn turn_start_git_baseline_catches_bash_edits_and_ignores_preexisting_wip() {
        let dir = setup_project();
        let state_dir = TempDir::new().unwrap();

        git(dir.path(), &["init", "-q"]);
        let clean_file = dir.path().join("Clean.tsx");
        let preexisting_wip = dir.path().join("OldWip.tsx");
        fs::write(
            &clean_file,
            r#"export const Clean = () => <button className="focus-visible:ring-2" />;"#,
        )
        .unwrap();
        fs::write(
            &preexisting_wip,
            r#"export const Wip = () => <button className="focus-visible:ring-2" />;"#,
        )
        .unwrap();
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-q", "-m", "init"]);

        // Pre-existing dirty WIP file with a violation BEFORE the user prompt starts.
        fs::write(
            &preexisting_wip,
            r#"export const Wip = () => <button className="focus:ring-2" />;"#,
        )
        .unwrap();

        let args = default_args();

        // 1. Turn-start (`UserPromptSubmit`) captures baseline containing OldWip.tsx.
        let start = json!({
            "hook_event_name": "UserPromptSubmit",
            "session_id": "bash-session",
            "cwd": dir.path().to_string_lossy()
        });
        assert_eq!(
            process_hook_payload(&start, &args, None, state_dir.path()),
            json!({})
        );

        // 2. Pure Q&A turn (no files changed): Stop ignores OldWip.tsx!
        let stop_no_edits = json!({
            "hook_event_name": "Stop",
            "session_id": "bash-session",
            "cwd": dir.path().to_string_lossy(),
            "stop_hook_active": false
        });
        assert_eq!(
            process_hook_payload(&stop_no_edits, &args, None, state_dir.path()),
            json!({})
        );

        // 3. New turn: agent modifies Clean.tsx via raw Bash (`sed`/`cat >`) — NO PostToolUse ever fires!
        process_hook_payload(&start, &args, None, state_dir.path());
        fs::write(
            &clean_file,
            r#"export const Clean = () => <button className="focus:outline-none" />;"#,
        )
        .unwrap();

        let stop_after_bash = json!({
            "hook_event_name": "Stop",
            "session_id": "bash-session",
            "cwd": dir.path().to_string_lossy(),
            "stop_hook_active": false
        });
        let res = process_hook_payload(&stop_after_bash, &args, None, state_dir.path());
        assert_eq!(res["decision"], "block");
        let reason = res["reason"].as_str().unwrap();
        assert!(reason.contains("Clean.tsx"), "must catch Bash edit: {reason}");
        assert!(
            !reason.contains("OldWip.tsx"),
            "must NOT complain about pre-existing WIP: {reason}"
        );
    }

    #[test]
    fn codex_apply_patch_tracks_paths_and_respects_max_retries() {
        let dir = setup_project();
        let state_dir = TempDir::new().unwrap();
        let bad_file = dir.path().join("src").join("App.tsx");
        fs::create_dir_all(bad_file.parent().unwrap()).unwrap();
        fs::write(
            &bad_file,
            r#"export const A = () => <button className="focus:outline-none" />;"#,
        )
        .unwrap();

        let args = HookArgs {
            max_retries: 1,
            ..default_args()
        };

        let patch_payload = json!({
            "hook_event_name": "PostToolUse",
            "session_id": "codex-s1",
            "turn_id": "turn-1",
            "cwd": dir.path().to_string_lossy(),
            "tool_name": "apply_patch",
            "tool_input": "*** Begin Patch\n*** Update File: src/App.tsx\n@@\n+export const A = () => <button className=\"focus:outline-none\" />;\n*** End Patch"
        });
        assert_eq!(detect_agent(&patch_payload, None), HookAgent::Codex);
        assert_eq!(
            process_hook_payload(&patch_payload, &args, None, state_dir.path()),
            json!({})
        );

        let stop1 = json!({
            "hook_event_name": "Stop",
            "session_id": "codex-s1",
            "turn_id": "turn-1",
            "cwd": dir.path().to_string_lossy(),
            "stop_hook_active": false
        });
        assert_eq!(
            process_hook_payload(&stop1, &args, None, state_dir.path())["decision"],
            "block"
        );

        let stop2 = json!({
            "hook_event_name": "Stop",
            "session_id": "codex-s1",
            "turn_id": "turn-1",
            "cwd": dir.path().to_string_lossy(),
            "stop_hook_active": true
        });
        assert_eq!(
            process_hook_payload(&stop2, &args, None, state_dir.path()),
            json!({})
        );
    }

    #[test]
    fn cursor_uses_before_submit_prompt_after_file_edit_and_followup_message() {
        let dir = setup_project();
        let state_dir = TempDir::new().unwrap();
        let bad_file = dir.path().join("Card.tsx");
        fs::write(
            &bad_file,
            r#"export const C = () => <button className="focus:ring-2" />;"#,
        )
        .unwrap();

        let args = default_args();

        let before = json!({
            "hook_event_name": "beforeSubmitPrompt",
            "conversation_id": "cursor-1",
            "cwd": dir.path().to_string_lossy()
        });
        assert_eq!(detect_agent(&before, None), HookAgent::Cursor);
        assert_eq!(
            process_hook_payload(&before, &args, None, state_dir.path()),
            json!({ "continue": true })
        );

        let edit = json!({
            "hook_event_name": "afterFileEdit",
            "conversation_id": "cursor-1",
            "cwd": dir.path().to_string_lossy(),
            "file_path": bad_file.to_string_lossy()
        });
        assert_eq!(
            process_hook_payload(&edit, &args, None, state_dir.path()),
            json!({})
        );

        let stop = json!({
            "hook_event_name": "stop",
            "conversation_id": "cursor-1",
            "cwd": dir.path().to_string_lossy(),
            "status": "completed",
            "loop_count": 0
        });
        let res = process_hook_payload(&stop, &args, None, state_dir.path());
        assert!(
            res["followup_message"]
                .as_str()
                .unwrap()
                .contains("prefer-focus-visible")
        );

        // Respects Cursor's `loop_count >= max_retries`.
        let stop_capped = json!({
            "hook_event_name": "stop",
            "conversation_id": "cursor-1",
            "cwd": dir.path().to_string_lossy(),
            "status": "completed",
            "loop_count": 2
        });
        assert_eq!(
            process_hook_payload(&stop_capped, &args, None, state_dir.path()),
            json!({})
        );
    }

    #[test]
    fn gemini_cli_uses_before_agent_after_tool_and_deny_on_after_agent() {
        let dir = setup_project();
        let state_dir = TempDir::new().unwrap();
        let bad_file = dir.path().join("Gem.tsx");
        fs::write(
            &bad_file,
            r#"export const G = () => <button className="focus:ring-2" />;"#,
        )
        .unwrap();

        let args = default_args();

        let before = json!({
            "hook_event_name": "BeforeAgent",
            "session_id": "gem-1",
            "cwd": dir.path().to_string_lossy()
        });
        assert_eq!(detect_agent(&before, None), HookAgent::Gemini);
        assert_eq!(
            process_hook_payload(&before, &args, None, state_dir.path()),
            json!({ "decision": "allow" })
        );

        let after_tool = json!({
            "hook_event_name": "AfterTool",
            "session_id": "gem-1",
            "cwd": dir.path().to_string_lossy(),
            "tool_name": "write_file",
            "tool_input": { "file_path": bad_file.to_string_lossy() }
        });
        assert_eq!(
            process_hook_payload(&after_tool, &args, None, state_dir.path()),
            json!({ "decision": "allow" })
        );

        let after_agent = json!({
            "hook_event_name": "AfterAgent",
            "session_id": "gem-1",
            "cwd": dir.path().to_string_lossy(),
            "stop_hook_active": false
        });
        let res = process_hook_payload(&after_agent, &args, None, state_dir.path());
        assert_eq!(res["decision"], "deny");
        assert!(res["reason"].as_str().unwrap().contains("Gem.tsx"));
    }

    #[test]
    fn antigravity_uses_camel_case_and_decision_continue() {
        let dir = setup_project();
        let state_dir = TempDir::new().unwrap();
        let bad_css = dir.path().join("styles.css");
        fs::write(&bad_css, ".btn:focus { outline: 2px solid; }\n").unwrap();

        let args = HookArgs {
            mode: HookMode::Live,
            ..default_args()
        };

        let pre0 = json!({
            "hookEventName": "PreInvocation",
            "conversationId": "agy-conv-1",
            "cwd": dir.path().to_string_lossy(),
            "invocationNum": 0
        });
        assert_eq!(detect_agent(&pre0, None), HookAgent::Antigravity);
        assert_eq!(
            process_hook_payload(&pre0, &args, None, state_dir.path()),
            json!({})
        );

        let post = json!({
            "hookEventName": "PostToolUse",
            "conversationId": "agy-conv-1",
            "cwd": dir.path().to_string_lossy(),
            "toolCall": {
                "id": "call_1",
                "name": "edit_file",
                "args": { "Path": bad_css.to_string_lossy() }
            }
        });
        assert_eq!(
            process_hook_payload(&post, &args, None, state_dir.path()),
            json!({})
        );

        let stop = json!({
            "hookEventName": "Stop",
            "conversationId": "agy-conv-1",
            "cwd": dir.path().to_string_lossy(),
            "continuationActive": false
        });
        let res = process_hook_payload(&stop, &args, None, state_dir.path());
        assert_eq!(res["decision"], "continue");
        assert!(res["reason"].as_str().unwrap().contains("styles.css"));
    }

    #[test]
    fn fails_open_when_project_has_no_systomic_config() {
        let dir = TempDir::new().unwrap();
        let state_dir = TempDir::new().unwrap();
        let bad_file = dir.path().join("NoConfig.tsx");
        fs::write(
            &bad_file,
            r#"export const X = () => <button className="focus:ring-2" />;"#,
        )
        .unwrap();

        let args = default_args();
        let post = json!({
            "hook_event_name": "PostToolUse",
            "session_id": "no-cfg",
            "cwd": dir.path().to_string_lossy(),
            "tool_name": "Write",
            "tool_input": { "file_path": bad_file.to_string_lossy() }
        });
        process_hook_payload(&post, &args, None, state_dir.path());

        let stop = json!({
            "hook_event_name": "Stop",
            "session_id": "no-cfg",
            "cwd": dir.path().to_string_lossy(),
            "stop_hook_active": false
        });
        assert_eq!(
            process_hook_payload(&stop, &args, None, state_dir.path()),
            json!({})
        );
    }

    #[test]
    fn install_and_uninstall_preserve_existing_hooks_across_all_six_agents() {
        let dir = TempDir::new().unwrap();
        let cmd = "./node_modules/.bin/systomic hook";

        // 1. Claude
        let claude_path = dir.path().join(".claude/settings.json");
        fs::create_dir_all(claude_path.parent().unwrap()).unwrap();
        fs::write(
            &claude_path,
            r#"{
  "permissions": { "allow": ["Bash(pnpm test)"] },
  "hooks": {
    "PostToolUse": [
      { "matcher": "Bash", "hooks": [{ "type": "command", "command": "echo hi" }] }
    ]
  }
}"#,
        )
        .unwrap();

        install_for_agent(HookAgent::Claude, &claude_path, cmd).unwrap();
        install_for_agent(HookAgent::Claude, &claude_path, cmd).unwrap(); // idempotent
        let claude: Value = serde_json::from_str(&fs::read_to_string(&claude_path).unwrap()).unwrap();
        assert_eq!(claude["permissions"]["allow"][0], "Bash(pnpm test)");
        assert_eq!(claude["hooks"]["UserPromptSubmit"].as_array().unwrap().len(), 1);
        assert_eq!(claude["hooks"]["PostToolUse"].as_array().unwrap().len(), 2);
        assert_eq!(claude["hooks"]["Stop"].as_array().unwrap().len(), 1);
        assert!(uninstall_for_agent(HookAgent::Claude, &claude_path).unwrap());
        let claude_after: Value =
            serde_json::from_str(&fs::read_to_string(&claude_path).unwrap()).unwrap();
        assert_eq!(claude_after["hooks"]["PostToolUse"].as_array().unwrap().len(), 1);
        assert!(claude_after["hooks"].get("UserPromptSubmit").is_none());

        // 2. Cursor / Grok Build
        let cursor_path = dir.path().join(".cursor/hooks.json");
        install_for_agent(HookAgent::Cursor, &cursor_path, cmd).unwrap();
        let cursor: Value = serde_json::from_str(&fs::read_to_string(&cursor_path).unwrap()).unwrap();
        assert_eq!(cursor["version"], 1);
        assert_eq!(cursor["hooks"]["beforeSubmitPrompt"][0]["command"], cmd);
        assert_eq!(cursor["hooks"]["afterFileEdit"][0]["command"], cmd);
        assert_eq!(cursor["hooks"]["stop"][0]["command"], cmd);
        assert!(uninstall_for_agent(HookAgent::Cursor, &cursor_path).unwrap());

        // 3. Grok Build CLI (dedicated file removed cleanly on uninstall)
        let grok_path = dir.path().join(".grok/hooks/systomic.json");
        install_for_agent(HookAgent::Grok, &grok_path, cmd).unwrap();
        assert!(grok_path.exists());
        assert!(uninstall_for_agent(HookAgent::Grok, &grok_path).unwrap());
        assert!(!grok_path.exists());

        // 4. Gemini CLI
        let gemini_path = dir.path().join(".gemini/settings.json");
        install_for_agent(HookAgent::Gemini, &gemini_path, cmd).unwrap();
        let gemini: Value = serde_json::from_str(&fs::read_to_string(&gemini_path).unwrap()).unwrap();
        assert_eq!(gemini["hooks"]["BeforeAgent"][0]["hooks"][0]["timeout"], 10000);
        assert_eq!(gemini["hooks"]["AfterAgent"][0]["hooks"][0]["timeout"], 30000);
        assert!(uninstall_for_agent(HookAgent::Gemini, &gemini_path).unwrap());

        // 5. Antigravity
        let agy_path = dir.path().join(".agents/hooks.json");
        install_for_agent(HookAgent::Antigravity, &agy_path, cmd).unwrap();
        let agy: Value = serde_json::from_str(&fs::read_to_string(&agy_path).unwrap()).unwrap();
        assert_eq!(agy["systomic"]["PreInvocation"][0]["command"], cmd);
        assert_eq!(agy["systomic"]["Stop"][0]["command"], cmd);
        assert!(uninstall_for_agent(HookAgent::Antigravity, &agy_path).unwrap());

        // 6. Codex
        let codex_path = dir.path().join(".codex/hooks.json");
        install_for_agent(HookAgent::Codex, &codex_path, cmd).unwrap();
        let codex: Value = serde_json::from_str(&fs::read_to_string(&codex_path).unwrap()).unwrap();
        assert_eq!(codex["hooks"]["UserPromptSubmit"].as_array().unwrap().len(), 1);
        assert!(uninstall_for_agent(HookAgent::Codex, &codex_path).unwrap());
    }
}
