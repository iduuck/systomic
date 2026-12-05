---
"systomic": minor
---

`required-parts`: a lowercase alternative also counts as a prop set on the component or anything below it (a lowercase part on its own stays an element). With `@systomic-parts PopoverTrigger|anchor PopoverContent` (or `[["MenuTrigger", "anchor"], "MenuContent"]` in the config), a menu or popover opened with `open` and placed by an `anchor` on its content or positioner no longer reports a missing trigger. `anchor={undefined}`, `{void 0}` and `{null}` don't count.
