---
layout: ../layouts/GuideLayout.astro
title: systomic v1 (Rust rewrite)
lede: Standalone Rust CLI powered by `oxc_parser`, `oxc_resolver`, and `raffia` — one config and one fast pass for JS, TS, JSX, CSS, SCSS, and embedded `<style>` blocks.
---

> **Branch `next` (`next.systomic.dev`)** tracks the standalone Rust rewrite of `systomic`. The current v0.x Oxlint + Stylelint JS plugins on `main` (`systomic.dev`) remain untouched, including all existing rule names.

## Why a standalone Rust engine

The v0.x JS plugin runs inside Oxlint (plus Stylelint for `.css` / `.scss`). Moving one layer up into a standalone Rust binary solves the structural limits we hit as the rule set grew:

- **One tool, one config:** JS/TS/JSX/TSX (`oxc_parser` + `oxc_semantic`), module & `tsconfig.json` resolution (`oxc_resolver`), and CSS/SCSS/embedded `<style>` (`raffia`) all run in a single parallel pass (`rayon`). No Stylelint companion required.
- **Linter-agnostic:** Works cleanly alongside ESLint, Biome, or Oxlint without forcing teams to switch JS linters.
- **Native cross-file architecture:** Shared project index without per-worker cache duplication, TTL workarounds, or double parsing.
- **Composable configs:** Extend built-in presets, local files, or **published design-system npm packages** (`"extends": ["@acme/design-system"]`). See [v1 Configuration](/next-configuration).

## Workspace architecture

The Rust workspace lives under `crates/`:

| Crate | Path | Responsibility |
| --- | --- | --- |
| `systomic-config` | `crates/config` | JSONC config loader (`systomic.json` / `systomic.jsonc`), `extends` resolution (presets, relative paths, npm packages via `oxc_resolver`), `...defaults` expansion, `overrides`, rule registry, and JSON Schema generator. |
| `systomic-project` | `crates/project` | `.gitignore`-aware file discovery (`ignore`), `oxc_parser`, `oxc_resolver` with automatic `tsconfig.json` discovery, `raffia` CSS/SCSS parsing, and `<style>` extraction for `.astro` / `.vue` / `.svelte`. |
| `systomic-rules` | `crates/rules` | Rule execution engine, Tailwind class parser, inline suppression directives (`systomic-disable-next-line`), multi-pass conflict-free autofixer, and parallel project runner. |
| `systomic-cli` | `crates/cli` | `systomic` CLI (`check`, `--fix`, `--format pretty\|json\|github`, `rules`, `schema`, `init`, `migrate`, `hook`). |

## Consistent v1 rule naming

Only the standalone v1 Rust CLI adopts the unified naming convention. The v0.x Oxlint/Stylelint plugin in `src/` keeps its original rule names unchanged.

- **`no-*`** — forbids a pattern without a 1:1 replacement.
- **`prefer-*`** — concrete replacement (X instead of Y).
- **`require-*`** — something is missing and must be added.
- **`max-*` / `min-*`** — numeric upper or lower boundary.
- **No verb prefix** — team convention, two-sided range, or component contract (`interactive-cursor`, `letter-spacing`, `component-icons`, `component-overrides`).

## Migration status (29 rules)

Every implemented rule is verified directly against the existing `examples/src/rules/*` parity suite (`cargo test --workspace`).

| v1 Rule | v0.x JS Plugin Name | Wave | JS/TS | CSS | Fix | Status |
| --- | --- | :---: | :---: | :---: | :---: | --- |
| `prefer-focus-visible` | `focus-visible` | 0 | ✓ | ✓ | ✓ | **Implemented** |
| `no-hardcoded-values` | `no-hardcoded-values` | 1 | ✓ | | ✓ | **Implemented** |
| `prefer-dvh` | `prefer-dvh` | 1 | ✓ | ✓ | | **Implemented** |
| `prefer-semantic-colors` | `prefer-semantic-colors` | 1 | ✓ | ✓ | | **Implemented** |
| `prefer-temporal` | `prefer-temporal` | 1 | ✓ | | ✓ | **Implemented** |
| `prefer-temporal-over-libraries` | `prefer-temporal-over-libraries` | 1 | ✓ | | | **Implemented** |
| `require-animated-icon-swap` | `animated-icon-swap` | 1 | ✓ | | | **Implemented** |
| `require-animated-text-swap` | `animated-text-swap` | 1 | ✓ | | | **Implemented** |
| `require-interactive-select-none` | `interactive-select-none` | 1 | ✓ | ✓ | ✓ | **Implemented** |
| `max-blur` | `max-blur` | 1 | ✓ | ✓ | ✓ | **Implemented** |
| `interactive-cursor` | `interactive-cursor` | 1 | ✓ | ✓ | ✓ | **Implemented** |
| `letter-spacing` | `letter-spacing` | 1 | ✓ | ✓ | ✓ | **Implemented** |
| `no-native-scrollbar` | `no-native-scrollbar` | 2 | ✓ | ✓ | ✓ | **Implemented** |
| `prefer-transition` | `prefer-transition` | 2 | ✓ | ✓ | | **Implemented** |
| `require-concentric-radius` | `concentric-radius` | 2 | ✓ | ✓ | | **Implemented** |
| `require-dropdown-scroll-padding` | `dropdown-scroll-padding` | 2 | ✓ | ✓ | ✓ | **Implemented** |
| `require-origin-aware-scale` | `origin-aware-scale` | 2 | ✓ | ✓ | | **Implemented** |
| `max-animation-duration` | `animation-duration` | 2 | ✓ | ✓ | | **Implemented** |
| `min-hit-area` | `hit-slop` | 2 | ✓ | ✓ | | **Implemented** |
| `min-input-font-size` | `input-font-size` | 2 | ✓ | ✓ | | **Implemented** |
| `no-conditional-overlay` | `no-conditional-overlay` | 3 | ✓ | | | **Implemented** |
| `no-conditional-exit-content` | `no-conditional-exit-content` | 3 | ✓ | | | **Implemented** |
| `prefer-component` | `prefer-component` | 3 | ✓ | | | **Implemented** |
| `require-parent` | `required-parent` | 3 | ✓ | | | **Implemented** |
| `require-parts` | `required-parts` | 3 | ✓ | | | **Implemented** |
| `require-skeleton` | `enforce-skeleton` | 3 | ✓ | | | **Implemented** |
| `require-tabular-nums` | `tabular-nums` | 3 | ✓ | | ✓ | **Implemented** |
| `component-icons` | `component-icons` | 3 | ✓ | | | **Implemented** |
| `component-overrides` | `component-overrides` | 3 | ✓ | | | **Implemented** |

## Agent hooks (Claude Code, Codex CLI, Antigravity)

Instead of competing with TypeScript LSPs over `.ts`/`.tsx` extensions, `systomic hook` integrates directly with coding-agent lifecycle hooks (`PostToolUse` + `Stop`). `PostToolUse` silently tracks the files edited in the session, and `Stop` checks only those files before the agent finishes — blocking/continuing on errors with a loop guard (`--max-retries 2`) and failing open in repos without `systomic.json`.

```sh
# Install into the current project (.claude/settings.json, .codex/hooks.json, .agents/hooks.json)
npx systomic hook install

# Or install once globally for your machine (auto-skips repos without systomic.json)
systomic hook install --global

# Clean removal (preserves all other user hooks and settings)
npx systomic hook uninstall
```

## Installing & migrating from v0.x

Once the `next` alpha is published, install the standalone binary via npm (prebuilt binaries for macOS `arm64`/`x64`, Linux glibc & musl `x64`/`arm64`, and Windows `x64`/`arm64` via `optionalDependencies`):

```sh
pnpm add -D systomic@next
npx systomic migrate --dry-run
npx systomic check
```

To build, pack, and smoke-test the npm wrapper locally from source:

```sh
cargo test --workspace
cargo build --release --bin systomic
pnpm build:next
pnpm smoke:next
```

Next: read the [v1 Configuration reference](/next-configuration).
