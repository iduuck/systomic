import { globSync, readFileSync, statSync } from "node:fs";
import path from "node:path";
import type { Context, ESTree } from "@oxlint/plugins";
import postcss, { type AtRule, type ChildNode, type Container, type Declaration, type Root, type Rule } from "postcss";
import postcssScss from "postcss-scss";
import { type ClassToken, classLiteralsOfAttribute, currentModule, resolveSettings, splitClasses } from "./classes.ts";
import { packageRoot, resolveImport } from "./modules.ts";
import { toCamelCase } from "./styles.ts";

/**
 * Stylesheets behind class names: CSS modules (`styles.menu`), stylesheets imported for their side effects
 * (`import "./menu.css"`) and `settings.systomic.stylesheets`. Element rules use this to see declarations and
 * `@apply`'d utilities that don't appear in the JSX.
 */

export interface CssDeclaration {
  /** camelCase property, for example `transformOrigin`. */
  prop: string;
  value: string;
  /** Inside a pseudo-class, attribute selector, `@media`, `@starting-style` … (a state, not the base style). */
  conditional: boolean;
  /** Inside a conditional at-rule (`@media`, `@supports`, `@container`, `@starting-style`), before selector checks. */
  atRuleConditional?: boolean;
  /** Whether the CSS declaration carries `!important`. */
  important?: boolean;
  selector: string;
  file: string;
  line: number;
  /** Class that matched, and whether it came from a CSS module (`styles.menu`) or a global stylesheet. */
  className?: string;
  fromModule?: boolean;
  /** The PostCSS node, for reporting from Stylelint. */
  node?: Declaration;
  /** Inside `@utility` or `@layer`: below unlayered CSS in the cascade, like Tailwind's own utilities. */
  layered?: boolean;
  /** Source position: the offset in its stylesheet, then (in `ElementCss`) also the stylesheet's rank, for cascade order. */
  order?: number;
}

export interface SheetRule {
  selector: string;
  conditional: boolean;
  /** Inside `@utility` or `@layer`. */
  layered: boolean;
  declarations: CssDeclaration[];
  /** Utilities from `@apply`. */
  applied: string[];
  /** Source offset of each `applied` utility's `@apply`, to order it against `declarations`. */
  appliedAt: number[];
  /** The `@apply` at-rules, for reporting from Stylelint. */
  applyNodes: AtRule[];
  line: number;
  /** The rule, or the `@utility` at-rule. */
  node: Rule | AtRule;
}

export interface Sheet {
  file: string;
  rules: SheetRule[];
  /** Class name (unescaped) to rules whose selector mentions it. */
  byClass: Map<string, SheetRule[]>;
  /** `@keyframes` name to declarations. */
  keyframes: Map<string, CssDeclaration[]>;
}

const CSS_MODULE = /\.module\.(css|scss)$/;
const STYLESHEET = /\.(css|scss)$/;
const sheetCache = new Map<string, { mtimeMs: number; sheet: Sheet | null }>();
const globCache = new Map<string, { files: string[]; checkedAt: number }>();
const GLOB_TTL_MS = 500;
const classPatternCache = new Map<string, RegExp>();

const EMPTY_ELEMENT_CSS: ElementCss = Object.freeze({
  declarations: [],
  applied: [],
  appliedFrom: [],
  selectors: [],
  keyframes: [],
  moduleClasses: [],
});

function classPattern(name: string): RegExp {
  let pattern = classPatternCache.get(name);
  if (!pattern) {
    pattern = new RegExp(`\\.${escapeRegExp(cssEscape(name))}(?![\\w-]|\\\\)`);
    classPatternCache.set(name, pattern);
  }
  return pattern;
}

function resolveGlob(root: string, pattern: string): string[] {
  const key = `${root}\0${pattern}`;
  const now = Date.now();
  const cached = globCache.get(key);
  if (cached && now - cached.checkedAt < GLOB_TTL_MS) return cached.files;
  const files = globSync(pattern, { cwd: root }).map((match) => path.resolve(root, match));
  globCache.set(key, { files, checkedAt: now });
  return files;
}

/** Tailwind v4 `@utility touch-hitbox { … }` as the class it defines (`.touch-hitbox`); `null` for functional utilities (`tab-*`). */
export function utilitySelector(atRule: AtRule): string | null {
  const name = atRule.params.trim();
  return /^[\w-]+$/.test(name) ? `.${name}` : null;
}

export function resolveSelector(rule: Rule): string {
  const parent = rule.parent as ChildNode | undefined;
  const utility = parent?.type === "atrule" && (parent as AtRule).name === "utility" ? utilitySelector(parent as AtRule) : null;
  if (utility) return rule.selector.split(",").map((part) => (part.includes("&") ? part.replaceAll("&", utility) : `${utility} ${part.trim()}`)).join(",");
  if (parent?.type !== "rule") return rule.selector;
  const parentSelector = resolveSelector(parent as Rule);
  return rule.selector
    .split(",")
    .map((part) => (part.includes("&") ? part.replaceAll("&", parentSelector) : `${parentSelector} ${part.trim()}`))
    .join(",");
}

/** Inside `@utility` or `@layer`, or a rule nested in one. */
export function insideLayer(node: ChildNode | AtRule): boolean {
  let current: Container | undefined = node.type === "atrule" && node.name === "utility" ? (node as AtRule) : (node.parent as Container | undefined);
  while (current && current.type !== "root") {
    if (current.type === "atrule" && /^(utility|layer)$/.test((current as AtRule).name)) return true;
    current = current.parent as Container | undefined;
  }
  return false;
}

export function insideConditionalAtRule(node: ChildNode): boolean {
  let current = node.parent as Container | undefined;
  while (current && current.type !== "root") {
    if (current.type === "atrule" && /^(media|supports|container|starting-style)$/.test((current as AtRule).name)) return true;
    current = current.parent as Container | undefined;
  }
  return false;
}

/** A rule (or `@utility`) with its own declarations and `@apply`'d utilities. */
function sheetRule(node: Rule | AtRule, selector: string, file: string): SheetRule {
  const conditional = insideConditionalAtRule(node);
  const layered = insideLayer(node);
  const line = node.source?.start?.line ?? 0;
  const entry: SheetRule = { selector, conditional, layered, declarations: [], applied: [], appliedAt: [], applyNodes: [], line, node };
  for (const child of node.nodes ?? []) {
    const offset = child.source?.start?.offset ?? 0;
    if (child.type === "decl") {
      entry.declarations.push({
        prop: toCamelCase(child.prop),
        value: child.value,
        conditional,
        atRuleConditional: conditional,
        important: child.important || undefined,
        selector,
        file,
        line: child.source?.start?.line ?? line,
        node: child,
        layered,
        order: offset,
      });
    } else if (child.type === "atrule" && child.name === "apply") {
      const utilities = child.params.split(/\s+/).filter(Boolean);
      entry.applied.push(...utilities);
      entry.appliedAt.push(...utilities.map(() => offset));
      entry.applyNodes.push(child);
    }
  }
  return entry;
}

/** Index a parsed stylesheet: flattened rules (nesting and `@utility` resolved), keyframes and rules by class name. */
export function indexSheet(root: Root, file: string): Sheet {
  const rules: SheetRule[] = [];
  const keyframes = new Map<string, CssDeclaration[]>();
  root.walkRules((rule) => {
    if (rule.parent?.type === "atrule" && (rule.parent as AtRule).name.endsWith("keyframes")) return;
    rules.push(sheetRule(rule, resolveSelector(rule), file));
  });
  root.walkAtRules("utility", (atRule) => {
    const selector = utilitySelector(atRule);
    if (selector) rules.push(sheetRule(atRule, selector, file));
  });
  // Source order, as in the cascade: `@utility` blocks between the rules around them.
  rules.sort((a, b) => (a.node.source?.start?.offset ?? 0) - (b.node.source?.start?.offset ?? 0));
  root.walkAtRules(/keyframes$/, (atRule) => {
    const declarations: CssDeclaration[] = [];
    atRule.walkDecls((decl) => {
      declarations.push({
        prop: toCamelCase(decl.prop),
        value: decl.value,
        conditional: true,
        selector: `@keyframes ${atRule.params}`,
        file,
        line: decl.source?.start?.line ?? 0,
        node: decl,
      });
    });
    keyframes.set(atRule.params.trim(), declarations);
  });
  const byClass = new Map<string, SheetRule[]>();
  for (const rule of rules) {
    for (const match of rule.selector.matchAll(/\.((?:\\.|[\w-])+)/g)) {
      const name = (match[1] as string).replace(/\\(.)/g, "$1");
      const list = byClass.get(name) ?? [];
      if (!list.includes(rule)) list.push(rule);
      byClass.set(name, list);
    }
  }
  return { file, rules, byClass, keyframes };
}

export function loadSheet(file: string): Sheet | null {
  let mtimeMs: number;
  try {
    mtimeMs = statSync(file).mtimeMs;
  } catch {
    return null;
  }
  const cached = sheetCache.get(file);
  if (cached?.mtimeMs === mtimeMs) return cached.sheet;

  let sheet: Sheet | null = null;
  try {
    const text = readFileSync(file, "utf8");
    const root = file.endsWith(".scss") ? postcssScss.parse(text, { from: file }) : postcss.parse(text, { from: file });
    sheet = indexSheet(root, file);
  } catch {
    sheet = null;
  }
  sheetCache.set(file, { mtimeMs, sheet });
  return sheet;
}

function escapeRegExp(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/** Escape a class name the way it appears in a selector (`md:p-2` to `md\:p-2`). */
function cssEscape(name: string): string {
  return name.replace(/[^\w-]/g, (char) => `\\${char}`);
}

/**
 * What a selector styles for a class, for each part of a selector list: the element itself (`.knob` to `"base"`)
 * or its pseudo-element (`.knob::after` to `"after"`). Parts that style something else, like a state or a
 * descendant, are left out, so `.knob::after, .knob::before` to `["after", "before"]` and `.knob:hover` to `[]`.
 */
export function classTargets(selector: string, className: string): ("base" | "after" | "before")[] {
  const name = `.${cssEscape(className)}`;
  const targets = new Set<"base" | "after" | "before">();
  for (const part of selector.split(",")) {
    const trimmed = part.trim();
    if (trimmed === name) targets.add("base");
    else if (trimmed.startsWith(name)) {
      const pseudo = /^::?(after|before)$/.exec(trimmed.slice(name.length))?.[1];
      if (pseudo) targets.add(pseudo as "after" | "before");
    }
  }
  return [...targets];
}

/** What the stylesheets say about an element. */
export interface ElementCss {
  declarations: CssDeclaration[];
  /** `@apply`'d utilities, parsed like classes in JSX. */
  applied: ClassToken[];
  /**
   * Same, with the class they were applied in, the rule's selector, whether it sits in `@media` etc., and the
   * source position (`order`, comparable with `declarations`), so `@apply` and declarations replay in cascade order.
   */
  appliedFrom: { token: ClassToken; className: string; fromModule: boolean; selector: string; conditional: boolean; layered: boolean; order: number }[];
  selectors: string[];
  /** Declarations of `@keyframes` used by `animation` / `animation-name` on the element. */
  keyframes: CssDeclaration[];
  /** CSS module references by class name, for messages (`styles.menu`). */
  moduleClasses: { name: string; node: ESTree.Node }[];
}

const lookupByModule = new WeakMap<object, Map<string, CssLookup>>();

/** Per-file lookup. Create once per linted file (or share via `CssLookup.for(context)`). */
export class CssLookup {
  /** Local import name to CSS module file. */
  private readonly modules = new Map<string, string>();
  /** Global stylesheets for this file. */
  private readonly globals: string[] = [];
  /** Stylesheet to cascade rank: `settings.systomic.stylesheets` (app-wide, loaded first), then imports in source order. */
  private readonly ranks = new Map<string, number>();
  private readonly context: Context;
  private loaded = false;
  private _hasDataSide = false;
  private readonly sheets = new Map<string, Sheet | null>();
  /** Class name to global sheets that define a rule mentioning it. */
  private readonly globalByClass = new Map<string, Sheet[]>();

  /** Shared per-file `CssLookup`, reused across rules linting the same file. */
  static for(context: Context): CssLookup {
    const module = currentModule(context);
    const stylesheets = (resolveSettings(context) as { stylesheets?: string[] }).stylesheets;
    const key = stylesheets && stylesheets.length > 0 ? stylesheets.join("\0") : "";
    let byKey = lookupByModule.get(module);
    let lookup = byKey?.get(key);
    if (!lookup) {
      lookup = new CssLookup(context);
      if (!byKey) {
        byKey = new Map();
        lookupByModule.set(module, byKey);
      }
      byKey.set(key, lookup);
    }
    return lookup;
  }

  constructor(context: Context) {
    this.context = context;
    const module = currentModule(context);
    const settings = resolveSettings(context);
    const imported = new Set<string>();
    const moduleFiles = new Set<string>();
    const globalSet = new Set<string>();
    for (const statement of module.program.body) {
      if (statement.type !== "ImportDeclaration") continue;
      const source = statement.source.value;
      if (!STYLESHEET.test(source)) continue;
      const file = resolveImport(context.filename, source, settings);
      if (!file) continue;
      imported.add(file);
      const local = statement.specifiers.find((specifier) => specifier.type !== "ImportSpecifier")?.local.name;
      if (CSS_MODULE.test(source) && local) {
        this.modules.set(local, file);
        moduleFiles.add(file);
      } else if (!globalSet.has(file)) {
        globalSet.add(file);
        this.globals.push(file);
      }
    }
    const stylesheets = (settings as { stylesheets?: string[] }).stylesheets ?? [];
    if (stylesheets.length > 0) {
      const root = packageRoot(path.dirname(context.filename));
      for (const pattern of stylesheets) {
        for (const file of resolveGlob(root, pattern)) {
          // Read each stylesheet once, even when it's both imported and configured.
          if (!globalSet.has(file) && !moduleFiles.has(file)) {
            globalSet.add(file);
            this.globals.push(file);
          }
        }
      }
    }
    for (const file of this.globals) {
      if (!imported.has(file) && !this.ranks.has(file)) this.ranks.set(file, this.ranks.size);
    }
    for (const file of imported) {
      if (!this.ranks.has(file)) this.ranks.set(file, this.ranks.size);
    }
  }

  get isEmpty(): boolean {
    return this.modules.size === 0 && this.globals.length === 0;
  }

  /** Loaded global stylesheets (`settings.systomic.stylesheets` and side-effect CSS imports), in cascade order. */
  globalSheets(): Sheet[] {
    if (this.globals.length === 0) return [];
    this.ensureLoaded();
    const sorted = [...this.globals].sort((a, b) => (this.ranks.get(a) ?? 0) - (this.ranks.get(b) ?? 0));
    const out: Sheet[] = [];
    for (const file of sorted) {
      const sheet = this.sheets.get(file);
      if (sheet) out.push(sheet);
    }
    return out;
  }

  /** Whether any stylesheet for this file mentions `data-side` (in a selector or `@apply`). */
  get hasDataSide(): boolean {
    if (this.isEmpty) return false;
    this.ensureLoaded();
    return this._hasDataSide;
  }

  private scanDataSide(sheet: Sheet) {
    if (this._hasDataSide) return;
    for (const rule of sheet.rules) {
      if (rule.selector.includes("data-side") || rule.applied.some((u) => u.includes("side"))) {
        this._hasDataSide = true;
        return;
      }
    }
  }

  private ensureLoaded() {
    if (this.loaded) return;
    this.loaded = true;
    for (const file of this.modules.values()) {
      if (!this.sheets.has(file)) {
        const sheet = loadSheet(file);
        this.sheets.set(file, sheet);
        if (sheet) this.scanDataSide(sheet);
      }
    }
    for (const file of this.globals) {
      let sheet = this.sheets.get(file);
      if (sheet === undefined) {
        sheet = loadSheet(file);
        this.sheets.set(file, sheet);
      }
      if (!sheet) continue;
      this.scanDataSide(sheet);
      for (const name of sheet.byClass.keys()) {
        let list = this.globalByClass.get(name);
        if (!list) {
          list = [];
          this.globalByClass.set(name, list);
        }
        list.push(sheet);
      }
    }
  }

  /** CSS-module classes referenced in an expression: `styles.menu`, `styles["menu"]`, inside `cn()` etc. */
  private moduleRefs(node: ESTree.Node | null | undefined, out: { file: string; name: string; node: ESTree.Node }[] = []) {
    if (!node) return out;
    switch (node.type) {
      case "MemberExpression": {
        if (node.object.type !== "Identifier") break;
        const file = this.modules.get(node.object.name);
        if (!file) break;
        const name =
          !node.computed && node.property.type === "Identifier"
            ? node.property.name
            : node.property.type === "Literal"
              ? String(node.property.value)
              : null;
        if (name) out.push({ file, name, node });
        break;
      }
      case "CallExpression":
        for (const arg of node.arguments) this.moduleRefs(arg as ESTree.Node, out);
        break;
      case "ConditionalExpression":
        this.moduleRefs(node.consequent, out);
        this.moduleRefs(node.alternate, out);
        break;
      case "LogicalExpression":
        this.moduleRefs(node.left, out);
        this.moduleRefs(node.right, out);
        break;
      case "ArrayExpression":
        for (const element of node.elements) this.moduleRefs(element as ESTree.Node | null, out);
        break;
      case "TemplateLiteral":
        for (const expression of node.expressions) this.moduleRefs(expression, out);
        break;
      case "ParenthesizedExpression":
      case "TSAsExpression":
      case "TSNonNullExpression":
        this.moduleRefs(node.expression, out);
        break;
      default:
        break;
    }
    return out;
  }

  /** Stylesheet facts for an element, from its class attributes. */
  ofElement(opening: ESTree.JSXOpeningElement, classAttributes: string[], callees: string[]): ElementCss {
    if (this.isEmpty || opening.attributes.length === 0) return EMPTY_ELEMENT_CSS;
    this.ensureLoaded();
    const hasModules = this.modules.size > 0;
    const hasGlobals = this.globalByClass.size > 0;
    if (!hasModules && !hasGlobals) return EMPTY_ELEMENT_CSS;

    const lookups: { sheet: Sheet; name: string; fromModule: boolean }[] = [];
    let moduleClasses: { name: string; node: ESTree.Node }[] | null = null;

    for (const attribute of opening.attributes) {
      if (attribute.type !== "JSXAttribute" || attribute.name.type !== "JSXIdentifier") continue;
      if (!classAttributes.includes(attribute.name.name)) continue;
      if (hasModules && attribute.value?.type === "JSXExpressionContainer") {
        for (const ref of this.moduleRefs(attribute.value.expression as ESTree.Node)) {
          const sheet = this.sheets.get(ref.file);
          if (sheet) lookups.push({ sheet, name: ref.name, fromModule: true });
          (moduleClasses ??= []).push({ name: ref.name, node: ref.node });
        }
      }
      if (hasGlobals) {
        for (const literal of classLiteralsOfAttribute(this.context, attribute, callees)) {
          for (const token of splitClasses(literal.value)) {
            const matchingSheets = this.globalByClass.get(token.raw);
            if (!matchingSheets) continue;
            for (const sheet of matchingSheets) lookups.push({ sheet, name: token.raw, fromModule: false });
          }
        }
      }
    }

    if (lookups.length === 0 && !moduleClasses) return EMPTY_ELEMENT_CSS;

    const result: ElementCss = {
      declarations: [],
      applied: [],
      appliedFrom: [],
      selectors: [],
      keyframes: [],
      moduleClasses: moduleClasses ?? [],
    };
    const animationNames = new Set<string>();
    /** Cascade order: the stylesheet's rank, then the source position within it. */
    const order = (file: string, offset: number) => (this.ranks.get(file) ?? this.ranks.size) * 2 ** 32 + offset;
    for (const { sheet, name, fromModule } of lookups) {
      const rules = sheet.byClass.get(name);
      if (!rules) continue;
      const pattern = classPattern(name);
      const exact = `.${cssEscape(name)}`;
      for (const rule of rules) {
        const parts = rule.selector.split(",").filter((part) => pattern.test(part));
        if (parts.length === 0) continue;
        // A state: anything after the class (pseudo, attribute, other class) or an ancestor in the selector.
        const conditional = rule.conditional || parts.every((part) => part.trim() !== exact);
        for (const part of parts) result.selectors.push(part.trim());
        for (const declaration of rule.declarations) {
          result.declarations.push({
            ...declaration,
            conditional: declaration.conditional || conditional,
            atRuleConditional: declaration.conditional,
            className: name,
            fromModule,
            order: order(sheet.file, declaration.order ?? 0),
          });
          if (declaration.prop === "animationName" || declaration.prop === "animation") {
            for (const word of declaration.value.split(/[\s,]+/)) animationNames.add(word);
          }
        }
        for (const [index, utility] of rule.applied.entries()) {
          const token = splitClasses(utility)[0] as ClassToken;
          result.applied.push(token);
          const position = order(sheet.file, rule.appliedAt[index] ?? 0);
          result.appliedFrom.push({ token, className: name, fromModule, selector: rule.selector, conditional: rule.conditional, layered: rule.layered, order: position });
        }
      }
    }
    if (animationNames.size > 0) {
      // Keyframes may live in a different stylesheet from the rule referencing them.
      for (const sheet of this.sheets.values()) {
        if (!sheet) continue;
        for (const name of animationNames) {
          const kf = sheet.keyframes.get(name);
          if (kf) result.keyframes.push(...kf);
        }
      }
    }
    return result;
  }
}
