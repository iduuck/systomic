# `min-input-font-size`

[← All rules](../../README.md#rules)

| Category | Default | CSS / SCSS |
| --- | --- | --- |
| Rule | `warn` | yes |

iOS Safari zooms into a text field whose text is smaller than 16px when it gets focus. The rule reports `input` (text types), `textarea`, `select`, `contentEditable` elements, and field components (`componentPattern`: `Input`, `Textarea`, `TextField`, `...Input`) whose text is below 16px on phones.

```tsx
<input className="w-full text-sm" />
//                       ^^^^^^^ use: text-base md:text-sm
```

What size applies on phones:

- **Tailwind:** unprefixed and `max-*:` classes; `max-*:` wins. Min-width breakpoints (`md:`, `min-[…]:`, `@md:`) and pseudo-elements (`placeholder:`) don't count. States (`focus:text-sm`) do, since they zoom while they apply. Theme sizes via `fontSizes` (`{ "body": 16 }`).
- **Inline styles / StyleX:** `fontSize` or the `font` shorthand; for StyleX, `default` and `@media (max-width …)` values. Styles win over classes.
- **Stylesheets:** base declarations of CSS-module / imported classes and `@apply`.
- **Inherited:** Tailwind's preflight sets `font: inherit` on fields, so a host field without its own size takes the nearest parent's size in the same JSX tree (`<form className="text-sm">`).

Unknown sizes (`em`, `%`, `var()`, `clamp()`) and fields without any size aren't reported. Field components without overrides are left to the component.

| Option | Default |
| --- | --- |
| `componentPattern` | `(^\|[a-z])(Input\|Textarea\|TextArea\|TextField)$` |
| `fontSizes` | `{}` |
| `breakpoints` | `["sm", "md", "lg", "xl", "2xl"]` |
| `desktopBreakpoint` | `"md"` (used in diagnostic messages) |

## CSS and SCSS

In `.css`, `.scss`, and embedded `<style>` blocks (see [Styling](../styling.md#stylesheets-and-css--scss-rules)): `font-size`, `font`, or `@apply text-*` below 16px on `input`, `textarea`, `select`, or `[contenteditable]` selectors, outside `@media (min-width)` / `@container`. Non-text inputs (`[type=checkbox]`, etc.) are skipped.

See [Styling](../styling.md) for how classes, inline styles, StyleX, and stylesheets are read.
