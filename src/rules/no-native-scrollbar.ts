import { defineRule, type ESTree } from "@oxlint/plugins";
import { type ClassOptions, type ClassToken, DEFAULT_ATTRIBUTES, DEFAULT_CALLEES, classLiteralsOfAttribute, hasUnresolvedClasses, splitClasses } from "../utils/classes.ts";
import { CssLookup } from "../utils/css.ts";
import { appendClassFix, classAttributeOf } from "../utils/jsx.ts";
import { DEFAULT_STYLE_ATTRIBUTES, type StyleOptions, StyleResolver, staticStyleValue, styleEntries } from "../utils/styles.ts";
import { OVERFLOW_STYLE, SCROLL_AREA, SCROLL_CLASS, SCROLL_VALUE, WEBKIT_SCROLLBAR, isScrollbarClass } from "../utils/scrollbar.ts";

interface Options extends ClassOptions, StyleOptions {
  /** Extra components that draw their own scrollbar (`["ThinScroller"]`); elements inside them are skipped too. */
  components?: string[];
  /** Extra classes that style the scrollbar (`["thin-scroll"]`). */
  classes?: string[];
}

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
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/no-native-scrollbar.md",
      description:
        "Scrolling elements set `scrollbar-width` (or sit in a scroll area component), so they don't show the wide default scrollbar on Windows and Linux.",
    },
    fixable: "code",
    messages: {
      missing:
        "`<{{ name }}>` scrolls (`{{ overflow }}`) with the default scrollbar, which is wide and gray on Windows and Linux. Add `{{ replacement }}` or use a scroll area component.",
    },
    schema: [
      {
        type: "object",
        properties: {
          components: { type: "array", items: { type: "string" } },
          classes: { type: "array", items: { type: "string" } },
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
    const attributes = options.attributes ?? DEFAULT_ATTRIBUTES;
    const callees = options.callees ?? DEFAULT_CALLEES;
    const styleAttributes = options.styleAttributes ?? DEFAULT_STYLE_ATTRIBUTES;
    const components = new Set(options.components ?? []);
    const extraClasses = new Set(options.classes ?? []);
    const styles = new StyleResolver(context.sourceCode.ast as unknown as ESTree.Program);
    const css = new CssLookup(context);

    const isScrollArea = (name: string) => components.has(name) || name.split(".").some((part) => SCROLL_AREA.test(part));
    const stylesScrollbar = (token: ClassToken) =>
      extraClasses.has(token.raw) || extraClasses.has(token.utility) || isScrollbarClass(token.utility) || token.variants.some((variant) => WEBKIT_SCROLLBAR.test(variant));

    /** The element, or a component or element around it, draws its own scrollbar (Base UI / Radix `ScrollArea`, SimpleBar …). */
    function inScrollArea(node: ESTree.JSXElement): boolean {
      if (isScrollArea(jsxName(node.openingElement.name))) return true;
      for (const ancestor of context.sourceCode.getAncestors(node as never) as unknown as ESTree.Node[]) {
        if (ancestor.type === "JSXElement" && isScrollArea(jsxName(ancestor.openingElement.name))) return true;
        if (ancestor.type === "FunctionDeclaration" && ancestor.id && isScrollArea(ancestor.id.name)) return true;
        if (ancestor.type === "VariableDeclarator" && ancestor.id.type === "Identifier" && isScrollArea(ancestor.id.name)) return true;
      }
      return false;
    }

    return {
      JSXElement(node: ESTree.JSXElement) {
        const opening = node.openingElement;
        const name = jsxName(opening.name);
        // The page scrollbar is the browser's, not a component's.
        if (name === "html" || name === "body") return;

        const classAttribute = classAttributeOf(opening, attributes);
        const literals = classAttribute ? classLiteralsOfAttribute(context, classAttribute, callees) : [];
        const tokens = literals.flatMap((literal) => splitClasses(literal.value));
        const entries = styles.objectsOfElement(opening, styleAttributes).flatMap((object) => styleEntries(object));
        const sheet = css.ofElement(opening, attributes, callees);

        const scrollToken = tokens.find((token) => SCROLL_CLASS.test(token.utility)) ?? sheet.applied.find((token) => SCROLL_CLASS.test(token.utility));
        const scrollEntry = entries.find((entry) => OVERFLOW_STYLE.test(entry.name) && entry.values.some((value) => SCROLL_VALUE.test(staticStyleValue(value) ?? "")));
        const scrollDeclaration = sheet.declarations.find((declaration) => OVERFLOW_STYLE.test(declaration.prop) && SCROLL_VALUE.test(declaration.value));
        if (!scrollToken && !scrollEntry && !scrollDeclaration) return;

        // Any `scrollbar-width` counts, `auto` too: keeping the default scrollbar on purpose is a decision.
        const styled =
          hasUnresolvedClasses(literals) ||
          tokens.some(stylesScrollbar) ||
          sheet.applied.some(stylesScrollbar) ||
          entries.some((entry) => entry.name === "scrollbarWidth") ||
          sheet.declarations.some((declaration) => declaration.prop === "scrollbarWidth") ||
          sheet.selectors.some((selector) => WEBKIT_SCROLLBAR.test(selector));
        if (styled || inScrollArea(node)) return;

        if (scrollToken) {
          context.report({
            messageId: "missing",
            node: opening.name,
            data: { name, overflow: scrollToken.raw, replacement: "scrollbar-thin" },
            // Only when the class is written on the element: then the fix lands next to it.
            fix: tokens.includes(scrollToken) ? appendClassFix(opening, classAttribute, attributes, "scrollbar-thin") : undefined,
          });
          return;
        }
        if (scrollEntry) {
          const value = scrollEntry.values.map((entryValue) => staticStyleValue(entryValue)).find((found) => found !== null && SCROLL_VALUE.test(found));
          context.report({
            messageId: "missing",
            node: opening.name,
            data: { name, overflow: `${scrollEntry.name}: ${JSON.stringify(value)}`, replacement: 'scrollbarWidth: "thin"' },
          });
          return;
        }
        const declaration = scrollDeclaration as NonNullable<typeof scrollDeclaration>;
        const property = declaration.prop.replace(/[A-Z]/g, (char) => `-${char.toLowerCase()}`);
        context.report({
          messageId: "missing",
          node: opening.name,
          data: { name, overflow: `${property}: ${declaration.value}`, replacement: "scrollbar-width: thin" },
        });
      },
    };
  },
});
