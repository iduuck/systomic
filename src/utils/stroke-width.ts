import type { Context, ESTree } from "@oxlint/plugins";
import {
  type ClassToken,
  currentModule,
  DEFAULT_ATTRIBUTES,
  DEFAULT_CALLEES,
  resolveSettings,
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
import { DEFAULT_STYLE_ATTRIBUTES, isStylexProps, propertyKey, type StyleResolver } from "./styles.ts";

export type StrokeLookup = { kind: "missing" } | { kind: "dynamic" } | { kind: "static"; value: string };

const MISSING: StrokeLookup = { kind: "missing" };
const DYNAMIC: StrokeLookup = { kind: "dynamic" };

const STROKE_WIDTH_NUM = /^((?:\d+(?:\.\d+)?|\.\d+))(?:px)?$/;
const STROKE_UTILITY = /^stroke-((?:\d+(?:\.\d+)?|\.\d+))$/;
const STROKE_ARBITRARY = /^stroke-\[(?:(length|number):)?(.+)\]$/;
const STROKE_PROP_ARBITRARY = /^\[stroke-width:(.+)\]$/;

const TAILWIND_SVG_HOST_VARIANT = /^\[&(?:_|>|\s*>\s*)svg(?:(?:_|>|\s*>\s*)(?:\*|path)|:not\([^)]*\))*\]$/i;
const TAILWIND_ICON_DIRECT_VARIANT = /^\[&(?:_|>|\s*>\s*)(?:svg|path)(?:(?:_|>|\s*>\s*)(?:\*|path)|:not\([^)]*\))*\]$/i;
const CSS_SVG_TARGET = /(?:^|[\s>+~])svg(?::not\([^)]*\))?(?:\s*(?:>\s*)?(?:\*|path))?$/i;
const STATE_PSEUDO = /:(?:hover|focus|focus-visible|focus-within|active|disabled|checked|selected|visited|target)\b/i;
const CSS_MODULE_SPEC = /\.module\.(css|scss)$/;

/** Normalize a numeric stroke-width value (`1.5`, `".5"`, `"1.5px"`, `"2.0"` -> `"1.5"`, `"0.5"`, `"2"`). */
export function normalizeStrokeWidth(raw: string): string | null {
  const match = STROKE_WIDTH_NUM.exec(raw.trim());
  if (!match) return null;
  const num = Number(match[1]);
  return Number.isFinite(num) ? String(num) : null;
}

/** Parse a Tailwind stroke-width utility (`stroke-2`, `stroke-[1.5]`, `stroke-[.5]`, `[stroke-width:1.5]`). Ignores stroke colors. */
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
  if (variant === "*" || variant === "**" || variant === "[&_*]" || variant === "[&>*]") return true;
  if (!variant.startsWith("[") || !variant.endsWith("]") || STATE_PSEUDO.test(variant)) return false;
  return TAILWIND_SVG_HOST_VARIANT.test(variant);
}

function isIconDirectVariant(variant: string): boolean {
  if (variant === "*" || variant === "**" || variant === "[&_*]" || variant === "[&>*]") return true;
  if (!variant.startsWith("[") || !variant.endsWith("]") || STATE_PSEUDO.test(variant)) return false;
  return TAILWIND_ICON_DIRECT_VARIANT.test(variant);
}

function tokenMatchesMode(token: ClassToken, mode: "icon" | "host"): boolean {
  if (mode === "icon") return token.variants.length === 0 || token.variants.every(isIconDirectVariant);
  return token.variants.length > 0 && token.variants.every(isSvgHostVariant);
}

/** Extract the effective stroke-width from a space-separated Tailwind class string. */
export function extractStrokeWidthFromClasses(classText: string, mode: "icon" | "host"): StrokeLookup {
  let result: StrokeLookup = MISSING;
  const tokens = splitClasses(classText);
  for (let i = 0; i < tokens.length; i++) {
    const token = tokens[i]!;
    if (!tokenMatchesMode(token, mode)) continue;
    const parsed = parseStrokeWidthUtility(token.utility);
    if (parsed !== null) result = parsed === "dynamic" ? DYNAMIC : { kind: "static", value: parsed };
  }
  return result;
}

// ---------------------------------------------------------------------------
// CSS selector matching & cascade ordering
// ---------------------------------------------------------------------------

interface CssCandidate {
  stroke: StrokeLookup;
  important: boolean;
  layered: boolean;
  specificity: number;
  order: number;
}

function selectorSpecificity(selector: string): number {
  const cleaned = selector.replace(/:not\(([^)]*)\)/g, " $1 ");
  const ids = (cleaned.match(/#[\w-]+/g) ?? []).length;
  const classes = (cleaned.match(/\.[\w-]+|\[[^\]]+\]|:(?!not\b)[\w-]+/g) ?? []).length;
  const tags = (cleaned.match(/(?:^|[\s>+~])([a-zA-Z][\w-]*)/g) ?? []).length;
  return ids * 10000 + classes * 100 + tags;
}

function matchingSvgSelectorSpecificity(selector: string): number | null {
  let best: number | null = null;
  for (const part of selector.split(",")) {
    const trimmed = part.trim();
    if (!trimmed || STATE_PSEUDO.test(trimmed)) continue;
    if (!CSS_SVG_TARGET.test(trimmed)) continue;
    const spec = selectorSpecificity(trimmed);
    if (best === null || spec > best) best = spec;
  }
  return best;
}

function matchingGlobalSvgSpecificity(selector: string, hostTagName: string | null): number | null {
  let best: number | null = null;
  const escapedTag = hostTagName ? hostTagName.replace(/[.*+?^${}()|[\]\\]/g, "\\$&") : null;
  const tagRegex = escapedTag ? new RegExp(`^${escapedTag}\\s*(?:>\\s*)?svg(?:\\s*(?:>\\s*)?(?:\\*|path))?$`, "i") : null;

  for (const part of selector.split(",")) {
    const trimmed = part.trim();
    if (!trimmed || STATE_PSEUDO.test(trimmed)) continue;
    const matches =
      /^(?:(?::root|html|body)\s*(?:>\s*)?)?svg(?:\s*(?:>\s*)?(?:\*|path))?$/i.test(trimmed) ||
      (tagRegex !== null && tagRegex.test(trimmed));
    if (!matches) continue;
    const spec = selectorSpecificity(trimmed);
    if (best === null || spec > best) best = spec;
  }
  return best;
}

function compareCandidates(a: CssCandidate, b: CssCandidate): number {
  if (a.important !== b.important) return a.important ? 1 : -1;
  if (a.layered !== b.layered) {
    // Normal: unlayered beats layered; !important: layered beats unlayered (CSS Cascade 5).
    return a.important ? (a.layered ? 1 : -1) : a.layered ? -1 : 1;
  }
  if (a.specificity !== b.specificity) return a.specificity - b.specificity;
  return a.order - b.order;
}

function pickCssWinner(candidates: CssCandidate[]): StrokeLookup {
  if (candidates.length === 0) return MISSING;
  let best = candidates[0]!;
  for (let i = 1; i < candidates.length; i++) {
    if (compareCandidates(candidates[i]!, best) >= 0) best = candidates[i]!;
  }
  return best.stroke;
}

function parseCssStrokeValue(value: string): { stroke: StrokeLookup; important: boolean } {
  const important = /\s*!important\s*$/i.test(value);
  const cleaned = value.replace(/\s*!important\s*$/i, "").trim();
  if (cleaned.includes("var(") || cleaned.includes("calc(")) return { stroke: DYNAMIC, important };
  const norm = normalizeStrokeWidth(cleaned);
  return { stroke: norm !== null ? { kind: "static", value: norm } : MISSING, important };
}

function cssEscapeClass(name: string): string {
  return name.replace(/[^\w-]/g, (ch) => `\\${ch}`);
}

function matchingIconClassSelectorSpecificity(selector: string, className: string): number | null {
  const exact = `.${cssEscapeClass(className)}`;
  let best: number | null = null;
  for (const part of selector.split(",")) {
    const trimmed = part.trim();
    if (!trimmed || STATE_PSEUDO.test(trimmed)) continue;
    const withoutSvg = /^svg(?=\.)/i.test(trimmed) ? trimmed.slice(3) : trimmed;
    if (!withoutSvg.startsWith(exact)) continue;
    const rest = withoutSvg.slice(exact.length);
    const isExact = rest === "";
    const isDescendant = /^[\s>]/.test(rest) && (CSS_SVG_TARGET.test(trimmed) || /(?:[\s>])(?:\*|path)$/i.test(trimmed));
    if (!isExact && !isDescendant) continue;
    const spec = selectorSpecificity(trimmed);
    if (best === null || spec > best) best = spec;
  }
  return best;
}

function extractStrokeWidthFromSheetRules(
  rules: Sheet["rules"],
  mode: "icon" | "host",
  className?: string,
  baseOrder = 0,
): StrokeLookup {
  const candidates: CssCandidate[] = [];
  for (const rule of rules) {
    if (rule.conditional) continue;
    const svgSpec = matchingSvgSelectorSpecificity(rule.selector);
    const isSvgSelector = svgSpec !== null;

    let baseSpec: number;
    if (mode === "icon" && className) {
      const iconSpec = matchingIconClassSelectorSpecificity(rule.selector, className);
      if (iconSpec === null) continue;
      baseSpec = iconSpec;
    } else {
      baseSpec = svgSpec ?? selectorSpecificity(rule.selector);
    }

    if (mode === "host" && !isSvgSelector) {
      // Only `@apply [&_svg]:stroke-*` on the host class rule itself counts.
      for (let i = 0; i < rule.applied.length; i++) {
        const token = splitClasses(rule.applied[i]!)[0];
        if (!token || !tokenMatchesMode(token, "host")) continue;
        const parsed = parseStrokeWidthUtility(token.utility);
        if (parsed === null) continue;
        candidates.push({
          stroke: parsed === "dynamic" ? DYNAMIC : { kind: "static", value: parsed },
          important: token.important,
          layered: rule.layered,
          specificity: baseSpec,
          order: baseOrder + (rule.appliedAt[i] ?? 0),
        });
      }
      continue;
    }

    for (const decl of rule.declarations) {
      if (decl.prop !== "strokeWidth") continue;
      const { stroke, important } = parseCssStrokeValue(decl.value);
      if (stroke.kind === "missing") continue;
      candidates.push({
        stroke,
        important: Boolean(decl.important) || important,
        layered: rule.layered,
        specificity: baseSpec,
        order: baseOrder + (decl.order ?? 0),
      });
    }
    for (let i = 0; i < rule.applied.length; i++) {
      const token = splitClasses(rule.applied[i]!)[0];
      if (!token) continue;
      const applyMode = mode === "host" && !isSvgSelector ? "host" : "icon";
      if (!tokenMatchesMode(token, applyMode)) continue;
      const parsed = parseStrokeWidthUtility(token.utility);
      if (parsed === null) continue;
      candidates.push({
        stroke: parsed === "dynamic" ? DYNAMIC : { kind: "static", value: parsed },
        important: token.important,
        layered: rule.layered,
        specificity: baseSpec,
        order: baseOrder + (rule.appliedAt[i] ?? 0),
      });
    }
  }
  return pickCssWinner(candidates);
}

// ---------------------------------------------------------------------------
// AST / Expression helpers
// ---------------------------------------------------------------------------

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
    return { kind: "static", value: norm ?? String(expr.value) };
  }
  if (expr.type === "TemplateLiteral" && expr.expressions.length === 0) {
    const raw = expr.quasis[0]?.value.cooked ?? "";
    const norm = normalizeStrokeWidth(raw);
    return { kind: "static", value: norm ?? raw };
  }
  return DYNAMIC;
}

function sameStroke(a: StrokeLookup, b: StrokeLookup): boolean {
  if (a.kind !== b.kind) return false;
  return a.kind !== "static" || (b.kind === "static" && a.value === b.value);
}

function combineBranches(a: StrokeLookup, b: StrokeLookup): StrokeLookup {
  if (sameStroke(a, b)) return a;
  if (a.kind === "missing" && b.kind === "missing") return MISSING;
  return DYNAMIC;
}

function mergeStroke(current: StrokeLookup, next: StrokeLookup): StrokeLookup {
  return next.kind === "missing" ? current : next;
}

function getObjectProperty(obj: ESTree.ObjectExpression, name: string): ESTree.Node | null {
  for (const prop of obj.properties) {
    if (prop.type === "Property" && propertyKey(prop) === name) return prop.value as ESTree.Node;
  }
  return null;
}

/** Evaluate a style object / expression without flattening inactive branches or ignoring spreads. */
function evalStyleExpr(node: ESTree.Node | null | undefined, styleResolver: StyleResolver): StrokeLookup {
  if (!node) return MISSING;
  const expr = unwrapExpr(node);
  switch (expr.type) {
    case "ObjectExpression": {
      let result: StrokeLookup = MISSING;
      for (const prop of expr.properties) {
        if (prop.type === "SpreadElement") {
          const spreadVal = evalStyleExpr(prop.argument as ESTree.Node, styleResolver);
          // An unknown spread after a static strokeWidth can override it.
          result = spreadVal.kind === "missing" ? DYNAMIC : spreadVal;
          continue;
        }
        const key = propertyKey(prop);
        if (key !== "strokeWidth" && key !== "stroke-width") continue;
        const val = unwrapExpr(prop.value as ESTree.Node);
        if (val.type === "ObjectExpression") {
          // StyleX conditional map (`{ default: 1.5, ":hover": 2 }`): only read `default`.
          const def = getObjectProperty(val, "default");
          result = def ? readStrokeExpr(def) : MISSING;
        } else {
          result = readStrokeExpr(val);
        }
      }
      return result;
    }
    case "ConditionalExpression": {
      const test = unwrapExpr(expr.test as ESTree.Node);
      if (test.type === "Literal") {
        return test.value
          ? evalStyleExpr(expr.consequent as ESTree.Node, styleResolver)
          : evalStyleExpr(expr.alternate as ESTree.Node, styleResolver);
      }
      return combineBranches(
        evalStyleExpr(expr.consequent as ESTree.Node, styleResolver),
        evalStyleExpr(expr.alternate as ESTree.Node, styleResolver),
      );
    }
    case "LogicalExpression": {
      if (expr.operator === "&&") {
        const left = unwrapExpr(expr.left as ESTree.Node);
        if (left.type === "Literal") return left.value ? evalStyleExpr(expr.right as ESTree.Node, styleResolver) : MISSING;
        const right = evalStyleExpr(expr.right as ESTree.Node, styleResolver);
        return right.kind === "missing" ? MISSING : DYNAMIC;
      }
      const left = evalStyleExpr(expr.left as ESTree.Node, styleResolver);
      const right = evalStyleExpr(expr.right as ESTree.Node, styleResolver);
      return combineBranches(left, right);
    }
    case "ArrayExpression": {
      let result: StrokeLookup = MISSING;
      for (const el of expr.elements) {
        if (!el) continue;
        if (el.type === "SpreadElement") {
          result = DYNAMIC;
          continue;
        }
        result = mergeStroke(result, evalStyleExpr(el as ESTree.Node, styleResolver));
      }
      return result;
    }
    case "CallExpression": {
      if (styleResolver.usesStylex && isStylexProps(expr, styleResolver.imports)) {
        let result: StrokeLookup = MISSING;
        for (const arg of expr.arguments) {
          if (arg.type === "SpreadElement") {
            result = DYNAMIC;
            continue;
          }
          result = mergeStroke(result, evalStyleExpr(arg as ESTree.Node, styleResolver));
        }
        return result;
      }
      return DYNAMIC;
    }
    case "MemberExpression": {
      if (styleResolver.usesStylex) {
        const objs = styleResolver.objectsOf(expr);
        if (objs.length === 1) return evalStyleExpr(objs[0], styleResolver);
        if (objs.length > 1) {
          let first = evalStyleExpr(objs[0], styleResolver);
          for (let i = 1; i < objs.length; i++) first = combineBranches(first, evalStyleExpr(objs[i], styleResolver));
          return first;
        }
      }
      return DYNAMIC;
    }
    case "Literal":
      return MISSING;
    case "Identifier":
      return expr.name === "undefined" ? MISSING : DYNAMIC;
    case "UnaryExpression":
      return expr.operator === "void" ? MISSING : DYNAMIC;
    default:
      return DYNAMIC;
  }
}

// ---------------------------------------------------------------------------
// Unified condition-aware class expression evaluator
// ---------------------------------------------------------------------------

interface EvalContext {
  module: ParsedModule;
  settings: ResolveSettings;
  callees: string[];
  props: Map<string, StrokeLookup>;
  hostHasSpread: boolean;
  localToProp: Map<string, string>;
  propsParam: string | null;
  localConsts: Map<string, ESTree.Node>;
  cssModules: Map<string, string>;
  seen: ReadonlySet<ESTree.Node>;
  depth: number;
}

const cssModulesCache = new WeakMap<ParsedModule, Map<string, string>>();

function cssModuleImportsOf(module: ParsedModule, settings: ResolveSettings): Map<string, string> {
  const cached = cssModulesCache.get(module);
  if (cached) return cached;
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
  cssModulesCache.set(module, map);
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

function lookupHostProp(propName: string, ctx: EvalContext): StrokeLookup {
  const found = ctx.props.get(propName);
  if (found && found.kind !== "missing") return found;
  return ctx.hostHasSpread ? DYNAMIC : MISSING;
}

function resolvePropExprValue(node: ESTree.Node, ctx: EvalContext): StrokeLookup {
  const expr = unwrapExpr(node);
  if (expr.type === "Identifier") {
    const propName = ctx.localToProp.get(expr.name);
    if (propName) return lookupHostProp(propName, ctx);
    return DYNAMIC;
  }
  if (
    expr.type === "MemberExpression" &&
    !expr.computed &&
    expr.object.type === "Identifier" &&
    expr.object.name === ctx.propsParam &&
    expr.property.type === "Identifier"
  ) {
    return lookupHostProp(expr.property.name, ctx);
  }
  return readStaticLiteral(expr);
}

function evalCondition(node: ESTree.Node, ctx: EvalContext): boolean | "unknown" {
  const expr = unwrapExpr(node);
  if (expr.type === "Literal" && !("regex" in expr)) return Boolean(expr.value);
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
    const val = lookupHostProp(ctx.localToProp.get(expr.name)!, ctx);
    if (val.kind === "missing") return false;
    if (val.kind === "static") return val.value !== "false" && val.value !== "0" && val.value !== "";
    return "unknown";
  }
  return "unknown";
}

function resolveIdentifierTarget(
  name: string,
  ctx: EvalContext,
): { node: ESTree.Node; module: ParsedModule; isLocalConst: boolean } | null {
  const localConst = ctx.localConsts.get(name);
  if (localConst) return { node: localConst, module: ctx.module, isLocalConst: true };

  const found = findLocal(ctx.module, name) ?? findImported(ctx.module, name, ctx.settings);
  if (!found) return null;
  if (found.node.type === "VariableDeclarator" && found.node.init) {
    return { node: found.node.init as ESTree.Node, module: found.module, isLocalConst: false };
  }
  return null;
}

function childContext(ctx: EvalContext, targetNode: ESTree.Node, targetModule: ParsedModule, isLocalConst: boolean): EvalContext {
  const seen = new Set(ctx.seen);
  seen.add(targetNode);
  const switched = targetModule !== ctx.module;
  return {
    ...ctx,
    module: targetModule,
    localConsts: switched || !isLocalConst ? new Map() : ctx.localConsts,
    cssModules: switched ? cssModuleImportsOf(targetModule, ctx.settings) : ctx.cssModules,
    seen,
    depth: ctx.depth + 1,
  };
}

function evalCvaOrTvCall(
  calleeDef: ESTree.CallExpression,
  callArgs: ESTree.CallExpression["arguments"],
  ctx: EvalContext,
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

  const passedVariants = new Map<string, StrokeLookup>();
  const firstCallArg = callArgs[0] ? unwrapExpr(callArgs[0] as ESTree.Node) : null;
  if (firstCallArg?.type === "ObjectExpression") {
    for (const prop of firstCallArg.properties) {
      if (prop.type !== "Property") continue;
      const key = propertyKey(prop);
      if (key) passedVariants.set(key, resolvePropExprValue(prop.value as ESTree.Node, ctx));
    }
  }

  const defaultsNode = getObjectProperty(configObj, "defaultVariants");
  const defaultsObj =
    defaultsNode && unwrapExpr(defaultsNode).type === "ObjectExpression"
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

      let activeVal = passedVariants.get(variantKey) ?? (ctx.hostHasSpread ? DYNAMIC : MISSING);
      if (activeVal.kind === "missing" && defaultsObj) {
        const defVal = getObjectProperty(defaultsObj, variantKey);
        if (defVal) activeVal = readStaticLiteral(defVal);
      }

      if (activeVal.kind === "static") {
        const branch = getObjectProperty(branchMap, activeVal.value);
        if (branch) result = mergeStroke(result, evalClassExpr(branch, ctx, mode));
      } else if (activeVal.kind === "dynamic") {
        let combined: StrokeLookup | null = null;
        for (const entry of branchMap.properties) {
          if (entry.type !== "Property") continue;
          const s = evalClassExpr(entry.value as ESTree.Node, ctx, mode);
          combined = combined === null ? s : combineBranches(combined, s);
        }
        if (combined && combined.kind !== "missing") result = mergeStroke(result, combined);
      }
    }
  }

  return result;
}

/** Check if a class expression is statically known to evaluate to a non-empty value (for `||` / `??`). */
function isStaticallyNonEmptyString(node: ESTree.Node, ctx: EvalContext): boolean | "unknown" {
  const expr = unwrapExpr(node);
  if (expr.type === "Literal") return typeof expr.value === "string" ? expr.value.length > 0 : Boolean(expr.value);
  if (expr.type === "MemberExpression" && expr.object.type === "Identifier") {
    const key =
      !expr.computed && expr.property.type === "Identifier"
        ? ({ kind: "static", value: expr.property.name } as const)
        : resolvePropExprValue(expr.property as ESTree.Node, ctx);
    if (key.kind !== "static") return "unknown";
    const target = resolveIdentifierTarget(expr.object.name, ctx);
    if (!target || ctx.seen.has(target.node)) return "unknown";
    const targetObj = unwrapExpr(target.node);
    if (targetObj.type !== "ObjectExpression") return "unknown";
    const branch = getObjectProperty(targetObj, key.value);
    if (!branch) return false;
    return isStaticallyNonEmptyString(branch, childContext(ctx, target.node, target.module, target.isLocalConst));
  }
  return "unknown";
}

function evalClassExpr(node: ESTree.Node, ctx: EvalContext, mode: "icon" | "host"): StrokeLookup {
  if (ctx.depth > 8) return MISSING;
  const expr = unwrapExpr(node);
  switch (expr.type) {
    case "Literal":
      return typeof expr.value === "string" ? extractStrokeWidthFromClasses(expr.value, mode) : MISSING;
    case "TemplateLiteral": {
      let result: StrokeLookup = MISSING;
      for (let i = 0; i < expr.quasis.length; i++) {
        result = mergeStroke(result, extractStrokeWidthFromClasses(expr.quasis[i]!.value.cooked ?? expr.quasis[i]!.value.raw, mode));
        const inner = expr.expressions[i];
        if (inner) result = mergeStroke(result, evalClassExpr(inner as ESTree.Node, ctx, mode));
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
      return combineBranches(
        evalClassExpr(expr.consequent as ESTree.Node, ctx, mode),
        evalClassExpr(expr.alternate as ESTree.Node, ctx, mode),
      );
    }
    case "LogicalExpression": {
      if (expr.operator === "&&") {
        const cond = evalCondition(expr.left as ESTree.Node, ctx);
        if (cond === false) return MISSING;
        if (cond === true) return evalClassExpr(expr.right as ESTree.Node, ctx, mode);
        const right = evalClassExpr(expr.right as ESTree.Node, ctx, mode);
        return right.kind === "missing" ? MISSING : DYNAMIC;
      }
      // `||` and `??`: right-hand side is a fallback only when left is empty/nullish.
      const left = evalClassExpr(expr.left as ESTree.Node, ctx, mode);
      const leftNonEmpty = left.kind === "static" ? true : isStaticallyNonEmptyString(expr.left as ESTree.Node, ctx);
      if (leftNonEmpty === true) return left;
      const right = evalClassExpr(expr.right as ESTree.Node, ctx, mode);
      if (leftNonEmpty === false) return right;
      return combineBranches(left, right);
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
        if (found.kind !== "missing") result = cond === "unknown" ? DYNAMIC : found;
      }
      return result;
    }
    case "CallExpression": {
      const callee = expr.callee;
      const name =
        callee.type === "Identifier"
          ? callee.name
          : callee.type === "MemberExpression" && callee.property.type === "Identifier"
            ? callee.property.name
            : null;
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
        const unwrapped = unwrapExpr(target.node);
        if (
          unwrapped.type === "CallExpression" &&
          unwrapped.callee.type === "Identifier" &&
          (unwrapped.callee.name === "cva" || unwrapped.callee.name === "tv")
        ) {
          return evalCvaOrTvCall(unwrapped, expr.arguments, childContext(ctx, target.node, target.module, target.isLocalConst), mode);
        }
      }
      return MISSING;
    }
    case "Identifier": {
      const target = resolveIdentifierTarget(expr.name, ctx);
      if (!target || ctx.seen.has(target.node)) return MISSING;
      return evalClassExpr(target.node, childContext(ctx, target.node, target.module, target.isLocalConst), mode);
    }
    case "MemberExpression": {
      if (expr.object.type !== "Identifier") return MISSING;
      const objName = expr.object.name;
      const keyLookup: StrokeLookup =
        !expr.computed && expr.property.type === "Identifier"
          ? { kind: "static", value: expr.property.name }
          : resolvePropExprValue(expr.property as ESTree.Node, ctx);

      const cssFile = ctx.cssModules.get(objName);
      if (cssFile && keyLookup.kind === "static") {
        const sheet = loadSheet(cssFile);
        const rules = sheet?.byClass.get(keyLookup.value);
        return rules ? extractStrokeWidthFromSheetRules(rules, mode, keyLookup.value) : MISSING;
      }

      const target = resolveIdentifierTarget(objName, ctx);
      if (!target || ctx.seen.has(target.node)) return MISSING;
      const targetObj = unwrapExpr(target.node);
      if (targetObj.type !== "ObjectExpression") return MISSING;
      const innerCtx = childContext(ctx, target.node, target.module, target.isLocalConst);
      if (keyLookup.kind === "static") {
        const branch = getObjectProperty(targetObj, keyLookup.value);
        return branch ? evalClassExpr(branch, innerCtx, mode) : MISSING;
      }
      if (keyLookup.kind === "dynamic") {
        let combined: StrokeLookup | null = null;
        for (const prop of targetObj.properties) {
          if (prop.type !== "Property") continue;
          const s = evalClassExpr(prop.value as ESTree.Node, innerCtx, mode);
          combined = combined === null ? s : combineBranches(combined, s);
        }
        return combined ?? MISSING;
      }
      return MISSING;
    }
    default:
      return MISSING;
  }
}

// ---------------------------------------------------------------------------
// Public API: Element, Global, and Host Declaration resolution
// ---------------------------------------------------------------------------

/**
 * Extract stroke-width from a JSX element in the currently linted file, respecting attribute spreads:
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
  let lastSpreadIndex = -1;
  for (let i = opening.attributes.length - 1; i >= 0; i--) {
    const attr = opening.attributes[i]!;
    if (attr.type === "JSXSpreadAttribute" && !isStylexProps(attr.argument as ESTree.Node, styleResolver.imports)) {
      lastSpreadIndex = i;
      break;
    }
  }

  const attrsAfterSpread: ESTree.JSXAttribute[] = [];
  const stylexSpreadsAfterSpread: ESTree.JSXSpreadAttribute[] = [];
  for (let i = lastSpreadIndex + 1; i < opening.attributes.length; i++) {
    const attr = opening.attributes[i]!;
    if (attr.type === "JSXAttribute") attrsAfterSpread.push(attr);
    else if (attr.type === "JSXSpreadAttribute" && isStylexProps(attr.argument as ESTree.Node, styleResolver.imports)) {
      stylexSpreadsAfterSpread.push(attr);
    }
  }

  const mod = currentModule(context);
  const settings = resolveSettings(context);
  const evalCtx: EvalContext = {
    module: mod,
    settings,
    callees,
    props: new Map(),
    hostHasSpread: false,
    localToProp: new Map(),
    propsParam: null,
    localConsts: new Map(),
    cssModules: cssModuleImportsOf(mod, settings),
    seen: new Set(),
    depth: 0,
  };

  // 1. Inline style / StyleX (icon mode only, including `{...stylex.props(...)}` spreads)
  if (mode === "icon") {
    let fromStyle: StrokeLookup = MISSING;
    for (let i = lastSpreadIndex + 1; i < opening.attributes.length; i++) {
      const attr = opening.attributes[i]!;
      if (attr.type === "JSXSpreadAttribute") {
        if (stylexSpreadsAfterSpread.includes(attr)) {
          fromStyle = mergeStroke(fromStyle, evalStyleExpr(attr.argument as ESTree.Node, styleResolver));
        }
        continue;
      }
      if (attr.name.type !== "JSXIdentifier" || !styleAttributes.includes(attr.name.name)) continue;
      if (attr.value?.type === "JSXExpressionContainer") {
        fromStyle = mergeStroke(fromStyle, evalStyleExpr(attr.value.expression as ESTree.Node, styleResolver));
      }
    }
    if (fromStyle.kind !== "missing") return fromStyle;
  }

  // 2. Tailwind className / class (condition-aware)
  let fromClass: StrokeLookup = MISSING;
  for (const attr of attrsAfterSpread) {
    if (attr.name.type !== "JSXIdentifier" || !classAttributes.includes(attr.name.name)) continue;
    if (!attr.value) continue;
    if (attr.value.type === "Literal" && typeof attr.value.value === "string") {
      fromClass = mergeStroke(fromClass, extractStrokeWidthFromClasses(attr.value.value, mode));
    } else if (attr.value.type === "JSXExpressionContainer") {
      fromClass = mergeStroke(fromClass, evalClassExpr(attr.value.expression as ESTree.Node, evalCtx, mode));
    }
  }
  if (fromClass.kind !== "missing") return fromClass;

  // 3. CSS modules / global stylesheets matched by class on the element (only when no spread after className)
  if (!cssLookup.isEmpty && lastSpreadIndex === -1) {
    const elCss = cssLookup.ofElement(opening, classAttributes, callees);
    const candidates: CssCandidate[] = [];
    for (const decl of elCss.declarations) {
      if (decl.prop !== "strokeWidth" || decl.atRuleConditional) continue;
      const svgSpec = matchingSvgSelectorSpecificity(decl.selector);
      if (mode === "host" && svgSpec === null) continue;
      if (mode === "icon" && decl.conditional && svgSpec === null) continue;
      const { stroke, important } = parseCssStrokeValue(decl.value);
      if (stroke.kind === "missing") continue;
      candidates.push({
        stroke,
        important: Boolean(decl.important) || important,
        layered: Boolean(decl.layered),
        specificity: svgSpec ?? selectorSpecificity(decl.selector),
        order: decl.order ?? 0,
      });
    }
    for (const applied of elCss.appliedFrom) {
      if (applied.conditional) continue;
      const svgSpec = matchingSvgSelectorSpecificity(applied.selector);
      const applyMode = mode === "host" && svgSpec !== null ? "icon" : mode;
      if (!tokenMatchesMode(applied.token, applyMode)) continue;
      const parsed = parseStrokeWidthUtility(applied.token.utility);
      if (parsed === null) continue;
      candidates.push({
        stroke: parsed === "dynamic" ? DYNAMIC : { kind: "static", value: parsed },
        important: applied.token.important,
        layered: applied.layered,
        specificity: svgSpec ?? selectorSpecificity(applied.selector),
        order: applied.order,
      });
    }
    const fromCss = pickCssWinner(candidates);
    if (fromCss.kind !== "missing") return fromCss;
  }

  // 4. Explicit JSX prop on icon (`strokeWidth={1.5}` / `stroke-width="1.5"`)
  if (mode === "icon") {
    let fromProp: StrokeLookup = MISSING;
    for (const attr of attrsAfterSpread) {
      if (attr.name.type !== "JSXIdentifier") continue;
      if (attr.name.name !== "strokeWidth" && attr.name.name !== "stroke-width") continue;
      if (!attr.value) continue;
      if (attr.value.type === "Literal") {
        fromProp = readStrokeExpr(attr.value as ESTree.Node);
      } else if (attr.value.type === "JSXExpressionContainer") {
        fromProp = readStrokeExpr(attr.value.expression as ESTree.Node);
      }
    }
    if (fromProp.kind !== "missing") return fromProp;
  }

  // Any spread on an icon element can supply or override `style`, `className`, or `strokeWidth`.
  if (mode === "icon" && lastSpreadIndex >= 0) return DYNAMIC;

  return MISSING;
}

/** Extract global stroke-width from global stylesheets (`svg { stroke-width: ... }`, `button svg { ... }`) or `defaultStrokeWidth`. */
export function extractGlobalStrokeWidth(
  cssLookup: CssLookup,
  hostTagName: string | null,
  defaultStrokeWidth: string | null,
): StrokeLookup {
  const candidates: CssCandidate[] = [];
  const sheets = cssLookup.globalSheets();
  for (let sheetRank = 0; sheetRank < sheets.length; sheetRank++) {
    const sheet = sheets[sheetRank]!;
    const rankBase = sheetRank * 2 ** 32;
    for (const rule of sheet.rules) {
      if (rule.conditional) continue;
      const spec = matchingGlobalSvgSpecificity(rule.selector, hostTagName);
      if (spec === null) continue;
      for (const decl of rule.declarations) {
        if (decl.prop !== "strokeWidth") continue;
        const { stroke, important } = parseCssStrokeValue(decl.value);
        if (stroke.kind === "missing") continue;
        candidates.push({
          stroke,
          important: Boolean(decl.important) || important,
          layered: rule.layered,
          specificity: spec,
          order: rankBase + (decl.order ?? 0),
        });
      }
      for (let i = 0; i < rule.applied.length; i++) {
        const token = splitClasses(rule.applied[i]!)[0];
        if (!token || !tokenMatchesMode(token, "icon")) continue;
        const parsed = parseStrokeWidthUtility(token.utility);
        if (parsed === null) continue;
        candidates.push({
          stroke: parsed === "dynamic" ? DYNAMIC : { kind: "static", value: parsed },
          important: token.important,
          layered: rule.layered,
          specificity: spec,
          order: rankBase + (rule.appliedAt[i] ?? 0),
        });
      }
    }
  }
  const fromGlobalCss = pickCssWinner(candidates);
  if (fromGlobalCss.kind !== "missing") return fromGlobalCss;

  if (defaultStrokeWidth !== null) {
    const norm = normalizeStrokeWidth(defaultStrokeWidth);
    return { kind: "static", value: norm ?? defaultStrokeWidth };
  }
  return MISSING;
}

// ---------------------------------------------------------------------------
// Host component declaration analysis (ancestor-aware)
// ---------------------------------------------------------------------------

export interface HostDeclarationStrokeResult {
  strokeWidth: StrokeLookup;
  /** Root HTML element rendered by the host (e.g. `"button"`), for matching global `button svg` CSS rules. */
  rootTagName: string | null;
}

function unwrapComponentFunction(node: ESTree.Node): ESTree.Function | ESTree.ArrowFunctionExpression | null {
  let current = unwrapExpr(node);
  if (current.type === "VariableDeclarator") {
    if (!current.init) return null;
    current = unwrapExpr(current.init as ESTree.Node);
  }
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

function evalInlineStrokeExpr(node: ESTree.Node, ctx: EvalContext): StrokeLookup {
  const expr = unwrapExpr(node);
  if (expr.type === "ConditionalExpression") {
    const cond = evalCondition(expr.test as ESTree.Node, ctx);
    if (cond === true) return evalInlineStrokeExpr(expr.consequent as ESTree.Node, ctx);
    if (cond === false) return evalInlineStrokeExpr(expr.alternate as ESTree.Node, ctx);
    return combineBranches(
      evalInlineStrokeExpr(expr.consequent as ESTree.Node, ctx),
      evalInlineStrokeExpr(expr.alternate as ESTree.Node, ctx),
    );
  }
  return readStrokeExpr(expr);
}

function openingHostStroke(opening: ESTree.JSXOpeningElement, ctx: EvalContext): StrokeLookup {
  let result: StrokeLookup = MISSING;
  for (const attr of opening.attributes) {
    if (attr.type !== "JSXAttribute" || attr.name.type !== "JSXIdentifier") continue;
    if (!DEFAULT_ATTRIBUTES.includes(attr.name.name) || !attr.value) continue;
    if (attr.value.type === "Literal" && typeof attr.value.value === "string") {
      result = mergeStroke(result, extractStrokeWidthFromClasses(attr.value.value, "host"));
    } else if (attr.value.type === "JSXExpressionContainer") {
      result = mergeStroke(result, evalClassExpr(attr.value.expression as ESTree.Node, ctx, "host"));
    }
  }
  return result;
}

function openingDirectIconStroke(opening: ESTree.JSXOpeningElement, ctx: EvalContext): StrokeLookup {
  let result: StrokeLookup = MISSING;
  for (const attr of opening.attributes) {
    if (attr.type !== "JSXAttribute" || attr.name.type !== "JSXIdentifier") continue;
    const name = attr.name.name;
    if ((name === "strokeWidth" || name === "stroke-width") && attr.value) {
      const val =
        attr.value.type === "Literal"
          ? readStrokeExpr(attr.value as ESTree.Node)
          : attr.value.type === "JSXExpressionContainer"
            ? evalInlineStrokeExpr(attr.value.expression as ESTree.Node, ctx)
            : MISSING;
      result = mergeStroke(result, val);
    } else if (DEFAULT_ATTRIBUTES.includes(name) && attr.value) {
      const val =
        attr.value.type === "Literal" && typeof attr.value.value === "string"
          ? extractStrokeWidthFromClasses(attr.value.value, "icon")
          : attr.value.type === "JSXExpressionContainer"
            ? evalClassExpr(attr.value.expression as ESTree.Node, ctx, "icon")
            : MISSING;
      result = mergeStroke(result, val);
    }
  }
  return result;
}

function isTargetPropRef(expr: ESTree.Node, targetProp: string, ctx: EvalContext): boolean {
  const node = unwrapExpr(expr);
  if (node.type === "Identifier") return ctx.localToProp.get(node.name) === targetProp;
  if (
    node.type === "MemberExpression" &&
    !node.computed &&
    node.object.type === "Identifier" &&
    node.object.name === ctx.propsParam &&
    node.property.type === "Identifier"
  ) {
    return node.property.name === targetProp;
  }
  return false;
}

interface JsxTargetMatch {
  found: boolean;
  stroke: StrokeLookup;
  rootTagName: string | null;
}

const NOT_FOUND: JsxTargetMatch = { found: false, stroke: MISSING, rootTagName: null };

function mergeJsxBranches(a: JsxTargetMatch, b: JsxTargetMatch): JsxTargetMatch {
  if (!a.found) return b;
  if (!b.found) return a;
  return {
    found: true,
    stroke: combineBranches(a.stroke, b.stroke),
    rootTagName: a.rootTagName ?? b.rootTagName,
  };
}

/**
 * Walk a JSX expression looking for where `targetProp` (`"children"` or an icon prop like `"iconStart"`)
 * is rendered. Only applies `[&_svg]:stroke-*` from elements that actually wrap the target.
 */
function findTargetInJsx(
  node: ESTree.Node | null | undefined,
  targetProp: string,
  inheritedStroke: StrokeLookup,
  ctx: EvalContext,
): JsxTargetMatch {
  if (!node) return NOT_FOUND;
  const expr = unwrapExpr(node);

  if (expr.type === "JSXElement") {
    const opening = expr.openingElement;
    let tagName: string | null = null;
    if (opening.name.type === "JSXIdentifier") {
      const tag = opening.name.name;
      const code = tag.charCodeAt(0);
      if (code >= 97 && code <= 122) tagName = tag;

      // Direct render of component-ref prop (`<IconStart strokeWidth={...} />`)
      if (targetProp !== "children" && ctx.localToProp.get(tag) === targetProp) {
        const direct = openingDirectIconStroke(opening, ctx);
        return { found: true, stroke: direct.kind !== "missing" ? direct : inheritedStroke, rootTagName: null };
      }
    }

    const ownHostStroke = openingHostStroke(opening, ctx);
    const nextInherited = mergeStroke(inheritedStroke, ownHostStroke);

    // Check if `{...props}` on this element forwards `children` (e.g. `<button {...props} />`)
    const hasPropsSpread = opening.attributes.some((a) => a.type === "JSXSpreadAttribute");

    // Search JSX attribute expressions (e.g. `<Layout icon={<IconStart strokeWidth={1.5} />} />`) and children
    let childResult: JsxTargetMatch = NOT_FOUND;
    for (const attr of opening.attributes) {
      if (attr.type !== "JSXAttribute" || attr.value?.type !== "JSXExpressionContainer") continue;
      if (attr.value.expression.type === "JSXEmptyExpression") continue;
      const hit = findTargetInJsx(attr.value.expression as ESTree.Node, targetProp, nextInherited, ctx);
      if (hit.found) childResult = childResult.found ? mergeJsxBranches(childResult, hit) : hit;
    }
    for (const child of expr.children) {
      let hit: JsxTargetMatch = NOT_FOUND;
      if (child.type === "JSXElement" || child.type === "JSXFragment") {
        hit = findTargetInJsx(child as ESTree.Node, targetProp, nextInherited, ctx);
      } else if (child.type === "JSXExpressionContainer" && child.expression.type !== "JSXEmptyExpression") {
        hit = findTargetInJsx(child.expression as ESTree.Node, targetProp, nextInherited, ctx);
      }
      if (hit.found) {
        childResult = childResult.found ? mergeJsxBranches(childResult, hit) : hit;
      }
    }
    if (childResult.found) {
      return { found: true, stroke: childResult.stroke, rootTagName: tagName ?? childResult.rootTagName };
    }

    if (targetProp === "children" && hasPropsSpread && expr.children.length === 0) {
      return { found: true, stroke: nextInherited, rootTagName: tagName };
    }
    return NOT_FOUND;
  }

  if (expr.type === "JSXFragment") {
    let result: JsxTargetMatch = NOT_FOUND;
    for (const child of expr.children) {
      const inner = child.type === "JSXExpressionContainer" ? (child.expression as ESTree.Node) : (child as ESTree.Node);
      const hit = findTargetInJsx(inner, targetProp, inheritedStroke, ctx);
      if (hit.found) result = result.found ? mergeJsxBranches(result, hit) : hit;
    }
    return result;
  }

  if (isTargetPropRef(expr, targetProp, ctx)) {
    return { found: true, stroke: inheritedStroke, rootTagName: null };
  }

  // Follow local JSX variable references (`const content = <button className="...">{children}</button>; return content;`)
  if (expr.type === "Identifier" && ctx.depth < 8) {
    const localInit = ctx.localConsts.get(expr.name);
    if (localInit && !ctx.seen.has(localInit)) {
      return findTargetInJsx(localInit, targetProp, inheritedStroke, childContext(ctx, localInit, ctx.module, true));
    }
  }

  if (expr.type === "ConditionalExpression") {
    const cond = evalCondition(expr.test as ESTree.Node, ctx);
    if (cond === true) return findTargetInJsx(expr.consequent as ESTree.Node, targetProp, inheritedStroke, ctx);
    if (cond === false) return findTargetInJsx(expr.alternate as ESTree.Node, targetProp, inheritedStroke, ctx);
    return mergeJsxBranches(
      findTargetInJsx(expr.consequent as ESTree.Node, targetProp, inheritedStroke, ctx),
      findTargetInJsx(expr.alternate as ESTree.Node, targetProp, inheritedStroke, ctx),
    );
  }

  if (expr.type === "LogicalExpression") {
    if (expr.operator === "&&") {
      return findTargetInJsx(expr.right as ESTree.Node, targetProp, inheritedStroke, ctx);
    }
    return mergeJsxBranches(
      findTargetInJsx(expr.left as ESTree.Node, targetProp, inheritedStroke, ctx),
      findTargetInJsx(expr.right as ESTree.Node, targetProp, inheritedStroke, ctx),
    );
  }

  return NOT_FOUND;
}

function collectReturnExpressions(body: ESTree.Node, out: ESTree.Node[]) {
  if (body.type !== "BlockStatement") {
    out.push(body);
    return;
  }
  const visit = (stmt: ESTree.Node) => {
    if (stmt.type === "ReturnStatement") {
      if (stmt.argument) out.push(stmt.argument as ESTree.Node);
    } else if (stmt.type === "BlockStatement") {
      for (const s of stmt.body) visit(s as ESTree.Node);
    } else if (stmt.type === "IfStatement") {
      visit(stmt.consequent as ESTree.Node);
      if (stmt.alternate) visit(stmt.alternate as ESTree.Node);
    }
  };
  for (const stmt of body.body) visit(stmt as ESTree.Node);
}

/**
 * Inspect a host component's declaration (same file or imported across files) to determine whether
 * an ancestor of the rendered icon/children sets `stroke-width` (via `[&_svg]:stroke-*`, `cva`/`tv`,
 * local/module maps, CSS modules) or passes `strokeWidth` directly when rendering an icon prop.
 */
export function extractStrokeWidthFromHostDeclaration(
  current: ParsedModule,
  localName: string,
  hostProps: Map<string, StrokeLookup>,
  hostHasSpread: boolean,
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
          if (!hostHasSpread && (!props.has(propName) || props.get(propName)?.kind === "missing")) {
            const defVal = readStaticLiteral(value.right as ESTree.Node);
            if (defVal.kind === "static") props.set(propName, defVal);
          }
        }
      }
    }
  }

  // Collect local `const` declarations inside the component body (`const classes = "..."`).
  const localConsts = new Map<string, ESTree.Node>();
  if (fn.body.type === "BlockStatement") {
    for (const stmt of fn.body.body) {
      if (stmt.type !== "VariableDeclaration" || stmt.kind !== "const") continue;
      for (const decl of stmt.declarations) {
        if (decl.id.type === "Identifier" && decl.init) {
          localConsts.set(decl.id.name, decl.init as ESTree.Node);
        }
      }
    }
  }

  const ctx: EvalContext = {
    module: found.module,
    settings,
    callees,
    props,
    hostHasSpread,
    localToProp,
    propsParam,
    localConsts,
    cssModules: cssModuleImportsOf(found.module, settings),
    seen: new Set(),
    depth: 0,
  };

  const returns: ESTree.Node[] = [];
  collectReturnExpressions(fn.body as ESTree.Node, returns);

  const targetProp = iconPropName ?? "children";
  let result: JsxTargetMatch = NOT_FOUND;
  for (const ret of returns) {
    const hit = findTargetInJsx(ret, targetProp, MISSING, ctx);
    if (hit.found) result = result.found ? mergeJsxBranches(result, hit) : hit;
  }

  return { strokeWidth: result.stroke, rootTagName: result.rootTagName };
}
