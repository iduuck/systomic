import stylelint from "stylelint";
import postcssScss from "postcss-scss";
import { describe, expect, it } from "vitest";
import config from "../configs/stylelint.mjs";

async function lint(code: string, options: { fix?: boolean; scss?: boolean; rules?: Record<string, unknown> } = {}) {
  const result = await stylelint.lint({
    code,
    config: { ...config, rules: { ...config.rules, ...options.rules } },
    fix: options.fix ?? false,
    customSyntax: options.scss ? postcssScss : undefined,
  });
  const warnings = result.results[0]?.warnings ?? [];
  return {
    warnings: warnings.map((warning) => `${warning.line}:${warning.rule}:${warning.severity}`),
    messages: warnings.map((warning) => warning.text),
    columns: warnings.map((warning) => warning.column),
    code: result.code,
  };
}

describe("systomic/focus-visible (stylelint)", () => {
  it("reports and fixes :focus", async () => {
    const code = ".button:focus { outline: 2px solid; }\n.link:hover:focus, .x:focus-within, input:focus { color: var(--accent); }";
    expect((await lint(code)).warnings).toEqual(["1:systomic/focus-visible:error", "2:systomic/focus-visible:error"]);
    expect((await lint(code, { fix: true })).code).toBe(
      ".button:focus-visible { outline: 2px solid; }\n.link:hover:focus-visible, .x:focus-within, input:focus { color: var(--accent); }",
    );
  });

  it("fixes @apply focus variants", async () => {
    const code = ".button { @apply p-2 focus:ring-2 group-focus:underline; }";
    expect((await lint(code)).warnings).toHaveLength(2);
    expect((await lint(code, { fix: true })).code).toBe(".button { @apply p-2 focus-visible:ring-2 group-focus-visible:underline; }");
  });
});

describe("systomic/prefer-dvh (stylelint)", () => {
  it("warns on 100vh heights and h-screen, without fixing", async () => {
    const code = ".page { min-height: 100vh; width: 100vw; }\n.hero { height: calc(100vh - 4rem); }\n.full { @apply h-screen; }";
    const result = await lint(code, { fix: true });
    expect(result.warnings).toEqual(["1:systomic/prefer-dvh:warning", "2:systomic/prefer-dvh:warning", "3:systomic/prefer-dvh:warning"]);
    expect(result.code).toBe(code);
  });
});

describe("systomic/origin-aware-scale (stylelint)", () => {
  it("reports positioned overlays that scale without an origin", async () => {
    const code = `
.menu[data-side] { transition: transform 150ms; }
.menu[data-state="closed"] { transform: scale(0.95); }

.tip[role="tooltip"] { animation: zoom 150ms; }
@keyframes zoom { from { transform: scale(0.9); } }

.popover { @apply data-[side=bottom]:slide-in-from-top-2 data-[state=open]:zoom-in-95; }
`;
    expect((await lint(code)).warnings).toEqual([
      "3:systomic/origin-aware-scale:error",
      "5:systomic/origin-aware-scale:error",
      "8:systomic/origin-aware-scale:error",
    ]);
  });

  it("accepts an origin and ignores scaling that isn't an overlay", async () => {
    const code = `
.menu[data-side] { transform-origin: var(--radix-dropdown-menu-content-transform-origin); transition: transform 150ms; }
.menu[data-state="closed"] { transform: scale(0.95); }
.popover { @apply origin-(--transform-origin) data-[side=bottom]:zoom-in-95; }
.icon-button { transition: transform 100ms; }
.icon-button:active { transform: scale(0.9); }
.dialog[role="dialog"] { animation: zoom 150ms; }
@keyframes zoom { from { transform: scale(0.9); } }
`;
    expect((await lint(code)).warnings).toEqual([]);
  });

  it("requires a variable when configured, and reads SCSS nesting", async () => {
    const code = `.popup {\n  transform-origin: top;\n  &[data-side="bottom"] { transition: transform 150ms; }\n  &[data-starting-style] { transform: scale(0.9); }\n}`;
    expect((await lint(code, { scss: true })).warnings).toEqual([]);
    const strict = await lint(code, { scss: true, rules: { "systomic/origin-aware-scale": [true, { requireVariable: true }] } });
    expect(strict.warnings).toEqual(["4:systomic/origin-aware-scale:error"]);
  });
});

describe("systomic/input-font-size (stylelint)", () => {
  it("warns on small text fields on phones", async () => {
    const code = `
input, .search { font-size: 14px; }
textarea { font: 500 0.875rem/1.5 Inter; }
.form select { @apply text-base max-sm:text-sm; }
[contenteditable] { font-size: 12px; }
input[type="checkbox"] { font-size: 12px; }
@media (min-width: 768px) { input { font-size: 14px; } }
.field input { font-size: 1rem; }
.label { font-size: 12px; }
`;
    expect((await lint(code)).warnings).toEqual([
      "2:systomic/input-font-size:warning",
      "3:systomic/input-font-size:warning",
      "4:systomic/input-font-size:warning",
      "5:systomic/input-font-size:warning",
    ]);
  });
});

describe("systomic/animation-duration (stylelint)", () => {
  it("applies the limit of what the selector animates", async () => {
    const code = [
      ".card { transition: opacity 200ms ease 500ms; }",
      ".card-hover { transition: transform 400ms; }",
      ".dialog-content { animation: enter 450ms; }",
      ".tooltip { transition-duration: 250ms; }",
      ".button:active { transition: transform 200ms; }",
      ".sheet { .title { transition: opacity 400ms; } }",
      ".spinner { animation: spin 1s linear infinite; }",
      ".menu { @apply transition duration-300; }",
      ":root { --duration-slow: 800ms; }",
      ".pulse { animation-duration: 2s; animation-iteration-count: infinite; }",
      ".twice { animation-duration: 2s; animation-iteration-count: 2; }",
      ".glow { animation: glow 2s; animation-iteration-count: infinite; }",
      ".reset { animation-iteration-count: infinite; animation: glow 2s; }",
      ".last { animation-duration: 2s; animation-iteration-count: infinite; animation-iteration-count: 1; }",
      ".names { animation-name: a, b; animation-duration: 2s; animation-iteration-count: infinite, 1; }",
      ".one-name { animation-name: a; animation-duration: 2s, 9s; animation-iteration-count: infinite; }",
      ".short-loop { animation: glow 2s infinite; animation-iteration-count: 1; }",
      ".important { animation: fade 2s !important; animation-iteration-count: infinite; }",
      ".important-loop { animation: fade 2s; animation-iteration-count: infinite !important; animation-iteration-count: 1; }",
      ".custom { animation-duration: 2s; animation-iteration-count: var(--infinite-count, 1); }",
    ].join("\n");
    expect((await lint(code)).warnings).toEqual([
      "2:systomic/animation-duration:warning",
      "4:systomic/animation-duration:warning",
      "5:systomic/animation-duration:warning",
      "11:systomic/animation-duration:warning",
      "13:systomic/animation-duration:warning",
      "14:systomic/animation-duration:warning",
      "15:systomic/animation-duration:warning",
      "17:systomic/animation-duration:warning",
      "18:systomic/animation-duration:warning",
      "20:systomic/animation-duration:warning",
      "8:systomic/animation-duration:warning",
    ]);
  });

  it("points at the reported item, not the first equal time", async () => {
    // `.x { animation-duration: ` is 25 characters, so the first `2s` is at column 26 and the second at 30.
    const code = ".x { animation-duration: 2s, 2s; animation-iteration-count: infinite, 1; }";
    expect((await lint(code)).columns).toEqual([30]);
  });

  it("takes custom limits", async () => {
    const code = ".card { transition: transform 400ms; }";
    const rules = { "systomic/animation-duration": [true, { limits: { default: 400 } }] };
    expect((await lint(code, { rules })).warnings).toEqual([]);
  });
});

describe("systomic/dropdown-scroll-padding (stylelint)", () => {
  it("reports scrolling dropdowns with padding but no scroll padding", async () => {
    const code = [
      ".select-content { max-height: 16rem; overflow-y: auto; padding: 4px; }",
      ".select-content-ok { overflow-y: auto; padding: 4px; scroll-padding-block: 4px; }",
      "[role=listbox] { overflow: auto; padding-block: 4px; }",
      ".menu { @apply overflow-y-auto p-1; }",
      ".menu-ok { @apply overflow-y-auto p-1 scroll-py-1; }",
      ".card { overflow-y: auto; padding: 16px; }",
      ".select { .list { overflow-y: auto; padding-top: 4px; } }",
      ".popover { .list { overflow-y: auto; padding-top: 4px; } }",
      ".popover-menu { overflow-y: auto; padding: 4px; }",
      ".menu { .popover { overflow-y: auto; padding: 4px; } }",
      ".dialog { .popover { overflow-y: auto; padding: 4px; } }",
      ".menu-item { .popover { overflow-y: auto; padding: 4px; } }",
      ".menu-icon { .popover { overflow-y: auto; padding: 4px; } }",
      ".menu { .menu-item { .popover { overflow-y: auto; padding: 4px; } } }",
      ".menu-item .popover { overflow-y: auto; padding: 4px; }",
      ".menu { .menu-item .popover { overflow-y: auto; padding: 4px; } }",
      ".popover-menu-item { overflow-y: auto; padding: 4px; }",
    ].join("\n");
    expect((await lint(code, { rules: { "systomic/no-native-scrollbar": null } })).warnings).toEqual([
      "1:systomic/dropdown-scroll-padding:warning",
      "3:systomic/dropdown-scroll-padding:warning",
      "4:systomic/dropdown-scroll-padding:warning",
      "7:systomic/dropdown-scroll-padding:warning",
      "9:systomic/dropdown-scroll-padding:warning",
      "10:systomic/dropdown-scroll-padding:warning",
      "17:systomic/dropdown-scroll-padding:warning",
    ]);
  });
});

describe("systomic/concentric-radius (stylelint)", () => {
  it("reports child radii that aren't the parent's radius minus its padding", async () => {
    const code = [
      ".card { border-radius: 12px; padding: 4px; }",
      ".card > .media { border-radius: 6px; }",
      ".card > .ok { border-radius: 8px; }",
      ".panel { border-radius: 1rem; padding: 4px; border: 1px solid; & > .inner { border-radius: 8px; } }",
      ".menu { @apply rounded-lg p-1; }",
      ".menu > .item { @apply rounded-md px-2; }",
      ".menu > .ok { @apply rounded-sm; }",
      ".loose { border-radius: 8px; padding: 16px; }",
      ".loose > .x { border-radius: 2px; }",
      ".card .descendant { border-radius: 2px; }",
    ].join("\n");
    expect((await lint(code)).warnings).toEqual([
      "2:systomic/concentric-radius:warning",
      "4:systomic/concentric-radius:warning",
      "6:systomic/concentric-radius:warning",
    ]);
  });
});

describe("systomic/hit-slop (stylelint)", () => {
  it("reports small controls without a hit area pseudo-element", async () => {
    const code = [
      ".color-knob { width: 12px; height: 12px; }",
      ".icon-button { position: relative; width: 16px; height: 16px; }",
      ".icon-button::after { content: ''; position: absolute; inset: -4px; }",
      ".close-button { width: 16px; height: 16px; &::after { content: ''; position: absolute; inset: -4px; } }",
      ".thumb { position: relative; @apply size-3 after:absolute after:-inset-1; }",
      ".avatar { width: 16px; height: 16px; }",
      "button.small { width: 32px; height: 32px; }",
      ".icon-button:hover { width: 12px; }",
    ].join("\n");
    expect((await lint(code)).warnings).toEqual([
      "1:systomic/hit-slop:warning",
      "4:systomic/hit-slop:warning",
      "5:systomic/hit-slop:warning",
    ]);
  });

  it("doesn't take a pseudo-element inside the control (a toggle's knob) for its hit area", async () => {
    const code = [
      ".toggle { position: relative; width: 28px; height: 16px; }",
      ".toggle::after { content: ''; position: absolute; top: 2px; right: 2px; width: 12px; height: 12px; }",
    ].join("\n");
    const { messages } = await lint(code);
    expect(messages).toHaveLength(1);
    expect(messages[0]).toContain("too small to hit reliably");
    expect(messages[0]).toContain(".toggle::before");
  });

  it("doesn't count a pseudo-element with `pointer-events: none`", async () => {
    const code = [
      ".icon-button { position: relative; width: 16px; height: 16px; }",
      ".icon-button::after { content: ''; position: absolute; inset: -8px; pointer-events: none; }",
      ".close-button { position: relative; width: 16px; height: 16px; @apply after:absolute after:-inset-2 after:pointer-events-none; }",
    ].join("\n");
    expect((await lint(code)).warnings).toEqual(["1:systomic/hit-slop:warning", "3:systomic/hit-slop:warning"]);
  });

  it("lets a later `position` undo the pseudo-element's `absolute`", async () => {
    const code = [
      ".icon-button { position: relative; width: 16px; height: 16px; }",
      ".icon-button::after { content: ''; position: absolute; inset: -8px; }",
      ".icon-button::after { position: static; }",
    ].join("\n");
    expect((await lint(code)).warnings).toEqual(["1:systomic/hit-slop:warning"]);
  });

  it("reads a `@utility`'s own `position` with its `&::after`", async () => {
    const code = [
      "@utility close-button { position: relative; &::after { content: ''; position: absolute; inset: -8px; } }",
      ".close-button { width: 16px; height: 16px; }",
    ].join("\n");
    expect((await lint(code)).warnings).toEqual([]);
  });

  it("lets unlayered CSS beat a later `@utility`, as the utilities layer loses to it", async () => {
    const code = [
      ".close-button { width: 16px; height: 16px; position: relative; }",
      ".close-button::after { inset: 0; }",
      "@utility close-button { &::after { content: ''; position: absolute; inset: -8px; } }",
    ].join("\n");
    expect((await lint(code)).warnings).toEqual(["1:systomic/hit-slop:warning"]);
  });

  it("counts custom hit area classes from `hitAreaClasses`", async () => {
    const code = [".icon-button { width: 16px; height: 16px; @apply touch-hitbox; }", ".color-knob { width: 12px; height: 12px; @apply touch-hitbox; }"].join("\n");
    expect((await lint(code)).warnings).toEqual(["1:systomic/hit-slop:warning", "2:systomic/hit-slop:warning"]);
    const rules = { "systomic/hit-slop": [true, { severity: "warning", hitAreaClasses: { "touch-hitbox": 4 } }] };
    const { warnings, messages } = await lint(code, { rules });
    expect(warnings).toEqual(["2:systomic/hit-slop:warning"]);
    expect(messages[0]).toContain("only reaches 20×20px");
  });

  it("gives a hit area class the pseudo-element left free by every rule, whatever the rule order", async () => {
    const rules = { "systomic/hit-slop": [true, { severity: "warning", hitAreaClasses: { "touch-hitbox": 4 } }] };
    const apply = ".icon-button { width: 16px; height: 16px; @apply touch-hitbox; }";
    const decoration = ".icon-button::after { content: ''; pointer-events: none; }";
    expect((await lint([apply, decoration].join("\n"), { rules })).warnings).toEqual([]);
    expect((await lint([decoration, apply].join("\n"), { rules })).warnings).toEqual([]);
  });
});

describe("systomic/max-blur (stylelint)", () => {
  it("reports and fixes blur radii over the limit", async () => {
    const code = [
      ".glass { backdrop-filter: blur(40px) saturate(1.8); -webkit-backdrop-filter: blur(40px) saturate(1.8); }",
      ".glow { filter: blur(16px); }",
      ".hero { @apply blur-3xl backdrop-blur-sm; }",
      ".token { filter: blur(var(--blur)); }",
    ].join("\n");
    expect((await lint(code)).warnings).toEqual(["1:systomic/max-blur:warning", "1:systomic/max-blur:warning", "3:systomic/max-blur:warning"]);
    expect((await lint(code, { fix: true })).code).toBe(
      [
        ".glass { backdrop-filter: blur(20px) saturate(1.8); -webkit-backdrop-filter: blur(20px) saturate(1.8); }",
        ".glow { filter: blur(16px); }",
        ".hero { @apply blur-lg backdrop-blur-sm; }",
        ".token { filter: blur(var(--blur)); }",
      ].join("\n"),
    );
  });
});

describe("systomic/interactive-cursor (stylelint)", () => {
  it("pointer: control classes need a cursor in one of their rules", async () => {
    const code = [
      ".icon-button { width: 32px; }",
      ".tab-trigger { padding: 4px; }",
      ".tab-trigger:hover { cursor: pointer; }",
      ".menu-item { @apply px-2 cursor-pointer; }",
      ".card { padding: 16px; }",
      "button { font: inherit; }",
      ".close-button:disabled { opacity: 0.5; }",
    ].join("\n");
    // Opt-in: not in the preset, since a global reset or classes on the element may set the cursor.
    const rules = { "systomic/interactive-cursor": [true, { severity: "warning" }] };
    expect((await lint(code, { rules })).warnings).toEqual(["1:systomic/interactive-cursor:warning"]);
  });

  it("default: removes cursor: pointer from controls", async () => {
    const rules = { "systomic/interactive-cursor": [true, { cursor: "default", severity: "warning" }] };
    const code = [".icon-button { width: 32px; cursor: pointer; }", "[role=tab]:hover { cursor: pointer; }", ".card { cursor: pointer; }", ".thumb { cursor: grab; }"].join("\n");
    expect((await lint(code, { rules })).warnings).toEqual(["1:systomic/interactive-cursor:warning", "2:systomic/interactive-cursor:warning"]);
    expect((await lint(code, { rules, fix: true })).code).toBe(
      [".icon-button { width: 32px; }", "[role=tab]:hover { }", ".card { cursor: pointer; }", ".thumb { cursor: grab; }"].join("\n"),
    );
  });
});

describe("systomic/interactive-select-none (stylelint)", () => {
  it("control classes need user-select in one of their rules", async () => {
    const code = [
      ".icon-button { width: 32px; }",
      ".tab-trigger { padding: 4px; }",
      ".tab-trigger:active { -webkit-user-select: none; user-select: none; }",
      ".menu-trigger { @apply px-2 select-none; }",
      ".copy-button { user-select: text; }",
      ".card { padding: 16px; }",
      "button { font: inherit; }",
      ".close-button:disabled { opacity: 0.5; }",
      ".nav-link { color: var(--link); }",
      ".footerLink { color: var(--link); }",
      ".link-button { color: var(--link); }",
    ].join("\n");
    // Opt-in: not in the preset, since a global reset may set it. Links are content: their text stays selectable.
    const rules = { "systomic/interactive-select-none": [true, { severity: "warning" }] };
    expect((await lint(code, { rules })).warnings).toEqual(["1:systomic/interactive-select-none:warning", "11:systomic/interactive-select-none:warning"]);
    expect((await lint(".icon-button { width: 32px; }", { rules, fix: true })).code).toBe(".icon-button { width: 32px; -webkit-user-select: none; user-select: none; }");
  });

  it("reports a rule once, fixes it once, and not when it also styles a link", async () => {
    const rules = { "systomic/interactive-select-none": [true, { severity: "warning" }] };
    const grouped = ".icon-button, .close-button { width: 32px; }";
    expect((await lint(grouped, { rules })).warnings).toEqual(["1:systomic/interactive-select-none:warning"]);
    expect((await lint(grouped, { rules, fix: true })).code).toBe(".icon-button, .close-button { width: 32px; -webkit-user-select: none; user-select: none; }");
    const withLink = ".icon-button, .nav-link { width: 32px; }";
    expect((await lint(withLink, { rules, fix: true })).code).toBe(withLink);
    const withCopy = ".copy-button { user-select: text; }\n.copy-button, .close-button { padding: 4px; }";
    expect((await lint(withCopy, { rules, fix: true })).code).toBe(withCopy);
    const withState = ".icon-button, .icon-button:hover { width: 32px; }";
    expect((await lint(withState, { rules, fix: true })).code).toBe(".icon-button, .icon-button:hover { width: 32px; -webkit-user-select: none; user-select: none; }");
  });

  it("counts modifier classes toward their control", async () => {
    const rules = { "systomic/interactive-select-none": [true, { severity: "warning" }] };
    const code = [".icon-button { width: 32px; user-select: none; }", ".icon-button.is-active { color: var(--accent); }", ".button--primary { color: var(--accent); }", ".button { padding: 4px; }"].join("\n");
    expect((await lint(code, { rules })).warnings).toEqual(["4:systomic/interactive-select-none:warning"]);
  });

  it("fixes the bare top-level rule, not one inside @media or under a parent", async () => {
    const rules = { "systomic/interactive-select-none": [true, { severity: "warning" }] };
    const code = ".toolbar .icon-button { width: 28px; }\n@media (min-width: 640px) { .icon-button { width: 40px; } }\n.icon-button { width: 32px; }";
    expect((await lint(code, { rules, fix: true })).code).toBe(
      ".toolbar .icon-button { width: 28px; }\n@media (min-width: 640px) { .icon-button { width: 40px; } }\n.icon-button { width: 32px; -webkit-user-select: none; user-select: none; }",
    );
  });
});

describe("systomic/prefer-transition (stylelint)", () => {
  it("warns on keyframes that play on a state change, without fixing", async () => {
    const code = [
      '.drawer[data-state="open"] { animation: drawer-in 500ms ease-out; }',
      ".drawer[data-state='closed'] { animation-name: drawer-out; }",
      ".sheet { &[data-open] { animation: slide-up 300ms; } }",
      '.faq[data-state="open"] .content { animation: expand 200ms; }',
      '.accordion[aria-expanded="true"] { @apply animate-accordion-down; }',
      ".panel { @apply data-[state=closed]:animate-out data-[state=closed]:fade-out; }",
      ".menu.is-open { animation: pop 150ms; }",
      '.drawer[data-state="open"] { @media (prefers-reduced-motion: no-preference) { animation: drawer-in 500ms; } }',
      '.drawer[data-open] { animation: drawer-in 500ms, shimmer 2s infinite; }',
      '.drawer[data-state="open"] { @media (prefers-reduced-motion: no-preference) { .panel { animation: in 300ms; } } }',
      ".pop[data-open] { animation-iteration-count: infinite; animation: pop 200ms; }",
      ".drawer[data-open] { animation: infinite-scroll-in 300ms; }",
      ".drawer[data-open] { animation: drawer-in 500ms, shimmer 2s; animation-iteration-count: 1, infinite; }",
      ".drawer[data-closed] { animation: drawer-out 500ms; animation-name: drawer-out; }",
      ".x[data-open] { animation-iteration-count: infinite; @apply animate-fade; }",
      '.both[data-state="open"] { @apply animate-in; animation: drawer-in 300ms; }',
      ".panel { animation: fade 200ms; @apply data-[state=closed]:animate-out; }",
      ".hover { @apply data-[state=open]:animate-in hover:animate-infinite; }",
      ".x { @apply data-[state=open]:animate-in; animation-iteration-count: infinite; }",
      ".drawer[data-open] { animation: none; @apply animate-in; }",
      ".y[data-open] { animation: drawer-in 300ms; @apply animate-in; }",
      ".z[data-open] { animation: drawer-in 300ms; @apply animate-duration-300; }",
      ".e[data-open] { animation: drawer-in 300ms !important; @apply animate-none; }",
      ".f[data-open] { @apply animate-none; @apply animate-in; }",
    ].join("\n");
    const result = await lint(code, { fix: true });
    expect(result.warnings.toSorted((a, b) => Number.parseInt(a) - Number.parseInt(b))).toEqual([
      "1:systomic/prefer-transition:warning",
      "2:systomic/prefer-transition:warning",
      "3:systomic/prefer-transition:warning",
      "4:systomic/prefer-transition:warning",
      "5:systomic/prefer-transition:warning",
      "6:systomic/prefer-transition:warning",
      "7:systomic/prefer-transition:warning",
      "8:systomic/prefer-transition:warning",
      "9:systomic/prefer-transition:warning",
      "10:systomic/prefer-transition:warning",
      "11:systomic/prefer-transition:warning",
      "12:systomic/prefer-transition:warning",
      "13:systomic/prefer-transition:warning",
      "14:systomic/prefer-transition:warning",
      "15:systomic/prefer-transition:warning",
      "16:systomic/prefer-transition:warning",
      "17:systomic/prefer-transition:warning",
      "18:systomic/prefer-transition:warning",
      "19:systomic/prefer-transition:warning",
      "20:systomic/prefer-transition:warning",
      "21:systomic/prefer-transition:warning",
      "22:systomic/prefer-transition:warning",
      "23:systomic/prefer-transition:warning",
      "24:systomic/prefer-transition:warning",
    ]);
    expect(result.code).toBe(code);
    expect(result.messages).toContainEqual(expect.stringContaining('`animation: drawer-in 500ms ease-out` runs keyframes when `[data-state="open"]` changes'));
    expect(result.messages).toContainEqual(expect.stringContaining("`@apply data-[state=closed]:animate-out` runs keyframes when `data-[state=closed]` changes"));
  });

  it("ignores transitions, mount animations, looping animations and other states", async () => {
    const code = [
      ".a[data-open] { @apply animate-in; @apply animate-none; }",
      ".b[data-open] { animation: none 200ms ease; }",
      ".c[data-open] { animation: 200ms ease; }",
      ".d[data-open] { animation: drawer-in 300ms; @apply animate-none; }",
      ".drawer { animation: drawer-in 500ms ease-out; }",
      '.drawer[data-state="closed"] { translate: 0 100%; transition: translate 500ms; }',
      '.spinner[data-state="loading"] { animation: spin 1s linear infinite; }',
      ".dot[data-open] { animation-name: pulse; animation-iteration-count: infinite; }",
      ".drawer[data-state=closed] { animation: none; }",
      ".button:hover { animation: wiggle 200ms; }",
      ".toast { @apply animate-in fade-in; }",
      ".opener { animation: fade 200ms; }",
      '.tabs[data-state="active"] { animation: fade-in 200ms; }',
      ".x[data-open] { animation: in 300ms; animation-name: none; }",
      ".dot[data-open] { @apply animate-fade; animation-iteration-count: infinite; }",
      ".dot[data-closed] { @apply animate-in repeat-infinite; }",
      ".dot { @apply data-[state=open]:animate-in data-[state=open]:repeat-infinite; }",
      ".dot { @apply data-[state=open]:animate-in repeat-infinite; }",
      ".drawer[data-state=open] { @apply md:animate-in md:repeat-infinite; }",
      ".x[data-open] { animation: drawer-in 300ms; @apply animate-none; }",
      ".dot[data-expanded] { @apply animate-fade; animation: fade 1s infinite; }",
      "dialog[open] { animation: dialog-in 200ms; }",
      "[popover]:popover-open { animation: pop-in 150ms; }",
      ".drawer[data-open] { animation: drawer-in 500ms, shimmer 2s; animation-iteration-count: infinite, infinite; }",
    ].join("\n");
    expect((await lint(code)).warnings).toEqual([]);
  });
});

describe("systomic/letter-spacing (stylelint)", () => {
  it("checks letter-spacing range across units and autofixes to the nearest bound", async () => {
    const code = [
      ".eyebrow { letter-spacing: 0.08em; }",
      ".rem { letter-spacing: 0.05rem; }",
      ".px { letter-spacing: 1px; }",
      ".tight { letter-spacing: -0.05em; }",
      ".pct { letter-spacing: -3%; }",
      ".vw { letter-spacing: 0.1vw; }",
      ".apply-wide { @apply uppercase tracking-wider; }",
      ".apply-tight { @apply md:tracking-tight; }",
      ".apply-arb { @apply [letter-spacing:0.05em]; }",
      ".ok-normal { letter-spacing: normal; }",
      ".ok-zero { letter-spacing: 0; }",
      ".ok-em { letter-spacing: -0.02em; }",
      ".ok-sized { font-size: 36px; letter-spacing: -0.72px; }",
      ".ok-shorthand { font: 600 40px/1.2 sans-serif; letter-spacing: -0.8px; }",
      ".ok-var { letter-spacing: var(--tracking); }",
    ].join("\n");
    const result = await lint(code);
    expect(result.warnings).toEqual([
      "1:systomic/letter-spacing:warning",
      "2:systomic/letter-spacing:warning",
      "3:systomic/letter-spacing:warning",
      "4:systomic/letter-spacing:warning",
      "5:systomic/letter-spacing:warning",
      "6:systomic/letter-spacing:warning",
      "7:systomic/letter-spacing:warning",
      "8:systomic/letter-spacing:warning",
      "9:systomic/letter-spacing:warning",
    ]);
    const fixed = await lint(code, { fix: true });
    expect(fixed.code).toContain(".eyebrow { letter-spacing: 0; }");
    expect(fixed.code).toContain(".tight { letter-spacing: -0.02em; }");
    expect(fixed.code).toContain(".apply-wide { @apply uppercase tracking-normal; }");
    expect(fixed.code).toContain(".apply-tight { @apply md:tracking-[-0.02em]; }");
    expect(fixed.code).toContain(".apply-arb { @apply [letter-spacing:0]; }");
  });

  it("accepts custom min and max options for letter-spacing", async () => {
    const code = ".eyebrow { letter-spacing: 0.04em; }\n.too-wide { letter-spacing: 0.06em; }";
    const result = await lint(code, {
      rules: { "systomic/letter-spacing": [true, { min: "-3%", max: "5%" }] },
    });
    expect(result.warnings).toEqual(["2:systomic/letter-spacing:error"]);
  });
});

describe("systomic/no-native-scrollbar (stylelint)", () => {
  it("reports scrolling rules without a styled scrollbar", async () => {
    const code = [
      ".list { max-height: 16rem; overflow-y: auto; }",
      ".thin { overflow-y: auto; scrollbar-width: thin; }",
      ".webkit { overflow: auto; }",
      ".webkit::-webkit-scrollbar { width: 6px; }",
      ".split { overflow-x: scroll; }",
      ".split { scrollbar-width: none; }",
      ".applied { @apply overflow-y-auto; }",
      ".applied-ok { @apply overflow-y-auto scrollbar-thin; }",
      ".hidden { overflow: hidden; }",
      "html, body { overflow-y: auto; }",
      ".scroll-area-viewport { overflow: scroll; }",
      ".panel { .body { overflow: auto; } }",
      ".nested { overflow: auto; &::-webkit-scrollbar { display: none; } }",
      ".hidden-bar { @apply overflow-auto scrollbar-hidden; }",
      ".colored { overflow: auto; scrollbar-color: red blue; }",
      ".clip { overflow: clip; }",
      "@media (pointer: coarse) { .sheet { overflow-y: auto; } }",
      ".list-a, .list-b { overflow: auto; }",
      ".list-a { scrollbar-width: thin; }",
      "@utility scroll-panel { overflow-y: auto; scrollbar-width: thin; }",
      "@utility scroll-plain { overflow-y: auto; }",
    ].join("\n");
    expect((await lint(code)).warnings).toEqual([
      "1:systomic/no-native-scrollbar:warning",
      "7:systomic/no-native-scrollbar:warning",
      "12:systomic/no-native-scrollbar:warning",
      "15:systomic/no-native-scrollbar:warning",
      "17:systomic/no-native-scrollbar:warning",
      "18:systomic/no-native-scrollbar:warning",
      "21:systomic/no-native-scrollbar:warning",
    ]);
    // Only the selectors without a styled scrollbar are named.
    expect((await lint(".a, .b { overflow: auto; }\n.a { scrollbar-width: thin; }")).messages[0]).toMatch(/^`\.b` scrolls/);
    expect((await lint(".list { overflow-y: auto; }")).messages).toEqual([
      "`.list` scrolls (`overflow-y: auto`) with the default scrollbar, which is wide and gray on Windows and Linux. Add `scrollbar-width: thin` or use a scroll area component. (systomic/no-native-scrollbar)",
    ]);
  });
});

describe("systomic/prefer-semantic-colors (stylelint)", () => {
  it("reports palette variables, raw colors and palette classes in @apply", async () => {
    const code = `
.card { color: var(--color-gray-900); }
.card { border: 1px solid var(--gray-6); }
.card { background: theme(colors.blue.500); }
.card { background-color: #fafafa; }
.card { color: red; }
.card { box-shadow: 0 1px 2px rgb(0 0 0 / 10%); }
.button { @apply bg-blue-500 text-white hover:bg-[#2563eb]; }
`;
    const result = await lint(code);
    expect(result.warnings).toEqual([
      "2:systomic/prefer-semantic-colors:warning",
      "3:systomic/prefer-semantic-colors:warning",
      "4:systomic/prefer-semantic-colors:warning",
      "5:systomic/prefer-semantic-colors:warning",
      "6:systomic/prefer-semantic-colors:warning",
      "7:systomic/prefer-semantic-colors:warning",
      "8:systomic/prefer-semantic-colors:warning",
      "8:systomic/prefer-semantic-colors:warning",
      "8:systomic/prefer-semantic-colors:warning",
    ]);
    expect(result.messages[0]).toBe(
      "`color: var(--color-gray-900)` uses the palette color `gray-900`. Use a semantic color token that says what the color is for. (systomic/prefer-semantic-colors)",
    );
  });

  it("leaves tokens, token definitions and keywords alone", async () => {
    const code = `
:root { --primary: var(--color-blue-600); --surface: #fff; }
@theme inline { --color-brand: oklch(0.6 0.2 250); }
$accent: #f00;
.card { color: var(--color-foreground); background: var(--surface) url(#pattern); border-color: currentColor; fill: none; }
.button { @apply bg-primary text-primary-foreground ring-2; }
`;
    expect((await lint(code, { scss: true })).warnings).toEqual([]);
  });

  it("reports named colors in shorthands and skips text and non-color words", async () => {
    const code = `
.a { border: 1px solid red; }
.b { outline: 2px solid blue; }
.c { background: red no-repeat; }
.d { content: "#fff"; background: repeat; }
.e { background: theme(colors.white-foreground); }
`;
    expect((await lint(code)).warnings).toEqual([
      "2:systomic/prefer-semantic-colors:warning",
      "3:systomic/prefer-semantic-colors:warning",
      "4:systomic/prefer-semantic-colors:warning",
    ]);
  });

  it("reports the first color in @apply that isn't allowed", async () => {
    const code = ".hero { @apply bg-[linear-gradient(var(--color-white),var(--color-gray-900))]; }";
    const rules = { "systomic/prefer-semantic-colors": [true, { allow: ["white"] }] };
    expect((await lint(code, { rules })).messages).toEqual([
      "`bg-[linear-gradient(var(--color-white),var(--color-gray-900))]` uses the palette color `gray-900`. Use a semantic color token that says what the color is for. (systomic/prefer-semantic-colors)",
    ]);
  });

  it("supports hardcoded: false, allow and custom palettes", async () => {
    const code = `.card { color: #111; background: var(--color-white); border-color: var(--brand-500); }`;
    const rules = { "systomic/prefer-semantic-colors": [true, { hardcoded: false, allow: ["white"], palette: ["brand"] }] };
    expect((await lint(code, { rules })).messages).toEqual([
      "`border-color: var(--brand-500)` uses the palette color `brand-500`. Use a semantic color token that says what the color is for. (systomic/prefer-semantic-colors)",
    ]);
  });
});
