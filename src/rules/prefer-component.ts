import path from "node:path";
import { defineRule, type ESTree } from "@oxlint/plugins";
import { resolveSettings } from "../utils/classes.ts";
import { fileMatches } from "../utils/files.ts";
import { attribute } from "../utils/jsx.ts";
import { packageRoot } from "../utils/modules.ts";
import { jsxName } from "../utils/overlays.ts";
import { type Exception, parseException, type Replacement, scanReplacements } from "../utils/replacements.ts";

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

function fromOptions(replace: Options["replace"]): Replacement[] {
  const replacements: Replacement[] = [];
  for (const [tag, config] of Object.entries(replace ?? {})) {
    const entry = typeof config === "string" || Array.isArray(config) ? { component: config } : config;
    const components = Array.isArray(entry.component) ? entry.component : [entry.component];
    const except = (("except" in entry ? entry.except : undefined) ?? []).map(parseException).filter((e): e is Exception => e !== null);
    for (const component of components) replacements.push({ tag, component, except, file: null });
  }
  return replacements;
}

type StaticValue = { kind: "missing" } | { kind: "dynamic" } | { kind: "static"; value: string };

function staticAttribute(element: ESTree.JSXOpeningElement, name: string): StaticValue {
  const attr = attribute(element, name);
  if (!attr) return { kind: "missing" };
  const value = attr.value;
  if (!value) return { kind: "static", value: "true" };
  if (value.type === "Literal") return { kind: "static", value: String(value.value) };
  if (value.type !== "JSXExpressionContainer") return { kind: "dynamic" };
  const expression = value.expression;
  if (expression.type === "Literal" && expression.value !== null) return { kind: "static", value: String(expression.value) };
  if (expression.type === "TemplateLiteral" && expression.expressions.length === 0) {
    return { kind: "static", value: expression.quasis[0]?.value.cooked ?? "" };
  }
  return { kind: "dynamic" };
}

/** Whether an `except:` entry keeps this element allowed. A dynamic value might match, so it does too. */
function excepted(element: ESTree.JSXOpeningElement, except: Exception[]): boolean {
  return except.some((exception) => {
    const found = staticAttribute(element, exception.prop);
    if (found.kind === "dynamic") return true;
    return found.kind === "static" && found.value === exception.value;
  });
}

const PASS_THROUGH = new Set(["ParenthesizedExpression", "ConditionalExpression", "LogicalExpression", "JSXExpressionContainer"]);

/**
 * Intentional composition: the element is a prop value (`render={<button />}`), or the direct child of an
 * element with `asChild` (`<Tooltip.Trigger asChild><button /></Tooltip.Trigger>`).
 */
function composed(element: ESTree.JSXElement): boolean {
  let node = element as ESTree.Node;
  let parent = (node as ESTree.Node & { parent?: ESTree.Node }).parent;
  while (parent && PASS_THROUGH.has(parent.type)) {
    node = parent;
    parent = (node as ESTree.Node & { parent?: ESTree.Node }).parent;
  }
  if (!parent) return false;
  if (parent.type === "JSXAttribute") return true;
  if (parent.type !== "JSXElement") return false;
  const asChild = staticAttribute(parent.openingElement, "asChild");
  return asChild.kind === "dynamic" || (asChild.kind === "static" && asChild.value !== "false");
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
    const settings = resolveSettings(context);
    const filename = context.filename;
    const cwd = context.cwd;

    let byTag: Map<string, Replacement[]> | null = null;
    const replacementsFor = (tag: string): Replacement[] => {
      if (!byTag) {
        byTag = new Map();
        const root = packageRoot(path.dirname(filename));
        const all = [...fromOptions(options.replace), ...scanReplacements(root, options.sources, settings)];
        // The file that declares a replacement builds it from the raw element: none of the components that replace
        // that element apply there, or two components replacing `button` would report each other.
        const declaredHere = new Set(all.filter((replacement) => replacement.file === filename).map((replacement) => replacement.tag));
        for (const replacement of all) {
          if (declaredHere.has(replacement.tag)) continue;
          const list = byTag.get(replacement.tag) ?? [];
          list.push(replacement);
          byTag.set(replacement.tag, list);
        }
      }
      return byTag.get(tag) ?? [];
    };

    return {
      JSXOpeningElement(node: ESTree.JSXOpeningElement) {
        if (node.name.type !== "JSXIdentifier") return;
        const tag = jsxName(node.name);
        if (!INTRINSIC.test(tag)) return;
        const candidates = replacementsFor(tag);
        if (candidates.length === 0) return;
        const matching = candidates.filter((replacement) => !excepted(node, replacement.except));
        if (matching.length === 0) return;
        if (composed((node as ESTree.JSXOpeningElement & { parent: ESTree.JSXElement }).parent)) return;

        const components = [...new Set(matching.map((replacement) => replacement.component))];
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
