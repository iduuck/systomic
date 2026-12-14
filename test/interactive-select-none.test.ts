import rule from "../src/rules/interactive-select-none.ts";
import { ruleTester } from "./rule-tester.ts";

const stylex = `import * as stylex from "@stylexjs/stylex";\n`;

ruleTester.run("interactive-select-none", rule, {
  valid: [
    `<button className="select-none px-3" />`,
    `<button className={cn("px-3", "md:select-none")} />`,
    // tailwind-variants slots (#52), and a slot that can't be resolved.
    `const menu = tv({ slots: { item: "select-none px-3" } });\nfunction Item() { return <button className={menu().item()} />; }`,
    `function Item({ styles }) { return <button className={styles.item()} />; }`,
    // Any select-* utility is a decision.
    `<button className="font-mono select-text">{id}</button>`,
    `<div role="option" className="select-all" />`,
    // Inline styles and StyleX, in any spelling or condition.
    `<button style={{ userSelect: "none" }} />`,
    `<button style={{ WebkitUserSelect: "none", userSelect: "none" }} />`,
    `<button style={{ "user-select": "none" }} />`,
    stylex + `const styles = stylex.create({ button: { userSelect: "none" } });\n<button {...stylex.props(styles.button)} />`,
    stylex + `const styles = stylex.create({ button: { ":hover": { userSelect: "none" } } });\n<button {...stylex.props(styles.button)} />`,
    // Not clickable, links with href, inputs and selects, links by role, components, hidden elements.
    `<div className="px-3" />`,
    `<a href="/pricing" className="underline">Pricing</a>`,
    `<input type="checkbox" />`,
    `<input type="email" className="w-full" />`,
    `<select className="w-full" />`,
    `<span role="link" tabIndex={0} />`,
    `<div role="spinbutton" />`,
    `<Button variant="primary" />`,
    `<span aria-hidden="true" onClick={close} />`,
    // Pointer and mouse handlers alone are usually wrappers that stop propagation.
    `<div onMouseDown={(event) => event.stopPropagation()}>Content</div>`,
    `<a onMouseDown={stop}>Content</a>`,
    // Classes from props, or props spread after the class attribute.
    `function Trigger({ className, ...props }) { return <button className={cn("px-3", className)} {...props} />; }`,
    `function Trigger(props) { return <button className={props.className} />; }`,
    `function Trigger(props) { return <button className="px-3" {...props} />; }`,
  ],
  invalid: [
    {
      code: `<button className="px-3 py-1.5">Save</button>`,
      output: `<button className="px-3 py-1.5 select-none">Save</button>`,
      errors: [{ messageId: "missingSelectNone", data: { name: "button" } }],
    },
    { code: `<button>Save</button>`, output: `<button className="select-none">Save</button>`, errors: 1 },
    { code: `<summary className="">More</summary>`, output: `<summary className="select-none">More</summary>`, errors: 1 },
    // Roles, handlers, links without href.
    { code: `<div role="tab" className="px-3" />`, output: `<div role="tab" className="px-3 select-none" />`, errors: 1 },
    { code: `<div role="slider" className="px-3" />`, output: `<div role="slider" className="px-3 select-none" />`, errors: 1 },
    // Any other element with onClick is reported without a fix: select-none would reach the content inside.
    { code: `<li onClick={select} className="flex">Item</li>`, errors: 1 },
    { code: `<tr onClick={open}><td>INV-0042</td></tr>`, errors: 1 },
    { code: `<a onClick={open}>More</a>`, output: `<a className="select-none" onClick={open}>More</a>`, errors: 1 },
    { code: `<a href="#" role="button">More</a>`, output: `<a className="select-none" href="#" role="button">More</a>`, errors: 1 },
    // Other properties in the style don't count; class expressions get no fix.
    { code: `<button onPointerDown={press} style={{ cursor: "pointer" }}>Save</button>`, output: `<button className="select-none" onPointerDown={press} style={{ cursor: "pointer" }}>Save</button>`, errors: 1 },
    // A StyleX spread sets its own className, so adding one would do nothing: reported without a fix.
    { code: stylex + `const styles = stylex.create({ button: { cursor: "pointer" } });\n<button {...stylex.props(styles.button)} />`, errors: 1 },
    { code: `function T(props) { return <button {...props} className="px-3" />; }`, output: `function T(props) { return <button {...props} className="px-3 select-none" />; }`, errors: 1 },
    { code: `<button className={cn("flex", active && "font-medium")} />`, errors: [{ messageId: "missingSelectNone", data: { name: "button" } }] },
  ],
});
