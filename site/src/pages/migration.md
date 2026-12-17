---
layout: ../layouts/GuideLayout.astro
title: Migrating from v0.x
lede: Move from the v0.x Oxlint and Stylelint plugins to the standalone Rust CLI (`systomic@next`) and `systomic.json`.
---

systomic v1 replaces the JavaScript Oxlint plugin and the separate Stylelint companion with a single Rust binary backed by Oxc and Raffia. One command checks JS, TS, JSX, CSS, SCSS, Astro, Vue, and Svelte files in parallel.

## Automatic migration

Install `systomic@next`, preview what changes, and run `systomic migrate`:

```sh
pnpm add -D systomic@next
pnpm exec systomic migrate --dry-run
pnpm exec systomic migrate --clean-oxlint --comments
```

What `systomic migrate` does:

1. Reads your `.oxlintrc.json` / `.oxlintrc.jsonc` and optional Stylelint config.
2. Generates `systomic.json` with `"$schema": "https://next.systomic.dev/schema.json"`.
3. Moves `settings.systomic` into top-level `resolve`, `styling`, and `overlays` blocks.
4. Drops the `systomic/` prefix and renames the 14 updated v1 rule names automatically.
5. With `--clean-oxlint`, removes systomic presets, plugin entries, rules, and settings from `.oxlintrc.json` (keeping all your other Oxlint rules untouched).
6. With `--comments`, rewrites inline `oxlint-disable-next-line systomic/...` and `stylelint-disable-next-line systomic/...` comments to `systomic-disable-next-line <v1-name>`.

After migrating, you can remove `stylelint` if you only installed it for systomic, and replace `pnpm stylelint` / systomic lint steps in `package.json` and CI with `systomic check`.

## What changed in v1

- **Single binary and config:** `systomic.json` replaces both `.oxlintrc.json` systomic entries and `stylelint.config.mjs`.
- **Shared styling settings:** `styling.classHelpers`, `styling.classAttributes`, and `styling.styleAttributes` are configured once at the top level (using `"...defaults"` to extend defaults) instead of repeating `callees` / `attributes` on every rule.
- **No `systomic/` rule prefix:** rules are configured by their bare name, for example `"prefer-focus-visible": "error"`.
- **Consistent `ignore` base:** per-rule `ignore` globs are relative to `systomic.json`, not the nearest `package.json`.
- **Built-in CSS, SCSS, Astro, Vue, and Svelte:** all 15 CSS-capable rules run on stylesheets and embedded `<style>` blocks automatically.

## Renamed rules

14 rules were renamed in v1 so rule prefixes follow one consistent convention (`no-*`, `prefer-*`, `require-*`, `max-*`, `min-*`):

| v0.x name | v1 name |
| --- | --- |
| `systomic/focus-visible` | [`prefer-focus-visible`](/rules/prefer-focus-visible) |
| `systomic/animated-icon-swap` | [`require-animated-icon-swap`](/rules/require-animated-icon-swap) |
| `systomic/animated-text-swap` | [`require-animated-text-swap`](/rules/require-animated-text-swap) |
| `systomic/concentric-radius` | [`require-concentric-radius`](/rules/require-concentric-radius) |
| `systomic/dropdown-scroll-padding` | [`require-dropdown-scroll-padding`](/rules/require-dropdown-scroll-padding) |
| `systomic/interactive-select-none` | [`require-interactive-select-none`](/rules/require-interactive-select-none) |
| `systomic/origin-aware-scale` | [`require-origin-aware-scale`](/rules/require-origin-aware-scale) |
| `systomic/required-parent` | [`require-parent`](/rules/require-parent) |
| `systomic/required-parts` | [`require-parts`](/rules/require-parts) |
| `systomic/enforce-skeleton` | [`require-skeleton`](/rules/require-skeleton) |
| `systomic/tabular-nums` | [`require-tabular-nums`](/rules/require-tabular-nums) |
| `systomic/animation-duration` | [`max-animation-duration`](/rules/max-animation-duration) |
| `systomic/hit-slop` | [`min-hit-area`](/rules/min-hit-area) |
| `systomic/input-font-size` | [`min-input-font-size`](/rules/min-input-font-size) |

The remaining 15 rules kept their exact names (without the `systomic/` prefix). `systomic.json` also accepts legacy names temporarily with a deprecation warning pointing to the v1 name.
