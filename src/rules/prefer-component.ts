import path from "node:path";
import { defineRule, type ESTree } from "@oxlint/plugins";
import { fileMatches } from "../utils/files.ts";
import { attribute } from "../utils/jsx.ts";
import { packageRoot } from "../utils/modules.ts";
import {
  buildReplacementIndex,
  type Exception,
  parseException,
  type Replacement,
  type ReplacementIndex,
  scanReplacementIndex,
} from "../utils/replacements.ts";

type ReplaceConfig = string | string[] | { component: string | string[]; except?: string[] };

interface Options {
  /** Element to the component(s) that replace it, for components without `@systomic-replaces`. */
  replace?: Record<string, ReplaceConfig>;
  /** Globs (relative to the nearest `package.json`) scanned for `@systomic-replaces`. */
  sources?: string[];
  /** Globs of files where raw elements are fine, e.g. the design system itself. */
  ignore?: string[];
}

const INTRINSIC = /^[a-z][\w-]*$/;
const optionReplacementsCache = new WeakMap<NonNullable<Options["replace"]>, Replacement[]>();
const mergedIndexCache = new WeakMap<NonNullable<Options["replace"]>, WeakMap<ReplacementIndex, ReplacementIndex>>();

function fromOptions(replace: NonNullable<Options["replace"]>): Replacement[] {
  let cached = optionReplacementsCache.get(replace);
  if (cached) return cached;
  cached = [];
  for (const [tag, config] of Object.entries(replace)) {
    if (!INTRINSIC.test(tag)) continue;
    const entry = typeof config === "string" || Array.isArray(config) ? { component: config } : config;
    const components = Array.isArray(entry.component) ? entry.component : [entry.component];
    const except = (("except" in entry ? entry.except : undefined) ?? []).map(parseException).filter((e): e is Exception => e !== null);
    for (const component of components) cached.push({ tag, component, except, file: null });
  }
  optionReplacementsCache.set(replace, cached);
  return cached;
}

function mergeIndex(replace: Options["replace"], scanned: ReplacementIndex): ReplacementIndex {
  if (!replace) return scanned;
  const fromOpt = fromOptions(replace);
  if (fromOpt.length === 0) return scanned;
  let byScanned = mergedIndexCache.get(replace);
  let merged = byScanned?.get(scanned);
  if (!merged) {
    merged = buildReplacementIndex(scanned.replacements.length === 0 ? fromOpt : [...fromOpt, ...scanned.replacements]);
    if (!byScanned) {
      byScanned = new WeakMap();
      mergedIndexCache.set(replace, byScanned);
    }
    byScanned.set(scanned, merged);
  }
  return merged;
}

function byTagForFile(index: ReplacementIndex, filename: string): Map<string, Replacement[]> {
  if (!index.declaringFiles.has(filename)) return index.byTag;
  // The file that declares a replacement builds it from the raw element: none of the components that replace
  // that element apply there, or two components replacing `button` would report each other.
  const declaredHere = new Set<string>();
  for (let i = 0; i < index.replacements.length; i++) {
    const replacement = index.replacements[i]!;
    if (replacement.file === filename) declaredHere.add(replacement.tag);
  }
  const filtered = new Map<string, Replacement[]>();
  for (const [tag, list] of index.byTag) {
    if (!declaredHere.has(tag)) filtered.set(tag, list);
  }
  return filtered;
}

/** Static string value of an attribute, `undefined` when missing, or `null` when dynamic. */
function staticAttribute(element: ESTree.JSXOpeningElement, name: string): string | null | undefined {
  const attr = attribute(element, name);
  if (!attr) return undefined;
  const value = attr.value;
  if (!value) return "true";
  if (value.type === "Literal") return String(value.value);
  if (value.type !== "JSXExpressionContainer") return null;
  const expression = value.expression;
  if (expression.type === "Literal" && expression.value !== null) return String(expression.value);
  if (expression.type === "TemplateLiteral" && expression.expressions.length === 0) {
    return expression.quasis[0]?.value.cooked ?? "";
  }
  return null;
}

/** Whether an `except:` entry keeps this element allowed. A dynamic value might match, so it does too. */
function excepted(element: ESTree.JSXOpeningElement, except: Exception[]): boolean {
  for (let i = 0; i < except.length; i++) {
    const exception = except[i]!;
    const found = staticAttribute(element, exception.prop);
    if (found === null || found === exception.value) return true;
  }
  return false;
}

/**
 * Intentional composition: the element is a prop value (`render={<button />}`), or the direct child of an
 * element with `asChild` (`<Tooltip.Trigger asChild><button /></Tooltip.Trigger>`).
 */
function composed(element: ESTree.JSXElement): boolean {
  let parent = (element as ESTree.Node & { parent?: ESTree.Node }).parent;
  while (
    parent &&
    (parent.type === "ParenthesizedExpression" ||
      parent.type === "ConditionalExpression" ||
      parent.type === "LogicalExpression" ||
      parent.type === "JSXExpressionContainer")
  ) {
    parent = (parent as ESTree.Node & { parent?: ESTree.Node }).parent;
  }
  if (!parent) return false;
  if (parent.type === "JSXAttribute") return true;
  if (parent.type !== "JSXElement") return false;
  const asChild = staticAttribute(parent.openingElement, "asChild");
  return asChild === null || (asChild !== undefined && asChild !== "false");
}

export default defineRule({
  meta: {
    type: "problem",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/prefer-component.md",
      description:
        "Raw HTML elements (`<button>`, `<input>`, …) where the design system has a component that replaces them, declared through `@systomic-replaces` or the `replace` option.",
    },
    messages: {
      preferComponent: "Use `<{{ component }}>` instead of a raw `<{{ tag }}>`{{ source }}.",
      preferOneOf: "Use one of {{ components }} instead of a raw `<{{ tag }}>`.",
    },
    schema: [
      {
        type: "object",
        properties: {
          replace: {
            type: "object",
            additionalProperties: {
              anyOf: [
                { type: "string" },
                { type: "array", items: { type: "string" } },
                {
                  type: "object",
                  properties: {
                    component: { anyOf: [{ type: "string" }, { type: "array", items: { type: "string" } }] },
                    except: { type: "array", items: { type: "string" } },
                  },
                  required: ["component"],
                  additionalProperties: false,
                },
              ],
            },
          },
          sources: { type: "array", items: { type: "string" } },
          ignore: { type: "array", items: { type: "string" } },
        },
        additionalProperties: false,
      },
    ],
  },
  create(context) {
    const options = (context.options[0] ?? {}) as Options;
    if (fileMatches(context, options.ignore)) return {};
    const fileText = context.sourceCode.text;
    if (!fileText.includes("<")) return {};

    const filename = context.filename;
    const root = packageRoot(path.dirname(filename));
    const index = mergeIndex(options.replace, scanReplacementIndex(root, options.sources));
    if (index.byTag.size === 0) return {};

    const byTag = byTagForFile(index, filename);
    if (byTag.size === 0) return {};

    let hasPossibleTag = false;
    for (const tag of byTag.keys()) {
      if (fileText.includes(tag)) {
        hasPossibleTag = true;
        break;
      }
    }
    if (!hasPossibleTag) return {};

    const cwd = context.cwd;

    return {
      JSXOpeningElement(node: ESTree.JSXOpeningElement) {
        if (node.name.type !== "JSXIdentifier") return;
        const tag = node.name.name;
        const candidates = byTag.get(tag);
        if (!candidates) return;

        if (candidates.length === 1) {
          const only = candidates[0]!;
          if (only.except.length > 0 && excepted(node, only.except)) return;
          if (composed((node as ESTree.JSXOpeningElement & { parent: ESTree.JSXElement }).parent)) return;
          const source = only.file ? ` (see ${path.relative(cwd, only.file) || path.basename(only.file)})` : "";
          context.report({ messageId: "preferComponent", node: node.name, data: { component: only.component, tag, source } });
          return;
        }

        const matching: Replacement[] = [];
        for (let i = 0; i < candidates.length; i++) {
          const replacement = candidates[i]!;
          if (replacement.except.length === 0 || !excepted(node, replacement.except)) matching.push(replacement);
        }
        if (matching.length === 0) return;
        if (composed((node as ESTree.JSXOpeningElement & { parent: ESTree.JSXElement }).parent)) return;

        const components: string[] = [];
        for (let i = 0; i < matching.length; i++) {
          const name = matching[i]!.component;
          if (!components.includes(name)) components.push(name);
        }
        if (components.length === 1) {
          const file = matching.find((replacement) => replacement.file)?.file;
          const source = file ? ` (see ${path.relative(cwd, file) || path.basename(file)})` : "";
          context.report({ messageId: "preferComponent", node: node.name, data: { component: components[0]!, tag, source } });
          return;
        }
        context.report({
          messageId: "preferOneOf",
          node: node.name,
          data: { components: components.map((component) => `\`<${component}>\``).join(", "), tag },
        });
      },
    };
  },
});
