import rule from "../src/rules/prefer-semantic-colors.ts";
import { ruleTester } from "./rule-tester.ts";

const stylex = `import * as stylex from "@stylexjs/stylex";\nimport { colors } from "./tokens.stylex";\n`;

ruleTester.run("prefer-semantic-colors", rule, {
  valid: [
    // Semantic tokens.
    `<div className="bg-primary text-muted-foreground border-border ring-ring/50 fill-current stroke-transparent" />`,
    `<div className="bg-(--color-surface) text-[var(--color-danger)] shadow-lg text-sm border-2 bg-linear-to-r" />`,
    `<div style={{ color: "var(--color-foreground)", backgroundColor: "currentColor", border: "1px solid var(--border)" }} />`,
    // Utilities that only look like colors.
    `<div className="text-shadow-lg ring-2 outline-offset-2 divide-y from-0% to-100% bg-size-[auto_100%]" />`,
    // Raw colors are `no-hardcoded-values`' business unless `hardcoded` is on.
    `<div className="bg-[#fff]" style={{ color: "#111" }}><svg fill="#f00" /></div>`,
    // Token definitions: not style objects, or custom properties.
    stylex + `export const theme = stylex.defineVars({ primary: colors.blue500, danger: "var(--color-red-600)" });`,
    `const palette = { accent: "var(--color-blue-500)" };`,
    `<div style={{ "--accent": "var(--color-blue-500)" }} />`,
    stylex + `const styles = stylex.create({ card: { color: colors.foreground, backgroundColor: theme.surface } });`,
    // Longer semantic names that start with a palette name.
    `<div className="[color:theme(colors.white-foreground)] bg-(--color-white-soft)" />`,
    // Not colors, even with `hardcoded`: keywords, text, non-color words.
    {
      code: `<div style={{ background: "repeat", content: "'#fff'", outline: "none" }}><svg fill="none" stroke="currentColor" /></div>`,
      options: [{ hardcoded: true }],
    },
    // Not a palette name.
    `<div className="bg-blueish text-blue bg-brand-500" />`,
    // allow / ignore / extendTailwind.
    { code: `<div className="bg-white text-black/80 hover:bg-gray-100" />`, options: [{ allow: ["white", "text-black*", "gray-*"] }] },
    { code: `<div className="bg-blue-500" />`, options: [{ ignore: ["**/*.tsx"] }] },
    {
      code: `<svg className="text-gray-400" style={{ color: "var(--color-blue-500)" }}><path fill="var(--color-red-500)" className={cn("stroke-white")} /><defs><stop stopColor="#fff" /></defs></svg>`,
      options: [{ ignoreElements: ["svg"], hardcoded: true }],
    },
    { code: `<motion.svg className="fill-blue-500"><path stroke="var(--color-gray-900)" /></motion.svg>`, options: [{ ignoreElements: ["*.svg"] }] },
    { code: `<div className="bg-blue-500 text-white" />`, options: [{ extendTailwind: false, palette: ["brand"] }] },
  ],
  invalid: [
    {
      code: `<div className="rounded-xl bg-blue-500 text-white" />`,
      errors: [
        { messageId: "palette", data: { found: "bg-blue-500", color: "blue-500" }, column: 27 },
        { messageId: "palette", data: { found: "text-white", color: "white" }, column: 39 },
      ],
    },
    // Variants, opacity, important and every color utility.
    {
      code: `<div className={cn("md:hover:bg-zinc-900/80 !text-gray-50 border-t-slate-200 ring-offset-sky-300 from-rose-500 via-pink-400/(--alpha) decoration-amber-600 shadow-black/5 text-shadow-red-500 inset-ring-blue-950")} />`,
      errors: [
        { messageId: "palette", data: { found: "md:hover:bg-zinc-900/80", color: "zinc-900" } },
        { messageId: "palette", data: { found: "!text-gray-50", color: "gray-50" } },
        { messageId: "palette", data: { found: "border-t-slate-200", color: "slate-200" } },
        { messageId: "palette", data: { found: "ring-offset-sky-300", color: "sky-300" } },
        { messageId: "palette", data: { found: "from-rose-500", color: "rose-500" } },
        { messageId: "palette", data: { found: "via-pink-400/(--alpha)", color: "pink-400" } },
        { messageId: "palette", data: { found: "decoration-amber-600", color: "amber-600" } },
        { messageId: "palette", data: { found: "shadow-black/5", color: "black" } },
        { messageId: "palette", data: { found: "text-shadow-red-500", color: "red-500" } },
        { messageId: "palette", data: { found: "inset-ring-blue-950", color: "blue-950" } },
      ],
    },
    // Palette variables in arbitrary values.
    {
      code: `<div className="bg-(--color-blue-500) text-[var(--color-red-600)] [color:theme(colors.gray.400)] border-(color:--gray-9)" />`,
      errors: [
        { messageId: "palette", data: { found: "bg-(--color-blue-500)", color: "blue-500" } },
        { messageId: "palette", data: { found: "text-[var(--color-red-600)]", color: "red-600" } },
        { messageId: "palette", data: { found: "[color:theme(colors.gray.400)]", color: "gray-400" } },
        { messageId: "palette", data: { found: "border-(color:--gray-9)", color: "gray-9" } },
      ],
    },
    // Custom palette families.
    {
      code: `<div className="bg-brand-500 text-ocean-100" />`,
      options: [{ palette: ["brand", "ocean"] }],
      errors: [
        { messageId: "palette", data: { found: "bg-brand-500", color: "brand-500" } },
        { messageId: "palette", data: { found: "text-ocean-100", color: "ocean-100" } },
      ],
    },
    // Inline styles.
    {
      code: `<div style={{ color: "var(--color-gray-900)", border: "1px solid var(--color-gray-200)", boxShadow: \`0 0 0 1px \${"var(--blue-500)"}\` }} />`,
      errors: [
        { messageId: "palette", data: { found: 'color: "var(--color-gray-900)"', color: "gray-900" } },
        { messageId: "palette", data: { found: 'border: "1px solid var(--color-gray-200)"', color: "gray-200" } },
        { messageId: "palette", data: { found: 'boxShadow: `0 0 0 1px ${"var(--blue-500)"}`', color: "blue-500" } },
      ],
    },
    // StyleX: palette tokens from `defineVars`, conditional values, pseudo blocks.
    {
      code:
        stylex +
        `const styles = stylex.create({ card: { color: colors.gray900, backgroundColor: { default: colors.white, ":hover": colors.blue[50] }, ":hover": { borderColor: active ? colors.blue_500 : colors.border } } });`,
      errors: [
        { messageId: "palette", data: { found: "color: colors.gray900", color: "gray-900" } },
        { messageId: "palette", data: { found: "backgroundColor: colors.white", color: "white" } },
        { messageId: "palette", data: { found: "backgroundColor: colors.blue[50]", color: "blue-50" } },
        { messageId: "palette", data: { found: "borderColor: active ? colors.blue_500 : colors.border", color: "blue-500" } },
      ],
    },
    // Color attributes.
    {
      code: `<svg><circle fill="var(--color-red-500)" stroke={colors.gray400} /></svg>`,
      errors: [
        { messageId: "palette", data: { found: 'fill="var(--color-red-500)"', color: "red-500" } },
        { messageId: "palette", data: { found: "stroke={colors.gray400}", color: "gray-400" } },
      ],
    },
    // `hardcoded: true` reports raw colors as well (pair with `no-hardcoded-values`' `colors: false`).
    {
      code: `<div className="bg-[#fafafa] text-[rgb(0_0_0/50%)]" style={{ color: "red", boxShadow: "0 1px 2px #0003" }}><svg fill="#f00" /></div>`,
      options: [{ hardcoded: true }],
      errors: [
        { messageId: "hardcoded", data: { found: "bg-[#fafafa]" } },
        { messageId: "hardcoded", data: { found: "text-[rgb(0_0_0/50%)]" } },
        { messageId: "hardcoded", data: { found: 'color: "red"' } },
        { messageId: "hardcoded", data: { found: 'boxShadow: "0 1px 2px #0003"' } },
        { messageId: "hardcoded", data: { found: 'fill="#f00"' } },
      ],
    },
    // Named colors in shorthands and color attributes.
    {
      code: `<div style={{ border: "1px solid red", background: "white no-repeat" }}><svg fill="red" stroke={"blue"} /></div>`,
      options: [{ hardcoded: true }],
      errors: [
        { messageId: "hardcoded", data: { found: 'border: "1px solid red"' } },
        { messageId: "hardcoded", data: { found: 'background: "white no-repeat"' } },
        { messageId: "hardcoded", data: { found: 'fill="red"' } },
        { messageId: "hardcoded", data: { found: 'stroke={"blue"}' } },
      ],
    },
    // `ignoreElements` only skips matching elements and their descendants; siblings and shared classes still report.
    {
      code: `const cls = "bg-blue-500"; const x = <><svg className={cls}><path fill="var(--color-red-500)" /></svg><div className={cls} /></>;`,
      options: [{ ignoreElements: ["svg"] }],
      errors: [{ messageId: "palette", data: { found: "bg-blue-500", color: "blue-500" } }],
    },
  ],
});
