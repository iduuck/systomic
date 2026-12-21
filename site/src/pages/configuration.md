---
layout: ../layouts/GuideLayout.astro
title: Configuration
lede: A few settings shared by every rule live under `settings.systomic`. Everything else, including class attributes and helpers, is a rule option and goes next to each rule.
---

## Shared settings

```jsonc
// .oxlintrc.json
{
  "extends": ["./node_modules/systomic/configs/recommended.json"],
  "settings": {
    "systomic": {
      // Import alias prefix and the folder it maps to, relative to the nearest package.json. This is the default.
      "alias": { "@/": "src/" },
      // Only follow these packages for annotations (globs). Default: every installed package.
      "packages": ["@acme/*"],
      // Global stylesheets whose classes are used by name (globs, relative to the package root).
      "stylesheets": ["src/styles/*.css"],
      // Components that always or never count as overlays, for every overlay rule.
      "overlays": ["Lightbox"],
      "ignoreOverlays": ["Tooltip.Content"]
    }
  }
}
```

| Setting | Used for |
| --- | --- |
| `alias` | Resolving `@/components/button` to a file, to read its annotations and class strings. |
| `packages` | Which packages are followed into `node_modules`. Recommended: otherwise every capitalised import from a large library (icon sets) has its declaration file parsed once per run. |
| `conditions` | `exports` conditions, in order. Default `source`, `types`, `import`, `module`, `default`, `require`. |
| `stylesheets` | Global stylesheets. CSS modules and imported stylesheets are found automatically. |
| `overlays`, `ignoreOverlays` | Names that always or never count as overlays in `no-conditional-overlay` and `no-conditional-exit-content`. The rules' own `overlays` option adds to the setting. |

## Rule options

Every rule page lists its options at the end. Pass them as the second item:

```jsonc
"rules": {
  "systomic/animation-duration": ["warn", { "limits": { "dropdown": 200 } }],
  "systomic/no-hardcoded-values": ["warn", { "ignore": ["src/design-system/**"], "ignoreElements": ["svg"] }], // `ignore` is relative to the nearest package.json
  "systomic/required-parts": ["error", {
    "parts": { "Dialog": [["DialogContent", "DialogPopup"], "DialogTitle"] }
  }]
}
```

## Class and style options

`attributes` (class attributes, default `["className", "class"]`), `callees` (class helpers, default `cn`, `clsx`, `cx`, `classnames`, `twMerge`, `twJoin`, `cva`, `tv`) and `styleAttributes` (default `["style", "xstyle"]`) are **rule options, not settings**. `settings.systomic` doesn't read them, so set them on every rule that should use them:

```jsonc
"rules": {
  // Each list replaces the default, so repeat the defaults you still want next to your own helper (`sx`).
  "systomic/focus-visible": ["error", {
    "callees": ["cn", "clsx", "cx", "classnames", "twMerge", "twJoin", "cva", "tv", "sx"]
  }],
  "systomic/no-hardcoded-values": ["warn", {
    "attributes": ["className", "class", "contentClassName"],
    "callees": ["cn", "clsx", "cx", "classnames", "twMerge", "twJoin", "cva", "tv", "sx"]
  }]
}
```

A list replaces the default, it doesn't extend it: `"callees": ["sx"]` alone stops reading `cn(…)`. Each rule validates its options, so a rule that doesn't accept one fails the Oxlint run with a config error:

| Option | Accepted by |
| --- | --- |
| `attributes`, `callees`, `styleAttributes` | `animation-duration`, `component-overrides`, `concentric-radius`, `dropdown-scroll-padding`, `hit-slop`, `input-font-size`, `interactive-cursor`, `interactive-select-none`, `no-hardcoded-values`, `no-native-scrollbar`, `origin-aware-scale`, `prefer-semantic-colors`, `tabular-nums`, `prefer-dvh` |
| `attributes`, `callees` only | `focus-visible`, `letter-spacing`, `max-blur` (these don't read style props by name) |
| none | `animated-icon-swap`, `animated-text-swap`, `component-icons`, `component-limit`, `enforce-skeleton`, `no-conditional-exit-content`, `no-conditional-overlay`, `prefer-component`, `prefer-temporal`, `prefer-temporal-over-libraries`, `required-parent`, `required-parts` (they don't read class strings) |

See [Styling](/styling) for how classes and styles are read.

## Ignoring files

Rules with an `ignore` option (`animation-duration`, `concentric-radius`, `enforce-skeleton`, `hit-slop`, `interactive-cursor`, `interactive-select-none`, `letter-spacing`, `no-hardcoded-values`, `prefer-component`, `prefer-semantic-colors`, `prefer-temporal`, `prefer-temporal-over-libraries`, `max-blur`) skip files matching its globs. The globs are matched against the file's path **relative to the nearest `package.json` above the file**, not relative to `.oxlintrc.json` or the working directory.

In a monorepo with one `.oxlintrc.json` at the root, that means a glob matches in every package:

```text
package.json
.oxlintrc.json
packages/
  ui/package.json      ← packages/ui/src/tokens.ts is "src/tokens.ts"
  app/package.json     ← packages/app/src/page.tsx is "src/page.tsx"
```

```jsonc
// Skips packages/ui/src/** AND packages/app/src/**: probably not what you want.
"systomic/no-hardcoded-values": ["warn", { "ignore": ["src/**"] }]
```

A glob can't name the package (`packages/ui/**` never matches, the path it sees starts at the package root). To target one package, scope the option with Oxlint `overrides`, whose `files` globs are relative to the config file:

```jsonc
// .oxlintrc.json at the monorepo root
{
  "extends": ["./node_modules/systomic/configs/recommended.json"],
  "rules": { "systomic/no-hardcoded-values": "warn" },
  "overrides": [
    {
      "files": ["packages/ui/**"],
      "rules": { "systomic/no-hardcoded-values": ["warn", { "ignore": ["src/tokens/**"] }] }
    }
  ]
}
```

To skip a whole package for a rule, switch the rule off in the override instead. A nested `.oxlintrc.json` inside the package works too, but it replaces the root config for that package, so start it with `"extends": ["../../.oxlintrc.json"]` to keep the plugin and the other rules.

## Severity

The presets pick a severity per rule. Override it like any Oxlint rule, or switch a rule off:

```jsonc
"rules": {
  "systomic/tabular-nums": "error",
  "systomic/prefer-temporal": "off"
}
```

## Stylelint

Stylelint rules take the same options:

```js
// stylelint.config.mjs
export default {
  extends: ["systomic/configs/stylelint.mjs"],
  rules: {
    "systomic/animation-duration": [true, { limits: { default: 250 } }],
  },
};
```
