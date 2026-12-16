import type { ESTree, Fixer, Node } from "@oxlint/plugins";
import type { StyleResolver } from "./styles.ts";

/** Handlers that make an element clickable. */
export const CLICK_HANDLERS = new Set(["onClick", "onPointerDown", "onPointerUp", "onMouseDown", "onMouseUp"]);

/** `<svg>`, `<motion.svg>`, `<svg:path>` to their source name. */
export function jsxName(name: ESTree.JSXElementName): string {
  switch (name.type) {
    case "JSXIdentifier":
      return name.name;
    case "JSXNamespacedName":
      return `${name.namespace.name}:${name.name.name}`;
    case "JSXMemberExpression":
      return `${jsxName(name.object as ESTree.JSXElementName)}.${name.property.name}`;
  }
}

/**
 * The `ignoreElements` option: whether a node sits inside a JSX element whose name matches one of `patterns`
 * (`["svg", "*.svg"]`, `*` as a wildcard). Always `false` without patterns.
 */
export function ignoredElements(patterns: string[] | undefined): (node: ESTree.Node) => boolean {
  const regexes = (patterns ?? []).map((glob) => new RegExp(`^${glob.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*")}$`));
  if (regexes.length === 0) return () => false;
  return (node) => {
    for (let current: ESTree.Node | null | undefined = node; current; current = current.parent as ESTree.Node | undefined) {
      if (current.type !== "JSXElement") continue;
      const name = jsxName(current.openingElement.name);
      if (regexes.some((pattern) => pattern.test(name))) return true;
    }
    return false;
  };
}

/** Props a component passes its classes through (`className={className}`): what they hold isn't visible here. */
const PASSTHROUGH = /^(className|class|classes|classNames)$/;

export function attribute(element: ESTree.JSXOpeningElement, name: string): ESTree.JSXAttribute | null {
  for (const attr of element.attributes) {
    if (attr.type === "JSXAttribute" && attr.name.type === "JSXIdentifier" && attr.name.name === name) return attr;
  }
  return null;
}

export function stringAttribute(element: ESTree.JSXOpeningElement, name: string): string | null {
  const value = attribute(element, name)?.value;
  return value?.type === "Literal" && typeof value.value === "string" ? value.value : null;
}

export function hasClickHandler(element: ESTree.JSXOpeningElement): boolean {
  return element.attributes.some((attr) => attr.type === "JSXAttribute" && attr.name.type === "JSXIdentifier" && CLICK_HANDLERS.has(attr.name.name));
}

/** Whether an expression passes classes through from props (`className`, `props.className`), anywhere but as a callee. */
export function passesThrough(node: ESTree.Node | null | undefined): boolean {
  if (!node || typeof node !== "object") return false;
  if (node.type === "Identifier") return PASSTHROUGH.test(node.name);
  if (node.type === "MemberExpression") return (!node.computed && node.property.type === "Identifier" && PASSTHROUGH.test(node.property.name)) || passesThrough(node.object);
  for (const [key, value] of Object.entries(node)) {
    if (key === "parent" || key === "loc" || key === "range" || key === "callee") continue;
    const children = Array.isArray(value) ? value : [value];
    if (children.some((child) => child && typeof child === "object" && typeof child.type === "string" && passesThrough(child))) return true;
  }
  return false;
}

/** The first of `attributes` on the element (`className`, `class`). */
export function classAttributeOf(element: ESTree.JSXOpeningElement, attributes: string[]): ESTree.JSXAttribute | null {
  return attributes.map((name) => attribute(element, name)).find(Boolean) ?? null;
}

/**
 * Whether classes the rule can't see may reach the element: classes passed in from props
 * (`className={cn("px-3", className)}`), or props spread after the class attribute. Spreads that
 * resolve to style objects (`{...stylex.props(…)}`) are visible, so they don't count.
 */
export function mayCarryClasses(element: ESTree.JSXOpeningElement, classAttribute: ESTree.JSXAttribute | null, styles: StyleResolver): boolean {
  const expression = classAttribute?.value?.type === "JSXExpressionContainer" ? (classAttribute.value.expression as ESTree.Node) : null;
  if (passesThrough(expression)) return true;
  const index = classAttribute ? element.attributes.indexOf(classAttribute) : -1;
  return element.attributes.some((attr, i) => attr.type === "JSXSpreadAttribute" && i > index && !styles.objectsOf(attr.argument).length);
}

/**
 * Fix that appends a class to a plain string class attribute, or adds `className="…"` right after
 * the tag name when there is none. None for class expressions, or when props are spread after
 * where the class lands: a spread such as `{...stylex.props(…)}` sets its own `className` and
 * would replace it.
 */
export function appendClassFix(element: ESTree.JSXOpeningElement, classAttribute: ESTree.JSXAttribute | null, attributes: string[], className: string) {
  const index = classAttribute ? element.attributes.indexOf(classAttribute) : -1;
  if (element.attributes.some((attr, i) => attr.type === "JSXSpreadAttribute" && i > index)) return undefined;
  const value = classAttribute?.value;
  if (value?.type === "Literal" && typeof value.value === "string") {
    const separator = value.value.trim() === "" ? "" : " ";
    return (fixer: Fixer) => fixer.insertTextBeforeRange([value.end - 1, value.end - 1], `${separator}${className}`);
  }
  if (classAttribute) return undefined;
  return (fixer: Fixer) => fixer.insertTextAfter(element.name as Node, ` ${attributes[0] ?? "className"}="${className}"`);
}
