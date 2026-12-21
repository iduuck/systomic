# `systomic/component-limit`

[← All rules](../../README.md#rules)

| Category | Default | Stylelint |
| --- | --- | --- |
| Rule | `warn` | no |

Some components only work once per view: one primary button in a dialog footer, one page header, one banner per screen. A second one doesn't break anything at runtime; it just leaves the user without a clear next step.

```tsx
<DialogFooter>
  <Button variant="primary">Save</Button>
  <Button variant="primary">Save and close</Button>   // reported
</DialogFooter>
```

> `<Button>` with `variant=primary` is rendered 2 times in `EditDialog`, but the design system allows at most 1. Keep one and use a different component or variant for the rest.

Nothing is checked until you declare a limit, either on the component or in the config.

**On the component** (works across files and packages, like `@systomic-allow`):

```tsx
/** @systomic-max 1 */
export function PageHeader(props: PageHeaderProps) {}

/**
 * One primary action per view, at most three destructive ones. Other variants are free.
 * @systomic-max 1 when variant=primary
 * @systomic-max 3 when variant=danger
 */
export function Button(props: ButtonProps) {}
```

`when <prop>=<value>` only counts elements with that static prop value. `|` lists alternatives (`when size=lg|xl`), several conditions must all match (`when variant=primary size=lg`), and a bare prop means `true` (`when primary` is `when primary=true`). Each `@systomic-max` line is counted on its own.

**In the config** (for components you don't own). An entry here replaces the component's annotations:

```jsonc
"systomic/component-limit": ["warn", {
  "limits": {
    "PageHeader": 1,
    "Button": { "max": 1, "when": { "variant": "primary" } },
    "Chip": [{ "max": 1, "when": { "size": ["lg", "xl"] } }],
    "Dialog.Footer": 1
  }
}]
```

How elements are counted:

- **Per render scope.** Each component (and each function not nested in another one) is counted on its own; counts never add up across components in the same file. Callbacks inside a component (`items.map(…)`, render props) count towards that component, once.
- **Exclusive branches take the larger side.** `cond ? <A /> : <B />`, `a || <B />`, `if` / `else if` / `else` returns, early returns and `switch` cases are separate paths: a primary button in each branch is fine. `&&`, siblings, fragments, arrays and nested containers (`<DialogFooter>`) add up.
- **Static props only.** `variant="primary"`, `variant={"primary"}`, `primary={true}`, `size={2}` and the shorthand `primary` are matched. Dynamic values (`variant={variant}`) and props that a spread may set (`{...props}`) are never counted, so they can't cause false positives.
- Imports under another local name are matched by their imported name in `limits` (`import { Banner as Notice }` counts as `Banner`).

| Option | Default |
| --- | --- |
| `limits` | `{}` |
