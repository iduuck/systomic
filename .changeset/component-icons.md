---
"systomic": minor
---

New rule `component-icons` (`error` in `recommended`): restrict which icons may be rendered inside specific components — by icon name, props (such as `size` or `strokeWidth`), or import specifier. Declare policies via `@systomic-icons` annotations on the component (across files, barrel exports and packages, with `from:`, `when:` conditional host-prop matchers, `none` and `*`) or via the `components` option in config. Checks icons in children, JSX prop slots, and component-reference props.
