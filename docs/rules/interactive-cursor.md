# `interactive-cursor`

[← All rules](../../README.md#rules)

| Category | Default | CSS / SCSS |
| --- | --- | --- |
| Rule | `warn` | yes |

Clickable elements use one cursor across the product. Some teams want the pointer (hand) on everything you can click, others keep the default arrow like native buttons do. Either is fine; mixing both is not. Pick one with the `cursor` option.

```jsonc
// systomic.json
"interactive-cursor": ["warn", { "cursor": "pointer" }] // default
"interactive-cursor": ["warn", { "cursor": "default" }]
```

## `cursor: "pointer"`

```tsx
<button className="px-3 py-1.5">Save</button>                  // reported, fixed:
<button className="px-3 py-1.5 cursor-pointer">Save</button>
```

> `<button>` is clickable but has no `cursor-pointer`. Clickable elements show the pointer cursor in this product.

The autofix appends `cursor-pointer` to a plain `className` string, or adds `className="cursor-pointer"` when there is none. Any cursor counts as a decision: `cursor-grab` on a drag handle, `cursor-not-allowed`, `hover:cursor-pointer`, or `cursor` in inline styles and StyleX.

## `cursor: "default"`

```tsx
<button className="px-3 cursor-pointer">Save</button>  // reported, fixed:
<button className="px-3">Save</button>
```

> `<button>` sets `cursor-pointer`. Clickable elements keep the default cursor in this product, like native buttons.

The autofix removes the class (with any variant). `cursor: "pointer"` in inline styles and StyleX is reported without a fix.

## What counts as clickable

Intrinsic elements only (components set their cursor where they render the element):

- `button`, `select`, `summary`,
- `input` of type `checkbox`, `radio`, `submit`, `button`, `reset`, `file`, `range`, `color`, `image` (text inputs keep the text cursor),
- `role="button"`, `"link"`, `"tab"`, `"checkbox"`, `"radio"`, `"switch"`, `"slider"`, `"menuitem"`, `"option"`, …,
- any element with `onClick`, `onPointerDown`, `onPointerUp`, `onMouseDown` or `onMouseUp`,
- `<a>` without `href` but with a click handler. Links with `href` get the pointer from the browser and are left alone.

Not reported: `aria-hidden="true"` elements, and elements whose classes come from props (`className={cn("px-3", className)}`, `props.className`) or that spread props after the class attribute, since those may carry the cursor.

## CSS and SCSS

In `.css`, `.scss`, and embedded `<style>` blocks:

- `pointer`: a stateless rule for a class that names a control (`.icon-button`, `.tab-trigger`, `.menu-item`) needs a `cursor` in one of that class's rules (`:hover` and `@apply cursor-*` count).
- `default`: `cursor: pointer` on those selectors, `button`, and `[role=...]` is reported and removed by `systomic check --fix`.

If your project sets `button { cursor: pointer }` in a global reset, skip your stylesheets with `overrides` or `ignore`.

| Option | Default |
| --- | --- |
| `cursor` | `"pointer"`, or `"default"` |
| `ignore` | `[]`: file globs relative to `systomic.json`; see [ignoring files](/configuration#ignoring-files-and-overrides) |
