import { defineRule, type ESTree, type Fixer, type Node } from "@oxlint/plugins";
import {
  type ClassLiteral,
  type ClassToken,
  classLiteralsOfAttribute,
  classLoc,
  DEFAULT_ATTRIBUTES,
  DEFAULT_CALLEES,
  splitClasses,
} from "../utils/classes.ts";
import { CssLookup } from "../utils/css.ts";
import { cssLengthToPx, fontShorthandSize, mobileFontSize } from "../utils/font-size.ts";
import { DEFAULT_STYLE_ATTRIBUTES, propertyKey, StyleResolver, staticStyleValue, styleEntries } from "../utils/styles.ts";

interface Options {
  /** Regex for components that render a text field (their `className` / `style` overrides are checked). */
  componentPattern?: string;
  /** Theme font sizes in px, for example `{ "body": 16, "caption": 12 }` for `text-body`. */
  fontSizes?: Record<string, number>;
  /** Min-width breakpoint names. */
  breakpoints?: string[];
  /** Breakpoint used in the quick-fix: `text-sm` to `text-base md:text-sm`. */
  desktopBreakpoint?: string;
  attributes?: string[];
  callees?: string[];
  styleAttributes?: string[];
}

const MIN_SIZE = 16;
const DEFAULT_COMPONENT_PATTERN = "(^|[a-z])(Input|Textarea|TextArea|TextField)$";
/** Input types without text entry: no zoom. */
const NON_TEXT_TYPES = new Set(["checkbox", "radio", "range", "color", "file", "hidden", "submit", "button", "reset", "image"]);

type Source =
  | { kind: "class"; px: number; token: ClassToken; literal: ClassLiteral; found: string }
  | { kind: "node"; px: number; node: ESTree.Node; found: string };

function attributeValue(opening: ESTree.JSXOpeningElement, name: string): ESTree.JSXAttribute | null {
  for (const attribute of opening.attributes) {
    if (attribute.type === "JSXAttribute" && attribute.name.type === "JSXIdentifier" && attribute.name.name === name) return attribute;
  }
  return null;
}

function staticAttribute(attribute: ESTree.JSXAttribute | null): string | null | undefined {
  if (!attribute) return undefined;
  const value = attribute.value;
  if (!value) return "true";
  if (value.type === "Literal") return String(value.value);
  if (value.type === "JSXExpressionContainer" && value.expression.type === "Literal") return String(value.expression.value);
  return null;
}

/** Mobile value of a StyleX conditional value: `default`, overridden by `@media (max-width: …)`. */
function mobileStyleValue(node: ESTree.Node): ESTree.Node | null {
  if (node.type !== "ObjectExpression") return node;
  let base: ESTree.Node | null = null;
  let max: ESTree.Node | null = null;
  for (const property of node.properties) {
    if (property.type !== "Property") continue;
    const key = propertyKey(property);
    if (key === "default") base = property.value;
    else if (key && /max-width/.test(key)) max = property.value;
  }
  const value = max ?? base;
  return value ? mobileStyleValue(value) : null;
}

export default defineRule({
  meta: {
    type: "problem",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/input-font-size.md",
      description:
        "Text fields need at least 16px text on phones: iOS Safari zooms into inputs below 16px when they get focus. Checks Tailwind, inline styles, StyleX and stylesheets.",
    },
    hasSuggestions: true,
    messages: {
      tooSmall:
        "`{{ found }}` makes this {{ element }} {{ px }}px on phones. iOS Safari zooms in below 16px on focus; use 16px on phones{{ hint }}.",
      inherited:
        "This {{ element }} inherits {{ px }}px from `{{ found }}` on phones. iOS Safari zooms in below 16px on focus; set 16px on the field{{ hint }}.",
      useBase: "Use `{{ replacement }}`",
    },
    schema: [
      {
        type: "object",
        properties: {
          componentPattern: { type: "string" },
          fontSizes: { type: "object", additionalProperties: { type: "number" } },
          breakpoints: { type: "array", items: { type: "string" } },
          desktopBreakpoint: { type: "string" },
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
    const componentPattern = new RegExp(options.componentPattern ?? DEFAULT_COMPONENT_PATTERN);
    const fontSizes = options.fontSizes ?? {};
    const breakpoints = options.breakpoints;
    const desktop = options.desktopBreakpoint ?? "md";
    const classAttributes = options.attributes ?? DEFAULT_ATTRIBUTES;
    const callees = options.callees ?? DEFAULT_CALLEES;
    const styleAttributes = options.styleAttributes ?? DEFAULT_STYLE_ATTRIBUTES;
    const styles = new StyleResolver(context.sourceCode.ast as unknown as ESTree.Program);
    const css = CssLookup.for(context);

    /** What kind of text field an element is, or `null`. */
    function fieldKind(opening: ESTree.JSXOpeningElement): { label: string; host: boolean } | null {
      if (opening.name.type !== "JSXIdentifier" && opening.name.type !== "JSXMemberExpression") return null;
      if (opening.name.type === "JSXIdentifier") {
        const name = opening.name.name;
        if (name === "input") {
          const type = staticAttribute(attributeValue(opening, "type"));
          if (type && NON_TEXT_TYPES.has(type)) return null;
          return { label: "input", host: true };
        }
        if (name === "textarea" || name === "select") return { label: name, host: true };
        if (/^[a-z]/.test(name)) {
          const editable = staticAttribute(attributeValue(opening, "contentEditable"));
          return editable && editable !== "false" ? { label: "editable element", host: true } : null;
        }
        return componentPattern.test(name) ? { label: `\`<${name}>\``, host: false } : null;
      }
      const name = opening.name.property.name;
      return componentPattern.test(name) ? { label: `\`<${context.sourceCode.getText(opening.name as Node)}>\``, host: false } : null;
    }

    /** The font size an element sets for phones, from the most specific source. `undefined` if it sets none. */
    function ownSize(opening: ESTree.JSXOpeningElement): Source | undefined {
      // Inline styles and StyleX override classes.
      for (const object of styles.objectsOfElement(opening, styleAttributes)) {
        for (const entry of styleEntries(object)) {
          if (entry.name !== "fontSize" && entry.name !== "font") continue;
          const value = mobileStyleValue(entry.property.value);
          const text = value ? staticStyleValue(value) : null;
          if (text === null) return undefined;
          const px = entry.name === "font" ? fontShorthandSize(text) : cssLengthToPx(text);
          if (px === null) return undefined;
          return { kind: "node", px, node: value as ESTree.Node, found: `${entry.name}: ${text}` };
        }
      }

      const literals: ClassLiteral[] = [];
      for (const attribute of opening.attributes) {
        if (attribute.type !== "JSXAttribute" || attribute.name.type !== "JSXIdentifier") continue;
        if (classAttributes.includes(attribute.name.name)) literals.push(...classLiteralsOfAttribute(context, attribute, callees));
      }
      const tokens = literals.flatMap((literal) => splitClasses(literal.value).map((token) => ({ token, literal })));
      const sheet = css.ofElement(opening, classAttributes, callees);
      const mobile = mobileFontSize([...tokens.map(({ token }) => token), ...sheet.applied], fontSizes, breakpoints);
      if (mobile) {
        const literal = tokens.find(({ token }) => token === mobile.token)?.literal;
        if (literal) return { kind: "class", px: mobile.px, token: mobile.token, literal, found: mobile.token.raw };
        return { kind: "node", px: mobile.px, node: opening, found: `@apply ${mobile.token.raw}` };
      }

      const declaration = sheet.declarations.find((d) => !d.conditional && (d.prop === "fontSize" || d.prop === "font"));
      if (declaration) {
        const px = declaration.prop === "font" ? fontShorthandSize(declaration.value) : cssLengthToPx(declaration.value);
        if (px === null) return undefined;
        return { kind: "node", px, node: opening, found: `.${declaration.className} { ${declaration.prop}: ${declaration.value} }` };
      }
      return undefined;
    }

    return {
      JSXElement(node: ESTree.JSXElement) {
        const opening = node.openingElement;
        const kind = fieldKind(opening);
        if (!kind) return;

        let source = ownSize(opening);
        let inherited = false;
        // Tailwind's preflight sets `font: inherit` on fields, so a host field takes its parent's size.
        if (source === undefined && kind.host) {
          const ancestors = context.sourceCode.getAncestors(node as Node) as unknown as ESTree.Node[];
          for (let i = ancestors.length - 1; i >= 0 && source === undefined; i--) {
            const ancestor = ancestors[i];
            if (ancestor?.type === "JSXElement") source = ownSize(ancestor.openingElement);
          }
          inherited = source !== undefined;
        }
        if (!source || source.px >= MIN_SIZE) return;

        const px = String(Math.round(source.px * 100) / 100);
        const replacement =
          source.kind === "class" && !inherited && source.token.variants.length === 0
            ? `text-base ${desktop}:${source.token.raw}`
            : null;
        const hint = replacement ? ` (\`${replacement}\`)` : "";
        const suggest = [];
        if (source.kind === "class" && replacement && source.literal.valueStart !== null && !source.literal.via) {
          const start = source.literal.valueStart + source.token.offset;
          const end = start + source.token.raw.length;
          suggest.push({ messageId: "useBase", data: { replacement }, fix: (fixer: Fixer) => fixer.replaceTextRange([start, end], replacement) });
        }

        const location =
          inherited || source.kind === "node"
            ? { node: inherited ? opening : source.kind === "node" ? source.node : opening }
            : { loc: source.literal.via ? source.literal.via.loc : classLoc(context, source.literal, source.token) };
        context.report({
          messageId: inherited ? "inherited" : "tooSmall",
          ...location,
          data: { found: source.found, element: kind.label, px, hint },
          suggest,
        } as Parameters<typeof context.report>[0]);
      },
    };
  },
});
