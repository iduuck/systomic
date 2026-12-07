import path from "node:path";
import componentOverrides from "../src/rules/component-overrides.ts";
import focusVisible from "../src/rules/focus-visible.ts";
import originAwareScale from "../src/rules/origin-aware-scale.ts";
import tabularNums from "../src/rules/tabular-nums.ts";
import { ruleTester } from "./rule-tester.ts";

/** Class strings reached through variables, cva/tv definitions, object maps and imports. */
const filename = path.join(import.meta.dirname, "fixtures/src/app/page.tsx");
const classes = `import { menuContent, menuContentWithOrigin, tabular, focusRing, badgeClasses } from "@/design-system/styles/classes";\n`;
const radix = `import { DropdownMenu } from "radix-ui";\n`;
const ds = `import { Button } from "@/design-system";\n`;

ruleTester.run("focus-visible (references)", focusVisible, {
  valid: [
    // Strings in other files are linted in their own file.
    { filename, code: classes + `<button className={focusRing} />` },
  ],
  invalid: [
    {
      // Fixed where the string is defined.
      filename,
      code: `const ring = "focus:ring-2";\n<button className={ring} />`,
      output: `const ring = "focus-visible:ring-2";\n<button className={ring} />`,
      errors: 1,
    },
    {
      // One report per string, even when used twice.
      filename,
      code: `const v = cva("focus:ring-2");\n<><b className={v()} /><i className={v()} /></>`,
      output: `const v = cva("focus-visible:ring-2");\n<><b className={v()} /><i className={v()} /></>`,
      errors: 1,
    },
    {
      // Local declaration inside a switch case shadows outer bindings and still resolves.
      filename,
      code: `const ring = "p-2";\nfunction C({ kind }: { kind: string }) { switch (kind) { case "button": const ring = "focus:ring-2"; return <button className={ring} />; default: return null; } }`,
      output: `const ring = "p-2";\nfunction C({ kind }: { kind: string }) { switch (kind) { case "button": const ring = "focus-visible:ring-2"; return <button className={ring} />; default: return null; } }`,
      errors: 1,
    },
  ],
});

ruleTester.run("component-overrides (references)", componentOverrides, {
  valid: [{ filename, code: ds + `const spacing = "mt-4";\n<Button className={spacing} />` }],
  invalid: [
    {
      filename,
      code: ds + `const big = "h-[52px]";\n<Button className={big} />`,
      errors: [{ messageId: "classNotAllowed", line: 3, column: 19 }],
    },
    {
      filename,
      code: ds + `const sizes = { sm: "h-8", lg: "h-12" } as const;\n<Button className={cn("mt-2", sizes[size])} />`,
      errors: 2,
    },
    {
      // Imported helper in another file: reported on the call.
      filename,
      code: ds + classes + `<Button className={badgeClasses("danger")} />`,
      errors: [{ messageId: "classNotAllowed", line: 3, column: 19 }, { messageId: "classNotAllowed" }],
    },
  ],
});

ruleTester.run("origin-aware-scale (references)", originAwareScale, {
  valid: [
    { filename, code: radix + classes + `<DropdownMenu.Content className={menuContentWithOrigin()} />` },
    { filename, code: radix + classes + `<DropdownMenu.Content className={cn(menuContent({ size }), "origin-(--radix-dropdown-menu-content-transform-origin)")} />` },
  ],
  invalid: [
    { filename, code: radix + classes + `<DropdownMenu.Content className={menuContent({ size: "sm" })} />`, errors: [{ messageId: "missingOrigin", suggestions: [] }] },
    {
      filename,
      code: radix + `const content = cva("data-[state=open]:zoom-in-95");\n<DropdownMenu.Content className={content()} />`,
      errors: 1,
    },
  ],
});

ruleTester.run("tabular-nums (references)", tabularNums, {
  valid: [{ filename, code: classes + `function V({ n }: { n: number }) { return <p className={tabular}>{n}</p>; }` }],
  invalid: [{ filename, code: classes + `function V({ n }: { n: number }) { return <p className={focusRing}>{n}</p>; }`, errors: 1 }],
});
