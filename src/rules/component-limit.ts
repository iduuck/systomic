import { defineRule, type ESTree } from "@oxlint/plugins";
import { currentModule, resolveSettings } from "../utils/classes.ts";
import { componentTagLines } from "../utils/components.ts";
import { resolveImport, type ParsedModule, type ResolveSettings } from "../utils/modules.ts";

type PropPrimitive = string | number | boolean;
type PropConstraint = PropPrimitive | PropPrimitive[];

interface LimitConfig {
  /** Most times the component may be rendered in one render scope. */
  max: number;
  /** Only elements with these static prop values count (`{ variant: "primary" }`). */
  when?: Record<string, PropConstraint>;
}

interface Options {
  /** Component name (`"PageHeader"`, `"Dialog.Footer"`) to its limit(s), for example `{ "Button": { "max": 1, "when": { "variant": "primary" } } }`. */
  limits?: Record<string, number | LimitConfig | LimitConfig[]>;
}

const TAG = "@systomic-max";

const PRIMITIVE_SCHEMA = { type: ["string", "number", "boolean"] };
const LIMIT_SCHEMA = {
  type: "object",
  properties: {
    max: { type: "integer", minimum: 0 },
    when: { type: "object", additionalProperties: { anyOf: [PRIMITIVE_SCHEMA, { type: "array", items: PRIMITIVE_SCHEMA }] } },
  },
  required: ["max"],
  additionalProperties: false,
};

interface Limit {
  max: number;
  /** Prop to allowed static values (stringified); empty for an unconditional limit. */
  when: Map<string, Set<string>>;
  /** The condition as written for messages: `variant=primary`. */
  label: string;
}

type AnyNode = ESTree.Node & Record<string, unknown>;
type FunctionNode = ESTree.Function | ESTree.ArrowFunctionExpression;

/** Matched elements per limit, along one render path. */
type Counts = Map<number, ESTree.Node[]>;

/** Counts of a statement: paths that continue after it, paths that return, paths that `break`/`continue`. */
interface Flow {
  fall: Counts | null;
  exits: Counts | null;
  breaks: Counts | null;
}

const EMPTY: Counts = new Map();

/** Elements rendered together: lists are joined. */
function sum(a: Counts, b: Counts): Counts {
  if (a.size === 0) return b;
  if (b.size === 0) return a;
  const out = new Map(a);
  for (const [key, nodes] of b) out.set(key, [...(out.get(key) ?? []), ...nodes]);
  return out;
}

/** Mutually exclusive branches: per limit, the branch that renders the most. */
function max(a: Counts | null, b: Counts | null): Counts | null {
  if (!a) return b;
  if (!b) return a;
  if (a.size === 0) return b;
  if (b.size === 0) return a;
  const out = new Map(a);
  for (const [key, nodes] of b) if (nodes.length > (out.get(key)?.length ?? 0)) out.set(key, nodes);
  return out;
}

const isFunction = (node: ESTree.Node): node is FunctionNode =>
  node.type === "FunctionDeclaration" || node.type === "FunctionExpression" || node.type === "ArrowFunctionExpression";

const isComponentName = (name: string | undefined): boolean => !!name && name.charCodeAt(0) >= 65 && name.charCodeAt(0) <= 90;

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

const parentOf = (node: ESTree.Node): ESTree.Node | null => ((node as AnyNode).parent as ESTree.Node | undefined) ?? null;

const WRAPPERS = new Set(["memo", "forwardRef"]);

/** `memo(…)`, `forwardRef(…)`, `React.memo(…)`: calls that wrap a component definition. */
function isWrapperCall(node: ESTree.Node): node is ESTree.CallExpression {
  if (node.type !== "CallExpression") return false;
  const callee = unwrap(node.callee as ESTree.Node);
  if (callee.type === "Identifier") return WRAPPERS.has(callee.name);
  return callee.type === "MemberExpression" && !callee.computed && callee.property.type === "Identifier" && WRAPPERS.has(callee.property.name);
}

const isTransparent = (node: ESTree.Node): boolean =>
  node.type === "ParenthesizedExpression" ||
  node.type === "TSAsExpression" ||
  node.type === "TSSatisfiesExpression" ||
  node.type === "TSTypeAssertion" ||
  node.type === "TSNonNullExpression";

interface FunctionInfo {
  /** The binding the function is declared under (`const Footer = memo(() =>)`), or its own name. */
  name: string | undefined;
  /** Passed to `memo` / `forwardRef`, so it defines a component even without a name. */
  wrapped: boolean;
  /** Bound to a component-like name, through wrapper calls only. */
  componentBinding: boolean;
}

/**
 * How a function is declared: `function Footer`, `const Footer = () =>`, `const Footer = memo(() =>)`,
 * `const Inner = forwardRef(function render() {})`, `render() {}`. Only `memo` / `forwardRef` calls are
 * followed to the binding, so `const headers = items.map(() => …)` stays a callback of its component.
 */
function functionInfo(fn: FunctionNode): FunctionInfo {
  const own = fn.type !== "ArrowFunctionExpression" && fn.id ? fn.id.name : undefined;
  let wrapped = false;
  let current: ESTree.Node = fn;
  let parent = parentOf(current);
  while (parent) {
    if (isTransparent(parent)) {
      current = parent;
      parent = parentOf(current);
      continue;
    }
    if (isWrapperCall(parent) && parent.arguments[0] === current) {
      wrapped = true;
      current = parent;
      parent = parentOf(current);
      continue;
    }
    break;
  }
  let binding: string | undefined;
  if (parent?.type === "VariableDeclarator" && parent.id.type === "Identifier" && parent.init === current) binding = parent.id.name;
  else if (
    parent &&
    (parent.type === "MethodDefinition" || parent.type === "Property" || parent.type === "PropertyDefinition") &&
    parent.key.type === "Identifier" &&
    parent.value === current
  ) {
    binding = parent.key.name;
  }
  return { name: binding ?? own, wrapped, componentBinding: isComponentName(binding) || isComponentName(own) };
}

function enclosingFunction(node: ESTree.Node): FunctionNode | null {
  for (let parent = parentOf(node); parent; parent = parentOf(parent)) if (isFunction(parent)) return parent;
  return null;
}

/**
 * Each component, and each function not nested in another one, is its own render scope. Nested components
 * (`const Inner = forwardRef(function render() {})` inside `Page`) are their own scope, not part of `Page`.
 */
function isScopeRoot(fn: FunctionNode): boolean {
  if (!enclosingFunction(fn)) return true;
  const info = functionInfo(fn);
  return info.wrapped || info.componentBinding;
}

const functionName = (fn: FunctionNode): string | undefined => functionInfo(fn).name;

/** Visit the direct child nodes of `node`. */
function eachChild(node: ESTree.Node, visit: (child: ESTree.Node) => void) {
  const record = node as AnyNode;
  for (const key in record) {
    if (key === "parent" || key === "loc" || key === "range") continue;
    const value = record[key];
    if (!value || typeof value !== "object") continue;
    if (Array.isArray(value)) {
      for (const child of value) if (child && typeof child === "object" && typeof (child as AnyNode).type === "string") visit(child as ESTree.Node);
    } else if (typeof (value as AnyNode).type === "string") {
      visit(value as ESTree.Node);
    }
  }
}

/** Visit every node below `node`. */
function walk(node: ESTree.Node, visit: (child: ESTree.Node) => void) {
  eachChild(node, (child) => {
    visit(child);
    walk(child, visit);
  });
}

/** `variant=primary`, `when:variant=primary|accent`, `primary=true`: a missing `=value` means `true`. */
function parseConditions(text: string): Map<string, Set<string>> | null {
  const when = new Map<string, Set<string>>();
  for (const token of text.split(/[\s,]+/).filter(Boolean)) {
    const match = /^([\w:-]+?)(?:=(.+))?$/.exec(token);
    if (!match) return null;
    when.set(match[1] as string, new Set((match[2] ?? "true").split("|")));
  }
  return when;
}

const conditionLabel = (when: Map<string, Set<string>>): string =>
  [...when].map(([prop, values]) => `${prop}=${[...values].join("|")}`).join(" ");

/** `1`, `1 when variant=primary`, `1 when:variant=primary`. */
function parseTagLine(line: string): Limit | null {
  const match = /^(\d+)(?:\s+when(?::|\s+)(.+))?$/.exec(line.trim());
  if (!match) return null;
  const when = match[2] ? parseConditions(match[2]) : new Map<string, Set<string>>();
  if (!when) return null;
  return { max: Number(match[1]), when, label: conditionLabel(when) };
}

function fromConfig(entry: number | LimitConfig | LimitConfig[]): Limit[] {
  const list = typeof entry === "number" ? [{ max: entry }] : Array.isArray(entry) ? entry : [entry];
  return list.map((item) => {
    const when = new Map<string, Set<string>>();
    for (const [prop, value] of Object.entries(item.when ?? {})) {
      when.set(prop, new Set((Array.isArray(value) ? value : [value]).map(String)));
    }
    return { max: item.max, when, label: conditionLabel(when) };
  });
}

interface ImportBinding {
  source: string;
  /** Imported name, `default`, or `*` for a namespace import. */
  imported: string;
}

interface ElementName {
  /** As written: `Notice`, `UI.Banner`. */
  local: string;
  /** With the root mapped to its imported name: `Banner`, `Banner` (for `UI.Banner`). Used for `limits` and messages. */
  canonical: string;
  /** Identity of the component: aliases of one import share it, so they share one counter. */
  key: string;
}

function importBindings(program: ESTree.Program): Map<string, ImportBinding> {
  const bindings = new Map<string, ImportBinding>();
  for (const statement of program.body) {
    if (statement.type !== "ImportDeclaration") continue;
    const source = statement.source.value;
    for (const specifier of statement.specifiers) {
      if (specifier.type === "ImportSpecifier") {
        const imported = specifier.imported.type === "Identifier" ? specifier.imported.name : String(specifier.imported.value);
        bindings.set(specifier.local.name, { source, imported });
      } else if (specifier.type === "ImportDefaultSpecifier") {
        bindings.set(specifier.local.name, { source, imported: "default" });
      } else {
        bindings.set(specifier.local.name, { source, imported: "*" });
      }
    }
  }
  return bindings;
}

function memberPath(name: ESTree.JSXElementName): string[] {
  switch (name.type) {
    case "JSXIdentifier":
      return [name.name];
    case "JSXNamespacedName":
      return [`${name.namespace.name}:${name.name.name}`];
    case "JSXMemberExpression":
      return [...memberPath(name.object as ESTree.JSXElementName), name.property.name];
  }
}

const UNKNOWN = Symbol("unknown");

/** Static value of a JSX attribute as a string, `"true"` for shorthand, `UNKNOWN` for anything dynamic. */
function staticValue(attribute: ESTree.JSXAttribute): string | typeof UNKNOWN {
  const value = attribute.value;
  if (!value) return "true";
  if (value.type === "Literal") return String(value.value);
  if (value.type !== "JSXExpressionContainer") return UNKNOWN;
  const expression = unwrap(value.expression as ESTree.Node);
  if (expression.type === "Literal" && !("regex" in expression) && ["string", "number", "boolean"].includes(typeof expression.value)) {
    return String(expression.value);
  }
  if (expression.type === "TemplateLiteral" && expression.expressions.length === 0) return expression.quasis[0]?.value.cooked ?? UNKNOWN;
  return UNKNOWN;
}

/** Whether every `when` prop is set to an allowed static value. Dynamic values and spreads that may override never match. */
function matchesWhen(element: ESTree.JSXOpeningElement, when: Map<string, Set<string>>): boolean {
  for (const [prop, values] of when) {
    let value: string | typeof UNKNOWN | null = null;
    for (const attribute of element.attributes) {
      // A spread may set or override the prop; an explicit attribute after it wins again.
      if (attribute.type === "JSXSpreadAttribute") {
        value = UNKNOWN;
        continue;
      }
      if (attribute.name.type === "JSXIdentifier" && attribute.name.name === prop) value = staticValue(attribute);
    }
    if (value === null || value === UNKNOWN || !values.has(value)) return false;
  }
  return true;
}

export default defineRule({
  meta: {
    type: "suggestion",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/component-limit.md",
      description: "Components rendered more often in one view than the design system allows (one primary button, one page header).",
    },
    messages: {
      tooMany:
        "`<{{ name }}>`{{ condition }} is rendered {{ count }} times in {{ scope }}, but the design system allows at most {{ max }}. Keep {{ keep }} and use a different component or variant for the rest.",
    },
    schema: [
      {
        type: "object",
        properties: {
          limits: {
            type: "object",
            additionalProperties: {
              anyOf: [{ type: "integer", minimum: 0 }, LIMIT_SCHEMA, { type: "array", items: LIMIT_SCHEMA }],
            },
          },
        },
        additionalProperties: false,
      },
    ],
  },
  create(context) {
    const options = (context.options[0] ?? {}) as Options;
    const configured = new Map(Object.entries(options.limits ?? {}).map(([name, entry]) => [name, fromConfig(entry)]));
    const settings: ResolveSettings = resolveSettings(context);
    const program = context.sourceCode.ast as unknown as ESTree.Program;
    let imports: Map<string, ImportBinding> | null = null;
    let module: ParsedModule | null = null;
    const current = () => (module ??= currentModule(context));

    /** Every limit across components, indexed for `Counts`. */
    const limits: { name: string; limit: Limit }[] = [];
    /** Limits per component identity, shared by every local alias of it. */
    const limitsByKey = new Map<string, number[]>();
    const keyByLocal = new Map<string, ElementName>();
    /** Matching elements to the limits they count towards. */
    const matched = new Map<ESTree.Node, number[]>();

    function nameOf(name: ESTree.JSXElementName): ElementName {
      const path = memberPath(name);
      const local = path.join(".");
      const cached = keyByLocal.get(local);
      if (cached) return cached;
      const [root, ...rest] = path as [string, ...string[]];
      const binding = (imports ??= importBindings(program)).get(root);
      let result: ElementName;
      if (!binding) {
        result = { local, canonical: local, key: `local\0${local}` };
      } else {
        // Key by the resolved file when possible, so `./ui` and `@/ui` aliases of one module agree.
        const target = resolveImport(context.filename, binding.source, settings) ?? binding.source;
        const members = binding.imported === "*" ? rest : [binding.imported, ...rest];
        const named = binding.imported === "default" || members.length === 0 ? [root, ...rest] : members;
        result = { local, canonical: named.join("."), key: `import\0${target}\0${members.join(".")}` };
      }
      keyByLocal.set(local, result);
      return result;
    }

    function limitsOf(name: ESTree.JSXElementName): number[] {
      const element = nameOf(name);
      const cached = limitsByKey.get(element.key);
      if (cached) return cached;
      const { local, canonical } = element;
      let found = configured.get(canonical) ?? configured.get(local) ?? null;
      if (!found && name.type === "JSXIdentifier" && isComponentName(local)) {
        const tag = componentTagLines(current(), local, TAG, settings);
        if (tag) found = tag.lines.map(parseTagLine).filter((limit): limit is Limit => limit !== null);
      }
      const indexes = (found ?? []).map((limit) => limits.push({ name: canonical, limit }) - 1);
      limitsByKey.set(element.key, indexes);
      return indexes;
    }

    /** Counts of an expression (or any node outside statement position). */
    function expression(node: ESTree.Node | null | undefined): Counts {
      if (!node) return EMPTY;
      switch (node.type) {
        case "JSXElement": {
          let counts: Counts = EMPTY;
          const own = matched.get(node);
          if (own) counts = new Map(own.map((index) => [index, [node]]));
          for (const attribute of node.openingElement.attributes) counts = sum(counts, expression(attribute as ESTree.Node));
          for (const child of node.children) counts = sum(counts, expression(child as ESTree.Node));
          return counts;
        }
        case "ConditionalExpression":
          return sum(expression(node.test as ESTree.Node), max(expression(node.consequent as ESTree.Node), expression(node.alternate as ESTree.Node))!);
        case "LogicalExpression":
          // `a || <B />` and `a ?? <B />` render one side; `a && <B />` renders both.
          return node.operator === "&&"
            ? sum(expression(node.left as ESTree.Node), expression(node.right as ESTree.Node))
            : max(expression(node.left as ESTree.Node), expression(node.right as ESTree.Node))!;
        case "FunctionDeclaration":
        case "FunctionExpression":
        case "ArrowFunctionExpression":
          return isScopeRoot(node) ? EMPTY : functionBody(node);
        case "ClassDeclaration":
        case "ClassExpression":
          return EMPTY;
        default: {
          let counts: Counts = EMPTY;
          eachChild(node, (child) => {
            counts = sum(counts, expression(child));
          });
          return counts;
        }
      }
    }

    /** What a function renders: the most along any of its paths. */
    function functionBody(fn: FunctionNode): Counts {
      if (fn.body?.type !== "BlockStatement") return expression(fn.body as ESTree.Node | null);
      const flow = statements(fn.body.body as ESTree.Node[]);
      return max(max(flow.fall, flow.exits), flow.breaks) ?? EMPTY;
    }

    /** A statement list: earlier statements add to every later path, `return` ends a path. */
    function statements(list: readonly ESTree.Node[]): Flow {
      let fall: Counts | null = EMPTY;
      let exits: Counts | null = null;
      let breaks: Counts | null = null;
      for (const node of list) {
        if (!fall) break;
        const flow = statement(node);
        if (flow.exits) exits = max(exits, sum(fall, flow.exits));
        if (flow.breaks) breaks = max(breaks, sum(fall, flow.breaks));
        fall = flow.fall ? sum(fall, flow.fall) : null;
      }
      return { fall, exits, breaks };
    }

    function statement(node: ESTree.Node): Flow {
      switch (node.type) {
        case "BlockStatement":
        case "StaticBlock":
          return statements(node.body as ESTree.Node[]);
        case "ReturnStatement":
          return { fall: null, exits: expression(node.argument as ESTree.Node | null), breaks: null };
        case "ThrowStatement":
          return { fall: null, exits: null, breaks: null };
        case "BreakStatement":
        case "ContinueStatement":
          return { fall: null, exits: null, breaks: EMPTY };
        case "LabeledStatement":
          return statement(node.body as ESTree.Node);
        case "IfStatement": {
          const test = expression(node.test as ESTree.Node);
          const consequent = statement(node.consequent as ESTree.Node);
          const alternate: Flow = node.alternate ? statement(node.alternate as ESTree.Node) : { fall: EMPTY, exits: null, breaks: null };
          const withTest = (counts: Counts | null) => (counts ? sum(test, counts) : null);
          return {
            fall: withTest(max(consequent.fall, alternate.fall)),
            exits: withTest(max(consequent.exits, alternate.exits)),
            breaks: withTest(max(consequent.breaks, alternate.breaks)),
          };
        }
        case "SwitchStatement": {
          const discriminant = expression(node.discriminant as ESTree.Node);
          let fall: Counts | null = node.cases.some((c) => c.test === null) ? null : EMPTY;
          let exits: Counts | null = null;
          for (const switchCase of node.cases) {
            if (switchCase.consequent.length === 0) continue;
            const flow = statements(switchCase.consequent as ESTree.Node[]);
            // `break` leaves the switch; a case without one (rare in render code) is treated the same.
            fall = max(fall, max(flow.fall, flow.breaks));
            exits = max(exits, flow.exits);
          }
          const withTest = (counts: Counts | null) => (counts ? sum(discriminant, counts) : null);
          return { fall: withTest(fall), exits: withTest(exits), breaks: null };
        }
        case "ForStatement":
        case "ForInStatement":
        case "ForOfStatement":
        case "WhileStatement":
        case "DoWhileStatement": {
          // The body may run any number of times: count it once, as a path that may or may not be taken.
          let head: Counts = EMPTY;
          eachChild(node, (child) => {
            if (child !== node.body) head = sum(head, expression(child));
          });
          const body = statement(node.body as ESTree.Node);
          return { fall: sum(head, max(EMPTY, max(body.fall, body.breaks))!), exits: body.exits ? sum(head, body.exits) : null, breaks: null };
        }
        case "TryStatement": {
          const block = statements(node.block.body as ESTree.Node[]);
          const handler: Flow = node.handler ? statements(node.handler.body.body as ESTree.Node[]) : { fall: null, exits: null, breaks: null };
          const tried: Flow = {
            fall: max(block.fall, handler.fall),
            exits: max(block.exits, handler.exits),
            breaks: max(block.breaks, handler.breaks),
          };
          if (!node.finalizer) return tried;
          // `finally` runs after every path; its own branches stay exclusive, like any other statement list.
          const finalizer = statements(node.finalizer.body as ESTree.Node[]);
          // A path that throws out of `try` / `catch` still runs `finally`.
          const any = max(max(max(tried.fall, tried.exits), tried.breaks), EMPTY)!;
          const after = (counts: Counts | null) => (counts && finalizer.fall ? sum(counts, finalizer.fall) : null);
          const own = (counts: Counts | null) => (counts ? sum(any, counts) : null);
          return {
            fall: after(tried.fall),
            exits: max(after(tried.exits), own(finalizer.exits)),
            breaks: max(after(tried.breaks), own(finalizer.breaks)),
          };
        }
        default:
          return { fall: expression(node), exits: null, breaks: null };
      }
    }

    const scopeName = (fn: FunctionNode | null): string => {
      if (!fn) return "this file";
      const name = functionName(fn);
      return name ? `\`${name}\`` : "this function";
    };

    function report(counts: Counts, fn: FunctionNode | null) {
      for (const [index, nodes] of counts) {
        const { name, limit } = limits[index]!;
        if (nodes.length <= limit.max) continue;
        const extra = nodes[limit.max] as ESTree.JSXElement;
        context.report({
          messageId: "tooMany",
          node: extra.openingElement,
          data: {
            name,
            condition: limit.label ? ` with \`${limit.label}\`` : "",
            count: String(nodes.length),
            scope: scopeName(fn),
            max: String(limit.max),
            keep: limit.max === 0 ? "none" : limit.max === 1 ? "one" : `${limit.max}`,
          },
        });
      }
    }

    return {
      JSXElement(node: ESTree.JSXElement) {
        const indexes = limitsOf(node.openingElement.name);
        const own = indexes.filter((index) => {
          const { when } = limits[index]!.limit;
          return when.size === 0 || matchesWhen(node.openingElement, when);
        });
        if (own.length > 0) matched.set(node, own);
      },
      "Program:exit"() {
        if (matched.size === 0) return;
        report(statements(program.body as ESTree.Node[]).fall ?? EMPTY, null);
        walk(program as unknown as ESTree.Node, (child) => {
          if (isFunction(child) && isScopeRoot(child)) report(functionBody(child), child);
        });
      },
    };
  },
});
