import path from "node:path";
import type { RuleTester } from "oxlint/plugins-dev";
import rule from "../src/rules/component-icons.ts";
import { ruleTester } from "./rule-tester.ts";

const filename = path.join(import.meta.dirname, "fixtures/src/app/page.tsx");
const hosts = `import { ActionButton, StatusAlert, SizedChip, PlainDivider } from "@/design-system";\n`;

const configOptions: NonNullable<RuleTester.ValidTestCase["options"]> = [
  {
    components: {
      Button: {
        sources: ["@heroicons/react/16/solid", "@/icons/16/*"],
        props: { size: [16, "sm"], strokeWidth: 1.5 },
      },
      Badge: {
        namePattern: ".*12Icon$",
      },
      Alert: [
        { names: ["InfoIcon", "WarningIcon", "ErrorIcon"] },
        { sources: ["@/icons/status/*"], props: { size: 20 } },
      ],
      Divider: "none",
      Card: {
        sources: ["@heroicons/react/24/outline"],
      },
      "Menu.Item": {
        props: { size: 16 },
      },
      SizedButton: [
        { props: { size: 16 } },
        { when: { size: "lg" }, props: { size: 20 } },
        { when: { size: "xs" }, none: true },
      ],
      IconButton: {
        props: { size: 16 },
      },
    },
  },
];

ruleTester.run("component-icons", rule, {
  valid: [
    // Unconfigured components and non-icon elements are ignored.
    { options: configOptions, code: `import { ArrowRight } from "lucide-react";\n<div><ArrowRight size={24} /></div>` },
    { options: configOptions, code: `<Button><span>Save</span><Spinner /></Button>` },

    // Source + props (AND).
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={16} strokeWidth={1.5} />Add</Button>`,
    },
    {
      options: configOptions,
      code: `import { Arrow } from "@/icons/16/arrow";\n<Button><Arrow size="sm" strokeWidth={1.5} /></Button>`,
    },
    // Icons passed via JSX prop slot.
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button icon={<PlusIcon size={16} strokeWidth={1.5} />}>Add</Button>`,
    },
    // Icon component references passed as props (`icon={Icon}`, `iconStart={on ? IconA : IconB}`).
    {
      options: configOptions,
      code: `import { HomeIcon } from "@heroicons/react/24/outline";\n<Card icon={HomeIcon}>Details</Card>`,
    },
    {
      options: configOptions,
      code: `import { HomeIcon, UserIcon } from "@heroicons/react/24/outline";\n<Card icon={active ? HomeIcon : UserIcon}>Details</Card>`,
    },
    // Wrapper components matching `iconNamePattern` that wrap JSX children (`<IconSwap>`) are not leaf icons.
    {
      options: configOptions,
      code: `import { HomeIcon } from "@heroicons/react/24/outline";\n<Card><IconSwap><HomeIcon /></IconSwap></Card>`,
    },
    // Dynamic icon parameters and local dynamic variables inside functions are ignored.
    {
      options: configOptions,
      code: `function Wrapper({ iconStart: IconStart }: { iconStart: any }) { return <Card><IconStart /></Card>; }`,
    },
    {
      options: configOptions,
      code: `function Wrapper({ status }: { status: string }) { const StatusIcon = getStatusIcon(status); return <Card iconStart={StatusIcon} />; }`,
    },

    // Name pattern.
    { options: configOptions, code: `<Badge><Check12Icon />New</Badge>` },

    // Array of matchers (OR).
    { options: configOptions, code: `<Alert><InfoIcon />Heads up</Alert>` },
    {
      options: configOptions,
      code: `import { Bell } from "@/icons/status/bell";\n<Alert><Bell size={20} />Heads up</Alert>`,
    },

    // Namespace imports (`import * as Icons`).
    {
      options: configOptions,
      code: `import * as Icons from "@/icons/16";\n<Button><Icons.Arrow size={16} strokeWidth={1.5} /></Button>`,
    },

    // Member expression host (`Menu.Item`) and aliased host (`Menu as M`).
    {
      options: configOptions,
      code: `import { Check } from "lucide-react";\n<Menu.Item><Check size={16} /></Menu.Item>`,
    },
    {
      options: configOptions,
      code: `import { Menu as M } from "@acme/menu";\nimport { Check } from "lucide-react";\n<M.Item><Check size={16} /></M.Item>`,
    },

    // Nested hosts: innermost host wins (`Card` expects 24/outline, `Button` expects 16/solid + props).
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\nimport { HomeIcon } from "@heroicons/react/24/outline";\n<Card><HomeIcon /><Button><PlusIcon size={16} strokeWidth={1.5} /></Button></Card>`,
    },
    // Configured host whose name starts with `Icon` is not misclassified as an icon inside an outer host.
    {
      options: configOptions,
      code: `import { Check } from "lucide-react";\n<Card><IconButton><Check size={16} /></IconButton></Card>`,
    },

    // Dynamic icon prop values and spreads are ignored (no false positives).
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={dynamicSize} strokeWidth={1.5} /></Button>`,
    },
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon {...iconProps} /></Button>`,
    },
    // Spread after an earlier static prop can override it (no false positive on icon or host).
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={24} strokeWidth={1.5} {...iconProps} /></Button>`,
    },
    {
      options: configOptions,
      code: `import { Check } from "lucide-react";\n<SizedButton size="xs" {...props}><Check size={16} /></SizedButton>`,
    },
    // Standalone `none` / `*` fallback lines preserved alongside conditional `when:` lines.
    {
      code: `
        /**
         * @systomic-icons none
         * @systomic-icons when:size=lg size=20
         */
        function StrictChip({ size, children }: { size?: string; children?: unknown }) { return <span>{children}</span>; }
        import { Check } from "lucide-react";
        <StrictChip size="lg"><Check size={20} /></StrictChip>
      `,
    },
    {
      code: `
        /**
         * @systomic-icons *
         * @systomic-icons when:size=xs none
         */
        function OpenChip({ size, children }: { size?: string; children?: unknown }) { return <span>{children}</span>; }
        import { Check } from "lucide-react";
        <OpenChip><Check size={24} /></OpenChip>
      `,
    },
    // Annotated self-closing host whose name matches `iconNamePattern` is not treated as an icon inside an outer host.
    {
      options: configOptions,
      code: `
        /** @systomic-icons size=16 */
        function IconAction({ icon }: { icon?: unknown }) { return <button />; }
        import { Check } from "lucide-react";
        <Card><IconAction icon={<Check size={16} />} /></Card>
      `,
    },
    // Function-local component declaration shadows a top-level aliased import.
    {
      options: configOptions,
      code: `
        import { TrashIcon as InfoIcon } from "lucide-react";
        function Panel() {
          function InfoIcon() { return <svg />; }
          return <Alert><InfoIcon /></Alert>;
        }
      `,
    },
    // Static template literal & parenthesized / TS-cast literals.
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={\`sm\`} strokeWidth={1.5 as const} /></Button>`,
    },

    // Conditional host props (`when`).
    {
      options: configOptions,
      code: `import { Check } from "lucide-react";\n<SizedButton><Check size={16} /></SizedButton>`,
    },
    {
      options: configOptions,
      code: `import { Check } from "lucide-react";\n<SizedButton size="lg"><Check size={20} /></SizedButton>`,
    },
    // Indeterminate host prop (dynamic / spread) skips conditional check to avoid false positives.
    {
      options: configOptions,
      code: `import { Check } from "lucide-react";\n<SizedButton size={btnSize}><Check size={20} /></SizedButton>`,
    },
    {
      options: configOptions,
      code: `import { Check } from "lucide-react";\n<SizedButton {...props}><Check size={20} /></SizedButton>`,
    },

    // Local `@systomic-icons` annotation.
    {
      code: `
        /** @systomic-icons *16Icon */
        function LocalBtn({ children }: { children?: unknown }) { return <button>{children}</button>; }
        <LocalBtn><Arrow16Icon /></LocalBtn>
      `,
    },
    // Cross-file `@systomic-icons` annotations via barrel export.
    {
      filename,
      code: `${hosts}import { PlusIcon } from "@heroicons/react/16/solid";\n<ActionButton><PlusIcon size={16} /></ActionButton>`,
    },
    {
      filename,
      code: `${hosts}import { Bell } from "@/icons/status/bell";\n<StatusAlert><InfoIcon /><Bell size={20} /></StatusAlert>`,
    },
    {
      filename,
      code: `${hosts}import { Check } from "lucide-react";\n<SizedChip><Check size={16} /></SizedChip>`,
    },
    {
      filename,
      code: `${hosts}import { Check } from "lucide-react";\n<SizedChip size="lg"><Check size={20} /></SizedChip>`,
    },
    // Config overrides annotation (`*` or `null` disables package annotation).
    {
      filename,
      options: [{ components: { ActionButton: "*" } }],
      code: `${hosts}import { Check } from "lucide-react";\n<ActionButton><Check size={32} /></ActionButton>`,
    },
    {
      filename,
      options: [{ components: { PlainDivider: null } }],
      code: `${hosts}import { Check } from "lucide-react";\n<PlainDivider><Check /></PlainDivider>`,
    },
  ],
  invalid: [
    // Wrong import source.
    {
      options: configOptions,
      code: `import { ArrowRight } from "lucide-react";\n<Button><ArrowRight size={16} strokeWidth={1.5} /></Button>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // Right source, wrong prop value.
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={20} strokeWidth={1.5} /></Button>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // Right source, missing required prop.
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={16} /></Button>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // Explicit undefined/null counts as missing.
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={undefined} strokeWidth={1.5} /></Button>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // Explicit prop AFTER a spread still overrides the spread and is checked.
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon {...iconProps} size={24} /></Button>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // Standalone `none` fallback still forbids icons when `when:` does not match.
    {
      code: `
        /**
         * @systomic-icons none
         * @systomic-icons when:size=lg size=20
         */
        function StrictChip({ size, children }: { size?: string; children?: unknown }) { return <span>{children}</span>; }
        import { Check } from "lucide-react";
        <StrictChip><Check size={20} /></StrictChip>
      `,
      errors: [{ messageId: "noneAllowed" }],
    },
    // Standalone `*` fallback still enforces conditional `when:size=xs none`.
    {
      code: `
        /**
         * @systomic-icons *
         * @systomic-icons when:size=xs none
         */
        function OpenChip({ size, children }: { size?: string; children?: unknown }) { return <span>{children}</span>; }
        import { Check } from "lucide-react";
        <OpenChip size="xs"><Check size={16} /></OpenChip>
      `,
      errors: [{ messageId: "noneAllowed" }],
    },
    // Icon passed in JSX prop slot fails too.
    {
      options: configOptions,
      code: `import { ArrowRight } from "lucide-react";\n<Button icon={<ArrowRight size={24} />}>Go</Button>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // Icon component references in props (direct and inside ternary) are checked too.
    {
      options: configOptions,
      code: `import { ArrowRight } from "lucide-react";\n<Card icon={ArrowRight}>Details</Card>`,
      errors: [{ messageId: "notAllowed" }],
    },
    {
      options: configOptions,
      code: `import { HomeIcon } from "@heroicons/react/24/outline";\nimport { ArrowRight } from "lucide-react";\n<Card icon={active ? HomeIcon : ArrowRight}>Details</Card>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // Wrong name pattern.
    {
      options: configOptions,
      code: `<Badge><Check16Icon />New</Badge>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // Aliased import cannot spoof allowed icon name (`TrashIcon as InfoIcon`).
    {
      options: configOptions,
      code: `import { TrashIcon as InfoIcon } from "lucide-react";\n<Alert><InfoIcon /></Alert>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // `none` forbids all icons.
    {
      options: configOptions,
      code: `import { Check } from "lucide-react";\n<Divider><Check /></Divider>`,
      errors: [{ messageId: "noneAllowed" }],
    },
    // Nested host: inner host's stricter rule still rejects outer host's icon.
    {
      options: configOptions,
      code: `import { HomeIcon } from "@heroicons/react/24/outline";\n<Card><Button><HomeIcon size={16} strokeWidth={1.5} /></Button></Card>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // Conditional host `when`: `size="lg"` overrides default `size=16`, so `size={16}` fails.
    {
      options: configOptions,
      code: `import { Check } from "lucide-react";\n<SizedButton size="lg"><Check size={16} /></SizedButton>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // Conditional host `when` with `none: true`.
    {
      options: configOptions,
      code: `import { Check } from "lucide-react";\n<SizedButton size="xs"><Check size={16} /></SizedButton>`,
      errors: [{ messageId: "noneAllowed" }],
    },
    // Cross-file `@systomic-icons` annotations.
    {
      filename,
      code: `${hosts}import { Check } from "lucide-react";\n<ActionButton><Check size={16} /></ActionButton>`,
      errors: [{ messageId: "notAllowed" }],
    },
    {
      filename,
      code: `${hosts}import { PlusIcon } from "@heroicons/react/16/solid";\n<ActionButton><PlusIcon size={24} /></ActionButton>`,
      errors: [{ messageId: "notAllowed" }],
    },
    {
      filename,
      code: `${hosts}<StatusAlert><TrashIcon /></StatusAlert>`,
      errors: [{ messageId: "notAllowed" }],
    },
    {
      filename,
      code: `${hosts}import { Check } from "lucide-react";\n<SizedChip size="lg"><Check size={16} /></SizedChip>`,
      errors: [{ messageId: "notAllowed" }],
    },
    {
      filename,
      code: `${hosts}import { Check } from "lucide-react";\n<SizedChip size="xs"><Check size={16} /></SizedChip>`,
      errors: [{ messageId: "noneAllowed" }],
    },
    {
      filename,
      code: `${hosts}import { Check } from "lucide-react";\n<PlainDivider><Check /></PlainDivider>`,
      errors: [{ messageId: "noneAllowed" }],
    },
    // Config overrides annotation completely (even when annotation would have allowed it).
    {
      filename,
      options: [{ components: { ActionButton: { props: { size: 20 } } } }],
      code: `${hosts}import { PlusIcon } from "@heroicons/react/16/solid";\n<ActionButton><PlusIcon size={16} /></ActionButton>`,
      errors: [{ messageId: "notAllowed" }],
    },
  ],
});
