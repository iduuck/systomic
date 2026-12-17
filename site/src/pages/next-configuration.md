---
layout: ../layouts/GuideLayout.astro
title: v1 Configuration (systomic.json)
lede: One declarative JSONC config for JS, TS, JSX, CSS, and SCSS — with preset inheritance, package `extends`, `...defaults` list expansion, and `overrides`.
---

> This page specifies the configuration format for the **systomic v1 Rust CLI** (`next.systomic.dev`). For the current v0.x Oxlint/Stylelint plugin configuration, see [Configuration](/configuration).

## Config file discovery

`systomic` walks up from the target directory looking for:

1. `systomic.json`
2. `systomic.jsonc`

Both filenames are parsed as **JSONC** (line comments, block comments, and trailing commas are allowed). When no config file exists, `systomic` runs with the built-in `recommended` preset and automatic `tsconfig.json` discovery.

Editor autocomplete and validation are backed by the published JSON Schema at [`https://next.systomic.dev/schema.json`](https://next.systomic.dev/schema.json) (also printable via `systomic schema`).

## Complete example

```jsonc
{
  "$schema": "https://next.systomic.dev/schema.json",
  "extends": ["recommended", "suggestions"],

  // Default CLI output reporter: "pretty" (default), "plain", "json", or "github"
  // Can be overridden per run with `--reporter <name>` (or `-r`)
  "reporter": "pretty",

  // Relative to this config file (.gitignore is respected automatically)
  "ignore": ["dist/**", "**/*.stories.tsx"],

  // Shared across every styling rule (no repeating options per rule)
  "styling": {
    "stylesheets": ["src/styles/*.css"],
    "classHelpers": ["...defaults", "sx"],
    "classAttributes": ["...defaults", "contentClassName"],
    "styleAttributes": ["...defaults"]
  },

  "resolve": {
    // tsconfig.json `paths` are discovered automatically by oxc_resolver
    "packages": ["@acme/*"]
  },

  "overlays": {
    "include": ["Lightbox"],
    "exclude": ["Tooltip.Content"]
  },

  // Oxlint/ESLint tuple syntax without the `systomic/` prefix
  "rules": {
    "prefer-focus-visible": "error",
    "require-tabular-nums": "error",
    "prefer-temporal": "off",
    "max-animation-duration": ["warn", { "limits": { "dropdown": 200 } }],
    "interactive-cursor": ["warn", { "cursor": "pointer" }],
    "no-hardcoded-values": ["warn", { "ignoreElements": ["svg"] }]
  },

  "overrides": [
    {
      "files": ["packages/ui/**", "src/design-system/**"],
      "rules": {
        "no-hardcoded-values": "off",
        "prefer-component": "off"
      }
    },
    {
      "files": ["**/*.css", "**/*.scss"],
      "rules": {
        "max-animation-duration": ["warn", { "limits": { "default": 250 } }]
      }
    }
  ]
}
```

## Extending configs (`extends`)

`extends` accepts a single string or an array, applied left-to-right before the current file's own fields:

1. **Built-in presets:** `"recommended"` and `"suggestions"` (also accepted as `"systomic/recommended"` and `"systomic/suggestions"`).
2. **Local files:** relative or absolute paths (`"./base.systomic.json"`, `"../../systomic.jsonc"`), resolved relative to the extending config file.
3. **Installed npm packages (e.g. a separate design-system repository):**
   - Subpath export: `"@acme/design-system/systomic.json"` or `"@acme/design-system/systomic"` (resolved via `oxc_resolver` using `exports` conditions `["systomic", "import", "default", "require"]`).
   - Package root shorthand: `"@acme/design-system"` — checks the `"systomic"` field in that package's `package.json`, then falls back to `systomic.json` / `systomic.jsonc` at the package root.

### Publishing a shared config from a design-system package

In your design-system package's `package.json`:

```json
{
  "name": "@acme/design-system",
  "systomic": "./configs/systomic.json",
  "exports": {
    ".": "./dist/index.js",
    "./systomic": "./configs/systomic.json",
    "./systomic.json": "./configs/systomic.json"
  }
}
```

In every consuming application:

```jsonc
// systomic.json
{
  "$schema": "https://next.systomic.dev/schema.json",
  "extends": ["@acme/design-system"],
  "rules": {
    "prefer-temporal": "off"
  }
}
```

Circular `extends` chains are detected and reported with the full cycle path.

## Expanding defaults (`...defaults`)

List fields under `styling` (`classAttributes`, `classHelpers`, `styleAttributes`) and `resolve.conditions` support the `"...defaults"` sentinel:

- `["...defaults", "sx"]` keeps all built-in defaults and appends `"sx"`.
- `["sx"]` replaces the defaults with only `"sx"`.

Built-in defaults:

| Field | Built-in defaults |
| --- | --- |
| `styling.classAttributes` | `["className", "class"]` |
| `styling.classHelpers` | `["cn", "clsx", "cx", "classnames", "twMerge", "twJoin", "cva", "tv"]` |
| `styling.styleAttributes` | `["style", "xstyle"]` |
| `resolve.conditions` | `["source", "types", "import", "module", "default", "require"]` |

## Rules and overrides

Each rule entry in `rules` or `overrides[*].rules` is either:

- A severity string: `"off"`, `"warn"`, or `"error"`.
- A two-item tuple: `["warn", { ...options }]`.

Glob patterns in `ignore` and `overrides[*].files` are always matched relative to the config file directory (never relative to a nested `package.json`).

## Inline suppressions

Suppress a finding on the next line or same line in JS, TS, JSX, CSS, or SCSS:

```tsx
// systomic-disable-next-line prefer-focus-visible
<button className="focus:ring-2">Legacy</button>

{/* systomic-disable-next-line prefer-focus-visible -- intentional */}
<button className="focus:ring-2">Legacy</button>
```

```css
/* systomic-disable-next-line prefer-focus-visible */
.legacy:focus {
  outline: 2px solid blue;
}
```

## Migrating from v0.x (Oxlint / Stylelint)

Run `systomic migrate` in your project root to convert an existing `.oxlintrc.json(c)` (and optional Stylelint JSON config) into `systomic.json`:

```sh
# Preview the generated systomic.json without writing files
systomic migrate --dry-run

# Write systomic.json, strip systomic entries from .oxlintrc.json, and rewrite disable comments
systomic migrate --clean-oxlint --comments
```

What `systomic migrate` handles automatically:

- Maps all legacy `systomic/*` rule names (e.g. `systomic/focus-visible` → `prefer-focus-visible`, `systomic/hit-slop` → `min-hit-area`, `systomic/enforce-skeleton` → `require-skeleton`) and preserves severities, options, and `overrides`.
- Converts `settings.systomic` (`stylesheets`, `attributes`, `callees`, `styleAttributes`, `resolve`, `overlays`, `ignoreOverlays`) to the top-level `styling`, `resolve`, and `overlays` sections.
- With `--clean-oxlint`: removes `systomic` from `jsPlugins`, `extends`, `settings`, `rules`, and `overrides` in `.oxlintrc.json` while keeping all non-systomic Oxlint rules untouched.
- With `--comments`: rewrites inline `oxlint-disable-next-line systomic/<old>` and `stylelint-disable-next-line systomic/<old>` directives across your codebase to `systomic-disable-next-line <v1-name>`.
