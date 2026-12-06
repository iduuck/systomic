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
    // From real apps, slimmed down.
    // `open` reads `page.id`, the condition `page.blocks`: different values of the same object.
    `function PageCard({ page, folds }) { const open = folds.isOpen(page.id); return <Collapsible open={open}><CollapsiblePanel>{page.blocks.length === 0 ? <p>Empty</p> : null}</CollapsiblePanel></Collapsible>; }`,
    // Cleared before the `await`, closed after it: the error is already gone when it closes.
    `function RemoveFile({ onRemove }) { const [open, setOpen] = useState(false); const [failed, setFailed] = useState(false);
      return <AlertDialog open={open} onOpenChange={setOpen}><AlertDialogContent>{failed ? <p>Failed</p> : null}
        <button onClick={async () => { setFailed(false); try { await onRemove(); setOpen(false); } catch { setFailed(true); } }} /></AlertDialogContent></AlertDialog>; }`,
    // The same through a helper called from a button.
    `function DeleteWorkspace() { const [open, setOpen] = useState(false); const [error, setError] = useState(null);
      const remove = async () => { setError(null); const result = await api.remove(); if (result.error) { setError(result.error); return; } setOpen(false); };
      return <AlertDialog open={open} onOpenChange={setOpen}><AlertDialogContent>{error ? <p>{error}</p> : null}<button onClick={() => void remove()} /></AlertDialogContent></AlertDialog>; }`,
    // In the root next to the popup: a trigger only for the uncontrolled dialog.
    `function CreateDialog({ open: openProp, onOpenChange }) { const [internalOpen, setInternalOpen] = useState(false); const open = openProp ?? internalOpen;
      return <Dialog open={open} onOpenChange={onOpenChange ?? setInternalOpen}>{openProp === undefined ? <DialogTrigger>New</DialogTrigger> : null}<DialogContent /></Dialog>; }`,
    // Different fields of the same derived value.
    `function EnrollmentPrompt({ status }) { const enrollment = status.data?.enrollment; const open = Boolean(enrollment?.required); const deadline = enrollment?.deadline ? new Date(enrollment.deadline) : null;
      return <AlertDialog open={open}><AlertDialogContent>{deadline ? <p>Until {deadline.toDateString()}</p> : <p>Now</p>}</AlertDialogContent></AlertDialog>; }`,
    // Cleared only after the `await` in the helper that runs after closing.
    `function ImportActions() { const [pending, setPending] = useState(null); const [importing, setImporting] = useState(null);
      async function importRooms(source) { setImporting(source); try { await api.import(source); } finally { setImporting(null); } }
      return <AlertDialog open={pending !== null}><AlertDialogContent><button onClick={() => { setPending(null); void importRooms(pending.source); }}>{importing !== null ? "Importing" : "Replace"}</button></AlertDialogContent></AlertDialog>; }`,
    // Other fields of props: closing doesn't clear `props.error`.
    radix + `function Items(props) { return <Dialog.Root open={props.open} onOpenChange={props.onOpenChange}><Dialog.Content>{props.error && <p>{props.error}</p>}</Dialog.Content></Dialog.Root>; }`,
    // Cleared in a listener that runs after the exit animation, not while closing.
    component(
      selectedState + openState + `const content = useRef(null); function close() { setOpen(false); content.current.addEventListener("animationend", () => setSelected(null), { once: true }); }`,
      `<Dialog.Root open={open} onOpenChange={(o) => !o && close()}><Dialog.Content ref={content}>{selected && <Details item={selected} />}</Dialog.Content></Dialog.Root>`,
    ),
    component(
      selectedState,
      `<Dialog.Root onOpenChange={(o) => { if (!o) setTimeout(() => setSelected(null), 300); }}><Dialog.Content>{selected && <Details item={selected} />}</Dialog.Content></Dialog.Root>`,
    ),
  ],
  invalid: [
    // Uncontrolled root: only the close handler, which clears it.
    {
      code: component(
        selectedState,
        `<Dialog.Root onOpenChange={(o) => !o && setSelected(null)}><Dialog.Content>{selected && <Details item={selected} />}</Dialog.Content></Dialog.Root>`,
      ),
      errors: [{ messageId: "resetOnClose", data: { container: "Dialog.Content", name: "selected" } }],
    },
    // Components wrapped in `memo` / `forwardRef` are components, not callbacks.
    {
      code:
        radix +
        `const Items = memo(function Items() { ${selectedState} ${openState} const close = () => { setOpen(false); setSelected(null); };
          return <Dialog.Root open={open}><Dialog.Content>{selected && <Details item={selected} onDone={close} />}</Dialog.Content></Dialog.Root>; });`,
      errors: [{ messageId: "resetOnClose", data: { container: "Dialog.Content", name: "selected" } }],
    },
    {
      code:
        radix +
        `const Items = React.forwardRef((props, ref) => { ${selectedState} const shown = selected?.item;
          return <Dialog.Root open={!!selected}><Dialog.Content ref={ref}>{shown && <Details item={shown} />}</Dialog.Content></Dialog.Root>; });`,
      errors: [{ messageId: "derivedOpen", data: { container: "Dialog.Content", name: "selected" } }],
    },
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
      // From real apps, slimmed down.
    // A dialog opened by a prop object, showing that object.
    {
      code: `function OriginDialog(props) { return <Dialog open={props.target !== null} onOpenChange={(o) => { if (!o) props.onClose(); }}><DialogContent>{props.target ? <Origin target={props.target} /> : null}</DialogContent></Dialog>; }`,
      errors: [{ messageId: "derivedOpen", data: { container: "DialogContent", name: "props.target" } }],
    },
    // A title computed from the pending request flips to the other text while it closes.
    {
      code: `function ConfirmCost({ pending, onCancel }) { const estimate = pending?.estimate; const empty = estimate ? estimate.available <= 0 : false;
        return <Dialog open={pending !== null} onOpenChange={(o) => { if (!o) onCancel(); }}><DialogContent><DialogTitle>{empty ? "Nothing left" : "Confirm"}</DialogTitle></DialogContent></Dialog>; }`,
      errors: [{ messageId: "derivedOpen", data: { container: "DialogContent", name: "pending" } }],
    },
    // A form shown only while open, so it unmounts as the dialog closes.
    {
      code: `function Grants() { const [granting, setGranting] = useState(false);
        return <AlertDialog open={granting} onOpenChange={(isOpen) => { if (!isOpen) setGranting(false); }}><AlertDialogContent>{granting ? <GrantForm onCancel={() => setGranting(false)} /> : null}</AlertDialogContent></AlertDialog>; }`,
      errors: [{ messageId: "derivedOpen", data: { container: "AlertDialogContent", name: "granting" } }],
    },
    // A form waiting for a query: back to pending, it disappears.
    {
      code: `function ActivateDialog({ onOpenChange }) { const channel = useQuery(options);
        return <Dialog open={!channel.isPending} onOpenChange={onOpenChange}><DialogContent>{channel.isPending ? null : <ActivateForm rule={channel.data} />}</DialogContent></Dialog>; }`,
      errors: [{ messageId: "derivedOpen", data: { container: "DialogContent", name: "channel.isPending" } }],
    },
    // A server error cleared by the close handler (the submit clears it before its `await`, which is fine on its own).
    {
      code: `function CreateRoleDialog({ open, onOpenChange, onCreate }) { const [serverError, setServerError] = useState("");
        const submit = async (value) => { setServerError(""); try { await onCreate(value); onOpenChange(false); } catch { setServerError("Failed"); } };
        const handleOpenChange = (next) => { if (!next) setServerError(""); onOpenChange(next); };
        return <Dialog open={open} onOpenChange={handleOpenChange}><DialogContent><form onSubmit={submit} />{serverError ? <p>{serverError}</p> : null}</DialogContent></Dialog>; }`,
      errors: [{ messageId: "resetOnClose", data: { container: "DialogContent", name: "serverError" } }],
    },
    // A loading label reset right before closing after the `await`; the error cleared before it isn't reported.
    {
      code: `function DeleteWorkspace() { const [open, setOpen] = useState(false); const [error, setError] = useState(null); const [deleting, setDeleting] = useState(false);
        const remove = async () => { setDeleting(true); setError(null); const result = await api.remove(); setDeleting(false); if (result.error) { setError(result.error); return; } setOpen(false); };
        return <AlertDialog open={open} onOpenChange={setOpen}><AlertDialogContent>{error ? <p>{error}</p> : null}<button onClick={() => void remove()}>{deleting ? "Deleting" : "Delete"}</button></AlertDialogContent></AlertDialog>; }`,
      errors: [{ messageId: "resetOnClose", data: { container: "AlertDialogContent", name: "deleting" } }],
    },
    // A search reset on close changes the list while the popover animates out.
    {
      code: `function Filter() { const [open, setOpen] = useState(false); const [query, setQuery] = useState(""); const words = query.trim();
        return <Popover open={open} onOpenChange={(next) => { setOpen(next); if (!next) setQuery(""); }}><PopoverContent><ul>{words ? null : <li>All</li>}</ul></PopoverContent></Popover>; }`,
      errors: [{ messageId: "resetOnClose", data: { container: "PopoverContent", name: "query" } }],
    },
    // Reset through a `useCallback` helper the close handler calls.
    {
      code: `function CsvDrawer({ open, onOpenChange }) { const [fileName, setFileName] = useState("");
        const resetState = useCallback(() => { setFileName(""); }, []);
        const handleOpenChange = (next) => { if (!next) resetState(); onOpenChange(next); };
        return <Drawer open={open} onOpenChange={handleOpenChange}><DrawerContent>{fileName ? <p>{fileName}</p> : null}</DrawerContent></Drawer>; }`,
      errors: [{ messageId: "resetOnClose", data: { container: "DrawerContent", name: "fileName" } }],
    },
  ],
});
