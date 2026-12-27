# `component-overrides`

[← All rules](../../README.md#rules)

| Category | Default | CSS / SCSS |
| --- | --- | --- |
| Rule | `error` | no |

A component declares what call sites may pass in a block comment directly above its declaration:

```tsx
/**
 * @systomic-allow className placement
 * @systomic-allow style none
 * @systomic-allow tone neutral danger
 */
export function Button(props: ButtonProps) {}
```

```tsx
<Button className="mt-4 h-[52px] bg-red-500" style={{ height: 52 }} tone="primary" />
//                      ^^^^^^^^ ^^^^^^^^^^  ^^^^^                  ^^^^^^^^^^^^^^
```

One line per prop: `@systomic-allow <prop> <values...>` lists what it may take, `@systomic-disallow <prop> <values...>` what it may not. Props without a line are not checked.

```tsx
// Everything except sizing.
/** @systomic-disallow className sizing */
export function Card(props: CardProps) {}

/**
 * Layout, but no heights. Both on one prop: allowed minus disallowed.
 * @systomic-allow className layout
 * @systomic-disallow className h-* min-h-* max-h-*
 */
export function Strip(props: StripProps) {}
```

`@systomic-disallow <prop> *` forbids the prop entirely, like `@systomic-allow <prop> none`.

| Value | Meaning |
| --- | --- |
| `*` | Everything. |
| `none` | Nothing (only with `allow`: the prop can't be passed). |
| `placement`, `sizing`, `layout` | A group, see below. Only for `className`, `style` and `xstyle`. |
| `w-*`, `margin*`, `h-8` | A glob or exact class / CSS property. |
| `neutral danger` | Literal values, for any other prop. |

`{...stylex.props()}` counts as `style`.

## Components inside a parent

A parent can restrict the props of components rendered inside it with `@systomic-child-allow <Child|Child> <prop> <values...>` and `@systomic-child-disallow`. The values work like `@systomic-allow` (literals, globs, groups for `className` / `style`).

```tsx
/**
 * Footer buttons stay at the default 28px.
 * @systomic-child-allow Button|AlertDialogAction|AlertDialogCancel size 28
 */
export function AlertDialogFooter(props: FooterProps) {}
```

```tsx
<AlertDialogFooter>
  <AlertDialogCancel>Cancel</AlertDialogCancel>           // fine: no `size`, the default
  <AlertDialogAction size={32}>Delete</AlertDialogAction> // reported
</AlertDialogFooter>
```

> `<AlertDialogAction>` inside `<AlertDialogFooter>` only allows `28` for `size` — `32` is not allowed.

- A prop that isn't passed is never reported: the component's default applies. List the default among the allowed values.
- Only literal values (`size={32}`, `size="32"`, `` size={`32`} ``) are checked. `size={size}` and other values only known at runtime are skipped.
- Anything inside the parent's JSX counts, not only direct children: wrappers, conditions, `.map()` callbacks and JSX passed in props.
- Children match by the name written at the call site, the name they were imported under (`import { Button as Btn }` is `Button`) and the member of a namespace import (`<UI.Button>` is `Button`).
- The child's own `@systomic-allow` still applies; both are reported separately.
- Only the parent's JSX in the same file is seen. Buttons a wrapper renders through `{children}` are checked where that JSX is written.
- The parent's annotation is read the same way as `@systomic-allow`: across files, barrels and packages. Compound members (`<Dialog.Footer>`) aren't followed as parents.

## Groups

| Group | Tailwind classes (`className`) | CSS properties (`style`, `xstyle`, CSS modules) |
| --- | --- | --- |
| `placement` | Margin: `m-*`, `mx-*`, `my-*`, `mt-*`, `mr-*`, `mb-*`, `ml-*`, `ms-*`, `me-*`<br>Position: `static`, `fixed`, `absolute`, `relative`, `sticky`<br>Inset: `inset-*`, `inset-x-*`, `inset-y-*`, `inset-s-*`, `inset-e-*`, `top-*`, `right-*`, `bottom-*`, `left-*`, `start-*`, `end-*`<br>Stacking: `z-*`<br>Self-alignment: `self-*`, `justify-self-*`, `place-self-*`<br>Grid/flex child: `order-*`, `col-span-*`, `col-start-*`, `col-end-*`, `row-span-*`, `row-start-*`, `row-end-*`, `col-auto`, `row-auto`, `col-span-full`, `row-span-full`, `grow`, `shrink`, `basis-*`, `flex-1`, `flex-auto`, `flex-initial`, `flex-none`<br>Display toggles: `hidden`, `block`, `inline-block`, `inline`, `contents` | `margin*`, `position`, `inset*`, `top*`, `right*`, `bottom*`, `left*`, `zIndex`, `order`, `display`, `alignSelf`, `justifySelf`, `placeSelf`, `gridArea*`, `gridColumn*`, `gridRow*`, `flex`, `flexGrow`, `flexShrink`, `flexBasis` |
| `sizing` | `w-*`, `h-*`, `size-*`, `min-w-*`, `min-h-*`, `max-w-*`, `max-h-*`, `aspect-*` | `width`, `height`, `minWidth`, `minHeight`, `maxWidth`, `maxHeight`, `inlineSize`, `blockSize`, `minInlineSize`, `minBlockSize`, `maxInlineSize`, `maxBlockSize`, `aspectRatio` |
| `layout` | `placement` + `sizing` | `placement` + `sizing` |

Not in any group, so only reachable through `*` or a glob: padding, gap, colors, typography, borders, radius, shadows, opacity, transforms, transitions. These are what a component decides itself.

Classes are matched without variants, `!` and a leading `-` (`md:-mt-2` counts as `mt-2`). CSS properties are matched in camelCase (`margin-top` counts as `marginTop`). CSS-module classes are checked by the declarations behind them (`.big { height: 4rem }` is `sizing`).

The rule follows relative and aliased imports, package imports, barrel files (`export *`, `export { X } from`) and default exports. Class strings behind variables, `cva` and imports are checked (see "Class strings behind references"), and CSS-module classes must only set CSS properties from the allowed groups (`.big { height }` breaks `placement`). Values only known at runtime are not checked.

## Design system as a package

Package imports (`import { Button } from "@acme/ui"`) are resolved through `node_modules` and the package's `exports` (including `./*` patterns), or `source` / `types` / `module` / `main` without `exports`. Conditions are tried in this order: `source`, `types`, `import`, `module`, `default`, `require`. A condition whose file doesn't exist is skipped.

- **Workspace packages:** add a `source` condition pointing to the sources, and the annotations are read straight from the `.tsx` files.
- **Published packages:** annotations are read from the `.d.ts` files. `tsc` keeps JSDoc comments there unless `removeComments` is on. For `./button.js` imports, `button.d.ts` / `button.tsx` next to it are tried first.

```jsonc
// systomic.json
"resolve": {
  // Only follow these packages (globs). Default: every installed package.
  "packages": ["@acme/*"],
  // `exports` conditions, in order.
  "conditions": ["source", "types", "import", "module", "default", "require"]
}
```

Setting `packages` is recommended: otherwise any capitalised import from a large library (icon sets) has its declaration file parsed once per lint run, just to find no annotations.

Annotations are read from other files, so after changing one, the editor only updates call sites in other files when they are linted again. CI is not affected.

See [Styling](../styling.md) for how classes, inline styles, StyleX and stylesheets are read.
