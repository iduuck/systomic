---
"systomic": minor
---

`component-icons`: resolve `strokeWidth` requirements across icon usage (JSX props, Tailwind `stroke-*` / `[stroke-width:*]` utilities, inline `style` / StyleX, CSS modules), host SVG selectors (`[&_svg]:stroke-*` on call sites and inside component declarations including `cva`/`tv` per-size variants and CSS modules), and global stylesheets (`svg { stroke-width }`) or the new `defaultProps` option. Applies to children, JSX prop slots (`iconStart={<Icon />}`), and component-reference props (`iconStart={Icon}`).
