import rule from "../src/rules/no-hardcoded-values.ts";
import { ruleTester } from "./rule-tester.ts";

const stylex = `import * as stylex from "@stylexjs/stylex";\n`;

ruleTester.run("no-hardcoded-values", rule, {
  valid: [
    `<div className="rounded-xl p-3 text-sm bg-primary" />`,
    // Tokens and non-length values.
    `<div className="p-[var(--gutter)] p-(--gutter) w-[calc(100%-var(--sidebar))] bg-(--brand) bg-[url(/hero.png)]" />`,
    `<div className="w-[50%] h-[100dvh] z-[60] leading-[1.2] tracking-[-0.01em] grid-cols-[1fr_auto] duration-[250ms]" />`,
    `<div style={{ padding: 0, lineHeight: 1.5, color: "currentColor", width: "100%", gap: "var(--gap)" }} />`,
    `<div style={{ background: "transparent", flex: 1, opacity: 0.5, zIndex: 10 }} />`,
    // Words that aren't colors, and text.
    `<div style={{ background: "repeat", content: "'#fff'", border: "1px solid var(--border)" }} />`,
    `<svg><path fill="currentColor" stroke="none" /></svg>`,
    // Not a style object.
    `const config = { padding: 12, color: "#fff" };`,
    // Token definitions.
    stylex + `export const colors = stylex.defineVars({ primary: "#2563eb", gap: "12px" });`,
    // allow / ignore / ignoreElements.
    { code: `<div className="h-[1px] bg-[#000]" />`, options: [{ allow: ["h-[1px]", "#000"] }] },
    { code: `<svg><path fill="#000" stroke="#fff" /><stop stopColor="#123456" /></svg>`, options: [{ allow: ['fill="#000"', 'stroke="*"', "stopColor=*"] }] },
    { code: `<svg className="w-[18px]" style={{ color: "#fff" }}><path fill="#000" style={{ stroke: "#111" }} /><defs><stop stopColor="#fff" /></defs></svg>`, options: [{ ignoreElements: ["svg"] }] },
    { code: `<motion.svg className={cn("w-[18px]")}><path fill="#000" /></motion.svg>`, options: [{ ignoreElements: ["*.svg"] }] },
    { code: `<div className="p-[12px]" />`, options: [{ ignore: ["**/*.tsx"] }] },
    { code: `<div className="bg-[#fff]" style={{ color: "#fff" }} />`, options: [{ colors: false }] },
    { code: `<div className="p-[13px]" style={{ padding: 13 }} />`, options: [{ lengths: false }] },
  ],
  invalid: [
    {
      code: `<div className="rounded-xl p-[12px]" />`,
      output: `<div className="rounded-xl p-3" />`,
      errors: [{ messageId: "lengthOnScale", data: { found: "p-[12px]", px: "12", replacement: "p-3", scale: "spacing" }, column: 27 }],
    },
    {
      code: `<div className="md:hover:-mt-[6px] h-[1px] gap-[0.5rem] mt-[-4px]" />`,
      output: `<div className="md:hover:-mt-1.5 h-px gap-2 -mt-1" />`,
      errors: [{ messageId: "lengthOnScale" }, { messageId: "lengthOnScale" }, { messageId: "lengthOnScale" }, { messageId: "lengthOnScale" }],
    },
    {
      code: `<div className="ring-[3px] border-[1px] border-t-[2px] rounded-[8px] text-[14px]" />`,
      output: `<div className="ring-3 border border-t-2 rounded-lg text-sm" />`,
      errors: [
        { messageId: "lengthOnScale", data: { found: "ring-[3px]", px: "3", replacement: "ring-3", scale: "width" } },
        { messageId: "lengthOnScale" },
        { messageId: "lengthOnScale" },
        { messageId: "lengthOnScale", data: { found: "rounded-[8px]", px: "8", replacement: "rounded-lg", scale: "radius" } },
        { messageId: "lengthOnScale", data: { found: "text-[14px]", px: "14", replacement: "text-sm", scale: "font size" } },
      ],
    },
    // Custom scales.
    {
      code: `<div className="p-[10px] rounded-[14px]" />`,
      options: [{ spacing: 5, radii: { card: 14 } }],
      output: `<div className="p-2 rounded-card" />`,
      errors: [{ messageId: "lengthOnScale" }, { messageId: "lengthOnScale" }],
    },
    // Custom names win over Tailwind's names for the same value.
    {
      code: `<div className="rounded-[4px] rounded-t-[8px] text-[14px] text-[16px]" />`,
      options: [{ radii: { "1": 4, control: 8 }, fontSizes: { "14-regular": 14, "16-regular": 16 } }],
      output: `<div className="rounded-1 rounded-t-control text-14-regular text-16-regular" />`,
      errors: [
        { messageId: "lengthOnScale", data: { found: "rounded-[4px]", px: "4", replacement: "rounded-1", scale: "radius" } },
        { messageId: "lengthOnScale", data: { found: "rounded-t-[8px]", px: "8", replacement: "rounded-t-control", scale: "radius" } },
        { messageId: "lengthOnScale", data: { found: "text-[14px]", px: "14", replacement: "text-14-regular", scale: "font size" } },
        { messageId: "lengthOnScale", data: { found: "text-[16px]", px: "16", replacement: "text-16-regular", scale: "font size" } },
      ],
    },
    // A Tailwind name redefined to another value no longer matches its old value.
    {
      code: `<div className="rounded-[4px] rounded-[5px]" />`,
      options: [{ radii: { sm: 5 } }],
      output: `<div className="rounded-[4px] rounded-sm" />`,
      errors: [{ messageId: "length", data: { found: "rounded-[4px]" } }, { messageId: "lengthOnScale" }],
    },
    // `extendTailwind: false`: only the configured scales count; `DEFAULT` is the bare `rounded`.
    {
      code: `<div className="rounded-[6px] rounded-t-[8px] rounded-[14px] text-[14px] text-[15px]" />`,
      options: [{ extendTailwind: false, radii: { DEFAULT: 8, card: 14 }, fontSizes: { body: 15 } }],
      output: `<div className="rounded-[6px] rounded-t rounded-card text-[14px] text-body" />`,
      errors: [
        { messageId: "length", data: { found: "rounded-[6px]" } },
        { messageId: "lengthOnScale", data: { found: "rounded-t-[8px]", px: "8", replacement: "rounded-t", scale: "radius" } },
        { messageId: "lengthOnScale" },
        { messageId: "length", data: { found: "text-[14px]" } },
        { messageId: "lengthOnScale" },
      ],
    },
    // Off the scale: no fix.
    {
      code: `<div className="p-[13px] rounded-[10px] text-[13px] w-[calc(100%-12px)] [height:52px]" />`,
      errors: [
        { messageId: "length", data: { found: "p-[13px]" } },
        { messageId: "length", data: { found: "rounded-[10px]" } },
        { messageId: "length", data: { found: "text-[13px]" } },
        { messageId: "length", data: { found: "w-[calc(100%-12px)]" } },
        { messageId: "length", data: { found: "[height:52px]" } },
      ],
    },
    {
      code: `<div className={cn("bg-[#fafafa] text-[rgb(0_0_0/50%)] shadow-[0_1px_2px_rgba(0,0,0,.1)] border-[oklch(0.9_0_0)]")} />`,
      errors: [
        { messageId: "color", data: { found: "bg-[#fafafa]" } },
        { messageId: "color" },
        { messageId: "color" },
        { messageId: "color" },
      ],
    },
    // Inline styles.
    {
      code: `<div style={{ padding: 12, marginTop: "8px", fontSize: "0.875rem", color: "red", backgroundColor: "#fff", boxShadow: "0 1px 2px #0003" }} />`,
      errors: [
        { messageId: "length", data: { found: "padding: 12" } },
        { messageId: "length", data: { found: 'marginTop: "8px"' } },
        { messageId: "length", data: { found: 'fontSize: "0.875rem"' } },
        { messageId: "color", data: { found: 'color: "red"' } },
        { messageId: "color", data: { found: 'backgroundColor: "#fff"' } },
        { messageId: "color", data: { found: 'boxShadow: "0 1px 2px #0003"' } },
      ],
    },
    // StyleX, including conditional values and pseudo blocks.
    {
      code:
        stylex +
        `const styles = stylex.create({ card: { padding: 12, color: { default: "#111", ":hover": "#000" }, ":hover": { borderRadius: 6 } } });`,
      errors: [
        { messageId: "length", data: { found: "padding: 12" } },
        { messageId: "color", data: { found: 'color: "#111"' } },
        { messageId: "color", data: { found: 'color: "#000"' } },
        { messageId: "length", data: { found: "borderRadius: 6" } },
      ],
    },
    // Named colors inside shorthands.
    {
      code: `<div style={{ border: "1px solid red", outline: "2px solid blue" }} />`,
      errors: [
        { messageId: "color", data: { found: 'border: "1px solid red"' } },
        { messageId: "color", data: { found: 'outline: "2px solid blue"' } },
      ],
    },
    // Color attributes.
    {
      code: `<svg><circle fill="#ff0000" stroke="currentColor" /></svg>`,
      errors: [{ messageId: "color", data: { found: 'fill="#ff0000"' } }],
    },
    // `allow` only skips matching color attributes, not others.
    {
      code: `<svg><circle fill="#ff0000" stroke="#00ff00" /></svg>`,
      options: [{ allow: ['fill="*"'] }],
      errors: [{ messageId: "color", data: { found: 'stroke="#00ff00"' } }],
    },
    // `ignoreElements` only skips matching elements and their descendants; siblings and shared classes still report.
    {
      code: `const cls = "p-[12px]"; const x = <><svg className={cls}><path fill="#000" /></svg><div className={cls} /></>;`,
      options: [{ ignoreElements: ["svg"] }],
      output: `const cls = "p-3"; const x = <><svg className={cls}><path fill="#000" /></svg><div className={cls} /></>;`,
      errors: [{ messageId: "lengthOnScale", data: { found: "p-[12px]", px: "12", replacement: "p-3", scale: "spacing" } }],
    },
  ],
});
