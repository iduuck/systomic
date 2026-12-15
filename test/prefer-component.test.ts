import { mkdtempSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { describe, expect, it } from "vitest";
import rule from "../src/rules/prefer-component.ts";
import { loadModule } from "../src/utils/modules.ts";
import { parseReplacesLine, scanReplacements } from "../src/utils/replacements.ts";
import { ruleTester } from "./rule-tester.ts";

// `@systomic-replaces` annotations live in test/fixtures/prefer-component/src/design-system.
const fixture = path.join(import.meta.dirname, "fixtures/prefer-component");
const filename = path.join(fixture, "src/app/page.tsx");
const buttonFile = path.join(fixture, "src/design-system/button.tsx");
const inputFile = path.join(fixture, "src/design-system/input.tsx");
const iconButtonFile = path.join(fixture, "src/design-system/icon-button.tsx");
// A package without any annotations.
const bare = path.join(import.meta.dirname, "fixtures/src/app/page.tsx");

const oneOfButtons = { messageId: "preferOneOf", data: { components: "`<Button>`, `<IconButton>`", tag: "button" } } as const;

ruleTester.run("prefer-component", rule, {
  valid: [
    // Zero config: no annotations in the package and no `replace` option.
    { filename: bare, code: `<button onClick={save}>Save</button>` },
    { filename: bare, code: `<input type="text" />` },
    // Components and elements nobody replaces.
    { filename, code: `<Button>Save</Button>` },
    { filename, code: `<div><span>Text</span></div>` },
    // `except:` keeps these inputs.
    { filename, code: `<input type="hidden" name="id" value={id} />` },
    { filename, code: `<input type="file" />` },
    { filename, code: `<input type={"hidden"} />` },
    // A dynamic `type` might be an exception.
    { filename, code: `<input type={kind} />` },
    // Composition: prop values and `asChild` children.
    { filename, code: `<Menu.Trigger render={<button />} />` },
    { filename, code: `<Menu.Trigger render={open ? <button /> : <a href="/" />} />` },
    { filename, code: `<Tooltip.Trigger asChild><button>Hi</button></Tooltip.Trigger>` },
    { filename, code: `<Slot asChild={true}><a href="/">Docs</a></Slot>` },
    // Dynamic tags.
    { filename, code: `const Tag = "button";\n<Tag />` },
    { filename, code: `<props.as />` },
    // The file that declares the component builds it from the raw element.
    { filename: inputFile, code: `<input />` },
    { filename: buttonFile, code: `<a href="/" />` },
    // `Button` and `IconButton` both replace `<button>`: neither file is reported for the other.
    { filename: buttonFile, code: `<button type="button" />` },
    { filename: iconButtonFile, code: `<button type="button" />` },
    // Ignored implementation files.
    { filename, options: [{ ignore: ["src/app/**"] }], code: `<button />` },
    // Build output and nested packages aren't scanned by default; prose isn't a tag line.
    { filename, code: `<select />` },
    { filename, code: `<table />` },
    // `sources` limits the scan.
    { filename, options: [{ sources: ["src/legacy/**"] }], code: `<button />` },
  ],
  invalid: [
    {
      filename,
      code: `<input type="text" />`,
      errors: [{ messageId: "preferComponent", data: { component: "Input", tag: "input", source: ` (see ${path.relative(path.dirname(filename), inputFile)})` } }],
    },
    { filename, code: `<input />`, errors: [{ messageId: "preferComponent" }] },
    { filename, code: `<textarea />`, errors: [{ messageId: "preferComponent" }] },
    { filename, code: `<a href="/docs">Docs</a>`, errors: [{ messageId: "preferComponent" }] },
    // Several components replace `<button>`.
    { filename, code: `<button onClick={save}>Save</button>`, errors: [oneOfButtons] },
    // Nested in other elements and expressions.
    { filename, code: `<div>{items.map((item) => <button key={item}>{item}</button>)}</div>`, errors: [oneOfButtons] },
    { filename, code: `<Card>{open && <input />}</Card>`, errors: [{ messageId: "preferComponent" }] },
    // `asChild={false}` doesn't compose.
    { filename, code: `<Slot asChild={false}><button /></Slot>`, errors: [oneOfButtons] },
    // Only direct `asChild` children are composed.
    { filename, code: `<Trigger asChild><div><button /></div></Trigger>`, errors: [oneOfButtons] },
    // Spread props are still a raw element.
    { filename, code: `<input {...props} />`, errors: [{ messageId: "preferComponent" }] },
    // `replace` option, without annotations.
    {
      filename: bare,
      options: [{ replace: { button: "Button" } }],
      code: `<button />`,
      errors: [{ messageId: "preferComponent", data: { component: "Button", tag: "button", source: "" } }],
    },
    {
      filename: bare,
      options: [{ replace: { input: { component: "TextField", except: ["hidden", "checkbox"] } } }],
      code: `<><input type="hidden" /><input type="checkbox" /><input type="email" /></>`,
      errors: [{ messageId: "preferComponent", data: { component: "TextField", tag: "input", source: "" } }],
    },
    {
      filename: bare,
      options: [{ replace: { a: { component: "Link", except: ["target=_blank"] } } }],
      code: `<><a href="/x" target="_blank" /><a href="/y" /></>`,
      errors: [{ messageId: "preferComponent", data: { component: "Link", tag: "a", source: "" } }],
    },
    {
      filename: bare,
      options: [{ replace: { button: ["Button", "IconButton"] } }],
      code: `<button />`,
      errors: [oneOfButtons],
    },
    // `replace` merges with annotations; duplicates are listed once.
    {
      filename,
      options: [{ replace: { button: "Button", input: "Field" } }],
      code: `<><button /><input /></>`,
      errors: [oneOfButtons, { messageId: "preferOneOf", data: { components: "`<Field>`, `<Input>`", tag: "input" } }],
    },
    // Another design-system file is still checked for elements it doesn't declare.
    { filename: inputFile, code: `<button />`, errors: [oneOfButtons] },
    // Files declaring `<button>` are still checked for other elements.
    { filename: iconButtonFile, code: `<input />`, errors: [{ messageId: "preferComponent" }] },
    // Annotations in declaration files (`export declare function`, `export declare const`).
    { filename, code: `<menu />`, errors: [{ messageId: "preferComponent", data: { component: "Menu", tag: "menu", source: ` (see ${path.relative(path.dirname(filename), path.join(fixture, "src/types/menu.d.ts"))})` } }] },
    { filename, code: `<dialog open />`, errors: [{ messageId: "preferComponent" }] },
    // Custom `sources`, including folders skipped by default.
    { filename, options: [{ sources: ["build/**/*.js"] }], code: `<select />`, errors: [{ messageId: "preferComponent" }] },
    { filename, options: [{ sources: ["nested/src/**"] }], code: `<table />`, errors: [{ messageId: "preferComponent" }] },
  ],
});

describe("@systomic-replaces", () => {
  it("parses elements and exceptions", () => {
    expect(parseReplacesLine("input except:hidden,file")).toEqual({
      tags: ["input"],
      except: [
        { prop: "type", value: "hidden" },
        { prop: "type", value: "file" },
      ],
    });
    expect(parseReplacesLine("a, area except:target=_blank")).toEqual({
      tags: ["a", "area"],
      except: [{ prop: "target", value: "_blank" }],
    });
    expect(parseReplacesLine("my-element Foo")).toEqual({ tags: ["my-element"], except: [] });
  });

  it("collects declarations once per package", () => {
    const found = scanReplacements(fixture, undefined, {});
    expect(found.map(({ tag, component }) => `${tag}:${component}`).sort()).toEqual([
      "a:ButtonLink",
      "button:Button",
      "button:IconButton",
      "dialog:Dialog",
      "input:Input",
      "menu:Menu",
      "textarea:Input",
    ]);
    expect(scanReplacements(fixture, undefined, {})).toBe(found);
  });

  it("reads a file that changed even while loadModule still caches the old version", () => {
    const root = mkdtempSync(path.join(tmpdir(), "prefer-component-"));
    try {
      writeFileSync(path.join(root, "package.json"), "{}");
      const file = path.join(root, "button.tsx");
      writeFileSync(file, `/** @systomic-replaces button */\nexport function Button() {}\n`);
      utimesSync(file, 1_000, 1_000);
      loadModule(file);
      // Changed within loadModule's stat cache window, with a newer mtime.
      writeFileSync(file, `/** @systomic-replaces input */\nexport function Input() {}\n`);
      utimesSync(file, 2_000, 2_000);
      expect(scanReplacements(root, undefined, {}).map(({ tag, component }) => `${tag}:${component}`)).toEqual(["input:Input"]);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  it("finds annotations beyond the 64 KiB fast-path scan buffer", () => {
    const root = mkdtempSync(path.join(tmpdir(), "prefer-component-large-"));
    try {
      writeFileSync(path.join(root, "package.json"), "{}");
      const padding = `// ${"x".repeat(100)}\n`.repeat(700);
      writeFileSync(path.join(root, "big.tsx"), `${padding}/** @systomic-replaces summary */\nexport function Summary() {}\n`);
      expect(scanReplacements(root, undefined, {}).map(({ tag, component }) => `${tag}:${component}`)).toEqual(["summary:Summary"]);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });
});
