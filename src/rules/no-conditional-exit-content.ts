import { defineRule, type ESTree, type Node } from "@oxlint/plugins";
import { helpersIn, isFunction, jsxName, overlayResolver, pathOf, unwrap, walk } from "../utils/overlays.ts";

interface Options {
  /** Regex for overlay component names, as in `no-conditional-overlay`. */
  overlayPattern?: string;
  /** Extra overlay component names, added to `settings.systomic.overlays`. */
  overlays?: string[];
  /** Other components whose content animates out (`Expandable`, `Collapsible.Content` from another package). */
  components?: string[];
  /** Components whose content isn't checked, also when they are overlays. */
  ignoreComponents?: string[];
}

/** Disclosure parts that animate their content out (`Collapsible.Content`, `AccordionPanel`, Headless UI's `DisclosurePanel`). */
const DISCLOSURE = /^(Collapsible|Accordion|Disclosure|NavigationMenu)\.?(Content|Panel)$/;
/** Props that open the container. */
const OPEN_PROP = /^(open|isOpen|show|expanded|isExpanded)$/;
/** Props called when the container starts closing (not after its exit animation, like `onOpenChangeComplete`). */
const CLOSE_HANDLER = /^(onOpenChange|onClose|onDismiss|onCancel|onExpandedChange|onEscapeKeyDown|onInteractOutside|onPointerDownOutside)$/;
/** Hooks that derive a value right away; other hooks may keep the last one (`usePrevious`, `useDeferredValue`). */
const DERIVING_HOOK = /^(useMemo)$/;
/** How many `const` steps to follow from a condition to the state it reads (`item` to `items`, `selectedId`). */
const MAX_DERIVATION_DEPTH = 3;

/** A call and the synchronous step it runs in. */
interface TimedCall {
  call: ESTree.CallExpression;
  moment: string;
}

/** A conditional in JSX that hides content inside a container that animates out. */
interface Finding {
  messageId: "derivedOpen" | "resetOnClose";
  container: string;
  name: string;
}

/** `props.target.name` for a chain of plain property reads from an identifier, otherwise `null`. */
function memberPath(node: ESTree.Node | null | undefined): string | null {
  const expression = unwrap(node);
  if (!expression) return null;
  if (expression.type === "Identifier") return expression.name;
  if (expression.type === "ChainExpression") return memberPath(expression.expression as ESTree.Node);
  if (expression.type !== "MemberExpression" || expression.computed || expression.property.type !== "Identifier") return null;
  const object = memberPath(expression.object);
  return object === null ? null : `${object}.${expression.property.name}`;
}

/**
 * What an expression reads, as member paths (`selected`, `props.target`, `page.blocks.length`), so that
 * `page.id` and `page.blocks` count as different values. Called functions aren't reads: `Boolean(x)` reads `x`,
 * `items.find(…)` reads `items`.
 */
function references(node: ESTree.Node | null | undefined, out = new Set<string>()): Set<string> {
  const expression = unwrap(node);
  if (!expression) return out;
  switch (expression.type) {
    case "Identifier":
      if (expression.name !== "undefined") out.add(expression.name);
      return out;
    case "MemberExpression": {
      const path = memberPath(expression);
      if (path !== null) out.add(path);
      else {
        references(expression.object, out);
        if (expression.computed) references(expression.property as ESTree.Node, out);
      }
      return out;
    }
    case "CallExpression": {
      const callee = unwrap(expression.callee as ESTree.Node);
      if (callee?.type === "MemberExpression" && !callee.computed) references(callee.object, out);
      else if (callee && callee.type !== "Identifier") references(callee, out);
      for (const argument of expression.arguments) references(argument as ESTree.Node, out);
      return out;
    }
    case "ChainExpression":
      return references(expression.expression as ESTree.Node, out);
    default:
      walk(expression, (child) => {
        if (child.type === "Identifier") {
          if (child.name !== "undefined") out.add(child.name);
          return false;
        }
        if (child.type === "MemberExpression" || child.type === "CallExpression" || child.type === "ChainExpression") {
          references(child, out);
          return false;
        }
        if (child.type === "Property" && !child.computed) {
          references(child.value as ESTree.Node, out);
          return false;
        }
      });
      return out;
  }
}

const rootOf = (path: string): string => path.split(".")[0] as string;

/** Whether two reads are about the same value: equal, or one inside the other (`selected` and `selected.name`). */
function related(a: string, b: string): boolean {
  return a === b || a.startsWith(`${b}.`) || b.startsWith(`${a}.`);
}

/** Overlay and disclosure parts: when the nearest container of a conditional has one inside, the conditional sits in the root, outside what animates out. */
const PART_NAME = /(Content|Popup|Panel|Portal|Positioner|Backdrop|Overlay)$/;

function hasPart(element: ESTree.JSXElement): boolean {
  let found = false;
  walk(element, (child) => {
    if (found) return false;
    if (child.type !== "JSXElement" || child === element) return;
    if (PART_NAME.test(jsxName(child.openingElement.name))) found = true;
  });
  return found;
}

/** `null`, `undefined`, `false`, `""`, `0`, or nothing: the value a state is cleared with. */
function isCleared(argument: ESTree.Node | undefined): boolean {
  const value = unwrap(argument);
  if (!value) return true;
  if (value.type === "Identifier") return value.name === "undefined";
  return value.type === "Literal" && !value.value;
}

/** Name of a hook or function a call calls (`useMemo`, `React.useMemo` to `useMemo`). */
function calleeName(call: ESTree.CallExpression): string {
  const path = pathOf(unwrap(call.callee as ESTree.Node) as ESTree.Node);
  return path?.[path.length - 1] ?? "";
}

function attributesOf(element: ESTree.JSXElement): ESTree.JSXAttribute[] {
  return element.openingElement.attributes.filter(
    (attribute): attribute is ESTree.JSXAttribute => attribute.type === "JSXAttribute" && attribute.name.type === "JSXIdentifier",
  );
}

function attributeName(attribute: ESTree.JSXAttribute): string {
  return (attribute.name as ESTree.JSXIdentifier).name;
}

function attributeExpression(attribute: ESTree.JSXAttribute): ESTree.Node | null {
  return attribute.value?.type === "JSXExpressionContainer" && attribute.value.expression.type !== "JSXEmptyExpression"
    ? (attribute.value.expression as ESTree.Node)
    : null;
}

/** Calls that wrap a component's function (`memo(function Items() {…})`, `React.forwardRef(…)`). */
const COMPONENT_WRAPPER = /^(memo|forwardRef|observer)$/;

/** A callback inside a component (`items.map(…)`, a render prop), not the component itself. */
function isCallback(fn: ESTree.Node): boolean {
  const parent = fn.parent as ESTree.Node | undefined;
  if (parent?.type === "CallExpression") return !COMPONENT_WRAPPER.test(calleeName(parent));
  return parent?.type === "JSXExpressionContainer";
}

/** The single element a branch renders at its top, also inside a fragment. */
function topElement(node: ESTree.Node | null | undefined): ESTree.JSXElement | null {
  const branch = unwrap(node);
  if (branch?.type === "JSXElement") return branch;
  if (branch?.type !== "JSXFragment") return null;
  const elements = branch.children.filter((child) => child.type === "JSXElement");
  return elements.length === 1 ? (elements[0] as ESTree.JSXElement) : null;
}

/** Whether a conditional is rendered: in the children of an element (not in an attribute), or returned by a callback there (`rows.map(…)`). */
function inChildren(node: ESTree.Node): boolean {
  const parent = node.parent as ESTree.Node | undefined;
  if (parent?.type === "ParenthesizedExpression") return inChildren(parent);
  if (parent?.type === "ArrowFunctionExpression" && parent.body === node) return isCallback(parent);
  if (parent?.type === "ReturnStatement") {
    let fn = parent.parent as ESTree.Node | undefined;
    while (fn && !isFunction(fn)) fn = fn.parent as ESTree.Node | undefined;
    return fn !== undefined && isCallback(fn);
  }
  const container = parent?.type === "JSXExpressionContainer" ? (parent.parent as ESTree.Node | undefined) : null;
  return container?.type === "JSXElement" || container?.type === "JSXFragment";
}

export default defineRule({
  meta: {
    type: "problem",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/no-conditional-exit-content.md",
      description:
        "Content inside dialogs, popovers and collapsibles isn't rendered by a condition that turns false as they close, so it doesn't disappear before their exit animation ends.",
    },
    messages: {
      derivedOpen:
        "`<{{ container }}>` closes when `{{ name }}` changes, and this content is rendered only while `{{ name }}` is set, so it disappears before the exit animation ends. Keep the last value while it closes and clear it once it has closed (`onOpenChangeComplete`, `onAnimationEnd`).",
      resetOnClose:
        "`{{ name }}` is cleared when `<{{ container }}>` closes, and this content is rendered only while it is set, so it disappears before the exit animation ends. Clear it once it has closed (`onOpenChangeComplete`, `onAnimationEnd`) instead.",
    },
    schema: [
      {
        type: "object",
        properties: {
          overlayPattern: { type: "string" },
          overlays: { type: "array", items: { type: "string" } },
          components: { type: "array", items: { type: "string" } },
          ignoreComponents: { type: "array", items: { type: "string" } },
        },
        additionalProperties: false,
      },
    ],
  },
  create(context) {
    if (!context.sourceCode.text.includes("<")) return {};
    const options = (context.options[0] ?? {}) as Options;
    const resolver = overlayResolver(context, options);
    const components = new Set(options.components ?? []);
    const ignored = new Set([...(options.ignoreComponents ?? []), ...resolver.ignored]);
    const findings = new WeakMap<ESTree.Node, Finding | null>();
    const kindCache = new Map<string, Kind>();
    const derivationsCache = new WeakMap<ESTree.Node, Map<string, ESTree.Node>>();
    const stateCache = new WeakMap<ESTree.Node, Map<string, string>>();
    const helpersCache = new WeakMap<ESTree.Node, Map<string, ESTree.Node>>();
    const awaitsCache = new WeakMap<ESTree.Node, number[]>();

    type Kind = "container" | "ignored" | null;

    /** Whether an element animates its content out: overlays, disclosure parts, and configured components. */
    function kindOf(element: ESTree.JSXElement): Kind {
      const path = pathOf(element.openingElement.name);
      if (!path) return null;
      const name = path.join(".");
      if (kindCache.has(name)) return kindCache.get(name)!;
      let result: Kind;
      if (ignored.has(name)) result = "ignored";
      else if (components.has(name) || DISCLOSURE.test(name)) result = "container";
      else {
        const canonical = resolver.canonicalName(resolver.current(), path);
        if (canonical !== null && ignored.has(canonical)) result = "ignored";
        else if (canonical !== null && DISCLOSURE.test(canonical)) result = "container";
        else result = resolver.isOverlay(resolver.current(), path, 0) ? "container" : null;
      }
      kindCache.set(name, result);
      return result;
    }

    /** What a conditional is about: the condition and the branches it renders or hides. */
    function partsOf(node: ESTree.Node): { test: ESTree.Node; branches: ESTree.Node[] } | null {
      if (node.type === "LogicalExpression" && node.operator === "&&") return { test: node.left as ESTree.Node, branches: [node.right] };
      if (node.type === "ConditionalExpression") return { test: node.test, branches: [node.consequent, node.alternate] };
      return null;
    }

    function analyze(node: ESTree.Node): Finding | null {
      if (!findings.has(node)) findings.set(node, resolve(node));
      return findings.get(node) ?? null;
    }

    function resolve(node: ESTree.Node): Finding | null {
      const parts = partsOf(node);
      if (!parts || !inChildren(node)) return null;
      // A conditional overlay is `no-conditional-overlay`'s finding.
      if (parts.branches.some((branch) => {
        const element = topElement(branch);
        return element !== null && resolver.isOverlayElement(element);
      })) return null;

      // Walk up to the nearest container, through callbacks (`items.map(…)`) but not out of the component.
      let container: ESTree.JSXElement | null = null;
      let component: ESTree.Node | null = null;
      const opens: ESTree.JSXAttribute[] = [];
      const handlers: ESTree.JSXAttribute[] = [];
      let skip: ESTree.Node | null = null;
      for (let current = node.parent as ESTree.Node | undefined; current; current = current.parent as ESTree.Node | undefined) {
        if (isFunction(current)) {
          if (isCallback(current)) continue;
          component = current;
          break;
        }
        // In an attribute of an element: that element doesn't wrap the conditional.
        if (current.type === "JSXOpeningElement") {
          skip = current.parent as ESTree.Node;
          continue;
        }
        if (current.type !== "JSXElement" || current === skip) continue;
        if (!container) {
          const kind = kindOf(current);
          if (kind === "ignored") return null;
          if (kind === "container") container = current;
          if (!container) continue;
        }
        // Open state and close handlers: on the container, or on the nearest element above it that has them (the root).
        // An uncontrolled root (`<Dialog.Root onOpenChange={…}>`) has only the handler.
        if (opens.length === 0 && handlers.length === 0) {
          const attributes = attributesOf(current);
          opens.push(...attributes.filter((attribute) => OPEN_PROP.test(attributeName(attribute))));
          handlers.push(...attributes.filter((attribute) => CLOSE_HANDLER.test(attributeName(attribute))));
        }
      }
      if (!container) return null;
      if (opens.length === 0 && handlers.length === 0) return null;
      const containerName = jsxName(container.openingElement.name);
      // In the root next to the popup (`{controlled ? null : <Dialog.Trigger />}`): it doesn't animate out.
      if (!PART_NAME.test(containerName) && hasPart(container)) return null;

      const derivations = component ? derivationsIn(component) : new Map<string, ESTree.Node>();
      const tested = expand(references(parts.test), derivations);

      // Signal 1: `open` is computed from what the condition reads (`open={selected !== null}`).
      for (const attribute of opens) {
        const opened = expand(references(attributeExpression(attribute)), derivations);
        for (const read of tested) {
          const shared = [...opened].find((other) => related(read, other));
          if (shared !== undefined) return { messageId: "derivedOpen", container: containerName, name: shared.length < read.length ? shared : read };
        }
      }

      // Signal 2: what closes it also clears what the condition reads (`setOpen(false); setSelected(null)`).
      if (!component) return null;
      const state = stateIn(component);
      const resetters = new Map<string, string>();
      for (const name of tested) {
        const setter = state.get(rootOf(name));
        if (setter) resetters.set(setter, rootOf(name));
      }
      if (resetters.size === 0) return null;
      const openSetters = new Set<string>();
      for (const attribute of opens) {
        for (const name of expand(references(attributeExpression(attribute)), derivations)) {
          const setter = state.get(rootOf(name));
          if (setter) openSetters.add(setter);
        }
      }
      let helpers = helpersCache.get(component);
      if (!helpers) {
        helpers = helpersIn(component);
        helpersCache.set(component, helpers);
      }
      const handlerFns = new Set<ESTree.Node>();
      for (const attribute of handlers) {
        const value = unwrap(attributeExpression(attribute));
        if (!value) continue;
        if (isFunction(value)) handlerFns.add(value);
        else if (value.type === "Identifier" && helpers.has(value.name)) handlerFns.add(helpers.get(value.name) as ESTree.Node);
      }
      let reset: string | null = null;
      walk(component, (child) => {
        if (reset) return false;
        if (!isFunction(child)) return;
        const calls = callsIn(child, helpers, child);
        // When it closes: the whole handler, or each `setOpen(false)`.
        const closing = new Set<string>(handlerFns.has(child) ? [momentOf(child, child)] : []);
        for (const { call, moment } of calls) {
          if (openSetters.has(calleeName(call)) && isCleared(call.arguments[0] as ESTree.Node | undefined)) closing.add(moment);
        }
        if (closing.size === 0) return;
        // Cleared in the same synchronous step: `setDeleteError(null)` before an `await` that closes it later isn't.
        const clearing = calls.find(
          ({ call, moment }) => closing.has(moment) && resetters.has(calleeName(call)) && isCleared(call.arguments[0] as ESTree.Node | undefined),
        );
        if (clearing) reset = resetters.get(calleeName(clearing.call)) as string;
      });
      return reset ? { messageId: "resetOnClose", container: containerName, name: reset } : null;
    }

    /** `const` values of a component computed right away (`const item = items.find(…)`, `useMemo`), by name. */
    function derivationsIn(fn: ESTree.Node): Map<string, ESTree.Node> {
      let out = derivationsCache.get(fn);
      if (out) return out;
      out = new Map<string, ESTree.Node>();
      const body = (fn as ESTree.Function).body as ESTree.Node | null;
      if (body?.type === "BlockStatement") {
        walk(body, (child) => {
          if (isFunction(child) || child.type === "ReturnStatement" || child.type === "JSXElement" || child.type === "JSXFragment" || child.type === "ExpressionStatement") return false;
          if (child.type !== "VariableDeclarator" || child.id.type !== "Identifier") return;
          const init = unwrap(child.init as ESTree.Node | null);
          if (!init || isFunction(init)) return;
          // `useState`, `usePrevious`, `useDeferredValue` … hold their own value.
          if (init.type === "CallExpression" && /^use[A-Z]/.test(calleeName(init)) && !DERIVING_HOOK.test(calleeName(init))) return;
          out!.set(child.id.name, init);
        });
      }
      derivationsCache.set(fn, out);
      return out;
    }

    /** Names plus the names the `const` values among them are computed from. */
    function expand(names: Set<string>, derivations: Map<string, ESTree.Node>): Set<string> {
      const out = new Set(names);
      let frontier = [...names];
      for (let depth = 0; depth < MAX_DERIVATION_DEPTH && frontier.length > 0; depth++) {
        const next: string[] = [];
        for (const name of frontier) {
          const init = derivations.get(rootOf(name));
          if (!init) continue;
          // `const enrollment = status.data?.enrollment`: `enrollment.required` reads `status.data.enrollment.required`.
          const alias = memberPath(init);
          const reads = alias === null ? references(init) : new Set([alias + name.slice(rootOf(name).length)]);
          // `useMemo(() => …, [deps])` reads what its callback and deps read.
          for (const read of reads) {
            if (!out.has(read)) {
              out.add(read);
              next.push(read);
            }
          }
        }
        frontier = next;
      }
      return out;
    }

    /** `useState` values of a component, each to its setter (`selected` to `setSelected`). */
    function stateIn(fn: ESTree.Node): Map<string, string> {
      let out = stateCache.get(fn);
      if (out) return out;
      out = new Map<string, string>();
      const body = (fn as ESTree.Function).body as ESTree.Node | null;
      if (body?.type === "BlockStatement") {
        walk(body, (child) => {
          if (isFunction(child) || child.type === "ReturnStatement" || child.type === "JSXElement" || child.type === "JSXFragment" || child.type === "ExpressionStatement") return false;
          if (child.type !== "VariableDeclarator" || child.id.type !== "ArrayPattern") return;
          const init = unwrap(child.init as ESTree.Node | null);
          if (init?.type !== "CallExpression" || !/^use(State|Reducer)$/.test(calleeName(init))) return;
          const [value, setter] = child.id.elements;
          if (value?.type === "Identifier" && setter?.type === "Identifier") out!.set(value.name, setter.name);
        });
      }
      stateCache.set(fn, out);
      return out;
    }

    /**
     * Calls a function makes, also in nested callbacks and through local helpers it calls by name, each with the
     * synchronous step it runs in: its innermost function and how many `await`s come before it there.
     * A helper's calls run in the step of the call to it, up to its first `await`.
     */
    function callsIn(fn: ESTree.Node, helpers: Map<string, ESTree.Node>, top: ESTree.Node, seen = new Set<ESTree.Node>(), at?: string): TimedCall[] {
      if (seen.has(fn)) return [];
      seen.add(fn);
      const out: TimedCall[] = [];
      const body = (fn as ESTree.Function).body as ESTree.Node | null;
      if (!body) return out;
      const visit = (call: ESTree.Node) => {
        if (call.type !== "CallExpression") return;
        // In a helper: its synchronous start runs in the step of the call to it, what follows an `await` later.
        const own = momentOf(call, top);
        const moment = at === undefined ? own : own === `${top.start}:0` ? at : `${at}>${own}`;
        out.push({ call, moment });
        const helper = call.callee.type === "Identifier" ? helpers.get(call.callee.name) : undefined;
        if (helper) out.push(...callsIn(helper, helpers, helper, seen, moment));
      };
      visit(body);
      walk(body, visit);
      return out;
    }

    /** `<function start>:<awaits before>` of a node inside `top` (or of `top` itself). */
    function momentOf(node: ESTree.Node, top: ESTree.Node): string {
      let fn: ESTree.Node | undefined = node;
      while (fn && fn !== top && !(isFunction(fn) && fn !== node)) fn = fn.parent as ESTree.Node | undefined;
      const scope = fn ?? top;
      if (scope === node) return `${scope.start}:0`;
      let ends = awaitsCache.get(scope);
      if (!ends) {
        ends = [];
        walk(scope, (child) => {
          if (isFunction(child)) return false;
          if (child.type === "AwaitExpression") ends!.push(child.end);
        });
        awaitsCache.set(scope, ends);
      }
      let awaits = 0;
      for (let i = 0; i < ends.length; i++) {
        if (ends[i]! <= node.start) awaits++;
      }
      return `${scope.start}:${awaits}`;
    }

    function check(node: ESTree.Node) {
      const finding = analyze(node);
      if (!finding) return;
      // Report the outermost conditional about the same thing only (`{selected && (selected.done ? … : …)}`).
      for (let current = node.parent as ESTree.Node | undefined; current; current = current.parent as ESTree.Node | undefined) {
        if (isFunction(current) && !isCallback(current)) break;
        if (partsOf(current) && analyze(current)) return;
      }
      context.report({ messageId: finding.messageId, node: node as Node, data: { container: finding.container, name: finding.name } });
    }

    return {
      LogicalExpression: check,
      ConditionalExpression: check,
    };
  },
});
