---
"systomic": minor
---

New rule `prefer-component` (`error` in `recommended`): report raw HTML elements (`<button>`, `<input>`, `<a>`, …) where the design system has a component that replaces them. Declare it on the component with `@systomic-replaces <element>` (with `except:hidden,file` or `except:<prop>=<value>` for elements that stay allowed), or with the `replace` option for components you don't own. Annotations are found by scanning the package once per run (`sources` to change where). Files that declare the component, `ignore` globs, prop-value elements (`render={<button />}`), `asChild` children and dynamic tags aren't reported. Silent until something is declared.
