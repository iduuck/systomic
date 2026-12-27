---
"systomic": minor
---

`component-overrides` now reads `@systomic-child-allow` / `@systomic-child-disallow` on parent components: `@systomic-child-allow Button|AlertDialogAction size 28` on `AlertDialogFooter` reports `<Button size={32}>` anywhere inside it. Props left out (the default) and values only known at runtime are not reported.
