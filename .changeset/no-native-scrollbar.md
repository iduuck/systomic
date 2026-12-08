---
"systomic": minor
---

New rule `no-native-scrollbar` (`warn` in `recommended`, also in the Stylelint preset): elements that scroll (`overflow-y-auto`, `overflow: auto` in styles or stylesheets) without `scrollbar-width` show the wide default scrollbar on Windows and Linux. The autofix appends `scrollbar-thin`. Scroll area components (Base UI and Radix `ScrollArea`, SimpleBar, OverlayScrollbars) and elements inside them are skipped.
