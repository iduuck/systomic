import path from "node:path";
import { describe, expect, it } from "vitest";
import rule from "../src/rules/component-overrides.ts";
import { parseChildPolicies, parsePolicy } from "../src/utils/annotations.ts";
import { classMatcher } from "../src/utils/class-groups.ts";
import { ruleTester } from "./rule-tester.ts";

const filename = path.join(import.meta.dirname, "fixtures/src/app/page.tsx");
const ds = `import { Button, Card, Input, Tag } from "@/design-system";\n`;

describe("parsePolicy", () => {
  it("reads one line per prop and merges repeats", () => {
    const policy = parsePolicy("*\n * @systomic-allow className placement w-*\n * @systomic-allow style none\n * @systomic-allow className h-8 ");
    expect(Object.fromEntries(policy)).toEqual({
      className: { allow: ["placement", "w-*", "h-8"], disallow: [] },
      style: { allow: ["none"], disallow: [] },
    });
  });

  it("reads `@systomic-disallow` next to `@systomic-allow`", () => {
    const policy = parsePolicy("*\n * @systomic-disallow className sizing\n * @systomic-allow style layout\n * @systomic-disallow style height ");
    expect(Object.fromEntries(policy)).toEqual({
      className: { allow: null, disallow: ["sizing"] },
      style: { allow: ["layout"], disallow: ["height"] },
    });
  });
});

describe("classMatcher", () => {
  it("matches groups and globs", () => {
    const matches = classMatcher(["placement", "text-*"]);
    expect(["mt-2", "absolute", "col-span-2", "z-10", "text-sm", "hidden"].every(matches)).toBe(true);
    expect(["h-[52px]", "bg-red-500", "rounded-full", "p-2"].some(matches)).toBe(false);
  });

  it("subtracts disallowed groups and globs", () => {
    const anythingButSizing = classMatcher({ allow: null, disallow: ["sizing"] });
    expect(["mt-2", "bg-red-500", "rounded-full"].every(anythingButSizing)).toBe(true);
    expect(["w-full", "h-[52px]", "max-w-md", "aspect-video"].some(anythingButSizing)).toBe(false);

    const layoutButHeight = classMatcher({ allow: ["layout"], disallow: ["h-*"] });
    expect(["mt-2", "w-full"].every(layoutButHeight)).toBe(true);
    expect(["h-8", "bg-red-500"].some(layoutButHeight)).toBe(false);
  });
});

const panel = `import { Panel, Strip } from "@/design-system";\n`;

ruleTester.run("component-overrides (disallow)", rule, {
  valid: [
    { filename, code: panel + `<Panel className="mt-4 bg-muted rounded-xl p-6" style={{ color: "red" }} size="md" />` },
    { filename, code: panel + `<Strip className="mt-2 w-full" />` },
  ],
  invalid: [
    {
      filename,
      code: panel + `<Panel className="mt-4 w-full h-[52px]" style={{ marginTop: 4, maxWidth: 200 }} size="xl" />`,
      errors: [
        { messageId: "classNotAllowed", data: { component: "Panel", allowed: "anything but `sizing`", found: "w-full" } },
        { messageId: "classNotAllowed", data: { component: "Panel", allowed: "anything but `sizing`", found: "h-[52px]" } },
        { messageId: "styleNotAllowed", data: { component: "Panel", property: "maxWidth", prop: "style", allowed: "anything but `sizing`" } },
        { messageId: "valueNotAllowed", data: { component: "Panel", prop: "size", allowed: "anything but `xl`", found: "xl" } },
      ],
    },
    {
      filename,
      code: panel + `<Strip className="w-full h-8 bg-red-500" tone="danger" />`,
      errors: [
        { messageId: "classNotAllowed", data: { component: "Strip", allowed: "`layout` but not `h-*`, `min-h-*`, `max-h-*`", found: "h-8" } },
        { messageId: "classNotAllowed" },
        { messageId: "propNotAllowed" },
      ],
    },
  ],
});

ruleTester.run("component-overrides", rule, {
  valid: [
    { filename, code: ds + `<Button className="mt-4 md:-mx-2 self-end" tone="danger" />` },
    { filename, code: ds + `<Card className="w-full max-w-md bg-muted" />` },
    { filename, code: ds + `<Tag style={{ width: 120, minWidth: 0 }} />` },
    { filename, code: ds + `<Input className="h-[52px] bg-red-500" style={{ color: "red" }} />` },
    // Computed values can't be checked.
    { filename, code: ds + `<Button className={classes} tone={tone} />` },
    // Locally declared components.
    {
      filename,
      code: `/** @systomic-allow className none */\nfunction Box() { return null; }\nconst el = <Box />;`,
    },
    // Packages that aren't installed are skipped.
    { filename, code: `import { Button } from "some-package";\n<Button className="bg-red-500" />` },
    // Packages outside the allow-list are not followed.
    {
      filename,
      code: `import { Button } from "@acme/ui";\n<Button className="bg-red-500" />`,
      settings: { systomic: { packages: ["@company/*"] } },
    },
    { filename, code: `import { Button } from "@acme/ui";\n<Button className="mt-2" />` },
    { filename, code: `import { Chip } from "@acme/source-ui";\n<Chip tone="neutral" />` },
  ],
  invalid: [
    // Published package: `exports` → `types` condition, re-export with `.js` extension → `.d.ts`.
    {
      filename,
      code: `import { Button } from "@acme/ui";\n<Button className="mt-2 bg-red-500" />`,
      errors: [{ messageId: "classNotAllowed" }],
    },
    // `./*` subpath pattern.
    {
      filename,
      code: `import { Button } from "@acme/ui/components/button";\n<Button className="rounded-full" />`,
      errors: [{ messageId: "classNotAllowed" }],
    },
    // Workspace package: `source` condition, `export *` into a `.tsx` file.
    {
      filename,
      code: `import { Chip } from "@acme/source-ui";\n<Chip tone="danger" />`,
      errors: [{ messageId: "valueNotAllowed" }],
    },
    // `source` points to files that aren't published, so `types` is used.
    {
      filename,
      code: `import { Avatar } from "@acme/published";\n<Avatar className="mt-2" />`,
      errors: [{ messageId: "propNotAllowed" }],
    },
    // No `exports`: `types` field, `declare const` + export list.
    {
      filename,
      code: `import { Panel } from "legacy-ui";\n<Panel style={{ height: 10 }} />`,
      errors: [{ messageId: "propNotAllowed" }],
    },
    // Allow-list match.
    {
      filename,
      code: `import { Button } from "@acme/ui";\n<Button className="bg-red-500" />`,
      settings: { systomic: { packages: ["@acme/*"] } },
      errors: [{ messageId: "classNotAllowed" }],
    },
    {
      filename,
      code: ds + `<Button className="mt-2 h-[52px] bg-red-500" />`,
      errors: [
        { messageId: "classNotAllowed", data: { component: "Button", allowed: "`placement`", found: "h-[52px]" } },
        { messageId: "classNotAllowed", data: { component: "Button", allowed: "`placement`", found: "bg-red-500" } },
      ],
    },
    {
      filename,
      code: ds + `<Button className={cn("mt-2", active && "rounded-full")} style={{ height: 52 }} tone="primary" />`,
      errors: [
        { messageId: "classNotAllowed" },
        { messageId: "propNotAllowed" },
        { messageId: "valueNotAllowed" },
      ],
    },
    {
      filename,
      code: ds + `<Tag style={{ width: 120, background: "red" }} />`,
      errors: [{ messageId: "styleNotAllowed" }],
    },
    {
      filename,
      code: ds + `<Card className="rounded-none" />`,
      errors: [{ messageId: "classNotAllowed" }],
    },
    {
      filename,
      code: `import { Button } from "../design-system/components/button";\n<Button className="text-red-500" />`,
      errors: [{ messageId: "classNotAllowed" }],
    },
    {
      filename,
      code: `/** @systomic-allow className none */\nexport const Box = () => null;\nconst el = <Box className="p-2" />;`,
      errors: [{ messageId: "propNotAllowed" }],
    },
  ],
});

const surface = `import * as stylex from "@stylexjs/stylex";\nimport { Surface } from "@/design-system";\n`;

ruleTester.run("component-overrides (styles)", rule, {
  valid: [
    { filename, code: surface + `<Surface style={{ marginTop: 8, position: "relative" }} />` },
    {
      filename,
      code: surface + `const s = stylex.create({ box: { width: 200, marginInline: "auto" } });\n<Surface xstyle={s.box} />`,
    },
    // Dynamic styles can't be checked.
    { filename, code: surface + `<Surface style={styleFromProps} />` },
  ],
  invalid: [
    {
      filename,
      code: surface + `<Surface style={{ marginTop: 8, height: 52, "background-color": "red" }} />`,
      errors: [
        { messageId: "styleNotAllowed", data: { component: "Surface", property: "height", prop: "style", allowed: "`placement`" } },
        { messageId: "styleNotAllowed", data: { component: "Surface", property: "backgroundColor", prop: "style", allowed: "`placement`" } },
      ],
    },
    {
      // StyleX: resolved through `stylex.create`, conditional and array values, reported once per property.
      filename,
      code:
        surface +
        `const s = stylex.create({ box: { width: 200, color: { default: "red", ":hover": "blue" } }, alt: { color: "green" } });\n<Surface xstyle={[s.box, active && s.alt]} />`,
      errors: [{ messageId: "styleNotAllowed", data: { component: "Surface", property: "color", prop: "xstyle", allowed: "`layout`" } }],
    },
    {
      // `{...stylex.props()}` is governed by the `style` annotation.
      filename,
      code: surface + `const s = stylex.create({ box: { borderRadius: 8 } });\n<Surface {...stylex.props(s.box)} />`,
      errors: [{ messageId: "styleNotAllowed", data: { component: "Surface", property: "borderRadius", prop: "style", allowed: "`placement`" } }],
    },
    {
      filename,
      code: ds + `const s = stylex.create({ box: { marginTop: 8 } });\n<Button {...stylex.props(s.box)} />`.replace("const s", `import * as stylex from "@stylexjs/stylex";\nconst s`),
      errors: [{ messageId: "propNotAllowed" }],
    },
  ],
});

describe("parseChildPolicies", () => {
  it("reads one policy per listed child and merges repeats", () => {
    const policies = parseChildPolicies("*\n * @systomic-child-allow Button|AlertDialogAction size 28\n * @systomic-child-disallow Button className sizing\n * @systomic-child-allow Button size 24 ");
    expect(Object.fromEntries([...policies].map(([child, policy]) => [child, Object.fromEntries(policy)]))).toEqual({
      Button: { size: { allow: ["28", "24"], disallow: [] }, className: { allow: null, disallow: ["sizing"] } },
      AlertDialogAction: { size: { allow: ["28"], disallow: [] } },
    });
  });
});

const dialog = `import { AlertDialogAction, AlertDialogCancel, AlertDialogFooter, Button, DialogFooter, SafeArea, Tag } from "@/design-system";\n`;

ruleTester.run("component-overrides (children)", rule, {
  valid: [
    // Default size (prop left out) and the allowed size.
    { filename, code: dialog + `<AlertDialogFooter><AlertDialogCancel>Cancel</AlertDialogCancel><AlertDialogAction size={28}>Delete</AlertDialogAction></AlertDialogFooter>` },
    { filename, code: dialog + `<DialogFooter><Button size="28">Save</Button></DialogFooter>` },
    // Values only known at runtime are not checked.
    { filename, code: dialog + `<DialogFooter><Button size={size}>Save</Button></DialogFooter>` },
    // Outside the parent, any size.
    { filename, code: dialog + `<><Button size={32}>Save</Button><DialogFooter /></>` },
    // Children that aren't listed.
    { filename, code: dialog + `<DialogFooter><Tag size={32} /></DialogFooter>` },
    // The parent's own props aren't checked.
    { filename, code: dialog + `<DialogFooter size={32}><Button>Save</Button></DialogFooter>` },
    { filename, code: dialog + `<SafeArea><Button tone="neutral" /></SafeArea>` },
  ],
  invalid: [
    {
      filename,
      code: dialog + `<AlertDialogFooter><Button size={32}>Save</Button></AlertDialogFooter>`,
      errors: [{ messageId: "childValueNotAllowed", data: { component: "Button", parent: "AlertDialogFooter", prop: "size", allowed: "`28`", found: "32" } }],
    },
    {
      filename,
      code: dialog + `<AlertDialogFooter><AlertDialogCancel size={32}>Cancel</AlertDialogCancel><AlertDialogAction size="32">Delete</AlertDialogAction></AlertDialogFooter>`,
      errors: [
        { messageId: "childValueNotAllowed", data: { component: "AlertDialogCancel", parent: "AlertDialogFooter", prop: "size", allowed: "`28`", found: "32" } },
        { messageId: "childValueNotAllowed", data: { component: "AlertDialogAction", parent: "AlertDialogFooter", prop: "size", allowed: "`28`", found: "32" } },
      ],
    },
    // Anywhere inside, not only direct children: wrappers, conditions, `.map()`.
    {
      filename,
      code: dialog + `<DialogFooter><div className="flex">{actions.map((a) => <Button key={a} size={32} />)}{busy && <Button size={32} />}</div></DialogFooter>`,
      errors: [{ messageId: "childValueNotAllowed" }, { messageId: "childValueNotAllowed" }],
    },
    // Renamed and namespace imports count as the imported name.
    {
      filename,
      code: `import { Button as Btn, DialogFooter } from "@/design-system";\n<DialogFooter><Btn size={32} /></DialogFooter>`,
      errors: [{ messageId: "childValueNotAllowed", data: { component: "Btn", parent: "DialogFooter", prop: "size", allowed: "`28`", found: "32" } }],
    },
    {
      filename,
      code: `import * as UI from "@/design-system";\nimport { DialogFooter } from "@/design-system";\n<DialogFooter><UI.Button size={32} /></DialogFooter>`,
      errors: [{ messageId: "childValueNotAllowed" }],
    },
    // The child's own contract still applies next to the parent's.
    {
      filename,
      code: dialog + `<DialogFooter><Button tone="primary" size={32} /></DialogFooter>`,
      errors: [{ messageId: "valueNotAllowed" }, { messageId: "childValueNotAllowed" }],
    },
    {
      filename,
      code: dialog + `<SafeArea><Button tone="danger" /></SafeArea>`,
      errors: [{ messageId: "childValueNotAllowed", data: { component: "Button", parent: "SafeArea", prop: "tone", allowed: "anything but `danger`", found: "danger" } }],
    },
    // Locally declared parent.
    {
      filename,
      code: `import { Button } from "@/design-system";\n/** @systomic-child-allow Button size 28 */\nfunction Footer(props) { return <div {...props} />; }\nconst el = <Footer><Button size={32} /></Footer>;`,
      errors: [{ messageId: "childValueNotAllowed" }],
    },
  ],
});
