import { defineRule, type ESTree, type Node } from "@oxlint/plugins";
import { type ClassOptions, arbitraryValue, classLoc, classVisitor, splitClasses } from "../utils/classes.ts";
import { COLOR, COLOR_ATTRIBUTES, Palette, type PaletteOptions, TOKEN_REFERENCE, hardcodesColor } from "../utils/colors.ts";
import { fileMatches } from "../utils/files.ts";
import { ignoredElements } from "../utils/jsx.ts";
import { DEFAULT_STYLE_ATTRIBUTES, type StyleOptions, StyleResolver, propertyKey, staticStyleValue, toCamelCase } from "../utils/styles.ts";

interface Options extends ClassOptions, StyleOptions, PaletteOptions {
  /**
   * Also report raw colors (`bg-[#fff]`, `color: "red"`, `fill="#f00"`). Default `false`: `no-hardcoded-values`
   * reports those already. Turn it on together with `no-hardcoded-values`' `colors: false` to report every color here.
   */
  hardcoded?: boolean;
  /** Classes, colors or values that are fine, for example `["white", "text-black", "--gray-*"]`. `*` works as a wildcard. */
  allow?: string[];
  /** JSX elements (and their descendants) where palette colors are fine, for example `["svg"]`. `*` works as a wildcard. */
  ignoreElements?: string[];
  /** Files where palette colors are fine (globs relative to the package root), for example the token definitions. */
  ignore?: string[];
}

function globToRegExp(glob: string): RegExp {
  return new RegExp(`^${glob.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*")}$`);
}

/** `colors.blue500`, `colors.blue[500]`, `tokens["blue-500"]` to `["colors", "blue500"]`, or `null` for dynamic paths. */
function memberPath(node: ESTree.Node): string[] | null {
  if (node.type === "Identifier") return [node.name];
  if (node.type !== "MemberExpression") return null;
  const object = memberPath(node.object as ESTree.Node);
  if (!object) return null;
  if (!node.computed && node.property.type === "Identifier") return [...object, node.property.name];
  if (node.property.type === "Literal" && (typeof node.property.value === "string" || typeof node.property.value === "number")) {
    return [...object, String(node.property.value)];
  }
  return null;
}

export default defineRule({
  meta: {
    type: "suggestion",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/prefer-semantic-colors.md",
      description: "Palette colors (`bg-blue-500`, `var(--color-blue-500)`, `colors.blue500`) where a semantic color token belongs.",
    },
    messages: {
      palette: "`{{ found }}` uses the palette color `{{ color }}`. Use a semantic color token that says what the color is for (`bg-primary`, `text-muted`).",
      hardcoded: "`{{ found }}` hardcodes a color. Use a semantic color token that says what the color is for.",
    },
    schema: [
      {
        type: "object",
        properties: {
          palette: { type: "array", items: { type: "string" } },
          extendTailwind: { type: "boolean" },
          hardcoded: { type: "boolean" },
          allow: { type: "array", items: { type: "string" } },
          ignoreElements: { type: "array", items: { type: "string" } },
          ignore: { type: "array", items: { type: "string" } },
          attributes: { type: "array", items: { type: "string" } },
          callees: { type: "array", items: { type: "string" } },
          styleAttributes: { type: "array", items: { type: "string" } },
        },
        additionalProperties: false,
      },
    ],
  },
  create(context) {
    const options = (context.options[0] ?? {}) as Options;
    if (fileMatches(context, options.ignore)) return {};
    const palette = new Palette(options);
    const checkHardcoded = options.hardcoded ?? false;
    const allow = (options.allow ?? []).map(globToRegExp);
    const allowed = (...candidates: string[]) => candidates.some((candidate) => allow.some((pattern) => pattern.test(candidate)));
    const inIgnoredElement = ignoredElements(options.ignoreElements);
    const styleAttributes = options.styleAttributes ?? DEFAULT_STYLE_ATTRIBUTES;
    const styles = new StyleResolver(context.sourceCode.ast as unknown as ESTree.Program);

    const classes = classVisitor(context, options, (literal) => {
      for (const token of splitClasses(literal.value)) {
        const loc = classLoc(context, literal, token);
        const color = palette.ofUtility(token.utility);
        if (color) {
          if (!allowed(token.raw, token.utility, color)) context.report({ messageId: "palette", data: { found: token.raw, color }, loc });
          continue;
        }
        // `bg-(--color-blue-500)`, `bg-[var(--color-blue-500)]`, `[color:theme(colors.blue.500)]`.
        if (!token.utility.includes("[") && !token.utility.includes("(")) continue;
        const reference = palette.referencesIn(token.utility).find((name) => !allowed(token.raw, token.utility, name));
        if (reference) {
          context.report({ messageId: "palette", data: { found: token.raw, color: reference }, loc });
          continue;
        }
        if (!checkHardcoded) continue;
        const parsed = arbitraryValue(token.utility);
        if (!parsed || TOKEN_REFERENCE.test(parsed.value) || /url\(/.test(parsed.value) || !COLOR.test(parsed.value)) continue;
        if (!allowed(token.raw, token.utility, parsed.value)) context.report({ messageId: "hardcoded", data: { found: token.raw }, loc });
      }
    });

    /** Palette colors and (optionally) raw colors in one style value or color attribute expression. */
    function checkValue(property: string, node: ESTree.Node, found: () => string) {
      switch (node.type) {
        case "ConditionalExpression":
          checkValue(property, node.consequent, found);
          checkValue(property, node.alternate, found);
          return;
        case "LogicalExpression":
          // `active && colors.blue500`: the left side is a condition. `a ?? b`, `a || b`: both can be the color.
          if (node.operator !== "&&") checkValue(property, node.left, found);
          checkValue(property, node.right, found);
          return;
        case "TemplateLiteral":
          for (const quasi of node.quasis) checkString(property, quasi.value.cooked ?? quasi.value.raw, node, found, node.expressions.length > 0);
          for (const expression of node.expressions) checkValue(property, expression, found);
          return;
        case "MemberExpression": {
          const path = memberPath(node);
          const color = path ? palette.ofPath(path) : null;
          if (color && !allowed(context.sourceCode.getText(node as Node), color)) {
            context.report({ messageId: "palette", data: { found: found(), color }, node });
          }
          return;
        }
        default: {
          const raw = staticStyleValue(node);
          if (typeof raw === "string") checkString(property, raw, node, found, false);
        }
      }
    }

    function checkString(property: string, raw: string, node: ESTree.Node, found: () => string, partial: boolean) {
      const reference = palette.referencesIn(raw).find((name) => !allowed(raw, name));
      if (reference) {
        context.report({ messageId: "palette", data: { found: found(), color: reference }, node });
        return;
      }
      if (!checkHardcoded || allowed(raw)) return;
      // A template part (`1px solid ${x}`) is never the whole color, so only color functions and hex count there.
      const hardcoded = partial ? COLOR.test(raw) && !TOKEN_REFERENCE.test(raw) : hardcodesColor(property, raw);
      if (hardcoded) context.report({ messageId: "hardcoded", data: { found: found() }, node });
    }

    function checkLeaves(property: string, node: ESTree.Node) {
      if (node.type === "ObjectExpression") {
        // StyleX conditional value: `{ default: x, "@media ...": y }`.
        for (const child of node.properties) if (child.type === "Property") checkLeaves(property, child.value);
        return;
      }
      checkValue(property, node, () => `${property}: ${context.sourceCode.getText(node as Node)}`);
    }

    return {
      CallExpression(node: ESTree.CallExpression) {
        if (inIgnoredElement(node)) return;
        classes.CallExpression(node);
      },
      Property(node: ESTree.ObjectProperty) {
        if (inIgnoredElement(node)) return;
        const key = propertyKey(node);
        // Pseudo / media blocks and StyleX `default:` branches are checked through their declaration.
        if (!key || key === "default" || /^[:@]/.test(key)) return;
        if (!styles.inStyleContext(context, node, styleAttributes)) return;
        // `stylex.create({ card: { ... } })`: a namespace, its declarations are visited on their own.
        if (node.value.type === "ObjectExpression") {
          const first = node.value.properties[0];
          const firstKey = first?.type === "Property" ? propertyKey(first) : null;
          if (firstKey !== null && !/^(default|[:@])/.test(firstKey)) return;
        }
        // Custom properties define tokens (`"--accent": colors.blue500`).
        if (key.startsWith("--")) return;
        checkLeaves(toCamelCase(key), node.value);
      },
      JSXAttribute(node: ESTree.JSXAttribute) {
        if (inIgnoredElement(node)) return;
        classes.JSXAttribute(node);
        if (node.name.type !== "JSXIdentifier" || !COLOR_ATTRIBUTES.has(node.name.name)) return;
        const name = node.name.name;
        const value = node.value;
        if (!value) return;
        const expression = value.type === "JSXExpressionContainer" ? value.expression : value;
        if (expression.type === "JSXEmptyExpression") return;
        // `fill`, `stroke`, `color`, …: the whole value is one color, so named colors count (`fill="red"`).
        checkValue("color", expression as ESTree.Node, () => `${name}=${context.sourceCode.getText(value as Node)}`);
      },
    };
  },
});
