# `require-origin-aware-scale`

[← All rules](../../README.md#rules)

| Category | Default | CSS / SCSS |
| --- | --- | --- |
| Rule | `error` | yes |

A positioned overlay that scales in should grow out of its trigger, not out of its own center. The rule reports scale animations on overlays that don't set `transform-origin`.

```tsx
<DropdownMenu.Content forceMount className="transition-transform data-[state=closed]:scale-95 data-[state=open]:scale-100" />
//                    add origin-(--radix-dropdown-menu-content-transform-origin)
```

Only positioned overlays are checked, so scaling elsewhere doesn't fire (icon swaps in an icon button, `active:scale-95`, hover scale on cards, scaling children inside a menu). An element is a positioned overlay when:

- its name matches `overlayPattern` (`DropdownMenu.Content`, `PopoverContent`, `Popover.Popup`, `Menu.Positioner`, `Select.Content`, `Tooltip.Content`, `HoverCard.Content`, …) or is listed in `overlays`,
- it has `role="menu"`, `"listbox"` or `"tooltip"`, or
- it uses `data-[side=…]` variants (set by Floating UI based libraries).

Dialogs, sheets and drawers are not overlays here: they are centered or slide in, so the default origin is right.

`<Content asChild><motion.div /></Content>` and Base UI's `render={<motion.div />}` are checked as one element, since their props end up on the same DOM node.

What counts as scaling:

- **Tailwind:** `zoom-in-*` / `zoom-out-*`, or `scale-*` with a variant (`data-[state=open]:`, `data-[starting-style]:`, `starting:`) or next to a `transition` / `animate-*` class.
- **Motion:** `scale`, `scaleX`, `scaleY` in `initial`, `animate`, `exit`, `while*` or `variants`.
- **Inline styles / StyleX:** `scale`, or `transform: scale(…)` with conditional values or a `transition`, and StyleX `keyframes` with scale.

What counts as an origin: `origin-*` classes, `transformOrigin` (inline, StyleX, Motion `style`) and Motion's `originX` / `originY`. With `requireVariable: true`, only a CSS variable counts (the trigger-aware origin of the library), so `origin-top` is reported too.

For Radix and Base UI imports, the diagnostic message names the matching CSS variable to use.

| Option | Default |
| --- | --- |
| `overlayPattern` | Radix / Base UI / shadcn overlay content names |
| `overlays` | `[]`: extra overlay component names |
| `roles` | `["menu", "listbox", "tooltip"]` |
| `requireVariable` | `false` |

## CSS and SCSS

In `.css`, `.scss`, and embedded `<style>` blocks (see [Styling](../styling.md#stylesheets-and-css--scss-rules)): any rule with an overlay selector (`[data-side]`, `[role=menu|listbox|tooltip]`, popper wrappers) or `@apply data-[side=...]` that scales (a state rule with `transform: scale()`, a transition, `@keyframes` with scale, or `zoom-*`) without `transform-origin` is reported. `requireVariable` applies to CSS and SCSS too.

See [Styling](../styling.md) for how classes, inline styles, StyleX, and stylesheets are read.
