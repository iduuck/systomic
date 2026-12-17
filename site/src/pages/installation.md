---
layout: ../layouts/GuideLayout.astro
title: Installation
lede: systomic is a standalone Rust CLI that checks JS, TS, JSX, CSS, SCSS, Astro, Vue, and Svelte in one pass. Install the binary, create `systomic.json`, and run `systomic check`.
---

## Install

```sh
pnpm add -D systomic@next
```

<!-- agent-prompt -->

The package installs the native prebuilt binary for your platform (macOS arm64/x64, Linux x64/arm64 gnu and musl, Windows x64/arm64). No separate linter plugin or CSS runner is required.

## Initialize config

Create a starter `systomic.json` in your project root:

```sh
pnpm exec systomic init
```

This generates a minimal config that enables the `recommended` preset and links the JSON Schema for editor autocomplete:

```jsonc
// systomic.json
{
  "$schema": "https://next.systomic.dev/schema.json",
  "extends": ["recommended"],
  "rules": {}
}
```

- **`recommended`**: design-system contract rules, `error` or `warn`.
- **`suggestions`**: optional good-practice checks. Always `warn`, so they never fail CI.

To enable both presets:

```jsonc
{
  "$schema": "https://next.systomic.dev/schema.json",
  "extends": ["recommended", "suggestions"]
}
```

## Run it

```sh
pnpm exec systomic check
```

Pass specific files or directories to scope a run:

```sh
pnpm exec systomic check src/components src/styles/app.css
```

Apply safe autofixes with `--fix`:

```sh
pnpm exec systomic check --fix
```

## Wire coding agents

Install agent hooks so Claude Code, Cursor / Grok Build, Codex, Antigravity, Grok CLI, or Gemini CLI automatically check modified files before finishing a turn:

```sh
pnpm exec systomic hook install
```

See [Agent hooks](/hooks) for details.

## Upgrading from v0.x?

If your repository already uses the v0.x Oxlint or Stylelint plugins, run `systomic migrate` to convert your config and inline comments automatically. See [Migrating from v0.x](/migration).

Next: configure aliases, packages, stylesheets, and rule options in [Configuration](/configuration).
