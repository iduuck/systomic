import path from "node:path";
import rule from "../src/rules/no-conditional-overlay.ts";
import { ruleTester } from "./rule-tester.ts";

const filename = path.join(import.meta.dirname, "fixtures/src/app/page.tsx");
const radix = `import { Dialog, Popover, DropdownMenu } from "radix-ui";\n`;

ruleTester.run("no-conditional-overlay", rule, {
  valid: [
    // `ignoreOverlays` also matches by the library's own name.
    {
      code: `import * as T from "@radix-ui/react-tooltip";\n<>{open && <T.Content />}</>`,
      settings: { systomic: { ignoreOverlays: ["Tooltip.Content"] } },
    },
    // Controlled through `open`.
    radix + `<Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Content /></Dialog.Root>`,
    `<ConfirmDialog open={confirming} onOpenChange={setConfirming} />`,
    // Feature gating: the overlay brings its own trigger.
    radix + `{canEdit && <DropdownMenu.Root><DropdownMenu.Trigger>Edit</DropdownMenu.Trigger><DropdownMenu.Content /></DropdownMenu.Root>}`,
    `{isAdmin ? <Popover><PopoverTrigger /><PopoverContent /></Popover> : null}`,
    // Picking an overlay per breakpoint.
    `{isMobile ? <Drawer open={open} /> : <Dialog open={open} />}`,
    // Not overlays.
    `{open && <Panel />}`,
    `{open && <SideMenu />}`,
    `{error && <Alert />}`,
    // A local helper the effect calls only closes it.
    radix +
      `function Pumps() { const [open, setOpen] = useState(false); const hide = () => setOpen(false); useEffect(() => { hide(); }, [x]); return <Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Content /></Dialog.Root>; }\n<>{canEdit && <Pumps />}</>`,
    // Every branch brings its own trigger.
    radix +
      `function EditMenu({ compact }) { if (compact) return <DropdownMenu.Root><DropdownMenu.Trigger /><DropdownMenu.Content /></DropdownMenu.Root>; return <Popover.Root><Popover.Trigger /><Popover.Content /></Popover.Root>; }\n<>{canEdit && <EditMenu />}</>`,
    // Not rendered.
    `const dialog = open && getDialog();`,
    // Early returns that aren't about open state.
    `function Edit({ user }) { if (!user) return null; return <EditDialog open={open} user={user} />; }`,
    // Early return in a component that doesn't render an overlay.
    `function Row({ open }) { if (!open) return null; return <div />; }`,
    // Feature gating through an app component that renders the overlay with its own trigger.
    { filename, code: `import { PumpsDialog } from "./overlays/pumps-dialog";\n<>{pumps.length === 0 ? null : <PumpsDialog pumps={pumps} />}</>` },
    { filename, code: `import { PumpsDialog } from "./overlays";\n<>{canEdit && <PumpsDialog pumps={pumps} />}</>` },
    radix +
      `function EditMenu() { return <DropdownMenu.Root><DropdownMenu.Trigger>Edit</DropdownMenu.Trigger><DropdownMenu.Content /></DropdownMenu.Root>; }\n<>{canEdit && <EditMenu />}</>`,
    radix +
      `function Menu() { return <DropdownMenu.Root><DropdownMenu.Trigger /><DropdownMenu.Content /></DropdownMenu.Root>; }\nconst EditMenu = memo(Menu);\n<>{canEdit && <EditMenu />}</>`,
    // The trigger comes from a local component.
    radix + `function EditButton() { return <Popover.Trigger>Edit</Popover.Trigger>; }\n<>{canEdit && <Popover.Root><EditButton /><Popover.Content /></Popover.Root>}</>`,
    // Origin, not name: local components named like overlays that don't render one.
    `function HoverCard({ value }) { return <div>{value}</div>; }\n<>{hovered && <HoverCard value={value} />}</>`,
    { filename, code: `import { HoverCard } from "./overlays/hover-card";\n<>{hovered ? <HoverCard value={value} /> : null}</>` },
    `const PriceSheet = ({ rows }) => <table>{rows}</table>;\n<>{open && <PriceSheet rows={rows} />}</>`,
    // Headless UI triggers are buttons.
    `import { Menu, MenuButton, MenuItems } from "@headlessui/react";\n<>{canEdit && <Menu><MenuButton>Edit</MenuButton><MenuItems /></Menu>}</>`,
    // Aliases opened by the trigger of what they alias.
    radix + `const Confirm = Dialog.Root;\n<>{canDelete && <Confirm><Dialog.Trigger /><Dialog.Content /></Confirm>}</>`,
    // A trigger passed as children to a wrapper.
    radix +
      `function ConfirmDialog({ children, ...props }) { return <Dialog.Root {...props}>{children}<Dialog.Content /></Dialog.Root>; }\n<>{canDelete && <ConfirmDialog><Dialog.Trigger>Delete</Dialog.Trigger></ConfirmDialog>}</>`,
    // `overlayPattern` replaces the built-in library names.
    { code: radix + `<>{open && <Popover.Root><Popover.Content /></Popover.Root>}</>`, options: [{ overlayPattern: "^Dialog\\." }] },
    // A wrapper whose source can't be seen, with a trigger passed in.
    `import { ConfirmDialog } from "@acme/ui";\n<>{canDelete && <ConfirmDialog><AlertDialogTrigger>Delete</AlertDialogTrigger></ConfirmDialog>}</>`,
    `const ConfirmDialog = lazy(() => import("./confirm-dialog"));\n<>{canDelete && <ConfirmDialog><AlertDialogTrigger>Delete</AlertDialogTrigger></ConfirmDialog>}</>`,
    // Annotated overlay with a trigger passed in.
    { filename, code: `import { Confirm } from "@/design-system";\n<>{canDelete && <Confirm><AlertDialogTrigger>Delete</AlertDialogTrigger></Confirm>}</>` },
    // Renamed alias, opened by a trigger under another namespace.
    {
      filename,
      code: `import * as DialogPrimitive from "@radix-ui/react-dialog";\nimport { OpenButton } from "./overlays/primitive-trigger";\nconst Modal = DialogPrimitive.Root;\n<>{x && <Modal><OpenButton /><DialogPrimitive.Content /></Modal>}</>`,
    },
    `import { ProfilePopover } from "@acme/ui";\n<>{user && <ProfilePopover><PopoverTrigger /></ProfilePopover>}</>`,
    // React Aria's `isOpen` from the component's own state.
    `import { Modal } from "react-aria-components";\nfunction EditButton() { const [isOpen, setOpen] = useState(false); return <Modal isOpen={isOpen} onOpenChange={setOpen} />; }\n<>{canEdit && <EditButton />}</>`,
    // Own state on a transition around the overlay, and an effect that only closes it.
    `import { Dialog, Transition } from "@headlessui/react";\nfunction EditButton() { const [open, setOpen] = useState(false); return <Transition show={open}><Dialog onClose={() => setOpen(false)} /></Transition>; }\n<>{canEdit && <EditButton />}</>`,
    radix +
      `function Pumps({ pumps }) { const [open, setOpen] = useState(false); useEffect(() => { if (!pumps.length) setOpen(false); }, [pumps]); return <Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Content /></Dialog.Root>; }\n<>{canEdit && <Pumps pumps={pumps} />}</>`,
    { filename, code: `import { EditButton } from "./overlays/edit-button";\n<>{canEdit && <EditButton />}</>` },
    radix +
      `function Pumps() { const { isOpen, onClose } = useDisclosure(); useEffect(() => { onClose(); }, [x]); return <Dialog.Root open={isOpen} onOpenChange={onClose}><Dialog.Content /></Dialog.Root>; }\n<>{canEdit && <Pumps />}</>`,
    // A keyboard shortcut registered in an effect opens it later, on purpose.
    radix +
      `function Search() { const [open, setOpen] = useState(false); useEffect(() => { const onKey = (e) => { if (e.key === "k") setOpen(true); }; window.addEventListener("keydown", onKey); }, []); return <Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Content /></Dialog.Root>; }\n<>{canSearch && <Search />}</>`,
    // Form fields that bring their own button.
    `import { Select } from "react-aria-components";\nfunction StatusFilter() { return <Select />; }\n<>{canFilter && <StatusFilter />}</>`,
    `import { Listbox } from "@headlessui/react";\nfunction StatusFilter() { return <Listbox />; }\n<>{canFilter && <StatusFilter />}</>`,
    // Closing through a state object in an effect.
    radix +
      `function Pumps() { const state = useDisclosure(); useEffect(() => { state.setOpen(false); }, [x]); return <Dialog.Root open={state.isOpen}><Dialog.Content /></Dialog.Root>; }\n<>{canEdit && <Pumps />}</>`,
    radix + `import { EditTrigger } from "@acme/ui";\n<>{canEdit && <Dialog.Root><EditTrigger /><Dialog.Content /></Dialog.Root>}</>`,
    // Generic portals aren't overlays.
    `function ToastPortal({ children }) { return createPortal(children, document.body); }\n<>{toasts.length > 0 && <ToastPortal />}</>`,
    `function Confetti() { return createPortal(<canvas />, document.body); }\n<>{done && <Confetti />}</>`,
    // Ariakit's `Select` is the button.
    `import { Select, SelectPopover } from "@ariakit/react";\n<>{hasOptions && <Select />}</>`,
    // A home-made dialog with a trigger in a nested div.
    `function Confirm({ children }) { const [open, setOpen] = useState(true); return <div role="dialog">{children}</div>; }\n<>{canDelete && <Confirm><div><ConfirmTrigger /></div></Confirm>}</>`,
    `function Panel() { return <div aria-modal="false" />; }\n<>{open && <Panel />}</>`,
    `import { Combobox } from "@base-ui-components/react/combobox";\nfunction TagPicker() { return <Combobox.Root><Combobox.Input /><Combobox.Popup /></Combobox.Root>; }\n<>{canTag && <TagPicker />}</>`,
    `import { Tooltip } from "@radix-ui/themes";\nfunction Hint({ children }) { return <Tooltip content="Help">{children}</Tooltip>; }\n<>{showHint && <Hint><Icon /></Hint>}</>`,
    // The dialog's trigger inside another overlay (shadcn).
    `<>{canEdit && <Dialog><Tooltip><TooltipTrigger asChild><DialogTrigger asChild><Button /></DialogTrigger></TooltipTrigger></Tooltip><DialogContent /></Dialog>}</>`,
    `<>{canEdit && <Dialog><DropdownMenu><DropdownMenuContent><DialogTrigger asChild><DropdownMenuItem /></DialogTrigger></DropdownMenuContent></DropdownMenu><DialogContent /></Dialog>}</>`,
    // Named like an overlay, with the button that opens it next to it.
    radix +
      `function EditUserDialog() { const [open, setOpen] = useState(false); return <><Button onClick={() => setOpen(true)} /><Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Content /></Dialog.Root></>; }\n<>{canEdit && <EditUserDialog />}</>`,
    // React Aria's `Menu` is the list inside a popover.
    `import { Menu, Popover } from "react-aria-components";\n<Popover>{items.length > 0 && <Menu items={items} />}</Popover>`,
    // Triggers recognized by origin in another module.
    { filename, code: radix + `import { OpenButton } from "./overlays/primitive-trigger";\n<>{canEdit && <Dialog.Root><OpenButton /><Dialog.Content /></Dialog.Root>}</>` },
    // Content next to a controlled overlay: a page or a button, not an overlay.
    radix + `function UsersPage() { return <><UsersTable /><Dialog.Root open={editing}><Dialog.Content /></Dialog.Root></>; }\n<>{loaded && <UsersPage />}</>`,
    // Opened through the component's own state.
    radix +
      `function EditUserButton() { const [open, setOpen] = useState(false); return <Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Content /></Dialog.Root>; }\n<>{canEdit && <EditUserButton />}</>`,
    // Pages and forms that contain a controlled overlay somewhere aren't overlays themselves.
    radix +
      `function SettingsPage() { return <div><Dialog.Root open={confirming} onOpenChange={setConfirming}><Dialog.Content /></Dialog.Root></div>; }\n<>{loaded && <SettingsPage />}</>`,
    radix + `function EditForm({ isEditing }) {\n  if (!isEditing) return null;\n  return <form><Dialog.Root open={confirming}><Dialog.Content /></Dialog.Root></form>;\n}`,
    // Early return before a local component that only looks like an overlay.
    `function Row({ isOpen }) { if (!isOpen) return null; return <HoverCard />; }\nfunction HoverCard() { return <div />; }`,
    // Component containing a Tooltip inside `.map()` or render callback is NOT an overlay root.
    `function Toolbar({ items }) { return <div>{items.map((item) => <Tooltip key={item.id} content={item.label}><button>{item.label}</button></Tooltip>)}</div>; }\n<>{showToolbar && <Toolbar items={items} />}</>`,
    radix +
      `function ActionBar({ items }) { return <div>{items.map((i) => <Dialog.Root key={i.id}><Dialog.Trigger>Open</Dialog.Trigger><Dialog.Content /></Dialog.Root>)}</div>; }\n<>{showBar && <ActionBar items={items} />}</>`,
    // Self-triggered Tooltip wrapper (trigger as children) directly or wrapped in a component.
    `{hasWarning && <Tooltip content="Needs attention"><WarningIcon /></Tooltip>}`,
    `{collapsed ? <Tooltip label="Home"><NavItem /></Tooltip> : <NavItem />}`,
    `function CopyButton() { return <Tooltip content="Copy"><button>Copy</button></Tooltip>; }\n<>{canCopy && <CopyButton />}</>`,
    `function HelpIcon() { return <Tooltip><button>?</button></Tooltip>; }\n<>{showHelp && <HelpIcon />}</>`,
    // Already controlled via a dynamic `open={...}` prop unrelated to the outer guard (feature/permission/data gating).
    `{canEdit && <EditDialog open={open} onOpenChange={setOpen} />}`,
    `{user && <EditUserDialog open={isOpen} onOpenChange={setIsOpen} user={user} />}`,
    `{isAdmin ? <SettingsDialog open={dialogOpen} onOpenChange={setDialogOpen} /> : null}`,
    `{props.canEdit && <EditDialog open={props.open} onOpenChange={props.onOpenChange} />}`,
    `function AdminDialog({ isAdmin, dialogOpen, setDialogOpen }) { if (!isAdmin) return null; return <Dialog open={dialogOpen} onOpenChange={setDialogOpen} />; }`,
    // `open={false}` does not open on mount.
    `{canEdit && <EditDialog open={false} />}`,
  ],
  invalid: [
    {
      code: `function Page() { return <>{open && <ConfirmDialog onConfirm={remove} />}</>; }`,
      errors: [
        {
          messageId: "conditional",
          data: { name: "ConfirmDialog" },
          suggestions: [
            {
              messageId: "useOpen",
              data: { condition: "open" },
              output: `function Page() { return <><ConfirmDialog open={open} onConfirm={remove} /></>; }`,
            },
          ],
        },
      ],
    },
    {
      code: radix + `<div>{showDialog && (<Dialog.Root defaultOpen><Dialog.Content /></Dialog.Root>)}</div>`,
      errors: [{ messageId: "conditional", data: { name: "Dialog.Root" } }],
    },
    {
      // Only the content is conditional: its exit animation is lost too.
      code: radix + `<Dialog.Root open={open}>{open && <Dialog.Content />}</Dialog.Root>`,
      errors: [{ messageId: "conditional", data: { name: "Dialog.Content" }, suggestions: [] }],
    },
    {
      code: `<>{selected ? <EditUserSheet user={selected} /> : null}</>`,
      errors: [{ messageId: "conditional", data: { name: "EditUserSheet" } }],
    },
    {
      code: `<>{a && b && <><Modal /></>}</>`,
      errors: [{ messageId: "conditional", data: { name: "Modal" }, suggestions: [] }],
    },
    {
      code: `const Wrapper = () => isOpen && <AlertDialog />;`,
      errors: [{ messageId: "conditional" }],
    },
    {
      // Early return guarded by the open state.
      code: `function Confirm({ open, onOpenChange }) {\n  if (!open) return null;\n  return <Dialog open={open} onOpenChange={onOpenChange} />;\n}`,
      errors: [{ messageId: "earlyReturn", data: { name: "Dialog" }, line: 2 }],
    },
    {
      code: `const Details = ({ isVisible }) => {\n  if (!isVisible) { return null; }\n  return <Sheet />;\n};`,
      errors: [{ messageId: "earlyReturn", data: { name: "Sheet" } }],
    },
    {
      // Annotated design-system component.
      filename,
      code: `import { Confirm } from "@/design-system";\n<>{deleting && <Confirm />}</>`,
      errors: [
        {
          messageId: "conditional",
          data: { name: "Confirm" },
          suggestions: [{ messageId: "useOpen", data: { condition: "deleting" }, output: `import { Confirm } from "@/design-system";\n<><Confirm open={deleting} /></>` }],
        },
      ],
    },
    {
      code: `<>{open && <Lightbox />}</>`,
      options: [{ overlays: ["Lightbox"] }],
      errors: 1,
    },
    {
      // `overlayPattern` decides by name, even for local components.
      code: `function HoverCard() { return <div />; }\n<>{hovered && <HoverCard />}</>`,
      options: [{ overlayPattern: "^HoverCard$" }],
      errors: [{ messageId: "conditional", data: { name: "HoverCard" } }],
    },
    {
      // A local app component that renders an overlay without its trigger, whatever its name.
      code: radix + `function PumpDetails() { return <Dialog.Root><Dialog.Content /></Dialog.Root>; }\n<>{selected && <PumpDetails />}</>`,
      // It may not take `open`: no quick-fix.
      errors: [{ messageId: "conditional", data: { name: "PumpDetails" }, suggestions: [] }],
    },
    {
      // Imported app wrapper resolving to shadcn-style wrappers around Radix.
      filename,
      code: `import { PumpDetails } from "./overlays";\n<>{selected ? <PumpDetails id={selected} /> : null}</>`,
      errors: [{ messageId: "conditional", data: { name: "PumpDetails" } }],
    },
    {
      // shadcn-style `Dialog = DialogPrimitive.Root`.
      filename,
      code: `import { Dialog, DialogContent } from "./overlays/dialog";\n<>{editing && <Dialog><DialogContent /></Dialog>}</>`,
      errors: [{ messageId: "conditional", data: { name: "Dialog" } }],
    },
    {
      code: radix + `function Panel() { return <Dialog.Root><Dialog.Content /></Dialog.Root>; }\nconst Details = memo(Panel);\n<>{selected && <Details />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Details" } }],
    },
    {
      // A trigger of another overlay inside the content doesn't open this one.
      code:
        radix +
        `import { Select } from "radix-ui";\nfunction PumpDetails() { return <Dialog.Root><Dialog.Content><Select.Root><Select.Trigger /><Select.Content /></Select.Root></Dialog.Content></Dialog.Root>; }\n<>{selected && <PumpDetails />}</>`,
      errors: [{ messageId: "conditional", data: { name: "PumpDetails" } }],
    },
    {
      code: radix + `<>{selected && <Dialog.Root><Dialog.Content><Popover.Root><Popover.Trigger /></Popover.Root></Dialog.Content></Dialog.Root>}</>`,
      errors: [{ messageId: "conditional", data: { name: "Dialog.Root" } }],
    },
    {
      // The trigger of a nested dialog doesn't open the outer one.
      code: radix + `<>{selected && <Dialog.Root><Dialog.Content><Dialog.Root><Dialog.Trigger>Delete</Dialog.Trigger><Dialog.Content /></Dialog.Root></Dialog.Content></Dialog.Root>}</>`,
      errors: [{ messageId: "conditional", data: { name: "Dialog.Root" } }],
    },
    {
      code: radix + `<>{open && <Dialog.Root><Dialog.Content /></Dialog.Root>}</>`,
      options: [{ overlayPattern: "^Dialog\\.Root$" }],
      errors: [{ messageId: "conditional", data: { name: "Dialog.Root" } }],
    },
    {
      // A local value derived from props isn't the component's own state.
      code: radix + `function PumpDetails({ pump }) { const open = pump != null; return <Dialog.Root open={open}><Dialog.Content /></Dialog.Root>; }\n<>{selected && <PumpDetails pump={selected} />}</>`,
      errors: [{ messageId: "conditional", data: { name: "PumpDetails" } }],
    },
    {
      // A bare `Root` has no kind of its own: a plain `Button` isn't its trigger.
      code: `import { Root, Content } from "@radix-ui/react-dialog";\n<>{open && <Root><Content><Button>Save</Button></Content></Root>}</>`,
      errors: [{ messageId: "conditional", data: { name: "Root" } }],
    },
    {
      code: radix + `function Edit({ id }) { return <React.Fragment key={id}><Dialog.Root><Dialog.Content /></Dialog.Root></React.Fragment>; }\n<>{selected && <Edit id={selected} />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Edit" } }],
    },
    {
      // Behind a transition.
      code: `import { Dialog, Transition } from "@headlessui/react";\nfunction Edit() { return <Transition show={open}><Dialog onClose={close} /></Transition>; }\n<>{selected && <Edit />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Edit" } }],
    },
    {
      // Own state that starts open: it opens because the parent mounts it.
      code: radix + `function Edit() { const [open, setOpen] = useState(true); return <Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Content /></Dialog.Root>; }\n<>{selected && <Edit />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Edit" } }],
    },
    {
      code: radix + `function Edit({ user }) { const [open, setOpen] = useState(!!user); return <Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Content /></Dialog.Root>; }\n<>{selected && <Edit user={selected} />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Edit" } }],
    },
    {
      // Own state that isn't what opens it.
      code: radix + `function EditDialog({ open }) { const [saving] = useState(false); return <Dialog.Root open={open || saving}><Dialog.Content /></Dialog.Root>; }\n<>{selected && <EditDialog open />}</>`,
      errors: [{ messageId: "conditional", data: { name: "EditDialog" } }],
    },
    {
      // Opened by an effect on mount.
      code: radix + `function Edit() { const [open, setOpen] = useState(false); useEffect(() => setOpen(true), []); return <Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Content /></Dialog.Root>; }\n<>{selected && <Edit />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Edit" } }],
    },
    {
      // A dialog's footer button isn't its trigger.
      code: `<>{open && <Dialog><DialogContent><DialogButton>Save</DialogButton></DialogContent></Dialog>}</>`,
      errors: [{ messageId: "conditional", data: { name: "Dialog" } }],
    },
    {
      // A store hook is opened from outside.
      code: radix + `function CartDrawer() { const { open } = useCartDrawerState(); return <Dialog.Root open={open}><Dialog.Content /></Dialog.Root>; }\n<>{hasItems && <CartDrawer />}</>`,
      errors: [{ messageId: "conditional", data: { name: "CartDrawer" } }],
    },
    {
      // A select inside an overlay whose source can't be seen doesn't open it.
      code: `import * as Dialog from "@/ui/dialog";\n<>{editing && <Dialog.Root><Dialog.Content><Select.Trigger /></Dialog.Content></Dialog.Root>}</>`,
      errors: [{ messageId: "conditional", data: { name: "Dialog.Root" } }],
    },
    {
      // A nested wrapper around the same primitive brings its own trigger.
      code: `import * as DialogPrimitive from "@radix-ui/react-dialog";\nconst Dialog = DialogPrimitive.Root;\nconst Sheet = DialogPrimitive.Root;\nconst SheetTrigger = DialogPrimitive.Trigger;\n<>{selected && <Dialog><DialogPrimitive.Content><Sheet><SheetTrigger /></Sheet></DialogPrimitive.Content></Dialog>}</>`,
      errors: [{ messageId: "conditional", data: { name: "Dialog" } }],
    },
    {
      // Other wrapping calls go by name.
      code: `function EditUserForm() { return <form />; }\nconst EditUserDialog = withModal(EditUserForm);\n<>{open && <EditUserDialog />}</>`,
      errors: [{ messageId: "conditional", data: { name: "EditUserDialog" } }],
    },
    {
      // Home-made overlays.
      code: `function ConfirmModal({ children }) { return createPortal(children, document.body); }\n<>{open && <ConfirmModal />}</>`,
      errors: [{ messageId: "conditional", data: { name: "ConfirmModal" } }],
    },
    {
      code: `function Lightbox({ open }) { return open && createPortal(<div role="dialog" />, document.body); }\n<>{show && <Lightbox open />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Lightbox" } }],
    },
    {
      code: `function Confirm() { return <div role="dialog" aria-modal="true" />; }\n<>{open && <Confirm />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Confirm" } }],
    },
    {
      code: radix + `function Edit() { const [open, setOpen] = useState(false); useEffect(() => { requestAnimationFrame(() => setOpen(true)); }, []); return <Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Content /></Dialog.Root>; }\n<>{user && <Edit />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Edit" } }],
    },
    {
      // A tabs trigger from a package inside the dialog doesn't open it.
      code: radix + `import { TabsTrigger } from "@acme/ui";\n<>{selected && <Dialog.Root><Dialog.Content><TabsTrigger /></Dialog.Content></Dialog.Root>}</>`,
      errors: [{ messageId: "conditional", data: { name: "Dialog.Root" } }],
    },
    {
      code: `import { SelectPopover } from "@ariakit/react";\n<>{open && <SelectPopover />}</>`,
      errors: [{ messageId: "conditional", data: { name: "SelectPopover" } }],
    },
    {
      code: `import { Hovercard } from "@ariakit/react";\n<>{open && <Hovercard />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Hovercard" } }],
    },
    {
      // A delete confirmation inside an edit dialog has its own trigger.
      code: radix + `import { AlertDialog, AlertDialogTrigger } from "@acme/ui";\n<>{editing && <Dialog.Root><Dialog.Content><AlertDialog><AlertDialogTrigger>Delete</AlertDialogTrigger></AlertDialog></Dialog.Content></Dialog.Root>}</>`,
      errors: [{ messageId: "conditional", data: { name: "Dialog.Root" } }],
    },
    {
      // A custom `overlayPattern` also matches library names under another local name.
      code: `import * as DialogPrimitive from "@radix-ui/react-dialog";\n<>{open && <DialogPrimitive.Root />}</>`,
      options: [{ overlayPattern: "^Dialog\\.Root$" }],
      errors: [{ messageId: "conditional", data: { name: "DialogPrimitive.Root" } }],
    },
    {
      // Named like an overlay and rendering one in a shape that isn't followed.
      code: radix + `function ConfirmDialog() { const content = <Dialog.Root><Dialog.Content /></Dialog.Root>; return content; }\n<>{open && <ConfirmDialog />}</>`,
      errors: [{ messageId: "conditional", data: { name: "ConfirmDialog" } }],
    },
    {
      // Opened from outside through a ref.
      code: radix + `function Edit({ ref }) { const [open, setOpen] = useState(false); useImperativeHandle(ref, () => ({ show: () => setOpen(true) })); return <Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Content /></Dialog.Root>; }\n<>{selected && <Edit />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Edit" } }],
    },
    {
      // Parts of `Object.assign(Root, { Content })` go by their written name.
      code: `function DialogRoot(props) { return <div {...props} />; }\nconst Dialog = Object.assign(DialogRoot, { Content: DialogContent });\n<>{open && <Dialog.Content />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Dialog.Content" } }],
    },
    {
      // A nested dialog under another local name doesn't open the outer one.
      code: `import * as DialogPrimitive from "@radix-ui/react-dialog";\nimport { Dialog, DialogTrigger } from "radix-ui";\n<>{x && <DialogPrimitive.Root><DialogPrimitive.Content><Dialog.Root><Dialog.Trigger /></Dialog.Root></DialogPrimitive.Content></DialogPrimitive.Root>}</>`,
      errors: [{ messageId: "conditional", data: { name: "DialogPrimitive.Root" } }],
    },
    {
      // Behind a provider.
      code: radix + `function EditUserSheet({ form }) { return <FormProvider {...form}><Dialog.Root><Dialog.Content /></Dialog.Root></FormProvider>; }\n<>{selected && <EditUserSheet />}</>`,
      errors: [{ messageId: "conditional", data: { name: "EditUserSheet" } }],
    },
    {
      // Parts of a local compound object: not followed, so the name decides.
      code: `const Dialog = { Root: DialogRoot, Content: DialogContent };\n<>{open && <Dialog.Root />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Dialog.Root" } }],
    },
    {
      // Lazily loaded: the source isn't visible, so the name decides.
      code: `const ConfirmDialog = lazy(() => import("./confirm-dialog"));\n<>{open && <ConfirmDialog />}</>`,
      errors: [{ messageId: "conditional", data: { name: "ConfirmDialog" } }],
    },
    {
      // `export default memo(Details)`.
      filename,
      code: `import Details from "./overlays/memo-details";\n<>{selected && <Details />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Details" } }],
    },
    {
      // Library parts by origin, also under names the name pattern doesn't know.
      code: `import { Menu } from "@base-ui-components/react/menu";\n<>{open && <Menu.Root><Menu.Popup /></Menu.Root>}</>`,
      errors: [{ messageId: "conditional", data: { name: "Menu.Root" } }],
    },
    {
      code: `import * as PopoverPrimitive from "@radix-ui/react-popover";\n<PopoverPrimitive.Root open={open}>{open && <PopoverPrimitive.Content />}</PopoverPrimitive.Root>`,
      errors: [{ messageId: "conditional", data: { name: "PopoverPrimitive.Content" } }],
    },
    {
      // A local wrapper around a library overlay with an early return on open state.
      code: radix + `function Details({ open }) {\n  if (!open) return null;\n  return <Panel open={open} />;\n}\nfunction Panel(props) { return <Dialog.Root {...props}><Dialog.Content /></Dialog.Root>; }`,
      errors: [{ messageId: "earlyReturn", data: { name: "Panel" }, line: 3 }],
    },
    {
      // Nested fragments around the overlay.
      code: radix + `function Details() { return <><><Dialog.Root><Dialog.Content /></Dialog.Root></></>; }\n<>{open && <Details />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Details" } }],
    },
    {
      // One branch brings a trigger, another is opened on mount.
      code:
        radix +
        `function ConfirmDialog({ mode, open }) { if (mode === "menu") return <Dialog.Root><Dialog.Trigger /><Dialog.Content /></Dialog.Root>; return <Dialog.Root open={open}><Dialog.Content /></Dialog.Root>; }\n<>{selected && <ConfirmDialog open />}</>`,
      errors: [{ messageId: "conditional", data: { name: "ConfirmDialog" } }],
    },
    {
      // Opened on mount through a local helper.
      code: radix + `function Edit() { const [open, setOpen] = useState(false); const show = () => setOpen(true); useEffect(() => { show(); }, []); return <Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Content /></Dialog.Root>; }\n<>{selected && <Edit />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Edit" } }],
    },
    {
      code: radix + `function Edit() { const [open, setOpen] = useState(false); const show = () => setOpen(true); useEffect(() => show(), []); return <Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Content /></Dialog.Root>; }\n<>{selected && <Edit />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Edit" } }],
    },
    {
      code: radix + `function Edit() { const [open, setOpen] = useState(false); useEffect(() => requestAnimationFrame(() => setOpen(true)), []); return <Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Content /></Dialog.Root>; }\n<>{selected && <Edit />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Edit" } }],
    },
    {
      code: radix + `function Edit() { const [open, setOpen] = useState(false); const show = useCallback(() => setOpen(true), []); useEffect(show, []); return <Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Content /></Dialog.Root>; }\n<>{selected && <Edit />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Edit" } }],
    },
    {
      code: radix + `function Edit() { const [open, setOpen] = useState(false); function show() { reveal(); } function reveal() { show(); setOpen(true); } useEffect(() => { show(); }, []); return <Dialog.Root open={open} onOpenChange={setOpen}><Dialog.Content /></Dialog.Root>; }\n<>{selected && <Edit />}</>`,
      errors: [{ messageId: "conditional", data: { name: "Edit" } }],
    },
    {
      // Guard condition IS the same state passed to `open={...}`: closing still unmounts before exit animation.
      code: `<>{open && <EditDialog open={open} onOpenChange={setOpen} />}</>`,
      errors: [{ messageId: "conditional", data: { name: "EditDialog" } }],
    },
    {
      code: `<>{selected && <EditDialog open={!!selected} onOpenChange={() => setSelected(null)} />}</>`,
      errors: [{ messageId: "conditional", data: { name: "EditDialog" } }],
    },
    {
      code: `<>{props.open && <EditDialog open={props.open} onOpenChange={props.onOpenChange} />}</>`,
      errors: [{ messageId: "conditional", data: { name: "EditDialog" } }],
    },
    {
      // Tooltip explicitly opened on mount or conditional content part is still reported.
      code: `import * as Tooltip from "@radix-ui/react-tooltip";\n<>{open && <Tooltip.Root defaultOpen><Tooltip.Content>Hi</Tooltip.Content></Tooltip.Root>}</>`,
      errors: [{ messageId: "conditional", data: { name: "Tooltip.Root" } }],
    },
    {
      code: `import * as Tooltip from "@radix-ui/react-tooltip";\n<Tooltip.Root open={open}>{open && <Tooltip.Content>Hi</Tooltip.Content>}</Tooltip.Root>`,
      errors: [{ messageId: "conditional", data: { name: "Tooltip.Content" } }],
    },
  ],
});
