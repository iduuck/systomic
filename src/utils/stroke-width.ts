import type { Context, ESTree } from "@oxlint/plugins";
import {
  classLiteralsOfAttribute,
  type ClassToken,
  DEFAULT_ATTRIBUTES,
  DEFAULT_CALLEES,
  splitClasses,
} from "./classes.ts";
import { type CssLookup, loadSheet, type Sheet } from "./css.ts";
import {
  findDeclaration,
  findImported,
  findLocal,
  type ParsedModule,
  resolveImport,
  type ResolveSettings,
} from "./modules.ts";
import { DEFAULT_STYLE_ATTRIBUTES, propertyKey, styleEntries, type StyleResolver } from "./styles.ts";

export type StrokeLookup = { kind: "missing" } | { kind: "dynamic" } | { kind: "static"; value: string };

const MISSING: StrokeLookup = { kind: "missing" };
const DYNAMIC: StrokeLookup = { kind: "dynamic" };

const STROKE_WIDTH_NUM = /^(\d+(?:\.\d+)?)(?:px)?$/;
const STROKE_UTILITY = /^stroke-(\d+(?:\.\d+)?)$/;
const STROKE_ARBITRARY = /^stroke-\[(?:(length|number):)?(.+)\]$/;
const STROKE_PROP_ARBITRARY = /^\[stroke-width:(.+)\]$/;
const SVG_TOKEN = /(?:^|[^a-zA-Z])svg(?![a-zA-Z])/i;
const PATH_OR_STAR_TOKEN = /(?:^|[^a-zA-Z])(?:svg|path)(?![a-zA-Z])|&\s*[_>]\s*\*/i;
const STATE_PSEUDO = /:(?:hover|focus|focus-visible|focus-within|active|disabled|checked|selected|visited|target)\b/i;
const CSS_MODULE_SPEC = /\.module\.(css|scss)$/;

/** Normalize a numeric stroke-width value (`1.5`, `"1.5px"`, `"2.0"` -> `"1.5"`, `"2"`). */
export function normalizeStrokeWidth(raw: string): string | null {
  const trimmed = raw.trim();
  const match = STROKE_WIDTH_NUM.exec(trimmed);
  if (!match) return null;
  const num = Number(match[1]);
  return Number.isFinite(num) ? String(num) : null;
}

/** Parse a Tailwind stroke-width utility (`stroke-2`, `stroke-[1.5]`, `[stroke-width:1.5]`). Ignores stroke colors. */
export function parseStrokeWidthUtility(utility: string): string | "dynamic" | null {
  const numMatch = STROKE_UTILITY.exec(utility);
  if (numMatch) return normalizeStrokeWidth(numMatch[1]!);

  const propMatch = STROKE_PROP_ARBITRARY.exec(utility);
  if (propMatch) {
    const inner = propMatch[1]!.trim();
    if (inner.includes("var(") || inner.includes("calc(")) return "dynamic";
    return normalizeStrokeWidth(inner);
  }

  const arbMatch = STROKE_ARBITRARY.exec(utility);
  if (arbMatch) {
    const hint = arbMatch[1];
    const inner = arbMatch[2]!.trim();
    if (hint && (inner.includes("var(") || inner.includes("calc("))) return "dynamic";
    return normalizeStrokeWidth(inner);
  }

  return null;
}

function isSvgHostVariant(variant: string): boolean {
  if (variant === "*" || variant === "**") return true;
  if (!variant.startsWith("[") || !variant.endsWith("]")) return false;
  if (STATE_PSEUDO.test(variant)) return false;
  return SVG_TOKEN.test(variant) || variant.includes("&_*") || variant.includes("&>*");
}

function isIconDirectVariant(variant: string): boolean {
  if (variant === "*" || variant === "**") return true;
  if (!variant.startsWith("[") || !variant.endsWith("]")) return false;
  if (STATE_PSEUDO.test(variant)) return false;
  return PATH_OR_STAR_TOKEN.test(variant);
}

function tokenMatchesMode(token: ClassToken, mode: "icon" | "host"): boolean {
  if (mode === "icon") {
    return token.variants.length === 0 || token.variants.every(isIconDirectVariant);
  }
  return token.variants.length > 0 && token.variants.every(isSvgHostVariant);
}

function extractFromTokens(tokens: readonly ClassToken[], mode: "icon" | "host"): StrokeLookup {
  let result: StrokeLookup = MISSING;
  for (let i = 0; i < tokens.length; i++) {
    const token = tokens[i]!;
    if (!tokenMatchesMode(token, mode)) continue;
    const parsed = parseStrokeWidthUtility(token.utility);
    if (parsed === null) continue;
    result = parsed === "dynamic" ? DYNAMIC : { kind: "static", value: parsed };
  }
  return result;
}

/** Extract the effective stroke-width from a space-separated Tailwind class string. */
export function extractStrokeWidthFromClasses(classText: string, mode: "icon" | "host"): StrokeLookup {
  return extractFromTokens(splitClasses(classText), mode);
}

function unwrapExpr(node: ESTree.Node): ESTree.Node {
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

function readStrokeExpr(node: ESTree.Node): StrokeLookup {
  const expr = unwrapExpr(node);
  if (expr.type === "Identifier" && expr.name === "undefined") return MISSING;
  if (expr.type === "UnaryExpression" && expr.operator === "void") return MISSING;
  if (expr.type === "Literal") {
    if ("regex" in expr) return DYNAMIC;
    if (expr.value === null) return MISSING;
    const norm = normalizeStrokeWidth(String(expr.value));
    return norm !== null ? { kind: "static", value: norm } : { kind: "static", value: String(expr.value) };
  }
  if (expr.type === "TemplateLiteral" && expr.expressions.length === 0) {
    const raw = expr.quasis[0]?.value.cooked ?? "";
    const norm = normalizeStrokeWidth(raw);
    return norm !== null ? { kind: "static", value: norm } : { kind: "static", value: raw };
  }
  return DYNAMIC;
}

function readStyleStrokeWidth(objects: ESTree.ObjectExpression[]): StrokeLookup {
  let result: StrokeLookup = MISSING;
  for (const obj of objects) {
    for (const entry of styleEntries(obj)) {
      if (entry.name !== "strokeWidth") continue;
      for (const valueNode of entry.values) {
        const lookup = readStrokeExpr(valueNode as ESTree.Node);
        if (lookup.kind !== "missing") result = lookup;
      }
    }
  }
  return result;
}

function selectorTargetsSvg(selector: string): boolean {
  for (const part of selector.split(",")) {
    const trimmed = part.trim();
    if (!trimmed || STATE_PSEUDO.test(trimmed)) continue;
    if (SVG_TOKEN.test(trimmed)) return true;
  }
  return false;
}

function selectorIsGlobalSvg(selector: string, hostTagName?: string | null): boolean {
  for (const part of selector.split(",")) {
    const trimmed = part.trim();
    if (!trimmed || STATE_PSEUDO.test(trimmed)) continue;
    // Matches `svg`, `svg *`, `svg path`, `:root svg`, `html svg`, `body svg`
    if (/^(?:(?::root|html|body)\s+(?:>\s*)?)?svg(?:\s+(?:>\s*)?(?:\*|path))?$/i.test(trimmed)) {
      return true;
    }
    // Matches `button svg`, `button > svg`, `button svg *` when host renders `<button>`
    if (hostTagName) {
      const escaped = hostTagName.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
      const tagRegex = new RegExp(`^${escaped}\\s+(?:>\\s*)?svg(?:\\s+(?:>\\s*)?(?:\\*|path))?$`, "i");
      if (tagRegex.test(trimmed)) return true;
    }
  }
  return false;
}

function parseCssStrokeValue(value: string): StrokeLookup {
  const cleaned = value.replace(/\s*!important\s*$/i, "").trim();
  if (cleaned.includes("var(") || cleaned.includes("calc(")) return DYNAMIC;
  const norm = normalizeStrokeWidth(cleaned);
  return norm !== null ? { kind: "static", value: norm } : MISSING;
}

function extractStrokeWidthFromSheetRules(rules: Sheet["rules"], mode: "icon" | "host"): StrokeLookup {
  let result: StrokeLookup = MISSING;
  for (const rule of rules) {
    if (rule.conditional) continue;
    const isSvgSelector = selectorTargetsSvg(rule.selector);
    if (mode === "host" && !isSvgSelector) {
      // Check `@apply [&_svg]:stroke-*` on the host class rule itself.
      for (const utility of rule.applied) {
        const token = splitClasses(utility)[0];
        if (!token || !tokenMatchesMode(token, "host")) continue;
        const parsed = parseStrokeWidthUtility(token.utility);
        if (parsed !== null) result = parsed === "dynamic" ? DYNAMIC : { kind: "static", value: parsed };
      }
      continue;
    }
    for (const decl of rule.declarations) {
      if (decl.prop !== "strokeWidth") continue;
      const parsed = parseCssStrokeValue(decl.value);
      if (parsed.kind !== "missing") result = parsed;
    }
    for (const utility of rule.applied) {
      const token = splitClasses(utility)[0];
      if (!token) continue;
      const applyMode = mode === "host" && !isSvgSelector ? "host" : "icon";
      if (!tokenMatchesMode(token, applyMode)) continue;
      const parsed = parseStrokeWidthUtility(token.utility);
      if (parsed !== null) result = parsed === "dynamic" ? DYNAMIC : { kind: "static", value: parsed };
    }
  }
  return result;
}

/**
 * Extract stroke-width from a JSX element in the currently linted file:
 * - In `"icon"` mode: inline `style` / StyleX > Tailwind `className` > CSS modules/sheets > `strokeWidth` JSX prop.
 * - In `"host"` mode: Tailwind `className` (`[&_svg]:stroke-*`) > CSS modules/sheets (`.btn svg { stroke-width }`).
 */
export function extractStrokeWidthFromElement(
  context: Context,
  opening: ESTree.JSXOpeningElement,
  mode: "icon" | "host",
  styleResolver: StyleResolver,
  cssLookup: CssLookup,
  classAttributes: string[] = DEFAULT_ATTRIBUTES,
  callees: string[] = DEFAULT_CALLEES,
  styleAttributes: string[] = DEFAULT_STYLE_ATTRIBUTES,
): StrokeLookup {
  // 1. Inline style / StyleX (icon mode only; inline style on host doesn't target descendant svg selectors)
  if (mode === "icon") {
    const styleObjects = styleResolver.objectsOfElement(opening, styleAttributes);
    if (styleObjects.length > 0) {
      const fromStyle = readStyleStrokeWidth(styleObjects);
      if (fromStyle.kind !== "missing") return fromStyle;
    }
  }

  // 2. Tailwind className / class
  let fromClass: StrokeLookup = MISSING;
  for (const attr of opening.attributes) {
    if (attr.type !== "JSXAttribute" || attr.name.type !== "JSXIdentifier") continue;
    if (!classAttributes.includes(attr.name.name)) continue;
    for (const literal of classLiteralsOfAttribute(context, attr, callees)) {
      const found = extractStrokeWidthFromClasses(literal.value, mode);
      if (found.kind !== "missing") fromClass = found;
    }
  }
  if (fromClass.kind !== "missing") return fromClass;

  // 3. CSS modules / global stylesheets matched by class on the element
  if (!cssLookup.isEmpty) {
    const elCss = cssLookup.ofElement(opening, classAttributes, callees);
    let fromCss: StrokeLookup = MISSING;
    for (const decl of elCss.declarations) {
      if (decl.prop !== "strokeWidth") continue;
      if (mode === "host") {
        if (!selectorTargetsSvg(decl.selector)) continue;
      } else if (decl.conditional && !selectorTargetsSvg(decl.selector)) {
        continue;
      }
      const parsed = parseCssStrokeValue(decl.value);
      if (parsed.kind !== "missing") fromCss = parsed;
    }
    for (const applied of elCss.appliedFrom) {
      if (applied.conditional && !selectorTargetsSvg(applied.selector)) continue;
      const applyMode = mode === "host" && selectorTargetsSvg(applied.selector) ? "icon" : mode;
      if (!tokenMatchesMode(applied.token, applyMode)) continue;
      const parsed = parseStrokeWidthUtility(applied.token.utility);
      if (parsed !== null) fromCss = parsed === "dynamic" ? DYNAMIC : { kind: "static", value: parsed };
    }
    if (fromCss.kind !== "missing") return fromCss;
  }

  // 4. Explicit JSX prop on icon (`strokeWidth={1.5}` / `stroke-width="1.5"`)
  if (mode === "icon") {
    let fromProp: StrokeLookup = MISSING;
    for (const attr of opening.attributes) {
      if (attr.type === "JSXSpreadAttribute") {
        fromProp = MISSING;
        continue;
      }
      if (attr.name.type !== "JSXIdentifier") continue;
      if (attr.name.name !== "strokeWidth" && attr.name.name !== "stroke-width") continue;
      if (!attr.value) continue;
      if (attr.value.type === "Literal") {
        const norm = normalizeStrokeWidth(String(attr.value.value));
        fromProp = norm !== null ? { kind: "static", value: norm } : { kind: "static", value: String(attr.value.value) };
      } else if (attr.value.type === "JSXExpressionContainer") {
        fromProp = readStrokeExpr(attr.value.expression as ESTree.Node);
      }
    }
    if (fromProp.kind !== "missing") return fromProp;
  }

  return MISSING;
}

/** Extract global stroke-width from global stylesheets (`svg { stroke-width: ... }`, `button svg { ... }`) or `defaultStrokeWidth`. */
export function extractGlobalStrokeWidth(
  cssLookup: CssLookup,
  hostTagName: string | null,
  defaultStrokeWidth: string | null,
): StrokeLookup {
  let result: StrokeLookup = MISSING;
  for (const sheet of cssLookup.globalSheets()) {
    for (const rule of sheet.rules) {
      if (rule.conditional) continue;
      if (!selectorIsGlobalSvg(rule.selector, hostTagName)) continue;
      for (const decl of rule.declarations) {
        if (decl.prop !== "strokeWidth") continue;
        const parsed = parseCssStrokeValue(decl.value);
        if (parsed.kind !== "missing") result = parsed;
      }
      for (const utility of rule.applied) {
        const token = splitClasses(utility)[0];
        if (!token || !tokenMatchesMode(token, "icon")) continue;
        const parsed = parseStrokeWidthUtility(token.utility);
        if (parsed !== null) result = parsed === "dynamic" ? DYNAMIC : { kind: "static", value: parsed };
      }
    }
  }
  if (result.kind !== "missing") return result;
  if (defaultStrokeWidth !== null) {
    const norm = normalizeStrokeWidth(defaultStrokeWidth);
    return { kind: "static", value: norm ?? defaultStrokeWidth };
  }
  return MISSING;
}

// ---------------------------------------------------------------------------
// Host component declaration analysis (cross-file and same-file)
// ---------------------------------------------------------------------------

interface HostDeclEvalContext {
  module: ParsedModule;
  settings: ResolveSettings;
  callees: string[];
  /** Resolved prop values for the host call site (propName -> StrokeLookup). */
  props: Map<string, StrokeLookup>;
  /** Destructured local variable name -> prop name (e.g. `IconStart` -> `iconStart`, `btnSize` -> `size`). */
  localToProp: Map<string, string>;
  /** Name of the whole-props parameter if not destructured (e.g. `props`). */
  propsParam: string | null;
  /** CSS module local import name -> resolved file path in `module`. */
  cssModules: Map<string, string>;
  seen: Set<ESTree.Node>;
  depth: number;
}

export interface HostDeclarationStrokeResult {
  strokeWidth: StrokeLookup;
  /** First lowercase HTML element rendered by the host (e.g. `"button"`), for matching global `button svg` CSS rules. */
  rootTagName: string | null;
}

function unwrapComponentFunction(node: ESTree.Node): ESTree.Function | ESTree.ArrowFunctionExpression | null {
  let current = unwrapExpr(node);
  if (current.type === "VariableDeclarator") {
    if (!current.init) return null;
    current = unwrapExpr(current.init as ESTree.Node);
  }
  // Handle React.forwardRef((props, ref) => ...) / React.memo((props) => ...)
  while (current.type === "CallExpression" && current.arguments.length > 0) {
    const arg = current.arguments[0];
    if (!arg || arg.type === "SpreadElement") break;
    current = unwrapExpr(arg as ESTree.Node);
  }
  if (
    current.type === "FunctionDeclaration" ||
    current.type === "FunctionExpression" ||
    current.type === "ArrowFunctionExpression"
  ) {
    return current;
  }
  return null;
}

function cssModuleImportsOf(module: ParsedModule, settings: ResolveSettings): Map<string, string> {
  const map = new Map<string, string>();
  for (const stmt of module.program.body) {
    if (stmt.type !== "ImportDeclaration") continue;
    const source = stmt.source.value;
    if (!CSS_MODULE_SPEC.test(source)) continue;
    const local = stmt.specifiers.find((s) => s.type !== "ImportSpecifier")?.local.name;
    if (!local) continue;
    const resolved = resolveImport(module.file, source, settings);
    if (resolved) map.set(local, resolved);
  }
  return map;
}

function readStaticLiteral(node: ESTree.Node): StrokeLookup {
  const expr = unwrapExpr(node);
  if (expr.type === "Literal" && !("regex" in expr) && expr.value !== null) {
    return { kind: "static", value: String(expr.value) };
  }
  if (expr.type === "TemplateLiteral" && expr.expressions.length === 0) {
    return { kind: "static", value: expr.quasis[0]?.value.cooked ?? "" };
  }
  return DYNAMIC;
}

function resolvePropExprValue(node: ESTree.Node, ctx: HostDeclEvalContext): StrokeLookup {
  const expr = unwrapExpr(node);
  if (expr.type === "Identifier") {
    const propName = ctx.localToProp.get(expr.name);
    if (propName) return ctx.props.get(propName) ?? MISSING;
    return DYNAMIC;
  }
  if (
    expr.type === "MemberExpression" &&
    !expr.computed &&
    expr.object.type === "Identifier" &&
    expr.object.name === ctx.propsParam &&
    expr.property.type === "Identifier"
  ) {
    return ctx.props.get(expr.property.name) ?? MISSING;
  }
  return readStaticLiteral(expr);
}

/** Evaluate simple conditions like `size === "lg"`, `size !== "sm"`, `Boolean` prop. */
function evalCondition(node: ESTree.Node, ctx: HostDeclEvalContext): boolean | "unknown" {
  const expr = unwrapExpr(node);
  if (expr.type === "BinaryExpression" && (expr.operator === "===" || expr.operator === "==" || expr.operator === "!==" || expr.operator === "!=")) {
    const left = resolvePropExprValue(expr.left as ESTree.Node, ctx);
    const right = resolvePropExprValue(expr.right as ESTree.Node, ctx);
    if (left.kind === "dynamic" || right.kind === "dynamic") return "unknown";
    const equal =
      left.kind === "missing" && right.kind === "missing"
        ? true
        : left.kind === "static" && right.kind === "static"
          ? left.value === right.value
          : false;
    return expr.operator === "===" || expr.operator === "==" ? equal : !equal;
  }
  if (expr.type === "UnaryExpression" && expr.operator === "!") {
    const inner = evalCondition(expr.argument as ESTree.Node, ctx);
    return inner === "unknown" ? "unknown" : !inner;
  }
  if (expr.type === "Identifier" && ctx.localToProp.has(expr.name)) {
    const val = ctx.props.get(ctx.localToProp.get(expr.name)!) ?? MISSING;
    if (val.kind === "missing") return false;
    if (val.kind === "static") return val.value !== "false" && val.value !== "0" && val.value !== "";
    return "unknown";
  }
  return "unknown";
}

function getObjectProperty(obj: ESTree.ObjectExpression, name: string): ESTree.Node | null {
  for (const prop of obj.properties) {
    if (prop.type !== "Property") continue;
    if (propertyKey(prop) === name) return prop.value as ESTree.Node;
  }
  return null;
}

function resolveIdentifierTarget(name: string, ctx: HostDeclEvalContext): { node: ESTree.Node; module: ParsedModule } | null {
  const found = findLocal(ctx.module, name) ?? findImported(ctx.module, name, ctx.settings);
  if (!found) return null;
  if (found.node.type === "VariableDeclarator" && found.node.init) {
    return { node: found.node.init as ESTree.Node, module: found.module };
  }
  if (found.node.type === "FunctionDeclaration") {
    return { node: found.node, module: found.module };
  }
  return null;
}

function mergeStroke(current: StrokeLookup, next: StrokeLookup): StrokeLookup {
  if (next.kind === "missing") return current;
  return next;
}

function evalCvaOrTvCall(
  calleeDef: ESTree.CallExpression,
  callArgs: ESTree.CallExpression["arguments"],
  ctx: HostDeclEvalContext,
  mode: "icon" | "host",
): StrokeLookup {
  const calleeName = calleeDef.callee.type === "Identifier" ? calleeDef.callee.name : null;
  let result: StrokeLookup = MISSING;
  let configObj: ESTree.ObjectExpression | null = null;

  if (calleeName === "cva") {
    if (calleeDef.arguments[0] && calleeDef.arguments[0].type !== "SpreadElement") {
      result = mergeStroke(result, evalClassExpr(calleeDef.arguments[0] as ESTree.Node, ctx, mode));
    }
    const second = calleeDef.arguments[1] ? unwrapExpr(calleeDef.arguments[1] as ESTree.Node) : null;
    if (second?.type === "ObjectExpression") configObj = second;
  } else if (calleeName === "tv") {
    const first = calleeDef.arguments[0] ? unwrapExpr(calleeDef.arguments[0] as ESTree.Node) : null;
    if (first?.type === "ObjectExpression") {
      configObj = first;
      const base = getObjectProperty(first, "base");
      if (base) result = mergeStroke(result, evalClassExpr(base, ctx, mode));
    }
  }

  if (!configObj) return result;

  // Determine variant arguments passed to `buttonVariants({ size, variant })`
  const passedVariants = new Map<string, StrokeLookup>();
  const firstCallArg = callArgs[0] ? unwrapExpr(callArgs[0] as ESTree.Node) : null;
  if (firstCallArg?.type === "ObjectExpression") {
    for (const prop of firstCallArg.properties) {
      if (prop.type !== "Property") continue;
      const key = propertyKey(prop);
      if (!key) continue;
      passedVariants.set(key, resolvePropExprValue(prop.value as ESTree.Node, ctx));
    }
  }

  const defaultsNode = getObjectProperty(configObj, "defaultVariants");
  const defaultsObj = defaultsNode && unwrapExpr(defaultsNode).type === "ObjectExpression"
    ? (unwrapExpr(defaultsNode) as ESTree.ObjectExpression)
    : null;

  const variantsNode = getObjectProperty(configObj, "variants");
  if (variantsNode && unwrapExpr(variantsNode).type === "ObjectExpression") {
    const variantsObj = unwrapExpr(variantsNode) as ESTree.ObjectExpression;
    for (const variantProp of variantsObj.properties) {
      if (variantProp.type !== "Property") continue;
      const variantKey = propertyKey(variantProp);
      if (!variantKey) continue;
      const branchMap = unwrapExpr(variantProp.value as ESTree.Node);
      if (branchMap.type !== "ObjectExpression") continue;

      let activeVal = passedVariants.get(variantKey) ?? MISSING;
      if (activeVal.kind === "missing" && defaultsObj) {
        const defVal = getObjectProperty(defaultsObj, variantKey);
        if (defVal) activeVal = readStaticLiteral(defVal);
      }

      if (activeVal.kind === "static") {
        const branch = getObjectProperty(branchMap, activeVal.value);
        if (branch) result = mergeStroke(result, evalClassExpr(branch, ctx, mode));
      } else if (activeVal.kind === "dynamic") {
        // Check if different branches produce different stroke widths.
        let branchStroke: StrokeLookup | null = null;
        let differs = false;
        for (const entry of branchMap.properties) {
          if (entry.type !== "Property") continue;
          const s = evalClassExpr(entry.value as ESTree.Node, ctx, mode);
          if (branchStroke === null) branchStroke = s;
          else if (branchStroke.kind !== s.kind || (s.kind === "static" && branchStroke.kind === "static" && s.value !== branchStroke.value)) {
            differs = true;
            break;
          }
        }
        if (differs) result = DYNAMIC;
        else if (branchStroke && branchStroke.kind !== "missing") result = branchStroke;
      }
    }
  }

  return result;
}

function evalClassExpr(node: ESTree.Node, ctx: HostDeclEvalContext, mode: "icon" | "host"): StrokeLookup {
  if (ctx.depth > 8) return MISSING;
  const expr = unwrapExpr(node);
  switch (expr.type) {
    case "Literal":
      return typeof expr.value === "string" ? extractStrokeWidthFromClasses(expr.value, mode) : MISSING;
    case "TemplateLiteral": {
      let result: StrokeLookup = MISSING;
      for (const q of expr.quasis) {
        result = mergeStroke(result, extractStrokeWidthFromClasses(q.value.cooked ?? q.value.raw, mode));
      }
      for (const inner of expr.expressions) {
        result = mergeStroke(result, evalClassExpr(inner as ESTree.Node, ctx, mode));
      }
      return result;
    }
    case "ArrayExpression": {
      let result: StrokeLookup = MISSING;
      for (const el of expr.elements) {
        if (!el) continue;
        result = mergeStroke(result, evalClassExpr((el.type === "SpreadElement" ? el.argument : el) as ESTree.Node, ctx, mode));
      }
      return result;
    }
    case "ConditionalExpression": {
      const cond = evalCondition(expr.test as ESTree.Node, ctx);
      if (cond === true) return evalClassExpr(expr.consequent as ESTree.Node, ctx, mode);
      if (cond === false) return evalClassExpr(expr.alternate as ESTree.Node, ctx, mode);
      const a = evalClassExpr(expr.consequent as ESTree.Node, ctx, mode);
      const b = evalClassExpr(expr.alternate as ESTree.Node, ctx, mode);
      if (a.kind === "static" && b.kind === "static" && a.value === b.value) return a;
      if (a.kind !== "missing" || b.kind !== "missing") return DYNAMIC;
      return MISSING;
    }
    case "LogicalExpression": {
      if (expr.operator === "&&") {
        const cond = evalCondition(expr.left as ESTree.Node, ctx);
        if (cond === false) return MISSING;
        if (cond === true) return evalClassExpr(expr.right as ESTree.Node, ctx, mode);
        const right = evalClassExpr(expr.right as ESTree.Node, ctx, mode);
        return right.kind === "missing" ? MISSING : DYNAMIC;
      }
      return mergeStroke(
        evalClassExpr(expr.left as ESTree.Node, ctx, mode),
        evalClassExpr(expr.right as ESTree.Node, ctx, mode),
      );
    }
    case "ObjectExpression": {
      let result: StrokeLookup = MISSING;
      for (const prop of expr.properties) {
        if (prop.type !== "Property") continue;
        const key = propertyKey(prop);
        if (!key) continue;
        const cond = evalCondition(prop.value as ESTree.Node, ctx);
        if (cond === false) continue;
        const found = extractStrokeWidthFromClasses(key, mode);
        if (found.kind !== "missing") {
          result = cond === "unknown" ? DYNAMIC : found;
        }
      }
      return result;
    }
    case "CallExpression": {
      const callee = expr.callee;
      const name = callee.type === "Identifier" ? callee.name : callee.type === "MemberExpression" && callee.property.type === "Identifier" ? callee.property.name : null;
      if (name && ctx.callees.includes(name) && name !== "cva" && name !== "tv") {
        let result: StrokeLookup = MISSING;
        for (const arg of expr.arguments) {
          if (arg.type === "SpreadElement") continue;
          result = mergeStroke(result, evalClassExpr(arg as ESTree.Node, ctx, mode));
        }
        return result;
      }
      if (callee.type === "Identifier") {
        const target = resolveIdentifierTarget(callee.name, ctx);
        if (!target || ctx.seen.has(target.node)) return MISSING;
        ctx.seen.add(target.node);
        const innerCtx: HostDeclEvalContext = { ...ctx, module: target.module, depth: ctx.depth + 1 };
        const unwrapped = unwrapExpr(target.node);
        if (
          unwrapped.type === "CallExpression" &&
          unwrapped.callee.type === "Identifier" &&
          (unwrapped.callee.name === "cva" || unwrapped.callee.name === "tv")
        ) {
          return evalCvaOrTvCall(unwrapped, expr.arguments, innerCtx, mode);
        }
      }
      return MISSING;
    }
    case "Identifier": {
      const target = resolveIdentifierTarget(expr.name, ctx);
      if (!target || ctx.seen.has(target.node)) return MISSING;
      ctx.seen.add(target.node);
      return evalClassExpr(target.node, { ...ctx, module: target.module, depth: ctx.depth + 1 }, mode);
    }
    case "MemberExpression": {
      if (expr.object.type !== "Identifier") return MISSING;
      const objName = expr.object.name;
      const keyLookup: StrokeLookup = !expr.computed && expr.property.type === "Identifier"
        ? { kind: "static", value: expr.property.name }
        : resolvePropExprValue(expr.property as ESTree.Node, ctx);

      // CSS module lookup (`styles.button`)
      const cssFile = ctx.cssModules.get(objName);
      if (cssFile && keyLookup.kind === "static") {
        const sheet = loadSheet(cssFile);
        const rules = sheet?.byClass.get(keyLookup.value);
        if (rules) return extractStrokeWidthFromSheetRules(rules, mode);
        return MISSING;
      }

      // Local/imported object map (`sizeClasses[size]`)
      const target = resolveIdentifierTarget(objName, ctx);
      if (!target || ctx.seen.has(target.node)) return MISSING;
      const targetObj = unwrapExpr(target.node);
      if (targetObj.type !== "ObjectExpression") return MISSING;
      ctx.seen.add(target.node);
      const innerCtx: HostDeclEvalContext = { ...ctx, module: target.module, depth: ctx.depth + 1 };
      if (keyLookup.kind === "static") {
        const branch = getObjectProperty(targetObj, keyLookup.value);
        return branch ? evalClassExpr(branch, innerCtx, mode) : MISSING;
      }
      if (keyLookup.kind === "dynamic") {
        let branchStroke: StrokeLookup | null = null;
        for (const prop of targetObj.properties) {
          if (prop.type !== "Property") continue;
          const s = evalClassExpr(prop.value as ESTree.Node, innerCtx, mode);
          if (branchStroke === null) branchStroke = s;
          else if (branchStroke.kind !== s.kind || (s.kind === "static" && branchStroke.kind === "static" && s.value !== branchStroke.value)) {
            return DYNAMIC;
          }
        }
        return branchStroke ?? MISSING;
      }
      return MISSING;
    }
    default:
      return MISSING;
  }
}

function evalInlineStrokeExpr(node: ESTree.Node, ctx: HostDeclEvalContext): StrokeLookup {
  const expr = unwrapExpr(node);
  if (expr.type === "ConditionalExpression") {
    const cond = evalCondition(expr.test as ESTree.Node, ctx);
    if (cond === true) return evalInlineStrokeExpr(expr.consequent as ESTree.Node, ctx);
    if (cond === false) return evalInlineStrokeExpr(expr.alternate as ESTree.Node, ctx);
    return DYNAMIC;
  }
  return readStrokeExpr(expr);
}

/** Walk a component body to find host SVG stroke-width classes and optional icon-prop rendering. */
function walkComponentBody(
  node: ESTree.Node | null | undefined,
  ctx: HostDeclEvalContext,
  iconPropName: string | null,
  state: { hostStroke: StrokeLookup; iconPropStroke: StrokeLookup; rootTagName: string | null },
) {
  if (!node || typeof node !== "object") return;

  if (node.type === "JSXOpeningElement") {
    const name = node.name;
    if (name.type === "JSXIdentifier") {
      const tag = name.name;
      const code = tag.charCodeAt(0);
      if (state.rootTagName === null && code >= 97 && code <= 122) {
        state.rootTagName = tag;
      }
      // Check if this JSX element renders the icon prop (e.g. `<IconStart strokeWidth={1.5} />`)
      if (iconPropName && ctx.localToProp.get(tag) === iconPropName) {
        for (const attr of node.attributes) {
          if (attr.type !== "JSXAttribute" || attr.name.type !== "JSXIdentifier") continue;
          const attrName = attr.name.name;
          if ((attrName === "strokeWidth" || attrName === "stroke-width") && attr.value) {
            const val =
              attr.value.type === "Literal"
                ? readStrokeExpr(attr.value as ESTree.Node)
                : attr.value.type === "JSXExpressionContainer"
                  ? evalInlineStrokeExpr(attr.value.expression as ESTree.Node, ctx)
                  : MISSING;
            state.iconPropStroke = mergeStroke(state.iconPropStroke, val);
          } else if (DEFAULT_ATTRIBUTES.includes(attrName) && attr.value) {
            const val =
              attr.value.type === "Literal" && typeof attr.value.value === "string"
                ? extractStrokeWidthFromClasses(attr.value.value, "icon")
                : attr.value.type === "JSXExpressionContainer"
                  ? evalClassExpr(attr.value.expression as ESTree.Node, ctx, "icon")
                  : MISSING;
            state.iconPropStroke = mergeStroke(state.iconPropStroke, val);
          }
        }
      }
    }

    // Check host `className` / `class` for `[&_svg]:stroke-*` or CSS module SVG rules
    for (const attr of node.attributes) {
      if (attr.type !== "JSXAttribute" || attr.name.type !== "JSXIdentifier") continue;
      if (!DEFAULT_ATTRIBUTES.includes(attr.name.name)) continue;
      if (!attr.value) continue;
      const val =
        attr.value.type === "Literal" && typeof attr.value.value === "string"
          ? extractStrokeWidthFromClasses(attr.value.value, "host")
          : attr.value.type === "JSXExpressionContainer"
            ? evalClassExpr(attr.value.expression as ESTree.Node, ctx, "host")
            : MISSING;
      state.hostStroke = mergeStroke(state.hostStroke, val);
    }
  }

  // Don't descend into nested function declarations/expressions (other helper components/callbacks).
  if (
    node.type === "FunctionDeclaration" ||
    node.type === "FunctionExpression" ||
    node.type === "ArrowFunctionExpression"
  ) {
    return;
  }

  for (const key of Object.keys(node)) {
    if (key === "parent" || key === "loc" || key === "range" || key === "start" || key === "end") continue;
    const child = (node as unknown as Record<string, unknown>)[key];
    if (Array.isArray(child)) {
      for (const item of child) {
        if (item && typeof item === "object" && "type" in item) {
          walkComponentBody(item as ESTree.Node, ctx, iconPropName, state);
        }
      }
    } else if (child && typeof child === "object" && "type" in child) {
      walkComponentBody(child as ESTree.Node, ctx, iconPropName, state);
    }
  }
}

/**
 * Inspect a host component's declaration (same file or imported across files) to determine whether it
 * sets `stroke-width` on descendant `<svg>` elements (via `[&_svg]:stroke-*`, `cva`/`tv`, object maps,
 * CSS modules) or passes `strokeWidth` directly when rendering an icon prop (`iconStart={Icon}`).
 */
export function extractStrokeWidthFromHostDeclaration(
  current: ParsedModule,
  localName: string,
  hostProps: Map<string, StrokeLookup>,
  iconPropName: string | null,
  settings: ResolveSettings,
  callees: string[] = DEFAULT_CALLEES,
): HostDeclarationStrokeResult {
  const found = findDeclaration(current, localName, settings);
  if (!found) return { strokeWidth: MISSING, rootTagName: null };

  const fn = unwrapComponentFunction(found.node);
  if (!fn || !fn.body) return { strokeWidth: MISSING, rootTagName: null };

  const props = new Map<string, StrokeLookup>(hostProps);
  const localToProp = new Map<string, string>();
  let propsParam: string | null = null;

  const firstParam = fn.params[0] as ESTree.Node | undefined;
  if (firstParam) {
    const param = firstParam.type === "AssignmentPattern" ? (firstParam.left as ESTree.Node) : firstParam;
    if (param.type === "Identifier") {
      propsParam = param.name;
    } else if (param.type === "ObjectPattern") {
      for (const prop of param.properties) {
        if (prop.type !== "Property") continue;
        const propName =
          prop.key.type === "Identifier" && !prop.computed
            ? prop.key.name
            : prop.key.type === "Literal" && (typeof prop.key.value === "string" || typeof prop.key.value === "number")
              ? String(prop.key.value)
              : null;
        if (!propName) continue;
        const value = prop.value as ESTree.Node;
        if (value.type === "Identifier") {
          localToProp.set(value.name, propName);
        } else if (value.type === "AssignmentPattern" && value.left.type === "Identifier") {
          localToProp.set(value.left.name, propName);
          if (!props.has(propName) || props.get(propName)?.kind === "missing") {
            const defVal = readStaticLiteral(value.right as ESTree.Node);
            if (defVal.kind === "static") props.set(propName, defVal);
          }
        }
      }
    }
  }

  const ctx: HostDeclEvalContext = {
    module: found.module,
    settings,
    callees,
    props,
    localToProp,
    propsParam,
    cssModules: cssModuleImportsOf(found.module, settings),
    seen: new Set(),
    depth: 0,
  };

  const state: { hostStroke: StrokeLookup; iconPropStroke: StrokeLookup; rootTagName: string | null } = {
    hostStroke: MISSING,
    iconPropStroke: MISSING,
    rootTagName: null,
  };

  walkComponentBody(fn.body as ESTree.Node, ctx, iconPropName, state);

  // Direct prop passed to `<IconStart strokeWidth={...} />` takes precedence over `[&_svg]:stroke-*` on host.
  const strokeWidth = state.iconPropStroke.kind !== "missing" ? state.iconPropStroke : state.hostStroke;
  return { strokeWidth, rootTagName: state.rootTagName };
}
