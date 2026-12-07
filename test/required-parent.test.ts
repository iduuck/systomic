import path from "node:path";
import rule from "../src/rules/required-parent.ts";
import { ruleTester } from "./rule-tester.ts";

const filename = path.join(import.meta.dirname, "fixtures/src/app/page.tsx");
const parents = {
  Checkbox: [["FieldLabel", "Field", "aria-label", "aria-labelledby"]],
  FieldTitle: ["Field"],
  AccordionTrigger: ["Accordion", "AccordionItem"],
  "Field.Title": ["Field.Root"],
};
const options = [{ parents }];
const field = `import { Field, FieldLabel, Checkbox, FieldTitle, FieldDescription } from "@/design-system";\n`;

ruleTester.run("required-parent", rule, {
  valid: [
    // Direct and indirect ancestors.
    { options, code: `<FieldLabel><Checkbox /></FieldLabel>` },
    { options, code: `<Field><div className="flex"><Checkbox /></div></Field>` },
    // Inside a map, condition, fragment, or slot prop of the ancestor.
    {
      options,
      code: `<FieldLabel>{items.map((item) => <Checkbox key={item.id} />)}</FieldLabel>`,
    },
    { options, code: `<FieldLabel>{show && <Checkbox />}</FieldLabel>` },
    { options, code: `<FieldLabel><><Checkbox /></></FieldLabel>` },
    { options, code: `<FieldLabel control={<Checkbox />} />` },
    // Prop alternatives on the element itself.
    { options, code: `<div><Checkbox aria-label="Accept terms" /></div>` },
    { options, code: `<div><Checkbox aria-labelledby="terms-heading" /></div>` },
    // Multiple required ancestors all present.
    {
      options,
      code: `<Accordion><AccordionItem><AccordionTrigger>Q</AccordionTrigger></AccordionItem></Accordion>`,
    },
    // Member expressions.
    { options, code: `<Field.Root><Field.Title>Name</Field.Title></Field.Root>` },
    // Aliased imports (ancestor and member expression root).
    {
      options,
      code: `import { FieldLabel as Label } from "@acme/field";\n<Label><Checkbox /></Label>`,
    },
    {
      options,
      code: `import { Field as F } from "@acme/field";\n<F.Root><F.Title>Name</F.Title></F.Root>`,
    },
    // Ancestor wrapper component that wraps children in the required parent (local and imported).
    {
      options,
      filename,
      code: `import { FormField } from "./form-field";\n<FormField><Checkbox /></FormField>`,
    },
    {
      options,
      code: `function Wrapper({ children }) { return <FieldLabel>{children}</FieldLabel>; }\n<Wrapper><Checkbox /></Wrapper>`,
    },
    {
      options,
      code: `function Wrapper(props) { return <FieldLabel {...props} />; }\n<Wrapper><Checkbox /></Wrapper>`,
    },
    {
      options,
      code: `function Wrapper(props) { return <FieldLabel>{props.children}</FieldLabel>; }\n<Wrapper><Checkbox /></Wrapper>`,
    },
    {
      options,
      code: `function Wrapper({ label, ...rest }) { return <FieldLabel {...rest} />; }\n<Wrapper label="A"><Checkbox /></Wrapper>`,
    },
    // Renamed children in destructured parameters or body.
    {
      options,
      code: `function Wrapper({ children: content }) { return <Field>{content}</Field>; }\n<Wrapper><FieldTitle>Name</FieldTitle></Wrapper>`,
    },
    {
      options,
      code: `function Wrapper({ children: content = null }) { return <Field>{content}</Field>; }\n<Wrapper><FieldTitle>Name</FieldTitle></Wrapper>`,
    },
    {
      options,
      code: `function Wrapper(props) { const { children: content } = props; return <Field>{content}</Field>; }\n<Wrapper><FieldTitle>Name</FieldTitle></Wrapper>`,
    },
    // Spread props satisfy a requirement that has a prop alternative.
    { options, code: `<div><Checkbox {...checkboxProps} /></div>` },
    // Reusable wrapper components returning the element directly at their root.
    { options, code: `export function TermsCheckbox(props) { return <Checkbox {...props} />; }` },
    { options, code: `export function NameTitle() { return <FieldTitle>Name</FieldTitle>; }` },
    { options, code: `const NameTitle = () => <FieldTitle>Name</FieldTitle>;` },
    {
      options,
      code: `const NameTitle = React.memo(React.forwardRef((props, ref) => <FieldTitle ref={ref} {...props} />));`,
    },
    {
      options,
      code: `export function MaybeTitle({ show }) { return show ? <FieldTitle>Name</FieldTitle> : null; }`,
    },
    {
      options,
      code: `export function NameFields() { return <><FieldTitle>Name</FieldTitle></>; }`,
    },
    // Lone lowercase parent is an element (`<label>`).
    { options: [{ parents: { Checkbox: ["label"] } }], code: `<label><Checkbox /></label>` },
    // Not configured / unannotated.
    { options, code: `<div><Button /></div>` },
    { code: `<div><Checkbox /></div>` },
    // Cross-file `@systomic-inside` annotations from design-system components.
    { filename, code: field + `<FieldLabel><Checkbox /></FieldLabel>` },
    { filename, code: field + `<div><Checkbox aria-label="Accept" /></div>` },
    { filename, code: field + `<Field><FieldTitle>Name</FieldTitle><FieldDescription>Your name</FieldDescription></Field>` },
  ],
  invalid: [
    // Bare top-level element.
    {
      options,
      code: `<Checkbox />`,
      errors: [
        {
          messageId: "missing",
          data: {
            name: "Checkbox",
            missing: "`FieldLabel` or `Field` (or have the `aria-label` or `aria-labelledby` prop)",
          },
        },
      ],
    },
    // Inside a non-matching parent element.
    {
      options,
      code: `export function Settings() {\n  return (\n    <div>\n      <Checkbox />\n    </div>\n  );\n}`,
      errors: [
        {
          messageId: "missing",
          line: 4,
          data: {
            name: "Checkbox",
            missing: "`FieldLabel` or `Field` (or have the `aria-label` or `aria-labelledby` prop)",
          },
        },
      ],
    },
    // Inside a `.map()` callback (not a component root).
    {
      options,
      code: `function Settings() {\n  const items = list.map((x) => <FieldTitle key={x}>{x}</FieldTitle>);\n  return <div>{items}</div>;\n}`,
      errors: [{ messageId: "missing", line: 2, data: { name: "FieldTitle", missing: "`Field`" } }],
    },
    // Prop alternatives set to undefined / void 0 / null don't count.
    ...["undefined", "void 0", "null", "undefined satisfies unknown", "(undefined as any)"].map((value) => ({
      options,
      code: `<div><Checkbox aria-label={${value}} /></div>`,
      errors: [
        {
          messageId: "missing" as const,
          data: {
            name: "Checkbox",
            missing: "`FieldLabel` or `Field` (or have the `aria-label` or `aria-labelledby` prop)",
          },
        },
      ],
    })),
    // Spread props do NOT satisfy a requirement with no prop alternative.
    {
      options,
      code: `<div><FieldTitle {...props}>Name</FieldTitle></div>`,
      errors: [{ messageId: "missing", data: { name: "FieldTitle", missing: "`Field`" } }],
    },
    // Multiple required ancestors: one missing.
    {
      options,
      code: `<Accordion><AccordionTrigger>Q</AccordionTrigger></Accordion>`,
      errors: [{ messageId: "missing", data: { name: "AccordionTrigger", missing: "`AccordionItem`" } }],
    },
    // Multiple required ancestors: both missing.
    {
      options,
      code: `<div><AccordionTrigger>Q</AccordionTrigger></div>`,
      errors: [{ messageId: "missing", data: { name: "AccordionTrigger", missing: "`Accordion`, `AccordionItem`" } }],
    },
    // Member expression missing parent.
    {
      options,
      code: `<div><Field.Title>Name</Field.Title></div>`,
      errors: [{ messageId: "missing", data: { name: "Field.Title", missing: "`Field.Root`" } }],
    },
    // Ancestor component that renders `FieldLabel` as a sibling of `{children}`, not wrapping it.
    {
      options,
      code: `function BrokenWrapper({ children }) { return <div><FieldLabel>Title</FieldLabel>{children}</div>; }\n<BrokenWrapper><Checkbox /></BrokenWrapper>`,
      errors: [
        {
          messageId: "missing",
          data: {
            name: "Checkbox",
            missing: "`FieldLabel` or `Field` (or have the `aria-label` or `aria-labelledby` prop)",
          },
        },
      ],
    },
    // Unrelated spreads or spreads overridden by explicit children do not wrap the caller's children.
    {
      options,
      code: `function BrokenWrapper({ children }) { return <div><FieldLabel {...labelProps}>Title</FieldLabel>{children}</div>; }\n<BrokenWrapper><Checkbox /></BrokenWrapper>`,
      errors: [
        {
          messageId: "missing",
          data: {
            name: "Checkbox",
            missing: "`FieldLabel` or `Field` (or have the `aria-label` or `aria-labelledby` prop)",
          },
        },
      ],
    },
    {
      options,
      code: `function BrokenWrapper(props) { return <div><FieldLabel {...props}>Title</FieldLabel>{props.children}</div>; }\n<BrokenWrapper><Checkbox /></BrokenWrapper>`,
      errors: [
        {
          messageId: "missing",
          data: {
            name: "Checkbox",
            missing: "`FieldLabel` or `Field` (or have the `aria-label` or `aria-labelledby` prop)",
          },
        },
      ],
    },
    {
      options,
      code: `function BrokenWrapper({ children, ...rest }) { return <div><FieldLabel {...rest} />{children}</div>; }\n<BrokenWrapper><Checkbox /></BrokenWrapper>`,
      errors: [
        {
          messageId: "missing",
          data: {
            name: "Checkbox",
            missing: "`FieldLabel` or `Field` (or have the `aria-label` or `aria-labelledby` prop)",
          },
        },
      ],
    },
    {
      options,
      code: `function BrokenWrapper(props) { return <div><FieldLabel {...props} children="Title" />{props.children}</div>; }\n<BrokenWrapper><Checkbox /></BrokenWrapper>`,
      errors: [
        {
          messageId: "missing",
          data: {
            name: "Checkbox",
            missing: "`FieldLabel` or `Field` (or have the `aria-label` or `aria-labelledby` prop)",
          },
        },
      ],
    },
    // Lone lowercase parent is an element: a prop of the same name doesn't stand in for it.
    {
      options: [{ parents: { Checkbox: ["label"] } }],
      code: `<div><Checkbox label="Accept" /></div>`,
      errors: [{ messageId: "missing", data: { name: "Checkbox", missing: "`label`" } }],
    },
    // Cross-file `@systomic-inside` annotations from design-system components.
    {
      filename,
      code: field + `<div><Checkbox /></div>`,
      errors: [
        {
          messageId: "missing",
          data: {
            name: "Checkbox",
            missing: "`FieldLabel` (or have the `aria-label` or `aria-labelledby` prop)",
          },
        },
      ],
    },
    {
      filename,
      code: field + `<div><FieldTitle>Name</FieldTitle></div>`,
      errors: [{ messageId: "missing", data: { name: "FieldTitle", missing: "`Field`" } }],
    },
    // Aliased child import still resolves `@systomic-inside`.
    {
      filename,
      code: `import { Checkbox as Check } from "@/design-system";\n<div><Check /></div>`,
      errors: [
        {
          messageId: "missing",
          data: {
            name: "Check",
            missing: "`FieldLabel` (or have the `aria-label` or `aria-labelledby` prop)",
          },
        },
      ],
    },
  ],
});
