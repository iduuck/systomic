# `prefer-focus-visible`

[← All rules](../../README.md#rules)

| Category | Default | CSS / SCSS |
| --- | --- | --- |
| Rule | `error` | yes |

`focus:`, `group-focus:` and `peer-focus:` (including named groups) are reported and fixed to their `-visible` variant. `focus-within:` is fine.

In StyleX, `":focus"` keys inside `stylex.create` (also combined, like `":focus:hover"`) are fixed to `":focus-visible"`. Inline styles can't express `:focus`.

Text inputs show focus for mouse users too, so `input`, `textarea` and `select` are ignored by default.

| Option | Default |
| --- | --- |
| `ignoreElements` | `["input", "textarea", "select"]` |
| `ignoreSelectors` | `[]` (regex list for CSS/SCSS selectors; `input`, `textarea`, and `select` are ignored by default) |

## CSS and SCSS

In `.css`, `.scss`, and embedded `<style>` blocks (see [Styling](../styling.md#stylesheets-and-css--scss-rules)): `:focus` in selectors and `focus:` in `@apply`, with autofix via `systomic check --fix`. `input`, `textarea`, and `select` are ignored by default.

See [Styling](../styling.md) for shared `styling` config and how classes, inline styles, StyleX, and stylesheets are read.
