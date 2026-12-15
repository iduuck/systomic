import { defineRule, type ESTree, type Fixer, type Node } from "@oxlint/plugins";
import {
  type ClassLiteral,
  classLiteralsOfAttribute,
  hasUnresolvedClasses,
  DEFAULT_ATTRIBUTES,
  DEFAULT_CALLEES,
  splitClasses,
} from "../utils/classes.ts";
import { CssLookup, type ElementCss } from "../utils/css.ts";
import { DEFAULT_STYLE_ATTRIBUTES, StyleResolver, staticStyleValue, styleEntries } from "../utils/styles.ts";

interface Options {
  /** Regex for JSX names of positioned overlay content. */
  overlayPattern?: string;
  /** Extra component names that are positioned overlays (for example a design-system `Dropdown.Panel`). */
  overlays?: string[];
  /** ARIA roles of positioned overlays. */
  roles?: string[];
  /** Only accept an origin that comes from a CSS variable (the trigger-aware origin of the popover library). */
  requireVariable?: boolean;
  attributes?: string[];
  callees?: string[];
  styleAttributes?: string[];
}

/**
 * Content of positioned overlays from Radix, Base UI, Ark, React Aria and shadcn-style wrappers.
 * Dialogs, sheets and drawers are not here: they are centered or slide in, so their default origin is right.
 */
const DEFAULT_OVERLAY_PATTERN =
  "^(Popover|DropdownMenu|Dropdown|Menu|ContextMenu|Menubar|Select|Combobox|Autocomplete|Tooltip|HoverCard|PreviewCard|NavigationMenu)\\.?(Content|SubContent|Popup|Positioner|Viewport|Panel)$";
const DEFAULT_OVERLAY_REGEX = new RegExp(DEFAULT_OVERLAY_PATTERN);
const DEFAULT_ROLES = ["menu", "listbox", "tooltip"];

const MOTION_PROPS = new Set(["initial", "animate", "exit", "whileHover", "whileTap", "whileFocus", "whileInView", "whileDrag"]);
const SCALE_KEYS = new Set(["scale", "scaleX", "scaleY"]);
const ORIGIN_KEYS = new Set(["transformOrigin", "originX", "originY"]);

/** `zoom-in-95` / `zoom-out` (tw-animate-css, tailwindcss-animate) are always animations. */
const ZOOM_CLASS = /^zoom-(in|out)(-|$)/;
const SCALE_CLASS = /^scale(-[xy])?-/;
const TRANSITION_CLASS = /^(transition|animate-)/;
const ORIGIN_CLASS = /^origin-/;
const SIDE_VARIANT = /^(data-\[side[=\]]|data-side|group-data-\[side)/;

const RADIX_ORIGINS: Record<string, string> = {
  DropdownMenu: "--radix-dropdown-menu-content-transform-origin",
  ContextMenu: "--radix-context-menu-content-transform-origin",
  Menubar: "--radix-menubar-content-transform-origin",
  Popover: "--radix-popover-content-transform-origin",
  Tooltip: "--radix-tooltip-content-transform-origin",
  HoverCard: "--radix-hover-card-content-transform-origin",
  Select: "--radix-select-content-transform-origin",
};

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

function rootName(name: ESTree.JSXElementName): string | null {
  let current: ESTree.JSXElementName | ESTree.JSXMemberExpression["object"] = name;
  while (current.type === "JSXMemberExpression") current = current.object;
  return current.type === "JSXIdentifier" ? current.name : null;
}

function attribute(opening: ESTree.JSXOpeningElement, name: string): ESTree.JSXAttribute | null {
  for (const item of opening.attributes) {
    if (item.type === "JSXAttribute" && item.name.type === "JSXIdentifier" && item.name.name === name) return item;
  }
  return null;
}

function expressionOf(attr: ESTree.JSXAttribute | null): ESTree.Node | null {
  const value = attr?.value;
  if (!value) return null;
  if (value.type === "JSXExpressionContainer") return value.expression.type === "JSXEmptyExpression" ? null : value.expression;
  return value;
}

/** Whether an object literal (or anything inside it) has a scale key. */
function hasKeyDeep(node: ESTree.Node | null | undefined, keys: Set<string>, depth = 0): boolean {
  if (!node || depth > 6) return false;
  if (node.type === "ObjectExpression") {
    return node.properties.some((property) => {
      if (property.type !== "Property") return false;
      const key = property.key.type === "Identifier" ? property.key.name : property.key.type === "Literal" ? String(property.key.value) : "";
      return keys.has(key) || hasKeyDeep(property.value, keys, depth + 1);
    });
  }
  if (node.type === "ConditionalExpression") {
    return hasKeyDeep(node.consequent, keys, depth + 1) || hasKeyDeep(node.alternate, keys, depth + 1);
  }
  return false;
}

/** Whether any string in a style value subtree mentions `scale(`. */
function mentionsScale(node: ESTree.Node | null | undefined, depth = 0): boolean {
  if (!node || depth > 6) return false;
  const text = staticStyleValue(node);
  if (text !== null) return /\bscale(3d|X|Y|Z)?\(/.test(text);
  if (node.type === "ConditionalExpression") return mentionsScale(node.consequent, depth + 1) || mentionsScale(node.alternate, depth + 1);
  if (node.type === "LogicalExpression") return mentionsScale(node.left, depth + 1) || mentionsScale(node.right, depth + 1);
  if (node.type === "TemplateLiteral") return node.quasis.some((quasi) => /\bscale(3d|X|Y|Z)?\(/.test(quasi.value.raw));
  if (node.type === "ObjectExpression") {
    return node.properties.some(
      (property) =>
        property.type === "Property" &&
        (SCALE_KEYS.has(property.key.type === "Identifier" ? property.key.name : "") || mentionsScale(property.value, depth + 1)),
    );
  }
  return false;
}

export default defineRule({
  meta: {
    type: "problem",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/origin-aware-scale.md",
      description:
        "Positioned overlays (dropdowns, popovers, menus, tooltips) that scale in must scale from their trigger: set `transform-origin`. Covers Tailwind, inline styles, StyleX and Motion.",
    },
    hasSuggestions: true,
    messages: {
      missingOrigin:
        "`<{{ element }}>` scales from its center, away from the trigger. Set the transform origin to {{ hint }}.",
      addOrigin: "Add `{{ className }}`",
    },
    schema: [
      {
        type: "object",
        properties: {
          overlayPattern: { type: "string" },
          overlays: { type: "array", items: { type: "string" } },
          roles: { type: "array", items: { type: "string" } },
          requireVariable: { type: "boolean" },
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
    const overlayPattern = options.overlayPattern ? new RegExp(options.overlayPattern) : DEFAULT_OVERLAY_REGEX;
    const overlays = new Set(options.overlays ?? []);
    const roles = options.roles ?? DEFAULT_ROLES;
    const requireVariable = options.requireVariable ?? false;
    const classAttributes = options.attributes ?? DEFAULT_ATTRIBUTES;
    const callees = options.callees ?? DEFAULT_CALLEES;
    const styleAttributes = options.styleAttributes ?? DEFAULT_STYLE_ATTRIBUTES;
    const program = context.sourceCode.ast as unknown as ESTree.Program;
    const styles = new StyleResolver(program);
    const css = CssLookup.for(context);
    const cssCache = new Map<ESTree.JSXOpeningElement, ElementCss>();
    const cssOf = (opening: ESTree.JSXOpeningElement): ElementCss => {
      let result = cssCache.get(opening);
      if (!result) {
        result = css.ofElement(opening, classAttributes, callees);
        cssCache.set(opening, result);
      }
      return result;
    };
    const SCALE_FN = /\bscale(3d|X|Y|Z)?\(/;

    /** Local name to import source. */
    const imports = new Map<string, string>();
    for (const statement of program.body) {
      if (statement.type !== "ImportDeclaration") continue;
      for (const specifier of statement.specifiers) imports.set(specifier.local.name, statement.source.value);
    }

    function classLiterals(opening: ESTree.JSXOpeningElement): ClassLiteral[] {
      const out: ClassLiteral[] = [];
      for (const item of opening.attributes) {
        if (item.type !== "JSXAttribute" || item.name.type !== "JSXIdentifier") continue;
        if (classAttributes.includes(item.name.name)) out.push(...classLiteralsOfAttribute(context, item, callees));
      }
      return out;
    }

    function isOverlay(opening: ESTree.JSXOpeningElement): boolean {
      const name = jsxName(opening.name);
      if (overlays.has(name) || overlayPattern.test(name)) return true;
      const role = expressionOf(attribute(opening, "role"));
      if (role && staticStyleValue(role) !== null && roles.includes(staticStyleValue(role) as string)) return true;
      if (
        classLiterals(opening).some(
          (literal) =>
            literal.value.includes("side") &&
            splitClasses(literal.value).some((token) => token.variants.some((variant) => SIDE_VARIANT.test(variant))),
        )
      ) {
        return true;
      }
      // Stylesheets: `.menu[data-side="bottom"]`, or `@apply data-[side=bottom]:…`.
      if (!css.hasDataSide) return false;
      const sheet = cssOf(opening);
      return (
        sheet.selectors.some((selector) => /\[data-side/.test(selector)) ||
        sheet.applied.some((token) => token.variants.some((variant) => SIDE_VARIANT.test(variant)))
      );
    }

    /**
     * The overlay an element renders, as the list of opening elements whose props end up on the same DOM node:
     * the element itself, or `<Content asChild><motion.div /></Content>`, or `<Popup render={<motion.div />} />`.
     */
    function overlayParts(element: ESTree.JSXElement): { parts: ESTree.JSXOpeningElement[]; overlay: ESTree.JSXOpeningElement } | null {
      const opening = element.openingElement;
      // `asChild` content is checked through its child.
      if (attribute(opening, "asChild")) return null;
      const parent = element.parent as ESTree.Node | undefined;
      if (parent?.type === "JSXElement" && attribute(parent.openingElement, "asChild") && isOverlay(parent.openingElement)) {
        return { parts: [parent.openingElement, opening], overlay: parent.openingElement };
      }
      if (parent?.type === "JSXExpressionContainer") {
        const attr = parent.parent as ESTree.Node | undefined;
        const owner = attr?.parent as ESTree.Node | undefined;
        if (
          attr?.type === "JSXAttribute" &&
          attr.name.type === "JSXIdentifier" &&
          attr.name.name === "render" &&
          owner?.type === "JSXOpeningElement" &&
          isOverlay(owner)
        ) {
          return { parts: [owner, opening], overlay: owner };
        }
      }
      return isOverlay(opening) ? { parts: [opening], overlay: opening } : null;
    }

    function scales(parts: ESTree.JSXOpeningElement[]): boolean {
      for (const opening of parts) {
        // Tailwind, including utilities `@apply`'d in stylesheets.
        const sheet = cssOf(opening);
        const tokens = [...classLiterals(opening).flatMap((literal) => splitClasses(literal.value)), ...sheet.applied];
        const transitions = tokens.some((token) => TRANSITION_CLASS.test(token.utility));
        if (
          tokens.some(
            (token) =>
              ZOOM_CLASS.test(token.utility) || (SCALE_CLASS.test(token.utility) && (token.variants.length > 0 || transitions)),
          )
        ) {
          return true;
        }
        // Stylesheets (CSS modules, imported or configured stylesheets)
        const cssTransition = sheet.declarations.some((d) => d.prop === "transition" || d.prop === "transitionProperty");
        if (
          sheet.declarations.some(
            (d) =>
              (d.prop === "scale" || (d.prop === "transform" && SCALE_FN.test(d.value))) && (d.conditional || cssTransition),
          ) ||
          sheet.keyframes.some((d) => d.prop === "scale" || (d.prop === "transform" && SCALE_FN.test(d.value)))
        ) {
          return true;
        }
        // Motion
        for (const prop of MOTION_PROPS) {
          if (hasKeyDeep(expressionOf(attribute(opening, prop)), SCALE_KEYS)) return true;
        }
        const variants = expressionOf(attribute(opening, "variants"));
        if (hasKeyDeep(variants?.type === "Identifier" ? localInit(variants.name) : variants, SCALE_KEYS)) return true;
        // Inline styles and StyleX
        for (const object of styles.objectsOfElement(opening, styleAttributes)) {
          for (const entry of styleEntries(object)) {
            if (SCALE_KEYS.has(entry.name) && (entry.values.length > 1 || hasTransition(object))) return true;
            if (entry.name === "transform" && entry.values.some((value) => mentionsScale(value))) {
              if (entry.values.length > 1 || hasTransition(object)) return true;
            }
            if (entry.name === "animationName") {
              for (const value of entry.values) {
                if (value.type === "Identifier" && mentionsScale(keyframesOf(value.name))) return true;
              }
            }
          }
        }
      }
      return false;
    }

    function hasTransition(object: ESTree.ObjectExpression): boolean {
      return styleEntries(object).some((entry) => entry.name === "transition" || entry.name === "transitionProperty");
    }

    function localInit(name: string): ESTree.Node | null {
      for (const statement of program.body) {
        const declaration =
          statement.type === "ExportNamedDeclaration" ? (statement.declaration as ESTree.Node | null) : (statement as ESTree.Node);
        if (declaration?.type !== "VariableDeclaration") continue;
        for (const declarator of declaration.declarations) {
          if (declarator.id.type === "Identifier" && declarator.id.name === name) return declarator.init ?? null;
        }
      }
      return null;
    }

    /** `const fadeIn = stylex.keyframes({ ... })` */
    function keyframesOf(name: string): ESTree.Node | null {
      const init = localInit(name);
      if (init?.type !== "CallExpression") return null;
      const callee = init.callee;
      const isKeyframes =
        (callee.type === "Identifier" && callee.name === "keyframes") ||
        (callee.type === "MemberExpression" && callee.property.type === "Identifier" && callee.property.name === "keyframes");
      return isKeyframes ? (init.arguments[0] as ESTree.Node | undefined) ?? null : null;
    }

    const acceptsValue = (value: string) => !requireVariable || /var\(|--/.test(value);

    function setsOrigin(parts: ESTree.JSXOpeningElement[]): boolean {
      for (const opening of parts) {
        // A `tv()` slot we can't resolve may set the origin.
        for (const item of opening.attributes) {
          if (item.type !== "JSXAttribute" || item.name.type !== "JSXIdentifier" || !classAttributes.includes(item.name.name)) continue;
          if (hasUnresolvedClasses(classLiteralsOfAttribute(context, item, callees))) return true;
        }
        for (const literal of classLiterals(opening)) {
          if (splitClasses(literal.value).some((token) => ORIGIN_CLASS.test(token.utility) && acceptsValue(token.utility))) {
            return true;
          }
        }
        const sheet = cssOf(opening);
        if (sheet.applied.some((token) => ORIGIN_CLASS.test(token.utility) && acceptsValue(token.utility))) return true;
        if (sheet.declarations.some((d) => d.prop === "transformOrigin" && acceptsValue(d.value))) return true;
        const motionStyle = expressionOf(attribute(opening, "style"));
        const objects = styles.objectsOfElement(opening, styleAttributes);
        if (motionStyle?.type === "ObjectExpression" && !objects.includes(motionStyle)) objects.push(motionStyle);
        for (const object of objects) {
          for (const entry of styleEntries(object)) {
            if (!ORIGIN_KEYS.has(entry.name)) continue;
            // originX / originY (Motion) are numbers relative to the element; accept them as set.
            if (entry.name !== "transformOrigin" || entry.values.some((value) => acceptsValue(staticStyleValue(value) ?? "--dynamic"))) {
              return true;
            }
          }
        }
      }
      return false;
    }

    /** The trigger-aware origin for the overlay's library, if we know it. */
    function originVariable(overlay: ESTree.JSXOpeningElement): string | null {
      const root = rootName(overlay.name);
      const source = root ? imports.get(root) : undefined;
      if (!source) return null;
      if (source.startsWith("@base-ui") || source.startsWith("@base-ui-components")) return "--transform-origin";
      if (source.startsWith("@radix-ui/") || source === "radix-ui") {
        const name = jsxName(overlay.name);
        const key = Object.keys(RADIX_ORIGINS).find((prefix) => name.startsWith(prefix));
        return key ? (RADIX_ORIGINS[key] as string) : null;
      }
      return null;
    }

    return {
      JSXElement(node: ESTree.JSXElement) {
        const found = overlayParts(node);
        if (!found || !scales(found.parts) || setsOrigin(found.parts)) return;

        const variable = originVariable(found.overlay);
        const className = variable ? `origin-(${variable})` : null;
        const hint = variable
          ? `\`var(${variable})\` (\`${className}\`)`
          : "the side of the trigger, for example the popover library's origin variable (Radix `--radix-…-transform-origin`, Base UI `--transform-origin`)";

        const opening = node.openingElement;
        const classAttr = attribute(opening, "className") ?? attribute(found.overlay, "className");
        const value = classAttr?.value;
        const suggest =
          className && value?.type === "Literal" && typeof value.value === "string"
            ? [
                {
                  messageId: "addOrigin",
                  data: { className },
                  fix: (fixer: Fixer) => {
                    const raw = context.sourceCode.getText(value as Node);
                    const text = (value.value as string).trimEnd();
                    return fixer.replaceText(value as Node, `${raw[0]}${text}${text ? " " : ""}${className}${raw[0]}`);
                  },
                },
              ]
            : [];

        context.report({
          messageId: "missingOrigin",
          node: opening,
          data: { element: jsxName(opening.name), hint },
          suggest,
        });
      },
    };
  },
});
