# `systomic/no-hardcoded-values`

[← All rules](../../README.md#rules)

| Category | Default | Stylelint |
| --- | --- | --- |
| Rule | `warn` | no |

Lengths and colors come from the design system's scales and tokens, not from one-off values. `oxlint --fix` rewrites a length that is on the scale.

```tsx
<div className="rounded-xl p-[12px]" />   // reported, fixed to `p-3`
```

> `p-[12px]` hardcodes a length. 12px is `p-3` on the spacing scale.

Reported:

- **Tailwind arbitrary values** with `px` / `rem` lengths or colors: `p-[12px]`, `text-[13px]`, `rounded-[10px]`, `w-[calc(100%-12px)]`, `[height:52px]`, `bg-[#fafafa]`, `text-[rgb(0_0_0/50%)]`, `shadow-[0_1px_2px_rgba(…)]`.
- **Inline styles and StyleX** (`stylex.create`, including conditional values and pseudo blocks): non-zero numbers and `px` / `rem` strings in length properties (`padding: 12`, `marginTop: "8px"`, `fontSize: "0.875rem"`), and colors (`color: "red"`, `backgroundColor: "#fff"`, `boxShadow: "0 1px 2px #0003"`).
- **Color attributes**: `fill="#ff0000"`, `stroke`, `color`, `stopColor`, ….

Autofix (classes only), when the value is on the scale:

| Found | Fixed to | Scale |
| --- | --- | --- |
| `p-[12px]`, `gap-[0.5rem]`, `mt-[-4px]`, `h-[1px]` | `p-3`, `gap-2`, `-mt-1`, `h-px` | spacing (`spacing` px per step, whole and half steps) |
| `ring-[3px]`, `border-[1px]`, `border-t-[2px]` | `ring-3`, `border`, `border-t-2` | widths |
| `rounded-[8px]` | `rounded-lg` | radius (Tailwind's, plus `radii`) |
| `text-[14px]` | `text-sm` | font size (Tailwind's, plus `fontSizes`) |

Names from `radii` and `fontSizes` win over Tailwind's names for the same value: with `"radii": { "control": 4 }`, `rounded-[4px]` is fixed to `rounded-control`, not `rounded-sm`. Give each value one name: when several of your names share a value, JavaScript's key order decides (number-like names such as `"1"` come first). To use only your own scales, set `"extendTailwind": false`. A `DEFAULT` radius is the bare `rounded`:

```jsonc
"systomic/no-hardcoded-values": ["warn", { "extendTailwind": false, "radii": { "DEFAULT": 6, "1": 4, "2": 8 }, "fontSizes": { "14-regular": 14 } }]
```

Not reported:

- Tokens: `var(…)`, `theme(…)`, `p-(--gutter)`, `calc(100% - var(--sidebar))`, `stylex.defineVars` / token references.
- Relative and unitless values: `%`, `em`, viewport units, `0`, `z-[60]`, `leading-[1.2]`, `lineHeight: 1.5`, durations.
- Keywords: `currentColor`, `transparent`, `inherit`, `none`.
- Plain objects that aren't styles (`const config = { padding: 12 }`).

Palette colors that aren't raw values (`bg-blue-500`, `var(--color-gray-200)`) are [`prefer-semantic-colors`](prefer-semantic-colors.md)' job. To report raw colors there instead of here, set `"colors": false` here and `"hardcoded": true` on `prefer-semantic-colors`.

The design system itself has to define raw values somewhere. Exclude files with `ignore`, JSX subtrees (such as inline `<svg>` illustrations) with `ignoreElements`, or specific classes, declarations, attributes, and values with `allow`:

```jsonc
"systomic/no-hardcoded-values": ["warn", {
  "ignore": ["src/design-system/**"],
  "ignoreElements": ["svg", "*.svg"],
  "allow": ["h-[1px]", "fill=\"*\""]
}]
```

- `ignoreElements` skips matching JSX elements **and all of their descendants** (color attributes, classes, and inline styles). `*` works as a wildcard, so `"*.svg"` matches `<motion.svg>`. Sibling elements and shared class variables outside the ignored subtree are still checked.
- `allow` matches Tailwind classes (`"h-[1px]"`), style declarations (`"color: \"#000\""`), JSX color attributes (`"fill=\"#000\""`, `"fill=\"*\""`, `"stopColor=*"`), or raw values (`"#000"`).
- `ignore` globs are relative to the nearest `package.json`, so in a monorepo `src/design-system/**` matches in every package. To exclude a folder in one package only, set the option in an Oxlint `overrides` entry for that package (see [Configuration](https://systomic.dev/configuration#ignoring-files)).

| Option | Default |
| --- | --- |
| `spacing` | `4` (px per spacing step) |
| `radii` | `{}`, merged over Tailwind's radius scale; its names win for the same value |
| `fontSizes` | `{}`, merged over Tailwind's font sizes; its names win for the same value |
| `extendTailwind` | `true`; `false` drops Tailwind's radius and font size scales and uses only `radii` and `fontSizes` |
| `lengths` / `colors` | `true` |
| `allow` | `[]`: classes, style declarations, color attributes (`fill="*"`), or raw values; `*` wildcards |
| `ignoreElements` | `[]`: JSX element names (and their descendants) to skip, e.g. `["svg"]`; `*` wildcards |
| `ignore` | `[]`: file globs relative to the nearest `package.json`; see [monorepos](https://systomic.dev/configuration#ignoring-files) |
| `attributes`, `callees`, `styleAttributes` | see [styling](../styling.md) |

Inspired by `no-raw-values` from [Outtrue](https://jakub.kr/outtrue) by Jakub Krehel.
