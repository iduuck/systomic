import { defineRule, type ESTree } from "@oxlint/plugins";
import { currentModule, resolveSettings } from "../utils/classes.ts";
import { componentTagLines } from "../utils/components.ts";
import { CssLookup } from "../utils/css.ts";
import {
  compileSourceMatcher,
  DEFAULT_ICON_NAME_PATTERN,
  DEFAULT_ICON_SOURCES,
  globToRegExp,
  importBindings,
  resolveJsxName,
  type ResolvedJsxName,
} from "../utils/icons.ts";
import type { ParsedModule, ResolveSettings } from "../utils/modules.ts";
import {
  extractGlobalStrokeWidth,
  extractStrokeWidthFromElement,
  extractStrokeWidthFromHostDeclaration,
  normalizeStrokeWidth,
  type StrokeLookup,
} from "../utils/stroke-width.ts";
import { StyleResolver } from "../utils/styles.ts";

type PropPrimitive = string | number | boolean;
type PropConstraint = PropPrimitive | PropPrimitive[];

export interface IconMatcherConfig {
  /** Allowed icon names (exact or `*` glob), matched against the canonical/imported name. */
  names?: string[];
  /** Regex matched against the canonical icon name. */
  namePattern?: string;
  /** Allowed import specifiers (exact, `/*` prefix, or `*` glob). */
  sources?: string[];
  /** Required static prop values on the icon (e.g. `{ size: [16, "sm"], strokeWidth: 1.5 }`). */
  props?: Record<string, PropConstraint>;
  /** Optional host component props that must match for this matcher to apply (e.g. `{ size: "sm" }`). */
  when?: Record<string, PropConstraint>;
  /** Disallow all icons when this matcher's `when` condition matches. */
  none?: boolean;
}

export type ComponentIconPolicyConfig = "none" | "*" | null | IconMatcherConfig | IconMatcherConfig[];

interface Options {
  /** Modules that export icons. A trailing `*` matches any subpath. */
  iconSources?: string[];
  /** Regex for component names that count as icons, regardless of where they come from. */
  iconNamePattern?: string;
  /** Default props provided globally to icons (e.g. via an IconContext provider or global CSS, like `{ strokeWidth: 1.5 }`). */
  defaultProps?: Record<string, PropPrimitive>;
  /** Host component name (`"Button"`, `"Menu.Item"`) to its allowed icon policy. */
  components?: Record<string, ComponentIconPolicyConfig>;
}

const TAG = "@systomic-icons";

interface CompiledNameMatcher {
  exact: Set<string>;
  globs: Array<{ hasDot: boolean; regex: RegExp }>;
  raw: string[];
}

interface CompiledMatcher {
  names: CompiledNameMatcher | null;
  namePattern: { regex: RegExp; raw: string } | null;
  sources: { test: (source: string) => boolean; raw: string[] } | null;
  props: Map<string, Set<string>> | null;
  when: Map<string, Set<string>> | null;
  none: boolean;
  any: boolean;
}

type CompiledPolicy =
  | { kind: "none" }
  | { kind: "any" }
  | { kind: "matchers"; unconditional: CompiledMatcher[]; conditional: CompiledMatcher[] };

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

function hasNonEmptyJsxChildren(element: ESTree.JSXElement): boolean {
  for (const child of element.children) {
    if (child.type === "JSXText" && child.value.trim() === "") continue;
    if (child.type === "JSXExpressionContainer" && child.expression.type === "JSXEmptyExpression") continue;
    return true;
  }
  return false;
}

function collectPatternNames(pattern: ESTree.Node | null | undefined, out: Set<string>) {
  if (!pattern) return;
  switch (pattern.type) {
    case "Identifier":
      out.add(pattern.name);
      break;
    case "AssignmentPattern":
      collectPatternNames(pattern.left as ESTree.Node, out);
      break;
    case "RestElement":
      collectPatternNames(pattern.argument as ESTree.Node, out);
      break;
    case "ObjectPattern":
      for (const prop of pattern.properties) {
        if (prop.type === "RestElement") collectPatternNames(prop.argument as ESTree.Node, out);
        else collectPatternNames(prop.value as ESTree.Node, out);
      }
      break;
    case "ArrayPattern":
      for (const elem of pattern.elements) {
        if (elem) collectPatternNames(elem as ESTree.Node, out);
      }
      break;
    default:
      break;
  }
}

function resolveExpressionName(
  node: ESTree.Node,
  bindings: ReturnType<typeof importBindings>,
): ResolvedJsxName | null {
  if (node.type === "Identifier") {
    const binding = bindings.get(node.name);
    const canonical = binding && binding.imported !== "default" && binding.imported !== "*" ? binding.imported : node.name;
    return { local: node.name, canonical, root: node.name, source: binding?.source, leaf: canonical };
  }
  if (node.type === "MemberExpression" && !node.computed && node.property.type === "Identifier") {
    const obj = resolveExpressionName(node.object as ESTree.Node, bindings);
    if (!obj) return null;
    const prop = node.property.name;
    return {
      local: `${obj.local}.${prop}`,
      canonical: `${obj.canonical}.${prop}`,
      root: obj.root,
      source: obj.source,
      leaf: prop,
    };
  }
  return null;
}

/** Collect icon component references inside a JSX attribute expression (`icon={IconA}`, `icon={on ? IconA : IconB}`). */
function collectIconRefExpressions(expr: ESTree.Node, out: ESTree.Node[]) {
  const node = unwrap(expr);
  if (node.type === "Identifier" || node.type === "MemberExpression") {
    out.push(node);
    return;
  }
  if (node.type === "ConditionalExpression") {
    collectIconRefExpressions(node.consequent as ESTree.Node, out);
    collectIconRefExpressions(node.alternate as ESTree.Node, out);
    return;
  }
  if (node.type === "LogicalExpression") {
    collectIconRefExpressions(node.right as ESTree.Node, out);
    if (node.operator === "||" || node.operator === "??") {
      collectIconRefExpressions(node.left as ESTree.Node, out);
    }
  }
}

type PropLookup = { kind: "missing" } | { kind: "dynamic" } | { kind: "static"; value: string };

function readAttributeValue(attr: ESTree.JSXAttribute): PropLookup {
  const value = attr.value;
  if (!value) return { kind: "static", value: "true" };
  if (value.type === "Literal") return { kind: "static", value: String(value.value) };
  if (value.type !== "JSXExpressionContainer") return { kind: "dynamic" };
  const expr = unwrap(value.expression as ESTree.Node);
  if (expr.type === "Identifier" && expr.name === "undefined") return { kind: "missing" };
  if (expr.type === "UnaryExpression" && expr.operator === "void") return { kind: "missing" };
  if (expr.type === "Literal") {
    if ("regex" in expr) return { kind: "dynamic" };
    if (expr.value === null) return { kind: "missing" };
    return { kind: "static", value: String(expr.value) };
  }
  if (expr.type === "UnaryExpression" && expr.operator === "-" && expr.argument.type === "Literal" && typeof expr.argument.value === "number") {
    return { kind: "static", value: String(-expr.argument.value) };
  }
  if (expr.type === "TemplateLiteral" && expr.expressions.length === 0) {
    return { kind: "static", value: expr.quasis[0]?.value.cooked ?? "" };
  }
  return { kind: "dynamic" };
}

function getOpeningProps(opening: ESTree.JSXOpeningElement): { attrs: Map<string, PropLookup>; hasSpread: boolean } {
  const attrs = new Map<string, PropLookup>();
  let hasSpread = false;
  for (const attr of opening.attributes) {
    if (attr.type === "JSXSpreadAttribute") {
      hasSpread = true;
      // A later spread can override any earlier static attribute; keep only attributes written after it.
      attrs.clear();
      continue;
    }
    if (attr.name.type === "JSXIdentifier") {
      attrs.set(attr.name.name, readAttributeValue(attr));
    }
  }
  return { attrs, hasSpread };
}

function compilePropMap(record: Record<string, PropConstraint> | undefined): Map<string, Set<string>> | null {
  if (!record) return null;
  const map = new Map<string, Set<string>>();
  for (const [key, value] of Object.entries(record)) {
    const list = Array.isArray(value) ? value : [value];
    if (list.length > 0) {
      map.set(
        key,
        new Set(
          list.map((item) => {
            const raw = String(item);
            return key === "strokeWidth" ? (normalizeStrokeWidth(raw) ?? raw) : raw;
          }),
        ),
      );
    }
  }
  return map.size > 0 ? map : null;
}

function compileNameMatcher(names: string[] | undefined): CompiledNameMatcher | null {
  if (!names || names.length === 0) return null;
  const exact = new Set<string>();
  const globs: Array<{ hasDot: boolean; regex: RegExp }> = [];
  for (const name of names) {
    if (name.includes("*")) globs.push({ hasDot: name.includes("."), regex: globToRegExp(name) });
    else exact.add(name);
  }
  return { exact, globs, raw: names };
}

function compileMatcher(config: IconMatcherConfig & { any?: boolean }): CompiledMatcher | null {
  const names = compileNameMatcher(config.names);
  const namePattern = config.namePattern ? { regex: new RegExp(config.namePattern), raw: config.namePattern } : null;
  const sources = config.sources && config.sources.length > 0 ? { test: compileSourceMatcher(config.sources), raw: config.sources } : null;
  const props = compilePropMap(config.props);
  const when = compilePropMap(config.when);
  const none = config.none === true;
  const any = config.any === true;
  if (!none && !any && !names && !namePattern && !sources && !props) return null;
  return { names, namePattern, sources, props, when, none, any };
}

function compilePolicyConfig(config: ComponentIconPolicyConfig): CompiledPolicy | null {
  if (config === "none") return { kind: "none" };
  if (config === "*" || config === null) return { kind: "any" };
  const list = Array.isArray(config) ? config : [config];
  const unconditional: CompiledMatcher[] = [];
  const conditional: CompiledMatcher[] = [];
  for (const item of list) {
    const compiled = compileMatcher(item);
    if (!compiled) continue;
    if (compiled.when) conditional.push(compiled);
    else unconditional.push(compiled);
  }
  if (unconditional.length === 0 && conditional.length === 0) return null;
  return { kind: "matchers", unconditional, conditional };
}

/**
 * Parse `@systomic-icons` annotation lines into a compiled policy.
 * Each line is an OR-branch; tokens on one line are AND-combined:
 * - `none` / `*`
 * - `from:<specifier|specifier2>`
 * - `when:<prop>=<v1|v2>`
 * - `<prop>=<v1|v2>`
 * - `<Name>` or `<Glob>` (e.g. `*16Icon`, `Icons.*`)
 */
function parseAnnotationLines(lines: string[]): CompiledPolicy | null {
  const matchers: Array<IconMatcherConfig & { any?: boolean }> = [];

  for (const line of lines) {
    const tokens = line.split(/[\s,]+/).filter(Boolean);
    if (tokens.length === 0) continue;

    if (tokens.length === 1 && tokens[0] === "*") {
      matchers.push({ any: true });
      continue;
    }
    if (tokens.length === 1 && tokens[0] === "none") {
      matchers.push({ none: true });
      continue;
    }

    const matcher: IconMatcherConfig & { any?: boolean } = {};
    const names: string[] = [];
    const sources: string[] = [];
    const props: Record<string, PropConstraint> = {};
    const when: Record<string, PropConstraint> = {};
    let isNone = false;
    let isAny = false;

    for (const token of tokens) {
      if (token === "none") {
        isNone = true;
        continue;
      }
      if (token === "*") {
        isAny = true;
        continue;
      }
      if (token.startsWith("from:")) {
        const rest = token.slice(5);
        for (const part of rest.split("|").filter(Boolean)) sources.push(part);
        continue;
      }
      if (token.startsWith("when:")) {
        const rest = token.slice(5);
        const eq = rest.indexOf("=");
        if (eq > 0) {
          const prop = rest.slice(0, eq);
          const vals = rest.slice(eq + 1).split("|").filter(Boolean);
          if (vals.length > 0) when[prop] = vals;
        }
        continue;
      }
      const eq = token.indexOf("=");
      if (eq > 0) {
        const prop = token.slice(0, eq);
        const vals = token.slice(eq + 1).split("|").filter(Boolean);
        if (vals.length > 0) props[prop] = vals;
        continue;
      }
      for (const part of token.split("|").filter(Boolean)) names.push(part);
    }

    if (names.length > 0) matcher.names = names;
    if (sources.length > 0) matcher.sources = sources;
    if (Object.keys(props).length > 0) matcher.props = props;
    if (Object.keys(when).length > 0) matcher.when = when;
    if (isNone) matcher.none = true;
    if (isAny) matcher.any = true;
    matchers.push(matcher);
  }

  if (matchers.length === 0) return null;
  if (matchers.length === 1 && !matchers[0]!.when) {
    if (matchers[0]!.any) return { kind: "any" };
    if (matchers[0]!.none) return { kind: "none" };
  }
  return compilePolicyConfig(matchers);
}

function matchesIconName(matcher: CompiledNameMatcher, resolved: ResolvedJsxName): boolean {
  if (matcher.exact.has(resolved.canonical)) return true;
  if (resolved.canonical !== resolved.leaf && matcher.exact.has(resolved.leaf)) return true;
  for (let i = 0; i < matcher.globs.length; i++) {
    const glob = matcher.globs[i]!;
    if (glob.hasDot) {
      if (glob.regex.test(resolved.canonical)) return true;
    } else if (glob.regex.test(resolved.canonical) || glob.regex.test(resolved.leaf)) {
      return true;
    }
  }
  return false;
}

function matchesIconProps(
  required: Map<string, Set<string>>,
  opening: { attrs: Map<string, PropLookup>; hasSpread: boolean },
  resolveStrokeWidth: () => StrokeLookup,
  defaultProps: Map<string, string> | null,
): boolean {
  for (const [prop, allowed] of required) {
    if (prop === "strokeWidth") {
      const found = resolveStrokeWidth();
      if (found.kind === "missing") {
        if (opening.hasSpread) continue;
        return false;
      }
      if (found.kind === "dynamic") continue;
      if (!allowed.has(found.value)) return false;
      continue;
    }
    const found = opening.attrs.get(prop);
    if (!found || found.kind === "missing") {
      if (opening.hasSpread) continue;
      const fallback = defaultProps?.get(prop);
      if (fallback !== undefined && allowed.has(fallback)) continue;
      return false;
    }
    if (found.kind === "dynamic") continue;
    if (!allowed.has(found.value)) return false;
  }
  return true;
}

function matchesHostWhen(
  when: Map<string, Set<string>>,
  opening: { attrs: Map<string, PropLookup>; hasSpread: boolean },
): "match" | "mismatch" | "indeterminate" {
  let indeterminate = false;
  for (const [prop, allowed] of when) {
    const found = opening.attrs.get(prop);
    if (!found || found.kind === "missing") {
      if (opening.hasSpread) {
        indeterminate = true;
        continue;
      }
      return "mismatch";
    }
    if (found.kind === "dynamic") {
      indeterminate = true;
      continue;
    }
    if (!allowed.has(found.value)) return "mismatch";
  }
  return indeterminate ? "indeterminate" : "match";
}

function matchesIcon(
  matcher: CompiledMatcher,
  resolved: ResolvedJsxName,
  iconProps: { attrs: Map<string, PropLookup>; hasSpread: boolean },
  resolveStrokeWidth: () => StrokeLookup,
  defaultProps: Map<string, string> | null,
): boolean {
  if (matcher.none) return false;
  if (matcher.any) return true;
  if (matcher.names && !matchesIconName(matcher.names, resolved)) return false;
  if (matcher.namePattern && !matcher.namePattern.regex.test(resolved.canonical) && !matcher.namePattern.regex.test(resolved.leaf)) {
    return false;
  }
  if (matcher.sources && (resolved.source === undefined || !matcher.sources.test(resolved.source))) return false;
  if (matcher.props && !matchesIconProps(matcher.props, iconProps, resolveStrokeWidth, defaultProps)) return false;
  return true;
}

function describeMatcher(matcher: CompiledMatcher): string {
  if (matcher.none) return "none";
  const parts: string[] = [];
  if (matcher.names) parts.push(matcher.names.raw.map((n) => `\`${n}\``).join(", "));
  if (matcher.namePattern) parts.push(`matching \`/${matcher.namePattern.raw}/\``);
  if (matcher.sources) parts.push(`from ${matcher.sources.raw.map((s) => `\`${s}\``).join(" or ")}`);
  if (matcher.props) {
    const propsText = [...matcher.props.entries()]
      .map(([k, vals]) => `\`${k}\`=${[...vals].map((v) => `\`${v}\``).join(" | ")}`)
      .join(", ");
    parts.push(`with ${propsText}`);
  }
  return parts.join(" ");
}

function describeMatchers(matchers: CompiledMatcher[]): string {
  return matchers.map(describeMatcher).join("; or ");
}

const propConstraintSchema = {
  anyOf: [
    { type: "string" },
    { type: "number" },
    { type: "boolean" },
    { type: "array", items: { anyOf: [{ type: "string" }, { type: "number" }, { type: "boolean" }] } },
  ],
};

const matcherSchema = {
  type: "object",
  properties: {
    names: { type: "array", items: { type: "string" } },
    namePattern: { type: "string" },
    sources: { type: "array", items: { type: "string" } },
    props: { type: "object", additionalProperties: propConstraintSchema },
    when: { type: "object", additionalProperties: propConstraintSchema },
    none: { type: "boolean" },
  },
  additionalProperties: false,
};

export default defineRule({
  meta: {
    type: "problem",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/component-icons.md",
      description:
        "Restrict which icons may be rendered inside specific components, by icon name, props or import specifier, via `@systomic-icons` or the `components` option.",
    },
    messages: {
      notAllowed: "`<{{ icon }}>` is not allowed inside `<{{ component }}>`. Allowed: {{ allowed }}.",
      noneAllowed: "Icons are not allowed inside `<{{ component }}>`.",
    },
    schema: [
      {
        type: "object",
        properties: {
          iconSources: { type: "array", items: { type: "string" } },
          iconNamePattern: { type: "string" },
          defaultProps: {
            type: "object",
            additionalProperties: { anyOf: [{ type: "string" }, { type: "number" }, { type: "boolean" }] },
          },
          components: {
            type: "object",
            additionalProperties: {
              anyOf: [
                { enum: ["none", "*"] },
                { type: "null" },
                matcherSchema,
                { type: "array", items: matcherSchema },
              ],
            },
          },
        },
        additionalProperties: false,
      },
    ],
  },
  create(context) {
    const options = (context.options[0] ?? {}) as Options;
    const isIconSource = compileSourceMatcher(options.iconSources ?? DEFAULT_ICON_SOURCES);
    const iconNameRegex = new RegExp(options.iconNamePattern ?? DEFAULT_ICON_NAME_PATTERN);
    const settings: ResolveSettings = resolveSettings(context);
    const program = context.sourceCode.ast as unknown as ESTree.Program;
    const bindings = importBindings(program);
    let styleResolver: StyleResolver | null = null;
    let cssLookup: CssLookup | null = null;
    const getStyleResolver = () => (styleResolver ??= new StyleResolver(program));
    const getCssLookup = () => (cssLookup ??= CssLookup.for(context));

    let defaultProps: Map<string, string> | null = null;
    if (options.defaultProps) {
      defaultProps = new Map<string, string>();
      for (const [key, value] of Object.entries(options.defaultProps)) {
        const raw = String(value);
        defaultProps.set(key, key === "strokeWidth" ? (normalizeStrokeWidth(raw) ?? raw) : raw);
      }
      if (defaultProps.size === 0) defaultProps = null;
    }

    const configured = new Map<string, CompiledPolicy>();
    if (options.components) {
      for (const [key, value] of Object.entries(options.components)) {
        const compiled = compilePolicyConfig(value);
        if (compiled) configured.set(key, compiled);
      }
    }

    let module: ParsedModule | null = null;
    const current = () => (module ??= currentModule(context));
    const annotated = new Map<string, CompiledPolicy | null>();

    function policyForHost(host: ESTree.JSXElement): { policy: CompiledPolicy; label: string } | null {
      const name = host.openingElement.name;
      const resolved = resolveJsxName(name, bindings);
      const fromOptions = configured.get(resolved.canonical) ?? configured.get(resolved.local);
      if (fromOptions) return { policy: fromOptions, label: resolved.local };

      if (name.type !== "JSXIdentifier") return null;
      const local = name.name;
      const code = local.charCodeAt(0);
      if (code < 65 || code > 90) return null;

      if (!annotated.has(local)) {
        const tag = componentTagLines(current(), local, TAG, settings);
        annotated.set(local, tag ? parseAnnotationLines(tag.lines) : null);
      }
      const fromAnnotation = annotated.get(local);
      return fromAnnotation ? { policy: fromAnnotation, label: local } : null;
    }

    function isPotentialHost(name: ESTree.JSXElementName): boolean {
      if (name.type === "JSXIdentifier") {
        const code = name.name.charCodeAt(0);
        if (code >= 65 && code <= 90) return true;
        return configured.has(name.name);
      }
      if (name.type === "JSXMemberExpression") return true;
      return configured.has(`${name.namespace.name}:${name.name.name}`);
    }

    const paramStack: Set<string>[] = [];
    const localComponentStack: Set<string>[] = [];

    function isInStack(stack: Set<string>[], name: string | null): boolean {
      if (!name) return false;
      for (let i = stack.length - 1; i >= 0; i--) {
        if (stack[i]!.has(name)) return true;
      }
      return false;
    }

    function pushFunctionScope(fn: ESTree.Function | ESTree.ArrowFunctionExpression) {
      const params = new Set<string>();
      for (const param of fn.params) collectPatternNames(param as ESTree.Node, params);
      paramStack.push(params);

      const locals = new Set<string>();
      if (fn.body?.type === "BlockStatement") {
        for (const stmt of fn.body.body) {
          if ((stmt.type === "FunctionDeclaration" || stmt.type === "ClassDeclaration") && stmt.id?.name) {
            locals.add(stmt.id.name);
          } else if (stmt.type === "VariableDeclaration") {
            for (const decl of stmt.declarations) {
              if (!decl.init) continue;
              const init = unwrap(decl.init as ESTree.Node);
              if (init.type === "ArrowFunctionExpression" || init.type === "FunctionExpression") {
                collectPatternNames(decl.id as ESTree.Node, locals);
              }
            }
          }
        }
      }
      localComponentStack.push(locals);
    }

    function popFunctionScope() {
      paramStack.pop();
      localComponentStack.pop();
    }

    function recordDynamicLocal(node: ESTree.VariableDeclarator) {
      if (paramStack.length === 0 || !node.init) return;
      const init = unwrap(node.init as ESTree.Node);
      // Keep local component declarations (`const FooIcon = () => <svg />`) checkable.
      if (init.type === "ArrowFunctionExpression" || init.type === "FunctionExpression") return;
      collectPatternNames(node.id as ESTree.Node, paramStack[paramStack.length - 1]!);
    }

    function unshadow(resolved: ResolvedJsxName): ResolvedJsxName {
      if (!isInStack(localComponentStack, resolved.root)) return resolved;
      const dot = resolved.local.lastIndexOf(".");
      return {
        local: resolved.local,
        canonical: resolved.local,
        root: resolved.root,
        source: undefined,
        leaf: dot >= 0 ? resolved.local.slice(dot + 1) : resolved.local,
      };
    }

    function isIcon(resolved: ResolvedJsxName, element?: ESTree.JSXElement): boolean {
      if (configured.has(resolved.canonical) || configured.has(resolved.local)) return false;
      if (isInStack(paramStack, resolved.root)) return false;
      if (resolved.source !== undefined && isIconSource(resolved.source)) return true;
      // Wrapper components like `<IconSwap><Icon /></IconSwap>` aren't leaf icons.
      if (element && hasNonEmptyJsxChildren(element)) return false;
      if (!iconNameRegex.test(resolved.leaf) && !iconNameRegex.test(resolved.local)) return false;
      // Exclude annotated host components (e.g. a self-closing `<IconButton icon={...} />` carrying `@systomic-icons`).
      if (element && policyForHost(element) !== null) return false;
      return true;
    }

    const hostStack: ESTree.JSXElement[] = [];
    const emptyProps = { attrs: new Map<string, PropLookup>(), hasSpread: false };

    function checkIcon(
      reportNode: ESTree.Node,
      resolvedIcon: ResolvedJsxName,
      iconProps: { attrs: Map<string, PropLookup>; hasSpread: boolean },
      iconOpening: ESTree.JSXOpeningElement | null,
      attrInfo: { propName: string; ownerOpening: ESTree.JSXOpeningElement } | null,
    ) {
      for (let i = hostStack.length - 1; i >= 0; i--) {
        const host = hostStack[i]!;
        const entry = policyForHost(host);
        if (!entry) continue;

        const { policy, label } = entry;
        if (policy.kind === "any") return;
        if (policy.kind === "none") {
          context.report({ messageId: "noneAllowed", node: reportNode, data: { component: label } });
          return;
        }

        let hostPropsCache: { attrs: Map<string, PropLookup>; hasSpread: boolean } | null = null;
        const getHostProps = () => (hostPropsCache ??= getOpeningProps(host.openingElement));

        let active = policy.unconditional;
        if (policy.conditional.length > 0) {
          const hostProps = getHostProps();
          const matched: CompiledMatcher[] = [];
          for (const cond of policy.conditional) {
            const state = matchesHostWhen(cond.when!, hostProps);
            if (state === "indeterminate") return;
            if (state === "match") matched.push(cond);
          }
          if (matched.length > 0) active = matched;
        }

        if (active.length === 0) return;

        if (active.every((m) => m.none)) {
          context.report({ messageId: "noneAllowed", node: reportNode, data: { component: label } });
          return;
        }

        let resolvedStrokeWidth: StrokeLookup | undefined;
        const resolveStrokeWidth = (): StrokeLookup => {
          if (resolvedStrokeWidth !== undefined) return resolvedStrokeWidth;

          // 1. Icon usage (inline style, Tailwind className, CSS module/sheet, JSX strokeWidth prop, spread-aware)
          if (iconOpening) {
            const fromIcon = extractStrokeWidthFromElement(context, iconOpening, "icon", getStyleResolver(), getCssLookup());
            if (fromIcon.kind !== "missing") return (resolvedStrokeWidth = fromIcon);
          }

          // 2. Host call-site selector (`<Button className="[&_svg]:stroke-[1.5]">` or CSS module/sheet)
          const fromHostCallSite = extractStrokeWidthFromElement(context, host.openingElement, "host", getStyleResolver(), getCssLookup());
          if (fromHostCallSite.kind !== "missing") return (resolvedStrokeWidth = fromHostCallSite);

          // 3. Host component declaration (`Button.tsx` `[&_svg]:stroke-*`, `cva`/`tv`, CSS module, or `<IconStart strokeWidth={...} />`)
          let rootTagName: string | null = null;
          if (host.openingElement.name.type === "JSXIdentifier") {
            const hostLocal = host.openingElement.name.name;
            const code = hostLocal.charCodeAt(0);
            if (code >= 97 && code <= 122) {
              rootTagName = hostLocal;
            } else {
              const directIconPropName = attrInfo && attrInfo.ownerOpening === host.openingElement ? attrInfo.propName : null;
              const hostProps = getHostProps();
              const fromDecl = extractStrokeWidthFromHostDeclaration(
                current(),
                hostLocal,
                hostProps.attrs,
                hostProps.hasSpread,
                directIconPropName,
                settings,
              );
              rootTagName = fromDecl.rootTagName;
              if (fromDecl.strokeWidth.kind !== "missing") return (resolvedStrokeWidth = fromDecl.strokeWidth);
            }
          }

          // 4. Global stylesheets (`svg { stroke-width: ... }`, `button svg { ... }`) & `defaultProps.strokeWidth`
          return (resolvedStrokeWidth = extractGlobalStrokeWidth(
            getCssLookup(),
            rootTagName,
            defaultProps?.get("strokeWidth") ?? null,
          ));
        };

        for (let j = 0; j < active.length; j++) {
          if (matchesIcon(active[j]!, resolvedIcon, iconProps, resolveStrokeWidth, defaultProps)) return;
        }

        context.report({
          messageId: "notAllowed",
          node: reportNode,
          data: {
            icon: resolvedIcon.local,
            component: label,
            allowed: describeMatchers(active.filter((m) => !m.none)),
          },
        });
        return;
      }
    }

    return {
      FunctionDeclaration: pushFunctionScope,
      "FunctionDeclaration:exit": popFunctionScope,
      FunctionExpression: pushFunctionScope,
      "FunctionExpression:exit": popFunctionScope,
      ArrowFunctionExpression: pushFunctionScope,
      "ArrowFunctionExpression:exit": popFunctionScope,
      VariableDeclarator: recordDynamicLocal,
      JSXElement(node: ESTree.JSXElement) {
        if (hostStack.length > 0) {
          const resolved = unshadow(resolveJsxName(node.openingElement.name, bindings));
          if (isIcon(resolved, node)) {
            let attrInfo: { propName: string; ownerOpening: ESTree.JSXOpeningElement } | null = null;
            let cursor = node.parent as ESTree.Node | undefined;
            while (cursor && cursor.type !== "JSXElement") {
              if (cursor.type === "JSXAttribute") {
                const propName = cursor.name.type === "JSXIdentifier" ? cursor.name.name : null;
                const ownerOpening =
                  cursor.parent && (cursor.parent as ESTree.Node).type === "JSXOpeningElement"
                    ? (cursor.parent as ESTree.JSXOpeningElement)
                    : null;
                if (propName && ownerOpening) attrInfo = { propName, ownerOpening };
                break;
              }
              cursor = cursor.parent as ESTree.Node | undefined;
            }
            checkIcon(node.openingElement, resolved, getOpeningProps(node.openingElement), node.openingElement, attrInfo);
          }
        }
        if (isPotentialHost(node.openingElement.name)) {
          hostStack.push(node);
        }
      },
      JSXAttribute(node: ESTree.JSXAttribute) {
        if (hostStack.length === 0) return;
        if (node.value?.type !== "JSXExpressionContainer") return;
        const propName = node.name.type === "JSXIdentifier" ? node.name.name : null;
        const ownerOpening =
          node.parent && (node.parent as ESTree.Node).type === "JSXOpeningElement"
            ? (node.parent as ESTree.JSXOpeningElement)
            : null;
        const attrInfo = propName && ownerOpening ? { propName, ownerOpening } : null;
        const refs: ESTree.Node[] = [];
        collectIconRefExpressions(node.value.expression as ESTree.Node, refs);
        for (let i = 0; i < refs.length; i++) {
          const ref = refs[i]!;
          const raw = resolveExpressionName(ref, bindings);
          const resolved = raw ? unshadow(raw) : null;
          if (resolved && isIcon(resolved)) {
            checkIcon(ref, resolved, emptyProps, null, attrInfo);
          }
        }
      },
      "JSXElement:exit"(node: ESTree.JSXElement) {
        if (hostStack.length > 0 && hostStack[hostStack.length - 1] === node) {
          hostStack.pop();
        }
      },
    };
  },
});
