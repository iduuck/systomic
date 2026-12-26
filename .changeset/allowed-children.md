---
"systomic": minor
---

New rule `allowed-children` (`error` in `recommended`): compound containers like `TabsList`, `ButtonGroup` or `BreadcrumbList` declare the direct children they accept with `@systomic-children TabsTrigger` (or the `children` option for components you don't own), and anything else directly inside them, like a stray `<div>` wrapper or another component, is reported. Fragments, conditions, arrays and `.map()` / `.flatMap()` callbacks are looked through; `{children}` and other dynamic content is never reported. Nothing is checked until allowed children are declared.
