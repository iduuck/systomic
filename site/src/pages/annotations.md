---
layout: ../layouts/GuideLayout.astro
title: Annotations
lede: Components describe their own contract in a comment above the declaration. Call sites in any file, or any package, are checked against it.
---

## `@systomic-allow` and `@systomic-disallow`

What a call site may pass. `@systomic-allow <prop> <values...>` lists what a prop may take, `@systomic-disallow <prop> <values...>` what it may not. Props without a line aren't checked. Used by [`component-overrides`](/rules/component-overrides).

```tsx
/**
 * @systomic-allow className placement
 * @systomic-allow style none
 * @systomic-allow tone neutral danger
 */
export function Button(props: ButtonProps) {}
```

```tsx
<Button className="mt-4" tone="danger" />              // fine
<Button className="h-[52px] bg-red-500" tone="primary" /> // reported, twice
```

Often it's easier to say what's off limits. Everything except sizing:

```tsx
/** @systomic-disallow className sizing */
export function Card(props: CardProps) {}
```

```tsx
<Card className="mt-4 bg-muted p-6" /> // fine
<Card className="w-full h-64" />       // reported, twice
```

Both on one prop take the allowed values minus the disallowed ones. Layout, but no heights:

```tsx
/**
 * @systomic-allow className layout
 * @systomic-disallow className h-* min-h-* max-h-*
 */
```

`@systomic-disallow <prop> *` forbids the prop entirely, like `@systomic-allow <prop> none`. Repeated lines for the same prop add up.

### Values

| Value | Meaning |
| --- | --- |
| `*` | Everything. |
| `none` | Nothing (only with `allow`: the prop can't be passed). |
| `placement`, `sizing`, `layout` | A group, see below. Only for `className`, `style` and `xstyle`. |
| `w-*`, `margin*`, `h-8` | A glob or exact class / CSS property. |
| `neutral danger` | Literal values, for any other prop. |

### Groups

| Group | Tailwind classes (`className`) | CSS properties (`style`, `xstyle`, CSS modules) |
| --- | --- | --- |
| `placement` | Margin: `m-*`, `mx-*`, `my-*`, `mt-*`, `mr-*`, `mb-*`, `ml-*`, `ms-*`, `me-*`<br>Position: `static`, `fixed`, `absolute`, `relative`, `sticky`<br>Inset: `inset-*`, `inset-x-*`, `inset-y-*`, `inset-s-*`, `inset-e-*`, `top-*`, `right-*`, `bottom-*`, `left-*`, `start-*`, `end-*`<br>Stacking: `z-*`<br>Self-alignment: `self-*`, `justify-self-*`, `place-self-*`<br>Grid/flex child: `order-*`, `col-span-*`, `col-start-*`, `col-end-*`, `row-span-*`, `row-start-*`, `row-end-*`, `col-auto`, `row-auto`, `col-span-full`, `row-span-full`, `grow`, `shrink`, `basis-*`, `flex-1`, `flex-auto`, `flex-initial`, `flex-none`<br>Display toggles: `hidden`, `block`, `inline-block`, `inline`, `contents` | `margin*`, `position`, `inset*`, `top*`, `right*`, `bottom*`, `left*`, `zIndex`, `order`, `display`, `alignSelf`, `justifySelf`, `placeSelf`, `gridArea*`, `gridColumn*`, `gridRow*`, `flex`, `flexGrow`, `flexShrink`, `flexBasis` |
| `sizing` | `w-*`, `h-*`, `size-*`, `min-w-*`, `min-h-*`, `max-w-*`, `max-h-*`, `aspect-*` | `width`, `height`, `minWidth`, `minHeight`, `maxWidth`, `maxHeight`, `inlineSize`, `blockSize`, `minInlineSize`, `minBlockSize`, `maxInlineSize`, `maxBlockSize`, `aspectRatio` |
| `layout` | `placement` + `sizing` | `placement` + `sizing` |

Not in any group, so only reachable through `*` or a glob: padding, gap, colors, typography, borders, radius, shadows, opacity, transforms, transitions. These are what a component decides itself.

Classes are matched without variants, `!` and a leading `-` (`md:-mt-2` counts as `mt-2`). CSS properties are matched in camelCase (`margin-top` counts as `marginTop`). CSS-module classes are checked by the declarations behind them (`.big { height: 4rem }` is `sizing`).

## `@systomic-child-allow` and `@systomic-child-disallow`

What a parent lets components inside it pass. `@systomic-child-allow <Child|Child> <prop> <values...>` works like `@systomic-allow`, but only for the listed components and only inside this one. A prop that isn't passed is never reported (the default applies), and only literal values are checked. Used by [`component-overrides`](/rules/component-overrides).

```tsx
/** @systomic-child-allow Button|AlertDialogAction|AlertDialogCancel size 28 */
export function AlertDialogFooter(props: FooterProps) {}
```

```tsx
<AlertDialogFooter>
  <Button>Cancel</Button>           // fine
  <Button size={32}>Delete</Button> // reported
</AlertDialogFooter>
```

## `@systomic-icons`

Which icons a component allows inside its children, JSX prop slots (`icon={<Icon />}`) or component-reference props (`iconStart={Icon}`). Tokens on one line are AND-combined; multiple lines are OR-combined. Prefix a line with `when:<prop>=<value>` to scope it to a host prop variant, or use `none` to forbid icons. Used by [`component-icons`](/rules/component-icons).

```tsx
/**
 * Only icons from `@heroicons/react/16/solid` with `size` 16 or "sm":
 * @systomic-icons from:@heroicons/react/16/solid size=16|sm
 */
export function ActionButton(props: ActionButtonProps) {}
```

```tsx
import { PlusIcon } from "@heroicons/react/16/solid";
import { ArrowRight } from "lucide-react";

<ActionButton><PlusIcon size={16} />Save</ActionButton>        // fine
<ActionButton icon={<PlusIcon size="sm" />}>Save</ActionButton> // fine
<ActionButton><ArrowRight size={16} />Save</ActionButton>       // reported: wrong source
<ActionButton><PlusIcon size={24} />Save</ActionButton>         // reported: wrong size
```

Multiple lines act as OR alternatives, and `when:` overrides the default for specific host prop values:

```tsx
/**
 * Either named status icons, or any icon from `@/icons/status/*` with `size=20`:
 * @systomic-icons InfoIcon WarningIcon ErrorIcon
 * @systomic-icons from:@/icons/status/* size=20
 */
export function StatusAlert(props: StatusAlertProps) {}

/**
 * Default 16px, 20px for `size="lg"`, and no icons for `size="xs"`:
 * @systomic-icons size=16
 * @systomic-icons when:size=lg size=20
 * @systomic-icons when:size=xs none
 */
export function Chip(props: ChipProps) {}
```

```tsx
<Chip><Check size={16} />Ready</Chip>            // fine
<Chip size="lg"><Check size={20} />Ready</Chip>  // fine
<Chip size="lg"><Check size={16} />Ready</Chip>  // reported: needs size=20
<Chip size="xs"><Check size={16} />Ready</Chip>  // reported: no icons allowed
```

Component-reference props work the same way (e.g. for icon sets differentiated by import specifier), and `strokeWidth` is checked across icon usage (`strokeWidth={1.5}`, `className="stroke-[1.5]"`, `style={{ strokeWidth: 1.5 }}`), host SVG selectors (`[&_svg]:stroke-[1.5]` on the call site or inside the component's `cva`/`tv` definition), and global stylesheets / `defaultProps`:

```tsx
/**
 * @systomic-icons from:@heroicons/react/16/solid
 * @systomic-icons from:@heroicons/react/16/outline strokeWidth=1.5
 * @systomic-icons when:size=lg from:@heroicons/react/24/solid
 * @systomic-icons when:size=lg from:@heroicons/react/24/outline strokeWidth=2
 */
export function Button(props: ButtonProps) {}
```

```tsx
<Button iconStart={PlusOutline16}>Add</Button>              // fine if Button sets [&_svg]:stroke-[1.5]
<Button iconStart={<PlusOutline16 strokeWidth={1.5} />} />  // fine
<Button size="lg" iconStart={PlusOutline24}>Add</Button>    // fine if Button lg sets [&_svg]:stroke-2
```

### Tokens

| Token | Meaning | Example |
| --- | --- | --- |
| `from:<pattern>` | Allowed import specifier (exact, `/*` prefix, or `*` glob; `\|` for alternatives) | `from:@heroicons/react/16/*` |
| `<prop>=<v1\|v2>` | Required static prop value on the icon | `size=16\|sm`, `strokeWidth=1.5` |
| `<Name>` / `<Glob>` | Allowed canonical icon component name | `InfoIcon`, `*16Icon`, `Icons.*` |
| `when:<prop>=<v1\|v2>` | Apply this line only when the host component has the matching prop | `when:size=lg` |
| `none` | Disallow all icons (alone or paired with `when:`) | `@systomic-icons none` |
| `*` | Allow any icon | `@systomic-icons *` |

## `@systomic-parts`

The parts a composable component needs. `|` lists alternatives. Used by [`require-parts`](/rules/require-parts).

```tsx
/**
 * @systomic-parts AccordionItem AccordionTrigger AccordionPanel
 */
export function Accordion(props: AccordionProps) {}

/** @systomic-parts DialogContent|DialogPopup DialogTitle */
export function Dialog(props: DialogProps) {}
```

## `@systomic-inside`

The parent a child component must be rendered inside. `|` lists alternatives, and lowercase alternatives can be satisfied by a prop on the element itself. Used by [`require-parent`](/rules/require-parent).

```tsx
/** @systomic-inside Field */
export function FieldTitle(props: FieldTitleProps) {}

/** @systomic-inside FieldLabel|aria-label|aria-labelledby */
export function Checkbox(props: CheckboxProps) {}
```

## `@systomic-replaces`

The raw HTML element a component replaces. `except:` keeps some of them allowed: a bare value is matched against `type`, `<prop>=<value>` against any other prop. Used by [`prefer-component`](/rules/prefer-component).

```tsx
/** @systomic-replaces button */
export function Button(props: ButtonProps) {}

/** @systomic-replaces input except:hidden,file */
export function Input(props: InputProps) {}
```

```tsx
<button>Save</button>             // reported: use `<Button>`
<input type="hidden" name="id" /> // fine
```

Unlike the other annotations, these are found by scanning the package, not by following imports: a raw `<button>` doesn't import anything.

## `@systomic-overlay`

Marks an app component as an overlay that must stay mounted and open through `open`. Components ending in `Dialog`, `Modal`, `Sheet`, `Drawer` or `Popover` are overlays without it. Used by [`no-conditional-overlay`](/rules/no-conditional-overlay) and [`no-conditional-exit-content`](/rules/no-conditional-exit-content).

```tsx
/** @systomic-overlay */
export function Confirm(props: ConfirmProps) {}
```

## Across files and packages

Annotations are read where the component is declared: relative and aliased imports, barrel files, default exports and packages in `node_modules`.

- **Workspace packages:** add a `source` condition to `exports` that points at the sources, and annotations are read straight from the `.tsx` files.
- **Published packages:** annotations are read from the `.d.ts` files. `tsc` keeps JSDoc comments unless `removeComments` is on.

After changing an annotation, editors update call sites in other files when those are linted again. CI is not affected.
