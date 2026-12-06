---
"systomic": minor
---

New rule `no-conditional-exit-content` (`warn` in `recommended`): content inside a dialog, popover or collapsible that is rendered by a condition turning false as it closes (`{selected && …}` with `open={selected !== null}`, or a close handler that calls `setSelected(null)`) disappears before the exit animation ends. Clear the value once it has closed (`onOpenChangeComplete`, `onAnimationEnd`). Overlays are recognized as in `no-conditional-overlay`. The new `settings.systomic.overlays` and `settings.systomic.ignoreOverlays` add or leave out overlays for both rules; the rules' `overlays` option still works and adds to the setting.
