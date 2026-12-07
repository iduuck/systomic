import { defineRule, type ESTree, type Fixer, type Node } from "@oxlint/plugins";
import { type ClassOptions, classLoc, classVisitor, formatClass, replaceClassFix, splitClasses } from "../utils/classes.ts";
import {
  BLUR_LABELS,
  type BlurKind,
  DEFAULT_BLUR_LIMITS,
  TAILWIND_BLURS,
  blurClass,
  blurKindOfProperty,
  blursInValue,
  largestStepWithin,
} from "../utils/blur.ts";
import { fileMatches } from "../utils/files.ts";
import { propertyKey, staticStyleValue } from "../utils/styles.ts";

interface Options extends ClassOptions {
  /** Max blur radius in px, merged over the defaults (`{ filter: 20, backdrop: 20 }`). */
  limits?: Partial<Record<BlurKind, number>>;
  /** Blur scale, merged over Tailwind's (`{ glass: 18 }` to `backdrop-blur-glass`). */
  blurs?: Record<string, number>;
  /** Files to skip, globs relative to the package root. */
  ignore?: string[];
}

const formatPx = (px: number) => `${Number.isInteger(px) ? px : Number(px.toFixed(2))}px`;

export default defineRule({
  meta: {
    type: "suggestion",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/max-blur.md",
      description: "Blur and backdrop blur stay at or under 20px: larger radii get expensive fast, especially in Safari.",
    },
    hasSuggestions: true,
    messages: {
      tooHigh:
        "`{{ found }}` blurs {{ px }}. Large blur radii are expensive to paint (especially in Safari and over large areas): keep {{ label }} at or under {{ limit }}px.",
      replace: "Use `{{ replacement }}`",
    },
    schema: [
      {
        type: "object",
        properties: {
          limits: {
            type: "object",
            properties: { filter: { type: "number" }, backdrop: { type: "number" } },
            additionalProperties: false,
          },
          blurs: { type: "object", additionalProperties: { type: "number" } },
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
    const limits = { ...DEFAULT_BLUR_LIMITS, ...options.limits };
    const scale = { ...TAILWIND_BLURS, ...options.blurs };

    function report(found: string, px: number, kind: BlurKind, target: { loc: ESTree.Node["loc"] } | { node: ESTree.Node }, suggestion?: { replacement: string; fix: (fixer: Fixer) => unknown }) {
      context.report({
        messageId: "tooHigh",
        data: { found, px: formatPx(px), label: BLUR_LABELS[kind], limit: String(limits[kind]) },
        ...target,
        suggest: suggestion ? [{ messageId: "replace", data: { replacement: suggestion.replacement }, fix: suggestion.fix as never }] : [],
      } as never);
    }

    const classes = classVisitor(context, options, (literal) => {
      if (!literal.value.includes("blur")) return;
      for (const token of splitClasses(literal.value)) {
        const blur = blurClass(token.utility, scale);
        if (blur) {
          if (blur.px === null || blur.px <= limits[blur.kind]) continue;
          const step = largestStepWithin(limits[blur.kind], scale);
          const replacement = formatClass({ ...token, utility: `${blur.prefix}-${step ?? `[${limits[blur.kind]}px]`}` });
          const fix = replaceClassFix(literal, token, replacement);
          report(token.raw, blur.px, blur.kind, { loc: classLoc(context, literal, token) }, fix ? { replacement, fix } : undefined);
          continue;
        }
        // Arbitrary properties: `[backdrop-filter:blur(40px)_saturate(1.8)]`.
        const property = /^\[([a-z-]+):(.+)\]$/.exec(token.utility);
        const kind = property ? blurKindOfProperty(property[1] as string) : null;
        if (!property || !kind) continue;
        for (const found of blursInValue((property[2] as string).replace(/_/g, " "))) {
          if (found.px > limits[kind]) report(token.raw, found.px, kind, { loc: classLoc(context, literal, token) });
        }
      }
    });

    /** `filter` / `backdropFilter` values anywhere: inline styles, StyleX, Motion (`animate={{ filter: "blur(40px)" }}`). */
    function checkValue(kind: BlurKind, property: string, value: ESTree.Node) {
      if (value.type === "ObjectExpression") {
        // StyleX conditional values: `{ default: "blur(8px)", ":hover": "blur(40px)" }`.
        for (const child of value.properties) if (child.type === "Property") checkValue(kind, property, child.value as ESTree.Node);
        return;
      }
      if (value.type === "ArrayExpression") {
        // Motion keyframes: `filter: ["blur(0px)", "blur(40px)"]`.
        for (const element of value.elements) if (element && element.type !== "SpreadElement") checkValue(kind, property, element as ESTree.Node);
        return;
      }
      const raw = staticStyleValue(value);
      if (raw === null) return;
      const blurs = blursInValue(raw);
      for (const found of blurs) {
        if (found.px <= limits[kind]) continue;
        const text = context.sourceCode.getText(value as Node);
        const fixed = text.replace(found.raw, `blur(${limits[kind]}px)`);
        const fixable = value.type === "Literal" && blurs.length === 1;
        report(`${property}: ${text}`, found.px, kind, { node: value }, fixable
          ? { replacement: `${property}: ${fixed}`, fix: (fixer: Fixer) => fixer.replaceText(value as Node, fixed) }
          : undefined);
      }
    }

    return {
      ...classes,
      Property(node: ESTree.ObjectProperty) {
        const key = propertyKey(node);
        const kind = key ? blurKindOfProperty(key) : null;
        if (!key || !kind) return;
        checkValue(kind, key, node.value as ESTree.Node);
      },
    };
  },
});
