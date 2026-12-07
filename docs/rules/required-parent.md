# `systomic/required-parent`

[← All rules](../../README.md#rules)

| Category | Default | Stylelint |
| --- | --- | --- |
| Rule | `error` | no |

Some design-system components only work — or stay accessible — inside a specific parent. A `Checkbox` outside a `FieldLabel` without an `aria-label`, or a `FieldTitle` outside a `Field`, rarely throws; it just renders without a label or context.

```tsx
<div>
  <Checkbox />                                  // reported: must be inside `FieldLabel` (or have the `aria-label` or `aria-labelledby` prop)
</div>
```

> `<Checkbox>` must be inside `FieldLabel` (or have the `aria-label` or `aria-labelledby` prop).

This is the bottom-up counterpart to [`required-parts`](required-parts.md). Nothing is checked until you declare the parent, either on the component or in the config.

**On the component** (works across files and packages, like `@systomic-allow` and `@systomic-parts`):

```tsx
/**
 * @systomic-inside Field
 */
export function FieldTitle(props: FieldTitleProps) {}

/** `|` lists alternatives: one of them is enough. */
/** @systomic-inside FieldLabel|aria-label|aria-labelledby */
export function Checkbox(props: CheckboxProps) {}

/** Space-separated entries are all required. */
/** @systomic-inside Accordion AccordionItem */
export function AccordionTrigger(props: AccordionTriggerProps) {}
```

A lowercase alternative also counts when it is set as a prop directly on the element itself (a lone lowercase name, like `label`, is always the `<label>` element):

```tsx
<FieldLabel>
  <Checkbox />                                  // fine: inside `FieldLabel`
  Accept terms
</FieldLabel>

<Checkbox aria-label="Select row" />            // fine: `aria-label` satisfies the requirement
```

`aria-label={undefined}`, `aria-label={void 0}` and `aria-label={null}` don't count.

**In the config** (for components you don't own):

```jsonc
"systomic/required-parent": ["error", {
  "parents": {
    "FieldTitle": ["Field"],
    "Checkbox": [["FieldLabel", "Field", "aria-label", "aria-labelledby"]], // nested array: one of them
    "Field.Title": ["Field.Root"],
    "AccordionTrigger": ["Accordion", "AccordionItem"]                       // both required
  }
}]
```

How ancestors are matched:

- Any JSX ancestor above the element counts, including through `map`, conditions, fragments and slot props (`<FieldLabel control={<Checkbox />} />`).
- Through wrapper components: `<FormField><Checkbox /></FormField>` is fine when `FormField` renders `<FieldLabel>{children}</FieldLabel>` (or `<FieldLabel {...props} />`). Local and imported wrappers are followed two levels deep.
- Under another local name: `import { FieldLabel as Label }` counts as `FieldLabel`, and `import { Field as F }` matches `F.Root` against `Field.Root`.

Not reported, to avoid false positives in reusable wrappers:

- **Component roots:** when the element is returned directly at the root of a component (with no enclosing JSX element), such as `export function TermsCheckbox(props) { return <Checkbox {...props} />; }` or `export function NameFields() { return <><FieldTitle /><FieldDescription /></>; }`. The caller is expected to place the wrapper inside the required parent.
- **Spread props with a prop alternative:** `<Checkbox {...props} />` is allowed when the requirement has a prop alternative (`aria-label`), since the spread may supply it. Spread props do not bypass a requirement that only accepts ancestor elements (`<FieldTitle {...props} />` is still reported).

| Option | Default |
| --- | --- |
| `parents` | `{}` |
