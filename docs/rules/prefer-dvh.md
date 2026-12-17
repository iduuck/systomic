# `prefer-dvh`

[← All rules](../../README.md#rules)

| Category | Default | CSS / SCSS |
| --- | --- | --- |
| Suggestion | `warn` | yes |

`100vh` is the height of the viewport with the mobile browser toolbars hidden. With the toolbars visible, a `100vh` element is taller than the visible area and its bottom is cut off. `dvh` follows the toolbars.

```tsx
<main className="min-h-screen" />          // consider min-h-dvh
<main style={{ height: "100vh" }} />        // consider 100dvh
```

Reported:

- **Tailwind:** `h-screen`, `min-h-screen`, `max-h-screen` (with any variant).
- **Inline styles / StyleX:** `100vh` in `height`, `minHeight`, `maxHeight`, `blockSize`, `minBlockSize`, `maxBlockSize`, also inside `calc()` and StyleX conditional values.

It is a suggestion: `dvh` changes size while mobile toolbars show and hide, which isn't always wanted (full-screen backgrounds, for example), so there is no autofix.

## CSS and SCSS

In `.css`, `.scss`, and embedded `<style>` blocks (see [Styling](../styling.md#stylesheets-and-css--scss-rules)): `100vh` in heights and `@apply h-screen`.

See [Styling](../styling.md) for how classes, inline styles, StyleX, and stylesheets are read.
