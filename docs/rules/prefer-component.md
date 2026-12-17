# `prefer-component`

[← All rules](../../README.md#rules)

| Category | Default | CSS / SCSS |
| --- | --- | --- |
| Rule | `error` | no |

A raw `<button>` next to the design system's `Button` misses its focus ring, its sizes and its loading state. It renders fine, so nobody notices until the screens drift apart. Once a component says which element it replaces, every raw use of that element is reported.

```tsx
<form>
  <input type="email" />                        // reported: use `<Input>`
  <button type="submit">Sign up</button>        // reported: use `<Button>`
</form>
```

> Use `<Button>` instead of a raw `<button>` (see src/design-system/button.tsx).

Nothing is checked until a component declares what it replaces, either on the component or in the config.

**On the component** (`@systomic-replaces`):

```tsx
/** @systomic-replaces button */
export function Button(props: ButtonProps) {}

/**
 * `except:` keeps some elements allowed. A bare value is matched against `type`,
 * `<prop>=<value>` against any other prop:
 * @systomic-replaces input except:hidden,file
 * @systomic-replaces textarea
 */
export function Input(props: InputProps) {}

/** @systomic-replaces a except:target=_blank */
export function Link(props: LinkProps) {}
```

Annotations (including `export declare function` in `.d.ts` files) are found by scanning the project root (the folder with `systomic.json`) once per run: `node_modules`, `dist`, `build`, `out`, `coverage`, dot folders, and ignored paths are skipped, and only files that mention `@systomic-replaces` are parsed. Use `sources` when the design system lives elsewhere, such as another workspace package:

```jsonc
// systomic.json
"prefer-component": ["error", {
  "sources": ["src/**/*.tsx", "packages/ui/src/**/*.tsx"]
}]
```

**In the config** (for components you don't own, or a design system from `node_modules`):

```jsonc
// systomic.json
"prefer-component": ["error", {
  "replace": {
    "button": "Button",
    "select": ["Select", "Combobox"],                          // either one
    "input": { "component": "TextField", "except": ["hidden", "file"] }
  }
}]
```

`replace` adds to the annotations. When more than one component replaces an element, the message lists them all:

> Use one of `<Button>`, `<IconButton>` instead of a raw `<button>`.

Not reported:

- **The component itself:** the file that declares a component with `@systomic-replaces button` may render `<button>`, even when other components (such as `IconButton`) replace `<button>` too. Other raw elements in that file are still checked.
- **Ignored files:** files matching `ignore`, such as the rest of the design system (`"ignore": ["src/design-system/**"]`).
- **Exceptions:** elements matching `except:`. A dynamic value (`<input type={type} />`) might be an exception, so it isn't reported either.
- **Composition:** elements passed as a prop (`<Menu.Trigger render={<button />} />`) and direct children of an element with `asChild` (`<Tooltip.Trigger asChild><button /></Tooltip.Trigger>`).
- **Dynamic tags:** `const Tag = "button"; <Tag />` and `<props.as />`.

No autofix: a component rarely takes the same props as the element it replaces.

| Option | Default |
| --- | --- |
| `replace` | `{}` |
| `sources` | `["**/*.{tsx,jsx,ts,mts,cts,js,mjs,cjs}"]` (relative to `systomic.json`) |
| `ignore` | `[]` (file globs relative to `systomic.json`) |
