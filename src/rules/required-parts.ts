import { defineRule, type ESTree } from "@oxlint/plugins";
import { currentModule, resolveSettings } from "../utils/classes.ts";
import { componentTagValues } from "../utils/components.ts";
import { findDeclaration, type ParsedModule, type ResolveSettings } from "../utils/modules.ts";

/**
 * A required part, or a list of alternatives (`["DialogContent", "DialogPopup"]`).
 * A lowercase alternative names a prop that replaces the part when set (`["MenuTrigger", "anchor"]`).
 */
type Part = string | string[];

interface Options {
  /** Composite to parts it must contain, for example `{ "Accordion": ["AccordionItem", "AccordionTrigger", "AccordionPanel"] }`. */
  parts?: Record<string, Part[]>;
}

const TAG = "@systomic-parts";
/** How deep to look into other components rendered inside a composite (`<FaqItem>` rendering `<AccordionItem>`). */
const MAX_COMPONENT_DEPTH = 2;

type AnyNode = ESTree.Node & Record<string, unknown>;

/**
 * `anchor` in `MenuTrigger|anchor` may be a prop, `MenuTrigger` and `Select.Trigger` are parts.
 * Only alternatives are checked as props: a lone `label` stays the `<label>` element.
 */
const isProp = (alternative: string): boolean => /^[a-z][\w-]*$/.test(alternative);

/** Props set on an element; `prop={undefined}`, `prop={void 0}` and `prop={null}` don't count. */
function propsSetOn(element: ESTree.JSXOpeningElement, out: Set<string>) {
  for (const attribute of element.attributes) {
    if (attribute.type !== "JSXAttribute" || attribute.name.type !== "JSXIdentifier") continue;
    const value = attribute.value;
    if (value?.type === "JSXExpressionContainer") {
      const expression = unwrap(value.expression as ESTree.Node);
      if (expression.type === "Identifier" && expression.name === "undefined") continue;
      if (expression.type === "UnaryExpression" && expression.operator === "void") continue;
      if (expression.type === "Literal" && expression.value === null && !("regex" in expression)) continue;
    }
    out.add(attribute.name.name);
  }
}

/** Visit every node below `node` (not `node` itself); return `false` from `visit` to skip a subtree. */
function walk(node: ESTree.Node, visit: (child: ESTree.Node) => boolean | void) {
  for (const key of Object.keys(node)) {
    if (key === "parent" || key === "loc" || key === "range") continue;
    const value = (node as AnyNode)[key];
    const children = Array.isArray(value) ? value : [value];
    for (const child of children) {
      if (!child || typeof child !== "object" || typeof (child as AnyNode).type !== "string") continue;
      if (visit(child as ESTree.Node) !== false) walk(child as ESTree.Node, visit);
    }
  }
}

/** Local name to imported name for named imports (`import { Item as AccordionItem }`). */
function importedNames(program: ESTree.Program): Map<string, string> {
  const names = new Map<string, string>();
  for (const statement of program.body) {
    if (statement.type !== "ImportDeclaration") continue;
    for (const specifier of statement.specifiers) {
      if (specifier.type !== "ImportSpecifier") continue;
      const imported = specifier.imported.type === "Identifier" ? specifier.imported.name : String(specifier.imported.value);
      names.set(specifier.local.name, imported);
    }
  }
  return names;
}

/** `Accordion.Item` as written, with the root identifier mapped to its imported name. */
function elementName(name: ESTree.JSXElementName, imports: Map<string, string>): { local: string; canonical: string } {
  switch (name.type) {
    case "JSXIdentifier":
      return { local: name.name, canonical: imports.get(name.name) ?? name.name };
    case "JSXNamespacedName":
      return { local: `${name.namespace.name}:${name.name.name}`, canonical: `${name.namespace.name}:${name.name.name}` };
    case "JSXMemberExpression": {
      const object = elementName(name.object as ESTree.JSXElementName, imports);
      return { local: `${object.local}.${name.property.name}`, canonical: `${object.canonical}.${name.property.name}` };
    }
  }
}

function unwrap(node: ESTree.Node): ESTree.Node {
  let current = node;
  while (
    current.type === "ParenthesizedExpression" ||
    current.type === "TSAsExpression" ||
    current.type === "TSSatisfiesExpression" ||
    current.type === "TSTypeAssertion" ||
    current.type === "TSNonNullExpression"
  ) {
    current = current.expression;
  }
  return current;
}

function containsJsx(node: ESTree.Node): boolean {
  if (node.type === "JSXElement" || node.type === "JSXFragment") return true;
  let found = false;
  walk(node, (child) => {
    if (child.type === "JSXElement" || child.type === "JSXFragment") found = true;
    return !found;
  });
  return found;
}

/** Props and parameters without a visible value: `{items}` may be elements passed in, `{label}` usually isn't. */
const mayHoldElements = (name: string): boolean => /^(children|content|slots?|items|parts|body|panels?|sections?)$/i.test(name);

/** `const x = ...` initializer of `name` in `program`, or inside the enclosing function bodies. */
function initializerOf(program: ESTree.Program, name: string, root: ESTree.Node): ESTree.Node | null {
  let init: ESTree.Node | null = null;
  walk(program as unknown as ESTree.Node, (child) => {
    if (init) return false;
    if (child === root) return false;
    if (child.type === "VariableDeclarator" && child.id.type === "Identifier" && child.id.name === name && child.init) {
      init = child.init as ESTree.Node;
      return false;
    }
  });
  return init;
}

export default defineRule({
  meta: {
    type: "problem",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/required-parts.md",
      description: "Composable components (Accordion, Dialog, Tabs, …) must contain every required part.",
    },
    messages: {
      missing: "`<{{ name }}>` is missing {{ missing }}. Render every required part, as in the component's full example.",
    },
    schema: [
      {
        type: "object",
        properties: {
          parts: {
            type: "object",
            additionalProperties: {
              type: "array",
              items: { anyOf: [{ type: "string" }, { type: "array", items: { type: "string" } }] },
            },
          },
        },
        additionalProperties: false,
      },
    ],
  },
  create(context) {
    const options = (context.options[0] ?? {}) as Options;
    const configured = options.parts ?? {};
    const settings: ResolveSettings = resolveSettings(context);
    const program = context.sourceCode.ast as unknown as ESTree.Program;
    const imports = importedNames(program);
    let module: ParsedModule | null = null;
    const current = () => (module ??= currentModule(context));
    const annotated = new Map<string, Part[] | null>();

    function requiredParts(name: ESTree.JSXElementName): Part[] | null {
      const { local, canonical } = elementName(name, imports);
      const fromOptions = configured[canonical] ?? configured[local];
      if (fromOptions) return fromOptions;
      // `@systomic-parts` on the component's declaration (local, imported or from a package).
      if (name.type !== "JSXIdentifier" || !/^[A-Z]/.test(local)) return null;
      if (!annotated.has(local)) {
        const tag = componentTagValues(current(), local, TAG, settings);
        annotated.set(local, tag ? tag.values.map((value) => (value.includes("|") ? value.split("|") : value)) : null);
      }
      return annotated.get(local) ?? null;
    }

    /** Names of JSX elements a component declared in `found.module` renders (mapped through that module's imports). */
    function renderedBy(componentModule: ParsedModule, node: ESTree.Node, depth: number, out: Set<string>, seen: Set<ESTree.Node>) {
      if (seen.has(node)) return;
      seen.add(node);
      const moduleImports = importedNames(componentModule.program);
      walk(node, (child) => {
        if (child.type !== "JSXElement") return;
        const { local, canonical } = elementName(child.openingElement.name, moduleImports);
        out.add(local).add(canonical);
        if (depth < MAX_COMPONENT_DEPTH && child.openingElement.name.type === "JSXIdentifier" && /^[A-Z]/.test(local)) {
          const found = findDeclaration(componentModule, local, settings);
          if (found) renderedBy(found.module, found.node, depth + 1, out, seen);
        }
      });
    }

    /**
     * Names rendered below `root`, or `null` when part of the content can't be known
     * (`{children}`, `{renderItems()}`, a variable holding JSX).
     */
    function renderedBelow(root: ESTree.JSXElement, props: Set<string>): Set<string> | null {
      const names = new Set<string>();
      let opaque = false;
      const seen = new Set<ESTree.Node>();
      walk(root, (child) => {
        if (opaque) return false;
        if (child.type === "JSXSpreadChild") opaque = true;
        if (child.type === "JSXExpressionContainer") {
          const expression = unwrap(child.expression as ESTree.Node);
          if (expression.type === "JSXEmptyExpression") return;
          if (expression.type === "Identifier") {
            // A variable holding JSX, or a prop that usually carries elements (`children`, `items`, `content`).
            const init = initializerOf(program, expression.name, root);
            opaque = init ? containsJsx(init) : mayHoldElements(expression.name);
          } else if (expression.type === "MemberExpression" && !expression.computed && expression.property.type === "Identifier" && expression.property.name === "children") {
            opaque = true;
          } else if (expression.type === "CallExpression") {
            const callee = unwrap(expression.callee as ESTree.Node);
            const calleeName =
              callee.type === "Identifier" ? callee.name : callee.type === "MemberExpression" && callee.property.type === "Identifier" ? callee.property.name : "";
            if (calleeName.startsWith("render")) opaque = true;
          }
        }
        if (child.type === "JSXElement") {
          const name = child.openingElement.name;
          const { local, canonical } = elementName(name, imports);
          names.add(local).add(canonical);
          propsSetOn(child.openingElement, props);
          // Components rendered inside may render the parts themselves (`<FaqItem>` to `<AccordionItem>`).
          if (name.type === "JSXIdentifier" && /^[A-Z]/.test(local)) {
            const found = findDeclaration(current(), local, settings);
            if (found) renderedBy(found.module, found.node, 1, names, seen);
          }
        }
      });
      return opaque ? null : names;
    }

    return {
      JSXElement(node: ESTree.JSXElement) {
        const required = requiredParts(node.openingElement.name);
        if (!required || required.length === 0) return;
        // `<Accordion {...props} />` or `children={…}`: the parts come from elsewhere.
        const passesChildren = node.openingElement.attributes.some(
          (attribute) =>
            attribute.type === "JSXSpreadAttribute" ||
            (attribute.name.type === "JSXIdentifier" && attribute.name.name === "children"),
        );
        if (passesChildren) return;
        // Props set on the composite or anything below it (`<MenuContent anchor={row}>` in place of `MenuTrigger`).
        const props = new Set<string>();
        propsSetOn(node.openingElement, props);
        const rendered = renderedBelow(node, props);
        if (!rendered) return;
        // An alternative like `anchor` counts as a rendered `<anchor>` or a set `anchor` prop.
        const present = (alternative: string) => rendered.has(alternative) || (isProp(alternative) && props.has(alternative));
        const missing = required.filter((part) => (Array.isArray(part) ? !part.some(present) : !rendered.has(part)));
        if (missing.length === 0) return;
        const quote = (alternative: string) => `\`${alternative}\``;
        // Next to a component (`MenuTrigger|anchor`) a lowercase alternative reads as a prop; among elements (`label|legend`) as an element.
        const describe = (part: Part) =>
          Array.isArray(part)
            ? part
                .map((alternative) => (isProp(alternative) && part.some((other) => !isProp(other)) ? `the ${quote(alternative)} prop` : quote(alternative)))
                .join(" or ")
            : quote(part);
        context.report({
          messageId: "missing",
          node: node.openingElement,
          data: { name: elementName(node.openingElement.name, imports).local, missing: missing.map(describe).join(", ") },
        });
      },
    };
  },
});
