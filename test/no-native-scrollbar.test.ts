import path from "node:path";
import rule from "../src/rules/no-native-scrollbar.ts";
import { ruleTester } from "./rule-tester.ts";

const stylex = `import * as stylex from "@stylexjs/stylex";\n`;
const filename = path.join(import.meta.dirname, "fixtures/src/app/page.tsx");
const scroll = `import styles from "./scroll.module.css";\n`;

ruleTester.run("no-native-scrollbar", rule, {
  valid: [
    `<div className="max-h-64 overflow-y-auto scrollbar-thin" />`,
    `<div className="overflow-x-auto scrollbar-none" />`,
    // Keeping the default scrollbar on purpose.
    `<div className="overflow-auto scrollbar-auto" />`,
    // Plugins and arbitrary values.
    `<div className="overflow-y-auto scrollbar-hide" />`,
    `<div className="overflow-y-auto no-scrollbar" />`,
    `<div className="overflow-y-auto [scrollbar-width:thin]" />`,
    `<div className="overflow-y-auto [&::-webkit-scrollbar]:w-1.5" />`,
    `<div className={cn("overflow-y-auto", "md:scrollbar-thin")} />`,
    { code: `<div className="overflow-y-auto thin-scroll" />`, options: [{ classes: ["thin-scroll"] }] },
    // A project's own scrollbar utilities, by name.
    `<div className="scrollbar-hidden min-h-0 flex-1 overflow-auto p-3" />`,
    `<div className="overflow-y-auto custom-scrollbar" />`,
    `<div className="overflow-y-auto hide-scrollbar" />`,
    `<div className="overflow-y-auto scrollbar-w-2 scrollbar-thumb-gray-400" />`,
    `<div className="overflow-y-auto [scrollbar-width:none]" />`,
    // Scrolling and the scrollbar class under the same variant, also with container queries.
    `<div className="flex gap-0.5 sm:flex-col max-sm:scrollbar-hidden max-sm:overflow-x-auto" />`,
    `<nav className="@max-3xl:scrollbar-hidden @max-3xl:overflow-x-auto" />`,
    // Through a variable, a template literal or a condition.
    `const list = "max-h-72 overflow-y-auto scrollbar-thin";\n<ul className={list} />`,
    `<div className={\`overflow-y-auto scrollbar-thin \${extra}\`} />`,
    `<div className={cn("-mx-1.5 flex flex-col", scroll && "max-h-32 overflow-y-auto scrollbar-thin")} />`,
    // Classes that only mention overflow in other attributes or text.
    `<div data-variant="overflow-auto" aria-label="overflow-y-auto" />`,
    `<p>Use overflow-y-auto here</p>`,
    // Doesn't scroll.
    `<div className="overflow-hidden" />`,
    `<div className="overflow-visible p-4" />`,
    `<div style={{ overflow: "hidden" }} />`,
    `<div className="overflow-x-clip overflow-y-visible" />`,
    `<div style={{ overflowY: "clip" }} />`,
    // Scroll area components draw their own scrollbar.
    `<ScrollArea.Viewport className="max-h-64 overflow-y-auto" />`,
    `<ScrollArea.Root><ScrollArea.Viewport><div className="overflow-auto" /></ScrollArea.Viewport></ScrollArea.Root>`,
    `<SimpleBar><div className="overflow-y-auto" /></SimpleBar>`,
    `function ScrollArea() { return <ScrollAreaPrimitive.Viewport className="size-full overflow-auto" />; }`,
    { code: `<Scroller><div className="overflow-y-auto" /></Scroller>`, options: [{ components: ["Scroller"] }] },
    { code: `<ThinScroller className="overflow-y-auto" />`, options: [{ components: ["ThinScroller"] }] },
    `const ScrollArea = () => <div className="overflow-auto" />;`,
    `<OverlayScrollbarsComponent><ul className="overflow-y-auto" /></OverlayScrollbarsComponent>`,
    `<Scrollbars><div className="overflow-auto" /></Scrollbars>`,
    // The page scrollbar.
    `<body className="overflow-y-auto" />`,
    `<html className="overflow-auto" />`,
    // Styles.
    `<div style={{ overflowY: "auto", scrollbarWidth: "thin" }} />`,
    `<div style={{ overflow: "auto", scrollbarWidth: "auto" }} />`,
    stylex + `const styles = stylex.create({ list: { overflowY: "auto", scrollbarWidth: "none" } });\n<div {...stylex.props(styles.list)} />`,
    // Stylesheets.
    { filename, code: scroll + `<div className={styles.thin} />` },
    { filename, code: scroll + `<div className={styles.webkit} />` },
    { filename, code: scroll + `<div className={styles.appliedThin} />` },
    { filename, code: scroll + `<div className={cn(styles.list, "scrollbar-thin")} />` },
  ],
  invalid: [
    {
      code: `<div className="max-h-64 overflow-y-auto" />`,
      output: `<div className="max-h-64 overflow-y-auto scrollbar-thin" />`,
      errors: [{ messageId: "missing", data: { name: "div", overflow: "overflow-y-auto", replacement: "scrollbar-thin" } }],
    },
    { code: `<pre className="overflow-x-auto p-4" />`, output: `<pre className="overflow-x-auto p-4 scrollbar-thin" />`, errors: 1 },
    { code: `<ul className="md:overflow-scroll" />`, output: `<ul className="md:overflow-scroll scrollbar-thin" />`, errors: 1 },
    // Color only: keeps the default width.
    { code: `<div className="overflow-auto scrollbar-thumb-gray-400" />`, output: `<div className="overflow-auto scrollbar-thumb-gray-400 scrollbar-thin" />`, errors: 1 },
    // Colors and the gutter keep the default width.
    { code: `<div className="overflow-y-auto [scrollbar-color:red_blue]" />`, output: `<div className="overflow-y-auto [scrollbar-color:red_blue] scrollbar-thin" />`, errors: 1 },
    { code: `<div className="overflow-y-auto scrollbar-gutter-stable" />`, output: `<div className="overflow-y-auto scrollbar-gutter-stable scrollbar-thin" />`, errors: 1 },
    { code: `<div className="overflow-y-auto scrollbar-track-transparent" />`, output: `<div className="overflow-y-auto scrollbar-track-transparent scrollbar-thin" />`, errors: 1 },
    // Variants: still scrolls under them. Touch laptops on Windows show the classic scrollbar too.
    {
      code: `<Popup className="pointer-coarse:max-h-dvh pointer-coarse:overflow-y-auto pointer-coarse:scrollbar-gutter-stable" />`,
      output: `<Popup className="pointer-coarse:max-h-dvh pointer-coarse:overflow-y-auto pointer-coarse:scrollbar-gutter-stable scrollbar-thin" />`,
      errors: [{ messageId: "missing", data: { name: "Popup", overflow: "pointer-coarse:overflow-y-auto", replacement: "scrollbar-thin" } }],
    },
    {
      code: `<div className="@3xl/main:sticky @3xl/main:overflow-y-auto" />`,
      output: `<div className="@3xl/main:sticky @3xl/main:overflow-y-auto scrollbar-thin" />`,
      errors: [{ messageId: "missing", data: { name: "div", overflow: "@3xl/main:overflow-y-auto", replacement: "scrollbar-thin" } }],
    },
    { code: `<div className="overflow-x-auto max-sm:overflow-visible" />`, output: `<div className="overflow-x-auto max-sm:overflow-visible scrollbar-thin" />`, errors: 1 },
    // Important.
    { code: `<div className="max-h-80 overflow-y-auto!" />`, output: `<div className="max-h-80 overflow-y-auto! scrollbar-thin" />`, errors: [{ messageId: "missing", data: { name: "div", overflow: "overflow-y-auto!", replacement: "scrollbar-thin" } }] },
    // Components passing the class to the element that scrolls.
    { code: `<RadioGroup className={cn("flex flex-col gap-0.5 overflow-y-auto p-1", className)} />`, errors: [{ messageId: "missing", data: { name: "RadioGroup", overflow: "overflow-y-auto", replacement: "scrollbar-thin" } }] },
    { code: `<DialogBody className="overflow-y-auto" />`, output: `<DialogBody className="overflow-y-auto scrollbar-thin" />`, errors: 1 },
    // Through a variable, a template literal or a condition: reported without fix.
    { code: `const popup = "max-h-80 overflow-y-auto!";\n<PopoverContent className={\`w-80 \${popup}\`} />`, errors: 1 },
    { code: `<div className={cn("-mx-1.5 flex flex-col", scroll && "max-h-32 overflow-y-auto")} />`, errors: 1 },
    { code: `<div className={cn("flex", vertical ? "h-full flex-col" : "w-full overflow-x-auto")} />`, errors: 1 },
    // Props spread after the class could replace it: no fix.
    { code: `<div className="overflow-auto" {...props} />`, errors: 1 },
    // A scroll area next to the element, not around it, doesn't count.
    { code: `<ScrollAreaDemo />;\n<aside className="hidden w-60 overflow-y-auto lg:block" />`, output: `<ScrollAreaDemo />;\n<aside className="hidden w-60 overflow-y-auto lg:block scrollbar-thin" />`, errors: 1 },
    // Class expressions: reported without fix.
    { code: `<div className={cn("overflow-y-auto", open && "block")} />`, errors: 1 },
    // Inside a dialog, not a scroll area.
    { code: `<Dialog.Popup><div className="overflow-y-auto" /></Dialog.Popup>`, output: `<Dialog.Popup><div className="overflow-y-auto scrollbar-thin" /></Dialog.Popup>`, errors: 1 },
    // Styles.
    {
      code: `<div style={{ overflowY: "auto" }} />`,
      errors: [{ messageId: "missing", data: { name: "div", overflow: 'overflowY: "auto"', replacement: 'scrollbarWidth: "thin"' } }],
    },
    {
      code: stylex + `const styles = stylex.create({ list: { overflow: "scroll" } });\n<div {...stylex.props(styles.list)} />`,
      errors: [{ messageId: "missing", data: { name: "div", overflow: 'overflow: "scroll"', replacement: 'scrollbarWidth: "thin"' } }],
    },
    // Stylesheets.
    {
      filename,
      code: scroll + `<div className={styles.list} />`,
      errors: [{ messageId: "missing", data: { name: "div", overflow: "overflow-y: auto", replacement: "scrollbar-width: thin" } }],
    },
    { filename, code: scroll + `<div className={styles.applied} />`, errors: [{ messageId: "missing", data: { name: "div", overflow: "overflow-y-auto", replacement: "scrollbar-thin" } }] },
  ],
});
