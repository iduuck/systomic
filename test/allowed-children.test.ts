import path from "node:path";
import rule from "../src/rules/allowed-children.ts";
import { ruleTester } from "./rule-tester.ts";

const filename = path.join(import.meta.dirname, "fixtures/src/app/page.tsx");
const children = {
  ButtonGroup: ["Button"],
  "Tabs.List": ["Tabs.Trigger"],
  ToggleGroup: ["ToggleGroupItem|ToggleGroupSeparator"],
  ul: ["li"],
};
const options = [{ children }];
const tabs = `import { TabsList, TabsTrigger, TabsPanel } from "@/design-system";\n`;
const breadcrumb = `import { BreadcrumbList, BreadcrumbItem, BreadcrumbSeparator } from "@/design-system";\n`;

const notAllowed = (child: string, name: string, allowed: string) => ({
  messageId: "notAllowed" as const,
  data: { child, name, allowed },
});

ruleTester.run("allowed-children", rule, {
  valid: [
    // Nothing is checked without an annotation or config.
    `<TabsList><div /><span /></TabsList>`,
    `function List({ children }) { return <ul>{children}</ul>; }\n<List><div /></List>`,
    { options, code: `<Toolbar><div /></Toolbar>` },
    { filename, code: `import { Tabs } from "@/design-system";\n<Tabs><div /></Tabs>` },
    // Only allowed children, from the config.
    { options, code: `<ButtonGroup><Button /><Button /></ButtonGroup>` },
    { options, code: `<ToggleGroup><ToggleGroupItem /><ToggleGroupSeparator /><ToggleGroupItem /></ToggleGroup>` },
    { options, code: `<ul><li>One</li><li>Two</li></ul>` },
    // Member names.
    { options, code: `<Tabs.List><Tabs.Trigger value="a" /><Tabs.Trigger value="b" /></Tabs.List>` },
    // Whitespace, text and comments aren't children elements.
    { options, code: `<ButtonGroup>\n  {/* primary actions */}\n  <Button />\n  {}\n</ButtonGroup>` },
    // Fragments, conditions, arrays and maps are looked through.
    { options, code: `<ButtonGroup><><Button /><Button /></></ButtonGroup>` },
    { options, code: `import { Fragment } from "react";\n<ButtonGroup><Fragment key="a"><Button /></Fragment></ButtonGroup>` },
    { options, code: `import React from "react";\n<ButtonGroup><React.Fragment><Button /></React.Fragment></ButtonGroup>` },
    { options, code: `<ButtonGroup>{canEdit && <Button />}{fallback || <Button />}{custom ?? <Button />}</ButtonGroup>` },
    { options, code: `<ButtonGroup>{open ? <Button /> : <Button variant="ghost" />}</ButtonGroup>` },
    { options, code: `<ButtonGroup>{[<Button key="a" />, <Button key="b" />]}</ButtonGroup>` },
    { options, code: `<ButtonGroup>{actions.map((action) => <Button key={action.id} />)}</ButtonGroup>` },
    { options, code: `<ButtonGroup>{actions?.map((action) => { if (action.hidden) return null; return <Button key={action.id} />; })}</ButtonGroup>` },
    { options, code: `<ButtonGroup>{groups.flatMap((group) => [<Button key={group.id} />, <Button key={group.id + "-more"} />])}</ButtonGroup>` },
    { options, code: `<ButtonGroup>{actions.map(function (action) { return <Button key={action.id} />; })}</ButtonGroup>` },
    // Opaque children can't be known.
    { options, code: `function Group({ children }) { return <ButtonGroup>{children}</ButtonGroup>; }` },
    { options, code: `function Group(props) { return <ButtonGroup>{props.children}</ButtonGroup>; }` },
    { options, code: `<ButtonGroup>{renderButtons()}</ButtonGroup>` },
    { options, code: `const extra = <div />;\n<ButtonGroup>{extra}</ButtonGroup>` },
    { options, code: `<ButtonGroup>{...items}</ButtonGroup>` },
    { options, code: `<ButtonGroup>{items.filter(Boolean)}</ButtonGroup>` },
    { options, code: `<ButtonGroup children={<div />} />` },
    // Only direct children: what an allowed child renders inside is its own business.
    { options, code: `<ButtonGroup><Button><span>Save</span><Icon /></Button></ButtonGroup>` },
    // Aliased imports are matched by their imported name.
    { options, code: `import { Button as Action } from "@acme/ui";\n<ButtonGroup><Action /></ButtonGroup>` },
    // `@systomic-children` on a design-system component, through the barrel.
    { filename, code: tabs + `<TabsList><TabsTrigger value="a" /><TabsTrigger value="b" /></TabsList>` },
    { filename, code: `import { TabsList as List, TabsTrigger as Trigger } from "@/design-system";\n<List><Trigger value="a" /></List>` },
    { filename, code: breadcrumb + `<BreadcrumbList><BreadcrumbItem /><BreadcrumbSeparator /><BreadcrumbItem /></BreadcrumbList>` },
    // A namespace import.
    { filename, code: `import * as UI from "@/design-system";\n<UI.TabsList><UI.TabsTrigger value="a" /></UI.TabsList>` },
    { filename, code: `import * as UI from "@/design-system";\nimport { TabsTrigger } from "@/design-system";\n<UI.TabsList><TabsTrigger value="a" /></UI.TabsList>` },
    // Re-exported under another name: still the annotated component and its allowed child.
    { filename, code: `import { SegmentList, Segment } from "@/design-system/aliases";\n<SegmentList><Segment value="a" /></SegmentList>` },
    // An annotated component from a package.
    { filename, code: `import { SegmentedControl, SegmentedItem } from "@acme/source-ui";\n<SegmentedControl><SegmentedItem value="a" /></SegmentedControl>` },
    // Compound objects (`Breadcrumb.List`) aren't followed for annotations: configure them by name instead.
    { filename, code: `import { Breadcrumb } from "@/design-system";\n<Breadcrumb.List><div /></Breadcrumb.List>` },
    // Local and nested annotated components.
    { code: `/** @systomic-children MenuItem */\nfunction MenuList({ children }) { return <div role="menu">{children}</div>; }\n<MenuList><MenuItem /></MenuList>` },
    { code: `export function Page() {\n  /** @systomic-children MenuItem */\n  const MenuList = ({ children }) => <div role="menu">{children}</div>;\n  return <MenuList><MenuItem /></MenuList>;\n}` },
    // Nested components are scoped: same-named components in other functions keep their own contract.
    { code: `function Inbox() {\n  /** @systomic-children MenuItem */\n  const MenuList = ({ children }) => <div role="menu">{children}</div>;\n  return <MenuList><MenuItem /></MenuList>;\n}\nfunction Settings() {\n  /** @systomic-children MenuGroup */\n  const MenuList = ({ children }) => <div role="menu">{children}</div>;\n  return <MenuList><MenuGroup /></MenuList>;\n}\n` },
    { code: `function Inbox() {\n  /** @systomic-children MenuItem */\n  const MenuList = ({ children }) => <div role="menu">{children}</div>;\n  return <MenuList><MenuItem /></MenuList>;\n}\nfunction Plain() {\n  const MenuList = ({ children }) => <div>{children}</div>;\n  return <MenuList><div /></MenuList>;\n}\n` },
    { code: `function Plain() {\n  const MenuList = ({ children }) => <div>{children}</div>;\n  return <MenuList><div /></MenuList>;\n}\nfunction Inbox() {\n  /** @systomic-children MenuItem */\n  const MenuList = ({ children }) => <div role="menu">{children}</div>;\n  return <MenuList><MenuItem /></MenuList>;\n}\n` },
    // A nested component shadows an annotated top-level one.
    { code: `/** @systomic-children MenuItem */\nfunction MenuList({ children }) { return <div role="menu">{children}</div>; }\nfunction Plain() {\n  const MenuList = ({ children }) => <div>{children}</div>;\n  return <MenuList><div /></MenuList>;\n}\n<MenuList><MenuItem /></MenuList>` },
    // \`switch\` and \`try\` returns in block callbacks.
    { options, code: `<ButtonGroup>{actions.map((action) => { switch (action.kind) { case "primary": return <Button key="p" />; default: return <Button key="d" />; } })}</ButtonGroup>` },
    { options, code: `<ButtonGroup>{actions.map((action) => { try { return <Button key={action.id} />; } catch { return <Button key="fallback" />; } finally { log(action); } })}</ButtonGroup>` },
    // The left side of \`&&\` is never rendered as an element.
    { options, code: `<ButtonGroup>{(custom ?? <span />) && <Button />}</ButtonGroup>` },
    { options, code: `<ButtonGroup>{<div /> && <Button />}</ButtonGroup>` },
    // Expression statements in block callbacks are discarded, only returns render.
    { options, code: `<ButtonGroup>{actions.map((action) => { preview && <span />; return <Button key={action.id} />; })}</ButtonGroup>` },
    { options, code: `<ButtonGroup>{actions.map(function (action) { <div />; return <Button key={action.id} />; })}</ButtonGroup>` },
    // The config wins over the annotation.
    { filename, options: [{ children: { TabsList: ["TabsTrigger", "TabsIndicator"] } }], code: tabs + `<TabsList><TabsTrigger value="a" /><TabsIndicator /></TabsList>` },
  ],
  invalid: [
    {
      options,
      code: `<ButtonGroup>\n  <Button />\n  <div className="divider" />\n</ButtonGroup>`,
      errors: [{ ...notAllowed("div", "ButtonGroup", "`<Button>`"), line: 3 }],
    },
    {
      options,
      code: `<ButtonGroup><Button /><Badge /><span /></ButtonGroup>`,
      errors: [notAllowed("Badge", "ButtonGroup", "`<Button>`"), notAllowed("span", "ButtonGroup", "`<Button>`")],
    },
    {
      options,
      code: `<ToggleGroup><ToggleGroupItem /><hr /></ToggleGroup>`,
      errors: [notAllowed("hr", "ToggleGroup", "`<ToggleGroupItem>`, `<ToggleGroupSeparator>`")],
    },
    { options, code: `<ul><li /><div /></ul>`, errors: [notAllowed("div", "ul", "`<li>`")] },
    { options, code: `<Tabs.List><Tabs.Panel /></Tabs.List>`, errors: [notAllowed("Tabs.Panel", "Tabs.List", "`<Tabs.Trigger>`")] },
    // A stray wrapper around allowed children.
    { options, code: `<ButtonGroup><div><Button /></div></ButtonGroup>`, errors: [notAllowed("div", "ButtonGroup", "`<Button>`")] },
    // Inside fragments, conditions, arrays and maps.
    { options, code: `<ButtonGroup><><Button /><div /></></ButtonGroup>`, errors: 1 },
    { options, code: `import { Fragment } from "react";\n<ButtonGroup><Fragment><a /></Fragment></ButtonGroup>`, errors: 1 },
    { options, code: `import React from "react";\n<ButtonGroup><React.Fragment><a /></React.Fragment></ButtonGroup>`, errors: 1 },
    { options, code: `<ButtonGroup>{canEdit && <div />}</ButtonGroup>`, errors: 1 },
    { options, code: `<ButtonGroup>{fallback || <div />}</ButtonGroup>`, errors: 1 },
    { options, code: `<ButtonGroup>{custom ?? <div />}</ButtonGroup>`, errors: 1 },
    { options, code: `<ButtonGroup>{open ? <Button /> : <span />}</ButtonGroup>`, errors: 1 },
    { options, code: `<ButtonGroup>{[<Button key="a" />, <div key="b" />]}</ButtonGroup>`, errors: 1 },
    { options, code: `<ButtonGroup>{actions.map((action) => <div key={action.id}><Button /></div>)}</ButtonGroup>`, errors: 1 },
    { options, code: `<ButtonGroup>{actions.map((action) => { return <span key={action.id} />; })}</ButtonGroup>`, errors: 1 },
    { options, code: `<ButtonGroup>{groups.flatMap((group) => [<Button key="a" />, <hr key="b" />])}</ButtonGroup>`, errors: 1 },
    // From `@systomic-children` on a design-system component.
    {
      filename,
      code: tabs + `<TabsList><TabsTrigger value="a" /><TabsPanel value="a" /></TabsList>`,
      errors: [notAllowed("TabsPanel", "TabsList", "`<TabsTrigger>`")],
    },
    {
      filename,
      code: `import { TabsList as List } from "@/design-system";\n<List><div /></List>`,
      errors: [notAllowed("div", "List", "`<TabsTrigger>`")],
    },
    {
      filename,
      code: breadcrumb + `<BreadcrumbList><BreadcrumbItem /><span>/</span></BreadcrumbList>`,
      errors: [notAllowed("span", "BreadcrumbList", "`<BreadcrumbItem>`, `<BreadcrumbSeparator>`")],
    },
    // A namespace import.
    {
      filename,
      code: `import * as UI from "@/design-system";\n<UI.TabsList><UI.TabsPanel value="a" /></UI.TabsList>`,
      errors: [notAllowed("UI.TabsPanel", "UI.TabsList", "`<TabsTrigger>`")],
    },
    // Re-exported under another name.
    { filename, code: `import { SegmentList } from "@/design-system/aliases";\n<SegmentList><div /></SegmentList>`, errors: 1 },
    // A package.
    { filename, code: `import { SegmentedControl } from "@acme/source-ui";\n<SegmentedControl><div /></SegmentedControl>`, errors: 1 },
    // Local and nested annotated components.
    {
      code: `/** @systomic-children MenuItem */\nfunction MenuList({ children }) { return <div role="menu">{children}</div>; }\n<MenuList><MenuItem /><hr /></MenuList>`,
      errors: [notAllowed("hr", "MenuList", "`<MenuItem>`")],
    },
    {
      code: `export function Page() {\n  /** @systomic-children MenuItem */\n  const MenuList = ({ children }) => <div role="menu">{children}</div>;\n  return <MenuList><MenuItem /><div /></MenuList>;\n}`,
      errors: [notAllowed("div", "MenuList", "`<MenuItem>`")],
    },
    // Nested components are scoped: each function's \`MenuList\` uses its own contract.
    {
      code: `function Inbox() {\n  /** @systomic-children MenuItem */\n  const MenuList = ({ children }) => <div role="menu">{children}</div>;\n  return <MenuList><MenuItem /></MenuList>;\n}\nfunction Settings() {\n  /** @systomic-children MenuGroup */\n  const MenuList = ({ children }) => <div role="menu">{children}</div>;\n  return <MenuList><MenuItem /></MenuList>;\n}\n`,
      errors: [notAllowed("MenuItem", "MenuList", "`<MenuGroup>`")],
    },
    {
      code: `function Inbox() {\n  /** @systomic-children MenuItem */\n  const MenuList = ({ children }) => <div role="menu">{children}</div>;\n  return <MenuList><MenuGroup /></MenuList>;\n}\nfunction Settings() {\n  /** @systomic-children MenuGroup */\n  const MenuList = ({ children }) => <div role="menu">{children}</div>;\n  return <MenuList><MenuGroup /></MenuList>;\n}\n`,
      errors: [notAllowed("MenuGroup", "MenuList", "`<MenuItem>`")],
    },
    { code: `function Plain() {\n  const MenuList = ({ children }) => <div>{children}</div>;\n  return <MenuList><div /></MenuList>;\n}\nfunction Inbox() {\n  /** @systomic-children MenuItem */\n  const MenuList = ({ children }) => <div role="menu">{children}</div>;\n  return <MenuList><div /></MenuList>;\n}\n`, errors: [notAllowed("div", "MenuList", "`<MenuItem>`")] },
    // The top-level component is still checked outside the function that shadows it.
    { code: `/** @systomic-children MenuItem */\nfunction MenuList({ children }) { return <div role="menu">{children}</div>; }\nfunction Plain() {\n  const MenuList = ({ children }) => <div>{children}</div>;\n  return <MenuList><div /></MenuList>;\n}\n<MenuList><hr /></MenuList>`, errors: [notAllowed("hr", "MenuList", "`<MenuItem>`")] },
    // \`switch\` and \`try\` returns in block callbacks.
    {
      options,
      code: `<ButtonGroup>{actions.map((action) => { switch (action.kind) { case "separator": return <hr key="s" />; case "primary": return <Button key="p" />; default: return <span key="d" />; } })}</ButtonGroup>`,
      errors: [notAllowed("hr", "ButtonGroup", "`<Button>`"), notAllowed("span", "ButtonGroup", "`<Button>`")],
    },
    {
      options,
      code: `<ButtonGroup>{actions.map((action) => { try { return <div key="t" />; } catch { return <span key="c" />; } finally { if (done) return <hr key="f" />; } })}</ButtonGroup>`,
      errors: [notAllowed("div", "ButtonGroup", "`<Button>`"), notAllowed("span", "ButtonGroup", "`<Button>`"), notAllowed("hr", "ButtonGroup", "`<Button>`")],
    },
    // Only the right side of \`&&\` renders.
    { options, code: `<ButtonGroup>{<Button /> && <span />}</ButtonGroup>`, errors: [notAllowed("span", "ButtonGroup", "`<Button>`")] },
    { options, code: `<ButtonGroup>{(custom ?? <Button />) && <div />}</ButtonGroup>`, errors: [notAllowed("div", "ButtonGroup", "`<Button>`")] },
    // \`||\` and \`??\` can render either side.
    { options, code: `<ButtonGroup>{(custom ?? <span />) || <div />}</ButtonGroup>`, errors: 2 },
    // A discarded expression statement doesn't count, the returned element does.
    { options, code: `<ButtonGroup>{actions.map((action) => { <Button />; return <div key={action.id} />; })}</ButtonGroup>`, errors: [notAllowed("div", "ButtonGroup", "`<Button>`")] },
    // Nested containers are each checked against their own list.
    {
      options: [{ children: { Menu: ["MenuGroup"], MenuGroup: ["MenuItem"] } }],
      code: `<Menu><MenuGroup><MenuItem /><div /></MenuGroup><span /></Menu>`,
      errors: [notAllowed("div", "MenuGroup", "`<MenuItem>`"), notAllowed("span", "Menu", "`<MenuGroup>`")],
    },
    // The config wins over the annotation.
    {
      filename,
      options: [{ children: { TabsList: ["TabsTab"] } }],
      code: tabs + `<TabsList><TabsTrigger value="a" /></TabsList>`,
      errors: [notAllowed("TabsTrigger", "TabsList", "`<TabsTab>`")],
    },
    // The config matches the imported name too.
    {
      filename,
      options: [{ children: { TabsList: ["TabsTab"] } }],
      code: `import { TabsList as List } from "@/design-system";\n<List><div /></List>`,
      errors: [notAllowed("div", "List", "`<TabsTab>`")],
    },
  ],
});
