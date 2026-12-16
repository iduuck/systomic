use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use clap::{Args, Subcommand, ValueEnum};
use serde_json::{Map, Value, json};
use systomic_config::{Severity, discover_config, load_config};
use systomic_project::{discovery::classify_file, relative_to_root};
use systomic_rules::lint_project;

const MAX_REPORTED_DIAGNOSTICS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum HookAgent {
    Claude,
    Codex,
    Antigravity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum HookInstallTarget {
    Claude,
    Codex,
    Antigravity,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Default)]
pub enum HookMode {
    /// PostToolUse silently tracks edited files; Stop lints them and blocks on violations.
    #[default]
    Stop,
    /// PostToolUse also returns immediate diagnostics for the edited file (Claude & Codex).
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

    /// Fall back to `git status` on Stop when no files were recorded by PostToolUse.
    #[arg(long)]
    pub fallback_git: bool,
}

#[derive(Debug, Subcommand)]
pub enum HookAction {
    /// Install systomic hooks into agent config files (non-destructive JSON merge).
    Install {
        /// Agents to configure (defaults to detected `.claude`/`.codex`/`.agents`, or all).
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
        /// Agents to clean up (defaults to all).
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
    println!("{}", serde_json::to_string(&response).unwrap_or_else(|_| "{}".to_string()));
    ExitCode::SUCCESS
}

fn default_state_dir() -> PathBuf {
    std::env::temp_dir().join("systomic-hooks")
}

fn detect_agent(payload: &Value, explicit: Option<HookAgent>) -> HookAgent {
    if let Some(agent) = explicit {
        return agent;
    }
    if payload.get("hookEventName").is_some()
        || payload.get("toolCall").is_some()
        || payload.get("conversationId").is_some()
        || payload.get("continuationActive").is_some()
    {
        return HookAgent::Antigravity;
    }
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
        .get("workspacePaths")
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
        .or_else(|| payload.get("session_id"))
        .and_then(Value::as_str)
    {
        if !id.is_empty() {
            return sanitize_session_id(id);
        }
    }
    // Stable fallback derived from cwd bytes (FNV-1a 64-bit).
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in cwd.to_string_lossy().as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("cwd-{hash:016x}")
}

fn is_continuation(payload: &Value) -> bool {
    payload
        .get("continuationActive")
        .or_else(|| payload.get("stop_hook_active"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn resolve_file_path(cwd: &Path, raw: &str) -> PathBuf {
    let p = PathBuf::from(raw.trim());
    if p.is_absolute() { p } else { cwd.join(p) }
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

    // Claude Code & Codex: { tool_name: "Edit" | "Write" | "apply_patch", tool_input: ... }
    if let Some(tool_name) = payload.get("tool_name").and_then(Value::as_str) {
        let is_edit_tool = matches!(
            tool_name,
            "Edit"
                | "Write"
                | "MultiEdit"
                | "NotebookEdit"
                | "apply_patch"
                | "file_write"
                | "write_file"
                | "edit_file"
                | "create_file"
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

    // Filter to supported systomic file kinds and deduplicate.
    let mut seen = BTreeSet::new();
    paths
        .into_iter()
        .filter(|p| classify_file(p).is_some())
        .filter(|p| seen.insert(p.clone()))
        .collect()
}

fn paths_file(state_dir: &Path, session_id: &str) -> PathBuf {
    state_dir.join(format!("{session_id}.paths"))
}

fn retries_file(state_dir: &Path, session_id: &str) -> PathBuf {
    state_dir.join(format!("{session_id}.retries"))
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

fn git_dirty_paths(cwd: &Path) -> Vec<PathBuf> {
    let Ok(output) = Command::new("git")
        .args(["status", "--porcelain", "-uall"])
        .current_dir(cwd)
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut out = Vec::new();
    for line in stdout.lines() {
        if line.len() < 4 {
            continue;
        }
        let raw = line[3..].trim();
        let path_part = raw.rsplit(" -> ").next().unwrap_or(raw).trim_matches('"');
        let full = resolve_file_path(cwd, path_part);
        if classify_file(&full).is_some() {
            out.push(full);
        }
    }
    out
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

    // Fail-open when this repository does not have a systomic config (unless explicit --config was passed).
    let start_dir = existing
        .first()
        .and_then(|p| p.parent())
        .unwrap_or(cwd);
    if explicit_config.is_none() && discover_config(start_dir).is_none() && discover_config(cwd).is_none() {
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
        "PostToolUse" => {
            let edited = extract_edited_paths(payload, &cwd);
            if edited.is_empty() {
                return json!({});
            }
            record_session_paths(state_dir, &session_id, &edited);

            // In `--mode live`, Claude & Codex support non-destructive `additionalContext` on PostToolUse.
            // Antigravity's PostToolUse only supports `overwriteResult`, so it stays a silent tracker.
            if args.mode == HookMode::Live && agent != HookAgent::Antigravity {
                if let Some(feedback) =
                    lint_targets_and_format(&cwd, &edited, explicit_config, args.fail_on)
                {
                    return json!({
                        "hookSpecificOutput": {
                            "hookEventName": "PostToolUse",
                            "additionalContext": feedback
                        }
                    });
                }
            }
            json!({})
        }
        "Stop" => {
            let continuation = is_continuation(payload);
            if !continuation {
                clear_retries(state_dir, &session_id);
            } else if read_retries(state_dir, &session_id) >= args.max_retries {
                clear_session_paths(state_dir, &session_id);
                clear_retries(state_dir, &session_id);
                return json!({});
            }

            let mut targets = read_session_paths(state_dir, &session_id);
            if targets.is_empty() && args.fallback_git && !continuation {
                targets = git_dirty_paths(&cwd);
            }
            if targets.is_empty() {
                clear_retries(state_dir, &session_id);
                return json!({});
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
                    HookAgent::Claude | HookAgent::Codex => json!({
                        "decision": "block",
                        "reason": feedback
                    }),
                };
            }

            clear_session_paths(state_dir, &session_id);
            clear_retries(state_dir, &session_id);
            json!({})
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

fn resolve_install_agents(
    requested: &[HookInstallTarget],
    root: &Path,
    global: bool,
) -> Vec<HookAgent> {
    if requested.is_empty() {
        if !global {
            let mut detected = Vec::new();
            if root.join(".claude").exists() {
                detected.push(HookAgent::Claude);
            }
            if root.join(".codex").exists() {
                detected.push(HookAgent::Codex);
            }
            if root.join(".agents").exists() {
                detected.push(HookAgent::Antigravity);
            }
            if !detected.is_empty() {
                return detected;
            }
        }
        return vec![HookAgent::Claude, HookAgent::Codex, HookAgent::Antigravity];
    }

    let mut out = Vec::new();
    for &target in requested {
        match target {
            HookInstallTarget::All => {
                for a in [HookAgent::Claude, HookAgent::Codex, HookAgent::Antigravity] {
                    if !out.contains(&a) {
                        out.push(a);
                    }
                }
            }
            HookInstallTarget::Claude => {
                if !out.contains(&HookAgent::Claude) {
                    out.push(HookAgent::Claude);
                }
            }
            HookInstallTarget::Codex => {
                if !out.contains(&HookAgent::Codex) {
                    out.push(HookAgent::Codex);
                }
            }
            HookInstallTarget::Antigravity => {
                if !out.contains(&HookAgent::Antigravity) {
                    out.push(HookAgent::Antigravity);
                }
            }
        }
    }
    out
}

fn config_path_for(agent: HookAgent, base: &Path, global: bool, local: bool) -> PathBuf {
    match (agent, global, local) {
        (HookAgent::Claude, true, _) => base.join(".claude").join("settings.json"),
        (HookAgent::Claude, false, true) => base.join(".claude").join("settings.local.json"),
        (HookAgent::Claude, false, false) => base.join(".claude").join("settings.json"),
        (HookAgent::Codex, _, _) => base.join(".codex").join("hooks.json"),
        (HookAgent::Antigravity, true, _) => base.join(".gemini").join("config").join("hooks.json"),
        (HookAgent::Antigravity, false, _) => base.join(".agents").join("hooks.json"),
    }
}

fn build_hook_command(global: bool, mode: HookMode, fail_on: FailOn, override_cmd: Option<&str>) -> String {
    if let Some(cmd) = override_cmd {
        return cmd.to_string();
    }
    let mut cmd = if global {
        "systomic hook".to_string()
    } else {
        "npx --no-install systomic hook".to_string()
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
                    "PostToolUse": [
                        {
                            "matcher": "edit_file|write_file",
                            "hooks": [{ "type": "command", "command": command, "timeout": 15 }]
                        }
                    ],
                    "Stop": [
                        { "type": "command", "command": command, "timeout": 30 }
                    ]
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
        HookAgent::Claude | HookAgent::Codex => {
            let mut removed = false;
            if let Some(hooks_obj) = root.get_mut("hooks").and_then(Value::as_object_mut) {
                removed |= remove_event_entry(hooks_obj, "PostToolUse");
                removed |= remove_event_entry(hooks_obj, "Stop");
                if hooks_obj.is_empty() {
                    root.remove("hooks");
                }
            }
            removed
        }
        HookAgent::Antigravity => root.remove("systomic").is_some(),
    };

    if changed {
        write_json_object(path, &root)?;
    }
    Ok(changed)
}

fn agent_label(agent: HookAgent) -> &'static str {
    match agent {
        HookAgent::Claude => "Claude Code",
        HookAgent::Codex => "Codex CLI",
        HookAgent::Antigravity => "Antigravity",
    }
}

fn run_install(
    requested: &[HookInstallTarget],
    global: bool,
    local: bool,
    mode: HookMode,
    fail_on: FailOn,
    override_cmd: Option<&str>,
) -> ExitCode {
    let base = if global {
        let Some(home) = home_dir() else {
            eprintln!("could not determine home directory for --global install");
            return ExitCode::from(1);
        };
        home
    } else {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    };

    let agents = resolve_install_agents(requested, &base, global);
    let command = build_hook_command(global, mode, fail_on, override_cmd);

    for agent in agents {
        let target = config_path_for(agent, &base, global, local);
        if let Err(err) = install_for_agent(agent, &target, &command) {
            eprintln!("error installing {} hook: {err}", agent_label(agent));
            return ExitCode::from(1);
        }
        println!(
            "Installed {} hook in {}",
            agent_label(agent),
            target.display()
        );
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
        vec![HookAgent::Claude, HookAgent::Codex, HookAgent::Antigravity]
    } else {
        resolve_install_agents(requested, &base, global)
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

    #[test]
    fn claude_post_tool_use_tracks_and_stop_blocks_until_fixed() {
        let dir = setup_project();
        let state_dir = TempDir::new().unwrap();
        let bad_file = dir.path().join("Button.tsx");
        fs::write(&bad_file, r#"export const B = () => <button className="focus:ring-2" />;"#).unwrap();

        let args = default_args();

        // 1. PostToolUse records the edited file and stays silent in Stop mode.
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

        // 2. Stop lints the edited file and returns `decision: "block"`.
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

        // 3. After the agent fixes the file, the continuation Stop passes cleanly.
        fs::write(&bad_file, r#"export const B = () => <button className="focus-visible:ring-2" />;"#).unwrap();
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
    fn codex_apply_patch_tracks_paths_and_respects_max_retries() {
        let dir = setup_project();
        let state_dir = TempDir::new().unwrap();
        let bad_file = dir.path().join("src").join("App.tsx");
        fs::create_dir_all(bad_file.parent().unwrap()).unwrap();
        fs::write(&bad_file, r#"export const A = () => <button className="focus:outline-none" />;"#).unwrap();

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

        // First Stop blocks (retry 1/1).
        let stop1 = json!({
            "hook_event_name": "Stop",
            "session_id": "codex-s1",
            "turn_id": "turn-1",
            "cwd": dir.path().to_string_lossy(),
            "stop_hook_active": false
        });
        let r1 = process_hook_payload(&stop1, &args, None, state_dir.path());
        assert_eq!(r1["decision"], "block");

        // Second Stop in the same continuation hits max_retries=1 and lets Codex stop.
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
    fn antigravity_uses_camel_case_and_decision_continue() {
        let dir = setup_project();
        let state_dir = TempDir::new().unwrap();
        let bad_css = dir.path().join("styles.css");
        fs::write(&bad_css, ".btn:focus { outline: 2px solid; }\n").unwrap();

        let args = HookArgs {
            mode: HookMode::Live, // Antigravity PostToolUse must still stay silent (`{}`).
            ..default_args()
        };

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
        assert_eq!(detect_agent(&post, None), HookAgent::Antigravity);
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
    fn claude_live_mode_returns_additional_context_on_post_tool_use() {
        let dir = setup_project();
        let state_dir = TempDir::new().unwrap();
        let bad_file = dir.path().join("Live.tsx");
        fs::write(&bad_file, r#"export const L = () => <button className="focus:ring-2" />;"#).unwrap();

        let args = HookArgs {
            mode: HookMode::Live,
            ..default_args()
        };
        let post = json!({
            "hook_event_name": "PostToolUse",
            "session_id": "claude-live",
            "cwd": dir.path().to_string_lossy(),
            "tool_name": "Write",
            "tool_input": { "file_path": bad_file.to_string_lossy() }
        });
        let res = process_hook_payload(&post, &args, None, state_dir.path());
        assert_eq!(res["hookSpecificOutput"]["hookEventName"], "PostToolUse");
        assert!(
            res["hookSpecificOutput"]["additionalContext"]
                .as_str()
                .unwrap()
                .contains("prefer-focus-visible")
        );
    }

    #[test]
    fn fails_open_when_project_has_no_systomic_config() {
        let dir = TempDir::new().unwrap();
        let state_dir = TempDir::new().unwrap();
        let bad_file = dir.path().join("NoConfig.tsx");
        fs::write(&bad_file, r#"export const X = () => <button className="focus:ring-2" />;"#).unwrap();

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
    fn install_and_uninstall_preserve_existing_hooks_and_settings() {
        let dir = TempDir::new().unwrap();

        // Claude: pre-existing setting + user hook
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

        install_for_agent(HookAgent::Claude, &claude_path, "npx --no-install systomic hook")
            .unwrap();
        // Idempotent second install should not duplicate entries.
        install_for_agent(HookAgent::Claude, &claude_path, "npx --no-install systomic hook")
            .unwrap();

        let installed: Value =
            serde_json::from_str(&fs::read_to_string(&claude_path).unwrap()).unwrap();
        assert_eq!(installed["permissions"]["allow"][0], "Bash(pnpm test)");
        assert_eq!(installed["hooks"]["PostToolUse"].as_array().unwrap().len(), 2);
        assert_eq!(installed["hooks"]["Stop"].as_array().unwrap().len(), 1);

        assert!(uninstall_for_agent(HookAgent::Claude, &claude_path).unwrap());
        let after: Value =
            serde_json::from_str(&fs::read_to_string(&claude_path).unwrap()).unwrap();
        assert_eq!(after["permissions"]["allow"][0], "Bash(pnpm test)");
        assert_eq!(after["hooks"]["PostToolUse"].as_array().unwrap().len(), 1);
        assert!(after["hooks"].get("Stop").is_none());

        // Antigravity: pre-existing named hook preserved, Stop is flat array of handlers
        let agy_path = dir.path().join(".agents/hooks.json");
        fs::create_dir_all(agy_path.parent().unwrap()).unwrap();
        fs::write(
            &agy_path,
            r#"{ "my-other-hook": { "Stop": [{ "type": "command", "command": "echo ok" }] } }"#,
        )
        .unwrap();

        install_for_agent(HookAgent::Antigravity, &agy_path, "npx --no-install systomic hook")
            .unwrap();
        let agy_installed: Value =
            serde_json::from_str(&fs::read_to_string(&agy_path).unwrap()).unwrap();
        assert!(agy_installed.get("my-other-hook").is_some());
        assert_eq!(
            agy_installed["systomic"]["Stop"][0]["command"],
            "npx --no-install systomic hook"
        );
        assert_eq!(
            agy_installed["systomic"]["PostToolUse"][0]["matcher"],
            "edit_file|write_file"
        );

        assert!(uninstall_for_agent(HookAgent::Antigravity, &agy_path).unwrap());
        let agy_after: Value =
            serde_json::from_str(&fs::read_to_string(&agy_path).unwrap()).unwrap();
        assert!(agy_after.get("my-other-hook").is_some());
        assert!(agy_after.get("systomic").is_none());

        // Codex
        let codex_path = dir.path().join(".codex/hooks.json");
        install_for_agent(HookAgent::Codex, &codex_path, "systomic hook").unwrap();
        let codex_installed: Value =
            serde_json::from_str(&fs::read_to_string(&codex_path).unwrap()).unwrap();
        assert_eq!(
            codex_installed["hooks"]["PostToolUse"][0]["matcher"],
            "apply_patch|file_write"
        );
        assert!(uninstall_for_agent(HookAgent::Codex, &codex_path).unwrap());
    }
}
