import rule from "../src/rules/dropdown-scroll-padding.ts";
import { ruleTester } from "./rule-tester.ts";

const stylex = `import * as stylex from "@stylexjs/stylex";\n`;

ruleTester.run("dropdown-scroll-padding", rule, {
  valid: [
    `<Select.Content className="max-h-64 overflow-y-auto p-1 scroll-py-1" />`,
    `<Select.Content className="max-h-64 overflow-y-auto py-1 scroll-p-1" />`,
    // Doesn't scroll, or has no block padding.
    `<Select.Content className="p-1" />`,
    `<Select.Content className="overflow-y-auto px-2" />`,
    `<Select.Content className="overflow-y-auto p-0" />`,
    // Not a dropdown.
    `<div className="max-h-64 overflow-y-auto p-4" />`,
    `<Dialog.Content className="overflow-y-auto p-6" />`,
    `<Dialog.Content><div className="overflow-y-auto p-6" /></Dialog.Content>`,
    // Popovers without items: text, forms behind components that aren't visible here, generic wrappers.
    `<Popover.Content><div className="max-h-60 overflow-y-auto p-1" /></Popover.Content>`,
    `<PopoverContent className="w-80 overflow-y-auto p-3"><p>Text</p><GuideLines /></PopoverContent>`,
    `<PopoverContent><div className="overflow-y-auto p-3"><ProjectTeamSection /></div></PopoverContent>`,
    `<PopoverContent className="overflow-y-auto p-3"><a>No href</a><input type="hidden" /></PopoverContent>`,
    `function PopoverContent({ children }) { return <Popup className="max-h-80 overflow-y-auto p-2">{children}</Popup>; }`,
    // A menu inside a popover is a list, items or not.
    `<Popover.Content><Menu.Popup className="overflow-y-auto p-1 scroll-py-1" /></Popover.Content>`,
    // Content padding: several children are items with their own padding, not a wrapper.
    `<Select.Content className="overflow-y-auto"><div className="py-2" /><div className="py-2" /></Select.Content>`,
    `<Select.Content className="overflow-y-auto *:py-2"><Select.Item /><Select.Item /></Select.Content>`,
    `<Select.Content className="overflow-y-auto *:py-2">{items.map((item) => <Select.Item key={item} />)}</Select.Content>`,
    `<Select.Content className="overflow-y-auto **:py-2">{items.map((item) => <Select.Item key={item} />)}</Select.Content>`,
    `<ul role="listbox" className="overflow-y-auto [&_li]:py-2">{items.map((item) => <li key={item} />)}</ul>`,
    `<Select.Content className="overflow-y-auto [&_li]:py-2"><ul>{items.map((item) => <li key={item} />)}</ul></Select.Content>`,
    `<Select.Content className="overflow-y-auto [&~div]:py-2"><div>{children}</div></Select.Content>`,
    `<ul role="listbox" className="overflow-y-auto"><li role="option" className="py-2" /></ul>`,
    `<Select.Content className="overflow-y-auto *:py-2"><Select.Item /></Select.Content>`,
    `<Select.Content className="overflow-y-auto [&>li]:py-2"><ul>{children}</ul></Select.Content>`,
    `<Menu.Popup className="overflow-y-auto **:data-[slot=menu-item-content]:py-2">{items.map((item) => <Menu.Item key={item} />)}</Menu.Popup>`,
    `<Select.Content><ScrollArea className="**:data-[slot=scroll-area-content]:p-1" viewportClassName="scroll-py-1">{children}</ScrollArea></Select.Content>`,
    // A close button is no item.
    `<Select.Content className="[&[data-open]~div]:overflow-y-auto [&:hover+div]:p-1" />`,
    `<Select.Content className="overflow-y-auto **:[&_.spinner]:p-1">{items.map((item) => <div key={item} />)}</Select.Content>`,
    `<Select.Content className="overflow-y-auto [&[data-state=open]_li]:p-1">{items.map((item) => <li key={item} />)}</Select.Content>`,
    `<Select.Content><ScrollArea className="**:data-[slot=scroll-area-content]:p-1 [&>div]:scroll-py-1">{children}</ScrollArea></Select.Content>`,
    `<PopoverContent className="overflow-y-auto p-3"><p>Text</p><PopoverClose asChild><button>{closeIcon}</button></PopoverClose></PopoverContent>`,
    `<Select.Content className="overflow-y-auto hover:*:p-1 first:*:p-1"><div>{children}</div></Select.Content>`,
    `<Select.Content className="overflow-y-auto *:*:p-1"><div>{children}</div></Select.Content>`,
    `<Select.Content className="overflow-y-auto *:[&_li]:p-1 *:[&:hover]:p-1"><div>{children}</div></Select.Content>`,
    `<Select.Content><ScrollArea className="*:hover:p-1">{children}</ScrollArea></Select.Content>`,
    `<PopoverContent className="overflow-y-auto p-3"><p contentEditable={false}>Text</p></PopoverContent>`,
    `<Select.Content className="overflow-y-auto"><div className="hover:py-2">{children}</div></Select.Content>`,
    `<Select.Content className="overflow-y-auto *:first:pt-1"><div>{children}</div></Select.Content>`,
    `<PopoverContent className="overflow-y-auto p-3"><p>Text</p><PopoverClose asChild><Button size="icon"><X /><span className="sr-only">Close</span></Button></PopoverClose></PopoverContent>`,
    `<PopoverContent className="overflow-y-auto p-3"><p>Text</p><button aria-label="Close popover"><X /></button></PopoverContent>`,
    `<Select.Content className="overflow-y-auto *:before:p-1"><div>{children}</div></Select.Content>`,
    `function XButton() { return <button><XIcon /></button>; }\n<PopoverContent className="overflow-y-auto p-2"><p>Text</p><PopoverClose asChild><XButton /></PopoverClose></PopoverContent>`,
    `<PopoverContent className="overflow-y-auto p-2"><div tabIndex={-1}>Long help text</div></PopoverContent>`,
    `<Select.Content className="overflow-y-auto"><div className="before:py-2">{children}</div></Select.Content>`,
    `<Menu><MenuItemPopover className="overflow-y-auto p-1">text</MenuItemPopover></Menu>`,
    `<Select.Content><ScrollArea className="*:md:p-1 *:md:scroll-py-1">{children}</ScrollArea></Select.Content>`,
    `function MenuItemPopover() { return <div className="overflow-y-auto p-3"><p>Help</p></div>; }`,
    `<ul role="menu"><li role="menuitem"><PopoverContent className="overflow-y-auto p-3"><p>Help</p></PopoverContent></li></ul>`,
    `<Select.Content className="overflow-y-auto"><div style={{ overflowY: "auto", padding: 4, scrollPaddingBlock: 4 }}>{children}</div></Select.Content>`,
    `<Select.Content><ScrollArea.ScrollBar className="p-1" /></Select.Content>`,
    { code: `<Select.Content tw="overflow-y-auto p-1" className="scroll-py-1" />`, options: [{ attributes: ["className", "tw"] }] },
    `function MenuItemHelp() { return <PopoverContent className="overflow-y-auto p-3"><p>Help</p></PopoverContent>; }`,
    `<PopoverContent><CarouselViewport className="p-2"><button /></CarouselViewport></PopoverContent>`,
    `<PopoverContent className="overflow-y-auto p-3"><p>Text</p><PopoverClose asChild><Button size="icon"><XIcon /></Button></PopoverClose></PopoverContent>`,
    `<Menubar><Menu.Item><PopoverContent className="overflow-y-auto p-3"><p>Help</p></PopoverContent></Menu.Item></Menubar>`,
    `<NavigationMenu.Viewport className="p-2" />`,
    `<Select.Content className="overflow-y-auto"><Select.Viewport className="p-1 scroll-py-1">{children}</Select.Viewport></Select.Content>`,
    `<Select.Content><ScrollArea className="**:data-[slot=scroll-area-content]:p-1 **:scroll-py-1">{children}</ScrollArea></Select.Content>`,
    // Icons are no items or lists.
    `import { Menu, ExternalLink } from "lucide-react";\n<PopoverContent className="overflow-y-auto p-3"><Menu /><ExternalLink /><MenuIcon /><p>Text</p></PopoverContent>`,
    // A wrapper that scrolls itself is reported on its own, not on the outer element.
    {
      code: `<Select.Content className="overflow-y-auto"><div className="overflow-y-auto p-1 scroll-py-1">{children}</div></Select.Content>`,
    },
    `function DialogBody() { return <PopoverContent className="overflow-y-auto p-1">{children}</PopoverContent>; }`,
    `<Select.Content className="overflow-y-auto [&_~_.content]:p-1">{children}</Select.Content>`,
    { code: `<Combobox inputClassName="py-2" listClassName="overflow-y-auto" />`, options: [{ attributes: ["inputClassName", "listClassName"] }] },
    `<PopoverContent className="overflow-y-auto p-3"><p>Text</p><Button onClick={() => setOpen(false)}>Close</Button></PopoverContent>`,
    `<Select.Content className="overflow-y-auto [&_>_div]:p-1">{items.map((item) => <div key={item} />)}</Select.Content>`,
    `<PopoverContent className="overflow-y-auto p-3"><p>Text</p><PopoverClose render={<Button>Close</Button>} /></PopoverContent>`,
    `<PopoverContent className="overflow-y-auto p-3"><p>Text</p><button aria-label="Close" /></PopoverContent>`,
    // Other class attributes style other parts.
    { code: `<Combobox inputClassName="py-2" listClassName="overflow-y-auto" />`, options: [{ attributes: ["className", "inputClassName", "listClassName"] }] },
    // The scroll container's own `tabIndex` (keyboard scrolling) is no item.
    `<Popover.Content><div className="overflow-y-auto p-3" tabIndex={0}><p>Text</p></div></Popover.Content>`,
    `<Select.Content className="overflow-y-auto scroll-py-1"><div className="p-1">{children}</div></Select.Content>`,
    // Scroll areas: padding on the root is outside the viewport; scroll padding in any class attribute counts.
    `<Select.Content><ScrollArea className="max-h-60 p-1">{children}</ScrollArea></Select.Content>`,
    {
      code: `<Select.Content><ScrollArea className="**:data-[slot=scroll-area-content]:p-1 **:data-[slot=scroll-area-viewport]:scroll-py-1">{children}</ScrollArea></Select.Content>`,
    },
    {
      code: `<Select.Content><ScrollArea className="**:data-[slot=scroll-area-content]:p-1" viewportClassName="scroll-py-1">{children}</ScrollArea></Select.Content>`,
      options: [{ attributes: ["className", "viewportClassName"] }],
    },
    // Styles.
    `<Combobox.List style={{ overflowY: "auto", paddingBlock: 4, scrollPaddingBlock: 4 }} />`,
    stylex + `const styles = stylex.create({ list: { overflowY: "auto", padding: 4, scrollPaddingBlock: 4 } });\n<Select.Viewport {...stylex.props(styles.list)} />`,
  ],
  invalid: [
    {
      code: `<Select.Content className="max-h-64 overflow-y-auto p-1" />`,
      output: `<Select.Content className="max-h-64 overflow-y-auto p-1 scroll-py-1" />`,
      errors: [{ messageId: "missing", data: { name: "Select.Content", padding: "p-1", replacement: "scroll-py-1" } }],
    },
    {
      code: `<DropdownMenu.Content className="overflow-auto pt-1 md:pb-2" />`,
      output: `<DropdownMenu.Content className="overflow-auto pt-1 md:pb-2 scroll-pt-1 md:scroll-pb-2" />`,
      errors: [{ messageId: "missing", data: { name: "DropdownMenu.Content", padding: "pt-1 md:pb-2", replacement: "scroll-pt-1 md:scroll-pb-2" } }],
    },
    // By role, cmdk list and enclosing component.
    { code: `<ul role="listbox" className="overflow-y-auto py-1" />`, output: `<ul role="listbox" className="overflow-y-auto py-1 scroll-py-1" />`, errors: 1 },
    { code: `<CommandList className="overflow-y-auto p-1" />`, output: `<CommandList className="overflow-y-auto p-1 scroll-py-1" />`, errors: 1 },
    {
      code: `function SelectContent() { return <div className={cn("overflow-y-auto p-1", open && "block")} />; }`,
      errors: [{ messageId: "missing", data: { name: "div", padding: "p-1", replacement: "scroll-py-1" } }],
    },
    // Popover with items: options, menu items, focusable elements, item components, local components rendering them.
    {
      code: `<Popover.Content><div className="max-h-60 overflow-y-auto p-1"><div role="option">A</div></div></Popover.Content>`,
      output: `<Popover.Content><div className="max-h-60 overflow-y-auto p-1 scroll-py-1"><div role="option">A</div></div></Popover.Content>`,
      errors: 1,
    },
    ...[
      `{items.map((item) => <button key={item}>{item}</button>)}`,
      `<span role="menuitemcheckbox" />`,
      `<Command.Item />`,
      `<a href="/x">x</a>`,
      `<div tabIndex={0} />`,
      `<motion.button />`,
    ].map((children) => ({
      code: `<PopoverContent className="overflow-y-auto p-2">${children}</PopoverContent>`,
      output: `<PopoverContent className="overflow-y-auto p-2 scroll-py-2">${children}</PopoverContent>`,
      errors: 1,
    })),
    {
      code: `function Entry() { return <li><button type="button" /></li>; }\n<Popover.Content><ul className="overflow-y-auto p-1"><Entry /><Entry /></ul></Popover.Content>`,
      output: `function Entry() { return <li><button type="button" /></li>; }\n<Popover.Content><ul className="overflow-y-auto p-1 scroll-py-1"><Entry /><Entry /></ul></Popover.Content>`,
      errors: 1,
    },
    {
      code: `const Entry = React.forwardRef((props, ref) => <button ref={ref} {...props} />);\n<PopoverContent className="overflow-y-auto p-2"><Entry /></PopoverContent>`,
      output: `const Entry = React.forwardRef((props, ref) => <button ref={ref} {...props} />);\n<PopoverContent className="overflow-y-auto p-2 scroll-py-2"><Entry /></PopoverContent>`,
      errors: 1,
    },
    // Scroll padding for the viewport's children isn't on the viewport.
    {
      code: `<Select.Content><ScrollArea className="**:data-[slot=scroll-area-content]:p-1" viewportClassName="*:scroll-py-1">{children}</ScrollArea></Select.Content>`,
      options: [{ attributes: ["className", "viewportClassName"] }],
      output: `<Select.Content><ScrollArea className="**:data-[slot=scroll-area-content]:p-1" viewportClassName="*:scroll-py-1 scroll-py-1">{children}</ScrollArea></Select.Content>`,
      errors: [{ messageId: "missingViewport" }],
    },
    // Padding on the content of the scrolling element.
    // Scroll padding for the children isn't on the scroll container.
    {
      code: `<Select.Content className="overflow-y-auto p-1 *:scroll-py-1" />`,
      output: `<Select.Content className="overflow-y-auto p-1 *:scroll-py-1 scroll-py-1" />`,
      errors: 1,
    },
    {
      code: `<Select.Content className="max-h-64 overflow-y-auto"><div className="p-1">{children}</div></Select.Content>`,
      output: `<Select.Content className="max-h-64 overflow-y-auto scroll-py-1"><div className="p-1">{children}</div></Select.Content>`,
      errors: [{ messageId: "missingContent", data: { name: "Select.Content", padding: "p-1", replacement: "scroll-py-1" } }],
    },
    {
      code: `<Select.Content className="max-h-64 overflow-y-auto md:*:py-2"><div>{children}</div></Select.Content>`,
      output: `<Select.Content className="max-h-64 overflow-y-auto md:*:py-2 md:scroll-py-2"><div>{children}</div></Select.Content>`,
      errors: [{ messageId: "missingContent", data: { name: "Select.Content", padding: "md:*:py-2", replacement: "md:scroll-py-2" } }],
    },
    {
      code: `<Select.Content className="overflow-y-auto *:data-open:md:py-2"><div>{children}</div></Select.Content>`,
      output: `<Select.Content className="overflow-y-auto *:data-open:md:py-2 md:scroll-py-2"><div>{children}</div></Select.Content>`,
      errors: [{ messageId: "missingContent", data: { name: "Select.Content", padding: "*:data-open:md:py-2", replacement: "md:scroll-py-2" } }],
    },
    {
      code: `<Select.Content className="overflow-y-auto [&>div]:p-1"><div>{children}</div></Select.Content>`,
      output: `<Select.Content className="overflow-y-auto [&>div]:p-1 scroll-py-1"><div>{children}</div></Select.Content>`,
      errors: [{ messageId: "missingContent" }],
    },
    {
      code: `<Combobox listClassName="w-full" className="overflow-y-auto p-1" />`,
      options: [{ attributes: ["listClassName", "className"] }],
      output: `<Combobox listClassName="w-full" className="overflow-y-auto p-1 scroll-py-1" />`,
      errors: 1,
    },
    {
      code: `<Select.Content><ScrollArea className="**:data-[slot=scroll-area-content]:p-1 **:data-[slot=scroll-area-content]:scroll-py-1">{children}</ScrollArea></Select.Content>`,
      errors: [{ messageId: "missingViewport" }],
    },
    {
      code: `<Select.Content className="overflow-y-auto">{/* list */}<div className="p-1">{children}</div></Select.Content>`,
      output: `<Select.Content className="overflow-y-auto scroll-py-1">{/* list */}<div className="p-1">{children}</div></Select.Content>`,
      errors: [{ messageId: "missingContent" }],
    },
    {
      code: `<Select.Content><ScrollArea className="**:data-[slot=scroll-area-content]:p-1"><Header /><List /></ScrollArea></Select.Content>`,
      errors: [{ messageId: "missingViewport" }],
    },
    {
      code: `<Select.Content><ScrollArea className="*:p-1">{children}</ScrollArea></Select.Content>`,
      errors: [{ messageId: "missingViewport", data: { name: "ScrollArea", padding: "*:p-1", replacement: "scroll-py-1" } }],
    },
    {
      code: `<PopoverContent className="overflow-y-auto p-2"><div aria-label="Close friends"><button /></div></PopoverContent>`,
      output: `<PopoverContent className="overflow-y-auto p-2 scroll-py-2"><div aria-label="Close friends"><button /></div></PopoverContent>`,
      errors: 1,
    },
    // A popover inside a list is that list; a list inside a popover counts as its items.
    {
      code: `function ComboboxContent({ children }) { return <PopoverContent className="max-h-60 overflow-y-auto p-1">{children}</PopoverContent>; }`,
      output: `function ComboboxContent({ children }) { return <PopoverContent className="max-h-60 overflow-y-auto p-1 scroll-py-1">{children}</PopoverContent>; }`,
      errors: 1,
    },
    {
      code: `<PopoverContent className="overflow-y-auto p-1"><Listbox options={options} /></PopoverContent>`,
      output: `<PopoverContent className="overflow-y-auto p-1 scroll-py-1"><Listbox options={options} /></PopoverContent>`,
      errors: 1,
    },
    {
      code: `<PopoverContent className="overflow-y-auto p-1"><PeoplePicker /></PopoverContent>`,
      options: [{ components: ["PeoplePicker"] }],
      output: `<PopoverContent className="overflow-y-auto p-1 scroll-py-1"><PeoplePicker /></PopoverContent>`,
      errors: 1,
    },
    // Another class attribute for the part that scrolls.
    {
      code: `<Combobox className="w-full" listClassName="max-h-60 overflow-y-auto p-1" />`,
      options: [{ attributes: ["className", "listClassName"] }],
      output: `<Combobox className="w-full" listClassName="max-h-60 overflow-y-auto p-1 scroll-py-1" />`,
      errors: 1,
    },
    {
      code: `<Command.List className="overflow-y-auto"><Command.Group className="p-1">{children}</Command.Group></Command.List>`,
      output: `<Command.List className="overflow-y-auto scroll-py-1"><Command.Group className="p-1">{children}</Command.Group></Command.List>`,
      errors: [{ messageId: "missingContent" }],
    },
    {
      code: `<PopoverContent className="overflow-y-auto p-2"><button title="Dismiss notification" /></PopoverContent>`,
      output: `<PopoverContent className="overflow-y-auto p-2 scroll-py-2"><button title="Dismiss notification" /></PopoverContent>`,
      errors: 1,
    },
    {
      code: `<Select.Content className="overflow-y-auto *:tablet:data-open:py-2"><div>{children}</div></Select.Content>`,
      output: `<Select.Content className="overflow-y-auto *:tablet:data-open:py-2 tablet:scroll-py-2"><div>{children}</div></Select.Content>`,
      errors: [{ messageId: "missingContent" }],
    },
    {
      code: `import { IconButton } from "./icon-button";\n<PopoverContent className="overflow-y-auto p-2">{actions.map((a) => <IconButton key={a} />)}</PopoverContent>`,
      output: `import { IconButton } from "./icon-button";\n<PopoverContent className="overflow-y-auto p-2 scroll-py-2">{actions.map((a) => <IconButton key={a} />)}</PopoverContent>`,
      errors: 1,
    },
    {
      code: `<PopoverContent className="overflow-y-auto p-2"><CloseReasonPicker><button /></CloseReasonPicker></PopoverContent>`,
      output: `<PopoverContent className="overflow-y-auto p-2 scroll-py-2"><CloseReasonPicker><button /></CloseReasonPicker></PopoverContent>`,
      errors: 1,
    },
    {
      code: `<SelectContent viewportClassName="overflow-y-auto p-1" />`,
      options: [{ attributes: ["className", "viewportClassName"] }],
      output: `<SelectContent viewportClassName="overflow-y-auto p-1 scroll-py-1" />`,
      errors: 1,
    },
    {
      code: `<Select.Content className="overflow-y-auto *:[@media(min-width:900px)]:py-2"><div>{children}</div></Select.Content>`,
      output: `<Select.Content className="overflow-y-auto *:[@media(min-width:900px)]:py-2 [@media(min-width:900px)]:scroll-py-2"><div>{children}</div></Select.Content>`,
      errors: 1,
    },
    {
      code: `import { IconButton } from "@/components/ui/icon-button";\n<PopoverContent className="overflow-y-auto p-2">{actions.map((a) => <IconButton key={a} />)}</PopoverContent>`,
      output: `import { IconButton } from "@/components/ui/icon-button";\n<PopoverContent className="overflow-y-auto p-2 scroll-py-2">{actions.map((a) => <IconButton key={a} />)}</PopoverContent>`,
      errors: 1,
    },
    {
      code: `<Select.Content className="overflow-y-auto"><Select.Viewport className="p-1">{children}</Select.Viewport></Select.Content>`,
      output: `<Select.Content className="overflow-y-auto"><Select.Viewport className="p-1 scroll-py-1">{children}</Select.Viewport></Select.Content>`,
      errors: 1,
    },
    {
      code: `<PopoverContent className="overflow-y-auto p-2">{links.map((l) => <PopoverClose asChild key={l}><a href={l}>{l}</a></PopoverClose>)}</PopoverContent>`,
      output: `<PopoverContent className="overflow-y-auto p-2 scroll-py-2">{links.map((l) => <PopoverClose asChild key={l}><a href={l}>{l}</a></PopoverClose>)}</PopoverContent>`,
      errors: 1,
    },
    {
      code: `<Select.Root><Popover.Content className="overflow-y-auto p-1">{children}</Popover.Content></Select.Root>`,
      output: `<Select.Root><Popover.Content className="overflow-y-auto p-1 scroll-py-1">{children}</Popover.Content></Select.Root>`,
      errors: 1,
    },
    {
      code: `<PeoplePicker><PopoverContent className="overflow-y-auto p-1">{children}</PopoverContent></PeoplePicker>`,
      options: [{ components: ["PeoplePicker"] }],
      output: `<PeoplePicker><PopoverContent className="overflow-y-auto p-1 scroll-py-1">{children}</PopoverContent></PeoplePicker>`,
      errors: 1,
    },
    {
      code: `<Select.Content tw="overflow-y-auto" className="p-1" />`,
      options: [{ attributes: ["className", "tw"] }],
      output: `<Select.Content tw="overflow-y-auto" className="p-1 scroll-py-1" />`,
      errors: 1,
    },
    {
      code: `<Select.Content className="overflow-y-auto"><div className="md:data-[state=open]:p-1">{children}</div></Select.Content>`,
      output: `<Select.Content className="overflow-y-auto md:scroll-py-1"><div className="md:data-[state=open]:p-1">{children}</div></Select.Content>`,
      errors: 1,
    },
    {
      code: `<Select><Popover className="overflow-y-auto p-1">{children}</Popover></Select>`,
      output: `<Select><Popover className="overflow-y-auto p-1 scroll-py-1">{children}</Popover></Select>`,
      errors: 1,
    },
    {
      code: `<PopoverContent className="overflow-y-auto p-2"><PopoverClose asChild><a href="/docs"><Icon /><span>Docs</span></a></PopoverClose></PopoverContent>`,
      output: `<PopoverContent className="overflow-y-auto p-2 scroll-py-2"><PopoverClose asChild><a href="/docs"><Icon /><span>Docs</span></a></PopoverClose></PopoverContent>`,
      errors: 1,
    },
    {
      code: `function EntryLink() { return <a href="/x">x</a>; }\n<PopoverContent className="overflow-y-auto p-2"><PopoverClose asChild><EntryLink /></PopoverClose></PopoverContent>`,
      output: `function EntryLink() { return <a href="/x">x</a>; }\n<PopoverContent className="overflow-y-auto p-2 scroll-py-2"><PopoverClose asChild><EntryLink /></PopoverClose></PopoverContent>`,
      errors: 1,
    },
    {
      code: `function EntryLink({ href }) { if (!href) return <span />; return <a href={href}>Docs</a>; }\n<PopoverContent className="overflow-y-auto p-2"><PopoverClose asChild><EntryLink /></PopoverClose></PopoverContent>`,
      output: `function EntryLink({ href }) { if (!href) return <span />; return <a href={href}>Docs</a>; }\n<PopoverContent className="overflow-y-auto p-2 scroll-py-2"><PopoverClose asChild><EntryLink /></PopoverClose></PopoverContent>`,
      errors: 1,
    },
    ...[`<li><a href="/x">Docs</a></li>`, `<><a href="/x">Docs</a></>`].map((rendered) => ({
      code: `function EntryLink() { return ${rendered}; }\n<PopoverContent className="overflow-y-auto p-2"><PopoverClose asChild><EntryLink /></PopoverClose></PopoverContent>`,
      output: `function EntryLink() { return ${rendered}; }\n<PopoverContent className="overflow-y-auto p-2 scroll-py-2"><PopoverClose asChild><EntryLink /></PopoverClose></PopoverContent>`,
      errors: 1,
    })),
    {
      code: `<PopoverContent className="overflow-y-auto p-2"><a href="/onboarding">Done</a></PopoverContent>`,
      output: `<PopoverContent className="overflow-y-auto p-2 scroll-py-2"><a href="/onboarding">Done</a></PopoverContent>`,
      errors: 1,
    },
    {
      code: `function EntryLink() { return <>{open && <a href="/x">Docs</a>}</>; }\n<PopoverContent className="overflow-y-auto p-2"><PopoverClose asChild><EntryLink /></PopoverClose></PopoverContent>`,
      output: `function EntryLink() { return <>{open && <a href="/x">Docs</a>}</>; }\n<PopoverContent className="overflow-y-auto p-2 scroll-py-2"><PopoverClose asChild><EntryLink /></PopoverClose></PopoverContent>`,
      errors: 1,
    },
    {
      code: `function ComboboxField() { return <FormItem><Popover><PopoverContent className="overflow-y-auto p-1">{children}</PopoverContent></Popover></FormItem>; }`,
      output: `function ComboboxField() { return <FormItem><Popover><PopoverContent className="overflow-y-auto p-1 scroll-py-1">{children}</PopoverContent></Popover></FormItem>; }`,
      errors: 1,
    },
    {
      code: `<Select.Content className="overflow-y-auto [&:has(>input)]:p-1" />`,
      output: `<Select.Content className="overflow-y-auto [&:has(>input)]:p-1 [&:has(>input)]:scroll-py-1" />`,
      errors: 1,
    },
    {
      code: `<Select.Content><ScrollArea className="[&>div]:p-1"><A /><B /></ScrollArea></Select.Content>`,
      errors: [{ messageId: "missingViewport", data: { name: "ScrollArea", padding: "[&>div]:p-1", replacement: "scroll-py-1" } }],
    },
    {
      code: `<PopoverContent className="max-h-60 overflow-y-auto p-1"><div role="listbox">{opts.map((o) => <OptionRow key={o} />)}</div></PopoverContent>`,
      output: `<PopoverContent className="max-h-60 overflow-y-auto p-1 scroll-py-1"><div role="listbox">{opts.map((o) => <OptionRow key={o} />)}</div></PopoverContent>`,
      errors: 1,
    },
    // A list role on a popover makes it a list, items visible or not.
    {
      code: `<PopoverContent role="listbox" className="overflow-y-auto p-1">{children}</PopoverContent>`,
      output: `<PopoverContent role="listbox" className="overflow-y-auto p-1 scroll-py-1">{children}</PopoverContent>`,
      errors: 1,
    },
    {
      code: `<Combobox.List style={{ overflowY: "auto" }}><div style={{ paddingBlock: 4 }}>{children}</div></Combobox.List>`,
      errors: [{ messageId: "missingContent", data: { name: "Combobox.List", padding: "paddingBlock: 4", replacement: "scrollPaddingBlock: 4" } }],
    },
    // Scroll areas: the viewport scrolls, content padding through a slot; scroll padding on the root doesn't help.
    {
      code: `<Select.Content><ScrollArea className="scroll-py-1 **:data-[slot=scroll-area-content]:p-1">{children}</ScrollArea></Select.Content>`,
      errors: [{ messageId: "missingViewport" }],
    },
    {
      code: `<Select.Content><ScrollArea className="**:data-[slot=scroll-area-content]:p-1" viewportClassName="h-auto">{children}</ScrollArea></Select.Content>`,
      options: [{ attributes: ["className", "viewportClassName"] }],
      output: `<Select.Content><ScrollArea className="**:data-[slot=scroll-area-content]:p-1" viewportClassName="h-auto scroll-py-1">{children}</ScrollArea></Select.Content>`,
      errors: [{ messageId: "missingViewport" }],
    },
    {
      code: `function SelectPopup() { return <ScrollArea className="max-h-60 **:data-[slot=scroll-area-content]:p-1" viewportClassName="overscroll-contain"><Primitive.List>{children}</Primitive.List></ScrollArea>; }`,
      options: [{ attributes: ["className", "viewportClassName"] }],
      output: `function SelectPopup() { return <ScrollArea className="max-h-60 **:data-[slot=scroll-area-content]:p-1" viewportClassName="overscroll-contain scroll-py-1"><Primitive.List>{children}</Primitive.List></ScrollArea>; }`,
      errors: [{ messageId: "missingViewport", data: { name: "ScrollArea", padding: "**:data-[slot=scroll-area-content]:p-1", replacement: "scroll-py-1" } }],
    },
    {
      code: `<Select.Content><ScrollArea.Viewport className="max-h-60"><ScrollArea.Content className="py-1">{children}</ScrollArea.Content></ScrollArea.Viewport></Select.Content>`,
      output: `<Select.Content><ScrollArea.Viewport className="max-h-60 scroll-py-1"><ScrollArea.Content className="py-1">{children}</ScrollArea.Content></ScrollArea.Viewport></Select.Content>`,
      errors: [{ messageId: "missingContent", data: { name: "ScrollArea.Viewport", padding: "py-1", replacement: "scroll-py-1" } }],
    },
    { code: `<PeoplePicker className="overflow-y-auto p-1" />`, options: [{ components: ["PeoplePicker"] }], output: `<PeoplePicker className="overflow-y-auto p-1 scroll-py-1" />`, errors: 1 },
    // Styles: reported without fix.
    {
      code: `<Combobox.List style={{ overflowY: "auto", padding: "4px 8px" }} />`,
      errors: [{ messageId: "missing", data: { name: "Combobox.List", padding: 'padding: "4px 8px"', replacement: 'scrollPaddingBlock: "4px"' } }],
    },
    {
      code: stylex + `const styles = stylex.create({ list: { overflowY: "auto", paddingBlock: 4 } });\n<Select.Viewport {...stylex.props(styles.list)} />`,
      errors: [{ messageId: "missing", data: { name: "Select.Viewport", padding: "paddingBlock: 4", replacement: "scrollPaddingBlock: 4" } }],
    },
  ],
});
