import path from "node:path";
import rule from "../src/rules/component-limit.ts";
import { ruleTester } from "./rule-tester.ts";

const filename = path.join(import.meta.dirname, "fixtures/src/app/page.tsx");
const ds = `import { PageHeader, FormAction, CtaLink } from "@/design-system";\n`;

// Same-file annotated components.
const header = `/** @systomic-max 1 */\nfunction Header(props) { return <header {...props} />; }\n`;
const button = `/** @systomic-max 1 when variant=primary */\nfunction Button(props) { return <button {...props} />; }\n`;
const toggle = `/** @systomic-max 1 when primary=true */\nfunction Toggle(props) { return <button {...props} />; }\n`;
const multi = `/**\n * @systomic-max 2\n * @systomic-max 1 when tone=accent\n */\nfunction Badge(props) { return <span {...props} />; }\n`;

const limits = { Banner: 1, Tab: { max: 1, when: { selected: true } }, "Dialog.Footer": 1, Chip: [{ max: 1, when: { size: ["lg", "xl"] } }] };
const options = [{ limits }];

const tooMany = (name: string, count: number, max: number, scope: string, condition = "") => ({
  messageId: "tooMany" as const,
  data: { name, condition, count: String(count), max: String(max), scope, keep: max === 1 ? "one" : String(max) },
});

ruleTester.run("component-limit", rule, {
  valid: [
    // Basic `@systomic-max 1`.
    { code: header + `function Page() { return <main><Header /></main>; }` },
    // Not annotated, not configured.
    { code: `function Page() { return <><Card /><Card /><Card /></>; }` },
    // `when variant=primary`: one primary next to secondaries.
    { code: button + `function Footer() { return <><Button variant="secondary" /><Button variant="primary" /><Button /></>; }` },
    { code: button + `function Footer() { return <><Button variant={"secondary"} /><Button variant={"primary"} /></>; }` },
    // Dynamic or spread props can't be known: not counted.
    { code: button + `function Footer({ v }) { return <><Button variant={v} /><Button variant="primary" /><Button variant={cond ? "primary" : "ghost"} /></>; }` },
    { code: button + `function Footer(props) { return <><Button variant="primary" /><Button {...props} /><Button variant="primary" {...props} /></>; }` },
    // Boolean shorthand: `primary` is `primary=true`, `primary={false}` is not.
    { code: toggle + `function Bar() { return <><Toggle primary /><Toggle primary={false} /><Toggle /></>; }` },
    // Multiple annotation lines on one component.
    { code: multi + `function Row() { return <><Badge /><Badge tone="accent" /></>; }` },
    // Ternaries are exclusive: the larger branch counts, not the sum.
    { code: button + `function Footer({ editing }) { return <div>{editing ? <Button variant="primary">Save</Button> : <Button variant="primary">Edit</Button>}</div>; }` },
    { code: button + `function Footer({ a, b }) { return <div>{a ? <Button variant="primary" /> : b ? <Button variant="primary" /> : null}</div>; }` },
    // `if` / `else if` / `else` returns.
    {
      code:
        button +
        `function Footer({ state }) {
  if (state === "new") return <Button variant="primary">Create</Button>;
  else if (state === "dirty") { return <Button variant="primary">Save</Button>; }
  else { return <><Button variant="secondary" /><Button variant="primary">Close</Button></>; }
}`,
    },
    // Early return, then the rest of the function.
    {
      code:
        button +
        `function Footer({ loading }) {
  if (loading) return <Button variant="primary" disabled />;
  return <Button variant="primary" />;
}`,
    },
    // `switch` case returns.
    {
      code:
        button +
        `function Footer({ step }) {
  switch (step) {
    case 1: return <Button variant="primary">Next</Button>;
    case 2: { return <Button variant="primary">Finish</Button>; }
    default: return <Button variant="primary">Start</Button>;
  }
}`,
    },
    // Separate components in one file don't share counts.
    { code: header + `function A() { return <Header />; }\nconst B = () => <Header />;\nexport default function C() { return <Header />; }` },
    // Nested components defined inside another are their own scope.
    { code: header + `function Page() { const Inner = () => <Header />; return <><Header /><Inner /></>; }` },
    // `limits` option.
    { options, code: `function Page() { return <><Banner /><Tab selected /><Tab /><Tab selected={false} /></>; }` },
    { options, code: `function Page() { return <Dialog><Dialog.Footer /></Dialog>; }` },
    { options, code: `function Page() { return <><Chip size="lg" /><Chip size="sm" /><Chip size="md" /></>; }` },
    // Config overrides an annotation for the same component.
    { options: [{ limits: { Header: 2 } }], code: header + `function Page() { return <><Header /><Header /></>; }` },
    // Cross-file annotations.
    { filename, code: ds + `export function Page() { return <><PageHeader /><FormAction variant="primary" /><FormAction variant="secondary" /></>; }` },
    { filename, code: ds + `export function Page() { return <><FormAction variant="danger" /><FormAction variant="danger" /><FormAction variant="danger" /></>; }` },
    { filename, code: ds + `export function Page() { return <><CtaLink primary /><CtaLink /></>; }` },
    // `try` / `catch` are exclusive paths.
    {
      code:
        header +
        `function Page() {
  try { return <Header />; } catch { return <Header />; }
}`,
    },
    // Edge case: exclusive `if` / `else` inside `finally` take the larger side.
    {
      options,
      code: `function Page({ compact }) {
  let footer = null;
  try { work(); } finally { if (compact) footer = <Banner />; else footer = <Banner />; }
  return footer;
}`,
    },
    {
      code:
        header +
        `function Page({ a }) {
  try { load(); } finally {
    if (a) { return <Header />; }
  }
  return <Header />;
}`,
    },
    // Edge case: a named `forwardRef` (or nested component) defined inside a component is its own scope.
    { code: header + `function Page() { const Inner = forwardRef(function render(props, ref) { return <Header />; }); return <><Header /><Inner /></>; }` },
    { code: header + `function Page() { const Inner = React.forwardRef((props, ref) => <Header />); return <><Header /><Inner /></>; }` },
    { code: header + `function Page() { const Inner = memo(function Inner() { return <Header />; }); return <><Header /><Inner /></>; }` },
    { code: header + `function Page() { function Nested() { return <Header />; } return <><Header /><Nested /></>; }` },
    // Edge case: a `.map` stored in a variable still belongs to its component (one header here).
    { code: header + `function Page({ items }) { const headers = items.map((item) => <Header key={item} />); return <div>{headers}</div>; }` },
    // Edge case: aliases of different components don't share a counter.
    { options, code: `import { Banner as A } from "@acme/ui";\nimport { Banner as B } from "@acme/other";\nfunction Page() { return <><A /><B /></>; }` },
    // Loops count their body once.
    { code: header + `function Page({ items }) { const out = []; for (const item of items) { out.push(<Header key={item} />); } return out; }` },
    // `??` is exclusive.
    { code: header + `function Page({ custom }) { return <div>{custom ?? <Header />}</div>; }` },
    { code: header + `function Page({ a }) { return <div>{(a && <Header />) || <Header />}</div>; }` },
    // A string or number literal prop in braces.
    { options: [{ limits: { Step: { max: 1, when: { index: 2 } } } }], code: `function Page() { return <><Step index={1} /><Step index={2} /><Step index="3" /></>; }` },
    // All conditions must match.
    { options: [{ limits: { Button: { max: 1, when: { variant: "primary", size: "lg" } } } }], code: `function Page() { return <><Button variant="primary" size="lg" /><Button variant="primary" size="sm" /><Button variant="primary" /></>; }` },
  ],
  invalid: [
    // Basic `@systomic-max 1`.
    {
      code: header + `function Page() { return <main><Header /><Header /></main>; }`,
      errors: [{ ...tooMany("Header", 2, 1, "`Page`"), line: 3, column: 41 }],
    },
    // Two primaries.
    {
      code: button + `function Footer() { return <><Button variant="secondary" /><Button variant="primary" /><Button variant={"primary"} /></>; }`,
      errors: [tooMany("Button", 2, 1, "`Footer`", " with `variant=primary`")],
    },
    // Boolean shorthand and `={true}` both match `primary=true`.
    {
      code: toggle + `function Bar() { return <><Toggle primary /><Toggle primary={true} /></>; }`,
      errors: [tooMany("Toggle", 2, 1, "`Bar`", " with `primary=true`")],
    },
    // An explicit prop after a spread is known again.
    {
      code: button + `function Footer(props) { return <><Button variant="primary" /><Button {...props} variant="primary" /></>; }`,
      errors: [tooMany("Button", 2, 1, "`Footer`", " with `variant=primary`")],
    },
    // Each annotation line counts on its own.
    {
      code: multi + `function Row() { return <><Badge tone="accent" /><Badge tone="accent" /><Badge /></>; }`,
      errors: [tooMany("Badge", 2, 1, "`Row`", " with `tone=accent`"), tooMany("Badge", 3, 2, "`Row`")],
    },
    // A single branch over the limit.
    {
      code: button + `function Footer({ a }) { return a ? <><Button variant="primary" /><Button variant="primary" /></> : null; }`,
      errors: [tooMany("Button", 2, 1, "`Footer`", " with `variant=primary`")],
    },
    // Outside the ternary plus inside one branch.
    {
      code: button + `function Footer({ a }) { return <><Button variant="primary" />{a ? <Button variant="primary" /> : null}</>; }`,
      errors: [tooMany("Button", 2, 1, "`Footer`", " with `variant=primary`")],
    },
    // `&&` doesn't exclude what's next to it.
    {
      code: header + `function Page({ a, b }) { return <>{a && <Header />}{b && <Header />}</>; }`,
      errors: [tooMany("Header", 2, 1, "`Page`")],
    },
    // One `if` branch over the limit.
    {
      code:
        button +
        `function Footer({ state }) {
  if (state) {
    return <><Button variant="primary" /><Button variant="primary" /></>;
  }
  return <Button variant="primary" />;
}`,
      errors: [{ ...tooMany("Button", 2, 1, "`Footer`", " with `variant=primary`"), line: 5 }],
    },
    // An `if` without a return falls through to the rest of the function.
    {
      code:
        header +
        `function Page({ a }) {
  let top = null;
  if (a) top = <Header />;
  return <>{top}<Header /></>;
}`,
      errors: [tooMany("Header", 2, 1, "`Page`")],
    },
    // One `switch` case over the limit.
    {
      code:
        button +
        `function Footer({ step }) {
  switch (step) {
    case 1: return <Button variant="primary" />;
    default: return <div><Button variant="primary" /><Button variant="primary" /></div>;
  }
}`,
      errors: [tooMany("Button", 2, 1, "`Footer`", " with `variant=primary`")],
    },
    // Arrays and maps of elements rendered together.
    {
      code: header + `const Page = () => <div>{[<Header key="a" />, <Header key="b" />]}</div>;`,
      errors: [tooMany("Header", 2, 1, "`Page`")],
    },
    // Nested containers and fragments.
    {
      code: button + `function Dialog() { return <DialogContent><DialogBody><Button variant="primary" /></DialogBody><DialogFooter><><Button variant="primary" /></></DialogFooter></DialogContent>; }`,
      errors: [tooMany("Button", 2, 1, "`Dialog`", " with `variant=primary`")],
    },
    // Callbacks are part of the component that renders them.
    {
      code: header + `function Page({ items }) { return <><Header />{items.map((item) => <Header key={item} />)}</>; }`,
      errors: [tooMany("Header", 2, 1, "`Page`")],
    },
    // `memo` / `forwardRef` components.
    {
      code: header + `const Page = memo(function Page() { return <><Header /><Header /></>; });`,
      errors: [tooMany("Header", 2, 1, "`Page`")],
    },
    // Separate components: only the one over the limit is reported.
    {
      code: header + `function A() { return <Header />; }\nfunction B() { return <><Header /><Header /></>; }`,
      errors: [{ ...tooMany("Header", 2, 1, "`B`"), line: 4 }],
    },
    // Top-level JSX outside any function.
    {
      code: header + `export const page = <><Header /><Header /></>;`,
      errors: [tooMany("Header", 2, 1, "this file")],
    },
    // `limits` option.
    {
      options,
      code: `function Page() { return <><Banner /><Banner /></>; }`,
      errors: [tooMany("Banner", 2, 1, "`Page`")],
    },
    {
      options,
      code: `function Tabs() { return <><Tab selected /><Tab selected={true} /></>; }`,
      errors: [tooMany("Tab", 2, 1, "`Tabs`", " with `selected=true`")],
    },
    {
      options,
      code: `function Page() { return <Dialog><Dialog.Footer /><Dialog.Footer /></Dialog>; }`,
      errors: [tooMany("Dialog.Footer", 2, 1, "`Page`")],
    },
    {
      options,
      code: `function Page() { return <><Chip size="lg" /><Chip size={"xl"} /></>; }`,
      errors: [tooMany("Chip", 2, 1, "`Page`", " with `size=lg|xl`")],
    },
    // `limits` also matches imports by their imported name.
    {
      options,
      code: `import { Banner as Notice } from "@acme/ui";\nfunction Page() { return <><Notice /><Notice /></>; }`,
      errors: [tooMany("Banner", 2, 1, "`Page`")],
    },
    // Config overrides an annotation for the same component.
    {
      options: [{ limits: { Header: 0 } }],
      code: header + `function Page() { return <Header />; }`,
      errors: [{ ...tooMany("Header", 1, 0, "`Page`"), data: { ...tooMany("Header", 1, 0, "`Page`").data, keep: "none" } }],
    },
    // Cross-file annotations.
    {
      filename,
      code: ds + `export function Page() { return <><PageHeader /><PageHeader /></>; }`,
      errors: [tooMany("PageHeader", 2, 1, "`Page`")],
    },
    {
      filename,
      code: ds + `export function Footer() { return <DialogFooter><FormAction variant="primary" /><FormAction variant="primary" /></DialogFooter>; }`,
      errors: [tooMany("FormAction", 2, 1, "`Footer`", " with `variant=primary`")],
    },
    {
      filename,
      code: ds + `export function Page() { return <><FormAction variant="danger" /><FormAction variant="danger" /><FormAction variant="danger" /><FormAction variant="danger" /></>; }`,
      errors: [tooMany("FormAction", 4, 3, "`Page`", " with `variant=danger`")],
    },
    {
      filename,
      code: ds + `export function Page() { return <><CtaLink primary /><CtaLink primary /></>; }`,
      errors: [tooMany("CtaLink", 2, 1, "`Page`", " with `primary=true`")],
    },

    // Edge case: two local aliases of the same import share one counter.
    {
      options,
      code: `import { Banner as Notice, Banner as Alert } from "@acme/ui";\nfunction Page() { return <><Notice /><Alert /></>; }`,
      errors: [tooMany("Banner", 2, 1, "`Page`")],
    },
    {
      options,
      code: `import { Banner, Banner as Notice } from "@acme/ui";\nfunction Page() { return <><Banner /><Notice /></>; }`,
      errors: [tooMany("Banner", 2, 1, "`Page`")],
    },
    {
      filename,
      code: `import { PageHeader as PrimaryHeader, PageHeader as SecondaryHeader } from "@/design-system";\nexport function Page() { return <><PrimaryHeader /><SecondaryHeader /></>; }`,
      errors: [tooMany("PageHeader", 2, 1, "`Page`")],
    },
    {
      filename,
      code: `import { FormAction as PrimaryBtn, FormAction as SecondaryBtn } from "@/design-system";\nexport function Footer() { return <><PrimaryBtn variant="primary" /><SecondaryBtn variant="primary" /></>; }`,
      errors: [tooMany("FormAction", 2, 1, "`Footer`", " with `variant=primary`")],
    },
    // Edge case: a `.map` callback stored in a variable counts towards the component that renders it.
    {
      code: header + `function Page({ items }) { const Headers = items.map((item) => <Header key={item} />); return <><Header />{Headers}</>; }`,
      errors: [tooMany("Header", 2, 1, "`Page`")],
    },
    {
      code: header + `function Page({ items }) { const headers = items.map(function (item) { return <Header key={item} />; }); return <><Header />{headers}</>; }`,
      errors: [tooMany("Header", 2, 1, "`Page`")],
    },
    // Edge case: a nested component over its own limit is reported in its own scope.
    {
      code: header + `function Page() { const Inner = forwardRef(function render(props, ref) { return <><Header /><Header /></>; }); return <Inner />; }`,
      errors: [tooMany("Header", 2, 1, "`Inner`")],
    },
    // Edge case: `finally` adds to every path, but its branches stay exclusive.
    {
      options,
      code: `function Page({ compact }) {
  let footer = null;
  try { work(); } finally { if (compact) footer = <><Banner /><Banner /></>; else footer = <Banner />; }
  return footer;
}`,
      errors: [tooMany("Banner", 2, 1, "`Page`")],
    },
    {
      options,
      code: `function Page() {
  try { return <Banner />; } finally { log(<Banner />); }
}`,
      errors: [tooMany("Banner", 2, 1, "`Page`")],
    },
    // A path through `try` and the code after it.
    {
      code:
        header +
        `function Page() {
  let top = null;
  try { top = <Header />; } catch {}
  return <>{top}<Header /></>;
}`,
      errors: [tooMany("Header", 2, 1, "`Page`")],
    },
    // A loop body is counted once, but together with what's next to it.
    {
      code: header + `function Page({ items }) { const out = [<Header key="top" />]; for (const item of items) out.push(<Header key={item} />); return out; }`,
      errors: [tooMany("Header", 2, 1, "`Page`")],
    },
    // Several conditions, all static.
    {
      options: [{ limits: { Button: { max: 1, when: { variant: "primary", size: "lg" } } } }],
      code: `function Page() { return <><Button variant="primary" size="lg" /><Button size={"lg"} variant="primary" /></>; }`,
      errors: [tooMany("Button", 2, 1, "`Page`", " with `variant=primary size=lg`")],
    },
    // Numbers in braces.
    {
      options: [{ limits: { Step: { max: 1, when: { index: 2 } } } }],
      code: `function Page() { return <><Step index={2} /><Step index="2" /></>; }`,
      errors: [tooMany("Step", 2, 1, "`Page`", " with `index=2`")],
    },
    // Members of a namespace import share a counter with named imports of the same component.
    {
      options,
      code: `import * as UI from "@acme/ui";\nimport { Banner } from "@acme/ui";\nfunction Page() { return <><UI.Banner /><Banner /></>; }`,
      errors: [tooMany("Banner", 2, 1, "`Page`")],
    },
  ],
});
