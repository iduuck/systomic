import type { Context, ESTree, Fixer } from "@oxlint/plugins";
import { type Found, findImported, findLocal, type ParsedModule, type ResolveSettings } from "./modules.ts";

/** JSX attributes whose value is a class string. */
export const DEFAULT_ATTRIBUTES = ["className", "class"];

/** Helpers whose arguments are class strings (`cn("p-2", cond && "mt-2")`). */
export const DEFAULT_CALLEES = ["cn", "clsx", "cx", "classnames", "twMerge", "twJoin", "cva", "tv"];

export interface ClassOptions {
  attributes?: string[];
  callees?: string[];
}

/** A string in the source that holds one or more classes. */
export interface ClassLiteral {
  node: ESTree.StringLiteral | ESTree.TemplateElement;
  /** The string as written between the quotes / template delimiters. */
  value: string;
  /** Absolute offset of `value[0]` in the linted file, or `null` if it can't be rewritten (escapes, other file). */
  valueStart: number | null;
  /** For strings reached through a reference (`className={classes}`): that reference in the linted file. */
  via?: ESTree.Node;
  /** Set when the string lives in another file. */
  foreign?: { file: string };
}

/** One class inside a `ClassLiteral`. */
export interface ClassToken {
  /** Full class as written, for example `md:hover:-mt-2!`. */
  raw: string;
  /** Offset of the class inside `ClassLiteral.value`. */
  offset: number;
  /** Variant segments, for example `["md", "hover"]`. */
  variants: string[];
  /** Utility without variants, `!` and leading `-`, for example `mt-2`. */
  utility: string;
  important: boolean;
  negative: boolean;
}

const splitClassesCache = new Map<string, ClassToken[]>();
const SPLIT_CACHE_LIMIT = 4096;

/** Split a class string into classes with their offsets. */
export function splitClasses(value: string): ClassToken[] {
  const cached = splitClassesCache.get(value);
  if (cached) return cached;
  const tokens: ClassToken[] = [];
  const len = value.length;
  let i = 0;
  while (i < len) {
    while (i < len && value.charCodeAt(i) <= 32) i++;
    if (i >= len) break;
    const start = i;
    while (i < len && value.charCodeAt(i) > 32) i++;
    tokens.push(parseClass(value.slice(start, i), start));
  }
  if (splitClassesCache.size >= SPLIT_CACHE_LIMIT) splitClassesCache.clear();
  splitClassesCache.set(value, tokens);
  return tokens;
}

/** Parse one class into variants and utility. Colons inside `[...]` or `(...)` don't split. */
export function parseClass(raw: string, offset = 0): ClassToken {
  const segments: string[] = [];
  let utility: string;
  if (raw.indexOf(":") === -1) {
    utility = raw;
  } else {
    let depth = 0;
    let segStart = 0;
    const len = raw.length;
    for (let i = 0; i < len; i++) {
      const code = raw.charCodeAt(i);
      if (code === 91 || code === 40) depth++; // '[' or '('
      else if (code === 93 || code === 41) depth = depth > 0 ? depth - 1 : 0; // ']' or ')'
      else if (code === 58 && depth === 0) { // ':'
        segments.push(raw.slice(segStart, i));
        segStart = i + 1;
      }
    }
    utility = segStart === 0 ? raw : raw.slice(segStart);
  }
  let important = false;
  if (utility.charCodeAt(0) === 33) { // '!'
    important = true;
    utility = utility.slice(1);
  } else if (utility.charCodeAt(utility.length - 1) === 33) {
    important = true;
    utility = utility.slice(0, -1);
  }
  let negative = false;
  if (utility.charCodeAt(0) === 45) { // '-'
    negative = true;
    utility = utility.slice(1);
  }
  return { raw, offset, variants: segments, utility, important, negative };
}

function unwrap(node: ESTree.Expression): ESTree.Expression {
  let current: ESTree.Expression = node;
  while (
    current.type === "TSAsExpression" ||
    current.type === "TSSatisfiesExpression" ||
    current.type === "TSNonNullExpression" ||
    current.type === "ParenthesizedExpression"
  ) {
    current = current.expression;
  }
  return current;
}

function calleeName(node: ESTree.CallExpression): string | null {
  const callee = node.callee;
  if (callee.type === "Identifier") return callee.name;
  if (callee.type === "MemberExpression" && callee.property.type === "Identifier") {
    return callee.property.name;
  }
  return null;
}

function literalFor(
  text: string,
  node: ESTree.StringLiteral | ESTree.TemplateElement,
  walk: Walk | null,
): ClassLiteral {
  let value: string;
  let valueStart: number | null = null;
  if (node.type === "Literal") {
    value = node.value;
    if (node.end - node.start === value.length + 2) {
      valueStart = node.start + 1;
    } else {
      const raw = text.slice(node.start, node.end);
      if (raw.slice(1, -1) === value) valueStart = node.start + 1;
    }
  } else {
    const rawValue = node.value.raw;
    value = node.value.cooked ?? rawValue;
    // Depending on the AST flavour, a template element's range may include the delimiters.
    if (node.value.cooked === rawValue) {
      if (node.end - node.start === rawValue.length) valueStart = node.start;
      else if (text.slice(node.start + 1, node.start + 1 + rawValue.length) === rawValue) valueStart = node.start + 1;
    }
  }
  if (walk?.module) {
    return { node, value, valueStart: null, via: walk.via ?? undefined, foreign: { file: walk.module.file } };
  }
  return { node, value, valueStart, via: walk?.via ?? undefined };
}

/** State while collecting class strings, possibly through references into other files. */
interface Walk {
  context: Context;
  callees: string[];
  /** Whether to follow identifiers, cva/tv definitions and object maps. */
  resolve: boolean;
  /** Only follow references inside the current file. */
  sameFileOnly: boolean;
  /** Module the nodes belong to; `null` is the file being linted. */
  module: ParsedModule | null;
  /** First reference in the linted file that led to a resolved literal. */
  via: ESTree.Node | null;
  depth: number;
  seen: Set<ESTree.Node>;
  out: ClassLiteral[];
}

const MAX_DEPTH = 8;
const currentModules = new WeakMap<ESTree.Program, ParsedModule>();

/** The linted file as a `ParsedModule`, scoped to one lint pass (AST identity). */
export function currentModule(context: Context): ParsedModule {
  const { sourceCode } = context;
  const program = sourceCode.ast as unknown as ESTree.Program;
  const cached = currentModules.get(program);
  if (cached) return cached;
  let comments: ParsedModule["comments"] | undefined;
  const module: ParsedModule = {
    file: context.filename,
    text: sourceCode.text,
    program,
    get comments() {
      return (comments ??= sourceCode.getAllComments());
    },
  };
  currentModules.set(program, module);
  return module;
}

export function resolveSettings(context: Context): ResolveSettings {
  return ((context.settings as Record<string, unknown>).systomic ?? {}) as ResolveSettings;
}

/** What a name refers to: the node initializing it and the module that node lives in. */
interface Target {
  node: ESTree.Node;
  module: ParsedModule | null;
}

function targetOfFound(found: Found, current: ParsedModule): Target | null {
  const module = found.module === current ? null : found.module;
  const node = found.node;
  if (node.type === "VariableDeclarator") return node.init ? { node: node.init, module } : null;
  if (node.type === "FunctionDeclaration") return { node, module };
  return null;
}

/** Check whether a binding pattern declares `name`. */
function patternHasName(pattern: ESTree.Node | null | undefined, name: string): boolean {
  if (!pattern) return false;
  switch (pattern.type) {
    case "Identifier":
      return pattern.name === name;
    case "AssignmentPattern":
      return patternHasName(pattern.left as ESTree.Node, name);
    case "RestElement":
      return patternHasName(pattern.argument as ESTree.Node, name);
    case "ObjectPattern":
      for (const prop of pattern.properties) {
        if (prop.type === "RestElement") {
          if (patternHasName(prop.argument as ESTree.Node, name)) return true;
        } else if (patternHasName(prop.value as ESTree.Node, name)) {
          return true;
        }
      }
      return false;
    case "ArrayPattern":
      for (const el of pattern.elements) {
        if (el && patternHasName(el as ESTree.Node, name)) return true;
      }
      return false;
    default:
      return false;
  }
}

/** Resolve an identifier to what initializes it (const declarations, functions, imports) without building ScopeManager. */
function resolveName(walk: Walk, identifier: ESTree.IdentifierReference): Target | null {
  const { context } = walk;
  const current = currentModule(context);
  const name = identifier.name;
  if (walk.module) {
    // Other files: module-level declarations and their imports.
    const found = findLocal(walk.module, name) ?? (walk.sameFileOnly ? null : findImported(walk.module, name, resolveSettings(context)));
    return found ? targetOfFound(found, current) : null;
  }
  // Walk enclosing lexical scopes via parent pointers (avoids constructing ESLint's full ScopeManager).
  const findInStatements = (statements: ESTree.Statement[]): Target | null | undefined => {
    for (const stmt of statements) {
      if (stmt.type === "VariableDeclaration") {
        for (const declarator of stmt.declarations) {
          if (declarator.id.type === "Identifier" && declarator.id.name === name) {
            return stmt.kind === "const" && declarator.init ? { node: declarator.init, module: null } : null;
          }
          if (declarator.id.type !== "Identifier" && patternHasName(declarator.id as ESTree.Node, name)) return null;
        }
      } else if (stmt.type === "FunctionDeclaration" && stmt.id?.name === name) {
        return { node: stmt, module: null };
      } else if (stmt.type === "ClassDeclaration" && stmt.id?.name === name) {
        return null;
      }
    }
    return undefined;
  };
  let cursor = (identifier as ESTree.Node).parent as ESTree.Node | undefined;
  while (cursor) {
    if (cursor.type === "BlockStatement") {
      const hit = findInStatements(cursor.body);
      if (hit !== undefined) return hit;
    } else if (cursor.type === "SwitchStatement") {
      for (const switchCase of cursor.cases) {
        const hit = findInStatements(switchCase.consequent);
        if (hit !== undefined) return hit;
      }
    } else if (
      cursor.type === "FunctionDeclaration" ||
      cursor.type === "FunctionExpression" ||
      cursor.type === "ArrowFunctionExpression"
    ) {
      for (const param of cursor.params) {
        if (patternHasName(param as ESTree.Node, name)) return null;
      }
      if (cursor.type === "FunctionExpression" && cursor.id?.name === name) return null;
    } else if (cursor.type === "CatchClause" && cursor.param && patternHasName(cursor.param as ESTree.Node, name)) {
      return null;
    } else if (cursor.type === "ForStatement" || cursor.type === "ForInStatement" || cursor.type === "ForOfStatement") {
      const init = cursor.type === "ForStatement" ? cursor.init : cursor.left;
      if (init?.type === "VariableDeclaration") {
        for (const declarator of init.declarations) {
          if (patternHasName(declarator.id as ESTree.Node, name)) return null;
        }
      }
    }
    cursor = cursor.parent as ESTree.Node | undefined;
  }
  // Module top-level declaration or import.
  const local = findLocal(current, name);
  if (local) {
    if (local.node.type === "VariableDeclarator") {
      const parent = (local.node as ESTree.Node).parent as ESTree.VariableDeclaration | undefined;
      if (parent && parent.kind !== "const") return null;
      return local.node.init ? { node: local.node.init, module: null } : null;
    }
    if (local.node.type === "FunctionDeclaration") return { node: local.node, module: null };
    return null;
  }
  if (!walk.sameFileOnly) {
    const imported = findImported(current, name, resolveSettings(context));
    return imported ? targetOfFound(imported, current) : null;
  }
  return null;
}

/** Follow a reference: walk `target` in its module, remembering where in the linted file we came from. */
function follow(walk: Walk, target: Target | null, from: ESTree.Node, visit: (node: ESTree.Node, walk: Walk) => void) {
  if (!target || walk.depth >= MAX_DEPTH || walk.seen.has(target.node)) return;
  walk.seen.add(target.node);
  visit(target.node, {
    ...walk,
    module: target.module ?? walk.module,
    via: walk.via ?? (walk.module ? null : from),
    depth: walk.depth + 1,
  });
}

/** Class strings returned by a function (arrow body or last `return`). */
function functionBody(node: ESTree.Node): ESTree.Node | null {
  if (node.type !== "ArrowFunctionExpression" && node.type !== "FunctionExpression" && node.type !== "FunctionDeclaration") return null;
  const body = node.body as ESTree.Node | null;
  if (!body) return null;
  if (body.type !== "BlockStatement") return body;
  for (let i = body.body.length - 1; i >= 0; i--) {
    const statement = body.body[i];
    if (statement?.type === "ReturnStatement") return (statement.argument as ESTree.Node | null) ?? null;
  }
  return null;
}

function walkNode(node: ESTree.Node | null | undefined, walk: Walk): void {
  if (!node) return;
  if (node.type === "SpreadElement") return walkNode(node.argument, walk);
  const expr = unwrap(node as ESTree.Expression);
  const text = walk.module ? walk.module.text : walk.context.sourceCode.text;
  switch (expr.type) {
    case "Literal":
      if (typeof expr.value === "string") walk.out.push(literalFor(text, expr as ESTree.StringLiteral, walk));
      break;
    case "TemplateLiteral":
      for (const quasi of expr.quasis) walk.out.push(literalFor(text, quasi, walk));
      for (const inner of expr.expressions) walkNode(inner, walk);
      break;
    case "ConditionalExpression":
      walkNode(expr.consequent, walk);
      walkNode(expr.alternate, walk);
      break;
    case "LogicalExpression":
      walkNode(expr.left, walk);
      walkNode(expr.right, walk);
      break;
    case "ArrayExpression":
      for (const element of expr.elements) walkNode(element, walk);
      break;
    case "ObjectExpression":
      for (const property of expr.properties) {
        if (property.type === "SpreadElement") {
          walkNode(property.argument, walk);
          continue;
        }
        if (property.key.type === "Literal" && typeof property.key.value === "string") {
          walk.out.push(literalFor(text, property.key as ESTree.StringLiteral, walk));
        }
        walkNode(property.value as ESTree.Node, walk);
      }
      break;
    case "CallExpression": {
      const name = calleeName(expr);
      if (name && walk.callees.includes(name)) {
        for (const arg of expr.arguments) walkNode(arg as ESTree.Node, walk);
        break;
      }
      // buttonVariants({ size }) where `const buttonVariants = cva(...)`, or a function returning classes.
      if (walk.resolve && expr.callee.type === "Identifier") {
        follow(walk, resolveName(walk, expr.callee as ESTree.IdentifierReference), expr, (target, inner) => {
          const body = functionBody(target);
          walkNode(body ?? target, inner);
        });
      }
      break;
    }
    case "Identifier":
      if (walk.resolve) {
        follow(walk, resolveName(walk, expr as ESTree.IdentifierReference), expr, (target, inner) => walkNode(target, inner));
      }
      break;
    case "MemberExpression": {
      // classes.root / sizes[size] where `const classes = { root: "..." }`
      if (!walk.resolve || expr.object.type !== "Identifier") break;
      const key =
        !expr.computed && expr.property.type === "Identifier"
          ? expr.property.name
          : expr.property.type === "Literal"
            ? String(expr.property.value)
            : null;
      follow(walk, resolveName(walk, expr.object as ESTree.IdentifierReference), expr, (node, inner) => {
        const target = unwrap(node as ESTree.Expression);
        if (target.type !== "ObjectExpression") return;
        for (const property of target.properties) {
          if (property.type !== "Property") continue;
          const name =
            property.key.type === "Identifier" ? property.key.name : property.key.type === "Literal" ? String(property.key.value) : null;
          if (key === null || name === key) walkNode(property.value as ESTree.Node, inner);
        }
      });
      break;
    }
    default:
      break;
  }
}

export interface CollectOptions {
  /** Follow variables, cva/tv definitions and object maps. Default `true`. */
  resolve?: boolean;
  /** Don't follow imports into other files. Default `false`. */
  sameFileOnly?: boolean;
}

/** Collect every string that statically ends up as a class in `node`. */
export function collectClassLiterals(
  context: Context,
  node: ESTree.Expression | ESTree.SpreadElement | null | undefined,
  callees: string[],
  options: CollectOptions = {},
): ClassLiteral[] {
  const walk: Walk = {
    context,
    callees,
    resolve: options.resolve ?? true,
    sameFileOnly: options.sameFileOnly ?? false,
    module: null,
    via: null,
    depth: 0,
    seen: new Set(),
    out: [],
  };
  walkNode(node, walk);
  return walk.out;
}

function attributeName(node: ESTree.JSXAttribute): string {
  return node.name.type === "JSXIdentifier" ? node.name.name : `${node.name.namespace.name}:${node.name.name.name}`;
}

const attrLiteralsCache = new WeakMap<ESTree.JSXAttribute, Map<string, ClassLiteral[]>>();
const plainLiteralCache = new WeakMap<ESTree.JSXAttribute, ClassLiteral[]>();

/** Class strings of one JSX attribute, following references into variables, cva/tv and other files. */
export function classLiteralsOfAttribute(
  context: Context,
  node: ESTree.JSXAttribute,
  callees: string[],
  options: CollectOptions = {},
): ClassLiteral[] {
  const value = node.value;
  if (!value) return [];
  if (value.type === "Literal") {
    if (typeof value.value !== "string") return [];
    let cached = plainLiteralCache.get(node);
    if (!cached) {
      cached = [literalFor(context.sourceCode.text, value as ESTree.StringLiteral, null)];
      plainLiteralCache.set(node, cached);
    }
    return cached;
  }
  if (value.type !== "JSXExpressionContainer" || value.expression.type === "JSXEmptyExpression") return [];
  const key = `${callees === DEFAULT_CALLEES ? "" : callees.join(",")}\0${options.resolve ?? true}\0${options.sameFileOnly ?? false}`;
  let byKey = attrLiteralsCache.get(node);
  const cached = byKey?.get(key);
  if (cached) return cached;
  const result = collectClassLiterals(context, value.expression, callees, options);
  if (!byKey) {
    byKey = new Map();
    attrLiteralsCache.set(node, byKey);
  }
  byKey.set(key, result);
  return result;
}

/**
 * Build a visitor that calls `onLiteral` for every class string in the file:
 * class attributes (`className="..."`) and class helpers (`cn(...)`) outside of them.
 */
export function classVisitor(
  context: Context,
  options: ClassOptions,
  onLiteral: (literal: ClassLiteral, owner: ESTree.JSXAttribute | ESTree.CallExpression) => void,
  /** Emit a string once per reference to it (`open && enter`, `enter`), for rules that read where it's used. */
  perReference = false,
) {
  const attributes = options.attributes ?? DEFAULT_ATTRIBUTES;
  const callees = options.callees ?? DEFAULT_CALLEES;
  // Each string once, even when several attributes reference it. Other files are linted on their own.
  const seen = new Map<ESTree.Node, Set<ESTree.Node | null>>();
  const emit = (literal: ClassLiteral, owner: ESTree.JSXAttribute | ESTree.CallExpression) => {
    if (literal.foreign) return;
    const references = seen.get(literal.node);
    const reference = perReference ? (literal.via ?? null) : null;
    if (references && (!perReference || references.has(reference))) return;
    seen.set(literal.node, (references ?? new Set()).add(reference));
    onLiteral(literal, owner);
  };
  const collect = { sameFileOnly: true };
  return {
    JSXAttribute(node: ESTree.JSXAttribute) {
      if (!attributes.includes(attributeName(node))) return;
      for (const literal of classLiteralsOfAttribute(context, node, callees, collect)) emit(literal, node);
    },
    CallExpression(node: ESTree.CallExpression) {
      const name = calleeName(node);
      if (!name || !callees.includes(name)) return;
      for (let ancestor = node.parent as ESTree.Node | undefined; ancestor; ancestor = ancestor.parent as ESTree.Node | undefined) {
        if (
          (ancestor.type === "JSXAttribute" && attributes.includes(attributeName(ancestor))) ||
          (ancestor.type === "CallExpression" && callees.includes(calleeName(ancestor) ?? ""))
        ) {
          return;
        }
      }
      for (const arg of node.arguments) {
        for (const literal of collectClassLiterals(context, arg as ESTree.Expression, callees, collect)) emit(literal, node);
      }
    },
  };
}

/** Source location of one class inside a literal (falls back to the whole literal, or the reference to another file). */
export function classLoc(context: Context, literal: ClassLiteral, token: ClassToken) {
  if (literal.foreign) return (literal.via as ESTree.Node).loc;
  if (literal.valueStart === null) return literal.node.loc;
  const start = literal.valueStart + token.offset;
  const { sourceCode } = context;
  return {
    start: sourceCode.getLocFromIndex(start),
    end: sourceCode.getLocFromIndex(start + token.raw.length),
  };
}

/** Fix that replaces one class inside a literal, or `undefined` if the literal can't be rewritten safely. */
export function replaceClassFix(literal: ClassLiteral, token: ClassToken, replacement: string) {
  if (literal.valueStart === null) return undefined;
  const start = literal.valueStart + token.offset;
  return (fixer: Fixer) => fixer.replaceTextRange([start, start + token.raw.length], replacement);
}

/** Rebuild a class from its parts. */
export function formatClass(token: Pick<ClassToken, "variants" | "utility" | "important" | "negative">): string {
  const utility = `${token.negative ? "-" : ""}${token.utility}${token.important ? "!" : ""}`;
  return [...token.variants, utility].join(":");
}
