# `systomic/no-reach-in`

[← All rules](../../README.md#rules)

| Category | Default | Stylelint |
| --- | --- | --- |
| Rule | `warn` | no |

Reports classes on the call site of a sealed component that style what is *inside* the component:

```tsx
<Button className="[&_svg]:size-5">Save</Button>                // reported
<Card className="[&>div]:p-6">…</Card>                          // reported
<Select.Trigger className="**:data-[slot=icon]:text-red-500" /> // reported
```

> `` `[&_svg]:size-5` styles what is inside `<Button>`. The component decides how its insides look; use a prop or variant instead. ``

A component that offers `iconSize` or a `padding` variant keeps its insides consistent. A class that reaches past it undoes that from the outside, and other rules don't see it: [`component-overrides`](component-overrides.md) compares classes without their variants, so `[&_svg]:size-4` is judged as `size-4`, and [`component-icons`](component-icons.md) checks icon props, not classes on the host.

```tsx
<Button className="mt-4 [&:hover]:opacity-90 [.dark_&]:bg-zinc-800">Save</Button> // fine
<Button iconSize="lg">Save</Button>                                                // fine
```

## Sealing a component

Only sealed components are checked. Seal one with an annotation in the comment above its declaration:

```tsx
/** @systomic-sealed */
export function Card(props: CardProps) {}
```

List classes call sites may still pass with `except:`. Separate entries with spaces or commas, or repeat `except:` and the tag. A `*` in the utility is a wildcard; variants always match exactly.

```tsx
/**
 * @systomic-sealed except:[&_svg]:shrink-0,[&_svg]:size-*
 * @systomic-sealed except:*:min-w-0
 */
export function Tile(props: TileProps) {}
```

For components you don't own, list them in the `components` option, by the name they are imported or written with. Member names like `Select.Trigger` work too:

```jsonc
"systomic/no-reach-in": ["warn", { "components": ["Button", "Card", "Select.Trigger"] }]
```

Annotations are followed through renamed imports, namespace imports (`<Ui.Button>`), barrel files and packages, like [`component-overrides`](component-overrides.md).

## What reaches inside

A class reaches inside when one of its variants does, even behind other variants (`md:hover:[&_svg]:…`, `rtl:*:…`):

| Variant | Reaches inside |
| --- | --- |
| `[&_svg]`, `[&>svg]`, `[&_*]`, `[&_[data-slot=icon]]`, `[&:hover_svg]` | yes: descendant (`_`, escaped space) or child (`>`) of the component |
| `*:`, `**:` | yes: children and descendants |
| `[&:hover]`, `[&.active]`, `[&:has(>img)]`, `[&:not(…)]` | no: the component itself (selectors inside `(...)` are conditions) |
| `[.dark_&]`, `group-*`, `in-*` | no: ancestors |
| `[&+p]`, `[&~p]`, `[&+&]`, `peer-*` | no: siblings and what is inside them |
| `has-[…]`, `not-[…]`, `data-[…]`, `aria-*`, `md:`, `hover:` | no: conditions on the component |

For an arbitrary variant, the selector after its last `&` decides: the compound on `&` itself (`:hover`, `[data-open]`) is skipped, and then a descendant or child combinator reaches inside while a sibling combinator doesn't.

## What is checked

- Only the root `className` / `class` of a sealed component at its call sites. Slot props like `iconClassName` are the component's own API and aren't checked, and neither are elements nested inside it.
- Class strings are followed through `cn`, `clsx`, `cva`, `tv` (including slots), variables and imports (see [Styling](../styling.md)). Classes only known at runtime are skipped.
- The file that declares a sealed component may style its insides, including through the component itself.

## Options

| Option | Default | Meaning |
| --- | --- | --- |
| `components` | `[]` | Components to treat as sealed without an annotation (`"Button"`, `"Select.Trigger"`). |
| `attributes` | `["className", "class"]` | Class attributes to check. |
| `callees` | `["cn", "clsx", "cx", "classnames", "twMerge", "twJoin", "cva", "tv"]` | Helpers whose arguments are class strings. |
