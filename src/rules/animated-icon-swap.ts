import { defineRule, type ESTree, type Node } from "@oxlint/plugins";
import { compileSourceMatcher, DEFAULT_ICON_NAME_PATTERN, DEFAULT_ICON_SOURCES } from "../utils/icons.ts";

interface Options {
  /** Modules that export icons. A trailing `*` matches any subpath. */
  iconSources?: string[];
  /** Regex for component names that count as icons, regardless of where they come from. */
  iconNamePattern?: string;
  /** Components that animate their children, for example a design-system `IconSwap`. */
  animatedWrappers?: string[];
  /** Regex for animated JSX element names, for example `motion.span`. */
  animatedElementPattern?: string;
  /** Also check icon ternaries passed as props (`icon={open ? <A /> : <B />}`). */
  checkAttributes?: boolean;
}

const DEFAULT_ANIMATED_WRAPPERS = ["AnimatePresence", "IconSwap"];
const DEFAULT_ANIMATED_ELEMENT_PATTERN = "^(motion|m)\\.";

function jsxName(name: ESTree.JSXElementName): string {
  switch (name.type) {
    case "JSXIdentifier":
      return name.name;
    case "JSXNamespacedName":
      return `${name.namespace.name}:${name.name.name}`;
    case "JSXMemberExpression":
      return `${jsxName(name.object as ESTree.JSXElementName)}.${name.property.name}`;
  }
}

function hasKey(element: ESTree.JSXElement): boolean {
  return element.openingElement.attributes.some(
    (attribute) => attribute.type === "JSXAttribute" && attribute.name.type === "JSXIdentifier" && attribute.name.name === "key",
  );
}

function unwrapParens(node: ESTree.Expression): ESTree.Expression {
  return node.type === "ParenthesizedExpression" ? unwrapParens(node.expression) : node;
}

export default defineRule({
  meta: {
    type: "suggestion",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/animated-icon-swap.md",
      description: "Warn when a ternary swaps one icon for another without animating the change.",
    },
    messages: {
      notAnimated:
        "This swaps `{{ a }}` for `{{ b }}` without animation. Wrap it in {{ wrappers }}, or animate both icons with `motion`.",
      missingKey: "Give each icon a unique `key` so `AnimatePresence` can animate the swap.",
    },
    schema: [
      {
        type: "object",
        properties: {
          iconSources: { type: "array", items: { type: "string" } },
          iconNamePattern: { type: "string" },
          animatedWrappers: { type: "array", items: { type: "string" } },
          animatedElementPattern: { type: "string" },
          checkAttributes: { type: "boolean" },
        },
        additionalProperties: false,
      },
    ],
  },
  create(context) {
    const options = (context.options[0] ?? {}) as Options;
    const isIconSource = compileSourceMatcher(options.iconSources ?? DEFAULT_ICON_SOURCES);
    const iconName = new RegExp(options.iconNamePattern ?? DEFAULT_ICON_NAME_PATTERN);
    const wrappers = options.animatedWrappers ?? DEFAULT_ANIMATED_WRAPPERS;
    const animatedElement = new RegExp(options.animatedElementPattern ?? DEFAULT_ANIMATED_ELEMENT_PATTERN);
    const checkAttributes = options.checkAttributes ?? false;

    /** Local name to module it was imported from. */
    const imports = new Map<string, string>();

    function isIcon(node: ESTree.Expression): node is ESTree.JSXElement {
      if (node.type !== "JSXElement") return false;
      const name = node.openingElement.name;
      if (name.type === "JSXIdentifier") {
        const source = imports.get(name.name);
        return (source !== undefined && isIconSource(source)) || iconName.test(name.name);
      }
      if (name.type === "JSXMemberExpression") {
        let root: ESTree.JSXMemberExpression["object"] = name.object;
        while (root.type === "JSXMemberExpression") root = root.object;
        const source = root.type === "JSXIdentifier" ? imports.get(root.name) : undefined;
        return (source !== undefined && isIconSource(source)) || iconName.test(name.property.name);
      }
      return false;
    }

    return {
      ImportDeclaration(node: ESTree.ImportDeclaration) {
        for (const specifier of node.specifiers) imports.set(specifier.local.name, node.source.value);
      },
      ConditionalExpression(node: ESTree.ConditionalExpression) {
        const consequent = unwrapParens(node.consequent);
        const alternate = unwrapParens(node.alternate);
        if (!isIcon(consequent) || !isIcon(alternate)) return;

        const container = node.parent;
        if (container?.type !== "JSXExpressionContainer") return;
        const inChildren = container.parent?.type === "JSXElement" || container.parent?.type === "JSXFragment";
        if (!inChildren && !(checkAttributes && container.parent?.type === "JSXAttribute")) return;

        const ancestors = context.sourceCode.getAncestors(node as Node) as unknown as ESTree.Node[];
        for (let i = ancestors.length - 1; i >= 0; i--) {
          const ancestor = ancestors[i];
          if (ancestor?.type !== "JSXElement") continue;
          const name = jsxName(ancestor.openingElement.name);
          if (name === "AnimatePresence") {
            if (!hasKey(consequent) || !hasKey(alternate)) context.report({ messageId: "missingKey", node });
            return;
          }
          if (wrappers.includes(name) || animatedElement.test(name)) return;
        }

        context.report({
          messageId: "notAnimated",
          node,
          data: {
            a: jsxName(consequent.openingElement.name),
            b: jsxName(alternate.openingElement.name),
            wrappers: wrappers.map((wrapper) => `\`<${wrapper}>\``).join(" or "),
          },
        });
      },
    };
  },
});
