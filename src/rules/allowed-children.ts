import { defineRule, type ESTree } from "@oxlint/plugins";
import { commentAbove } from "../utils/annotations.ts";
import { currentModule, resolveSettings } from "../utils/classes.ts";
import { commentTagValues, componentTagValues, foundTagValues } from "../utils/components.ts";
import { findDeclaration, findExport, type Found, type ParsedModule, type ResolveSettings, resolveImport } from "../utils/modules.ts";

interface Options {
  /** Container to the direct children it accepts, for example `{ "TabsList": ["TabsTrigger"] }`. */
  children?: Record<string, string[]>;
}

const TAG = "@systomic-children";

type AnyNode = ESTree.Node & Record<string, unknown>;

const isComponent = (name: string): boolean => /^[A-Z]/.test(name);

/** `A|B` entries are the same as listing `A` and `B`. */
const splitValues = (values: readonly string[]): string[] =>
  values.flatMap((value) => value.split("|").map((part) => part.trim())).filter(Boolean);

/** `Tabs.Trigger` matches `TabsTrigger`, as in `require-parts` and `require-parent`. */
const tagMatches = (actual: string, expected: string): boolean =>
  actual === expected || actual.replaceAll(".", "") === expected.replaceAll(".", "");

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

interface Imports {
  /** Local name to imported name (`import { TabsTrigger as Trigger }`). */
  named: Map<string, string>;
  /** Namespace imports to their source (`import * as UI from "./ui"`). */
  namespaces: Map<string, string>;
}

const importsCache = new WeakMap<ESTree.Program, Imports>();

function importsOf(program: ESTree.Program): Imports {
  let imports = importsCache.get(program);
  if (imports) return imports;
  imports = { named: new Map(), namespaces: new Map() };
  for (const statement of program.body) {
    if (statement.type !== "ImportDeclaration") continue;
    for (const specifier of statement.specifiers) {
      if (specifier.type === "ImportNamespaceSpecifier") {
        imports.namespaces.set(specifier.local.name, statement.source.value);
      } else if (specifier.type === "ImportSpecifier") {
        const imported = specifier.imported.type === "Identifier" ? specifier.imported.name : String(specifier.imported.value);
        imports.named.set(specifier.local.name, imported);
      }
    }
  }
  importsCache.set(program, imports);
  return imports;
}

function jsxName(name: ESTree.JSXElementName | ESTree.JSXMemberExpressionObject): string {
  switch (name.type) {
    case "JSXIdentifier":
      return name.name;
    case "JSXNamespacedName":
      return `${name.namespace.name}:${name.name.name}`;
    case "JSXMemberExpression":
      return `${jsxName(name.object)}.${name.property.name}`;
    default:
      return "this";
  }
}

/**
 * Names a tag may be matched by: as written, through its imported name (`Trigger` from
 * `import { TabsTrigger as Trigger }`) and without its namespace (`UI.TabsTrigger` from `import * as UI`).
 */
function tagNames(tag: string, imports: Imports): string[] {
  const names = [tag];
  const dot = tag.indexOf(".");
  const root = dot === -1 ? tag : tag.slice(0, dot);
  const rest = dot === -1 ? null : tag.slice(dot + 1);
  if (imports.namespaces.has(root)) {
    if (rest) names.push(rest);
  } else {
    const imported = imports.named.get(root);
    if (imported && imported !== "default") names.push(rest ? `${imported}.${rest}` : imported);
  }
  return names;
}

const isFragment = (names: readonly string[]): boolean => names.some((name) => name === "Fragment" || name.endsWith(".Fragment"));

/** A component declared inside a function or block, with the block it is visible in. */
interface NestedDecl {
  scopeStart: number;
  scopeEnd: number;
  /** `null` when the declaration has no `@systomic-children`: it still shadows outer ones. */
  values: string[] | null;
}

const nestedCache = new WeakMap<ParsedModule, Map<string, NestedDecl[]>>();

/**
 * Components declared inside functions and blocks (top-level ones are resolved through the module index),
 * scoped lexically so two functions can each declare their own `MenuList` with a different (or no) contract.
 */
function nestedDeclarations(module: ParsedModule): Map<string, NestedDecl[]> {
  let found = nestedCache.get(module);
  if (found) return found;
  const result = new Map<string, NestedDecl[]>();
  found = result;
  nestedCache.set(module, result);
  const scopes: [number, number][] = [];
  const record = (name: string, offset: number) => {
    const scope = scopes.at(-1);
    if (!scope || !isComponent(name)) return;
    const comment = commentAbove(module.text, module.comments, offset);
    const values = comment === null ? null : commentTagValues(comment, TAG);
    let list = result.get(name);
    if (!list) {
      list = [];
      result.set(name, list);
    }
    list.push({ scopeStart: scope[0], scopeEnd: scope[1], values: values ? splitValues(values) : null });
  };
  const visit = (node: ESTree.Node) => {
    if (node.type === "FunctionDeclaration" && node.id) {
      record(node.id.name, node.start);
    } else if (node.type === "VariableDeclaration") {
      for (const declarator of node.declarations) {
        if (declarator.id.type === "Identifier") record(declarator.id.name, node.start);
      }
    }
    const isScope = node.type === "BlockStatement";
    if (isScope) scopes.push([node.start, node.end]);
    const fields = node as AnyNode;
    for (const key in fields) {
      if (key === "parent" || key === "loc" || key === "range") continue;
      const value = fields[key];
      if (!value || typeof value !== "object") continue;
      if (Array.isArray(value)) {
        for (const child of value) {
          if (child && typeof child === "object" && typeof (child as AnyNode).type === "string") visit(child as ESTree.Node);
        }
      } else if (typeof (value as AnyNode).type === "string") {
        visit(value as ESTree.Node);
      }
    }
    if (isScope) scopes.pop();
  };
  visit(module.program as unknown as ESTree.Node);
  return result;
}

/** The innermost nested declaration of a name visible at `offset`. */
function innermost(decls: readonly NestedDecl[] | undefined, offset: number): NestedDecl | null {
  let best: NestedDecl | null = null;
  for (const decl of decls ?? []) {
    if (decl.scopeStart <= offset && offset < decl.scopeEnd && (!best || decl.scopeStart > best.scopeStart)) best = decl;
  }
  return best;
}

/**
 * Direct child elements of a container, looking through fragments, conditions, arrays and
 * `.map()` / `.flatMap()` callbacks. Anything else (`{children}`, `{renderItems()}`, variables) can't be known.
 */
function collectChildren(children: readonly ESTree.Node[], out: ESTree.JSXElement[]) {
  for (const child of children) {
    switch (child.type) {
      case "JSXElement":
        out.push(child);
        break;
      case "JSXFragment":
        collectChildren(child.children as ESTree.Node[], out);
        break;
      case "JSXExpressionContainer":
        if (child.expression.type !== "JSXEmptyExpression") collectExpression(child.expression as ESTree.Node, out);
        break;
      default:
        break;
    }
  }
}

function collectExpression(node: ESTree.Node, out: ESTree.JSXElement[]) {
  const expression = unwrap(node);
  switch (expression.type) {
    case "JSXElement":
      out.push(expression);
      return;
    case "JSXFragment":
      collectChildren(expression.children as ESTree.Node[], out);
      return;
    case "ConditionalExpression":
      collectExpression(expression.consequent as ESTree.Node, out);
      collectExpression(expression.alternate as ESTree.Node, out);
      return;
    case "LogicalExpression":
      // `a && <X />` renders `a` only when it is falsy, never as an element.
      if (expression.operator !== "&&") collectExpression(expression.left as ESTree.Node, out);
      collectExpression(expression.right as ESTree.Node, out);
      return;
    case "ArrayExpression":
      for (const element of expression.elements) {
        if (element && element.type !== "SpreadElement") collectExpression(element as ESTree.Node, out);
      }
      return;
    case "ChainExpression":
      if (expression.expression.type === "CallExpression") collectMapCall(expression.expression, out);
      return;
    case "CallExpression":
      collectMapCall(expression, out);
      return;
    default:
      return;
  }
}

function collectMapCall(call: ESTree.CallExpression, out: ESTree.JSXElement[]) {
  const callee = unwrap(call.callee as ESTree.Node);
  if (callee.type !== "MemberExpression" || callee.computed || callee.property.type !== "Identifier") return;
  if (callee.property.name !== "map" && callee.property.name !== "flatMap") return;
  const callback = call.arguments[0];
  if (!callback || callback.type === "SpreadElement") return;
  const fn = unwrap(callback as ESTree.Node);
  if (fn.type === "ArrowFunctionExpression") {
    if (fn.body.type === "BlockStatement") collectStatements(fn.body.body as ESTree.Node[], out);
    else collectExpression(fn.body as ESTree.Node, out);
  } else if (fn.type === "FunctionExpression" && fn.body) {
    collectStatements(fn.body.body as ESTree.Node[], out);
  }
}

function collectStatements(statements: readonly ESTree.Node[], out: ESTree.JSXElement[]) {
  for (const statement of statements) collectStatement(statement, out);
}

/** Only returned values are rendered; expression statements are discarded. */
function collectStatement(statement: ESTree.Node, out: ESTree.JSXElement[]) {
  switch (statement.type) {
    case "ReturnStatement":
      if (statement.argument) collectExpression(statement.argument as ESTree.Node, out);
      return;
    case "BlockStatement":
      collectStatements(statement.body as ESTree.Node[], out);
      return;
    case "IfStatement":
      collectStatement(statement.consequent as ESTree.Node, out);
      if (statement.alternate) collectStatement(statement.alternate as ESTree.Node, out);
      return;
    case "SwitchStatement":
      for (const switchCase of statement.cases) collectStatements(switchCase.consequent as ESTree.Node[], out);
      return;
    case "TryStatement":
      collectStatements(statement.block.body as ESTree.Node[], out);
      if (statement.handler) collectStatements(statement.handler.body.body as ESTree.Node[], out);
      if (statement.finalizer) collectStatements(statement.finalizer.body as ESTree.Node[], out);
      return;
    case "LabeledStatement":
      collectStatement(statement.body as ESTree.Node, out);
      return;
    default:
      return;
  }
}

export default defineRule({
  meta: {
    type: "problem",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/next/docs/rules/allowed-children.md",
      description: "Compound containers (TabsList, ButtonGroup, BreadcrumbList, …) only accept the direct children they declare.",
    },
    messages: {
      notAllowed: "`<{{ child }}>` is not allowed directly inside `<{{ name }}>`. Allowed children: {{ allowed }}.",
    },
    schema: [
      {
        type: "object",
        properties: {
          children: {
            type: "object",
            additionalProperties: { type: "array", items: { type: "string" } },
          },
        },
        additionalProperties: false,
      },
    ],
  },
  create(context) {
    const options = (context.options[0] ?? {}) as Options;
    const configured = options.children ?? {};
    const settings: ResolveSettings = resolveSettings(context);
    const program = context.sourceCode.ast as unknown as ESTree.Program;
    const imports = importsOf(program);
    let module: ParsedModule | null = null;
    const current = () => (module ??= currentModule(context));
    const cache = new Map<string, string[] | null>();

    function fromAnnotation(tag: string): string[] | null {
      const dot = tag.indexOf(".");
      if (dot === -1) {
        const values = componentTagValues(current(), tag, TAG, settings)?.values;
        return values ? splitValues(values) : null;
      }
      // `<UI.TabsList>` with `import * as UI`: look up `TabsList` in the imported module.
      const found = resolve(tag);
      const values = found ? foundTagValues(found, TAG)?.values : null;
      return values ? splitValues(values) : null;
    }

    function resolve(tag: string): Found | null {
      if (!isComponent(tag)) return null;
      const dot = tag.indexOf(".");
      if (dot === -1) return findDeclaration(current(), tag, settings);
      const source = imports.namespaces.get(tag.slice(0, dot));
      const member = tag.slice(dot + 1);
      if (!source || member.includes(".")) return null;
      const target = resolveImport(current().file, source, settings);
      return target ? findExport(target, member, settings) : null;
    }

    /** Name of the declaration a child resolves to (`export { TabsTrigger as Segment }` is still `TabsTrigger`). */
    function declaredName(tag: string): string | null {
      const node = resolve(tag)?.node as AnyNode | undefined;
      const id = node?.id as { type?: string; name?: string } | null | undefined;
      return id?.type === "Identifier" && id.name ? id.name : null;
    }

    function allowedFor(tag: string, offset: number): string[] | null {
      // A component declared in an enclosing function or block shadows top-level and imported ones.
      const local = tag.includes(".") || !isComponent(tag) ? null : innermost(nestedDeclarations(current()).get(tag), offset);
      const key = `${tag}\0${local ? local.scopeStart : -1}`;
      if (cache.has(key)) return cache.get(key)!;
      // The config wins over annotations.
      const configuredFor = tagNames(tag, imports).find((name) => Object.hasOwn(configured, name));
      let allowed = configuredFor !== undefined ? splitValues(configured[configuredFor]!) : null;
      if (!allowed && local) allowed = local.values;
      else if (!allowed && isComponent(tag)) allowed = fromAnnotation(tag);
      if (allowed && allowed.length === 0) allowed = null;
      cache.set(key, allowed);
      return allowed;
    }

    return {
      JSXElement(node: ESTree.JSXElement) {
        if (node.children.length === 0) return;
        const name = jsxName(node.openingElement.name);
        const allowed = allowedFor(name, node.start);
        if (!allowed) return;

        const direct: ESTree.JSXElement[] = [];
        collectChildren(node.children as ESTree.Node[], direct);
        const describe = allowed.map((value) => `\`<${value}>\``).join(", ");

        for (let i = 0; i < direct.length; i++) {
          const child = direct[i]!;
          const childName = jsxName(child.openingElement.name);
          const names = tagNames(childName, imports);
          // `<Fragment>` / `<React.Fragment>` are transparent.
          if (isFragment(names)) {
            const inner: ESTree.JSXElement[] = [];
            collectChildren(child.children as ESTree.Node[], inner);
            direct.splice(i + 1, 0, ...inner);
            continue;
          }
          const matches = (candidates: readonly string[]) => allowed.some((value) => candidates.some((candidate) => tagMatches(candidate, value)));
          if (matches(names)) continue;
          const declared = declaredName(childName);
          if (declared && matches([declared])) continue;
          context.report({
            messageId: "notAllowed",
            node: child.openingElement,
            data: { child: childName, name, allowed: describe },
          });
        }
      },
    };
  },
});
