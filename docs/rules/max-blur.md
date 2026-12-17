# `max-blur`

[← All rules](../../README.md#rules)

| Category | Default | CSS / SCSS |
| --- | --- | --- |
| Suggestion | `warn` | yes |

`filter: blur()` and `backdrop-filter: blur()` get expensive fast as the radius grows, especially in Safari, over large areas (full-screen overlays, sticky headers) and while animating. Keep blur radii at or under 20px. For softening a crossfade or reveal, 2 to 5px is enough.

```tsx
<div className="fixed inset-0 backdrop-blur-2xl" />   // reported: 40px
<div className="fixed inset-0 backdrop-blur-lg" />    // 16px
```

> `backdrop-blur-2xl` blurs 40px. Large blur radii are expensive to paint (especially in Safari and over large areas): keep backdrop blur at or under 20px.

`systomic check --fix` replaces the class with the largest step that fits (`blur-lg`, keeping variants), or the `blur()` value with the limit (`blur(20px)`).

## What is checked

- Tailwind: `blur-*` and `backdrop-blur-*` (named, `blur-[48px]`, with any variant), arbitrary properties (`[backdrop-filter:blur(40px)]`).
- `filter`, `backdropFilter` and `WebkitBackdropFilter` in any object: inline styles, StyleX (including conditional values) and Motion (`initial={{ filter: "blur(32px)" }}`, keyframe arrays).

Not reported: values from tokens (`backdrop-blur-(--glass)`, `blur(var(--blur))`) and computed values.

## CSS and SCSS

In `.css`, `.scss`, and embedded `<style>` blocks: `filter`, `backdrop-filter`, `-webkit-backdrop-filter`, and `@apply`, with autofix to the limit via `systomic check --fix`.

| Option | Default |
| --- | --- |
| `limits` | `{ filter: 20, backdrop: 20 }`: max radius in px |
| `blurs` | Tailwind's scale (`xs` 4, `sm` 8, `md` 12, `lg` 16, `xl` 24, `2xl` 40, `3xl` 64); merged, for example `{ "glass": 18 }` |
| `ignore` | `[]`: file globs relative to `systomic.json`; see [ignoring files](/configuration#ignoring-files-and-overrides) |
