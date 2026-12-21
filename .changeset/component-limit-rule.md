---
"systomic": minor
---

Add `component-limit` (recommended, `warn`): design-system components can declare how often they may be rendered per view with `@systomic-max <n>` or `@systomic-max <n> when <prop>=<value>`, or through the `limits` option. Mutually exclusive branches (`?:`, `if`/`else`, `switch`) take the larger side instead of adding up.
