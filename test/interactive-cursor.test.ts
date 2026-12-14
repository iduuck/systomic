import path from "node:path";
import rule from "../src/rules/interactive-cursor.ts";
import { ruleTester } from "./rule-tester.ts";

const stylex = `import * as stylex from "@stylexjs/stylex";\n`;
const defaultCursor = [{ cursor: "default" as const }];

ruleTester.run("interactive-cursor", rule, {
  valid: [
    // Pointer (default option).
    `<button className="cursor-pointer px-3" />`,
    `<button className={cn("px-3", "hover:cursor-pointer")} />`,
    `<div role="slider" className="cursor-grab" />`,
    `<button className="cursor-pointer disabled:cursor-not-allowed" disabled />`,
    `<button style={{ cursor: "pointer" }} />`,
    stylex + `const styles = stylex.create({ button: { cursor: { default: "pointer", ":disabled": "not-allowed" } } });\n<button {...stylex.props(styles.button)} />`,
    // Not clickable, links with href (pointer from the browser), text inputs, components.
    `<div className="px-3" />`,
    `<a href="/pricing" className="underline">Pricing</a>`,
    `<input type="email" className="w-full" />`,
    `<input className="w-full" />`,
    `<Button variant="primary" />`,
    `<span aria-hidden="true" onClick={close} />`,
    // Classes from props, or props spread after the class attribute.
    `function Trigger({ className, ...props }) { return <button className={cn("px-3", className)} {...props} />; }`,
    `function Trigger(props) { return <button className={props.className} />; }`,
    // tailwind-variants slots (#52): member call, destructured, and a slot that can't be resolved.
    `const menu = tv({ slots: { item: "cursor-pointer px-3" } });\nfunction Item() { const styles = menu(); return <button className={styles.item()} />; }`,
    `const menu = tv({ slots: { item: "cursor-pointer px-3" } });\nfunction Item() { const { item } = menu(); return <button className={item()} />; }`,
    `function Item({ styles }) { return <button className={styles.item()} />; }`,
    // A `cursor-pointer` from compound slots in another file is reported (and fixed) there, not here.
    {
      code: `import { pointerSlots } from "../lib/variants";\nconst menu = tv({ slots: { item: "px-3" }, compoundSlots: pointerSlots });\nfunction Item() { return <button className={menu().item()} />; }`,
      filename: path.join(import.meta.dirname, "fixtures/src/app/menu.tsx"),
      options: defaultCursor,
    },
    // Default cursor.
    { code: `<button className="px-3" />`, options: defaultCursor },
    { code: `<a href="/pricing" className="cursor-pointer">Pricing</a>`, options: defaultCursor },
    { code: `<div role="slider" className="cursor-grab" />`, options: defaultCursor },
  ],
  invalid: [
    {
      code: `<button className="px-3 py-1.5">Save</button>`,
      output: `<button className="px-3 py-1.5 cursor-pointer">Save</button>`,
      errors: [{ messageId: "missingPointer", data: { name: "button" } }],
    },
    { code: `<button>Save</button>`, output: `<button className="cursor-pointer">Save</button>`, errors: [{ messageId: "missingPointer" }] },
    // Roles, handlers, clickable inputs, links without href.
    { code: `<div role="tab" className="px-3" />`, output: `<div role="tab" className="px-3 cursor-pointer" />`, errors: 1 },
    { code: `<li onClick={select} className="">Item</li>`, output: `<li onClick={select} className="cursor-pointer">Item</li>`, errors: 1 },
    { code: `<input type="checkbox" />`, output: `<input className="cursor-pointer" type="checkbox" />`, errors: 1 },
    { code: `<a onClick={open}>More</a>`, output: `<a className="cursor-pointer" onClick={open}>More</a>`, errors: 1 },
    { code: `<summary className={cn("flex", open && "font-medium")} />`, errors: [{ messageId: "missingPointer", data: { name: "summary" } }] },
    // A resolved slot without a cursor is still reported.
    {
      code: `const menu = tv({ slots: { item: "px-3", label: "cursor-pointer" } });\nfunction Item() { const { item } = menu(); return <button className={item()} />; }`,
      errors: [{ messageId: "missingPointer", data: { name: "button" } }],
    },
    // Default cursor: pointer classes and styles are reported, classes removed.
    {
      code: `<button className="px-3 cursor-pointer">Save</button>`,
      output: `<button className="px-3">Save</button>`,
      options: defaultCursor,
      errors: [{ messageId: "unexpectedPointer", data: { name: "button", found: "cursor-pointer" } }],
    },
    {
      code: `<div role="option" className="hover:cursor-pointer flex">Item</div>`,
      output: `<div role="option" className="flex">Item</div>`,
      options: defaultCursor,
      errors: [{ messageId: "unexpectedPointer", data: { name: "div", found: "hover:cursor-pointer" } }],
    },
    {
      code: stylex + `const styles = stylex.create({ row: { cursor: "pointer" } });\n<tr onClick={open} {...stylex.props(styles.row)} />`,
      options: defaultCursor,
      errors: [{ messageId: "unexpectedPointer", data: { name: "tr", found: `cursor: "pointer"` } }],
    },
  ],
});
