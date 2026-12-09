import path from "node:path";
import type { RuleTester } from "oxlint/plugins-dev";
import rule from "../src/rules/component-icons.ts";
import { ruleTester } from "./rule-tester.ts";

const filename = path.join(import.meta.dirname, "fixtures/src/app/page.tsx");
const hosts = `import { ActionButton, StatusAlert, SizedChip, PlainDivider, StrokeButton, UnstyledStrokeButton } from "@/design-system";\n`;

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

    // --- Stroke width: icon usage (Tailwind classes, inline style, JSX prop) ---
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={16} className="stroke-[1.5]" /></Button>`,
    },
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button iconStart={<PlusIcon size={16} className="stroke-[1.5px]" />} />`,
    },
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button iconStart={<PlusIcon size={16} className="[stroke-width:1.5]" />} />`,
    },
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={16} className="[&_path]:stroke-[1.5]" /></Button>`,
    },
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={16} style={{ strokeWidth: 1.5 }} /></Button>`,
    },
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={16} style={{ strokeWidth: "1.5px" }} /></Button>`,
    },
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={16} strokeWidth="1.5px" /></Button>`,
    },
    // Stroke color utilities (`stroke-current`, `stroke-red-500`) do not interfere with `strokeWidth` prop.
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={16} strokeWidth={1.5} className="stroke-current stroke-red-500" /></Button>`,
    },

    // --- Stroke width: host call-site selector (`[&_svg]:stroke-*`) for children, JSX prop, and component-ref prop ---
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button className="[&_svg]:stroke-[1.5]"><PlusIcon size={16} /></Button>`,
    },
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button className="[&>svg]:stroke-[1.5]" iconStart={<PlusIcon size={16} />} />`,
    },
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button className="[&_svg:not([class*='size-'])]:stroke-[1.5]" iconStart={<PlusIcon size={16} />} />`,
    },
    {
      filename,
      code: `${hosts}import { PlusIcon } from "@heroicons/react/16/outline";\n<UnstyledStrokeButton className="[&_svg]:stroke-[1.5]" iconStart={PlusIcon}>Add</UnstyledStrokeButton>`,
    },
    {
      filename,
      code: `${hosts}import { PlusIcon } from "@heroicons/react/16/outline";\n<UnstyledStrokeButton className="[&_svg]:[stroke-width:1.5]" iconStart={<PlusIcon />}>Add</UnstyledStrokeButton>`,
    },
    {
      filename,
      code: `${hosts}import { PlusIcon } from "@heroicons/react/24/outline";\n<UnstyledStrokeButton size="lg" className="[&_svg]:stroke-2" iconStart={PlusIcon}>Add</UnstyledStrokeButton>`,
    },

    // --- Stroke width: cross-file host declaration (`cva` per-size `[&_svg]:stroke-*`) ---
    // Default (`sm`) outline icon via `iconStart={Icon}`, `iconStart={<Icon />}`, and children.
    {
      filename,
      code: `${hosts}import { PlusIcon } from "@heroicons/react/16/outline";\n<StrokeButton iconStart={PlusIcon}>Add</StrokeButton>`,
    },
    {
      filename,
      code: `${hosts}import { PlusIcon } from "@heroicons/react/16/outline";\n<StrokeButton iconStart={<PlusIcon />}>Add</StrokeButton>`,
    },
    {
      filename,
      code: `${hosts}import { PlusIcon } from "@heroicons/react/16/outline";\n<StrokeButton><PlusIcon />Add</StrokeButton>`,
    },
    // Solid variant does not require `strokeWidth`.
    {
      filename,
      code: `${hosts}import { PlusIcon } from "@heroicons/react/16/solid";\n<StrokeButton iconStart={PlusIcon}>Add</StrokeButton>`,
    },
    // `size="lg"` resolves `cva` `lg` branch (`[&_svg]:stroke-2`) for both component-ref and JSX element.
    {
      filename,
      code: `${hosts}import { PlusIcon } from "@heroicons/react/24/outline";\n<StrokeButton size="lg" iconStart={PlusIcon}>Add</StrokeButton>`,
    },
    {
      filename,
      code: `${hosts}import { PlusIcon } from "@heroicons/react/24/outline";\n<StrokeButton size="lg" iconStart={<PlusIcon />}>Add</StrokeButton>`,
    },
    // Same-file host component passing `strokeWidth` directly when rendering `iconStart`.
    {
      code: `
        /**
         * @systomic-icons from:@heroicons/react/16/outline strokeWidth=1.5
         * @systomic-icons when:size=lg from:@heroicons/react/24/outline strokeWidth=2
         */
        function DirectIconButton({ size = "sm", iconStart: IconStart }: { size?: "sm" | "lg"; iconStart?: any }) {
          return <button>{IconStart && <IconStart strokeWidth={size === "lg" ? 2 : 1.5} />}</button>;
        }
        import { PlusIcon as Plus16 } from "@heroicons/react/16/outline";
        import { PlusIcon as Plus24 } from "@heroicons/react/24/outline";
        <>
          <DirectIconButton iconStart={Plus16} />
          <DirectIconButton size="lg" iconStart={Plus24} />
        </>
      `,
    },

    // --- Stroke width: global stylesheet (`settings.systomic.stylesheets`) & `defaultProps` ---
    {
      filename,
      settings: { systomic: { stylesheets: ["src/styles/icon-stroke.css"] } },
      code: `${hosts}import { PlusIcon } from "@heroicons/react/16/outline";\n<UnstyledStrokeButton iconStart={PlusIcon}>Add</UnstyledStrokeButton>`,
    },
    {
      filename,
      settings: { systomic: { stylesheets: ["src/styles/icon-stroke.css"] } },
      code: `${hosts}import { PlusIcon } from "@heroicons/react/16/outline";\n<UnstyledStrokeButton iconStart={<PlusIcon />}>Add</UnstyledStrokeButton>`,
    },
    {
      filename,
      options: [{ defaultProps: { strokeWidth: 1.5 } }],
      code: `${hosts}import { PlusIcon } from "@heroicons/react/16/outline";\n<UnstyledStrokeButton iconStart={PlusIcon}>Add</UnstyledStrokeButton>`,
    },
    {
      filename,
      options: [{ defaultProps: { strokeWidth: 1.5 } }],
      code: `${hosts}import { PlusIcon } from "@heroicons/react/16/outline";\n<UnstyledStrokeButton iconStart={<PlusIcon />}>Add</UnstyledStrokeButton>`,
    },

    // --- Regression tests for edge cases (branches, spreads, local consts, repeated map reads, fallbacks, fractions) ---
    // Inactive conditional branch does not override active branch (`true ? "stroke-[1.5]" : "stroke-2"`).
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={16} className={true ? "stroke-[1.5]" : "stroke-2"} /></Button>`,
    },
    // Dynamic ternary branch resolves to dynamic (no false positive).
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={16} className={thin ? "stroke-[1.5]" : "stroke-2"} /></Button>`,
    },
    // Spread after `style` / `className` can override earlier static width (no false positive).
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={16} style={{ strokeWidth: 2 }} {...iconProps} /></Button>`,
    },
    // Spread inside style object after static `strokeWidth` makes it dynamic.
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={16} style={{ strokeWidth: 2, ...extraStyle }} /></Button>`,
    },
    // Local `const` class inside host component body is resolved.
    {
      code: `
        /** @systomic-icons from:@heroicons/react/16/outline strokeWidth=1.5 */
        function LocalConstBtn({ children }: { children?: unknown }) {
          const classes = "inline-flex [&_svg]:stroke-[1.5]";
          return <button className={classes}>{children}</button>;
        }
        import { PlusIcon } from "@heroicons/react/16/outline";
        <LocalConstBtn><PlusIcon /></LocalConstBtn>
      `,
    },
    // Repeated reads from the same class map (`cn(classes.layout, classes.stroke)`) both resolve.
    {
      code: `
        const classes = { layout: "inline-flex", stroke: "[&_svg]:stroke-[1.5]" };
        /** @systomic-icons from:@heroicons/react/16/outline strokeWidth=1.5 */
        function MapBtn({ children }: { children?: unknown }) {
          return <button className={cn(classes.layout, classes.stroke)}>{children}</button>;
        }
        import { PlusIcon } from "@heroicons/react/16/outline";
        <MapBtn><PlusIcon /></MapBtn>
      `,
    },
    // `||` fallback does not override a statically non-empty left class expression.
    {
      code: `
        const sizeClasses = { sm: "[&_svg]:stroke-[1.5]" };
        /** @systomic-icons from:@heroicons/react/16/outline strokeWidth=1.5 */
        function FallbackBtn({ size = "sm", children }: { size?: "sm"; children?: unknown }) {
          return <button className={sizeClasses[size] || "[&_svg]:stroke-2"}>{children}</button>;
        }
        import { PlusIcon } from "@heroicons/react/16/outline";
        <FallbackBtn><PlusIcon /></FallbackBtn>
      `,
    },
    // Host spread (`<Btn {...props} />`) treats unknown variant props as dynamic instead of forcing default variant.
    {
      code: `
        const variants = cva("inline-flex", {
          variants: { size: { sm: "[&_svg]:stroke-2", lg: "[&_svg]:stroke-[1.5]" } },
          defaultVariants: { size: "sm" },
        });
        /** @systomic-icons from:@heroicons/react/16/outline strokeWidth=1.5 */
        function SpreadHostBtn({ size, iconStart: Icon }: { size?: "sm" | "lg"; iconStart?: any }) {
          return <button className={variants({ size })}>{Icon && <Icon />}</button>;
        }
        import { PlusIcon } from "@heroicons/react/16/outline";
        <SpreadHostBtn {...props} iconStart={PlusIcon} />
      `,
    },
    // Leading-dot fraction (`.5`) normalizes to `0.5`.
    {
      code: `
        /** @systomic-icons from:@heroicons/react/16/outline strokeWidth=0.5 */
        function HairlineBtn({ children }: { children?: unknown }) { return <button>{children}</button>; }
        import { PlusIcon } from "@heroicons/react/16/outline";
        <>
          <HairlineBtn><PlusIcon strokeWidth=".5" /></HairlineBtn>
          <HairlineBtn><PlusIcon className="stroke-[.5]" /></HairlineBtn>
        </>
      `,
    },
    // StyleX `{...stylex.props(...)}` spread with matching `strokeWidth` passes.
    {
      options: configOptions,
      code: `
        import * as stylex from "@stylexjs/stylex";
        import { PlusIcon } from "@heroicons/react/16/solid";
        const styles = stylex.create({ icon: { strokeWidth: 1.5 } });
        <Button><PlusIcon size={16} {...stylex.props(styles.icon)} /></Button>
      `,
    },
    // CSS module hover-only rule (`.icon:hover { stroke-width: 2 }`) does not override base `strokeWidth={1.5}`.
    {
      filename,
      options: configOptions,
      code: `
        import styles from "./icon-hover.module.css";
        import { PlusIcon } from "@heroicons/react/16/solid";
        <Button><PlusIcon size={16} strokeWidth={1.5} className={styles.icon} /></Button>
      `,
    },
    // Returned local JSX variable preserves ancestor `[&_svg]:stroke-[1.5]`.
    {
      code: `
        /** @systomic-icons from:@heroicons/react/16/outline strokeWidth=1.5 */
        function VarReturnBtn({ children }: { children?: unknown }) {
          const content = <button className="[&_svg]:stroke-[1.5]">{children}</button>;
          return content;
        }
        import { PlusIcon } from "@heroicons/react/16/outline";
        <VarReturnBtn><PlusIcon /></VarReturnBtn>
      `,
    },
    // Forwarded icon rendered inside a JSX attribute (`<Layout icon={<IconStart strokeWidth={1.5} />} />`) is resolved.
    {
      code: `
        /** @systomic-icons from:@heroicons/react/16/outline strokeWidth=1.5 */
        function ForwardedIconBtn({ iconStart: IconStart }: { iconStart?: any }) {
          return <Layout icon={IconStart && <IconStart strokeWidth={1.5} />} />;
        }
        import { PlusIcon } from "@heroicons/react/16/outline";
        <ForwardedIconBtn iconStart={PlusIcon} />
      `,
    },
    // CSS module `svg.svgIcon { stroke-width: 1.5 }` matches `<PlusIcon className={styles.svgIcon} />`.
    {
      filename,
      options: configOptions,
      code: `
        import styles from "./icon-hover.module.css";
        import { PlusIcon } from "@heroicons/react/16/solid";
        <Button><PlusIcon size={16} className={styles.svgIcon} /></Button>
      `,
    },
    // CSS module nested conditional descendant (`.nested .special path { stroke-width: 2 }`) does not override `strokeWidth={1.5}`.
    {
      filename,
      options: configOptions,
      code: `
        import styles from "./icon-hover.module.css";
        import { PlusIcon } from "@heroicons/react/16/solid";
        <Button><PlusIcon size={16} strokeWidth={1.5} className={styles.nested} /></Button>
      `,
    },
    // Unknown trailing StyleX argument (`stylex.props(styles.icon, externalStyle)`) can override earlier width.
    {
      options: configOptions,
      code: `
        import * as stylex from "@stylexjs/stylex";
        import { PlusIcon } from "@heroicons/react/16/solid";
        const styles = stylex.create({ icon: { strokeWidth: 2 } });
        <Button><PlusIcon size={16} {...stylex.props(styles.icon, externalStyle)} /></Button>
      `,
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

    // --- Stroke width invalid cases ---
    // Missing strokeWidth on unstyled button fails for both `iconStart={Icon}` and `iconStart={<Icon />}`.
    {
      filename,
      code: `${hosts}import { PlusIcon } from "@heroicons/react/16/outline";\n<UnstyledStrokeButton iconStart={PlusIcon}>Add</UnstyledStrokeButton>`,
      errors: [{ messageId: "notAllowed" }],
    },
    {
      filename,
      code: `${hosts}import { PlusIcon } from "@heroicons/react/16/outline";\n<UnstyledStrokeButton iconStart={<PlusIcon />}>Add</UnstyledStrokeButton>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // Wrong Tailwind `stroke-*` utility on icon usage.
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={16} className="stroke-2" /></Button>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // Stroke color utility (`stroke-red-500`) does not satisfy `strokeWidth`.
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={16} className="stroke-red-500" /></Button>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // Conditional `hover:stroke-[1.5]` does not satisfy base `strokeWidth`.
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={16} className="hover:stroke-[1.5]" /></Button>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // Wrong inline `style={{ strokeWidth }}` on icon usage.
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={16} style={{ strokeWidth: 2 }} /></Button>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // Explicit wrong `strokeWidth` on icon overrides host `[&_svg]:stroke-[1.5]` and fails.
    {
      filename,
      code: `${hosts}import { PlusIcon } from "@heroicons/react/16/outline";\n<StrokeButton iconStart={<PlusIcon strokeWidth={2} />}>Add</StrokeButton>`,
      errors: [{ messageId: "notAllowed" }],
    },
    {
      filename,
      code: `${hosts}import { PlusIcon } from "@heroicons/react/16/outline";\n<StrokeButton><PlusIcon className="stroke-2" />Add</StrokeButton>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // Wrong call-site host selector (`[&_svg]:stroke-2`) overrides host declaration (`1.5`) and fails.
    {
      filename,
      code: `${hosts}import { PlusIcon } from "@heroicons/react/16/outline";\n<StrokeButton className="[&_svg]:stroke-2" iconStart={PlusIcon}>Add</StrokeButton>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // Global stylesheet `svg { stroke-width: 1.5; }` does NOT satisfy `size="lg"` requiring `strokeWidth=2`.
    {
      filename,
      settings: { systomic: { stylesheets: ["src/styles/icon-stroke.css"] } },
      code: `${hosts}import { PlusIcon } from "@heroicons/react/24/outline";\n<UnstyledStrokeButton size="lg" iconStart={PlusIcon}>Add</UnstyledStrokeButton>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // `defaultProps: { strokeWidth: 1.5 }` does NOT satisfy `size="lg"` requiring `strokeWidth=2`.
    {
      filename,
      options: [{ defaultProps: { strokeWidth: 1.5 } }],
      code: `${hosts}import { PlusIcon } from "@heroicons/react/24/outline";\n<UnstyledStrokeButton size="lg" iconStart={<PlusIcon />}>Add</UnstyledStrokeButton>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // Host declaration with mismatched `[&_svg]:stroke-*` for `size="lg"` fails.
    {
      code: `
        const variants = cva("inline-flex", {
          variants: { size: { sm: "[&_svg]:stroke-[1.5]", lg: "[&_svg]:stroke-[1.5]" } },
          defaultVariants: { size: "sm" },
        });
        /**
         * @systomic-icons from:@heroicons/react/16/outline strokeWidth=1.5
         * @systomic-icons when:size=lg from:@heroicons/react/24/outline strokeWidth=2
         */
        function MismatchedBtn({ size, iconStart: Icon }: { size?: "sm" | "lg"; iconStart?: any }) {
          return <button className={variants({ size })}>{Icon && <Icon />}</button>;
        }
        import { PlusIcon } from "@heroicons/react/24/outline";
        <MismatchedBtn size="lg" iconStart={PlusIcon} />
      `,
      errors: [{ messageId: "notAllowed" }],
    },

    // --- Regression invalid cases ---
    // Class selector `[&_.svg-icon]:stroke-[1.5]` does NOT target `svg` elements.
    {
      filename,
      code: `${hosts}import { PlusIcon } from "@heroicons/react/16/outline";\n<UnstyledStrokeButton className="[&_.svg-icon]:stroke-[1.5]" iconStart={PlusIcon}>Add</UnstyledStrokeButton>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // Unrelated sibling element with `[&_svg]:stroke-[1.5]` does NOT style `{children}`.
    {
      code: `
        /** @systomic-icons from:@heroicons/react/16/outline strokeWidth=1.5 */
        function SiblingBtn({ children }: { children?: unknown }) {
          return <div><span className="[&_svg]:stroke-[1.5]" />{children}</div>;
        }
        import { PlusIcon } from "@heroicons/react/16/outline";
        <SiblingBtn><PlusIcon /></SiblingBtn>
      `,
      errors: [{ messageId: "notAllowed" }],
    },
    // Explicit wrong `style` AFTER spread still fails.
    {
      options: configOptions,
      code: `import { PlusIcon } from "@heroicons/react/16/solid";\n<Button><PlusIcon size={16} {...iconProps} style={{ strokeWidth: 2 }} /></Button>`,
      errors: [{ messageId: "notAllowed" }],
    },
    // StyleX `{...stylex.props(...)}` spread with disallowed `strokeWidth` is still reported.
    {
      options: configOptions,
      code: `
        import * as stylex from "@stylexjs/stylex";
        import { PlusIcon } from "@heroicons/react/16/solid";
        const styles = stylex.create({ icon: { strokeWidth: 2 } });
        <Button><PlusIcon size={16} {...stylex.props(styles.icon)} /></Button>
      `,
      errors: [{ messageId: "notAllowed" }],
    },
    // Static StyleX width AFTER unknown argument still overrides it and is reported.
    {
      options: configOptions,
      code: `
        import * as stylex from "@stylexjs/stylex";
        import { PlusIcon } from "@heroicons/react/16/solid";
        const styles = stylex.create({ icon: { strokeWidth: 2 } });
        <Button><PlusIcon size={16} {...stylex.props(externalStyle, styles.icon)} /></Button>
      `,
      errors: [{ messageId: "notAllowed" }],
    },
    // Spread of a fixed StyleX array (`...stylex.props(...[styles.icon])`) is evaluated and reported.
    {
      options: configOptions,
      code: `
        import * as stylex from "@stylexjs/stylex";
        import { PlusIcon } from "@heroicons/react/16/solid";
        const styles = stylex.create({ icon: { strokeWidth: 2 } });
        <Button><PlusIcon size={16} {...stylex.props(...[styles.icon])} /></Button>
      `,
      errors: [{ messageId: "notAllowed" }],
    },
  ],
});
