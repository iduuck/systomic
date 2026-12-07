import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { afterAll } from "vitest";
import componentOverrides from "../src/rules/component-overrides.ts";
import hitSlop from "../src/rules/hit-slop.ts";
import originAwareScale from "../src/rules/origin-aware-scale.ts";
import tabularNums from "../src/rules/tabular-nums.ts";
import { ruleTester } from "./rule-tester.ts";

/** Element rules reading CSS modules, imported stylesheets and `settings.systomic.stylesheets`. */
const filename = path.join(import.meta.dirname, "fixtures/src/app/page.tsx");
const radix = `import { DropdownMenu, Tooltip } from "radix-ui";\n`;
const menu = `import styles from "./menu.module.css";\n`;
const popover = `import popover from "./popover.module.scss";\n`;
const globals = { systomic: { stylesheets: ["src/styles/*.css"] } };

ruleTester.run("origin-aware-scale (stylesheets)", originAwareScale, {
  valid: [
    { filename, code: radix + menu + `<DropdownMenu.Content className={styles.contentWithOrigin} />` },
    // Origin from the CSS module, scale from Tailwind.
    { filename, code: radix + menu + `<DropdownMenu.Content className={cn(styles.contentWithOrigin, "data-[state=open]:zoom-in-95")} />` },
    // Scaling icon in a button: not an overlay.
    { filename, code: menu + `<button><span className={styles.icon} /></button>` },
    // `@apply` with origin.
    { filename, code: radix + `import "./legacy-menu.css";\n<DropdownMenu.Content className="legacy-menu legacy-menu-origin" />` },
    // Global stylesheets are only read when configured.
    { filename, code: `<div role="menu" className="dropdown-panel" />` },
  ],
  invalid: [
    // CSS module: transition + scale in a state selector.
    { filename, code: radix + menu + `<DropdownMenu.Content className={styles.content} />`, errors: 1 },
    { filename, code: radix + menu + `<DropdownMenu.Content className={styles["content"]} />`, errors: 1 },
    // @keyframes with scale.
    { filename, code: radix + menu + `<Tooltip.Content className={styles.tooltip} />`, errors: 1 },
    // SCSS nesting; the overlay is detected from `[data-side]` in the stylesheet.
    { filename, code: popover + `<div className={popover.popup} />`, errors: 1 },
    // Side-effect import with `@apply`.
    { filename, code: radix + `import "./legacy-menu.css";\n<DropdownMenu.Content className="legacy-menu" />`, errors: 1 },
    // Configured global stylesheet, keyframes using the `scale` property.
    { filename, code: `<div role="menu" className="dropdown-panel" />`, settings: globals, errors: 1 },
  ],
});

ruleTester.run("tabular-nums (stylesheets)", tabularNums, {
  valid: [
    { filename, code: menu + `function V({ n }: { n: number }) { return <p className={styles.value}>{n}</p>; }` },
    { filename, code: `function V({ n }: { n: number }) { return <p className="stat-number">{n}</p>; }`, settings: globals },
  ],
  invalid: [
    { filename, code: menu + `function V({ n }: { n: number }) { return <p className={styles.spacing}>{n}</p>; }`, errors: 1 },
    { filename, code: `function V({ n }: { n: number }) { return <p className="stat-number">{n}</p>; }`, errors: 1 },
  ],
});

const ds = `import { Button } from "@/design-system";\n`;

ruleTester.run("component-overrides (stylesheets)", componentOverrides, {
  valid: [{ filename, code: ds + menu + `<Button className={styles.spacing} />` }],
  invalid: [
    {
      filename,
      code: ds + menu + `<Button className={styles.big} />`,
      errors: [
        { messageId: "classNotAllowed", data: { component: "Button", allowed: "`placement`", found: ".big { height }" } },
        { messageId: "classNotAllowed", data: { component: "Button", allowed: "`placement`", found: ".big { background }" } },
      ],
    },
    {
      filename,
      code: ds + menu + `<Button className={cn(styles.applied, "mt-4")} />`,
      errors: [{ messageId: "classNotAllowed", data: { component: "Button", allowed: "`placement`", found: ".applied { @apply rounded-full }" } }],
    },
  ],
});

const hitArea = { systomic: { stylesheets: ["src/styles/hit-area.css"] } };
const tapTarget = `import "./tap-target.css";\n`;
const hitCases = `import "./hit-cases.css";\n`;

ruleTester.run("hit-slop (stylesheets)", hitSlop, {
  valid: [
    // `@utility` with a negative-inset pseudo-element, from the Tailwind entry: 16 + 2 × 8 = 32.
    { filename, code: `<button className="size-4 touch-hitbox" />`, settings: hitArea },
    { filename, code: `<button className="size-4 hitbox-applied" />`, settings: hitArea },
    // A plain class in an imported stylesheet: 12 + 2 × 6 = 24.
    { filename, code: tapTarget + `<button className="size-3 tap-target" />` },
    // `@apply` of a class from `hitAreaClasses`.
    { filename, code: tapTarget + `<button className="size-4 tap" />`, options: [{ hitAreaClasses: { "touch-hitbox": 4 } }] },
    // Unlayered CSS beats Tailwind's layered utilities: `.tap-target::before` keeps its -6px inset.
    { filename, code: tapTarget + `<button className="size-3 tap-target before:inset-0" />` },
    // Sizes from stylesheets are left to Stylelint.
    { filename, code: tapTarget + `<button className="tiny-target" />` },
    // A grouped selector applies to each pseudo-element: `::before` keeps 12 + 2 × 6 = 24.
    { filename, code: hitCases + `<button className="size-3 grouped-hit" />` },
  ],
  invalid: [
    // The stylesheet isn't configured or imported.
    { filename, code: `<button className="size-4 touch-hitbox" />`, errors: [{ messageId: "missing" }] },
    // `@apply` of a class that isn't in `hitAreaClasses`.
    { filename, code: tapTarget + `<button className="size-4 tap" />`, errors: [{ messageId: "missing" }] },
    // 16 + 2 × 2 = 20.
    {
      filename,
      code: `<button className="size-4 touch-hitbox-sm" />`,
      settings: hitArea,
      errors: [{ messageId: "tooSmall", data: { name: "button", size: "16×16px", area: "20×20px", min: "24", replacement: "after:-inset-1" } }],
    },
    // Enough, but the utility doesn't position the element.
    {
      filename,
      code: `<button className="size-3 hitbox-loose" />`,
      settings: hitArea,
      errors: [{ messageId: "notPositioned", suggestions: [{ messageId: "add", data: { replacement: "relative" }, output: `<button className="size-3 hitbox-loose relative" />` }] }],
    },
    // `pointer-events: none`: decoration, it doesn't catch clicks.
    { filename, code: hitCases + `<button className="size-4 decorated-hit" />`, errors: [{ messageId: "missing" }] },
    // `inset: 0` after `@apply -inset-2` wins.
    { filename, code: hitCases + `<button className="size-4 reset-hit" />`, errors: [{ messageId: "tooSmall" }] },
    // The later rule in the stylesheet wins, whatever the order in `className`.
    { filename, code: hitCases + `<button className="relative size-4 flat-hit wide-hit" />`, errors: [{ messageId: "tooSmall" }] },
    { filename, code: hitCases + `<button className="relative size-4 wide-hit flat-hit" />`, errors: [{ messageId: "tooSmall" }] },
    // An inline variant utility beats an `@utility` in the same layer.
    { filename, code: `<button className="size-4 touch-hitbox after:inset-0" />`, settings: hitArea, errors: [{ messageId: "tooSmall" }] },
    // Across stylesheets, the one imported later wins, whatever the order in `className`.
    { filename, code: hitCases + `import "./hit-order.css";\n<button className="relative size-4 flat-later wide-hit" />`, errors: [{ messageId: "tooSmall" }] },
    // A plain rule after the `@utility` overrides it.
    { filename, code: hitCases + `<button className="size-4 utility-hit" />`, errors: [{ messageId: "tooSmall" }] },
    // Imported and also in `settings.systomic.stylesheets`: read once, so `touch-hitbox` only takes the free `::before`.
    {
      filename,
      code: tapTarget + `<button className="relative size-4 tap after:pointer-events-none" />`,
      settings: { systomic: { stylesheets: ["src/app/tap-target.css"] } },
      options: [{ hitAreaClasses: { "touch-hitbox": 2 } }],
      errors: [{ messageId: "tooSmall", data: { name: "button", size: "16×16px", area: "20×20px", min: "24", replacement: "before:-inset-1" } }],
    },
    // Only inside `@media`: not the base style.
    { filename, code: `<button className="relative size-4 touch-only-hitbox" />`, settings: hitArea, errors: [{ messageId: "missing" }] },
  ],
});

const splitDir = mkdtempSync(path.join(os.tmpdir(), "systomic-keyframes-"));
mkdirSync(path.join(splitDir, "src/styles"), { recursive: true });
writeFileSync(path.join(splitDir, "package.json"), JSON.stringify({ name: "split-kf" }));
writeFileSync(path.join(splitDir, "src/styles/panel.css"), `.panel { animation: grow 150ms ease-out; }\n`);
writeFileSync(path.join(splitDir, "src/styles/keyframes.css"), `@keyframes grow { from { transform: scale(0.9); } to { transform: scale(1); } }\n`);
afterAll(() => rmSync(splitDir, { recursive: true, force: true }));

ruleTester.run("origin-aware-scale (keyframes in separate stylesheet)", originAwareScale, {
  valid: [],
  invalid: [
    {
      filename: path.join(splitDir, "src/page.tsx"),
      code: `<div role="menu" className="panel" />`,
      settings: { systomic: { stylesheets: ["src/styles/*.css"] } },
      errors: [{ messageId: "missingOrigin" }],
    },
  ],
});
