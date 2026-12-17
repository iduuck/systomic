---
layout: ../layouts/GuideLayout.astro
title: Configuration
lede: Configure systomic in `systomic.json` or `systomic.jsonc`. Shared styling, resolver, and overlay settings live at the top level and apply to every rule.
---

## Config discovery

systomic searches upward from the linted path for `systomic.json` or `systomic.jsonc`. If both exist in the same directory, `systomic.json` takes precedence. Pass `--config <path>` to load a specific file explicitly.

If no config file is found, systomic runs with the `recommended` preset and built-in defaults.

## Full example

```jsonc
// systomic.json
{
  "$schema": "https://next.systomic.dev/schema.json",
  "extends": ["recommended", "suggestions"],
  "reporter": "pretty",
  "ignore": ["dist/**", "src/generated/**"],
  "styling": {
    "classHelpers": ["...defaults", "sx"],
    "classAttributes": ["...defaults", "contentClassName"],
    "styleAttributes": ["...defaults"],
    "stylesheets": ["src/styles/*.css"]
  },
  "resolve": {
    "tsconfig": "./tsconfig.json",
    "alias": { "@/": "src/" },
    "packages": ["@acme/*"]
  },
  "overlays": {
    "include": ["Lightbox"],
    "exclude": ["Tooltip.Content"]
  },
  "rules": {
    "max-animation-duration": ["warn", { "limits": { "dropdown": 200 } }],
    "no-hardcoded-values": ["warn", { "ignore": ["src/design-system/**"], "ignoreElements": ["svg"] }],
    "prefer-temporal": "off"
  },
  "overrides": [
    {
      "files": ["packages/ui/**"],
      "rules": {
        "prefer-component": "off",
        "no-hardcoded-values": "off"
      }
    }
  ]
}
```

## Extending presets and shared configs

`extends` accepts a single string or an array, applied in order. Later entries override earlier ones.

- **Built-in presets:** `"recommended"`, `"suggestions"`.
- **Local files:** relative paths like `"./configs/base.systomic.json"`.
- **Design-system npm packages:** package specifiers like `"@acme/design-system"` or `"@acme/design-system/systomic.json"`.

When extending a package name directly, systomic checks the package's `package.json` for a `"systomic"` field or an `"./systomic.json"` export, falling back to `systomic.json` at the package root.

## Shared styling settings

Unlike per-rule options, `styling` applies to every rule that reads class strings, inline styles, StyleX objects, or stylesheets:

| Field | Default | Purpose |
| --- | --- | --- |
| `classAttributes` | `["className", "class"]` | JSX attributes treated as class strings. |
| `classHelpers` | `["cn", "clsx", "cx", "classnames", "twMerge", "twJoin", "cva", "tv"]` | Helper functions whose arguments are class strings. |
| `styleAttributes` | `["style", "xstyle"]` | JSX attributes treated as style objects. |
| `stylesheets` | `[]` | Global stylesheet globs (relative to `systomic.json`) whose classes are available everywhere. |

Include `"...defaults"` in any `styling` array to extend the built-in defaults instead of replacing them:

```jsonc
"styling": {
  "classHelpers": ["...defaults", "sx"]
}
```

Without `"...defaults"`, a custom list replaces the built-in list completely. See [Styling](/styling) for how classes, StyleX, CSS modules, and `.css` / `.scss` files are traced.

## Module resolution (`resolve`)

systomic uses `oxc_resolver` to follow component imports and read `@systomic-*` annotations across files and packages.

| Field | Purpose |
| --- | --- |
| `tsconfig` | Path to `tsconfig.json` relative to `systomic.json`. Auto-detected when omitted, so TypeScript `paths` work out of the box. |
| `alias` | Fallback import alias prefixes when not covered by `tsconfig.json` (for example `{ "@/": "src/" }`). |
| `packages` | Package name globs followed into `node_modules` for annotations (for example `["@acme/*"]`). Restricting this avoids parsing unrelated libraries like large icon sets. |
| `conditions` | `package.json` `exports` conditions tried in order. Default: `["source", "types", "import", "module", "default", "require"]`. |

## Shared overlays (`overlays`)

Controls which component names count as overlays in [`no-conditional-overlay`](/rules/no-conditional-overlay) and [`no-conditional-exit-content`](/rules/no-conditional-exit-content):

| Field | Purpose |
| --- | --- |
| `include` | Component names that always count as overlays. |
| `exclude` | Component names that never count as overlays. |

## Rules and severity

Rule names are bare v1 IDs without any plugin prefix (for example `prefer-focus-visible`, not `systomic/focus-visible`).

Each entry under `rules` accepts:

- A severity string: `"off"`, `"warn"`, or `"error"` (numeric `0`, `1`, `2` are also accepted).
- A tuple with rule-specific options: `["warn", { "limits": { "dropdown": 200 } }]`.

Every [rule reference](/rules) documents its default severity and accepted options.

## Ignoring files and overrides

Top-level `ignore` globs and per-rule `ignore` globs are always matched relative to the directory containing `systomic.json`. Files matched by `.gitignore` are skipped automatically.

In a monorepo, use `overrides` to disable or tune rules for specific packages or folders:

```jsonc
{
  "extends": ["recommended"],
  "overrides": [
    {
      "files": ["packages/ui/**"],
      "rules": {
        "prefer-component": "off",
        "no-hardcoded-values": ["warn", { "ignore": ["packages/ui/src/tokens/**"] }]
      }
    }
  ]
}
```

## Inline suppressions

Suppress a single diagnostic or a block in JS, TS, JSX, CSS, or SCSS:

```tsx
// systomic-disable-next-line prefer-focus-visible
<button className="focus:ring-2" />

/* systomic-disable no-hardcoded-values */
<div className="p-[13px]" />
/* systomic-enable no-hardcoded-values */
```

You can also disable a rule for the entire file with `/* systomic-disable rule-name */` at the top, or suppress a specific rule inline with `// systomic-disable-line rule-name`.

## JSON Schema

Point `$schema` at `https://next.systomic.dev/schema.json` (or `./node_modules/systomic/schema.json` offline) for editor validation and autocomplete. You can also print the schema directly with `systomic schema`.
