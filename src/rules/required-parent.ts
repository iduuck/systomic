import { defineRule, type ESTree } from "@oxlint/plugins";
import { currentModule, resolveSettings } from "../utils/classes.ts";
import { componentTagValues } from "../utils/components.ts";
import { currentModuleEpoch, findDeclaration, type ParsedModule, type ResolveSettings, settingsKey } from "../utils/modules.ts";

/**
 * A required ancestor, or a list of alternatives (`["FieldLabel", "aria-label", "aria-labelledby"]`).
 * A lowercase alternative names a prop on the element itself that satisfies the requirement.
 */
type Parent = string | string[];

interface Options {
  /** Component to ancestors it must sit inside, for example `{ "Checkbox": [["FieldLabel", "aria-label", "aria-labelledby"]] }`. */
  parents?: Record<string, Parent[]>;
}

const TAG = "@systomic-inside";
/** How deep to look into ancestor components wrapping the element (`<FormField>` rendering `<FieldLabel>{children}</FieldLabel>`). */
const MAX_COMPONENT_DEPTH = 2;

type AnyNode = ESTree.Node & Record<string, unknown>;

/**
 * `aria-label` in `FieldLabel|aria-label` may be a prop, `FieldLabel` and `Field.Label` are ancestors.
 * Only alternatives are checked as props: a lone `label` stays the `<label>` element.
 */
const isProp = (alternative: string): boolean => /^[a-z][\w-]*$/.test(alternative);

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

/** Props set on an element (`prop={undefined}`, `prop={void 0}` and `prop={null}` don't count), plus whether it spreads props. */
function propsSetOn(element: ESTree.JSXOpeningElement): { props: Set<string>; hasSpread: boolean } {
  const props = new Set<string>();
  let hasSpread = false;
  for (const attribute of element.attributes) {
    if (attribute.type === "JSXSpreadAttribute") {
      hasSpread = true;
      continue;
    }
    if (attribute.type !== "JSXAttribute" || attribute.name.type !== "JSXIdentifier") continue;
    const value = attribute.value;
    if (value?.type === "JSXExpressionContainer") {
      const expression = unwrap(value.expression as ESTree.Node);
      if (expression.type === "Identifier" && expression.name === "undefined") continue;
      if (expression.type === "UnaryExpression" && expression.operator === "void") continue;
      if (expression.type === "Literal" && expression.value === null && !("regex" in expression)) continue;
    }
    props.add(attribute.name.name);
  }
  return { props, hasSpread };
}

/** Visit every node below `node` (not `node` itself); return `false` from `visit` to skip a subtree. */
function walk(node: ESTree.Node, visit: (child: ESTree.Node) => boolean | void) {
  const record = node as AnyNode;
  for (const key in record) {
    if (key === "parent" || key === "loc" || key === "range") continue;
    const value = record[key];
    if (!value || typeof value !== "object") continue;
    if (Array.isArray(value)) {
      for (let i = 0; i < value.length; i++) {
        const child = value[i];
        if (child && typeof child === "object" && typeof (child as AnyNode).type === "string") {
          if (visit(child as ESTree.Node) !== false) walk(child as ESTree.Node, visit);
        }
      }
    } else if (typeof (value as AnyNode).type === "string") {
      if (visit(value as ESTree.Node) !== false) walk(value as ESTree.Node, visit);
    }
  }
}

const importedNamesCache = new WeakMap<ESTree.Program, Map<string, string>>();

/** Local name to imported name for named imports (`import { FieldLabel as Label }`). */
function importedNames(program: ESTree.Program): Map<string, string> {
  let names = importedNamesCache.get(program);
  if (names) return names;
  names = new Map<string, string>();
  for (const statement of program.body) {
    if (statement.type !== "ImportDeclaration") continue;
    for (const specifier of statement.specifiers) {
      if (specifier.type !== "ImportSpecifier") continue;
      const imported = specifier.imported.type === "Identifier" ? specifier.imported.name : String(specifier.imported.value);
      names.set(specifier.local.name, imported);
    }
  }
  importedNamesCache.set(program, names);
  return names;
}

/** `Field.Label` as written, with the root identifier mapped to its imported name. */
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

const containsChildrenCache = new WeakMap<ESTree.Node, boolean>();
const wrappersOfCache = new WeakMap<ESTree.Node, Map<string, Set<string>>>();

/** Whether `element` forwards or wraps `children` (`{children}`, `{props.children}`, `children={…}`, `{...props}`). */
function wrapsChildren(element: ESTree.JSXElement): boolean {
  const cached = containsChildrenCache.get(element);
  if (cached !== undefined) return cached;
  const passesViaAttr = element.openingElement.attributes.some(
    (attr) =>
      attr.type === "JSXSpreadAttribute" ||
      (attr.type === "JSXAttribute" && attr.name.type === "JSXIdentifier" && attr.name.name === "children"),
  );
  if (passesViaAttr) {
    containsChildrenCache.set(element, true);
    return true;
  }
  let found = false;
  walk(element, (child) => {
    if (child.type === "Identifier" && child.name === "children") {
      // Skip the `children` property key in `{ children: … }` or `JSXAttribute` name.
      found = true;
      return false;
    }
    return !found;
  });
  containsChildrenCache.set(element, found);
  return found;
}

function isComponentWrapperCall(node: ESTree.CallExpression): boolean {
  const callee = unwrap(node.callee as ESTree.Node);
  const name =
    callee.type === "Identifier"
      ? callee.name
      : callee.type === "MemberExpression" && !callee.computed && callee.property.type === "Identifier"
        ? callee.property.name
        : "";
  return name === "forwardRef" || name === "memo";
}

function isComponentFunction(fn: ESTree.Node): boolean {
  const parent = fn.parent;
  if (fn.type === "FunctionDeclaration") {
    if (fn.id && /^[A-Z]/.test(fn.id.name)) return true;
    return parent?.type === "ExportDefaultDeclaration";
  }
  if (fn.type !== "ArrowFunctionExpression" && fn.type !== "FunctionExpression") return false;
  if (fn.type === "FunctionExpression" && fn.id && /^[A-Z]/.test(fn.id.name)) return true;
  let cur: ESTree.Node | null | undefined = parent;
  while (cur) {
    if (
      cur.type === "ParenthesizedExpression" ||
      cur.type === "TSAsExpression" ||
      cur.type === "TSSatisfiesExpression" ||
      cur.type === "TSTypeAssertion" ||
      cur.type === "TSNonNullExpression"
    ) {
      cur = cur.parent;
      continue;
    }
    if (cur.type === "CallExpression") {
      if (!isComponentWrapperCall(cur)) return false;
      cur = cur.parent;
      continue;
    }
    if (cur.type === "VariableDeclarator") {
      return cur.id.type === "Identifier" && /^[A-Z]/.test(cur.id.name);
    }
    if (cur.type === "ExportDefaultDeclaration") return true;
    if (cur.type === "Property" && cur.key.type === "Identifier" && /^[A-Z]/.test(cur.key.name)) return true;
    return false;
  }
  return false;
}

/**
 * Whether `node` is returned directly at the root of a reusable component (no enclosing JSX element).
 * Wrapper components like `export function TermsCheckbox(props) { return <Checkbox {...props} />; }`
 * or `export function FaqItem() { return <AccordionItem>…</AccordionItem>; }` rely on their callers
 * to provide the required parent.
 */
function isComponentRoot(node: ESTree.JSXElement): boolean {
  let cur: ESTree.Node | null | undefined = node.parent;
  while (cur) {
    if (cur.type === "FunctionDeclaration" || cur.type === "FunctionExpression" || cur.type === "ArrowFunctionExpression") {
      return isComponentFunction(cur);
    }
    if (
      cur.type === "ParenthesizedExpression" ||
      cur.type === "TSAsExpression" ||
      cur.type === "TSSatisfiesExpression" ||
      cur.type === "TSTypeAssertion" ||
      cur.type === "TSNonNullExpression" ||
      cur.type === "ConditionalExpression" ||
      cur.type === "LogicalExpression" ||
      cur.type === "JSXFragment" ||
      cur.type === "ReturnStatement" ||
      cur.type === "BlockStatement" ||
      cur.type === "IfStatement" ||
      cur.type === "SwitchCase" ||
      cur.type === "SwitchStatement"
    ) {
      cur = cur.parent;
      continue;
    }
    return false;
  }
  return false;
}

const quote = (alternative: string) => `\`${alternative}\``;

function describe(parent: Parent): string {
  if (!Array.isArray(parent)) return quote(parent);
  const elements = parent.filter((alt) => !isProp(alt));
  const props = parent.filter(isProp);
  if (elements.length > 0 && props.length > 0) {
    const propText = `the ${props.map(quote).join(" or ")} prop`;
    return `${elements.map(quote).join(" or ")} (or have ${propText})`;
  }
  return parent.map(quote).join(" or ");
}

export default defineRule({
  meta: {
    type: "problem",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/required-parent.md",
      description: "Child components (Checkbox, RadioGroupItem, FieldTitle, …) must be rendered inside their required parent.",
    },
    messages: {
      missing: "`<{{ name }}>` must be inside {{ missing }}.",
    },
    schema: [
      {
        type: "object",
        properties: {
          parents: {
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
    const configured = options.parents ?? {};
    const settings: ResolveSettings = resolveSettings(context);
    const program = context.sourceCode.ast as unknown as ESTree.Program;
    const imports = importedNames(program);
    let module: ParsedModule | null = null;
    const current = () => (module ??= currentModule(context));
    const annotated = new Map<string, Parent[] | null>();

    function requiredParents(name: ESTree.JSXElementName): Parent[] | null {
      if (name.type === "JSXIdentifier") {
        const local = name.name;
        const isComponent = local.charCodeAt(0) >= 65 && local.charCodeAt(0) <= 90;
        const canonical = imports.get(local) ?? local;
        const fromOptions = configured[canonical] ?? configured[local];
        if (fromOptions) return fromOptions;
        if (!isComponent) return null;
        if (!annotated.has(local)) {
          const tag = componentTagValues(current(), local, TAG, settings);
          annotated.set(local, tag ? tag.values.map((value) => (value.includes("|") ? value.split("|") : value)) : null);
        }
        return annotated.get(local) ?? null;
      }
      const { local, canonical } = elementName(name, imports);
      return configured[canonical] ?? configured[local] ?? null;
    }

    const sKey = settingsKey(settings);

    /** Names of JSX elements in `node` that wrap the component's `children`, resolved up to `MAX_COMPONENT_DEPTH`. */
    function wrappersOf(componentModule: ParsedModule, node: ESTree.Node, depth: number, out: Set<string>, seen: Set<ESTree.Node>) {
      if (depth === 1) {
        const cacheKey = `${currentModuleEpoch()}\0${sKey}`;
        let bySettings = wrappersOfCache.get(node);
        let cached = bySettings?.get(cacheKey);
        if (!cached) {
          cached = new Set<string>();
          wrappersOfUncached(componentModule, node, 1, cached, new Set());
          if (!bySettings) {
            bySettings = new Map();
            wrappersOfCache.set(node, bySettings);
          }
          bySettings.set(cacheKey, cached);
        }
        for (const name of cached) out.add(name);
        return;
      }
      wrappersOfUncached(componentModule, node, depth, out, seen);
    }

    function wrappersOfUncached(componentModule: ParsedModule, node: ESTree.Node, depth: number, out: Set<string>, seen: Set<ESTree.Node>) {
      if (seen.has(node)) return;
      seen.add(node);
      const moduleImports = importedNames(componentModule.program);
      walk(node, (child) => {
        if (child.type !== "JSXElement") return;
        if (!wrapsChildren(child)) return;
        const { local, canonical } = elementName(child.openingElement.name, moduleImports);
        out.add(local).add(canonical);
        if (depth < MAX_COMPONENT_DEPTH && child.openingElement.name.type === "JSXIdentifier" && /^[A-Z]/.test(local)) {
          const found = findDeclaration(componentModule, local, settings);
          if (found) wrappersOfUncached(found.module, found.node, depth + 1, out, seen);
        }
      });
    }

    return {
      JSXElement(node: ESTree.JSXElement) {
        const required = requiredParents(node.openingElement.name);
        if (!required || required.length === 0) return;

        const ancestorElements: ESTree.JSXElement[] = [];
        const ancestorNames = new Set<string>();
        for (let cur: ESTree.Node | null | undefined = node.parent; cur; cur = cur.parent) {
          if (cur.type === "JSXElement") {
            ancestorElements.push(cur);
            const { local, canonical } = elementName(cur.openingElement.name, imports);
            ancestorNames.add(local).add(canonical);
          }
        }

        if (ancestorElements.length === 0 && isComponentRoot(node)) return;

        const { props, hasSpread } = propsSetOn(node.openingElement);

        const satisfied = (req: Parent): boolean => {
          if (Array.isArray(req)) {
            if (hasSpread && req.some(isProp)) return true;
            return req.some((alt) => ancestorNames.has(alt) || (isProp(alt) && props.has(alt)));
          }
          return ancestorNames.has(req);
        };

        let missing = required.filter((req) => !satisfied(req));
        if (missing.length === 0) return;

        if (ancestorElements.length > 0) {
          const seen = new Set<ESTree.Node>();
          for (const ancestor of ancestorElements) {
            const name = ancestor.openingElement.name;
            if (name.type !== "JSXIdentifier") continue;
            const local = name.name;
            if (local.charCodeAt(0) < 65 || local.charCodeAt(0) > 90) continue;
            const found = findDeclaration(current(), local, settings);
            if (found) wrappersOf(found.module, found.node, 1, ancestorNames, seen);
          }
          missing = required.filter((req) => !satisfied(req));
          if (missing.length === 0) return;
        }

        context.report({
          messageId: "missing",
          node: node.openingElement,
          data: {
            name: elementName(node.openingElement.name, imports).local,
            missing: missing.map(describe).join(", "),
          },
        });
      },
    };
  },
});
