import { defineRule, type ESTree, type Fixer, type Node } from "@oxlint/plugins";
import { classLiteralsOfAttribute, currentModule, hasUnresolvedClasses, DEFAULT_ATTRIBUTES, DEFAULT_CALLEES, resolveSettings, splitClasses } from "../utils/classes.ts";
import { NumericInference } from "../utils/numeric.ts";
import { CssLookup } from "../utils/css.ts";
import { DEFAULT_STYLE_ATTRIBUTES, StyleResolver, staticStyleValue, styleEntries } from "../utils/styles.ts";

interface Options {
  /** Components that render their children as text and should be checked like host elements (`Text`). */
  components?: string[];
  /** Components that already apply tabular figures (`Stat`, `Money`); their subtree is fine. */
  tabularComponents?: string[];
  /** Functions that return formatted numbers (`formatCurrency`, `fmt.percent`). */
  numericFunctions?: string[];
  attributes?: string[];
  callees?: string[];
  styleAttributes?: string[];
}

/** Text that may sit next to the number: currency, units as symbols, punctuation. No letters. */
const NUMERIC_TEXT = /^[^\p{L}]*$/u;
const TABULAR_CLASS = /(^|[^-\w])(tabular-nums|normal-nums)$|font-variant-numeric:(tabular-nums|normal)/;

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

export default defineRule({
  meta: {
    type: "suggestion",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/tabular-nums.md",
      description:
        "Require tabular figures on elements that only show a number, so digits don't shift when the value changes. Accepts Tailwind `tabular-nums`, inline styles and StyleX.",
    },
    hasSuggestions: true,
    messages: {
      missing: "`<{{ element }}>` only shows a number. Add {{ hint }} so its digits keep the same width when the value changes.",
      addClass: "Add `tabular-nums` to `className`",
      addStyle: 'Add `fontVariantNumeric: "tabular-nums"` to `style`',
    },
    schema: [
      {
        type: "object",
        properties: {
          components: { type: "array", items: { type: "string" } },
          tabularComponents: { type: "array", items: { type: "string" } },
          numericFunctions: { type: "array", items: { type: "string" } },
          attributes: { type: "array", items: { type: "string" } },
          callees: { type: "array", items: { type: "string" } },
          styleAttributes: { type: "array", items: { type: "string" } },
        },
        additionalProperties: false,
      },
    ],
  },
  create(context) {
    if (!context.sourceCode.text.includes("<")) return {};
    const options = (context.options[0] ?? {}) as Options;
    const components = new Set(options.components ?? []);
    const tabularComponents = new Set(options.tabularComponents ?? []);
    const classAttributes = options.attributes ?? DEFAULT_ATTRIBUTES;
    const callees = options.callees ?? DEFAULT_CALLEES;
    const styleAttributes = options.styleAttributes ?? DEFAULT_STYLE_ATTRIBUTES;
    const settings = resolveSettings(context);
    const program = context.sourceCode.ast as unknown as ESTree.Program;
    const styles = new StyleResolver(program);
    const css = CssLookup.for(context);

    const module = currentModule(context);
    const numeric = new NumericInference(context, module, settings, options);

    const figuresCache = new WeakMap<ESTree.JSXOpeningElement, boolean>();

    /** Whether the element sets tabular (or explicitly normal) figures itself. */
    function setsFigures(opening: ESTree.JSXOpeningElement): boolean {
      const cached = figuresCache.get(opening);
      if (cached !== undefined) return cached;
      const result = computeSetsFigures(opening);
      figuresCache.set(opening, result);
      return result;
    }

    function computeSetsFigures(opening: ESTree.JSXOpeningElement): boolean {
      const name = jsxName(opening.name);
      if (tabularComponents.has(name)) return true;
      for (const attribute of opening.attributes) {
        if (attribute.type !== "JSXAttribute" || attribute.name.type !== "JSXIdentifier") continue;
        if (!classAttributes.includes(attribute.name.name)) continue;
        const literals = classLiteralsOfAttribute(context, attribute, callees);
        // A `tv()` slot we can't resolve may set tabular figures: don't guess.
        if (hasUnresolvedClasses(literals)) return true;
        for (const literal of literals) {
          if (splitClasses(literal.value).some((token) => TABULAR_CLASS.test(token.utility))) return true;
        }
      }
      const sheet = css.ofElement(opening, classAttributes, callees);
      if (sheet.applied.some((token) => TABULAR_CLASS.test(token.utility))) return true;
      if (
        sheet.declarations.some(
          (d) =>
            !d.conditional &&
            ((d.prop === "fontVariantNumeric" && /tabular-nums|normal/.test(d.value)) ||
              (d.prop === "fontFeatureSettings" && /tnum/.test(d.value))),
        )
      ) {
        return true;
      }
      for (const object of styles.objectsOfElement(opening, styleAttributes)) {
        for (const entry of styleEntries(object)) {
          if (entry.name !== "fontVariantNumeric" && entry.name !== "fontFeatureSettings") continue;
          if (
            entry.values.some((value) => {
              const text = staticStyleValue(value);
              return text !== null && /tabular-nums|normal|tnum/.test(text);
            })
          ) {
            return true;
          }
        }
      }
      return false;
    }

    /** Tabular figures are inherited, so any enclosing element in the same JSX tree counts. */
    function hasAncestorFigures(element: ESTree.JSXElement): boolean {
      for (let cursor = element.parent as ESTree.Node | undefined; cursor; cursor = cursor.parent as ESTree.Node | undefined) {
        if (cursor.type === "JSXElement" && setsFigures(cursor.openingElement)) return true;
      }
      return false;
    }

    /** Fast syntactic check: element has at least one expression child and no non-numeric text or nested JSX. */
    function isNumberCandidate(element: ESTree.JSXElement): boolean {
      let expressions = 0;
      for (const child of element.children) {
        if (child.type === "JSXText") {
          if (!NUMERIC_TEXT.test(child.value)) return false;
          continue;
        }
        if (child.type !== "JSXExpressionContainer") return false;
        if (child.expression.type === "JSXEmptyExpression") continue;
        expressions++;
      }
      return expressions > 0;
    }

    function onlyShowsNumber(element: ESTree.JSXElement): boolean {
      for (const child of element.children) {
        if (child.type !== "JSXExpressionContainer" || child.expression.type === "JSXEmptyExpression") continue;
        if (!numeric.isNumeric(child.expression)) return false;
      }
      return true;
    }

    function suggestions(opening: ESTree.JSXOpeningElement) {
      for (const attribute of opening.attributes) {
        if (attribute.type !== "JSXAttribute" || attribute.name.type !== "JSXIdentifier") continue;
        const value = attribute.value;
        if (classAttributes.includes(attribute.name.name) && value?.type === "Literal" && typeof value.value === "string") {
          const raw = context.sourceCode.getText(value as Node);
          const separator = value.value.trim() === "" ? "" : " ";
          return [
            {
              messageId: "addClass",
              fix: (fixer: Fixer) =>
                fixer.replaceText(value as Node, `${raw[0]}${value.value.trimEnd()}${separator}tabular-nums${raw[0]}`),
            },
          ];
        }
        if (
          attribute.name.name === "style" &&
          value?.type === "JSXExpressionContainer" &&
          value.expression.type === "ObjectExpression"
        ) {
          const object = value.expression;
          const first = object.properties[0];
          return [
            {
              messageId: "addStyle",
              fix: (fixer: Fixer) =>
                first
                  ? fixer.insertTextBefore(first as Node, 'fontVariantNumeric: "tabular-nums", ')
                  : fixer.replaceText(object as Node, '{ fontVariantNumeric: "tabular-nums" }'),
            },
          ];
        }
      }
      const hasClass = opening.attributes.some(
        (attribute) =>
          attribute.type === "JSXAttribute" && attribute.name.type === "JSXIdentifier" && classAttributes.includes(attribute.name.name),
      );
      if (hasClass || styles.usesStylex) return [];
      return [
        {
          messageId: "addClass",
          fix: (fixer: Fixer) =>
            fixer.insertTextAfter(opening.name as Node, ' className="tabular-nums"'),
        },
      ];
    }

    return {
      JSXElement(node: ESTree.JSXElement) {
        const opening = node.openingElement;
        const name = jsxName(opening.name);
        const isHost = opening.name.type === "JSXIdentifier" && /^[a-z]/.test(name);
        if (!isHost && !components.has(name)) return;
        if (!isNumberCandidate(node)) return;
        if (setsFigures(opening) || !onlyShowsNumber(node) || hasAncestorFigures(node)) return;

        const hint = styles.usesStylex
          ? '`fontVariantNumeric: "tabular-nums"` to its StyleX styles'
          : "`tabular-nums`";
        context.report({
          messageId: "missing",
          node: opening,
          data: { element: name, hint },
          suggest: suggestions(opening),
        });
      },
    };
  },
});
