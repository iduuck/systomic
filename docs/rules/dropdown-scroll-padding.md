# `systomic/dropdown-scroll-padding`

[← All rules](../../README.md#rules)

| Category | Default | Stylelint |
| --- | --- | --- |
| Rule | `warn` | yes (`warning`) |

A select, combobox or menu that scrolls usually has a bit of padding around its items. When the keyboard moves to an item outside the visible area, the browser scrolls it into view flush against the edge, ignoring that padding. `scroll-padding-block` tells the scroll container to keep the same gap.

```tsx
<Select.Content className="max-h-64 overflow-y-auto p-1" />              // reported, fixed:
<Select.Content className="max-h-64 overflow-y-auto p-1 scroll-py-1" />
```

> `<Select.Content>` scrolls and has `p-1`, but no scroll padding: an item scrolled into view with the keyboard sits flush against the edge. Add `scroll-py-1`.

Reported when an element:

- is a dropdown list: its name (`Select…`, `Combobox…`, `DropdownMenu…`, `Menu…`, `Listbox…`, cmdk `CommandList`), `role="listbox"` / `"menu"`, names in `components`, or it sits in one (`<Select.Content><div …>`, `function SelectContent()`),
- or is a popover (`Popover…`, or sits in one) inside a list (`function ComboboxContent()`), or one that lists items: lists (`<Listbox>`, names in `components`), `role="option"` / `"menuitem"`, focusable elements (`<button>`, `<a href>`, `<input>`, `tabIndex` other than `-1`), item components (`Select.Item`, `CommandItem`, `Button`, `Link`), also through components defined in the same file. `role="listbox"` / `"menu"` on the popover also counts. A popover with only text (and a close button) is left alone; one with a form counts, since its fields are focusable too,
- scrolls: `overflow-y-auto`, `overflow-auto`, `overflow-*-scroll`, `overflow` / `overflowY` in inline styles or StyleX, a scroll area (`ScrollArea`, `ScrollArea.Viewport`) or another viewport (`Select.Viewport`),
- has vertical padding: `p-*`, `py-*`, `pt-*`, `pb-*`, `padding`, `paddingBlock`, `paddingTop` / `paddingBottom`, on itself or on its content: a single wrapping child (`<div className="overflow-y-auto"><div className="p-1">`) `*:p-1` / `[&>*]:p-1` around such a wrapper, or a class for descendants that names the wrapper (`**:data-[slot=scroll-area-content]:p-1`; `[&_li]:p-1` pads the items and doesn't count),
- and no scroll padding: `scroll-p-*`, `scroll-py-*`, `scroll-pt-*` / `scroll-pb-*`, `scrollPadding*` on the element that scrolls (for a scroll area: its viewport, through `viewportClassName` or a class such as `**:data-[slot=scroll-area-viewport]:scroll-py-1`).

Classes are read from the element's class attributes in `attributes` (`className` and `class` by default, plus any you add, such as `tw`). Ones named `…ClassName` (`listClassName`, `inputClassName`) style other parts of a component, so each is checked on its own, and the fix goes into it.

```tsx
function SelectPopup() {
  return <ScrollArea className="max-h-60 **:data-[slot=scroll-area-content]:p-1" viewportClassName="overscroll-contain">…</ScrollArea>;   // reported, fixed:
  return <ScrollArea className="max-h-60 **:data-[slot=scroll-area-content]:p-1" viewportClassName="overscroll-contain scroll-py-1">…</ScrollArea>;
}
```

The autofix appends the matching classes to a plain `className` string (`p-1` becomes `scroll-py-1`, `md:pb-2` becomes `md:scroll-pb-2`, `*:p-1` becomes `scroll-py-1`, `*:md:py-2` becomes `md:scroll-py-2`). A scroll area scrolls in its viewport, so there the fix goes to `viewportClassName` (or another attribute with `viewport` in its name from `attributes`); padding on the scroll area's root sits outside the viewport and doesn't count. For styles, the message names the value (`scrollPaddingBlock: 4`).

Not reported: scrolling content that isn't a dropdown (dialogs, articles, sidebars), popovers without items (the scroll container's own `tabIndex` doesn't count), and lists whose items carry the padding (several children with `py-2`, or `*:py-2` on `{items.map(…)}`).

In CSS (Stylelint), the same check runs per rule whose selector names a dropdown list (`.select-content`, `[role=listbox]`, `.menu`, also through nesting), including `@apply`. A selector that only names a popover (`.popover .list`) doesn't count there, since CSS doesn't show what it holds.

| Option | Default |
| --- | --- |
| `components` | `[]`: extra dropdown component names |
| `attributes`, `callees`, `styleAttributes` | see [styling](../styling.md) |
