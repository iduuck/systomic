# `require-concentric-radius`

[← All rules](../../README.md#rules)

| Category | Default | CSS / SCSS |
| --- | --- | --- |
| Rule | `warn` | yes |

A rounded element inside a rounded, padded parent looks right when both corners share the same center: the inner radius is the outer radius minus the space between them.

```
inner radius = outer radius − padding − border
```

```tsx
<div className="rounded-xl p-1">
  <div className="rounded-md" />  // reported: 12px − 4px = 8px
  <div className="rounded-lg" />  // fine
</div>
```

> `rounded-md` is 6px, but its parent's corners are 12px with 4px of padding: a concentric inner radius is 12px − 4px = 8px. Use `rounded-lg`.

The suggestion replaces the class (corner classes keep their corner: `rounded-t-md` becomes `rounded-t-sm`) or the style value.

## What is compared

- **Parent**: a radius on all corners (`rounded-*`, `rounded-[50px]`, `borderRadius`), the same padding on every side (`p-*`, or `px-*` and `py-*` with equal values, `padding`) and an optional border (`border`, `border-2`, `borderWidth`).
- **Children**: the direct children, including ones rendered from `{cond && …}`, ternaries and `{items.map(…)}` (menu items in a popup). Every base `rounded-*` class and `borderRadius*` style on them is checked.
- Tailwind classes, inline styles and StyleX, mixed freely. StyleX conditional values use their `default`.

When the exact value isn't on the radius scale, the nearest step within 2px also passes, and the suggestion picks it (the smaller one on a tie: a slightly tighter inner corner still reads as concentric, a looser one bulges). Further off, the suggestion is an arbitrary value (`rounded-[40px]`).

## Not reported

- Padding at least as large as the radius: the corners aren't visually nested anymore.
- No padding (an `overflow-hidden` card clips its image), or different padding per side.
- `rounded-none` and `rounded-full` children, values from tokens (`rounded-(--radius-item)`), and variants (`md:rounded-lg`).
- Grandchildren: only elements directly inside the padding are compared.

## CSS and SCSS

Child rules are compared with their parent rule in the same stylesheet: `.card > .media` and nested `& > .media`, with `border-radius`, `padding`, `border`, and `@apply`.

```css
.card { border-radius: 12px; padding: 4px; }
.card > .media { border-radius: 6px; } /* reported: use 8px */
```

| Option | Default |
| --- | --- |
| `spacing` | `4`: px per spacing step (`p-1`) |
| `radii` | Tailwind's scale; merged, for example `{ "card": 20 }` for `rounded-card` |
| `ignore` | `[]`: file globs relative to `systomic.json`; see [ignoring files](/configuration#ignoring-files-and-overrides) |
