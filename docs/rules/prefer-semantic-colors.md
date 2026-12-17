# `prefer-semantic-colors`

[← All rules](../../README.md#rules)

| Category | Default | CSS / SCSS |
| --- | --- | --- |
| Rule | `warn` | yes |

Components use semantic color tokens, which name what a color is for (`bg-primary`, `text-muted-foreground`, `var(--color-danger)`). They don't use palette colors, which only name a hue (`bg-blue-500`, `var(--color-gray-200)`). The palette gets mapped to semantic tokens once, in the theme. Change the brand color or add a dark mode there, and every component follows.

```tsx
<button className="bg-blue-500 text-white" />   // reported twice
<button className="bg-primary text-primary-foreground" />
```

> `bg-blue-500` uses the palette color `blue-500`. Use a semantic color token that says what the color is for (`bg-primary`, `text-muted`).

Reported:

- **Tailwind palette classes** for every color utility (`bg`, `text`, `border-*`, `ring`, `ring-offset`, `outline`, `divide`, `fill`, `stroke`, `from` / `via` / `to`, `shadow`, `decoration`, `placeholder`, `caret`, `accent`, …), with variants and opacity: `bg-blue-500`, `hover:text-gray-900/80`, `text-white`, `shadow-black/5`.
- **Palette variables**: `bg-(--color-blue-500)`, `text-[var(--color-red-600)]`, `color: "var(--gray-9)"` (Radix), `theme(colors.blue.500)`.
- **Palette tokens in StyleX and inline styles**: `color: colors.gray900`, `colors.blue[500]`, `colors.blue_500`, `colors.white`, including conditional values and pseudo blocks.
- **Color attributes**: `fill="var(--color-red-500)"`, `stroke={colors.gray400}`.
- **In stylesheets**: `color: var(--color-gray-900)`, `@apply bg-blue-500`, and raw colors (`color: #fff`, `box-shadow: 0 1px 2px rgb(0 0 0 / 10%)`).

Not reported:

- Semantic tokens: `bg-primary`, `var(--color-surface)`, `colors.foreground`.
- Token definitions, where the palette belongs: `stylex.defineVars(…)`, custom properties (`--primary: var(--color-blue-600)`, also in `@theme`), SCSS / Less variables, plain objects that aren't styles.
- Keywords: `currentColor`, `transparent`, `inherit`, `none`.

The palette is Tailwind's color families (`slate` … `rose`, followed by a shade) plus `white` and `black`. Add your own families with `palette`. To use only your own, set `"extendTailwind": false`:

```jsonc
// systomic.json
"prefer-semantic-colors": ["warn", { "palette": ["brand", "ocean"], "allow": ["white"] }]
```

## Raw colors and `no-hardcoded-values`

`no-hardcoded-values` already reports raw colors in JS, TS, and JSX (`bg-[#fff]`, `color: "red"`, `fill="#f00"`). To avoid reporting them twice, `prefer-semantic-colors` leaves raw colors alone by default in JS/TS/JSX (`hardcoded: false`) and only reports palette colors. Both rules can stay on.

To report every color problem in one rule, move raw colors over: set `hardcoded: true` here and `colors: false` on `no-hardcoded-values` (which then reports only lengths):

```jsonc
// systomic.json
"prefer-semantic-colors": ["warn", { "hardcoded": true }],
"no-hardcoded-values": ["warn", { "colors": false }]
```

In `.css` and `.scss` files (where `no-hardcoded-values` does not run), `hardcoded` defaults to `true`. Set it to `false` to report only palette colors in stylesheets.

The theme itself has to reference the palette. Exclude it with `ignore` or `overrides`. Custom property definitions are never reported.

Inline `<svg>` illustrations and logos often carry their own colors. Skip them with `ignoreElements`:

```jsonc
// systomic.json
"prefer-semantic-colors": ["warn", { "ignore": ["src/theme/**"], "ignoreElements": ["svg", "*.svg"] }]
```

`ignoreElements` skips matching JSX elements **and all of their descendants** (color attributes, classes, and inline styles). `*` works as a wildcard, so `"*.svg"` matches `<motion.svg>`. Sibling elements and shared class variables outside the ignored subtree are still checked.

| Option | Default |
| --- | --- |
| `palette` | `[]`: extra color families (`brand` for `bg-brand-500`, `--brand-500`, `colors.brand500`) |
| `extendTailwind` | `true`; `false` drops Tailwind's families and `white` / `black` and uses only `palette` |
| `hardcoded` | `false` in JS/TS/JSX (left to `no-hardcoded-values`), `true` in CSS/SCSS: also report raw colors |
| `allow` | `[]`: classes, colors (`white`, `gray-*`), or values, `*` wildcards |
| `ignoreElements` | `[]`: JSX element names (and their descendants) to skip, e.g. `["svg"]`; `*` wildcards |
| `ignore` | `[]`: file globs relative to `systomic.json`; see [ignoring files](/configuration#ignoring-files-and-overrides) |
