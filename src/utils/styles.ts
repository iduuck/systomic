import type { Context, ESTree, Node } from "@oxlint/plugins";

/**
 * Style objects: inline `style={{ ... }}` and StyleX (`stylex.create`, `stylex.props`).
 * The class-based counterpart lives in `classes.ts`; rules check both.
 */

/** JSX attributes whose value is a style object or StyleX styles. */
export const DEFAULT_STYLE_ATTRIBUTES = ["style", "xstyle"];

export const STYLEX_SOURCES = ["@stylexjs/stylex"];

export interface StyleOptions {
  styleAttributes?: string[];
}

/** How StyleX is imported in the current file. */
export interface StylexImports {
  /** `import * as stylex` / `import stylex` */
  namespaces: Set<string>;
  /** `import { create }` (local names) */
  create: Set<string>;
  /** `import { props, attrs }` (local names) */
  props: Set<string>;
}

export function stylexImports(program: ESTree.Program): StylexImports {
  const imports: StylexImports = { namespaces: new Set(), create: new Set(), props: new Set() };
  for (const statement of program.body) {
    if (statement.type !== "ImportDeclaration" || !STYLEX_SOURCES.includes(statement.source.value)) continue;
    for (const specifier of statement.specifiers) {
      if (specifier.type !== "ImportSpecifier") {
        imports.namespaces.add(specifier.local.name);
        continue;
      }
      const imported = specifier.imported.type === "Identifier" ? specifier.imported.name : specifier.imported.value;
      if (imported === "create") imports.create.add(specifier.local.name);
      if (imported === "props" || imported === "attrs") imports.props.add(specifier.local.name);
    }
  }
  return imports;
}

function calls(node: ESTree.Node, names: Set<string>, namespaceMembers: string[], imports: StylexImports): boolean {
  if (node.type !== "CallExpression") return false;
  const callee = node.callee;
  if (callee.type === "Identifier") return names.has(callee.name);
  return (
    callee.type === "MemberExpression" &&
    callee.object.type === "Identifier" &&
    imports.namespaces.has(callee.object.name) &&
    callee.property.type === "Identifier" &&
    namespaceMembers.includes(callee.property.name)
  );
}

export const isStylexCreate = (node: ESTree.Node, imports: StylexImports): node is ESTree.CallExpression =>
  calls(node, imports.create, ["create"], imports);

export const isStylexProps = (node: ESTree.Node, imports: StylexImports): node is ESTree.CallExpression =>
  calls(node, imports.props, ["props", "attrs"], imports);

/** Static key of a property (`foo`, `"foo"`, `[":hover"]` with a string literal). */
export function propertyKey(property: ESTree.ObjectExpression["properties"][number]): string | null {
  if (property.type !== "Property") return null;
  const key = property.key;
  if (key.type === "Identifier" && !property.computed) return key.name;
  if (key.type === "Literal" && (typeof key.value === "string" || typeof key.value === "number")) return String(key.value);
  return null;
}

/** Top-level `const styles = stylex.create({ ... })` declarations by variable name. */
function stylexSheets(program: ESTree.Program, imports: StylexImports): Map<string, ESTree.ObjectExpression> {
  const sheets = new Map<string, ESTree.ObjectExpression>();
  for (const statement of program.body) {
    const declaration =
      statement.type === "ExportNamedDeclaration" ? (statement.declaration as ESTree.Node | null) : (statement as ESTree.Node);
    if (declaration?.type !== "VariableDeclaration") continue;
    for (const declarator of declaration.declarations) {
      const init = declarator.init;
      if (declarator.id.type !== "Identifier" || !init || !isStylexCreate(init, imports)) continue;
      const arg = init.arguments[0];
      if (arg?.type === "ObjectExpression") sheets.set(declarator.id.name, arg);
    }
  }
  return sheets;
}

const EMPTY_SHEETS = new Map<string, ESTree.ObjectExpression>();
const programStylexCache = new WeakMap<ESTree.Program, { imports: StylexImports; sheets: Map<string, ESTree.ObjectExpression>; usesStylex: boolean }>();

/** Per-file lookup of style objects. Create once per file. */
export class StyleResolver {
  readonly imports: StylexImports;
  readonly usesStylex: boolean;
  private readonly sheets: Map<string, ESTree.ObjectExpression>;

  constructor(program: ESTree.Program) {
    let cached = programStylexCache.get(program);
    if (!cached) {
      const imports = stylexImports(program);
      const usesStylex = imports.namespaces.size + imports.create.size + imports.props.size > 0;
      const sheets = usesStylex ? stylexSheets(program, imports) : EMPTY_SHEETS;
      cached = { imports, sheets, usesStylex };
      programStylexCache.set(program, cached);
    }
    this.imports = cached.imports;
    this.sheets = cached.sheets;
    this.usesStylex = cached.usesStylex;
  }

  /**
   * Style objects an expression can evaluate to: inline objects, `styles.foo` from `stylex.create`,
   * `stylex.props(...)` arguments, arrays and conditionals. Dynamic keys (`styles[variant]`) give every entry.
   */
  objectsOf(node: ESTree.Node | null | undefined, out: ESTree.ObjectExpression[] = []): ESTree.ObjectExpression[] {
    if (!node) return out;
    switch (node.type) {
      case "ObjectExpression":
        out.push(node);
        break;
      case "ParenthesizedExpression":
      case "TSAsExpression":
      case "TSSatisfiesExpression":
      case "TSNonNullExpression":
        this.objectsOf(node.expression, out);
        break;
      case "SpreadElement":
        this.objectsOf(node.argument, out);
        break;
      case "ArrayExpression":
        for (const element of node.elements) this.objectsOf(element, out);
        break;
      case "ConditionalExpression":
        this.objectsOf(node.consequent, out);
        this.objectsOf(node.alternate, out);
        break;
      case "LogicalExpression":
        this.objectsOf(node.left, out);
        this.objectsOf(node.right, out);
        break;
      case "CallExpression":
        if (isStylexProps(node, this.imports)) for (const arg of node.arguments) this.objectsOf(arg, out);
        break;
      case "MemberExpression": {
        if (node.object.type !== "Identifier") break;
        const sheet = this.sheets.get(node.object.name);
        if (!sheet) break;
        const key =
          !node.computed && node.property.type === "Identifier"
            ? node.property.name
            : node.property.type === "Literal"
              ? String(node.property.value)
              : null;
        for (const property of sheet.properties) {
          if (property.type !== "Property" || property.value.type !== "ObjectExpression") continue;
          if (key === null || propertyKey(property) === key) out.push(property.value);
        }
        break;
      }
      default:
        break;
    }
    return out;
  }

  /** Style objects applied to a JSX element: style attributes and `{...stylex.props()}` spreads. */
  objectsOfElement(element: ESTree.JSXOpeningElement, styleAttributes: string[]): ESTree.ObjectExpression[] {
    const out: ESTree.ObjectExpression[] = [];
    for (const attribute of element.attributes) {
      if (attribute.type === "JSXSpreadAttribute") {
        if (isStylexProps(attribute.argument, this.imports)) this.objectsOf(attribute.argument, out);
        continue;
      }
      if (attribute.name.type !== "JSXIdentifier" || !styleAttributes.includes(attribute.name.name)) continue;
      if (attribute.value?.type === "JSXExpressionContainer") this.objectsOf(attribute.value.expression, out);
    }
    return out;
  }

  /**
   * Whether `node` sits in a style object: a style attribute value, `stylex.create(...)` or `stylex.props(...)`.
   */
  inStyleContext(context: Context, node: ESTree.Node, styleAttributes: string[]): boolean {
    const ancestors = context.sourceCode.getAncestors(node as Node) as unknown as ESTree.Node[];
    return ancestors.some(
      (ancestor) =>
        (ancestor.type === "JSXAttribute" &&
          ancestor.name.type === "JSXIdentifier" &&
          styleAttributes.includes(ancestor.name.name)) ||
        isStylexCreate(ancestor, this.imports),
    );
  }
}

/** One CSS declaration in a style object, with StyleX conditional values flattened. */
export interface StyleEntry {
  name: string;
  property: ESTree.ObjectProperty;
  /** Leaf value nodes (`{ default: x, ":hover": y }` gives both). */
  values: ESTree.Node[];
}

function leafValues(node: ESTree.Node, out: ESTree.Node[] = []): ESTree.Node[] {
  if (node.type === "ObjectExpression") {
    for (const property of node.properties) if (property.type === "Property") leafValues(property.value, out);
  } else {
    out.push(node);
  }
  return out;
}

/**
 * CSS declarations of a style object. Top-level pseudo / media keys (`":hover": { ... }`) are descended into,
 * so a declaration inside them is reported under its own name.
 */
export function styleEntries(object: ESTree.ObjectExpression, out: StyleEntry[] = []): StyleEntry[] {
  for (const property of object.properties) {
    const name = propertyKey(property);
    if (!name || property.type !== "Property" || property.kind !== "init") continue;
    if (/^[:@]/.test(name) && property.value.type === "ObjectExpression") {
      styleEntries(property.value, out);
      continue;
    }
    out.push({ name: toCamelCase(name), property: property as ESTree.ObjectProperty, values: leafValues(property.value) });
  }
  return out;
}

/** `font-variant-numeric` to `fontVariantNumeric`; custom properties stay as they are. */
export function toCamelCase(name: string): string {
  return name.startsWith("--") ? name : name.replace(/-([a-z])/g, (_, char: string) => char.toUpperCase());
}

/** Static string value of a style value node. */
export function staticStyleValue(node: ESTree.Node): string | null {
  if (node.type === "Literal" && (typeof node.value === "string" || typeof node.value === "number")) {
    return String(node.value);
  }
  if (node.type === "TemplateLiteral" && node.expressions.length === 0) return node.quasis[0]?.value.cooked ?? null;
  return null;
}
