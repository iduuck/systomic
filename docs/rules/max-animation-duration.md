# `max-animation-duration`

[← All rules](../../README.md#rules)

| Category | Default | CSS / SCSS |
| --- | --- | --- |
| Rule | `warn` | yes |

UI animations stay short. A 180ms dropdown feels more responsive than a 400ms one, and a faster spinner makes the app feel like it loads faster, even when the load time is the same. Modals, drawers, sheets and toasts are the exceptions.

| What animates | Max | Recognized by |
| --- | --- | --- |
| Press feedback | 160ms | `active:` classes, `:active`, Motion `whileTap` |
| Tooltips, hover cards | 200ms | `Tooltip…`, `HoverCard…`, `PreviewCard…`, `role="tooltip"` |
| Dropdowns, selects, menus, popovers | 250ms | `DropdownMenu…`, `Select…`, `Combobox…`, `Popover…`, `Menu…`, `role="menu"` / `"listbox"` |
| Everything else | 300ms | |
| Toasts | 400ms | `Toast…`, `Toaster`, `Snackbar`, `Sonner` |
| Modals, drawers, sheets | 500ms | `Dialog…`, `Modal…`, `Drawer…`, `Sheet…`, `role="dialog"` |
| Marketing, explanatory animations | any | exclude their files with `ignore` |

```tsx
<DropdownMenu.Content className="duration-[400ms]" />   // reported: dropdowns ≤ 250ms
<Dialog.Content className="duration-500" />              // fine: modals ≤ 500ms
<button className="duration-300 active:scale-95" />      // reported: press feedback ≤ 160ms
<motion.div transition={{ duration: 0.6 }} />            // reported: ≤ 300ms
```

> `duration-[400ms]` is 400ms. Dropdowns, selects and menus stay at or under 250ms: shorter animations feel more responsive.

What animates is decided in this order. First, the element's own name or `role`, unless it's a part inside a trigger, like `Select.Icon`. Then press feedback. Then the enclosing elements, components, variables and style keys (`function DialogContent`, `const sheetVariants = cva(…)`, `stylex.create({ tooltip: … })`).

Triggers are ordinary UI. A `…Trigger` (`TooltipTrigger`, `Menu.Trigger`), Headless UI's `MenuButton`, `PopoverButton`, `ListboxButton` or `ComboboxButton`, and Ariakit's `TooltipAnchor`, `HovercardAnchor` or `…Disclosure` get the press or default limit, not the overlay's. So does everything inside them: their parts (like `Select.Icon`) and their `render` prop.

Around a trigger, three kinds of element are skipped: its own overlay's root (`Popover.Root`, a bare `DropdownMenu`), other parts of it (`Select.Control`), and components named after it (`function UserMenu`). A trigger inside an open dialog therefore gets the dialog's limit.

Outside a trigger, only a tooltip's root passes its children over. That covers a bare `Tooltip` or `HoverCard`, `Tooltip.Root` and `TooltipProvider`. MUI and shadcn wrap the trigger in it, and its own classes stay the tooltip's. Other roots (`Command.Root`) keep the overlay's limit.

Only the content counts as the overlay: `TooltipContent`, `Tooltip.Popup`, `Menu.Positioner`, or a `content` prop.

Components imported directly from `react-aria-components` are the exception. There the trigger wraps the overlay, and a bare `Tooltip` is the overlay, so they keep the overlay's limit. Inside a `react-aria-components` `…Trigger`, the trigger button also keeps the overlay's limit.

React Aria wrappers re-exported from your own module aren't recognized. Map them with `components`, for example `{ "Tooltip": "tooltip" }`. Names configured there keep their category everywhere, with no trigger/root split. The same applies to libraries whose bare `Tooltip` is the popup itself, such as `react-tooltip`: map it to `tooltip`.

In CSS, the category comes from the selector (`.dialog-content`, `[role=dialog]`, `.button:active`), including the outer selectors when nested. The trigger split applies to JSX and JS only. In CSS, `.tooltip-trigger` still gets the tooltip's limit.

Checked:

- Tailwind `duration-*` (`duration-500`, `duration-[0.4s]`) in classes, `cva` / `tv` and `@apply`.
- Inline styles, StyleX and CSS: `transition`, `transition-duration`, `animation`, `animation-duration`. In shorthands only the duration counts, not the delay.
- Motion: `duration` / `visualDuration` (seconds) in `transition` and in `animate` / `exit` / `whileTap` / `variants` objects, also through a `const` in the same file.

Not reported:

- Loops: `animate-spin` / `ping` / `pulse` / `bounce`, Motion `repeat`, and animations whose iteration count is `infinite`. The count follows the cascade of the style object or CSS rule: the last `animation` or `animation-iteration-count` wins, `!important` first, and static spreads count (a conditional spread like `...(on && { … })` is unknown). The `animation-name` list sets how many animations there are, and the duration and count lists repeat or truncate to it. A StyleX conditional count loops only if every branch is `infinite`. Counts that can't be read (`var(--count)`, a dynamic spread) are not loops, except that a dynamic spread keeps the `animation` shorthand's own `infinite`, and a `var()` item makes the whole `animation-iteration-count` list unknown, since it can expand to several counts.
- Tokens: `duration-(--slow)`, `var(--duration-slow)`, custom property definitions.
- Delays (`delay-700`, the second time in `transition`).

| Option | Default |
| --- | --- |
| `limits` | `{ press: 160, tooltip: 200, dropdown: 250, default: 300, toast: 400, modal: 500 }`, merged |
| `components` | `{}`: names mapped to categories, for example `{ "CommandPalette": "modal" }` |
| `ignore` | `[]`: file globs relative to `systomic.json` (marketing pages, onboarding); see [ignoring files](/configuration#ignoring-files-and-overrides) |

Shared styling options (`styling.classAttributes`, `styling.classHelpers`, `styling.styleAttributes`) apply automatically. See [Styling](../styling.md).
