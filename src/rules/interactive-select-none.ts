import { defineRule, type ESTree } from "@oxlint/plugins";
import { type ClassOptions, DEFAULT_ATTRIBUTES, DEFAULT_CALLEES, classLiteralsOfAttribute, hasUnresolvedClasses, splitClasses } from "../utils/classes.ts";
import { fileMatches } from "../utils/files.ts";
import { INTERACTIVE_ROLES } from "../utils/hit-slop.ts";
import { appendClassFix, attribute, classAttributeOf, mayCarryClasses, stringAttribute } from "../utils/jsx.ts";
import { DEFAULT_STYLE_ATTRIBUTES, type StyleOptions, StyleResolver, propertyKey } from "../utils/styles.ts";

interface Options extends ClassOptions, StyleOptions {
  /** Files to skip, globs relative to the package root. */
  ignore?: string[];
}

/** Any `select-*` utility is a decision: `select-none`, or `select-text` / `select-all` on a control whose text should be copied. */
const SELECT_CLASS = /^select-(none|text|all|auto)$/;
/** `user-select` in style objects, camelCase or kebab-case, with or without the WebKit prefix. */
const USER_SELECT = /^(userSelect|WebkitUserSelect|webkitUserSelect|user-select|-webkit-user-select)$/;
/** Roles whose text is content, not a label: links stay copyable, spinbuttons hold an editable value. */
const SKIPPED_ROLES = new Set(["link", "scrollbar", "spinbutton"]);

export default defineRule({
  meta: {
    type: "suggestion",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/interactive-select-none.md",
      description: "Clickable elements set `select-none`, so a double click or a drag doesn't select their label.",
    },
    fixable: "code",
    messages: {
      missingSelectNone: "`<{{ name }}>` is clickable but has no `select-none`. A double click or a drag across it selects its label.",
    },
    schema: [
      {
        type: "object",
        properties: {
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
    const attributes = options.attributes ?? DEFAULT_ATTRIBUTES;
    const callees = options.callees ?? DEFAULT_CALLEES;
    const styleAttributes = options.styleAttributes ?? DEFAULT_STYLE_ATTRIBUTES;
    const styles = new StyleResolver(context.sourceCode.ast as unknown as ESTree.Program);

    /**
     * Intrinsic elements with a label you click: `"control"` for buttons, summaries, links without
     * `href` and interactive roles, `"handler"` for any other element with `onClick`. Only `onClick`:
     * `onMouseDown` / `onPointerDown` alone are usually wrappers that stop propagation. Components
     * set it where they render the element.
     */
    function clickable(element: ESTree.JSXOpeningElement): "control" | "handler" | null {
      if (element.name.type !== "JSXIdentifier" || !/^[a-z]/.test(element.name.name)) return null;
      const tag = element.name.name;
      if (stringAttribute(element, "aria-hidden") === "true") return null;
      // Inputs and selects have no label to select.
      if (tag === "input" || tag === "select" || tag === "textarea" || tag === "option") return null;
      // An explicit role wins: `<a href="#" role="button">` is a control.
      const role = stringAttribute(element, "role");
      if (role && INTERACTIVE_ROLES.has(role)) return SKIPPED_ROLES.has(role) ? null : "control";
      // Links with `href` are content: their text stays copyable.
      if (tag === "a") return !attribute(element, "href") && attribute(element, "onClick") ? "control" : null;
      if (tag === "button" || tag === "summary") return "control";
      return attribute(element, "onClick") ? "handler" : null;
    }

    /** Whether inline styles or StyleX on the element set `user-select`, in any condition. */
    function stylesUserSelect(element: ESTree.JSXOpeningElement): boolean {
      const visit = (object: ESTree.ObjectExpression): boolean =>
        object.properties.some((property) => {
          const key = propertyKey(property);
          if (!key || property.type !== "Property") return false;
          if (USER_SELECT.test(key)) return true;
          return /^[:@]/.test(key) && property.value.type === "ObjectExpression" && visit(property.value);
        });
      return styles.objectsOfElement(element, styleAttributes).some(visit);
    }

    return {
      JSXOpeningElement(element: ESTree.JSXOpeningElement) {
        const kind = clickable(element);
        if (!kind) return;
        const name = (element.name as ESTree.JSXIdentifier).name;
        const classAttribute = classAttributeOf(element, attributes);
        const literals = classAttribute ? classLiteralsOfAttribute(context, classAttribute, callees) : [];
        if (literals.some((literal) => splitClasses(literal.value).some((token) => SELECT_CLASS.test(token.utility)))) return;
        if (stylesUserSelect(element)) return;
        if (hasUnresolvedClasses(literals) || mayCarryClasses(element, classAttribute, styles)) return;
        // `select-none` is inherited: on a clickable card or table row it would also block copying the content inside, so no fix.
        const fix = kind === "control" ? appendClassFix(element, classAttribute, attributes, "select-none") : undefined;
        context.report({ messageId: "missingSelectNone", node: element.name, data: { name }, fix });
      },
    };
  },
});
