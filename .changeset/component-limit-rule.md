---
"systomic": minor
---

Add `component-limit` (recommended, `warn`): design-system components declare how often they may be rendered per view with `@systomic-max <n>` or `@systomic-max <n> when <prop>=<value>`, or through the `limits` option. Mutually exclusive branches (`?:`, `||`/`??`, `if`/`else`, `switch`, `try`/`catch`) take the larger side instead of adding up, aliases of one component share a count, and components nested in another component are their own scope.
