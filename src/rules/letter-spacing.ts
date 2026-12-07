import { defineRule, type ESTree, type Fixer, type Node } from "@oxlint/plugins";
import { type ClassOptions, classLoc, classVisitor, formatClass, replaceClassFix, splitClasses } from "../utils/classes.ts";
import { fileMatches } from "../utils/files.ts";
import {
  DEFAULT_BASE_FONT_SIZE,
  DEFAULT_MAX,
  DEFAULT_MIN,
  type ParsedLetterSpacing,
  arbitraryLetterSpacing,
  buildTrackingScale,
  checkLetterSpacingRange,
  fontSizeFromCssValue,
  fontSizeFromTokens,
  formatCssEm,
  formatPercent,
  isLetterSpacingProperty,
  parseBound,
  parseLetterSpacing,
  trackingClass,
  trackingUtilityFor,
} from "../utils/letter-spacing.ts";
import { propertyKey } from "../utils/styles.ts";

interface Options extends ClassOptions {
  /** Minimum allowed letter-spacing (CSS length or percentage, default `"-2%"`). */
  min?: string;
  /** Maximum allowed letter-spacing (CSS length or percentage, default `"0%"`). */
  max?: string;
  /** Base font size in px used to convert absolute units (`px`, `rem`, `pt`, …) when font-size is unknown. Default `16`. */
  baseFontSize?: number;
  /** Custom Tailwind `tracking-*` scale entries, merged over Tailwind's defaults (e.g. `{ heading: "-0.015em" }`). */
  trackings?: Record<string, string>;
  /** Custom Tailwind `text-*` font sizes in px for resolving `px`/`rem` tracking on the same element. */
  fontSizes?: Record<string, number>;
  /** Files to skip, globs relative to the nearest package.json. */
  ignore?: string[];
}

function staticValue(node: ESTree.Node): string | number | null {
  if (node.type === "Literal" && (typeof node.value === "string" || typeof node.value === "number")) {
    return node.value;
  }
  if (
    node.type === "UnaryExpression" &&
    (node.operator === "-" || node.operator === "+") &&
    node.argument.type === "Literal" &&
    typeof node.argument.value === "number"
  ) {
    return node.operator === "-" ? -node.argument.value : node.argument.value;
  }
  if (node.type === "TemplateLiteral" && node.expressions.length === 0) {
    return node.quasis[0]?.value.cooked ?? null;
  }
  return null;
}

/** Find a sibling `fontSize` / `font-size` / `font` property in the same style object, if any. */
function siblingFontSize(node: ESTree.ObjectProperty): number | undefined {
  const parent = (node as ESTree.Node & { parent?: ESTree.Node }).parent;
  if (!parent || parent.type !== "ObjectExpression") return undefined;
  let found: number | undefined;
  for (const prop of parent.properties) {
    if (prop.type !== "Property" || prop === node) continue;
    const key = propertyKey(prop);
    if (!key) continue;
    const val = staticValue(prop.value as ESTree.Node);
    if (val === null) continue;
    const px = fontSizeFromCssValue(key, val);
    if (px !== undefined) found = px;
  }
  return found;
}

function quoteReplacement(node: ESTree.Node, text: string, targetEm: number): string | null {
  if (node.type === "Literal") {
    if (typeof node.value === "number") {
      return targetEm === 0 ? "0" : `"${formatCssEm(targetEm)}"`;
    }
    if (typeof node.value === "string") {
      const quote = text.startsWith("'") ? "'" : '"';
      return `${quote}${formatCssEm(targetEm)}${quote}`;
    }
  }
  if (
    node.type === "UnaryExpression" &&
    (node.operator === "-" || node.operator === "+") &&
    node.argument.type === "Literal" &&
    typeof node.argument.value === "number"
  ) {
    return targetEm === 0 ? "0" : `"${formatCssEm(targetEm)}"`;
  }
  return null;
}

const DEFAULT_TRACKING_SCALE = buildTrackingScale(undefined, DEFAULT_BASE_FONT_SIZE);

export default defineRule({
  meta: {
    type: "problem",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/letter-spacing.md",
      description:
        "Keep letter-spacing within the allowed range (default -2% to 0%). Checks Tailwind tracking classes, inline styles, StyleX and CSS.",
    },
    hasSuggestions: true,
    messages: {
      outOfRange:
        "`{{ found }}` sets letter spacing to {{ value }}, {{ direction }} the allowed {{ min }} to {{ max }} range.",
      outOfRangeSign:
        "`{{ found }}` sets {{ sign }} letter spacing, {{ direction }} the allowed {{ min }} to {{ max }} range.",
      replace: "Use `{{ replacement }}`",
    },
    schema: [
      {
        type: "object",
        properties: {
          min: { type: "string" },
          max: { type: "string" },
          baseFontSize: { type: "number", minimum: 1 },
          trackings: { type: "object", additionalProperties: { type: "string" } },
          fontSizes: { type: "object", additionalProperties: { type: "number" } },
          ignore: { type: "array", items: { type: "string" } },
          attributes: { type: "array", items: { type: "string" } },
          callees: { type: "array", items: { type: "string" } },
        },
        additionalProperties: false,
      },
    ],
  },
  create(context) {
    const options = (context.options[0] ?? {}) as Options;
    if (fileMatches(context, options.ignore)) return {};
    const fileText = context.sourceCode.text;
    if (!fileText.includes("tracking-") && !fileText.includes("letter-spacing") && !fileText.includes("letterSpacing")) {
      return {};
    }

    const baseFontSize = options.baseFontSize ?? DEFAULT_BASE_FONT_SIZE;
    const minEm = parseBound(options.min ?? DEFAULT_MIN, baseFontSize);
    const maxEm = parseBound(options.max ?? DEFAULT_MAX, baseFontSize);
    if (minEm === null || maxEm === null || minEm > maxEm) return {};

    const minLabel = formatPercent(minEm);
    const maxLabel = formatPercent(maxEm);
    const scale = !options.trackings && baseFontSize === DEFAULT_BASE_FONT_SIZE ? DEFAULT_TRACKING_SCALE : buildTrackingScale(options.trackings, baseFontSize);
    const fontSizes = options.fontSizes ?? {};

    function reportParsed(
      found: string,
      parsed: ParsedLetterSpacing,
      target: { loc: ESTree.Node["loc"] } | { node: ESTree.Node },
      makeSuggestion?: (boundEm: number) => { replacement: string; fix: (fixer: Fixer) => unknown } | undefined,
    ) {
      const violation = checkLetterSpacingRange(parsed, minEm as number, maxEm as number);
      if (!violation) return;
      const suggestion = makeSuggestion?.(violation.boundEm);
      const suggest = suggestion
        ? [{ messageId: "replace", data: { replacement: suggestion.replacement }, fix: suggestion.fix as never }]
        : [];
      if (parsed.kind === "exact") {
        context.report({
          messageId: "outOfRange",
          data: { found, value: formatPercent(parsed.em), direction: violation.direction, min: minLabel, max: maxLabel },
          ...target,
          suggest,
        } as never);
      } else {
        context.report({
          messageId: "outOfRangeSign",
          data: {
            found,
            sign: parsed.sign === 1 ? "positive" : "negative",
            direction: violation.direction,
            min: minLabel,
            max: maxLabel,
          },
          ...target,
          suggest,
        } as never);
      }
    }

    const classes = classVisitor(context, options, (literal) => {
      if (!literal.value.includes("tracking-") && !literal.value.includes("letter-spacing")) return;
      const tokens = splitClasses(literal.value);
      const fontSizePx = fontSizeFromTokens(tokens, fontSizes);
      const parseOpts = { fontSizePx, rootFontSize: baseFontSize };

      for (const token of tokens) {
        const tracking = trackingClass(token, scale, parseOpts);
        if (tracking) {
          reportParsed(token.raw, tracking, { loc: classLoc(context, literal, token) }, (boundEm) => {
            const replacement = formatClass({ ...token, negative: false, utility: trackingUtilityFor(boundEm, scale) });
            const fix = replaceClassFix(literal, token, replacement);
            return fix ? { replacement, fix } : undefined;
          });
          continue;
        }
        const rawProp = arbitraryLetterSpacing(token.utility);
        if (rawProp !== null) {
          const parsed = parseLetterSpacing(rawProp, parseOpts);
          if (!parsed) continue;
          reportParsed(token.raw, parsed, { loc: classLoc(context, literal, token) }, (boundEm) => {
            const replacement = formatClass({ ...token, negative: false, utility: `[letter-spacing:${formatCssEm(boundEm)}]` });
            const fix = replaceClassFix(literal, token, replacement);
            return fix ? { replacement, fix } : undefined;
          });
        }
      }
    });

    function checkValue(property: string, value: ESTree.Node, fontSizePx: number | undefined) {
      if (value.type === "ObjectExpression") {
        // StyleX conditional values: `{ default: "-0.01em", ":hover": "0.05em" }`.
        for (const child of value.properties) {
          if (child.type === "Property") checkValue(property, child.value as ESTree.Node, fontSizePx);
        }
        return;
      }
      if (value.type === "ArrayExpression") {
        // Motion keyframes: `letterSpacing: ["0em", "0.08em"]`.
        for (const element of value.elements) {
          if (element && element.type !== "SpreadElement") checkValue(property, element as ESTree.Node, fontSizePx);
        }
        return;
      }
      const raw = staticValue(value);
      if (raw === null) return;
      const parsed = parseLetterSpacing(raw, { fontSizePx, rootFontSize: baseFontSize, unitlessAsPx: true });
      if (!parsed) return;
      const text = context.sourceCode.getText(value as Node);
      reportParsed(`${property}: ${text}`, parsed, { node: value }, (boundEm) => {
        const fixed = quoteReplacement(value, text, boundEm);
        return fixed
          ? { replacement: `${property}: ${fixed}`, fix: (fixer: Fixer) => fixer.replaceText(value as Node, fixed) }
          : undefined;
      });
    }

    return {
      ...classes,
      Property(node: ESTree.ObjectProperty) {
        const key = propertyKey(node);
        if (!key || !isLetterSpacingProperty(key)) return;
        checkValue(key, node.value as ESTree.Node, siblingFontSize(node));
      },
    };
  },
});
