import path from "node:path";
import { describe, expect, it } from "vitest";
import rule, { classReachesIn, selectorReachesIn } from "../src/rules/no-reach-in.ts";
import { parseClass } from "../src/utils/classes.ts";
import { ruleTester } from "./rule-tester.ts";

const filename = path.join(import.meta.dirname, "fixtures/src/app/page.tsx");
const sealedFile = path.join(import.meta.dirname, "fixtures/src/design-system/components/sealed.tsx");
const ds = `import { SealedButton, SealedCard, Tile } from "@/design-system";\n`;
const reaches = (raw: string) => classReachesIn(parseClass(raw));

describe("classReachesIn", () => {
  it("flags descendant and child selectors after `&`", () => {
    for (const raw of [
      "[&_svg]:size-5",
      "[&>svg]:size-5",
      "[&>div]:p-6",
      "[&_*]:text-sm",
      "[&_[data-slot=icon]]:size-4",
      "[&:hover_svg]:opacity-50",
      "[&[data-open]>div]:p-2",
      "[.dark_&_svg]:text-white",
      "*:p-2",
      "**:data-[slot=icon]:text-red-500",
      "rtl:[&_svg]:rotate-180",
      "md:hover:*:underline",
      "[&_svg]:size-5!",
    ]) {
      expect(reaches(raw), raw).toBe(true);
    }
  });

  it("ignores the component itself, its ancestors and siblings", () => {
    for (const raw of [
      "mt-4",
      "[&:hover]:opacity-90",
      "[&:has(>img)]:p-0",
      "[&:not(:first-child)]:mt-2",
      "[.dark_&]:bg-zinc-800",
      "[&+p]:mt-2",
      "[&~p_svg]:mt-2",
      "[&+&]:ml-2",
      "[&.active]:font-bold",
      "[@media(min-width:40rem)]:p-4",
      "group-hover:opacity-50",
      "group-[&_svg]:opacity-50",
      "peer-checked:bg-primary",
      "md:hover:bg-muted",
      "has-[svg]:pl-2",
      "has-[>img]:p-0",
      "not-[&_svg]:pl-2",
      "data-[state=open]:bg-muted",
      "in-[.card]:p-2",
      "[&\\_x]:p-2",
    ]) {
      expect(reaches(raw), raw).toBe(false);
    }
  });

  it("reads Tailwind's escaped space as a descendant combinator", () => {
    expect(selectorReachesIn("&\\ svg")).toBe(true);
  });
});

ruleTester.run("no-reach-in", rule, {
  valid: [
    // Classes on the component itself, its ancestors and siblings.
    { filename, code: ds + `<SealedButton className="mt-4 [&:hover]:opacity-90 [.dark_&]:bg-zinc-800">Save</SealedButton>` },
    { filename, code: ds + `<SealedButton className="[&+&]:ml-2 [&+p]:mt-2 [&:has(>img)]:p-0 group-hover:opacity-50 peer-checked:mt-2" />` },
    { filename, code: ds + `<SealedButton className="has-[svg]:pl-2 not-[&_svg]:pl-2 has-[>img]:p-0 md:hover:bg-muted" />` },
    // Props instead of classes.
    { filename, code: ds + `<SealedButton iconSize="lg">Save</SealedButton>` },
    // Slot class props are the component's own API.
    { filename, code: ds + `<SealedButton iconClassName="[&_path]:stroke-2" />` },
    // Unannotated, unlisted components aren't checked.
    { filename, code: `import { Button } from "@/design-system";\n<Button className="[&_svg]:size-5" />` },
    { filename, code: `function Local(props: { className?: string }) { return null }\n<Local className="[&_svg]:size-5" />` },
    // Host elements aren't checked.
    { filename, code: `<div className="[&_svg]:size-5 *:p-2" />` },
    // Nested elements: only the root className of a sealed component counts.
    { filename, code: ds + `<SealedButton><span className="[&_svg]:size-5" /></SealedButton>` },
    // Allowlist from the annotation: exact, comma-separated, glob in the utility, several `except:`, several lines.
    { filename, code: ds + `<Tile className="[&_svg]:shrink-0 [&_svg]:size-6 *:min-w-0 [&>p]:truncate" />` },
    // Runtime-only classes are skipped.
    { filename, code: ds + `declare const extra: string;\n<SealedButton className={extra} />` },
    { filename, code: ds + `declare const tag: string;\n<SealedButton className={\`[&_\${tag}]:size-5\`} />` },
    { filename, code: ds + `declare function getClasses(): string;\n<SealedButton className={getClasses()} />` },
    // A sealed component's own file may style its insides.
    { filename: sealedFile, code: `/** @systomic-sealed */\nexport function SealedButton(props: { className?: string }) { return null }\n<SealedButton className="[&_svg]:size-3" />` },
    // Configured components in their own definition file.
    {
      filename,
      code: `export function Card(props: { className?: string }) { return <div className={props.className} /> }\n<Card className="[&>div]:p-6" />`,
      options: [{ components: ["Card"] }],
    },
    // Unsealed parts of a namespace stay unchecked.
    { filename, code: `import * as Select from "@/design-system/components/select";\n<Select.Content className="[&_svg]:size-5" />` },
    // Other attributes aren't checked unless configured.
    { filename, code: ds + `<SealedButton data-class="[&_svg]:size-5" />` },
  ],
  invalid: [
    {
      filename,
      code: ds + `<SealedButton className="[&_svg]:size-5">Save</SealedButton>`,
      errors: [{ messageId: "reachIn", data: { component: "SealedButton", found: "[&_svg]:size-5" } }],
    },
    {
      filename,
      code: ds + `<SealedCard className="mt-4 [&>div]:p-6">…</SealedCard>`,
      errors: [{ messageId: "reachIn", data: { component: "SealedCard", found: "[&>div]:p-6" }, line: 2, column: 28, endColumn: 39 }],
    },
    {
      filename,
      code: `import * as Select from "@/design-system/components/select";\n<Select.Trigger className="**:data-[slot=icon]:text-red-500" />`,
      errors: [{ messageId: "reachIn", data: { component: "Select.Trigger", found: "**:data-[slot=icon]:text-red-500" } }],
    },
    // Every reaching class, including `*:`, `[&_*]`, attribute selectors and prefix chains.
    {
      filename,
      code: ds + `<SealedButton className="*:p-2 [&_*]:text-sm [&_[data-slot=icon]]:size-4 rtl:[&_svg]:rotate-180 md:hover:[&>svg]:opacity-50" />`,
      errors: [
        { messageId: "reachIn", data: { component: "SealedButton", found: "*:p-2" } },
        { messageId: "reachIn", data: { component: "SealedButton", found: "[&_*]:text-sm" } },
        { messageId: "reachIn", data: { component: "SealedButton", found: "[&_[data-slot=icon]]:size-4" } },
        { messageId: "reachIn", data: { component: "SealedButton", found: "rtl:[&_svg]:rotate-180" } },
        { messageId: "reachIn", data: { component: "SealedButton", found: "md:hover:[&>svg]:opacity-50" } },
      ],
    },
    // `class` as well as `className`.
    {
      filename,
      code: ds + `<SealedButton class="[&_svg]:size-5" />`,
      errors: [{ messageId: "reachIn" }],
    },
    // Classes outside the allowlist are still reported.
    {
      filename,
      code: ds + `<Tile className="[&_svg]:shrink-0 [&_svg]:text-red-500 [&>p]:text-sm *:min-w-0 **:min-w-0" />`,
      errors: [
        { messageId: "reachIn", data: { component: "Tile", found: "[&_svg]:text-red-500" } },
        { messageId: "reachIn", data: { component: "Tile", found: "[&>p]:text-sm" } },
        { messageId: "reachIn", data: { component: "Tile", found: "**:min-w-0" } },
      ],
    },
    // Renamed imports resolve to the annotated declaration.
    {
      filename,
      code: `import { SealedButton as PrimaryButton } from "@/design-system";\n<PrimaryButton className="[&_svg]:size-5" />`,
      errors: [{ messageId: "reachIn", data: { component: "PrimaryButton", found: "[&_svg]:size-5" } }],
    },
    // Package imports with a `source` condition.
    {
      filename,
      code: `import { MenuItem } from "@acme/source-ui";\n<MenuItem className="[&_svg]:size-5" />`,
      errors: [{ messageId: "reachIn", data: { component: "MenuItem", found: "[&_svg]:size-5" } }],
    },
    // Configured components, by local, imported and member name.
    {
      filename,
      code: `import { Button, Card } from "@/design-system";\n<><Button className="[&_svg]:size-5" /><Card className="[&>div]:p-6 mt-2" /></>`,
      options: [{ components: ["Button", "Card"] }],
      errors: [
        { messageId: "reachIn", data: { component: "Button", found: "[&_svg]:size-5" } },
        { messageId: "reachIn", data: { component: "Card", found: "[&>div]:p-6" } },
      ],
    },
    {
      filename,
      code: `import { Button as Btn } from "some-ui";\n<Btn className="[&_svg]:size-5" />`,
      options: [{ components: ["Button"] }],
      errors: [{ messageId: "reachIn", data: { component: "Btn", found: "[&_svg]:size-5" } }],
    },
    {
      filename,
      code: `import { Select } from "radix-ui";\n<><Select.Trigger className="*:p-2" /><Select.Content className="*:p-2" /></>`,
      options: [{ components: ["Select.Trigger"] }],
      errors: [{ messageId: "reachIn", data: { component: "Select.Trigger", found: "*:p-2" } }],
    },
    // Through `cn`, `clsx`, variables and `tv` slots.
    {
      filename,
      code: ds + `const cn = (...c: unknown[]) => "";\ndeclare const active: boolean;\n<SealedButton className={cn("mt-2", active && "[&_svg]:text-primary", { "[&>span]:hidden": active })} />`,
      errors: [
        { messageId: "reachIn", data: { component: "SealedButton", found: "[&_svg]:text-primary" } },
        { messageId: "reachIn", data: { component: "SealedButton", found: "[&>span]:hidden" } },
      ],
    },
    {
      filename,
      code: ds + `const classes = "[&_svg]:size-5";\n<SealedButton className={classes} />`,
      errors: [{ messageId: "reachIn", line: 3 }],
    },
    {
      filename,
      code:
        ds +
        `import { tv } from "tailwind-variants";\nconst toolbar = tv({ slots: { root: "flex", action: "mt-2 [&_svg]:size-5" } });\nconst { action } = toolbar();\n<SealedButton className={action()} />`,
      errors: [{ messageId: "reachIn", data: { component: "SealedButton", found: "[&_svg]:size-5" } }],
    },
    {
      filename,
      code:
        ds +
        `import { cva } from "class-variance-authority";\nconst item = cva("[&>svg]:size-4", { variants: { size: { lg: "*:p-4" } } });\n<SealedCard className={item({ size: "lg" })} />`,
      errors: [
        { messageId: "reachIn", data: { component: "SealedCard", found: "[&>svg]:size-4" } },
        { messageId: "reachIn", data: { component: "SealedCard", found: "*:p-4" } },
      ],
    },
    // Static parts of a template literal are still read.
    {
      filename,
      code: ds + `declare const size: string;\n<SealedButton className={\`mt-2 \${size} [&_svg]:size-5\`} />`,
      errors: [{ messageId: "reachIn", data: { component: "SealedButton", found: "[&_svg]:size-5" } }],
    },
    // A sibling file of the definition is a call site like any other.
    {
      filename: path.join(import.meta.dirname, "fixtures/src/design-system/components/toolbar.tsx"),
      code: `import { SealedButton } from "./sealed";\n<SealedButton className="[&_svg]:size-3" />`,
      errors: [{ messageId: "reachIn" }],
    },
    // Configured attributes.
    {
      filename,
      code: ds + `<SealedButton tw="[&_svg]:size-5" className="[&_svg]:size-5" />`,
      options: [{ attributes: ["tw"] }],
      errors: [{ messageId: "reachIn", column: 18 }],
    },
  ],
});
