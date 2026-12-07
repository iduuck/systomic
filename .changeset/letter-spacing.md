---
"systomic": minor
---

New rule `letter-spacing` (`warn` in `recommended`, with a Stylelint counterpart): keeps `letter-spacing` inside a configured range (`-2%` to `0%` by default) across `em`, `%`, `rem`, `px`, `pt`, `pc`, `in`, `cm`, `mm`, `q`, `ch`, `ex`, `cap`, `ic`, `lh`, viewport units and Tailwind `tracking-*` classes. Resolves `px` and `rem` against the element or rule's `font-size` when present, or `baseFontSize` (`16`px). Configurable with `min`, `max`, `baseFontSize`, `trackings` and `fontSizes`.
