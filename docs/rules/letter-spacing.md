# `systomic/letter-spacing`

[← All rules](../../README.md#rules)

| Category | Default | Stylelint |
| --- | --- | --- |
| Rule | `warn` | yes (`warning`, autofix) |

Keep `letter-spacing` within a fixed range, `-2%` to `0%` (`-0.02em` to `0em`) by default. Positive tracking on uppercase eyebrows and labels (`tracking-wider`, `letter-spacing: 0.08em`) spreads letters apart, and values tighter than `-2%` crowd glyphs together.

```tsx
<span className="text-xs uppercase tracking-wider">New</span>  // reported: 5%
<span className="text-xs tracking-normal">New</span>           // 0%
<h1 className="text-4xl tracking-[-0.02em]">Title</h1>         // -2%
```

> `tracking-wider` sets letter spacing to 5%, above the allowed -2% to 0% range.

The suggestion clamps an out-of-range value to the nearest bound (`tracking-normal` for `0%`, `tracking-[-0.02em]` for `-2%`), preserving Tailwind variants.

## What is checked

- **Tailwind**: `tracking-*` and `-tracking-*` (named steps, arbitrary values like `tracking-[0.05em]` or `tracking-[1px]`, any variant) and arbitrary properties (`[letter-spacing:0.08em]`).
- **Inline styles, StyleX and Motion**: `letterSpacing` and `"letter-spacing"` in any object, including StyleX conditional objects and Motion keyframe arrays.
- **Units**:
  - Font-relative: `em`, `%` (`1%` equals `0.01em`), `ch`, `ex`, `cap`, `ic`, `lh`.
  - Root-relative and absolute: `rem`, `px`, `pt`, `pc`, `in`, `cm`, `mm`, `q`, `rch`, `rex`, `rcap`, `ric`, `rlh`, and unitless numbers in JS style objects (React appends `px`). Converted to `em` using the `font-size` on the same element or rule (`text-4xl`, `fontSize`, `font-size`, `font`), or `baseFontSize` (`16`px) when none is set.
  - Viewport and container units (`vw`, `vh`, `dvw`, `cqi`, …): reported when their sign already violates a bound (for example, any positive `vw` when `max` is `0%`).

Not reported: `normal`, `0`, CSS variables (`var(--tracking)`, `tracking-(--tracking)`), `calc()` / `clamp()` and CSS-wide keywords (`inherit`, `initial`, `unset`).

## Stylelint

In CSS and SCSS, `systomic/letter-spacing` checks `letter-spacing` declarations and `@apply tracking-*` / `@apply [letter-spacing:…]` rules, and autofixes them to the nearest bound.

```css
.eyebrow {
  letter-spacing: 0.08em; /* reported, autofixed to 0 */
}
```

## Options

| Option | Default |
| --- | --- |
| `min` | `"-2%"`: minimum allowed letter spacing (any CSS length or `%`, for example `"-0.02em"`, `"-0.5px"`, `"0"`) |
| `max` | `"0%"`: maximum allowed letter spacing (any CSS length or `%`, for example `"0.05em"`, `"0"`) |
| `baseFontSize` | `16`: font size in px used to convert absolute and root-relative units when no `font-size` is set on the element or rule |
| `trackings` | Tailwind's scale (`tighter` `-0.05em`, `tight` `-0.025em`, `normal` `0em`, `wide` `0.025em`, `wider` `0.05em`, `widest` `0.1em`); merged, for example `{ "heading": "-0.015em" }` |
| `fontSizes` | Tailwind's `text-*` scale; merged, for example `{ "display": 48 }` for resolving `px`/`rem` tracking next to `text-display` |
| `ignore` | `[]`: file globs relative to the nearest `package.json` (Oxlint only); see [monorepos](https://systomic.dev/configuration#ignoring-files) |
| `attributes`, `callees` | see [styling](../styling.md) |
