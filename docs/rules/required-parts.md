# `systomic/required-parts`

[← All rules](../../README.md#rules)

| Category | Default | Stylelint |
| --- | --- | --- |
| Rule | `error` | no |

Composable components (Accordion, Dialog, Tabs, Select, …) only work when every required part is rendered. A missing `AccordionPanel` or `DialogTitle` often doesn't fail at all; it just silently renders something broken or inaccessible.

```tsx
<Accordion>                                     // reported: missing `AccordionPanel`
  <AccordionItem>
    <AccordionTrigger>Can I cancel anytime?</AccordionTrigger>
  </AccordionItem>
</Accordion>
```

> `<Accordion>` is missing `AccordionPanel`. Render every required part, as in the component's full example.

Nothing is checked until you declare the parts, either on the component or in the config.

**On the component** (works across files and packages, like `@systomic-allow`):

```tsx
/**
 * @systomic-parts AccordionItem AccordionTrigger AccordionPanel
 */
export function Accordion(props: AccordionProps) {}

/** `|` lists alternatives: one of them is enough. */
/** @systomic-parts DialogContent|DialogPopup DialogTitle */
export function Dialog(props: DialogProps) {}
```

A lowercase alternative also counts when it is set as a prop on the component or anything below it (a lowercase part on its own, like `label`, is always the element). A menu or popover opened with `open` and placed by an `anchor` (an element, a ref or a virtual element with `getBoundingClientRect`) needs no trigger:

```tsx
/** @systomic-parts PopoverTrigger|anchor PopoverContent */
export function Popover(props: PopoverProps) {}

<Popover open onOpenChange={setOpen}>          // fine: `anchor` replaces `PopoverTrigger`
  <PopoverContent anchor={row}>…</PopoverContent>
</Popover>
```

`anchor={undefined}`, `anchor={void 0}` and `anchor={null}` don't count.

**In the config** (for components you don't own):

```jsonc
"systomic/required-parts": ["error", {
  "parts": {
    "Accordion": ["AccordionItem", "AccordionTrigger", "AccordionPanel"],
    "Dialog": [["DialogContent", "DialogPopup"]],   // nested array: one of them
    "Select.Root": ["Select.Trigger", "Select.Content"],
    "Menu": [["MenuTrigger", "anchor"], "MenuContent"]   // a trigger or an `anchor` prop
  }
}]
```

Where the parts can be:

- Anywhere below the component, including inside `map`, conditions and fragments.
- In a component rendered inside it: `<Accordion><FaqItem /></Accordion>` is fine when `FaqItem` renders the item, trigger and panel. Local and imported components are followed two levels deep.
- Under another local name: `import { AccordionItem as Item }` counts as `AccordionItem`.

Not reported, because the content can't be seen:

- `{children}`, `{props.children}`, `{renderItems()}`, a variable holding JSX, and props that usually carry elements (`items`, `content`, `slots`, `sections`, …).
- `<Accordion {...props} />` and `children={…}`.

| Option | Default |
| --- | --- |
| `parts` | `{}` |

Inspired by `complete-composition` from [Outtrue](https://jakub.kr/outtrue) by Jakub Krehel.
