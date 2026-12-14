---
"systomic": patch
---

Resolve `tailwind-variants` slot calls in element rules. `className={styles.count()}` and destructured slots (`const { count } = styles(); className={count()}`) now resolve to the slot's classes from `slots`, `base`, variants, compound variants, compound slots and `extend`, so `tabular-nums` (on the element and through ancestors), `interactive-cursor`, `interactive-select-none` and other element rules no longer report classes a slot already sets. Slots that can't be resolved statically are no longer reported as missing a class.
