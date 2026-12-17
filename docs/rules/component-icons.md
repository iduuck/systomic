# `component-icons`

[← All rules](../../README.md#rules)

| Category | Default | CSS / SCSS |
| --- | --- | --- |
| Rule | `error` | no |

Restrict which icons may be rendered inside specific components by icon component name, props (such as `size` or `strokeWidth`), or import specifier.

```tsx
import { ArrowRight } from "lucide-react";

<ActionButton>
  <ArrowRight size={24} />                      // reported: wrong icon source and size
  Save
</ActionButton>
```

> `` `<ArrowRight>` is not allowed inside `<ActionButton>`. Allowed: from `@heroicons/react/16/solid` with `size`=`16` | `sm`. ``

Nothing is checked until a component declares a rule, either in a comment above its declaration or in the `components` option.

## On the component (`@systomic-icons`)

Works across files, barrel exports and packages (like `@systomic-allow`, `@systomic-parts` and `@systomic-inside`):

```tsx
/**
 * Tokens on one line are AND-combined:
 * @systomic-icons from:@heroicons/react/16/solid size=16|sm strokeWidth=1.5
 */
export function ActionButton(props: ActionButtonProps) {}

/**
 * Multiple lines are OR-combined:
 * @systomic-icons InfoIcon WarningIcon ErrorIcon
 * @systomic-icons from:@/icons/status/* size=20
 */
export function StatusAlert(props: StatusAlertProps) {}

/**
 * Conditional rules based on host props (`when:`):
 * @systomic-icons size=16
 * @systomic-icons when:size=lg size=20
 * @systomic-icons when:size=xs none
 */
export function Chip(props: ChipProps) {}

/** @systomic-icons none */
export function Divider(props: DividerProps) {}
```

| Token | Meaning | Example |
| --- | --- | --- |
| `from:<pattern>` | Allowed import specifier (exact, `/*` prefix, or `*` glob; `\|` for alternatives) | `from:@heroicons/react/16/solid`, `from:@/icons/16/*` |
| `<prop>=<v1\|v2>` | Required static prop value on the icon | `size=16\|sm`, `strokeWidth=1.5` |
| `<Name>` / `<Glob>` | Allowed canonical icon component name | `InfoIcon`, `*16Icon`, `Icons.*` |
| `when:<prop>=<v1\|v2>` | Apply this line only when the host component has the matching prop | `when:size=lg` |
| `none` | Disallow all icons (alone or paired with `when:`) | `@systomic-icons none` |
| `*` | Allow any icon | `@systomic-icons *` |

## In the config

Use `components` for components you don't own, or to override a package annotation. When a component appears in `components`, the config replaces any `@systomic-icons` annotation on that component (pass `"*"` or `null` to disable an annotation).

```jsonc
// systomic.json
"component-icons": ["error", {
  "components": {
    "Button": {
      "sources": ["@heroicons/react/16/solid", "@/icons/16/*"],
      "props": { "size": [16, "sm"], "strokeWidth": 1.5 }
    },
    "Badge": {
      "namePattern": ".*12Icon$"
    },
    "Alert": [
      { "names": ["InfoIcon", "WarningIcon", "ErrorIcon"] },
      { "sources": ["@/icons/status/*"], "props": { "size": 20 } }
    ],
    "SizedButton": [
      { "props": { "size": 16 } },
      { "when": { "size": "lg" }, "props": { "size": 20 } },
      { "when": { "size": "xs" }, "none": true }
    ],
    "Divider": "none"
  }
}]
```

## How icons and hosts are matched

- **Icon recognition:** an element counts as an icon when it is imported from `iconSources` or its name matches `iconNamePattern` (the same defaults as [`require-animated-icon-swap`](require-animated-icon-swap.md)). Non-icon elements (`<span>`, `<Spinner />`) are ignored.
- **Children, JSX slots and component references:** icons inside children (`<Button><Icon /></Button>`), JSX prop slots (`<Button icon={<Icon />} />`), and component-reference props (`<Button iconStart={IconPlusOutline12} />`, `<Button icon={on ? IconA : IconB} />`) are all checked.
- **Wrapper components and dynamic icon variables:** wrapper components with JSX children (`<IconSwap><Icon /></IconSwap>`) and dynamic icon parameters/variables (`function Button({ icon: Icon })`, `const StatusIcon = getIcon(status)`) are skipped to avoid false positives.
- **Nested hosts:** the innermost enclosing component with a policy wins.
- **Conditional host props (`when`):** if one or more `when` matchers match the host's props, those apply instead of unconditional fallback matchers. Dynamic host props or prop spreads on the host skip conditional checks to avoid false positives.
- **Stroke width resolution:** when a policy requires `strokeWidth`, the rule checks in precedence order: (1) the icon usage itself (`strokeWidth={1.5}`, `className="stroke-[1.5]"` / `stroke-2` / `[stroke-width:1.5]`, `style={{ strokeWidth: 1.5 }}`, or CSS classes), (2) a host SVG selector on the call site (`className="[&_svg]:stroke-[1.5]"` or CSS module `.btn svg`), (3) the host component's own declaration (`[&_svg]:stroke-*` in `className`, `cva`/`tv` per-size variants, CSS modules, or `<IconStart strokeWidth={...} />`), and (4) global stylesheets (`styling.stylesheets`, e.g. `svg { stroke-width: 1.5; }`) or `defaultProps.strokeWidth`. Works for children (`<Button><Icon /></Button>`), JSX prop slots (`iconStart={<Icon />}`), and component references (`iconStart={Icon}`).
- **Dynamic icon props and spreads:** dynamic icon prop expressions (`size={iconSize}`) and prop spreads (`<Icon {...props} />`) are not reported. Missing required props (including `undefined` / `null`) without a spread are reported.
- **Import aliases:** icon names are matched against the canonical imported name (`import { TrashIcon as InfoIcon }` does not match `InfoIcon`).

## Options

| Option | Default |
| --- | --- |
| `iconSources` | `["lucide-react", "@heroicons/react/*", "@phosphor-icons/react", "@phosphor-icons/react/*", "@radix-ui/react-icons", "@tabler/icons-react", "react-icons/*", "@/icons", "@/icons/*"]` |
| `iconNamePattern` | `"^[A-Z][A-Za-z0-9]*Icon$\|^Icon[A-Z][A-Za-z0-9]*$"` |
| `defaultProps` | `{}` (global fallback icon props, e.g. `{ "strokeWidth": 1.5 }`) |
| `components` | `{}` |
