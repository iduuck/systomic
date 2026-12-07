import path from "node:path";
import rule from "../src/rules/required-parts.ts";
import { ruleTester } from "./rule-tester.ts";

const filename = path.join(import.meta.dirname, "fixtures/src/app/page.tsx");
const parts = {
  Accordion: ["AccordionItem", "AccordionTrigger", "AccordionPanel"],
  Dialog: [["DialogContent", "DialogPopup"]],
  "Select.Root": ["Select.Trigger", "Select.Content"],
  Menu: [["MenuTrigger", "anchor"], "MenuContent"],
};
const options = [{ parts }];
const tabs = `import { Tabs, TabsList, TabsTrigger, TabsPanel, TabsContent } from "@/design-system";\n`;
const popover = `import { Popover, PopoverTrigger, PopoverContent } from "@/design-system";\n`;

ruleTester.run("required-parts", rule, {
  valid: [
    {
      options,
      code: `<Accordion><AccordionItem><AccordionTrigger>Q</AccordionTrigger><AccordionPanel>A</AccordionPanel></AccordionItem></Accordion>`,
    },
    // Parts inside a map or a condition.
    {
      options,
      code: `<Accordion>{faqs.map((faq) => <AccordionItem key={faq.id}><AccordionTrigger>{faq.q}</AccordionTrigger>{faq.a && <AccordionPanel>{faq.a}</AccordionPanel>}</AccordionItem>)}</Accordion>`,
    },
    // One of the alternatives.
    { options, code: `<Dialog><DialogPopup /></Dialog>` },
    { options, code: `<Dialog><DialogContent /></Dialog>` },
    // Member names.
    { options, code: `<Select.Root><Select.Trigger /><Select.Content /></Select.Root>` },
    // Aliased imports are matched by their imported name.
    {
      options,
      code: `import { AccordionItem as Item, AccordionTrigger as Trigger, AccordionPanel as Panel } from "@acme/accordion";\n<Accordion><Item><Trigger /><Panel /></Item></Accordion>`,
    },
    // The parts come from a component rendered inside (resolved through imports).
    { options, filename, code: `import { FaqItem } from "./faq-item";\n<Accordion><FaqItem question="Q" answer="A" /></Accordion>` },
    {
      options,
      code: `function Row() { return <AccordionItem><AccordionTrigger /><AccordionPanel /></AccordionItem>; }\n<Accordion><Row /></Accordion>`,
    },
    // Content that can't be seen: wrappers passing children or props through.
    { options, code: `function Faq({ children }) { return <Accordion>{children}</Accordion>; }` },
    { options, code: `function Faq(props) { return <Accordion {...props} />; }` },
    { options, code: `function Faq({ items }) { return <Accordion>{items}</Accordion>; }` },
    { options, code: `<Accordion>{renderItems()}</Accordion>` },
    { options, code: `const items = <AccordionItem />;\n<Accordion>{items}</Accordion>` },
    // Not configured.
    { options, code: `<Tabs><TabsList /></Tabs>` },
    { code: `<Accordion><AccordionItem /></Accordion>` },
    // `@systomic-parts` annotation, with alternatives (`TabsPanel|TabsContent`).
    { filename, code: tabs + `<Tabs><TabsList><TabsTrigger value="a" /></TabsList><TabsContent value="a" /></Tabs>` },
    // A prop alternative (`MenuTrigger|anchor`): an anchored menu needs no trigger.
    { options, code: `<Menu><MenuTrigger /><MenuContent /></Menu>` },
    { options, code: `<Menu open={open} onOpenChange={setOpen}><MenuContent anchor={() => row}>{choice.label}</MenuContent></Menu>` },
    { options, code: `<Menu open><MenuPositioner anchor={{ getBoundingClientRect }}><MenuContent /></MenuPositioner></Menu>` },
    { filename, code: popover + `<Popover open onOpenChange={onOpenChange}><PopoverContent anchor={anchor}>Text</PopoverContent></Popover>` },
    { filename, code: popover + `<Popover><PopoverTrigger /><PopoverContent>Text</PopoverContent></Popover>` },
    // Lowercase parts on their own are elements, not props.
    { options: [{ parts: { Form: ["label", "input"] } }], code: `<Form><label>Name</label><input /></Form>` },
    { options: [{ parts: { Fieldset: [["legend", "label"]] } }], code: `<Fieldset><legend>Name</legend></Fieldset>` },
    // Parts inside the callee expression of a call (e.g. an inline array mapped over).
    { options, code: `<Dialog>{[<DialogContent key="content" />].map((part) => part)}</Dialog>` },
  ],
  invalid: [
    {
      options,
      code: `<Accordion>\n  <AccordionItem>\n    <AccordionTrigger>Can I cancel anytime?</AccordionTrigger>\n  </AccordionItem>\n</Accordion>`,
      errors: [{ messageId: "missing", data: { name: "Accordion", missing: "`AccordionPanel`" }, line: 1 }],
    },
    {
      options,
      code: `<Dialog><DialogTitle /></Dialog>`,
      errors: [{ messageId: "missing", data: { name: "Dialog", missing: "`DialogContent` or `DialogPopup`" } }],
    },
    {
      options,
      code: `<Select.Root><Select.Value /></Select.Root>`,
      errors: [{ messageId: "missing", data: { name: "Select.Root", missing: "`Select.Trigger`, `Select.Content`" } }],
    },
    // A string variable is not elements.
    {
      options,
      code: `const label = "Q";\n<Accordion><AccordionItem><AccordionTrigger>{label}</AccordionTrigger></AccordionItem></Accordion>`,
      errors: [{ messageId: "missing", data: { name: "Accordion", missing: "`AccordionPanel`" } }],
    },
    // A rendered component that doesn't contain the part.
    {
      options,
      code: `function Header() { return <AccordionTrigger />; }\n<Accordion><AccordionItem><Header /></AccordionItem></Accordion>`,
      errors: [{ messageId: "missing", data: { name: "Accordion", missing: "`AccordionPanel`" } }],
    },
    // From the `@systomic-parts` annotation on the design-system component.
    {
      filename,
      code: tabs + `<Tabs><TabsList><TabsTrigger value="a" /></TabsList></Tabs>`,
      errors: [{ messageId: "missing", data: { name: "Tabs", missing: "`TabsPanel` or `TabsContent`" } }],
    },
    // Neither the trigger nor the prop that replaces it.
    {
      options,
      code: `<Menu open><MenuContent /></Menu>`,
      errors: [{ messageId: "missing", data: { name: "Menu", missing: "`MenuTrigger` or the `anchor` prop" } }],
    },
    {
      options,
      code: `<Menu open><MenuContent anchor={undefined} /></Menu>`,
      errors: [{ messageId: "missing", data: { name: "Menu", missing: "`MenuTrigger` or the `anchor` prop" } }],
    },
    ...["void 0", "null", "undefined satisfies unknown", "(undefined as any)"].map((value) => ({
      options,
      code: `<Menu open><MenuContent anchor={${value}} /></Menu>`,
      errors: [{ messageId: "missing" as const, data: { name: "Menu", missing: "`MenuTrigger` or the `anchor` prop" } }],
    })),
    // A lone lowercase part is an element: the prop doesn't stand in for it.
    {
      options: [{ parts: { Form: ["label", "input"] } }],
      code: `<Form label="Name"><input /></Form>`,
      errors: [{ messageId: "missing", data: { name: "Form", missing: "`label`" } }],
    },
    {
      filename,
      code: popover + `<Popover open><PopoverContent>Text</PopoverContent></Popover>`,
      errors: [{ messageId: "missing", data: { name: "Popover", missing: "`PopoverTrigger` or the `anchor` prop" } }],
    },
  ],
});
