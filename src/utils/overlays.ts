import type { Context, ESTree } from "@oxlint/plugins";
import { currentModule, resolveSettings } from "./classes.ts";
import { componentHasTag } from "./components.ts";
import { jsxName } from "./jsx.ts";
import { currentModuleEpoch, findDeclaration, type ParsedModule, type ResolveSettings, settingsKey } from "./modules.ts";

/**
 * Which elements are overlays (dialogs, sheets, popovers, menus …), decided by where they come from:
 * overlay libraries, app components that return one, home-made `role="dialog"` elements, the
 * `@systomic-overlay` annotation, and configured names. Shared by `no-conditional-overlay` and
 * `no-conditional-exit-content`.
 */

/** `settings.systomic` entries read by every overlay rule. */
export interface OverlaySettings {
  /** Names that always count as overlays. */
  overlays?: string[];
  /** Names that never count as overlays, wherever they come from. */
  ignoreOverlays?: string[];
}

export interface OverlayOptions {
  /** Regex for overlay component names. Matches count wherever the component comes from. */
  overlayPattern?: string;
  /** Extra overlay component names, added to `settings.systomic.overlays`. */
  overlays?: string[];
}

/**
 * For components whose source can't be seen (undeclared, or from a package that isn't an overlay library):
 * library roots and parts (`Dialog`, `Dialog.Root`, `Dialog.Content`, `AlertDialogContent`, `Popover.Popup` …)
 * and app components named like overlays (`ConfirmDialog`, `EditUserSheet`).
 */
export const DEFAULT_OVERLAY_PATTERN =
  "^(Dialog|AlertDialog|Sheet|Drawer|Modal|Popover|DropdownMenu|ContextMenu|Menubar|Tooltip|HoverCard|PreviewCard|Select|Combobox|CommandDialog)(\\.?(Root|Portal|Content|Popup|Positioner|Backdrop|Overlay))?$|[a-z0-9](Dialog|Modal|Sheet|Drawer|Popover)$";
const DEFAULT_OVERLAY_REGEX = new RegExp(DEFAULT_OVERLAY_PATTERN);
/** Packages whose overlay roots and parts are recognized by origin. */
export const OVERLAY_PACKAGE = /^(radix-ui$|@radix-ui\/|@base-ui\/|@base-ui-components\/|vaul$|@headlessui\/|@ark-ui\/|@ariakit\/|react-aria-components$)/;
/** Overlay kinds of those packages. */
const KINDS = "Dialog|AlertDialog|Sheet|Drawer|Modal|Popover|DropdownMenu|ContextMenu|Menubar|Menu|Tooltip|HoverCard|PreviewCard|Select|Combobox|Listbox";
/** Overlay parts, opened by their root. */
const PARTS = "Portal|Content|Popup|Positioner|Backdrop|Overlay";
/** Overlay roots and parts of those packages (`Dialog.Root`, `Menu.Popup`, `AlertDialogContent`, Headless UI's `PopoverPanel`). */
const LIBRARY_OVERLAY = new RegExp(`^(${KINDS})(\\.?(Root|${PARTS}|Panel))?$`);
const LIBRARY_ROOT = new RegExp(`^(${KINDS})`);
/** `Dialog.Root`, `DialogContent` to the kind is what's before it. */
const ROOT_OR_PART = new RegExp(`\\.?(Root|${PARTS}|Panel)$`);
export const PART = new RegExp(`\\.?(${PARTS})$`);
/** Triggers of overlays and disclosures that usually sit inside a dialog rather than open it. */
const INNER_TRIGGER = /^(Select|Combobox|Listbox|Tooltip|HoverCard|PreviewCard|Popover|DropdownMenu|ContextMenu|Menubar|Menu|NavigationMenu|Accordion|Tabs|Collapsible)\.?Trigger$/;
/** How deep to follow app components into their definitions (`<PumpsDialog>` to `<Dialog>` to `<DialogPrimitive.Root>`). */
export const MAX_COMPONENT_DEPTH = 4;

export const TAG = "@systomic-overlay";

export { jsxName };

export function unwrap(node: ESTree.Node | null | undefined): ESTree.Node | null {
  let current = node ?? null;
  while (current && (current.type === "ParenthesizedExpression" || current.type === "TSAsExpression" || current.type === "TSNonNullExpression")) {
    current = current.expression;
  }
  return current;
}

const KNOWN_OPEN_PROPS = new Set(["open", "isOpen", "opened", "visible", "show"]);
const TOOLTIP_CONTENT_PROPS = new Set(["content", "label", "title", "text", "tip", "tooltip", "description", "message"]);
const TOOLTIP_PART = /\.?(Content|Popup|Panel|Portal|Positioner|Backdrop|Overlay|Arrow)$/;

function isTooltipRootName(name: string): boolean {
  return name === "Tooltip" || name === "Tooltip.Root" || name.endsWith("Tooltip") || name.endsWith("Tooltip.Root");
}

/**
 * Whether a `<Tooltip>` (or `<Tooltip.Root>`) acts as a self-triggered hover/focus wrapper around
 * its trigger child (e.g. `<Tooltip content="Copy"><Button /></Tooltip>` or `<Tooltip><Icon /></Tooltip>`).
 */
export function isSelfTriggeredTooltipElement(element: ESTree.JSXElement, canonical: string | null = null): boolean {
  const name = jsxName(element.openingElement.name);
  if (!isTooltipRootName(name) && !(canonical && isTooltipRootName(canonical))) return false;
  let hasContentProp = false;
  for (const attr of element.openingElement.attributes) {
    if (attr.type !== "JSXAttribute" || attr.name.type !== "JSXIdentifier") continue;
    if (KNOWN_OPEN_PROPS.has(attr.name.name) || attr.name.name === "defaultOpen") return false;
    if (TOOLTIP_CONTENT_PROPS.has(attr.name.name)) hasContentProp = true;
  }
  if (hasContentProp) return true;
  let hasNonPartChild = false;
  let hasPartChild = false;
  for (const child of element.children) {
    if (child.type === "JSXText") {
      if (child.value.trim()) hasNonPartChild = true;
    } else if (child.type === "JSXElement") {
      const childName = jsxName(child.openingElement.name);
      if (TOOLTIP_PART.test(childName)) hasPartChild = true;
      else hasNonPartChild = true;
    } else {
      hasNonPartChild = true;
    }
  }
  return hasNonPartChild && !hasPartChild;
}

export type OpenPropState =
  | { kind: "none" }
  | { kind: "always-true" }
  | { kind: "always-false" }
  | { kind: "dynamic"; paths: string[] };

const IGNORED_PATH_IDENTIFIERS = new Set(["undefined", "null", "true", "false", "Boolean"]);

function memberPathOf(node: ESTree.Node | null | undefined): string | null {
  const expr = unwrap(node);
  if (!expr) return null;
  if (expr.type === "Identifier") return expr.name;
  if (expr.type === "ThisExpression") return "this";
  if (expr.type === "MemberExpression" && !expr.computed && expr.property.type === "Identifier") {
    const base = memberPathOf(expr.object);
    return base ? `${base}.${expr.property.name}` : null;
  }
  if (expr.type === "ChainExpression") return memberPathOf(expr.expression);
  return null;
}

export function collectConditionPaths(node: ESTree.Node | null | undefined, out: string[] = []): string[] {
  const expr = unwrap(node);
  if (!expr) return out;
  const path = memberPathOf(expr);
  if (path !== null) {
    if (!IGNORED_PATH_IDENTIFIERS.has(path)) out.push(path);
    return out;
  }
  switch (expr.type) {
    case "UnaryExpression":
      collectConditionPaths(expr.argument, out);
      break;
    case "LogicalExpression":
    case "BinaryExpression":
      collectConditionPaths(expr.left as ESTree.Node, out);
      collectConditionPaths(expr.right, out);
      break;
    case "ConditionalExpression":
      collectConditionPaths(expr.test, out);
      collectConditionPaths(expr.consequent, out);
      collectConditionPaths(expr.alternate, out);
      break;
    case "MemberExpression":
      collectConditionPaths(expr.object, out);
      break;
    case "CallExpression":
      collectConditionPaths(expr.callee as ESTree.Node, out);
      for (const arg of expr.arguments) collectConditionPaths(arg as ESTree.Node, out);
      break;
    case "ChainExpression":
      collectConditionPaths(expr.expression, out);
      break;
    default:
      break;
  }
  return out;
}

export function openPropState(element: ESTree.JSXElement): OpenPropState {
  for (const attr of element.openingElement.attributes) {
    if (attr.type !== "JSXAttribute" || attr.name.type !== "JSXIdentifier") continue;
    if (!KNOWN_OPEN_PROPS.has(attr.name.name)) continue;
    if (!attr.value) return { kind: "always-true" };
    if (attr.value.type !== "JSXExpressionContainer") return { kind: "always-true" };
    const expr = unwrap(attr.value.expression as ESTree.Node);
    if (!expr) return { kind: "none" };
    if (expr.type === "Literal" && typeof expr.value === "boolean") {
      return expr.value ? { kind: "always-true" } : { kind: "always-false" };
    }
    const paths = collectConditionPaths(expr);
    return paths.length > 0 ? { kind: "dynamic", paths } : { kind: "always-true" };
  }
  return { kind: "none" };
}

export function pathsOverlap(condPaths: string[], openPaths: string[]): boolean {
  for (const c of condPaths) {
    for (const o of openPaths) {
      if (c === o) return true;
      if (!c.includes(".") && c !== "props" && c !== "this" && o.startsWith(`${c}.`)) return true;
      if (!o.includes(".") && o !== "props" && o !== "this" && c.startsWith(`${o}.`)) return true;
    }
  }
  return false;
}

export function hasAttribute(element: ESTree.JSXElement, name: string): boolean {
  return element.openingElement.attributes.some(
    (attribute) => attribute.type === "JSXAttribute" && attribute.name.type === "JSXIdentifier" && attribute.name.name === name,
  );
}

/** `Dialog.Content` to `["Dialog", "Content"]`; `null` for namespaced names. */
export function pathOf(node: ESTree.Node | ESTree.JSXElementName): string[] | null {
  switch (node.type) {
    case "JSXIdentifier":
    case "Identifier":
      return [node.name];
    case "JSXMemberExpression": {
      const object = pathOf(node.object as ESTree.JSXElementName);
      return object && [...object, node.property.name];
    }
    case "MemberExpression": {
      const object = pathOf(node.object);
      return object && !node.computed && node.property.type === "Identifier" ? [...object, node.property.name] : null;
    }
    default:
      return null;
  }
}

/** Visit every node below `node`; return `false` from `visit` to skip a subtree. */
export function walk(node: ESTree.Node, visit: (child: ESTree.Node) => boolean | void) {
  const record = node as unknown as Record<string, unknown>;
  for (const key in record) {
    if (key === "parent" || key === "loc" || key === "range") continue;
    const value = record[key];
    if (!value || typeof value !== "object") continue;
    if (Array.isArray(value)) {
      for (let i = 0; i < value.length; i++) {
        const child = value[i];
        if (child && typeof child === "object" && typeof (child as ESTree.Node).type === "string") {
          if (visit(child as ESTree.Node) !== false) walk(child as ESTree.Node, visit);
        }
      }
    } else if (typeof (value as ESTree.Node).type === "string") {
      if (visit(value as ESTree.Node) !== false) walk(value as ESTree.Node, visit);
    }
  }
}

const moduleImportsCache = new WeakMap<ParsedModule, Map<string, { source: string; imported: string }>>();
const sharedOverlayCache = new WeakMap<ParsedModule, Map<string, boolean>>();

/** The import of a local name: package, and the imported name (`*` for namespace imports). */
function importOf(module: ParsedModule, local: string): { source: string; imported: string } | null {
  let map = moduleImportsCache.get(module);
  if (!map) {
    map = new Map();
    for (const statement of module.program.body) {
      if (statement.type !== "ImportDeclaration") continue;
      for (const specifier of statement.specifiers) {
        if (map.has(specifier.local.name)) continue;
        const imported =
          specifier.type === "ImportNamespaceSpecifier"
            ? "*"
            : specifier.type === "ImportDefaultSpecifier"
              ? "default"
              : specifier.imported.type === "Identifier"
                ? specifier.imported.name
                : String(specifier.imported.value);
        map.set(specifier.local.name, { source: statement.source.value, imported });
      }
    }
    moduleImportsCache.set(module, map);
  }
  return map.get(local) ?? null;
}

/** `@radix-ui/react-alert-dialog` to `AlertDialog`, `@base-ui-components/react/popover` to `Popover`. */
function kindOfPackage(source: string): string {
  const last = (source.split("/").pop() ?? "").replace(/^react-?/, "");
  return last.replace(/(^|-)([a-z])/g, (_, _dash: string, letter: string) => letter.toUpperCase());
}

/** Whether an element imported from an overlay library is one of its overlay roots or parts. */
function isLibraryOverlay(source: string, imported: string, members: string[]): boolean {
  const name = libraryName(source, imported, members);
  if (name === null) return false;
  // React Aria's `Menu` is the list inside a `Popover`; React Aria's and Headless UI's `Select`, `Combobox`
  // and `Listbox` are form fields that bring their own button.
  if (source === "react-aria-components" && name.startsWith("Menu")) return false;
  if ((source === "react-aria-components" || source.startsWith("@headlessui/")) && /^(Select|Combobox|ComboBox|Listbox)\b/.test(name)) return false;
  // Radix Themes' `Tooltip` makes its children the trigger.
  if (source === "@radix-ui/themes" && name === "Tooltip") return false;
  // Ariakit's `Select` and `Combobox` are the button and the input; its popups are `…Popover`.
  if (source.startsWith("@ariakit/")) return /^(Dialog|Popover|Tooltip|Hovercard|\w+Popover)$/.test(name);
  return LIBRARY_OVERLAY.test(name);
}


/**
 * An element of an overlay library under its library name, whatever it's called locally:
 * `DialogPrimitive.Trigger` from `@radix-ui/react-dialog` to `Dialog.Trigger`, `{ Popup }` from `…/popover` to `Popover.Popup`.
 */
function libraryName(source: string, imported: string, members: string[]): string | null {
  const own = imported === "*" || imported === "default" ? members : [imported, ...members];
  if (own.length === 0) return null;
  const name = own.join(".");
  const kind = kindOfPackage(source);
  // `@ariakit/react`, `@headlessui/react`: no kind in the package name.
  return LIBRARY_ROOT.test(own[0] as string) || !kind ? name : `${kind}.${name}`;
}

/** `createPortal(…)` calls a component returns, also behind a condition (`open && createPortal(…)`). */
function portals(node: ESTree.Node | null | undefined): ESTree.CallExpression[] {
  const expression = unwrap(node);
  if (!expression) return [];
  if (expression.type === "LogicalExpression") return portals(expression.right);
  if (expression.type === "ConditionalExpression") return [...portals(expression.consequent), ...portals(expression.alternate)];
  if (expression.type !== "CallExpression") return [];
  const callee = pathOf(unwrap(expression.callee as ESTree.Node) as ESTree.Node);
  return callee?.[callee.length - 1] === "createPortal" ? [expression] : [];
}

/** A DOM element announced as a dialog (`role="dialog"`, `aria-modal`). */
function isHomeMadeOverlay(element: ESTree.JSXElement): boolean {
  return element.openingElement.attributes.some((attribute) => {
    if (attribute.type !== "JSXAttribute" || attribute.name.type !== "JSXIdentifier") return false;
    const value = attribute.value;
    if (attribute.name.name === "aria-modal") {
      const expression = value?.type === "JSXExpressionContainer" ? (value.expression as ESTree.Node) : value;
      return !expression || (expression.type === "Literal" && (expression.value === true || expression.value === "true"));
    }
    return attribute.name.name === "role" && value?.type === "Literal" && (value.value === "dialog" || value.value === "alertdialog");
  });
}

/** JSX elements around `target` inside `root`, innermost first. Works without `parent` pointers (modules parsed here have none). */
function ancestorsOf(root: ESTree.Node, target: ESTree.Node): ESTree.JSXElement[] {
  const stack: ESTree.JSXElement[] = [];
  const search = (node: ESTree.Node): boolean => {
    if (node === target) return true;
    const isElement = node.type === "JSXElement";
    if (isElement) stack.push(node);
    for (const key of Object.keys(node)) {
      if (key === "parent" || key === "loc" || key === "range") continue;
      const value = (node as unknown as Record<string, unknown>)[key];
      for (const child of Array.isArray(value) ? value : [value]) {
        if (child && typeof child === "object" && typeof (child as ESTree.Node).type === "string" && search(child as ESTree.Node)) return true;
      }
    }
    if (isElement) stack.pop();
    return false;
  };
  return search(root) ? stack.reverse() : [];
}

/** An alias target and the module it is written in. */
interface Alias {
  module: ParsedModule;
  path: string[];
}

/** The overlay elements an app component returns (one per return branch), with its module and function. */
interface Returned {
  module: ParsedModule;
  elements: ESTree.JSXElement[];
  fn: ESTree.Node;
}

/** What a component declaration is: an alias of another element, a function component, or not visible. */
type Definition = { kind: "alias"; path: string[] } | { kind: "function"; fn: ESTree.Node } | { kind: "unknown" };

/** Wrappers that keep the component they wrap (`memo(PumpsDialog)`); other calls (`withModal(Form)`, `lazy(…)`) aren't followed. */
const PASS_THROUGH = /^(memo|forwardRef|observer|styled)$/;

function definitionOf(node: ESTree.Node): Definition {
  const value = unwrap(node.type === "VariableDeclarator" ? (node.init as ESTree.Node | null) : node);
  if (!value) return { kind: "unknown" };
  switch (value.type) {
    case "Identifier":
    case "MemberExpression": {
      // `const Dialog = DialogPrimitive.Root`.
      const path = pathOf(value);
      return path ? { kind: "alias", path } : { kind: "unknown" };
    }
    case "FunctionDeclaration":
    case "FunctionExpression":
    case "ArrowFunctionExpression":
      return { kind: "function", fn: value };
    case "CallExpression": {
      // `memo(PumpsDialog)`, `forwardRef((props, ref) => …)`.
      const callee = pathOf(unwrap(value.callee as ESTree.Node) as ESTree.Node);
      const argument = unwrap(value.arguments[0] as ESTree.Node | undefined);
      if (!argument || !callee || !PASS_THROUGH.test(callee[callee.length - 1] as string)) return { kind: "unknown" };
      return definitionOf(argument);
    }
    default:
      return { kind: "unknown" };
  }
}

export function isFunction(node: ESTree.Node): boolean {
  return node.type === "FunctionDeclaration" || node.type === "FunctionExpression" || node.type === "ArrowFunctionExpression";
}

/** Expressions a function component returns (not those of nested callbacks). */
function returnedBy(fn: ESTree.Node): ESTree.Node[] {
  const body = (fn as ESTree.Function).body as ESTree.Node | null;
  if (!body) return [];
  if (body.type !== "BlockStatement") return [body];
  const out: ESTree.Node[] = [];
  walk(body, (child) => {
    if (isFunction(child)) return false;
    if (child.type === "ReturnStatement" && child.argument) out.push(child.argument as ESTree.Node);
  });
  return out;
}

/** Elements that only wrap what a component renders (`<Form {...form}><Sheet>…`, `<Ctx.Provider>`, `<Transition>`). */
export const WRAPPER = /(^|\.)(\w*Provider|Form|Suspense|ErrorBoundary|Transition|AnimatePresence|Fragment)$/;

/**
 * Elements at the top of what a component renders: the element, conditional branches, and what
 * fragments (also nested ones) and providers wrap. A fragment with several elements renders content next to the
 * overlay (`<><UsersTable /><EditDialog open={editing} /></>`): that's a page, not an overlay.
 */
function topElements(node: ESTree.Node | null | undefined): ESTree.JSXElement[] {
  const expression = unwrap(node);
  if (!expression) return [];
  switch (expression.type) {
    case "JSXElement":
      if (!WRAPPER.test(jsxName(expression.openingElement.name))) return [expression];
    // falls through: look at what the provider wraps
    case "JSXFragment": {
      const rendered = expression.children.flatMap((child): ESTree.Node[] => {
        // Nested fragments count as what they wrap (`<><><Dialog.Root /></></>`).
        if (child.type === "JSXElement" || child.type === "JSXFragment") return [child as ESTree.Node];
        if (child.type === "JSXExpressionContainer" && child.expression.type !== "JSXEmptyExpression") return [child.expression as ESTree.Node];
        return [];
      });
      return rendered.length === 1 ? topElements(rendered[0]) : [];
    }
    case "LogicalExpression":
      return topElements(expression.right);
    case "ConditionalExpression":
      return [...topElements(expression.consequent), ...topElements(expression.alternate)];
    default:
      return [];
  }
}


/** Hooks holding a component's own state; store hooks (`useCartDrawerState`) are opened from outside. */
const STATE_HOOK = /^use(State|Disclosure|Toggle|Boolean)$/;

/** Hook state of a function component that starts closed: each name to the names declared with it (`open` to `open`, `setOpen`). */
export function stateIn(fn: ESTree.Node): Map<string, Set<string>> {
  const state = new Map<string, Set<string>>();
  const body = (fn as ESTree.Function).body as ESTree.Node | null;
  if (body?.type !== "BlockStatement") return state;
  walk(body, (child) => {
    if (isFunction(child) || child.type === "ReturnStatement" || child.type === "JSXElement" || child.type === "JSXFragment" || child.type === "ExpressionStatement") return false;
    if (child.type !== "VariableDeclarator") return;
    const init = unwrap(child.init as ESTree.Node | null);
    const callee = init?.type === "CallExpression" ? pathOf(unwrap(init.callee as ESTree.Node) as ESTree.Node) : null;
    if (!callee || !STATE_HOOK.test(callee[callee.length - 1] as string)) return;
    // Only state that starts closed: `useState(true)` or `useState(!!user)` opens when the parent mounts it,
    // which is the conditional rendering this rule is about.
    const initial = unwrap((init as ESTree.CallExpression).arguments[0] as ESTree.Node | undefined);
    const closed = !initial || (initial.type === "Literal" && !initial.value) || (initial.type === "Identifier" && initial.name === "undefined");
    if (!closed) return;
    const group = new Set<string>();
    if (child.id.type === "Identifier") group.add(child.id.name);
    walk(child.id as ESTree.Node, (part) => {
      if (part.type === "Identifier") group.add(part.name);
    });
    for (const name of group) state.set(name, group);
  });
  return state;
}

/** Functions declared in a component (`function show() {}`, `const show = () => …`, `useCallback(() => …)`), by name. */
export function helpersIn(fn: ESTree.Node): Map<string, ESTree.Node> {
  const helpers = new Map<string, ESTree.Node>();
  const body = (fn as ESTree.Function).body as ESTree.Node | null;
  if (body?.type !== "BlockStatement") return helpers;
  walk(body, (child) => {
    if (child.type === "FunctionDeclaration") {
      if (child.id) helpers.set(child.id.name, child);
      return false;
    }
    if (isFunction(child) || child.type === "ReturnStatement" || child.type === "JSXElement" || child.type === "JSXFragment" || child.type === "ExpressionStatement") return false;
    if (child.type !== "VariableDeclarator" || child.id.type !== "Identifier") return;
    let init = unwrap(child.init as ESTree.Node | null);
    if (init?.type === "CallExpression") {
      const callee = pathOf(unwrap(init.callee as ESTree.Node) as ESTree.Node);
      init = callee?.[callee.length - 1] === "useCallback" ? unwrap(init.arguments[0] as ESTree.Node | undefined) : null;
    }
    if (init && isFunction(init)) helpers.set(child.id.name, init);
  });
  return helpers;
}

/**
 * Whether `open={…}` (React Aria: `isOpen`) is exactly the component's own closed-start state (`open`, `disclosure.isOpen`),
 * and no effect opens it on mount (`useEffect(() => setOpen(true), [])`).
 */
function ownsOpenState(fn: ESTree.Node, element: ESTree.JSXElement): boolean {
  // On the overlay, or on a wrapper around it (`<Transition show={open}>`).
  let attribute: ESTree.JSXAttribute | undefined;
  const wrappers = ancestorsOf(fn, element);
  for (const node of [element, ...wrappers]) {
    if (node !== element && !WRAPPER.test(jsxName(node.openingElement.name))) break;
    attribute = node.openingElement.attributes.find(
      (attr): attr is ESTree.JSXAttribute => attr.type === "JSXAttribute" && attr.name.type === "JSXIdentifier" && /^(open|isOpen|show)$/.test(attr.name.name),
    );
    if (attribute) break;
  }
  const value = attribute?.value?.type === "JSXExpressionContainer" ? unwrap(attribute.value.expression as ESTree.Node) : null;
  const path = value ? pathOf(value) : null;
  const group = path ? stateIn(fn).get(path[0] as string) : undefined;
  if (!group) return false;
  const helpers = helpersIn(fn);
  let openedOnMount = false;
  // Opened on mount by an effect, or from outside through `useImperativeHandle`.
  walk((fn as ESTree.Function).body as ESTree.Node, (child) => {
    if (openedOnMount) return false;
    if (child.type !== "CallExpression") return;
    const callee = pathOf(unwrap(child.callee as ESTree.Node) as ESTree.Node);
    const hook = callee?.[callee.length - 1] ?? "";
    if (hook === "useImperativeHandle") {
      walk(child, (inner) => {
        if (inner.type === "CallExpression" && opens(inner)) openedOnMount = true;
      });
      return false;
    }
    if (!/^use(Layout)?Effect$/.test(hook)) return;
    // Calls made by the effect itself (`useEffect(show, [])` too); listeners it registers (`keydown` shortcuts) open it later, on purpose.
    if (runs(child.arguments[0] as ESTree.Node | undefined, new Set())) openedOnMount = true;
    return false;
  });
  return !openedOnMount;

  /**
   * Whether an effect body opens the state, also a frame or a tick later (`requestAnimationFrame(() => setOpen(true))`)
   * or through a local helper (`const show = () => setOpen(true)`). `seen` guards against helpers calling each other.
   */
  function scan(body: ESTree.Node, seen: Set<string>): boolean {
    // An expression body is itself the call (`() => show()`), which `walk` doesn't visit.
    let found = calls(body, seen);
    walk(body, (inner) => {
      if (found || isFunction(inner)) return false;
      if (calls(inner, seen)) found = true;
    });
    return found;
  }

  /** Whether a call opens the state, directly, through a local helper, or through a timer callback. */
  function calls(node: ESTree.Node, seen: Set<string>): boolean {
    if (node.type !== "CallExpression") return false;
    if (opens(node) || runs(node.callee as ESTree.Node, seen)) return true;
    const timer = pathOf(unwrap(node.callee as ESTree.Node) as ESTree.Node);
    return (
      timer !== null &&
      /^(setTimeout|requestAnimationFrame|queueMicrotask|startTransition)$/.test(timer[timer.length - 1] as string) &&
      runs(node.arguments[0] as ESTree.Node | undefined, seen)
    );
  }

  /** Whether running a function (inline, or a local helper by name: `setTimeout(show)`) opens the state. */
  function runs(node: ESTree.Node | undefined, seen: Set<string>): boolean {
    const target = unwrap(node);
    if (!target) return false;
    if (isFunction(target)) return scan((target as ESTree.Function).body as ESTree.Node, seen);
    if (target.type !== "Identifier" || seen.has(target.name)) return false;
    const helper = helpers.get(target.name);
    if (!helper) return false;
    seen.add(target.name);
    return scan((helper as ESTree.Function).body as ESTree.Node, seen);
  }

  function opens(call: ESTree.Node): boolean {
    if (call.type !== "CallExpression") return false;
    const target = pathOf(unwrap(call.callee as ESTree.Node) as ESTree.Node);
    if (!target || !group?.has(target[0] as string)) return false;
    // Closing (`setOpen(false)`, `disclosure.onClose()`) is fine; anything else may open it.
    const argument = unwrap(call.arguments[0] as ESTree.Node | undefined);
    return !(/close|hide/i.test(target[target.length - 1] as string) || (argument?.type === "Literal" && !argument.value));
  }
}

/** `Dialog.Root`, `DialogContent` to `Dialog`. */
const kindOf = (path: string[]): string => path.join(".").replace(ROOT_OR_PART, "");

/** Trigger names of an overlay: `Dialog.Root` to `Dialog.Trigger`, `DialogTrigger`; Headless UI's `MenuButton`. */
function triggerNames(path: string[], names = new Set<string>()): Set<string> {
  const kind = kindOf(path);
  // Bare parts (`import { Root } from "@radix-ui/react-dialog"`) get their names from the library name.
  if (!kind) return names;
  names.add(`${kind}.Trigger`).add(`${kind}Trigger`);
  // Headless UI opens these with a button (`MenuButton`, `Popover.Button`).
  if (/^(Menu|Popover|Listbox|Combobox|Disclosure)$/.test(kind)) names.add(`${kind}.Button`).add(`${kind}Button`);
  // A combobox opens from its input.
  if (/Combobox$/.test(kind)) names.add(`${kind}.Input`).add(`${kind}Input`);
  return names;
}

/** Overlay lookups for one file, with caches. */
export interface OverlayResolver {
  /** The parsed module of the file being linted. */
  current: () => ParsedModule;
  settings: ResolveSettings;
  /** Configured `overlayPattern`, or `null`. */
  userPattern: RegExp | null;
  /** `overlayPattern`, or the built-in names for components whose source can't be seen. */
  fallbackPattern: RegExp;
  /** Names from `overlays` (option and setting). */
  extra: Set<string>;
  /** Names from `settings.systomic.ignoreOverlays`. */
  ignored: Set<string>;
  isOverlay: (from: ParsedModule, path: string[], depth: number) => boolean;
  /** Whether an element of the current file is an overlay. */
  isOverlayElement: (element: ESTree.JSXElement) => boolean;
  /** Whether an overlay brings its own trigger, so a condition around it gates a feature. */
  selfTriggered: (from: ParsedModule, element: ESTree.JSXElement, depth: number) => boolean;
  /** Library name of an element imported from an overlay library (`DialogPrimitive.Content` to `Dialog.Content`), or `null`. */
  canonicalName: (from: ParsedModule, path: string[]) => string | null;
}

export function overlayResolver(context: Context, options: OverlayOptions = {}): OverlayResolver {
  const settings: ResolveSettings = resolveSettings(context);
  const shared = settings as ResolveSettings & OverlaySettings;
  const userPattern = options.overlayPattern === undefined ? null : new RegExp(options.overlayPattern);
  const fallbackPattern = userPattern ?? DEFAULT_OVERLAY_REGEX;
  const extra = new Set([...(shared.overlays ?? []), ...(options.overlays ?? [])]);
  const ignored = new Set(shared.ignoreOverlays ?? []);
  const configKey = `${settingsKey(settings)}\0${options.overlayPattern ?? ""}\0${[...extra].sort().join(",")}\0${[...ignored].sort().join(",")}`;
  let module: ParsedModule | null = null;
  const current = () => (module ??= currentModule(context));
  const triggers = new Map<string, boolean>();
  const pending = new Set<string>();
  const aliases = new Map<string, Alias | null>();
  const returnedOverlays = new Map<string, Returned | null>();

  /** App components are followed into their source; `null` when it isn't visible. */
  function localDeclaration(from: ParsedModule, local: string) {
    const found = findDeclaration(from, local, settings);
    if (!found) return null;
    // Declarations in installed packages are type declarations or builds: decide those by name.
    return found.module === from || !found.module.file.split(/[\\/]/).includes("node_modules") ? found : null;
  }

  /**
   * Whether `path` (`["Dialog", "Root"]`) used in `from` is an overlay: by origin for library imports
   * and app components (followed into what they return), by name when the source can't be seen.
   */
  function isOverlay(from: ParsedModule, path: string[], depth: number): boolean {
    const name = path.join(".");
    if (ignored.has(name)) return false;
    // Also by the library's own name: `ignoreOverlays: ["Tooltip.Content"]` covers `<T.Content>` from `@radix-ui/react-tooltip`.
    const canonical = canonicalName(from, path);
    if (canonical !== null && ignored.has(canonical)) return false;
    if (extra.has(name) || userPattern?.test(name)) return true;
    const [root, ...members] = path as [string, ...string[]];
    if (!/^[A-Z]/.test(root) && members.length === 0) return false;
    const key = `${currentModuleEpoch()}\0${configKey}\0${name}\0${depth}`;
    let modCache = sharedOverlayCache.get(from);
    const cached = modCache?.get(key);
    if (cached !== undefined) return cached;
    const pendingKey = `${from.file}\0${name}\0${depth}`;
    // A component that renders itself (directly or through others) isn't an overlay through that path.
    if (pending.has(pendingKey)) return false;
    pending.add(pendingKey);
    const result = resolveOverlay(from, path, depth);
    pending.delete(pendingKey);
    if (pending.size === 0 || result) {
      if (!modCache) {
        modCache = new Map();
        sharedOverlayCache.set(from, modCache);
      }
      modCache.set(key, result);
    }
    return result;
  }

  function resolveOverlay(from: ParsedModule, path: string[], depth: number): boolean {
    const [root, ...members] = path as [string, ...string[]];
    const imported = importOf(from, root);
    // A configured `overlayPattern` replaces the built-in library names (it was tested above).
    if (imported && OVERLAY_PACKAGE.test(imported.source)) {
      if (!userPattern) return isLibraryOverlay(imported.source, imported.imported, members);
      // Also by the library's own name (`DialogPrimitive.Root` to `Dialog.Root`).
      const canonical = libraryName(imported.source, imported.imported, members);
      return canonical !== null && userPattern.test(canonical);
    }
    if (members.length === 0 && componentHasTag(from, root, TAG, settings)) return true;
    const found = depth < MAX_COMPONENT_DEPTH ? localDeclaration(from, root) : null;
    if (!found) return fallbackPattern.test(path.join("."));
    const definition = definitionOf(found.node);
    if (definition.kind === "alias") {
      // `Object.assign(DialogRoot, { Content })`: parts that can't be followed go by their written name.
      return isOverlay(found.module, [...definition.path, ...members], depth + 1) || (members.length > 0 && fallbackPattern.test(path.join(".")));
    }
    // `<Local.Part>` of an app object (`Dialog = { Root, Content }`): not followed, so the name decides.
    if (members.length > 0) return fallbackPattern.test(path.join("."));
    if (definition.kind === "unknown") return fallbackPattern.test(root);
    if (overlaysReturnedBy(found.module, definition.fn, depth + 1).length > 0) return true;
    if (!fallbackPattern.test(root)) return false;
    // Named like an overlay (`ConfirmModal`, not `ToastPortal`) and returning a portal, or rendering an overlay
    // in a shape not followed above (`const content = <Dialog />; return content;`).
    if (returnedBy(definition.fn).some((returned) => portals(returned).length > 0)) return true;
    return renderedOverlay(found.module, definition.fn, depth + 1) !== null;
  }

  /** The first overlay a function component renders anywhere (`const content = <Dialog />`, next to a button). */
  function renderedOverlay(from: ParsedModule, fn: ESTree.Node, depth: number): ESTree.JSXElement | null {
    let overlay: ESTree.JSXElement | null = null;
    walk(fn, (child) => {
      if (overlay) return false;
      if (child.type !== "JSXElement") return;
      const path = pathOf(child.openingElement.name);
      if (path && isOverlay(from, path, depth)) overlay = child;
    });
    return overlay;
  }

  /**
   * The overlays a function component returns at its top (not ones somewhere inside a page or form),
   * one per return branch that renders one: each branch decides on its own whether it opens on mount.
   */
  function overlaysReturnedBy(from: ParsedModule, fn: ESTree.Node, depth: number): ESTree.JSXElement[] {
    const out: ESTree.JSXElement[] = [];
    for (const returned of returnedBy(fn)) {
      // Home-made overlays: `createPortal(<div role="dialog" …/>, document.body)`.
      out.push(...portals(returned).flatMap((call) => topElements(call.arguments[0] as ESTree.Node)).filter(isHomeMadeOverlay));
      for (const element of topElements(returned)) {
        const path = pathOf(element.openingElement.name);
        if (isHomeMadeOverlay(element) || (path && isOverlay(from, path, depth))) out.push(element);
      }
    }
    return out;
  }

  /**
   * Whether an overlay brings its own trigger (`Dialog.Trigger` for `Dialog.Root`): then the condition
   * gates a feature, not the opening. App components are followed into the overlay they return, and
   * triggers passed to them as children count too (`<ConfirmDialog><AlertDialogTrigger />…`).
   */
  function selfTriggered(from: ParsedModule, element: ESTree.JSXElement, depth: number): boolean {
    const path = pathOf(element.openingElement.name);
    if (!path) return false;
    if (isSelfTriggeredTooltipElement(element, canonicalName(from, path))) return true;
    const names = triggerNames(path);
    const kinds = new Set<string>();
    // `div` for a home-made `<div role="dialog">` would skip every nested `div`.
    const addKind = (kindPath: string[]) => {
      if (kindPath.length > 1 || /^[A-Z]/.test(kindPath[0] as string)) kinds.add(kindOf(kindPath));
    };
    addKind(path);
    canonicalTriggers(from, path, names, kinds);
    const local = path.length === 1 ? (path[0] as string) : null;
    // `const Confirm = AlertDialog.Root` opened by an `AlertDialog.Trigger`.
    const alias = local ? aliasOf(from, local, depth) : null;
    if (alias) {
      triggerNames(alias.path, names);
      addKind(alias.path);
      canonicalTriggers(alias.module, alias.path, names, kinds);
    }
    const returned = local ? returnedOverlay(from, local, depth) : null;
    for (const returnedElement of returned?.elements ?? []) {
      const returnedPath = pathOf(returnedElement.openingElement.name);
      if (!returnedPath) continue;
      triggerNames(returnedPath, names);
      canonicalTriggers((returned as Returned).module, returnedPath, names, kinds);
      addKind(returnedPath);
    }
    // A wrapper whose overlay can't be seen (another package, `lazy`, `@systomic-overlay`): any `…Trigger` inside may be its own.
    const unseen = !alias && !returned && canonicalName(from, path) === null;
    if (rendersTrigger(from, element, names, kinds, depth, unseen ? path.join(".") : null)) return true;
    if (!returned) return false;
    // Every overlay it may return must be self-contained: opened through the component's own state
    // (a button next to it, a shortcut) or by its own trigger. One branch opened on mount is enough to report.
    return returned.elements.every((returnedElement) => ownsOpenState(returned.fn, returnedElement) || selfTriggered(returned.module, returnedElement, depth + 1));
  }

  /** Adds the library trigger names and kind of an overlay imported from a library (`D.Root` to `Dialog.Trigger`). */
  function canonicalTriggers(from: ParsedModule, path: string[], names: Set<string>, kinds: Set<string>) {
    const canonical = canonicalName(from, path);
    if (!canonical) return;
    triggerNames(canonical.split("."), names);
    kinds.add(kindOf(canonical.split(".")));
  }

  /** Library name of an element imported from an overlay library, or `null`. */
  function canonicalName(from: ParsedModule, path: string[]): string | null {
    const [root, ...members] = path as [string, ...string[]];
    const imported = importOf(from, root);
    return imported && OVERLAY_PACKAGE.test(imported.source) ? libraryName(imported.source, imported.imported, members) : null;
  }

  /** Whether `path` used in `from` is one of the trigger `names`, as written or by its library name. */
  function isTrigger(from: ParsedModule, path: string[], names: Set<string>): boolean {
    if (names.has(path.join("."))) return true;
    const canonical = canonicalName(from, path);
    return canonical !== null && names.has(canonical);
  }

  /** The element an alias points to, through other aliases (`Dialog` to `DialogPrimitive.Root`). */
  function aliasOf(from: ParsedModule, local: string, depth: number): Alias | null {
    const key = `${from.file}\0${local}\0${depth}`;
    if (!aliases.has(key)) aliases.set(key, resolveAlias(from, local, depth));
    return aliases.get(key) ?? null;
  }

  function resolveAlias(from: ParsedModule, local: string, depth: number): Alias | null {
    if (depth >= MAX_COMPONENT_DEPTH) return null;
    const found = localDeclaration(from, local);
    const definition = found ? definitionOf(found.node) : null;
    if (!found || definition?.kind !== "alias") return null;
    return (definition.path.length === 1 && aliasOf(found.module, definition.path[0] as string, depth + 1)) || { module: found.module, path: definition.path };
  }

  /** The overlay an app component returns, through `memo(…)` and other aliases. */
  function returnedOverlay(from: ParsedModule, local: string, depth: number): Returned | null {
    const key = `${from.file}\0${local}\0${depth}`;
    if (!returnedOverlays.has(key)) {
      // Guards against cycles while following.
      returnedOverlays.set(key, null);
      returnedOverlays.set(key, resolveReturnedOverlay(from, local, depth));
    }
    return returnedOverlays.get(key) ?? null;
  }

  function resolveReturnedOverlay(from: ParsedModule, local: string, depth: number): Returned | null {
    if (depth >= MAX_COMPONENT_DEPTH || !/^[A-Z]/.test(local)) return null;
    const found = localDeclaration(from, local);
    if (!found) return null;
    const definition = definitionOf(found.node);
    if (definition.kind === "alias") return definition.path.length === 1 ? returnedOverlay(found.module, definition.path[0] as string, depth + 1) : null;
    if (definition.kind !== "function") return null;
    // Components named like an overlay may render it next to other content (`<><Button /><Dialog.Root /></>`).
    const returned = overlaysReturnedBy(found.module, definition.fn, depth + 1);
    const rendered = returned.length === 0 && fallbackPattern.test(local) ? renderedOverlay(found.module, definition.fn, depth + 1) : null;
    const elements = rendered ? [rendered] : returned;
    return elements.length > 0 ? { module: found.module, elements, fn: definition.fn } : null;
  }

  /**
   * Whether one of `names` is rendered below `node`, also through app components rendered there.
   * Nested overlays of the same kind (`kinds`) bring their own triggers and are skipped. Inside other
   * nested overlays (`<Tooltip>` around a `DialogTrigger`), only this overlay's own trigger names count.
   */
  function rendersTrigger(from: ParsedModule, node: ESTree.Node, names: Set<string>, kinds: Set<string>, depth: number, unseenName: string | null = null): boolean {
    const visit = (current: ESTree.Node, nested: boolean): boolean => {
      let found = false;
      walk(current, (child) => {
        if (found) return false;
        if (child.type !== "JSXElement") return;
        const path = pathOf(child.openingElement.name);
        if (!path) return;
        const name = path.join(".");
        if (isTrigger(from, path, names)) found = true;
        else if (!nested && unseenName !== null && isUnseenTrigger(unseenName, name)) found = true;
        // A trigger component whose source can't be seen (`<EditTrigger>` from a design-system package).
        else if (!nested && path.length === 1 && name.endsWith("Trigger") && !INNER_TRIGGER.test(name) && !localDeclaration(from, name)) found = true;
        else if (isNestedRoot(from, path, kinds, depth)) return false;
        else if (!nested && !PART.test(name) && isOverlay(from, path, depth)) {
          found = visit(child, true);
          return false;
        }
        else if (path.length === 1 && componentRendersTrigger(from, path[0] as string, names, kinds, depth + 1)) found = true;
        if (found) return false;
      });
      return found;
    };
    return visit(node, false);
  }

  /**
   * Any `…Trigger` may open a wrapper whose source can't be seen, except triggers of overlays that
   * usually sit inside its form (`Select.Trigger` in a `ConfirmDialog`) unless named alike (`PopoverTrigger` in `ProfilePopover`).
   */
  function isUnseenTrigger(wrapper: string, name: string): boolean {
    if (!name.endsWith("Trigger")) return false;
    const inner = INNER_TRIGGER.exec(name);
    return !inner || wrapper.includes(inner[1] as string);
  }

  /** An overlay root nested inside (`Dialog.Root` in a `Dialog.Content`): it brings its own trigger. */
  function isNestedRoot(from: ParsedModule, path: string[], kinds: Set<string>, depth: number): boolean {
    if (PART.test(path.join("."))) return false;
    if (kinds.has(kindOf(path))) return true;
    const canonical = canonicalName(from, path);
    if (canonical !== null) return kinds.has(kindOf(canonical.split("."))) && !PART.test(canonical);
    // App wrappers (`<Sheet>` = `SheetPrimitive.Root`, or a component returning one).
    if (path.length !== 1 || depth >= MAX_COMPONENT_DEPTH) return false;
    const alias = aliasOf(from, path[0] as string, depth);
    if (alias) return isNestedRoot(alias.module, alias.path, kinds, depth + 1);
    const returned = returnedOverlay(from, path[0] as string, depth);
    return (returned?.elements ?? []).some((returnedElement) => {
      const returnedPath = pathOf(returnedElement.openingElement.name);
      return returnedPath !== null && isNestedRoot((returned as Returned).module, returnedPath, kinds, depth + 1);
    });
  }

  function componentRendersTrigger(from: ParsedModule, local: string, names: Set<string>, kinds: Set<string>, depth: number): boolean {
    if (depth >= MAX_COMPONENT_DEPTH || !/^[A-Z]/.test(local)) return false;
    const key = `${from.file}\0${local}\0${[...names].join(",")}\0${[...kinds].join(",")}\0${depth}`;
    const cached = triggers.get(key);
    if (cached !== undefined) return cached;
    if (pending.has(key)) return false;
    pending.add(key);
    const found = localDeclaration(from, local);
    const definition = found ? definitionOf(found.node) : null;
    let result = false;
    if (found && definition?.kind === "alias") {
      result = isTrigger(found.module, definition.path, names) || (definition.path.length === 1 && componentRendersTrigger(found.module, definition.path[0] as string, names, kinds, depth + 1));
    } else if (found && definition?.kind === "function") {
      result = rendersTrigger(found.module, definition.fn, names, kinds, depth);
    }
    pending.delete(key);
    triggers.set(key, result);
    return result;
  }

  function isOverlayElement(element: ESTree.JSXElement): boolean {
    const path = pathOf(element.openingElement.name);
    return path !== null && isOverlay(current(), path, 0);
  }

  return { current, settings, userPattern, fallbackPattern, extra, ignored, isOverlay, isOverlayElement, selfTriggered, canonicalName };
}
