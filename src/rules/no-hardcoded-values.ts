import { defineRule, type ESTree, type Node } from "@oxlint/plugins";
import { type ClassOptions, type ClassToken, classLoc, classVisitor, formatClass, replaceClassFix, splitClasses } from "../utils/classes.ts";
import { fileMatches } from "../utils/files.ts";
import { TAILWIND_RADII } from "../utils/radius.ts";
import { cssLengthToPx } from "../utils/font-size.ts";
import { DEFAULT_STYLE_ATTRIBUTES, type StyleOptions, StyleResolver, propertyKey, staticStyleValue, toCamelCase } from "../utils/styles.ts";

interface Options extends ClassOptions, StyleOptions {
  /** px per spacing step (`p-1`). Default `4` (Tailwind's `--spacing: 0.25rem`). */
  spacing?: number;
  /** Radius scale, merged over Tailwind's (`{ "card": 14 }` to `rounded-card`). Its names win over Tailwind's for the same value. */
  radii?: Record<string, number>;
  /** Font size scale, merged over Tailwind's. Its names win over Tailwind's for the same value. */
  fontSizes?: Record<string, number>;
  /** Merge `radii` and `fontSizes` over Tailwind's scales. `false` uses only the configured ones. Default `true`. */
  extendTailwind?: boolean;
  /** Report lengths. Default `true`. */
  lengths?: boolean;
  /** Report colors. Default `true`. */
  colors?: boolean;
  /** Classes or values that are fine, for example `["h-[1px]", "#000", 'fill="*"']`. `*` works as a wildcard. */
  allow?: string[];
  /** JSX elements (and their descendants) where hardcoded values are fine, for example `["svg"]`. `*` works as a wildcard. */
  ignoreElements?: string[];
  /** Files where hardcoded values are fine (globs relative to the package root), for example the design system itself. */
  ignore?: string[];
}

const SPACING = new Set(
  [
    "p", "px", "py", "pt", "pr", "pb", "pl", "ps", "pe",
    "m", "mx", "my", "mt", "mr", "mb", "ml", "ms", "me",
    "gap", "gap-x", "gap-y", "space-x", "space-y",
    "w", "h", "size", "min-w", "min-h", "max-w", "max-h",
    "inset", "inset-x", "inset-y", "top", "right", "bottom", "left", "start", "end",
    "translate-x", "translate-y", "indent", "basis",
    "scroll-m", "scroll-mx", "scroll-my", "scroll-mt", "scroll-mr", "scroll-mb", "scroll-ml",
    "scroll-p", "scroll-px", "scroll-py", "scroll-pt", "scroll-pr", "scroll-pb", "scroll-pl",
  ],
);
/** Utilities that take a bare px number (`ring-3`, `border-2`). */
const WIDTHS = /^(border(-[xytrblse])?|ring|ring-offset|outline|outline-offset|divide-[xy]|stroke|underline-offset|decoration)$/;
const RADIUS = /^rounded(-(t|r|b|l|s|e|tl|tr|br|bl|ss|se|es|ee))?$/;
const TAILWIND_FONT_SIZES: Record<string, number> = {
  xs: 12, sm: 14, base: 16, lg: 18, xl: 20, "2xl": 24, "3xl": 30, "4xl": 36, "5xl": 48, "6xl": 60, "7xl": 72, "8xl": 96, "9xl": 128,
};

const COLOR = /#[\da-f]{3,8}\b|\b(rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)\(/i;
const LENGTH = /(?<![\w-])-?\d*\.?\d+(px|rem)\b/;
const TOKEN_REFERENCE = /var\(|theme\(|--/;

const LENGTH_PROPERTIES = new Set([
  "padding", "paddingTop", "paddingRight", "paddingBottom", "paddingLeft", "paddingInline", "paddingBlock",
  "paddingInlineStart", "paddingInlineEnd", "paddingBlockStart", "paddingBlockEnd",
  "margin", "marginTop", "marginRight", "marginBottom", "marginLeft", "marginInline", "marginBlock",
  "marginInlineStart", "marginInlineEnd", "marginBlockStart", "marginBlockEnd",
  "gap", "rowGap", "columnGap", "width", "height", "minWidth", "minHeight", "maxWidth", "maxHeight",
  "inlineSize", "blockSize", "top", "right", "bottom", "left", "inset", "insetInline", "insetBlock",
  "fontSize", "lineHeight", "letterSpacing", "borderRadius", "borderTopLeftRadius", "borderTopRightRadius",
  "borderBottomLeftRadius", "borderBottomRightRadius", "borderWidth", "borderTopWidth", "borderRightWidth",
  "borderBottomWidth", "borderLeftWidth", "outlineWidth", "outlineOffset", "flexBasis",
]);
/** Unitless numbers that aren't px in React. */
const UNITLESS = new Set(["lineHeight"]);
const COLOR_PROPERTIES = new Set([
  "color", "background", "backgroundColor", "borderColor", "borderTopColor", "borderRightColor", "borderBottomColor",
  "borderLeftColor", "outlineColor", "fill", "stroke", "caretColor", "accentColor", "textDecorationColor", "stopColor",
]);
const COLOR_KEYWORDS = new Set(["transparent", "currentcolor", "inherit", "initial", "unset", "revert", "none", "auto"]);
const COLOR_ATTRIBUTES = new Set(["color", "fill", "stroke", "stopColor", "floodColor", "lightingColor", "bgcolor"]);

/** `p-[12px]` to `{ prefix: "p", value: "12px" }`; arbitrary properties `[height:12px]` to `{ prefix: null }`. */
function arbitrary(utility: string): { prefix: string | null; value: string } | null {
  const property = /^\[([a-z-]+):(.+)\]$/.exec(utility);
  if (property) return { prefix: null, value: (property[2] as string).replace(/_/g, " ") };
  const match = /^([a-z][a-z0-9-]*?)-\[(.+)\]$/.exec(utility);
  if (!match) return null;
  return { prefix: match[1] as string, value: (match[2] as string).replace(/^(length|color|size):/, "").replace(/_/g, " ") };
}

function globToRegExp(glob: string): RegExp {
  return new RegExp(`^${glob.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*")}$`);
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

const stepName = (steps: number) => String(steps);

/** Scale entries for value lookup: configured names first, so they win over Tailwind's names for the same value. */
function scaleEntries(tailwind: Record<string, number>, custom: Record<string, number> = {}, extend = true): [string, number][] {
  const own = Object.entries(custom);
  if (!extend) return own;
  return [...own, ...Object.entries(tailwind).filter(([name]) => !Object.hasOwn(custom, name))];
}

export default defineRule({
  meta: {
    type: "suggestion",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/no-hardcoded-values.md",
      description: "Hardcoded lengths and colors in classes, inline styles, StyleX and color attributes. Autofix to the scale where it fits.",
    },
    fixable: "code",
    messages: {
      lengthOnScale: "`{{ found }}` hardcodes a length. {{ px }}px is `{{ replacement }}` on the {{ scale }} scale.",
      length: "`{{ found }}` hardcodes a length. Use a value from the scale or a token.",
      color: "`{{ found }}` hardcodes a color. Use a color token (a theme color or `var(--…)`).",
    },
    schema: [
      {
        type: "object",
        properties: {
          spacing: { type: "number" },
          radii: { type: "object", additionalProperties: { type: "number" } },
          fontSizes: { type: "object", additionalProperties: { type: "number" } },
          extendTailwind: { type: "boolean" },
          lengths: { type: "boolean" },
          colors: { type: "boolean" },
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
    const spacing = options.spacing ?? 4;
    const extendTailwind = options.extendTailwind ?? true;
    const radii = scaleEntries(TAILWIND_RADII, options.radii, extendTailwind);
    const fontSizes = scaleEntries(TAILWIND_FONT_SIZES, options.fontSizes, extendTailwind);
    const checkLengths = options.lengths ?? true;
    const checkColors = options.colors ?? true;
    const allow = (options.allow ?? []).map(globToRegExp);
    const allowed = (...candidates: string[]) => candidates.some((candidate) => allow.some((pattern) => pattern.test(candidate)));
    const ignoreElements = (options.ignoreElements ?? []).map(globToRegExp);
    const inIgnoredElement = (node: ESTree.Node): boolean => {
      if (ignoreElements.length === 0) return false;
      for (let current: ESTree.Node | null | undefined = node; current; current = current.parent as ESTree.Node | undefined) {
        if (current.type === "JSXElement") {
          const name = jsxName(current.openingElement.name);
          if (ignoreElements.some((pattern) => pattern.test(name))) return true;
        }
      }
      return false;
    };
    const styleAttributes = options.styleAttributes ?? DEFAULT_STYLE_ATTRIBUTES;
    const styles = new StyleResolver(context.sourceCode.ast as unknown as ESTree.Program);

    /** The scale class for a single length, if there is one. */
    function onScale(prefix: string, px: number, token: ClassToken): { replacement: string; scale: string } | null {
      const negative = px < 0 !== token.negative;
      const size = Math.abs(px);
      const build = (utility: string, allowNegative = true) =>
        negative && !allowNegative ? null : formatClass({ ...token, utility, negative: negative && allowNegative });
      if (SPACING.has(prefix)) {
        if (size === 1) return { replacement: build(`${prefix}-px`) as string, scale: "spacing" };
        const steps = size / spacing;
        if (!Number.isInteger(steps * 2)) return null;
        return { replacement: build(`${prefix}-${stepName(steps)}`) as string, scale: "spacing" };
      }
      if (WIDTHS.test(prefix) && Number.isInteger(size) && !negative) {
        const utility = size === 1 && prefix.startsWith("border") ? prefix : `${prefix}-${size}`;
        return { replacement: build(utility, false) as string, scale: "width" };
      }
      if (RADIUS.test(prefix) && !negative) {
        const name = radii.find(([, value]) => value === size)?.[0];
        // `DEFAULT` is the bare utility (`rounded`, `rounded-t`).
        const utility = name === "DEFAULT" ? prefix : `${prefix}-${name}`;
        return name ? { replacement: build(utility, false) as string, scale: "radius" } : null;
      }
      if (prefix === "text" && !negative) {
        const name = fontSizes.find(([name, value]) => value === size && name !== "DEFAULT")?.[0];
        return name ? { replacement: build(`text-${name}`, false) as string, scale: "font size" } : null;
      }
      return null;
    }

    const classes = classVisitor(context, options, (literal) => {
      if (!literal.value.includes("[")) return;
      for (const token of splitClasses(literal.value)) {
        const parsed = arbitrary(token.utility);
        if (!parsed || TOKEN_REFERENCE.test(parsed.value) || /url\(/.test(parsed.value)) continue;
        if (allowed(token.utility, token.raw, parsed.value)) continue;
        const loc = classLoc(context, literal, token);
        if (checkColors && COLOR.test(parsed.value)) {
          context.report({ messageId: "color", data: { found: token.raw }, loc });
          continue;
        }
        if (!checkLengths || !LENGTH.test(parsed.value)) continue;
        const px = parsed.prefix ? cssLengthToPx(parsed.value) : null;
        const scaled = px !== null && parsed.prefix ? onScale(parsed.prefix, px, token) : null;
        if (scaled) {
          context.report({
            messageId: "lengthOnScale",
            data: { found: token.raw, px: String(Math.abs(px as number)), ...scaled },
            loc,
            fix: replaceClassFix(literal, token, scaled.replacement),
          });
        } else {
          context.report({ messageId: "length", data: { found: token.raw }, loc });
        }
      }
    });

    function checkStyleValue(property: string, value: ESTree.Node) {
      const raw = staticStyleValue(value);
      if (raw === null) return;
      const found = `${property}: ${context.sourceCode.getText(value as Node)}`;
      if (allowed(raw, found)) return;
      if (checkColors && COLOR_PROPERTIES.has(property) && typeof raw === "string") {
        const isWordColor = /^[a-z]+$/i.test(raw) && !COLOR_KEYWORDS.has(raw.toLowerCase());
        if (COLOR.test(raw) || isWordColor) {
          context.report({ messageId: "color", data: { found }, node: value });
          return;
        }
      }
      if (checkColors && !COLOR_PROPERTIES.has(property) && COLOR.test(raw) && !TOKEN_REFERENCE.test(raw)) {
        // `boxShadow: "0 1px 2px #0003"`, `border: "1px solid #eee"`.
        context.report({ messageId: "color", data: { found }, node: value });
        return;
      }
      if (!checkLengths || !LENGTH_PROPERTIES.has(property) || TOKEN_REFERENCE.test(raw)) return;
      const isNumber = value.type === "Literal" && typeof value.value === "number";
      if (isNumber ? (value.value as number) === 0 || UNITLESS.has(property) : !LENGTH.test(raw)) return;
      context.report({ messageId: "length", data: { found }, node: value });
    }

    function checkLeaves(property: string, node: ESTree.Node) {
      if (node.type === "ObjectExpression") {
        // StyleX conditional value: `{ default: 12, "@media ...": 16 }`.
        for (const child of node.properties) if (child.type === "Property") checkLeaves(property, child.value);
        return;
      }
      checkStyleValue(property, node);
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
        checkLeaves(toCamelCase(key), node.value);
      },
      JSXAttribute(node: ESTree.JSXAttribute) {
        if (inIgnoredElement(node)) return;
        classes.JSXAttribute(node);
        if (!checkColors || node.name.type !== "JSXIdentifier" || !COLOR_ATTRIBUTES.has(node.name.name)) return;
        const value = node.value;
        if (value?.type !== "Literal" || typeof value.value !== "string") return;
        const found = `${node.name.name}="${value.value}"`;
        if (!COLOR.test(value.value) || allowed(value.value, found)) return;
        context.report({ messageId: "color", data: { found }, node: value });
      },
    };
  },
});
