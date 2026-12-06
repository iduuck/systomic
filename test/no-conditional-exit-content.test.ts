import rule from "../src/rules/no-conditional-exit-content.ts";
import { ruleTester } from "./rule-tester.ts";

const radix = `import { Dialog, Popover, Collapsible } from "radix-ui";\n`;
const component = (body: string, jsx: string) => radix + `function Items() { ${body} return (${jsx}); }`;
const selectedState = `const [selected, setSelected] = useState(null);`;
const openState = `const [open, setOpen] = useState(false);`;

ruleTester.run("no-conditional-exit-content", rule, {
  valid: [
    // Data gating that has nothing to do with closing.
    component(openState, `<Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Content>{error && <p>{error}</p>}</Dialog.Content></Dialog.Root>`),
    component(
      openState + `const [items, setItems] = useState([]);`,
      `<Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Content>{items.length > 0 ? <List items={items} /> : <Empty />}</Dialog.Content></Dialog.Root>`,
    ),
    // Cleared after the exit animation.
    component(
      selectedState + openState,
      `<Dialog.Root open={open} onOpenChange={setOpen} onOpenChangeComplete={(o) => !o && setSelected(null)}><Dialog.Content>{selected && <Details item={selected} />}</Dialog.Content></Dialog.Root>`,
    ),
    // The last value is kept by a hook while it closes.
    component(
      selectedState + `const shown = usePrevious(selected);`,
      `<Dialog.Root open={selected !== null}><Dialog.Content>{shown && <Details item={shown} />}</Dialog.Content></Dialog.Root>`,
    ),
    // Not inside an element that animates out.
    component(selectedState, `<div>{selected && <Details item={selected} />}</div>`),
    // A conditional overlay is `no-conditional-overlay`'s finding.
    component(selectedState, `<Dialog.Root open={!!selected}><Dialog.Content>{selected && <Dialog.Root><Dialog.Content /></Dialog.Root>}</Dialog.Content></Dialog.Root>`),
    // In an attribute of the container, not in its content.
    component(selectedState, `<Dialog.Root open={selected && ready}><Dialog.Content /></Dialog.Root>`),
    // Ignored components.
    {
      code: component(selectedState, `<Dialog.Root open={!!selected}><Dialog.Content>{selected && <Details item={selected} />}</Dialog.Content></Dialog.Root>`),
      options: [{ ignoreComponents: ["Dialog.Content"] }],
    },
    {
      code: component(selectedState, `<Dialog.Root open={!!selected}><Dialog.Content>{selected && <Details item={selected} />}</Dialog.Content></Dialog.Root>`),
      settings: { systomic: { ignoreOverlays: ["Dialog.Content"] } },
    },
    // Unknown local components aren't containers.
    component(selectedState, `<Panel open={!!selected}>{selected && <Details item={selected} />}</Panel>`),
  ],
  invalid: [
    // `open` computed from what the condition reads.
    {
      code: component(selectedState, `<Dialog.Root open={selected !== null}><Dialog.Content>{selected && <Details item={selected} />}</Dialog.Content></Dialog.Root>`),
      errors: [{ messageId: "derivedOpen", data: { container: "Dialog.Content", name: "selected" } }],
    },
    {
      code: component(selectedState, `<Dialog.Root open={!!selected}><Dialog.Content>{selected ? <Details item={selected} /> : null}</Dialog.Content></Dialog.Root>`),
      errors: [{ messageId: "derivedOpen" }],
    },
    // The same open state.
    {
      code: component(openState, `<Popover.Root open={open} onOpenChange={setOpen}><Popover.Content>{open && <Search />}</Popover.Content></Popover.Root>`),
      errors: [{ messageId: "derivedOpen", data: { container: "Popover.Content", name: "open" } }],
    },
    // Through a derived value.
    {
      code: component(
        `const [selectedId, setSelectedId] = useState(null); const item = items.find((i) => i.id === selectedId);`,
        `<Dialog.Root open={selectedId !== null}><Dialog.Content>{item && <Details item={item} />}</Dialog.Content></Dialog.Root>`,
      ),
      errors: [{ messageId: "derivedOpen", data: { container: "Dialog.Content", name: "selectedId" } }],
    },
    {
      code: component(
        `const [selectedId, setSelectedId] = useState(null); const item = useMemo(() => items.find((i) => i.id === selectedId), [items, selectedId]);`,
        `<Dialog.Root open={selectedId != null}><Dialog.Content>{item && <Details item={item} />}</Dialog.Content></Dialog.Root>`,
      ),
      errors: [{ messageId: "derivedOpen" }],
    },
    // Cleared by the close handler.
    {
      code: component(
        selectedState + openState,
        `<Dialog.Root open={open} onOpenChange={(o) => { setOpen(o); if (!o) setSelected(null); }}><Dialog.Content>{selected && <Details item={selected} />}</Dialog.Content></Dialog.Root>`,
      ),
      errors: [{ messageId: "resetOnClose", data: { container: "Dialog.Content", name: "selected" } }],
    },
    // Cleared by a helper that closes it.
    {
      code: component(
        selectedState + openState + `const close = () => { setOpen(false); setSelected(null); };`,
        `<Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Content>{selected && <Details item={selected} onDone={close} />}</Dialog.Content></Dialog.Root>`,
      ),
      errors: [{ messageId: "resetOnClose" }],
    },
    {
      code: component(
        selectedState + openState + `function handleClose() { setSelected(undefined); }`,
        `<Dialog.Root open={open} onOpenChange={handleClose}><Dialog.Content>{selected && <Details item={selected} />}</Dialog.Content></Dialog.Root>`,
      ),
      errors: [{ messageId: "resetOnClose" }],
    },
    // Inside a callback in the content.
    {
      code: component(selectedState, `<Dialog.Root open={!!selected}><Dialog.Content>{rows.map((row) => selected && <Row key={row.id} />)}</Dialog.Content></Dialog.Root>`),
      errors: [{ messageId: "derivedOpen" }],
    },
    // Collapsibles animate out too.
    {
      code: component(openState, `<Collapsible.Root open={open} onOpenChange={setOpen}><Collapsible.Content>{open && <Details />}</Collapsible.Content></Collapsible.Root>`),
      errors: [{ messageId: "derivedOpen", data: { container: "Collapsible.Content", name: "open" } }],
    },
    // App overlays named like one, with `open` on themselves.
    {
      code: `function Items() { const [selected, setSelected] = useState(null); return <ConfirmDialog open={!!selected}>{selected && <p>{selected.name}</p>}</ConfirmDialog>; }`,
      errors: [{ messageId: "derivedOpen", data: { container: "ConfirmDialog", name: "selected" } }],
    },
    // Configured components.
    {
      code: `function Items() { const [selected, setSelected] = useState(null); return <Expandable open={!!selected}>{selected && <Details item={selected} />}</Expandable>; }`,
      options: [{ components: ["Expandable"] }],
      errors: [{ messageId: "derivedOpen", data: { container: "Expandable", name: "selected" } }],
    },
    {
      code: `function Items() { const [selected, setSelected] = useState(null); return <Lightbox open={!!selected}>{selected && <img src={selected.src} />}</Lightbox>; }`,
      settings: { systomic: { overlays: ["Lightbox"] } },
      errors: [{ messageId: "derivedOpen" }],
    },
    // Only the outermost conditional about the same value.
    {
      code: component(
        selectedState,
        `<Dialog.Root open={!!selected}><Dialog.Content>{selected && <div>{selected.done ? <Done /> : <Pending />}</div>}</Dialog.Content></Dialog.Root>`,
      ),
      errors: [{ messageId: "derivedOpen" }],
    },
  ],
});
