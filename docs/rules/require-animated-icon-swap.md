# `require-animated-icon-swap`

[← All rules](../../README.md#rules)

| Category | Default | CSS / SCSS |
| --- | --- | --- |
| Rule | `warn` | no |

Reports a ternary that renders two icons as JSX children unless it is inside `AnimatePresence`, an animated wrapper or a `motion.*` element. Inside `AnimatePresence`, both icons need a `key`.

| Option | Default |
| --- | --- |
| `iconSources` | `lucide-react`, `@heroicons/react/*`, `@phosphor-icons/react`, `@radix-ui/react-icons`, `@tabler/icons-react`, `react-icons/*`, `@/icons` |
| `iconNamePattern` | `^[A-Z]…Icon$` or `^Icon[A-Z]…$` |
| `animatedWrappers` | `["AnimatePresence", "IconSwap"]` |
| `animatedElementPattern` | `^(motion\|m)\.` |
| `checkAttributes` | `false` (also check `icon={a ? <A /> : <B />}`) |
