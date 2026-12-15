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

/** Static key of a member access: `a.b` → `b`, `a["b"]` → `b`; `null` for computed keys. */
function memberKey(node: ESTree.MemberExpression): string | null {
  if (!node.computed && node.property.type === "Identifier") return node.property.name;
  if (node.property.type === "Literal") return String(node.property.value);
  return null;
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
  /** Set when part of the expression may add classes that can't be resolved statically (a `tv()` slot we can't see). */
  unresolved: { value: boolean };
  /** Inside a `tv()` slot: any value that can't be resolved marks the walk `unresolved`. */
  strict: boolean;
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
  /** For destructured names (`const { count } = slots()`): the property of `node` the name holds. */
  property?: string;
}

/** Target of a declarator: its init, or one property of it when `name` is destructured (`const { a: name } = init`). */
function targetOfDeclarator(declarator: ESTree.VariableDeclarator, name: string, module: ParsedModule | null): Target | null {
  if (!declarator.init) return null;
  if (declarator.id.type === "Identifier") return { node: declarator.init, module };
  const property = destructuredKey(declarator.id as ESTree.Node, name);
  return property === null ? null : { node: declarator.init, module, property };
}

/** The key `name` is destructured from in a top-level object pattern (`{ key: name }`, `{ name = … }`), if that simple. */
function destructuredKey(pattern: ESTree.Node, name: string): string | null {
  if (pattern.type !== "ObjectPattern") return null;
  for (const prop of pattern.properties) {
    if (prop.type !== "Property" || prop.computed) continue;
    let value = prop.value as ESTree.Node;
    if (value.type === "AssignmentPattern") value = value.left as ESTree.Node;
    if (value.type !== "Identifier" || value.name !== name) continue;
    return propertyKey(prop.key as ESTree.Node);
  }
  return null;
}

function propertyKey(key: ESTree.Node): string | null {
  if (key.type === "Identifier") return key.name;
  if (key.type === "Literal" && (typeof key.value === "string" || typeof key.value === "number")) return String(key.value);
  return null;
}

function targetOfFound(found: Found, current: ParsedModule, name: string): Target | null {
  const module = found.module === current ? null : found.module;
  const node = found.node;
  if (node.type === "VariableDeclarator") return targetOfDeclarator(node, name, module);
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

/** A top-level `const { key: name } = init` (the module index only holds plain names). */
function findDestructured(program: ESTree.Program, name: string, module: ParsedModule | null): Target | null | undefined {
  for (const statement of program.body) {
    const declaration = statement.type === "ExportNamedDeclaration" ? statement.declaration : statement;
    if (declaration?.type !== "VariableDeclaration") continue;
    for (const declarator of declaration.declarations) {
      if (declarator.id.type === "Identifier" || !patternHasName(declarator.id as ESTree.Node, name)) continue;
      return declaration.kind === "const" ? targetOfDeclarator(declarator, name, module) : null;
    }
  }
  return undefined;
}

/** Resolve an identifier to what initializes it (const declarations, functions, imports) without building ScopeManager. */
function resolveName(walk: Walk, identifier: ESTree.IdentifierReference): Target | null {
  const { context } = walk;
  const current = currentModule(context);
  const name = identifier.name;
  if (walk.module) {
    // Other files: module-level declarations and their imports.
    const found = findLocal(walk.module, name);
    if (found) return targetOfFound(found, current, name);
    const destructured = findDestructured(walk.module.program, name, walk.module === current ? null : walk.module);
    if (destructured !== undefined) return destructured;
    const imported = walk.sameFileOnly ? null : findImported(walk.module, name, resolveSettings(context));
    return imported ? targetOfFound(imported, current, name) : null;
  }
  // Walk enclosing lexical scopes via parent pointers (avoids constructing ESLint's full ScopeManager).
  const findInStatements = (statements: ESTree.Statement[]): Target | null | undefined => {
    for (const stmt of statements) {
      if (stmt.type === "VariableDeclaration") {
        for (const declarator of stmt.declarations) {
          if (declarator.id.type === "Identifier" && declarator.id.name === name) {
            return stmt.kind === "const" && declarator.init ? { node: declarator.init, module: null } : null;
          }
          if (declarator.id.type !== "Identifier" && patternHasName(declarator.id as ESTree.Node, name)) {
            return stmt.kind === "const" ? targetOfDeclarator(declarator, name, null) : null;
          }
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
      return targetOfDeclarator(local.node, name, null);
    }
    if (local.node.type === "FunctionDeclaration") return { node: local.node, module: null };
    return null;
  }
  const destructured = findDestructured(current.program, name, null);
  if (destructured !== undefined) return destructured;
  if (!walk.sameFileOnly) {
    const imported = findImported(current, name, resolveSettings(context));
    return imported ? targetOfFound(imported, current, name) : null;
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

/** Step into a target's module, like `follow`, returning the walk instead of visiting. `null` past `MAX_DEPTH`. */
function enter(walk: Walk, target: Target, from: ESTree.Node): Walk | null {
  if (walk.depth >= MAX_DEPTH) return null;
  return { ...walk, module: target.module ?? walk.module, via: walk.via ?? (walk.module ? null : from), depth: walk.depth + 1 };
}

/** The value of property `key` in an object literal; `null` when it's missing or may come from a spread after it. */
function objectProperty(object: ESTree.ObjectExpression, key: string): ESTree.Node | null {
  let value: ESTree.Node | null = null;
  for (const property of object.properties) {
    if (property.type === "SpreadElement") {
      value = null;
      continue;
    }
    if (!property.computed && propertyKey(property.key as ESTree.Node) === key) value = property.value as ESTree.Node;
  }
  return value;
}

function hasSpread(object: ESTree.ObjectExpression): boolean {
  return object.properties.some((property) => property.type === "SpreadElement");
}

interface Resolved {
  node: ESTree.Node;
  walk: Walk;
}

/** Follow `const` references (and destructuring out of object literals) to the expression that produces `node`. */
function deref(walk: Walk, node: ESTree.Node, from: ESTree.Node): Resolved | null {
  let current = unwrap(node as ESTree.Expression) as ESTree.Node;
  let state = walk;
  while (current.type === "Identifier") {
    const target = resolveName(state, current as ESTree.IdentifierReference);
    const next = target && enter(state, target, from);
    if (!target || !next) return null;
    if (target.property === undefined) {
      state = next;
      current = unwrap(target.node as ESTree.Expression) as ESTree.Node;
      continue;
    }
    const object = deref(next, target.node, from);
    if (!object || object.node.type !== "ObjectExpression") return null;
    const value = objectProperty(object.node, target.property);
    if (!value) return null;
    state = object.walk;
    current = unwrap(value as ESTree.Expression) as ESTree.Node;
  }
  return { node: current, walk: state };
}

/** `tailwind-variants` factories: `tv({ slots })` returns a function whose result holds one function per slot. */
const TV_CALLEES = new Set(["tv"]);

/** The config object of the `tv()` call behind `fn` (`const card = tv({ … })`). */
function tvConfig(walk: Walk, fn: ESTree.Node, from: ESTree.Node): Resolved | null {
  const factory = deref(walk, fn, from);
  if (!factory || factory.node.type !== "CallExpression" || !TV_CALLEES.has(calleeName(factory.node) ?? "")) return null;
  const arg = factory.node.arguments[0];
  if (!arg || arg.type === "SpreadElement") return null;
  const config = deref(factory.walk, arg as ESTree.Node, from);
  return config?.node.type === "ObjectExpression" ? config : null;
}

/** Walk class values of a `tv()` slot: whatever can't be resolved makes the result unresolved. */
function walkStrict(node: ESTree.Node, walk: Walk): void {
  walkNode(node, { ...walk, strict: true });
}

/** Mark the walk unresolved when it's inside a `tv()` slot. */
function unknown(walk: Walk): void {
  if (walk.strict) walk.unresolved.value = true;
}

/** Walk `value` if it's a per-slot class map (`{ count: "…" }`) holding `key`, or, for the `base` slot, a plain class value. */
function walkSlotValue(walk: Walk, value: ESTree.Node | null, key: string, from: ESTree.Node): { found: boolean; complete: boolean } {
  if (!value) return { found: false, complete: true };
  const resolved = deref(walk, value, from);
  if (!resolved) return { found: false, complete: false };
  if (resolved.node.type === "ObjectExpression") {
    const slot = objectProperty(resolved.node, key);
    if (slot) walkStrict(slot, resolved.walk);
    return { found: slot !== null, complete: slot !== null || !hasSpread(resolved.node) };
  }
  if (key === "base") {
    walkStrict(resolved.node, resolved.walk);
    return { found: true, complete: true };
  }
  return { found: false, complete: true };
}

/**
 * Walk every class the `key` slot of a `tv()` config can get: `slots` (and `base` for the base slot), variants,
 * compound variants, compound slots and `extend`. `complete` is false when part of the config can't be resolved.
 */
function walkSlot(walk: Walk, config: ESTree.ObjectExpression, key: string, from: ESTree.Node): { found: boolean; complete: boolean } {
  let found = false;
  let complete = !hasSpread(config);
  const note = (result: { found: boolean; complete: boolean }) => {
    found ||= result.found;
    complete &&= result.complete;
  };
  const resolveObject = (node: ESTree.Node | null): Resolved | null | undefined => {
    if (!node) return undefined;
    const resolved = deref(walk, node, from);
    if (!resolved || resolved.node.type !== "ObjectExpression") complete = false;
    return resolved?.node.type === "ObjectExpression" ? resolved : null;
  };
  /** Entries of an array (`compoundSlots`), each resolved in the module it lives in. */
  const resolveEntries = (node: ESTree.Node | null): Array<{ object: ESTree.ObjectExpression; walk: Walk }> => {
    if (!node) return [];
    const resolved = deref(walk, node, from);
    if (resolved?.node.type !== "ArrayExpression") {
      complete = false;
      return [];
    }
    const out: Array<{ object: ESTree.ObjectExpression; walk: Walk }> = [];
    for (const element of resolved.node.elements) {
      if (!element) continue;
      const entry = element.type === "SpreadElement" ? null : deref(resolved.walk, element as ESTree.Node, from);
      if (entry?.node.type === "ObjectExpression") out.push({ object: entry.node, walk: entry.walk });
      else complete = false;
    }
    return out;
  };

  const slots = resolveObject(objectProperty(config, "slots"));
  if (slots) note(walkSlotValue(slots.walk, slots.node, key, from));
  if (key === "base") note(walkSlotValue(walk, objectProperty(config, "base"), key, from));

  const variants = resolveObject(objectProperty(config, "variants"));
  if (variants) {
    complete &&= !hasSpread(variants.node as ESTree.ObjectExpression);
    for (const variant of (variants.node as ESTree.ObjectExpression).properties) {
      if (variant.type !== "Property") continue;
      const values = deref(variants.walk, variant.value as ESTree.Node, from);
      if (values?.node.type !== "ObjectExpression") {
        complete = false;
        continue;
      }
      complete &&= !hasSpread(values.node);
      for (const option of values.node.properties) {
        if (option.type === "Property") note(walkSlotValue(values.walk, option.value as ESTree.Node, key, from));
      }
    }
  }

  for (const { object, walk: inner } of resolveEntries(objectProperty(config, "compoundVariants"))) {
    note(walkSlotValue(inner, objectProperty(object, "class") ?? objectProperty(object, "className"), key, from));
  }

  for (const { object, walk: inner } of resolveEntries(objectProperty(config, "compoundSlots"))) {
    const names = objectProperty(object, "slots");
    const list = names && deref(inner, names, from);
    if (list?.node.type !== "ArrayExpression") {
      complete = false;
      continue;
    }
    if (!list.node.elements.some((name) => name?.type === "Literal" && name.value === key)) continue;
    const value = objectProperty(object, "class") ?? objectProperty(object, "className");
    if (value) walkStrict(value, inner);
  }

  const extend = objectProperty(config, "extend");
  if (extend) {
    // `extend: card` where `const card = tv({ … })`.
    const base = tvConfig(walk, extend, from);
    if (base) note(walkSlot(base.walk, base.node as ESTree.ObjectExpression, key, from));
    else complete = false;
  }
  return { found, complete };
}

/**
 * A call of one slot: `styles.count()` (`instance` is `styles`, `key` is `count`) or a destructured
 * `count()` (`instance` is the `slots()` call). Marks the walk unresolved when the slot can't be followed.
 */
function walkSlotCall(walk: Walk, instance: ESTree.Node, key: string, call: ESTree.CallExpression): void {
  let resolved = false;
  const target = deref(walk, instance, call);
  if (target?.node.type === "CallExpression") {
    const config = tvConfig(target.walk, target.node.callee as ESTree.Node, call);
    if (config) {
      const slot = walkSlot(config.walk, config.node as ESTree.ObjectExpression, key, call);
      resolved = slot.found && slot.complete;
    }
  } else if (target?.node.type === "ObjectExpression") {
    // `const classes = { root: () => "…" }` and `classes.root()`.
    const value = objectProperty(target.node, key);
    const fn = value && deref(target.walk, value, call);
    const body = fn && functionBody(fn.node);
    if (fn && body) {
      walkNode(body, fn.walk);
      resolved = true;
    }
  }
  if (!resolved) walk.unresolved.value = true;
  // Classes passed to the slot: `count({ class: "…" })`, also through a constant (`count(options)`).
  for (const arg of call.arguments) {
    const options = arg.type === "SpreadElement" ? null : deref(walk, arg as ESTree.Node, call);
    if (options?.node.type !== "ObjectExpression") {
      walk.unresolved.value = true;
      continue;
    }
    if (hasSpread(options.node)) walk.unresolved.value = true;
    for (const name of ["class", "className"]) {
      const value = objectProperty(options.node, name);
      if (value) walkStrict(value, options.walk);
    }
  }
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
      // `open && "…"`: the left side is only a condition.
      walkNode(expr.left, expr.operator === "&&" && walk.strict ? { ...walk, strict: false } : walk);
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
      if (!walk.resolve) break;
      const callee = unwrap(expr.callee as ESTree.Expression);
      // `styles.count()` / `slots().count()`: a tailwind-variants slot (or a function in an object map).
      if (callee.type === "MemberExpression") {
        const key = memberKey(callee);
        if (key === null) walk.unresolved.value = true;
        else walkSlotCall(walk, callee.object as ESTree.Node, key, expr);
        break;
      }
      if (callee.type !== "Identifier") {
        unknown(walk);
        break;
      }
      const target = resolveName(walk, callee as ESTree.IdentifierReference);
      if (!target) unknown(walk);
      // `count()` where `const { count } = slots()`.
      if (target?.property !== undefined) {
        const inner = enter(walk, target, expr);
        if (inner) walkSlotCall(inner, target.node, target.property, expr);
        else walk.unresolved.value = true;
        break;
      }
      // buttonVariants({ size }) where `const buttonVariants = cva(...)`, or a function returning classes.
      follow(walk, target, expr, (node, inner) => {
        const body = functionBody(node);
        walkNode(body ?? node, inner);
      });
      break;
    }
    case "Identifier": {
      if (!walk.resolve) break;
      const target = resolveName(walk, expr as ESTree.IdentifierReference);
      if (!target && expr.name !== "undefined") unknown(walk);
      if (target?.property !== undefined) {
        // `const { root } = classes`: the property if `classes` is an object literal, else everything it may hold.
        const resolved = deref(walk, expr, expr);
        if (resolved) follow(walk, { node: resolved.node, module: resolved.walk.module }, expr, (node) => walkNode(node, { ...resolved.walk, depth: resolved.walk.depth + 1 }));
        else follow(walk, { node: target.node, module: target.module }, expr, (node, inner) => walkNode(node, inner));
        break;
      }
      follow(walk, target, expr, (node, inner) => walkNode(node, inner));
      break;
    }
    case "MemberExpression": {
      // classes.root / sizes[size] where `const classes = { root: "..." }`
      if (!walk.resolve) break;
      if (expr.object.type !== "Identifier") {
        unknown(walk);
        break;
      }
      const key = memberKey(expr);
      const objectTarget = resolveName(walk, expr.object as ESTree.IdentifierReference);
      const resolvedObject = objectTarget?.property !== undefined ? deref(walk, expr.object as ESTree.Node, expr) : null;
      const target = resolvedObject ? { node: resolvedObject.node, module: resolvedObject.walk.module } : objectTarget?.property !== undefined ? null : objectTarget;
      if (!target) unknown(walk);
      follow(walk, target, expr, (node, inner) => {
        const target = unwrap(node as ESTree.Expression);
        if (target.type !== "ObjectExpression") {
          unknown(inner);
          return;
        }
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
      unknown(walk);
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
    unresolved: { value: false },
    strict: false,
  };
  walkNode(node, walk);
  if (walk.unresolved.value) unresolvedResults.add(walk.out);
  return walk.out;
}

const unresolvedResults = new WeakSet<ClassLiteral[]>();

/**
 * Whether classes collected by `collectClassLiterals` / `classLiteralsOfAttribute` may be incomplete because
 * part of the expression couldn't be resolved statically (a `tv()` slot whose config isn't visible). Rules that
 * report a *missing* class should not report then.
 */
export function hasUnresolvedClasses(literals: ClassLiteral[]): boolean {
  return unresolvedResults.has(literals);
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

/** `p-[12px]` to `{ prefix: "p", value: "12px" }`; arbitrary properties `[height:12px]` to `{ prefix: null }`. */
export function arbitraryValue(utility: string): { prefix: string | null; value: string } | null {
  const property = /^\[([a-z-]+):(.+)\]$/.exec(utility);
  if (property) return { prefix: null, value: (property[2] as string).replace(/_/g, " ") };
  const match = /^([a-z][a-z0-9-]*?)-\[(.+)\]$/.exec(utility);
  if (!match) return null;
  return { prefix: match[1] as string, value: (match[2] as string).replace(/^(length|color|size):/, "").replace(/_/g, " ") };
}
