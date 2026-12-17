# `no-conditional-exit-content`

[← All rules](../../README.md#rules)

| Category | Default | CSS / SCSS |
| --- | --- | --- |
| Rule | `warn` | no |

Content inside a dialog, popover or collapsible stays rendered while it closes. When the content depends on a value that is cleared at the same moment the overlay closes, the content is gone in the first frame of the exit animation, and an empty box animates out.

```tsx
const [selected, setSelected] = useState<Item | null>(null);

<Dialog.Root open={selected !== null} onOpenChange={(open) => !open && setSelected(null)}>
  <Dialog.Content>
    {selected && <ItemDetails item={selected} />}   // reported
  </Dialog.Content>
</Dialog.Root>
```

Keep the value while it closes and clear it once the exit animation has finished:

```tsx
const [open, setOpen] = useState(false);
const [selected, setSelected] = useState<Item | null>(null);

<Dialog.Root open={open} onOpenChange={setOpen} onOpenChangeComplete={(open) => !open && setSelected(null)}>
  <Dialog.Popup>
    {selected && <ItemDetails item={selected} />}   // fine: still set while it animates out
  </Dialog.Popup>
</Dialog.Root>
```

Base UI calls `onOpenChangeComplete` after the exit animation. With Radix, clear it in `onAnimationEnd` of the content.

Reported, for `cond && …` and `cond ? … : …` inside the content:

- `open` is computed from what the condition reads: `open={selected !== null}`, `open={!!selected}`, `open={props.target !== null}` with `{props.target && …}`, `open={open}` with `{open && …}`. Values computed from it in the component count too (`const item = items.find((i) => i.id === selectedId)`, `useMemo`).
- What closes it also clears what the condition reads, in the same step: the `onOpenChange` / `onClose` handler (also through helpers it calls), or a function that calls `setOpen(false)`, also calls `setSelected(null)` (or `undefined`, `false`, `""`).

Not reported:

- Conditions that have nothing to do with closing: `{error && <p>{error}</p>}`, `{items.length > 0 ? <List /> : <Empty />}`.
- Other fields of the same object: `open={folds.isOpen(page.id)}` with `{page.blocks.length === 0 && …}`. Values are compared by their member path (`page.id`, `page.blocks`), not by the variable.
- Values cleared before an `await` that closes it later: `setError(null); await save(); setOpen(false);` clears the error before anything closes.
- Conditionals in the root next to the popup (`{controlled ? null : <DialogTrigger />}`): only what is inside the part that animates out (`Content`, `Popup`, `Panel` …) disappears with it.
- Values cleared after the exit animation (`onOpenChangeComplete`, `onAnimationEnd`, `onExitComplete`), or kept by a hook (`usePrevious`, `useDeferredValue`, any `use…` other than `useMemo`).
- Conditional overlays inside the content: that's [`no-conditional-overlay`](no-conditional-overlay.md).
- Content of a component that receives the value as a prop (`<ItemDialog item={selected} open={!!selected} />` rendering `{item && …}`): the rule doesn't follow values into other components.

What animates its content out:

- Overlays, decided as in [`no-conditional-overlay`](no-conditional-overlay.md): roots and parts of overlay libraries, app components that render one, `@systomic-overlay`, and the `overlays` setting and option.
- Disclosure parts: `Collapsible.Content`, `Accordion.Content`/`Panel`, Headless UI's `DisclosurePanel`, `NavigationMenu.Content`. An accordion opened through `value` is only checked for the second signal.
- Names in `components`.

The condition has to sit in the content (`{…}` in its children, or a callback there like `rows.map(…)`), not in an attribute.

## Shared settings

Overlays you add or leave out once, in top-level `overlays` in `systomic.json`, count for this rule and for `no-conditional-overlay`:

```jsonc
// systomic.json
"overlays": {
  "include": ["Lightbox"],             // always overlays
  "exclude": ["Tooltip.Content"]       // never overlays, wherever they come from
}
```

## Options

```jsonc
// systomic.json
"no-conditional-exit-content": ["warn", { "components": ["Expandable"], "ignoreComponents": ["CommandDialog"] }]
```

| Option | Default |
| --- | --- |
| `components` | `[]`: more components whose content animates out |
| `ignoreComponents` | `[]`: components whose content isn't checked, also overlays |
| `overlays` | `[]`: added to top-level `overlays.include` |
| `overlayPattern` | as in `no-conditional-overlay` |
