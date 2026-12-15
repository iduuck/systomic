import { defineRule, type ESTree, type Fixer, type Node } from "@oxlint/plugins";
import { type ClassLiteral, type ClassOptions, DEFAULT_ATTRIBUTES, DEFAULT_CALLEES, classLiteralsOfAttribute, classLoc, hasUnresolvedClasses, splitClasses } from "../utils/classes.ts";
import { fileMatches } from "../utils/files.ts";
import { INTERACTIVE_ROLES } from "../utils/hit-slop.ts";
import { appendClassFix, attribute, classAttributeOf, hasClickHandler, mayCarryClasses, stringAttribute } from "../utils/jsx.ts";
import { DEFAULT_STYLE_ATTRIBUTES, type StyleOptions, StyleResolver, propertyKey, staticStyleValue } from "../utils/styles.ts";

type Cursor = "pointer" | "default";

interface Options extends ClassOptions, StyleOptions {
  /** The team's choice for clickable elements: `"pointer"` (every one shows the hand) or `"default"` (the arrow, like native buttons). */
  cursor?: Cursor;
  /** Files to skip, globs relative to the package root. */
  ignore?: string[];
}

/** Input types you click; text-like inputs keep their text cursor. */
const CLICKABLE_INPUTS = new Set(["checkbox", "radio", "submit", "button", "reset", "file", "range", "color", "image"]);
const CURSOR_CLASS = /^cursor-(.+)$/;

export default defineRule({
  meta: {
    type: "suggestion",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/interactive-cursor.md",
      description: "Clickable elements use one cursor across the product: `cursor-pointer` everywhere, or the default arrow everywhere.",
    },
    fixable: "code",
    messages: {
      missingPointer: "`<{{ name }}>` is clickable but has no `cursor-pointer`. Clickable elements show the pointer cursor in this product.",
      unexpectedPointer: "`<{{ name }}>` sets `{{ found }}`. Clickable elements keep the default cursor in this product, like native buttons.",
    },
    schema: [
      {
        type: "object",
        properties: {
          cursor: { enum: ["pointer", "default"] },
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
    const mode: Cursor = options.cursor ?? "pointer";
    const attributes = options.attributes ?? DEFAULT_ATTRIBUTES;
    const callees = options.callees ?? DEFAULT_CALLEES;
    const styleAttributes = options.styleAttributes ?? DEFAULT_STYLE_ATTRIBUTES;
    const styles = new StyleResolver(context.sourceCode.ast as unknown as ESTree.Program);

    /** Intrinsic elements only: components set their cursor where they render the element. */
    function isClickable(element: ESTree.JSXOpeningElement): boolean {
      if (element.name.type !== "JSXIdentifier" || !/^[a-z]/.test(element.name.name)) return false;
      const tag = element.name.name;
      if (stringAttribute(element, "aria-hidden") === "true") return false;
      // Links with `href` already get the pointer from the browser.
      if (tag === "a") return !attribute(element, "href") && hasClickHandler(element);
      if (tag === "button" || tag === "select" || tag === "summary") return true;
      if (tag === "input") return CLICKABLE_INPUTS.has(stringAttribute(element, "type") ?? "text");
      const role = stringAttribute(element, "role");
      if (role && INTERACTIVE_ROLES.has(role) && role !== "scrollbar") return true;
      return hasClickHandler(element);
    }

    /** Cursor values set through `style` / StyleX on the element, with their nodes. */
    function styleCursors(element: ESTree.JSXOpeningElement): { value: string | null; node: ESTree.Node }[] {
      const out: { value: string | null; node: ESTree.Node }[] = [];
      const visit = (object: ESTree.ObjectExpression) => {
        for (const property of object.properties) {
          const key = propertyKey(property);
          if (!key || property.type !== "Property") continue;
          if (property.value.type === "ObjectExpression") {
            // StyleX conditions: `cursor: { default: "pointer", ":disabled": "not-allowed" }`, `":hover": { cursor: … }`.
            if (key === "cursor") {
              for (const inner of property.value.properties) {
                if (inner.type === "Property") out.push({ value: staticStyleValue(inner.value as ESTree.Node), node: inner.value as ESTree.Node });
              }
            } else if (/^[:@]/.test(key)) {
              visit(property.value);
            }
            continue;
          }
          if (key === "cursor") out.push({ value: staticStyleValue(property.value as ESTree.Node), node: property.value as ESTree.Node });
        }
      };
      for (const object of styles.objectsOfElement(element, styleAttributes)) visit(object);
      return out;
    }

    /** Remove one class and the space before (or after) it. */
    function removeClassFix(literal: ClassLiteral, offset: number, length: number) {
      if (literal.valueStart === null) return undefined;
      let start = offset;
      let end = offset + length;
      if (start > 0 && /\s/.test(literal.value[start - 1] as string)) start--;
      else if (/\s/.test(literal.value[end] ?? "")) end++;
      const base = literal.valueStart;
      return (fixer: Fixer) => fixer.removeRange([base + start, base + end]);
    }

    return {
      JSXOpeningElement(element: ESTree.JSXOpeningElement) {
        if (!isClickable(element)) return;
        const name = (element.name as ESTree.JSXIdentifier).name;
        const classAttribute = classAttributeOf(element, attributes);
        const literals = classAttribute ? classLiteralsOfAttribute(context, classAttribute, callees) : [];
        const cursorTokens = literals.flatMap((literal) =>
          splitClasses(literal.value)
            .filter((token) => CURSOR_CLASS.test(token.utility))
            .map((token) => ({ literal, token })),
        );
        const cursors = styleCursors(element);

        if (mode === "default") {
          for (const { literal, token } of cursorTokens) {
            if (token.utility !== "cursor-pointer" || literal.foreign) continue;
            context.report({
              messageId: "unexpectedPointer",
              loc: classLoc(context, literal, token),
              data: { name, found: token.raw },
              fix: removeClassFix(literal, token.offset, token.raw.length),
            });
          }
          for (const cursor of cursors) {
            if (cursor.value !== "pointer") continue;
            context.report({ messageId: "unexpectedPointer", node: cursor.node, data: { name, found: `cursor: ${context.sourceCode.getText(cursor.node as Node)}` } });
          }
          return;
        }

        // Pointer: any cursor class or style counts as a decision (`cursor-grab` on a handle, `cursor-not-allowed`).
        if (cursorTokens.length > 0 || cursors.length > 0) return;
        if (hasUnresolvedClasses(literals) || mayCarryClasses(element, classAttribute, styles)) return;
        const fix = appendClassFix(element, classAttribute, attributes, "cursor-pointer");
        context.report({ messageId: "missingPointer", node: element.name, data: { name }, fix });
      },
    };
  },
});
