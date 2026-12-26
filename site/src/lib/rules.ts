// Site-only metadata for each rule. The rule's documentation itself lives in docs/rules/<id>.md.

export type Severity = "error" | "warn";
export type Fix = "autofix" | null;

export interface Rule {
  /** Canonical v1 rule ID (no plugin prefix). */
  id: string;
  /** Legacy v0.x rule ID, used to locate examples/ and interactive demos. */
  legacyId: string;
  title: string;
  group: GroupId;
  preset: "rule" | "suggestion";
  severity: Severity;
  /** True when the rule also checks .css, .scss, and embedded <style> blocks. */
  css: boolean;
  fix: Fix;
  /** One line for lists and the sidebar search. */
  summary: string;
  /** The lede under the title. */
  lede: string;
  related: string[];
  demo: {
    before: string;
    after: string;
  };
}

export type GroupId = "components" | "motion" | "styling" | "dates";

export const groups: { id: GroupId; title: string }[] = [
  { id: "components", title: "Components" },
  { id: "motion", title: "Motion" },
  { id: "styling", title: "Styling" },
  { id: "dates", title: "Dates" },
];

export const rules: Rule[] = [
  {
    id: "component-icons",
    legacyId: "component-icons",
    title: "Component icons",
    group: "components",
    preset: "rule",
    severity: "error",
    css: false,
    fix: null,
    summary: "Icons inside components that don't match the allowed name, props, or import source.",
    lede: "Buttons expect 16px icons from one set, alerts only allow status icons, and compact variants take none at all. Declare the rule once and every call site is checked.",
    related: ["component-overrides", "require-animated-icon-swap", "require-parts"],
    demo: {
      before: `<ActionButton>
  <ArrowRight size={24} />
  Save
</ActionButton>`,
      after: `<ActionButton>
  <PlusIcon size={16} />
  Save
</ActionButton>`,
    },
  },
  {
    id: "component-overrides",
    legacyId: "component-overrides",
    title: "Component overrides",
    group: "components",
    preset: "rule",
    severity: "error",
    css: false,
    fix: null,
    summary: "Props, classes, and styles a component doesn't allow.",
    lede: "A component says which props, classes, and styles a call site may pass. Everything else stays the component's business, so a Button looks like a Button everywhere.",
    related: ["require-parts", "no-hardcoded-values"],
    demo: {
      before: `<Button className="h-[52px] bg-red-500">
  Delete
</Button>`,
      after: `<Button tone="danger" className="mt-4">
  Delete
</Button>`,
    },
  },
  {
    id: "prefer-component",
    legacyId: "prefer-component",
    title: "Prefer component",
    group: "components",
    preset: "rule",
    severity: "error",
    css: false,
    fix: null,
    summary: "Raw HTML elements where the design system has a component that replaces them.",
    lede: "A raw button next to the design system's Button misses its focus ring, sizes, and states. Declare which element a component replaces once, and every raw use is reported.",
    related: ["component-overrides", "require-parent", "require-parts"],
    demo: {
      before: `<button type="submit">
  Sign up
</button>`,
      after: `<Button type="submit">
  Sign up
</Button>`,
    },
  },
  {
    id: "allowed-children",
    legacyId: "allowed-children",
    title: "Allowed children",
    group: "components",
    preset: "rule",
    severity: "error",
    css: false,
    fix: null,
    summary: "Stray wrappers or wrong primitives directly inside compound containers.",
    lede: "A div wrapped around a TabsTrigger, or a Badge dropped into a ButtonGroup, rarely throws. It breaks roving focus, the ARIA structure or first/last-child styles. Declare the allowed children once and every call site is checked.",
    related: ["require-parent", "require-parts", "component-overrides"],
    demo: {
      before: `<TabsList>
  <div>
    <TabsTrigger value="a" />
  </div>
</TabsList>`,
      after: `<TabsList>
  <TabsTrigger value="a" />
  <TabsTrigger value="b" />
</TabsList>`,
    },
  },
  {
    id: "require-parent",
    legacyId: "required-parent",
    title: "Require parent",
    group: "components",
    preset: "rule",
    severity: "error",
    css: false,
    fix: null,
    summary: "Child components rendered outside a parent they require.",
    lede: "A Checkbox outside a FieldLabel without an aria-label, or a FieldTitle outside a Field, rarely throws. Declare the required parent once and every call site is checked.",
    related: ["require-parts", "component-overrides"],
    demo: {
      before: `<div>
  <Checkbox />
</div>`,
      after: `<FieldLabel>
  <Checkbox />
  Accept terms
</FieldLabel>`,
    },
  },
  {
    id: "require-parts",
    legacyId: "required-parts",
    title: "Require parts",
    group: "components",
    preset: "rule",
    severity: "error",
    css: false,
    fix: null,
    summary: "Composable components rendered without a part they need.",
    lede: "An Accordion without its panel or a Dialog without its title rarely throws. It renders, silently broken or inaccessible. Declare the parts once and every call site is checked.",
    related: ["require-parent", "component-overrides", "no-conditional-overlay"],
    demo: {
      before: `<AccordionItem>
  <AccordionTrigger />
</AccordionItem>`,
      after: `<AccordionItem>
  <AccordionTrigger />
  <AccordionPanel />
</AccordionItem>`,
    },
  },
  {
    id: "no-conditional-overlay",
    legacyId: "no-conditional-overlay",
    title: "No conditional overlay",
    group: "components",
    preset: "rule",
    severity: "error",
    css: false,
    fix: null,
    summary: "Dialogs and sheets rendered conditionally instead of opened through `open`.",
    lede: "An overlay that is unmounted on close can't animate out, and focus doesn't return to the button that opened it. Keep it mounted and pass the condition to `open`.",
    related: ["no-conditional-exit-content", "require-parts", "max-animation-duration"],
    demo: {
      before: `{open && <ConfirmDialog />}`,
      after: `<ConfirmDialog
  open={open}
  onOpenChange={setOpen}
/>`,
    },
  },
  {
    id: "no-conditional-exit-content",
    legacyId: "no-conditional-exit-content",
    title: "No conditional exit content",
    group: "components",
    preset: "rule",
    severity: "warn",
    css: false,
    fix: null,
    summary: "Dialog content that disappears before the dialog has animated out.",
    lede: "When the item a dialog shows is cleared the moment it closes, its content is gone in the first frame and an empty box animates out. Clear it once the exit animation has finished.",
    related: ["no-conditional-overlay", "max-animation-duration"],
    demo: {
      before: `<Dialog
  open={item !== null}
  onOpenChange={() => setItem(null)}
>
  {item && <Details item={item} />}
</Dialog>`,
      after: `<Dialog
  open={open}
  onOpenChange={setOpen}
  onOpenChangeComplete={(open) =>
    !open && setItem(null)
  }
>
  {item && <Details item={item} />}
</Dialog>`,
    },
  },
  {
    id: "require-skeleton",
    legacyId: "enforce-skeleton",
    title: "Require skeleton",
    group: "components",
    preset: "rule",
    severity: "warn",
    css: false,
    fix: null,
    summary: "Loading content that renders nothing instead of a skeleton.",
    lede: "When a component renders nothing while it loads, the content pops in afterwards and pushes everything below it. A skeleton with the final size keeps the layout still.",
    related: ["no-conditional-overlay", "require-parts"],
    demo: {
      before: `{data && <span>{data.name}</span>}`,
      after: `{data ? (
  <span>{data.name}</span>
) : (
  <Skeleton />
)}`,
    },
  },
  {
    id: "max-animation-duration",
    legacyId: "animation-duration",
    title: "Max animation duration",
    group: "motion",
    preset: "rule",
    severity: "warn",
    css: true,
    fix: null,
    summary: "Animations longer than their element allows.",
    lede: "A 180ms dropdown feels more responsive than a 400ms one, even when nothing else changes. Each kind of element gets a ceiling: press feedback, tooltips, menus, toasts, and modals.",
    related: ["require-origin-aware-scale", "require-animated-icon-swap"],
    demo: {
      before: `<Menu className="duration-[400ms]" />`,
      after: `<Menu className="duration-200" />`,
    },
  },
  {
    id: "require-origin-aware-scale",
    legacyId: "origin-aware-scale",
    title: "Require origin-aware scale",
    group: "motion",
    preset: "rule",
    severity: "error",
    css: true,
    fix: null,
    summary: "Popovers and menus that scale in from their center instead of their trigger.",
    lede: "A menu that scales in should grow out of the button that opened it. Without a transform origin it grows from its own center, detached from where you clicked.",
    related: ["max-animation-duration", "no-conditional-overlay"],
    demo: {
      before: `<Menu.Popup
  className="data-[ending-style]:scale-95"
/>`,
      after: `<Menu.Popup
  className="origin-(--transform-origin)
    data-[ending-style]:scale-95"
/>`,
    },
  },
  {
    id: "require-animated-icon-swap",
    legacyId: "animated-icon-swap",
    title: "Require animated icon swap",
    group: "motion",
    preset: "rule",
    severity: "warn",
    css: false,
    fix: null,
    summary: "Two icons swapped by a ternary without animation.",
    lede: "When a copy button turns into a checkmark, a short crossfade tells you something happened. A hard cut reads as a glitch, or isn't noticed at all.",
    related: ["require-animated-text-swap", "max-animation-duration", "require-origin-aware-scale"],
    demo: {
      before: `{copied ? <CheckIcon /> : <CopyIcon />}`,
      after: `<AnimatePresence mode="popLayout">
  <motion.span
    key={copied ? "check" : "copy"}
    initial={{ opacity: 0, scale: 0.8 }}
    animate={{ opacity: 1, scale: 1 }}
    exit={{ opacity: 0, scale: 0.8 }}
  >
    {copied ? <CheckIcon /> : <CopyIcon />}
  </motion.span>
</AnimatePresence>`,
    },
  },
  {
    id: "require-animated-text-swap",
    legacyId: "animated-text-swap",
    title: "Require animated text swap",
    group: "motion",
    preset: "suggestion",
    severity: "warn",
    css: false,
    fix: null,
    summary: "Labels that swap text without animation, so the button jumps in width.",
    lede: "When Copy turns into Copied, the button snaps to its new width and everything next to it shifts. Morphing the text lets the box follow the letters instead.",
    related: ["require-animated-icon-swap", "max-animation-duration"],
    demo: {
      before: `{copied ? "Copied" : "Copy"}`,
      after: `<TextMorph>
  {copied ? "Copied" : "Copy"}
</TextMorph>`,
    },
  },
  {
    id: "prefer-transition",
    legacyId: "prefer-transition",
    title: "Prefer transition",
    group: "motion",
    preset: "suggestion",
    severity: "warn",
    css: true,
    fix: null,
    summary: "Keyframe animations on drawers, sheets, and accordions, which jump when interrupted.",
    lede: "Close a drawer while it is still opening and a keyframe animation snaps it back to its first frame. A transition starts from where the drawer is right now, so it simply turns around.",
    related: ["max-animation-duration", "no-conditional-overlay"],
    demo: {
      before: `<Sheet
  className="data-[state=closed]:animate-out"
/>`,
      after: `<Sheet
  className="transition-transform
    data-[state=closed]:translate-y-full"
/>`,
    },
  },
  {
    id: "prefer-focus-visible",
    legacyId: "focus-visible",
    title: "Prefer focus visible",
    group: "styling",
    preset: "rule",
    severity: "error",
    css: true,
    fix: "autofix",
    summary: "`focus:` and `:focus` instead of `focus-visible`.",
    lede: "`:focus` draws the ring on every click, so it ends up removed or toned down. `:focus-visible` shows it only to keyboard users, who actually need it.",
    related: ["min-hit-area", "min-input-font-size"],
    demo: {
      before: `<button className="focus:ring-2" />`,
      after: `<button className="focus-visible:ring-2" />`,
    },
  },
  {
    id: "min-hit-area",
    legacyId: "hit-slop",
    title: "Min hit area",
    group: "styling",
    preset: "rule",
    severity: "warn",
    css: true,
    fix: null,
    summary: "Small buttons and controls without a larger hit area.",
    lede: "A 16px button looks precise, but a 16px target is easy to miss. Keep its visible size and give it a 24px hit area with a pseudo-element.",
    related: ["prefer-focus-visible", "interactive-cursor"],
    demo: {
      before: `<button
  className="size-4 rounded-full"
/>`,
      after: `<button
  className="relative size-4 rounded-full
    after:absolute after:-inset-1"
/>`,
    },
  },
  {
    id: "interactive-cursor",
    legacyId: "interactive-cursor",
    title: "Interactive cursor",
    group: "styling",
    preset: "rule",
    severity: "warn",
    css: true,
    fix: "autofix",
    summary: "Clickable elements with a cursor that doesn't match the rest of the product.",
    lede: "Some products show the hand on everything you can click, others keep the arrow like native buttons. Either works; a mix of both doesn't. Pick one and every clickable element follows it.",
    related: ["min-hit-area", "require-interactive-select-none"],
    demo: {
      before: `<button
  className="px-3 py-1.5"
/>`,
      after: `<button
  className="px-3 py-1.5 cursor-pointer"
/>`,
    },
  },
  {
    id: "require-interactive-select-none",
    legacyId: "interactive-select-none",
    title: "Require interactive select none",
    group: "styling",
    preset: "rule",
    severity: "warn",
    css: true,
    fix: "autofix",
    summary: "Clickable elements whose label a double click selects.",
    lede: "Double-click a button or drag across a tab and its label turns blue, like text in a document. Native controls never do that. `select-none` keeps it a control.",
    related: ["interactive-cursor", "min-hit-area"],
    demo: {
      before: `<button
  className="px-3 py-1.5"
/>`,
      after: `<button
  className="px-3 py-1.5 select-none"
/>`,
    },
  },
  {
    id: "require-concentric-radius",
    legacyId: "concentric-radius",
    title: "Require concentric radius",
    group: "styling",
    preset: "rule",
    severity: "warn",
    css: true,
    fix: null,
    summary: "Nested rounded corners that don't share a center.",
    lede: "A rounded element inside a padded, rounded parent looks right when both corners share a center: the inner radius is the outer radius minus the padding.",
    related: ["no-hardcoded-values", "require-dropdown-scroll-padding"],
    demo: {
      before: `<div className="rounded-3xl p-2">
  <div className="rounded-3xl" />
</div>`,
      after: `<div className="rounded-3xl p-2">
  <div className="rounded-2xl" />
</div>`,
    },
  },
  {
    id: "require-dropdown-scroll-padding",
    legacyId: "dropdown-scroll-padding",
    title: "Require dropdown scroll padding",
    group: "styling",
    preset: "rule",
    severity: "warn",
    css: true,
    fix: "autofix",
    summary: "Scrolling selects and menus with padding but no `scroll-padding-block`.",
    lede: "When the keyboard moves to an item outside a scrolling list, the browser scrolls it flush against the edge and ignores the padding. Scroll padding keeps the gap.",
    related: ["require-concentric-radius", "require-origin-aware-scale"],
    demo: {
      before: `<Listbox
  className="max-h-48 overflow-y-auto p-2"
/>`,
      after: `<Listbox
  className="max-h-48 overflow-y-auto p-2
    scroll-py-2"
/>`,
    },
  },
  {
    id: "no-hardcoded-values",
    legacyId: "no-hardcoded-values",
    title: "No hardcoded values",
    group: "styling",
    preset: "rule",
    severity: "warn",
    css: false,
    fix: "autofix",
    summary: "Hardcoded lengths and colors, fixed to the scale.",
    lede: "Lengths and colors come from the scale and the tokens. One-off values drift: 13px here, 11px there, a gray that is almost the border color.",
    related: ["prefer-semantic-colors", "require-concentric-radius", "require-tabular-nums"],
    demo: {
      before: `<div
  className="p-[13px] gap-[11px]
    bg-[#f4f4f6]"
/>`,
      after: `<div
  className="p-3 gap-3 bg-muted"
/>`,
    },
  },
  {
    id: "no-native-scrollbar",
    legacyId: "no-native-scrollbar",
    title: "No native scrollbar",
    group: "styling",
    preset: "rule",
    severity: "warn",
    css: true,
    fix: "autofix",
    summary: "Scrolling elements with the wide default scrollbar.",
    lede: "On macOS the scrollbar is a thin overlay. On Windows and Linux it is a 15px gray bar next to every scrolling list and code block. `scrollbar-width: thin` narrows it everywhere.",
    related: ["require-dropdown-scroll-padding", "no-hardcoded-values"],
    demo: {
      before: `<ol className="max-h-48 overflow-y-auto">
  {items}
</ol>`,
      after: `<ol className="max-h-48 overflow-y-auto scrollbar-thin">
  {items}
</ol>`,
    },
  },
  {
    id: "prefer-semantic-colors",
    legacyId: "prefer-semantic-colors",
    title: "Prefer semantic colors",
    group: "styling",
    preset: "rule",
    severity: "warn",
    css: true,
    fix: null,
    summary: "Palette colors like `bg-blue-500` where a semantic color token belongs.",
    lede: "`bg-blue-500` says which blue, not what it is for. Semantic tokens like `bg-primary` map the palette once, in the theme, so a rebrand or a dark mode changes one file instead of every component.",
    related: ["no-hardcoded-values", "component-overrides"],
    demo: {
      before: `<button
  className="bg-blue-500 text-white"
/>`,
      after: `<button
  className="bg-primary
    text-primary-foreground"
/>`,
    },
  },
  {
    id: "require-tabular-nums",
    legacyId: "tabular-nums",
    title: "Require tabular numbers",
    group: "styling",
    preset: "rule",
    severity: "warn",
    css: false,
    fix: "autofix",
    summary: "Elements that only show a number, without tabular figures.",
    lede: "Proportional digits have different widths, so a changing number shakes everything next to it. Tabular figures keep every digit the same width.",
    related: ["no-hardcoded-values", "max-animation-duration"],
    demo: {
      before: `<span>{total}</span>`,
      after: `<span className="tabular-nums">
  {total}
</span>`,
    },
  },
  {
    id: "min-input-font-size",
    legacyId: "input-font-size",
    title: "Min input font size",
    group: "styling",
    preset: "rule",
    severity: "warn",
    css: true,
    fix: null,
    summary: "Text fields below 16px on phones, which iOS Safari zooms into.",
    lede: "iOS Safari zooms the whole page in when a text field under 16px gets focus, and doesn't zoom back out. Keep fields at 16px on phones.",
    related: ["prefer-dvh", "prefer-focus-visible"],
    demo: {
      before: `<input className="text-sm" />`,
      after: `<input className="text-base md:text-sm" />`,
    },
  },
  {
    id: "letter-spacing",
    legacyId: "letter-spacing",
    title: "Letter spacing",
    group: "styling",
    preset: "rule",
    severity: "warn",
    css: true,
    fix: "autofix",
    summary: "Letter spacing outside the allowed range (default -2% to 0%).",
    lede: "Positive tracking on uppercase eyebrows and labels drifts from the type system, and values tighter than -2% crowd glyphs. Keep letter spacing inside one range across em, rem, px, and Tailwind classes.",
    related: ["require-tabular-nums", "no-hardcoded-values"],
    demo: {
      before: `<p className="uppercase tracking-wider">
  Settings
</p>`,
      after: `<p className="tracking-normal">
  Settings
</p>`,
    },
  },
  {
    id: "max-blur",
    legacyId: "max-blur",
    title: "Max blur",
    group: "styling",
    preset: "suggestion",
    severity: "warn",
    css: true,
    fix: "autofix",
    summary: "Blur and backdrop blur over 20px, which get expensive to paint.",
    lede: "Blur gets expensive as the radius grows, most of all in Safari, over large areas and while animating. Past 20px it barely looks different, so keep it there.",
    related: ["prefer-dvh", "max-animation-duration"],
    demo: {
      before: `<div className="backdrop-blur-2xl" />`,
      after: `<div className="backdrop-blur-lg" />`,
    },
  },
  {
    id: "prefer-dvh",
    legacyId: "prefer-dvh",
    title: "Prefer dvh",
    group: "styling",
    preset: "suggestion",
    severity: "warn",
    css: true,
    fix: null,
    summary: "`dvh` instead of `h-screen` / `100vh`.",
    lede: "`100vh` is the viewport with the browser toolbars hidden. While they show, a full-height screen is taller than what you see, and its bottom is cut off.",
    related: ["min-input-font-size", "max-blur"],
    demo: {
      before: `<main className="h-screen" />`,
      after: `<main className="h-dvh" />`,
    },
  },
  {
    id: "prefer-temporal",
    legacyId: "prefer-temporal",
    title: "Prefer Temporal",
    group: "dates",
    preset: "rule",
    severity: "warn",
    css: false,
    fix: "autofix",
    summary: "`Date` instead of Temporal, with the trap each pattern hides.",
    lede: "`Date` parses date-only strings as UTC, counts months from zero, and mixes up moments with calendar dates. Temporal keeps them apart.",
    related: ["prefer-temporal-over-libraries"],
    demo: {
      before: `const date = new Date("2026-12-02");`,
      after: `const date =
  Temporal.PlainDate.from("2026-12-02");`,
    },
  },
  {
    id: "prefer-temporal-over-libraries",
    legacyId: "prefer-temporal-over-libraries",
    title: "Prefer Temporal over libraries",
    group: "dates",
    preset: "rule",
    severity: "warn",
    css: false,
    fix: null,
    summary: "Imports of moment, dayjs, date-fns, luxon, and friends.",
    lede: "Temporal covers parsing, time zones, date math, and formatting. The library you import for that is code your users download for nothing.",
    related: ["prefer-temporal"],
    demo: {
      before: `import { addDays, format } from "date-fns";

format(addDays(date, 7), "PP");`,
      after: `date.add({ days: 7 }).toLocaleString();`,
    },
  },
];

export const ruleById = new Map<string, Rule>(
  rules.flatMap((r) => (r.legacyId !== r.id ? [[r.id, r], [r.legacyId, r]] : [[r.id, r]])),
);

export const legacyToV1Id = new Map(rules.map((r) => [r.legacyId, r.id]));

export function rulesInGroup(group: GroupId) {
  return rules.filter((r) => r.group === group);
}

/** Sidebar order, used for previous / next links. */
export const orderedRules = groups.flatMap((g) => rulesInGroup(g.id));

export const fixLabel: Record<Exclude<Fix, null>, string> = {
  autofix: "Autofix",
};
