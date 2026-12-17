# Styling

[← README](../README.md)

Every rule that inspects styles checks all the ways UI styles are written, in one pass:

- **Tailwind classes** in `className` / `class` and class helpers (`cn`, `clsx`, `cx`, `classnames`, `twMerge`, `twJoin`, `cva`, `tv`).
- **Inline styles**: `style={{ ... }}` (camelCase or kebab-case keys).
- **StyleX**: `stylex.create(...)`, resolved through `stylex.props(...)` spreads and `style` / `xstyle` props.
- **CSS modules and imported stylesheets**: `className={styles.menu}`, `import "./menu.css"`, and global `styling.stylesheets`, including `@apply`.
- **`.css` and `.scss` files** plus embedded `<style>` blocks in `.astro`, `.vue`, and `.svelte` files, parsed directly with Raffia.

[`require-animated-icon-swap`](rules/require-animated-icon-swap.md) and [`no-conditional-overlay`](rules/no-conditional-overlay.md) do not depend on styling.

## Shared styling config

Configure custom class attributes, class helpers, style attributes, and global stylesheets once in `systomic.json` under `styling`. Every styling-aware rule reads these settings automatically:

```jsonc
// systomic.json
{
  "extends": ["recommended"],
  "styling": {
    "classAttributes": ["...defaults", "contentClassName"],
    "classHelpers": ["...defaults", "sx"],
    "styleAttributes": ["...defaults"],
    "stylesheets": ["src/styles/*.css"]
  }
}
```

Include `"...defaults"` to extend the built-in lists (`classAttributes`: `["className", "class"]`, `classHelpers`: `["cn", "clsx", "cx", "classnames", "twMerge", "twJoin", "cva", "tv"]`, `styleAttributes`: `["style", "xstyle"]`). Without `"...defaults"`, the array replaces the built-in list. See [Configuration](/configuration#shared-styling-settings) for all fields.

## Class strings behind references

Class strings are followed through:

- `const` variables: `const ring = "focus:ring-2"; <button className={ring} />`
- `cva` / `tv` definitions and functions returning classes: `className={buttonVariants({ size })}`
- object maps: `sizes[size]`, `classes.root` (including `as const`)
- imports from other files and workspace packages, using the same `oxc_resolver` resolution as [`component-overrides`](rules/component-overrides.md).

Rules that fix strings (`prefer-focus-visible`, `prefer-dvh`) report them where they are defined, once, and leave strings in other files to the lint pass on that file. Element rules (`component-overrides`, `require-origin-aware-scale`, `require-tabular-nums`) see every style an element receives and report on the element itself.

## Stylesheets and CSS / SCSS rules

CSS modules and imported stylesheets are discovered automatically. Plain CSS, SCSS (with nesting), and Tailwind v4 `@utility` rules (`@utility touch-hitbox { ... }` acts like `.touch-hitbox`) are parsed natively. For any element, rules inspect declarations of its classes, the `@keyframes` they reference, and their `@apply` utilities. A declaration counts as conditional state when the selector adds a qualifier (`.menu[data-state=closed]`, `.icon:active`) or sits inside `@media` or `@starting-style`.

These 15 rules also lint `.css`, `.scss`, and embedded `<style>` blocks directly:

| Rule | Default |
| --- | --- |
| [`prefer-focus-visible`](rules/prefer-focus-visible.md) | `error` |
| [`require-origin-aware-scale`](rules/require-origin-aware-scale.md) | `error` |
| [`max-animation-duration`](rules/max-animation-duration.md) | `warn` |
| [`max-blur`](rules/max-blur.md) | `warn` |
| [`min-hit-area`](rules/min-hit-area.md) | `warn` |
| [`min-input-font-size`](rules/min-input-font-size.md) | `warn` |
| [`interactive-cursor`](rules/interactive-cursor.md) | `warn` |
| [`letter-spacing`](rules/letter-spacing.md) | `warn` |
| [`no-native-scrollbar`](rules/no-native-scrollbar.md) | `warn` |
| [`prefer-dvh`](rules/prefer-dvh.md) | `warn` |
| [`prefer-semantic-colors`](rules/prefer-semantic-colors.md) | `warn` |
| [`prefer-transition`](rules/prefer-transition.md) | `warn` |
| [`require-concentric-radius`](rules/require-concentric-radius.md) | `warn` |
| [`require-dropdown-scroll-padding`](rules/require-dropdown-scroll-padding.md) | `warn` |
| [`require-interactive-select-none`](rules/require-interactive-select-none.md) | `warn` |
