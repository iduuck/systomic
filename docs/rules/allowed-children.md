# `allowed-children`

[← All rules](../../README.md#rules)

| Category | Default | CSS / SCSS |
| --- | --- | --- |
| Rule | `error` | no |

Compound containers like `TabsList`, `ButtonGroup`, `DropdownMenuContent` or `BreadcrumbList` only work with certain direct children. A stray `<div>` wrapper or the wrong primitive inside one usually doesn't throw. It breaks roving focus, the ARIA structure (`tablist` > `tab`), or `:first-child` / `:last-child` styles.

```tsx
<TabsList>
  <TabsTrigger value="general">General</TabsTrigger>
  <div>                                         // reported
    <TabsTrigger value="billing">Billing</TabsTrigger>
  </div>
</TabsList>
```

> `<div>` is not allowed directly inside `<TabsList>`. Allowed children: `<TabsTrigger>`.

This is the top-down counterpart to [`require-parent`](require-parent.md) (`@systomic-inside`) and works alongside [`require-parts`](require-parts.md) (`@systomic-parts`).

Nothing is checked until you declare the allowed children, either on the component or in the config.

**On the component** (works across files, barrels, re-exports and packages, like `@systomic-parts`):

```tsx
/** @systomic-children TabsTrigger */
export function TabsList(props: TabsListProps) {}

/** Space-separated: any of them is allowed. */
/** @systomic-children BreadcrumbItem BreadcrumbSeparator */
export function BreadcrumbList(props: BreadcrumbListProps) {}
```

Member names like `Tabs.Trigger` work as values too.

**In the config** (for components you don't own, or compound objects like `Tabs.List`):

```jsonc
// systomic.json
"allowed-children": ["error", {
  "children": {
    "TabsList": ["TabsTrigger"],
    "Tabs.List": ["Tabs.Trigger"],
    "ButtonGroup": ["Button", "ButtonGroupSeparator"],
    "ul": ["li"]
  }
}]
```

When a component has both, the config wins.

What counts as a direct child:

- Elements written directly inside the container, including raw HTML elements (`<div>`, `<span>`) and other components (`<Badge />`).
- Elements inside fragments (`<>…</>`, `<Fragment>`, `<React.Fragment>`), conditions (`cond && <X />`, `a || <X />`, `a ?? <X />`, `cond ? <A /> : <B />`), array literals and `.map()` / `.flatMap()` callbacks.
- Under another local name: `import { TabsTrigger as Trigger }` counts as `TabsTrigger`, `<UI.TabsTrigger>` from `import * as UI` counts as `TabsTrigger`, and a component re-exported under another name still counts as the component it re-exports.

`<UI.TabsList>` from `import * as UI` is checked against the `@systomic-children` of `TabsList`. Compound objects (`<Tabs.List>` from `const Tabs = { List: TabsList }`) aren't followed for annotations: list them in the config.

Not reported, because the content can't be seen:

- `{children}`, `{props.children}`, `{renderItems()}`, a variable holding JSX, spread children (`{...items}`) and other calls.
- `children={…}` passed as a prop.
- Whitespace, text and `{/* comments */}`.

Only direct children are checked: what an allowed child renders inside itself is up to that child.

| Option | Default |
| --- | --- |
| `children` | `{}` |
