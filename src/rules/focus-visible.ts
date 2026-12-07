import { defineRule, type ESTree, type Node } from "@oxlint/plugins";
import {
  type ClassOptions,
  classLoc,
  classVisitor,
  formatClass,
  replaceClassFix,
  splitClasses,
} from "../utils/classes.ts";
import { StyleResolver, isStylexCreate } from "../utils/styles.ts";

interface Options extends ClassOptions {
  /** Elements where `focus:` is fine because they always show focus (text inputs). Tailwind only. */
  ignoreElements?: string[];
}

const DEFAULT_IGNORE = ["input", "textarea", "select"];

/** `focus`, `group-focus`, `peer-focus`, optionally with a named group (`group-focus/item`). */
const FOCUS_VARIANT = /^((?:group|peer)-)?focus(\/.+)?$/;

/** StyleX / CSS-in-JS pseudo keys: `":focus"`, `":focus:hover"`, `"&:focus"`. Not `:focus-within` / `:focus-visible`. */
const FOCUS_PSEUDO = /:focus(?![-\w])/g;

function elementName(attribute: ESTree.JSXAttribute): string | null {
  const opening = attribute.parent;
  if (opening?.type !== "JSXOpeningElement") return null;
  const name = opening.name;
  return name.type === "JSXIdentifier" ? name.name : null;
}

export default defineRule({
  meta: {
    type: "problem",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/focus-visible.md",
      description:
        "Use `focus-visible` instead of `focus` so focus styles only show for keyboard users. Covers Tailwind variants and StyleX pseudo keys.",
    },
    fixable: "code",
    messages: {
      useFocusVisible: "`{{ found }}` styles mouse focus too. Use `{{ replacement }}`.",
    },
    schema: [
      {
        type: "object",
        properties: {
          ignoreElements: { type: "array", items: { type: "string" } },
          attributes: { type: "array", items: { type: "string" } },
          callees: { type: "array", items: { type: "string" } },
        },
        additionalProperties: false,
      },
    ],
  },
  create(context) {
    const options = (context.options[0] ?? {}) as Options;
    const ignore = options.ignoreElements ?? DEFAULT_IGNORE;
    const styles = new StyleResolver(context.sourceCode.ast as unknown as ESTree.Program);

    const classes = classVisitor(context, options, (literal, owner) => {
      if (!literal.value.includes("focus")) return;
      if (owner.type === "JSXAttribute") {
        const element = elementName(owner);
        if (element && ignore.includes(element)) return;
      }
      for (const token of splitClasses(literal.value)) {
        if (!token.variants.some((variant) => FOCUS_VARIANT.test(variant))) continue;
        const replacement = formatClass({
          ...token,
          variants: token.variants.map((variant) =>
            variant.replace(FOCUS_VARIANT, (_, prefix = "", group = "") => `${prefix}focus-visible${group}`),
          ),
        });
        context.report({
          messageId: "useFocusVisible",
          data: { found: token.raw, replacement },
          loc: classLoc(context, literal, token),
          fix: replaceClassFix(literal, token, replacement),
        });
      }
    });

    return {
      ...classes,
      Property(node: ESTree.ObjectProperty) {
        if (!styles.usesStylex || node.key.type !== "Literal" || typeof node.key.value !== "string") return;
        const key = node.key.value;
        if (key.search(FOCUS_PSEUDO) === -1) return;
        const ancestors = context.sourceCode.getAncestors(node as Node) as unknown as ESTree.Node[];
        if (!ancestors.some((ancestor) => isStylexCreate(ancestor, styles.imports))) return;
        const replacement = key.replace(FOCUS_PSEUDO, ":focus-visible");
        const raw = context.sourceCode.getText(node.key as Node);
        context.report({
          messageId: "useFocusVisible",
          data: { found: key, replacement },
          node: node.key,
          fix: raw.slice(1, -1) === key ? (fixer) => fixer.replaceText(node.key as Node, `${raw[0]}${replacement}${raw[0]}`) : undefined,
        });
      },
    };
  },
});
