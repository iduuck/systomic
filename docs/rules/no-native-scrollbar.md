# `systomic/no-native-scrollbar`

[← All rules](../../README.md#rules)

| Category | Default | Stylelint |
| --- | --- | --- |
| Rule | `warn` | yes (`warning`) |

macOS and phones show thin overlay scrollbars that fade out. Windows and most Linux desktops show a classic scrollbar instead: about 15px wide, gray, always visible, and on every scrolling list, sidebar and code block. `scrollbar-width: thin` narrows it in every browser, or a scroll area component replaces it with its own.

```tsx
<ol className="max-h-80 overflow-y-auto" />                // reported, fixed:
<ol className="max-h-80 overflow-y-auto scrollbar-thin" />
```

> `<ol>` scrolls (`overflow-y-auto`) with the default scrollbar, which is wide and gray on Windows and Linux. Add `scrollbar-thin` or use a scroll area component.

Reported when an element scrolls through `overflow-auto`, `overflow-scroll` or their `-x` / `-y` variants, through `overflow`, `overflowX` or `overflowY` in inline styles or StyleX, or through a CSS module or stylesheet class. Not reported when it also has one of these:

- `scrollbar-width` with any value. Tailwind 4.3 has `scrollbar-thin`, `scrollbar-none` and `scrollbar-auto`. `scrollbar-auto` keeps the default scrollbar on purpose.
- Any other class with `scrollbar` in its name: plugin classes like `scrollbar` and `scrollbar-w-2` (tailwind-scrollbar) or `scrollbar-hide` (tailwind-scrollbar-hide), a project's own `scrollbar-hidden` or `no-scrollbar`, and `[scrollbar-width:thin]`. Also `[&::-webkit-scrollbar]:…` and names in `classes`.
- A `::-webkit-scrollbar` rule for its class in a stylesheet.

`scrollbar-thumb-*`, `scrollbar-track-*` and `scrollbar-color` only change colors, and `scrollbar-gutter` only reserves room. The scrollbar keeps its full width, so they don't count.

Elements in a scroll area component are skipped: Base UI and Radix `ScrollArea`, shadcn's `ScrollArea`, SimpleBar, OverlayScrollbars, react-custom-scrollbars, and names in `components`. These keep native scrolling and hide the default scrollbar behind their own. `<html>` and `<body>` are skipped as well, since their scrollbar belongs to the browser window.

The autofix appends `scrollbar-thin` to a plain `className` string. Tailwind added `scrollbar-thin` in 4.3. On an older version, add the utility yourself (`@utility scrollbar-thin { scrollbar-width: thin; }`) or use `[scrollbar-width:thin]`. For styles, the message names the property (`scrollbarWidth: "thin"`).

If the app sets `scrollbar-width` for every element in a global stylesheet (`* { scrollbar-width: thin; }`), turn this rule off.

## Hiding the scrollbar

`scrollbar-none` passes the rule, but use it only where the content shows that it scrolls in some other way, such as a carousel with arrows or a row of chips cut off at the edge. A list without a scrollbar gives mouse users no hint that more items are below and nothing to drag. Prefer `scrollbar-thin`.

In CSS (Stylelint), the same check runs per rule: `overflow`, `overflow-x`, `overflow-y` with `auto` or `scroll`, or `@apply overflow-y-auto`, without `scrollbar-width` or an `@apply`'d scrollbar class (`scrollbar-thin`) for the same selector anywhere in the stylesheet, and without a `::-webkit-scrollbar` rule for it. Selectors naming a scroll area (`.scroll-area-viewport`, `.simplebar-content`) and `html`, `body` and `:root` are skipped.

| Option | Default |
| --- | --- |
| `components` | `[]`: extra components that draw their own scrollbar; elements inside them are skipped too |
| `classes` | `[]`: extra classes that style the scrollbar (`["thin-scroll"]`) |
| `attributes`, `callees`, `styleAttributes` | see [styling](../styling.md) |
