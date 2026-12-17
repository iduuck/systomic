---
layout: ../layouts/GuideLayout.astro
title: Agent hooks
lede: Wire systomic into coding agents so modified UI files are checked automatically before the agent finishes a turn.
---

Coding agents write UI code fast, and design-system drift happens one component at a time. `systomic hook` integrates directly with agent lifecycle hooks so violations are caught and fixed before the agent hands control back to you.

## Supported agents

| Agent | CLI target | Project config | Global config (`--global`) |
| --- | --- | --- | --- |
| Claude Code | `claude` | `.claude/settings.json` (or `.claude/settings.local.json` with `--local`) | `~/.claude/settings.json` |
| Cursor / Grok Build | `cursor` | `.cursor/hooks.json` | `~/.cursor/hooks.json` |
| Codex CLI | `codex` | `.codex/hooks.json` | `~/.codex/hooks.json` |
| Antigravity | `antigravity` | `.antigravity/hooks.json` | `~/.antigravity/hooks.json` |
| Grok Build CLI | `grok` | `.grok/settings.json` | `~/.grok/settings.json` |
| Gemini CLI | `gemini` | `.gemini/settings.json` | `~/.gemini/settings.json` |

## Install hooks

Run the interactive picker in any terminal:

```sh
pnpm exec systomic hook install
```

Or pass explicit agent names (or `all`):

```sh
pnpm exec systomic hook install claude cursor
pnpm exec systomic hook install all
```

The installer detects whether `systomic` is installed locally in `node_modules/.bin/systomic` or globally in `PATH`, and writes the matching command into each agent's config file while preserving existing hooks.

### Install flags

| Flag | Default | Description |
| --- | --- | --- |
| `--global` | `false` | Write to user-global agent configs instead of the current project. |
| `--local` | `false` | For Claude Code, write to `.claude/settings.local.json` instead of `.claude/settings.json`. |
| `--mode <stop\|live>` | `stop` | Choose between checking once at the end of a turn (`stop`) or also reporting immediately after each file edit (`live`). |
| `--fail-on <error\|warn>` | `error` | Minimum diagnostic severity that asks the agent to continue and fix issues. |
| `--command <cmd>` | auto-detected | Override the command string written into the hook config. |

### Uninstall hooks

Remove systomic entries without touching any other hooks:

```sh
pnpm exec systomic hook uninstall
pnpm exec systomic hook uninstall claude --local
pnpm exec systomic hook uninstall --global
```

## How it works

In the default `stop` mode, systomic avoids slowing down individual tool calls:

1. **Turn start:** when you submit a prompt, systomic snapshots the repository's current dirty git state (modified and untracked file timestamps).
2. **During the turn:** file edits are tracked silently, including files modified by shell commands or code generators, with zero shell overhead per edit.
3. **Turn end (`Stop`):** systomic computes which UI files changed during this turn (ignoring pre-existing dirty files from before your prompt), lints only those files, and prints concise diagnostics if any error meets `--fail-on`.
4. **Loop guard:** by default, systomic allows at most 2 consecutive `Stop` continuations per turn (`--max-retries 2`) so an agent never gets stuck in an infinite retry loop.

If you prefer immediate feedback after every single file write, install with `--mode live` (supported by Claude Code, Codex, Grok CLI, and Gemini CLI).

## Hook handler flags

When an agent invokes `systomic hook` directly, it reads the agent's JSON payload from stdin and auto-detects the protocol. You can customize the installed command with:

| Flag | Default | Description |
| --- | --- | --- |
| `--agent <name>` | auto-detected | Force a specific agent protocol (`claude`, `cursor`, `codex`, `antigravity`, `grok`, `gemini`). |
| `--mode <stop\|live>` | `stop` | Check only on turn end (`stop`) or also on every file edit (`live`). |
| `--fail-on <error\|warn>` | `error` | Minimum severity that blocks stop and asks the agent to fix findings. |
| `--max-retries <n>` | `2` | Maximum consecutive `Stop` continuations per turn. |
| `--fallback-git` | `false` | Fall back to `git status` on `Stop` if no turn-start baseline or tool edits were recorded. |
