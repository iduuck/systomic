---
"systomic": minor
---

New rule `prefer-semantic-colors` (`warn` in `recommended` and the Stylelint preset): reports palette colors where a semantic color token belongs, in Tailwind classes (`bg-blue-500`, `text-white`, `hover:border-gray-200/50`), palette variables (`var(--color-blue-500)`, `bg-(--gray-9)`, `theme(colors.blue.500)`), StyleX / inline styles (`colors.blue500`) and color attributes. Add your own palette families with `palette`. Raw colors stay with `no-hardcoded-values` by default; `hardcoded: true` reports them here as well (pair it with `no-hardcoded-values`' `colors: false`). In stylesheets, raw colors are reported by default.

`no-hardcoded-values` now also reports named colors inside shorthands (`border: "1px solid red"`) and no longer reports words that aren't colors (`background: "repeat"`) or quoted text (`content: "'#fff'"`).
