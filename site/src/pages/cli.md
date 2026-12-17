---
layout: ../layouts/GuideLayout.astro
title: CLI reference
lede: Commands, flags, output formats, and exit codes for the standalone `systomic` binary.
---

Install `systomic@next` as a dev dependency (or globally) and invoke it directly as `systomic` or via `pnpm exec systomic` / `npx systomic`.

## `systomic check [paths...]`

Lint files and directories against your `systomic.json` configuration. `check` is the default subcommand, so `systomic src/` and `systomic check src/` behave identically.

```sh
systomic check
systomic check src/components src/styles/app.css
systomic check --fix
systomic check --reporter plain
systomic check --reporter json
systomic check --reporter github
systomic check --config ./configs/systomic.json
```

### Flags

| Flag | Default | Description |
| --- | --- | --- |
| `--fix` | `false` | Apply safe autofixes in place and report any remaining diagnostics. |
| `-c, --config <path>` | auto-discovered | Explicit path to a `systomic.json` or `systomic.jsonc` file. |
| `-r, --reporter <name>` | `pretty` (or `reporter` in `systomic.json`) | Output reporter: `pretty`, `plain`, `json`, or `github` (GitHub Actions annotations). Alias: `-f, --format`. |

### Exit codes

| Code | Meaning |
| --- | --- |
| `0` | Clean run, or warnings only. |
| `1` | One or more `error` diagnostics were reported. |
| `2` | Configuration or CLI error (invalid `systomic.json`, missing config path, invalid flags). |

## `systomic init`

Create a starter `systomic.json` in the current directory.

```sh
systomic init
systomic init --force
```

Pass `--force` to overwrite an existing `systomic.json`.

## `systomic migrate`

Convert an existing v0.x Oxlint / Stylelint systomic setup into `systomic.json`, map renamed rules automatically, and optionally clean up old configs and inline disable comments.

```sh
systomic migrate --dry-run
systomic migrate
systomic migrate --clean-oxlint --comments
```

| Flag | Description |
| --- | --- |
| `--from <path>` | Path to `.oxlintrc.json` or `.oxlintrc.jsonc` (auto-detected if omitted). |
| `--stylelint <path>` | Path to a Stylelint config (auto-detected if omitted). |
| `-o, --output <path>` | Output config path (default `systomic.json`). |
| `--dry-run` | Print the generated config and planned edits without writing files. |
| `--force` | Overwrite an existing `systomic.json`. |
| `--clean-oxlint` | Remove systomic plugin entries, rules, and settings from `.oxlintrc.json`. |
| `--comments` | Rewrite inline `oxlint-disable` / `stylelint-disable` comments for `systomic/*` rules to `systomic-disable*`. |

See [Migrating from v0.x](/migration) for the full upgrade guide and rename table.

## `systomic hook`

Install, uninstall, or run agent lifecycle hooks so coding agents check modified files automatically before finishing a turn.

```sh
systomic hook install
systomic hook install claude cursor
systomic hook install --global
systomic hook uninstall
```

See [Agent hooks](/hooks) for supported agents, flags, and how turn-scoped checking works.

## `systomic rules`

List all rules, their preset, default severity, CSS support, autofix availability, and legacy v0.x names.

```sh
systomic rules
systomic rules --json
```

## `systomic schema`

Print the JSON Schema for `systomic.json` / `systomic.jsonc` to stdout.

```sh
systomic schema > systomic.schema.json
```
