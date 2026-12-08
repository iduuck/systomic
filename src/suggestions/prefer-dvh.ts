import { defineRule, type ESTree, type Node } from "@oxlint/plugins";
import {
  type ClassOptions,
  classLoc,
  classVisitor,
  formatClass,
  replaceClassFix,
  splitClasses,
} from "../utils/classes.ts";
import {
  DEFAULT_STYLE_ATTRIBUTES,
  type StyleOptions,
  StyleResolver,
  propertyKey,
  staticStyleValue,
  toCamelCase,
} from "../utils/styles.ts";

/** `100vh` utilities and their dynamic-viewport replacement. */
const REPLACEMENTS: Record<string, string> = {
  "h-screen": "h-dvh",
  "min-h-screen": "min-h-dvh",
  "max-h-screen": "max-h-dvh",
};

const HEIGHT_PROPERTIES = new Set(["height", "minHeight", "maxHeight", "blockSize", "minBlockSize", "maxBlockSize"]);
const VH = /(?<![\w.])100vh\b/g;

export default defineRule({
  meta: {
    type: "suggestion",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/prefer-dvh.md",
      description:
        "Suggest `dvh` over `screen` / `100vh` heights: `100vh` ignores mobile browser toolbars and cuts off content. Covers Tailwind, inline styles and StyleX.",
    },
    hasSuggestions: true,
    messages: {
      preferDvh: "`{{ found }}` is taller than the visible area on mobile. Consider `{{ replacement }}`.",
      replace: "Replace with `{{ replacement }}`",
    },
    schema: [
      {
        type: "object",
        properties: {
          attributes: { type: "array", items: { type: "string" } },
          callees: { type: "array", items: { type: "string" } },
          styleAttributes: { type: "array", items: { type: "string" } },
        },
        additionalProperties: false,
      },
    ],
  },
  create(context) {
    const options = (context.options[0] ?? {}) as ClassOptions & StyleOptions;
    const styleAttributes = options.styleAttributes ?? DEFAULT_STYLE_ATTRIBUTES;
    const styles = new StyleResolver(context.sourceCode.ast as unknown as ESTree.Program);

    const classes = classVisitor(context, options, (literal) => {
      if (!literal.value.includes("screen") && !literal.value.includes("vh")) return;
      for (const token of splitClasses(literal.value)) {
        const utility = REPLACEMENTS[token.utility];
        if (!utility || token.negative) continue;
        const replacement = formatClass({ ...token, utility });
        const fix = replaceClassFix(literal, token, replacement);
        context.report({
          messageId: "preferDvh",
          data: { found: token.raw, replacement },
          loc: classLoc(context, literal, token),
          suggest: fix ? [{ messageId: "replace", data: { replacement }, fix }] : [],
        });
      }
    });

    /** Report `100vh` in one value node (a leaf of a style declaration). */
    function checkValue(value: ESTree.Node) {
      const found = staticStyleValue(value);
      if (found === null || found.search(VH) === -1) return;
      const replacement = found.replace(VH, "100dvh");
      const raw = context.sourceCode.getText(value as Node);
      const quote = raw[0];
      const fixable = value.type === "Literal" && raw.slice(1, -1) === found;
      context.report({
        messageId: "preferDvh",
        data: { found, replacement },
        node: value,
        suggest: fixable
          ? [
              {
                messageId: "replace",
                data: { replacement },
                fix: (fixer) => fixer.replaceText(value as Node, `${quote}${replacement}${quote}`),
              },
            ]
          : [],
      });
    }

    function checkLeaves(node: ESTree.Node) {
      if (node.type !== "ObjectExpression") {
        checkValue(node);
        return;
      }
      // StyleX conditional value: `{ default: "100vh", "@media ...": ... }`
      for (const property of node.properties) if (property.type === "Property") checkLeaves(property.value);
    }

    return {
      ...classes,
      Property(node: ESTree.ObjectProperty) {
        const key = propertyKey(node);
        if (!key || !HEIGHT_PROPERTIES.has(toCamelCase(key))) return;
        if (!styles.inStyleContext(context, node, styleAttributes)) return;
        checkLeaves(node.value);
      },
    };
  },
});
