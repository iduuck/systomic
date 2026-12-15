import type { AtRule, Rule as CssRule, Declaration } from "postcss";
import stylelint, { type Rule } from "stylelint";
import { type ClassToken, arbitraryValue, formatClass, parseClass } from "../utils/classes.ts";
import { COLOR, Palette, TOKEN_REFERENCE, hardcodesColor } from "../utils/colors.ts";
import { indexSheet, insideConditionalAtRule, insideLayer, resolveSelector, type SheetRule, utilitySelector } from "../utils/css.ts";
import {
  ANIMATION_PROPERTY,
  CATEGORY_LABELS,
  DEFAULT_LIMITS,
  type DurationCategory,
  LOOPING_CLASS,
  type AnimationCascade,
  animationCascade,
  categoryOfName,
  isListPart,
  resolveDropdownKind,
  isPopoverOnly,
  durationsOf,
  kebabName,
  formatMs,
  tailwindDuration,
} from "../utils/durations.ts";
import { cssLengthToPx, fontShorthandSize, mobileFontSize } from "../utils/font-size.ts";
import {
  type Box,
  type Scales,
  TAILWIND_RADII,
  applyClasses,
  applyDeclaration,
  concentricCheck,
  emptyBox,
  formatPx,
  parseRadiusClass,
} from "../utils/radius.ts";
import { OVERFLOW_STYLE, SCROLL_AREA_SELECTOR, SCROLL_CLASS, SCROLL_VALUE, WEBKIT_SCROLLBAR, isScrollbarClass } from "../utils/scrollbar.ts";
import { toCamelCase } from "../utils/styles.ts";
import { BLUR_LABELS, type BlurKind, DEFAULT_BLUR_LIMITS, TAILWIND_BLURS, blurClass, blurKindOfProperty, blursInValue, largestStepWithin } from "../utils/blur.ts";
import {
  DEFAULT_MIN_SIZE,
  INTERACTIVE_ROLES,
  type PseudoName,
  type Target,
  applyClasses as applyHitClasses,
  applyDeclaration as applyHitDeclaration,
  emptyTarget,
  freePseudo,
  hitArea,
  isInteractiveName,
  slopStep,
} from "../utils/hit-slop.ts";
import { cascadeRunsOnce, isKeyframeClass, isLoopModifier, namesKeyframes, stateInSelector, stateVariant } from "../utils/keyframes.ts";
import {
  DEFAULT_BASE_FONT_SIZE,
  DEFAULT_MAX,
  DEFAULT_MIN,
  arbitraryLetterSpacing,
  buildTrackingScale,
  checkLetterSpacingRange,
  fontSizeFromCssValue,
  fontSizeFromTokens,
  formatCssEm,
  formatPercent,
  parseBound,
  parseLetterSpacing,
  trackingClass,
  trackingUtilityFor,
} from "../utils/letter-spacing.ts";

/**
 * Stylelint counterparts of the Oxlint rules, for `.css` / `.scss` files that Oxlint can't lint.
 * Same names, same `systomic/` prefix.
 */

const {
  createPlugin,
  utils: { report, ruleMessages, validateOptions },
} = stylelint;

const isString = (value: unknown) => typeof value === "string";

// ---------------------------------------------------------------------------------------------
// systomic/focus-visible

const FOCUS_VISIBLE = "systomic/focus-visible";
const FOCUS_PSEUDO = /([^\s>+~,()]*):focus(?![-\w])/g;
const FOCUS_VARIANT = /^((?:group|peer)-)?focus(\/.+)?$/;
const DEFAULT_IGNORE = ["^(input|textarea|select)\\b"];

const focusMessages = ruleMessages(FOCUS_VISIBLE, {
  rejected: (found: string, replacement: string) =>
    `\`${found}\` styles mouse focus too. Use \`${replacement}\`.`,
});

const focusVisible: Rule = (primary, secondary: { ignoreSelectors?: string[] } = {}) => (root, result) => {
  if (
    !validateOptions(result, FOCUS_VISIBLE, { actual: primary }, {
      actual: secondary,
      possible: { ignoreSelectors: [isString] },
      optional: true,
    })
  ) {
    return;
  }
  const ignore = (secondary?.ignoreSelectors ?? DEFAULT_IGNORE).map((pattern) => new RegExp(pattern));

  root.walkRules((rule) => {
    const replaced = rule.selector.replace(FOCUS_PSEUDO, (match, compound: string) =>
      ignore.some((pattern) => pattern.test(compound)) ? match : `${compound}:focus-visible`,
    );
    if (replaced === rule.selector) return;
    report({
      ruleName: FOCUS_VISIBLE,
      result,
      node: rule,
      message: focusMessages.rejected(":focus", ":focus-visible"),
      word: ":focus",
      fix: () => {
        rule.selector = replaced;
      },
    });
  });

  root.walkAtRules("apply", (atRule) => {
    const classes = atRule.params.split(/\s+/).filter(Boolean);
    const fixed = classes.map((raw) => {
      const token = parseClass(raw);
      if (!token.variants.some((variant) => FOCUS_VARIANT.test(variant))) return raw;
      return formatClass({
        ...token,
        variants: token.variants.map((variant) =>
          variant.replace(FOCUS_VARIANT, (_, prefix = "", group = "") => `${prefix}focus-visible${group}`),
        ),
      });
    });
    classes.forEach((raw, index) => {
      if (fixed[index] === raw) return;
      report({
        ruleName: FOCUS_VISIBLE,
        result,
        node: atRule,
        message: focusMessages.rejected(raw, fixed[index] as string),
        word: raw,
        fix: () => {
          atRule.params = atRule.params.replace(raw, fixed[index] as string);
        },
      });
    });
  });
};
focusVisible.ruleName = FOCUS_VISIBLE;
focusVisible.messages = focusMessages;
focusVisible.meta = { url: "https://github.com/iduuck/systomic/blob/main/docs/rules/focus-visible.md", fixable: true };

// ---------------------------------------------------------------------------------------------
// systomic/prefer-dvh

const PREFER_DVH = "systomic/prefer-dvh";
const HEIGHT_PROPERTIES = /^(min-|max-)?(height|block-size)$/;
const VH = /(?<![\w.])100vh\b/;
const SCREEN_CLASSES: Record<string, string> = { "h-screen": "h-dvh", "min-h-screen": "min-h-dvh", "max-h-screen": "max-h-dvh" };

const dvhMessages = ruleMessages(PREFER_DVH, {
  rejected: (found: string, replacement: string) =>
    `\`${found}\` is taller than the visible area on mobile. Consider \`${replacement}\`.`,
});

/** A suggestion, so no autofix: `dvh` changes behaviour when browser toolbars show and hide. */
const preferDvh: Rule = (primary) => (root, result) => {
  if (!validateOptions(result, PREFER_DVH, { actual: primary })) return;
  root.walkDecls(HEIGHT_PROPERTIES, (decl) => {
    if (!VH.test(decl.value)) return;
    report({
      ruleName: PREFER_DVH,
      result,
      node: decl,
      message: dvhMessages.rejected(decl.value, decl.value.replace(new RegExp(VH, "g"), "100dvh")),
      word: "100vh",
    });
  });
  root.walkAtRules("apply", (atRule) => {
    for (const raw of atRule.params.split(/\s+/).filter(Boolean)) {
      const token = parseClass(raw);
      const utility = SCREEN_CLASSES[token.utility];
      if (!utility) continue;
      report({
        ruleName: PREFER_DVH,
        result,
        node: atRule,
        message: dvhMessages.rejected(raw, formatClass({ ...token, utility })),
        word: raw,
      });
    }
  });
};
preferDvh.ruleName = PREFER_DVH;
preferDvh.messages = dvhMessages;
preferDvh.meta = { url: "https://github.com/iduuck/systomic/blob/main/docs/rules/prefer-dvh.md" };

// ---------------------------------------------------------------------------------------------
// systomic/origin-aware-scale

const ORIGIN_AWARE_SCALE = "systomic/origin-aware-scale";
const SCALE_FN = /\bscale(3d|X|Y|Z)?\(/;
const OVERLAY_SELECTOR = /\[data-side|\[role=["']?(menu|listbox|tooltip)\b|data-radix-popper|\[data-popper/;
const SIDE_VARIANT = /^(data-\[side[=\]]|data-side|group-data-\[side)/;
const ZOOM_CLASS = /^zoom-(in|out)(-|$)/;

const originMessages = ruleMessages(ORIGIN_AWARE_SCALE, {
  rejected: (name: string) =>
    `\`.${name}\` is a positioned overlay that scales from its center, away from the trigger. Set \`transform-origin\` to the trigger side (Radix \`--radix-…-transform-origin\`, Base UI \`--transform-origin\`).`,
});

/**
 * Per class: positioned overlay (`[data-side]`, `[role=menu]`, …) + scale animation, without `transform-origin`.
 * Scaling elsewhere (buttons, icons, cards) is not an overlay and isn't reported.
 */
const originAwareScale: Rule = (primary, secondary: { requireVariable?: boolean } = {}) => (root, result) => {
  if (
    !validateOptions(result, ORIGIN_AWARE_SCALE, { actual: primary }, {
      actual: secondary,
      possible: { requireVariable: [true, false] },
      optional: true,
    })
  ) {
    return;
  }
  const requireVariable = secondary?.requireVariable ?? false;
  const accepts = (value: string) => !requireVariable || /var\(|--/.test(value);
  const sheet = indexSheet(root, root.source?.input.file ?? "");

  for (const [name, rules] of sheet.byClass) {
    const tokens = rules.flatMap((rule) => rule.applied.map((raw) => parseClass(raw)));
    const overlay =
      rules.some((rule) => OVERLAY_SELECTOR.test(rule.selector)) ||
      tokens.some((token) => token.variants.some((variant) => SIDE_VARIANT.test(variant)));
    if (!overlay) continue;

    const declarations = rules.flatMap((rule) => rule.declarations.map((declaration) => ({ declaration, rule })));
    const transition = declarations.some(({ declaration }) => declaration.prop === "transition" || declaration.prop === "transitionProperty");
    const isState = (rule: SheetRule) => rule.conditional || rule.selector.split(",").every((part) => part.trim() !== `.${name}`);

    let scaling: { node: SheetRule["node"] | AtRule | NonNullable<SheetRule["declarations"][number]["node"]> } | null = null;
    for (const { declaration, rule } of declarations) {
      const scales = declaration.prop === "scale" || (declaration.prop === "transform" && SCALE_FN.test(declaration.value));
      if (scales && (isState(rule) || transition)) scaling = { node: declaration.node ?? rule.node };
      if (declaration.prop === "animation" || declaration.prop === "animationName") {
        const usesScale = declaration.value
          .split(/[\s,]+/)
          .some((word) => (sheet.keyframes.get(word) ?? []).some((frame) => frame.prop === "scale" || (frame.prop === "transform" && SCALE_FN.test(frame.value))));
        if (usesScale) scaling = { node: declaration.node ?? rule.node };
      }
      if (scaling) break;
    }
    if (!scaling) {
      const zoomRule = rules.find((rule) => rule.applied.some((raw) => ZOOM_CLASS.test(parseClass(raw).utility)));
      if (zoomRule) scaling = { node: zoomRule.applyNodes[0] ?? zoomRule.node };
    }
    if (!scaling) continue;

    const hasOrigin =
      declarations.some(({ declaration }) => declaration.prop === "transformOrigin" && accepts(declaration.value)) ||
      tokens.some((token) => token.utility.startsWith("origin-") && accepts(token.utility));
    if (hasOrigin) continue;

    report({ ruleName: ORIGIN_AWARE_SCALE, result, node: scaling.node, message: originMessages.rejected(name) });
  }
};
originAwareScale.ruleName = ORIGIN_AWARE_SCALE;
originAwareScale.messages = originMessages;
originAwareScale.meta = { url: "https://github.com/iduuck/systomic/blob/main/docs/rules/origin-aware-scale.md" };

// ---------------------------------------------------------------------------------------------
// systomic/input-font-size

const INPUT_FONT_SIZE = "systomic/input-font-size";
const FIELD_SELECTOR = /(^|[\s>+~(])(input|textarea|select)(?![\w-])|\[contenteditable/;
const NON_TEXT_INPUT = /\[type=["']?(checkbox|radio|range|color|file|hidden|submit|button|reset|image)\b/;

const inputMessages = ruleMessages(INPUT_FONT_SIZE, {
  rejected: (found: string, px: number) =>
    `\`${found}\` makes text fields ${px}px on phones. iOS Safari zooms in below 16px on focus; use 16px on phones.`,
});

/** Inside `@media (min-width: …)` / `@container`: doesn't apply on phones. */
function desktopOnly(node: { parent?: unknown }): boolean {
  let current = node.parent as { type?: string; name?: string; params?: string; parent?: unknown } | undefined;
  while (current && current.type !== "root") {
    if (current.type === "atrule" && (current.name === "container" || (current.name === "media" && /min-width|width\s*>=?/.test(current.params ?? "")))) {
      return true;
    }
    current = current.parent as typeof current;
  }
  return false;
}

const inputFontSize: Rule = (primary) => (root, result) => {
  if (!validateOptions(result, INPUT_FONT_SIZE, { actual: primary })) return;
  root.walkRules((rule) => {
    const parts = rule.selector.split(",").filter((part) => FIELD_SELECTOR.test(part) && !NON_TEXT_INPUT.test(part));
    if (parts.length === 0 || desktopOnly(rule)) return;
    for (const child of rule.nodes) {
      if (child.type === "decl" && (child.prop === "font-size" || child.prop === "font")) {
        const px = child.prop === "font" ? fontShorthandSize(child.value) : cssLengthToPx(child.value);
        if (px === null || px >= 16) continue;
        report({ ruleName: INPUT_FONT_SIZE, result, node: child, message: inputMessages.rejected(`${child.prop}: ${child.value}`, px) });
      } else if (child.type === "atrule" && child.name === "apply") {
        const mobile = mobileFontSize(child.params.split(/\s+/).filter(Boolean).map((raw) => parseClass(raw)));
        if (!mobile || mobile.px >= 16) continue;
        report({ ruleName: INPUT_FONT_SIZE, result, node: child, word: mobile.token.raw, message: inputMessages.rejected(mobile.token.raw, mobile.px) });
      }
    }
  });
};
inputFontSize.ruleName = INPUT_FONT_SIZE;
inputFontSize.messages = inputMessages;
inputFontSize.meta = { url: "https://github.com/iduuck/systomic/blob/main/docs/rules/input-font-size.md" };

// ---------------------------------------------------------------------------------------------
// systomic/animation-duration

const ANIMATION_DURATION = "systomic/animation-duration";
const CSS_DURATION_PROPERTIES = /^(transition|transition-duration|animation|animation-duration)$/;

const durationMessages = ruleMessages(ANIMATION_DURATION, {
  rejected: (found: string, ms: number, label: string, limit: number) =>
    `\`${found}\` is ${formatMs(ms)}. ${label} stay at or under ${limit}ms: shorter animations feel more responsive.`,
});

/** Selectors of the rule a node sits in, innermost first (for nesting). */
function selectorsOf(node: { parent?: unknown }): string[] {
  const out: string[] = [];
  let current = node.parent as { type?: string; selector?: string; parent?: unknown } | undefined;
  while (current) {
    if (current.type === "rule" && current.selector) out.push(current.selector);
    current = current.parent as typeof current;
  }
  return out;
}

function categoryOfSelectors(selectors: string[]): DurationCategory {
  const [own, ...outer] = selectors;
  const ownCategory = own ? categoryOfName(own) : null;
  if (ownCategory) return ownCategory;
  if (selectors.some((selector) => /:active\b/.test(selector))) return "press";
  for (const selector of outer) {
    const category = categoryOfName(selector);
    if (category) return category;
  }
  return "default";
}

/**
 * The animations in effect in the rule of an animation duration (`infinite` counts make them loops):
 * the winning `animation-name` and `animation-iteration-count` of the rule, longhands or shorthand, `!important` first.
 */
function animationCascadeOf(decl: Declaration): AnimationCascade | undefined {
  if (!ANIMATION_PROPERTY.test(decl.prop)) return undefined;
  return ruleAnimationCascade(decl);
}

/** The winning `animation-name` and `animation-iteration-count` of the rule a declaration is in. */
function ruleAnimationCascade(decl: Declaration): AnimationCascade {
  const declarations = (decl.parent?.nodes ?? []).filter((node): node is Declaration => node.type === "decl");
  return animationCascade(declarations.map((node) => ({ property: node.prop, value: node.value, important: node.important })));
}

/** Durations per selector: `.dialog` up to 500ms, `.tooltip` 200ms, `:active` 160ms, the rest 300ms. */
const animationDuration: Rule = (primary, secondary: { limits?: Partial<Record<DurationCategory, number>> } = {}) => (root, result) => {
  if (
    !validateOptions(result, ANIMATION_DURATION, { actual: primary }, {
      actual: secondary,
      possible: { limits: [(value: unknown) => typeof value === "object" && value !== null] },
      optional: true,
    })
  ) {
    return;
  }
  const limits = { ...DEFAULT_LIMITS, ...secondary.limits };
  /** `at` is the `[index, endIndex]` of the duration in the node's text; without it, the first `word` is marked. */
  const check = (node: Parameters<typeof report>[0]["node"], found: string, ms: number, word: string, at?: [number, number]) => {
    const category = categoryOfSelectors(selectorsOf(node as { parent?: unknown }));
    const limit = limits[category];
    if (ms <= limit) return;
    const location = at ? { index: at[0], endIndex: at[1] } : { word };
    report({ ruleName: ANIMATION_DURATION, result, node, ...location, message: durationMessages.rejected(found, ms, CATEGORY_LABELS[category], limit) });
  };
  root.walkDecls(CSS_DURATION_PROPERTIES, (decl) => {
    // The value starts after the property and `between` (`: `), unless comments make its raw text differ.
    const valueIndex = decl.raws.value ? undefined : decl.prop.length + (decl.raws.between ?? ":").length;
    for (const duration of durationsOf(decl.prop, decl.value, animationCascadeOf(decl))) {
      const index = valueIndex === undefined ? undefined : valueIndex + duration.offset;
      check(decl, `${decl.prop}: ${decl.value}`, duration.ms, duration.raw, index === undefined ? undefined : [index, index + duration.raw.length]);
    }
  });
  root.walkAtRules("apply", (atRule) => {
    const tokens = atRule.params.split(/\s+/).filter(Boolean).map((raw) => parseClass(raw));
    if (tokens.some((token) => LOOPING_CLASS.test(token.utility))) return;
    for (const token of tokens) {
      const ms = tailwindDuration(token.utility);
      if (ms !== null) check(atRule, `@apply ${token.raw}`, ms, token.raw);
    }
  });
};
animationDuration.ruleName = ANIMATION_DURATION;
animationDuration.messages = durationMessages;
animationDuration.meta = { url: "https://github.com/iduuck/systomic/blob/main/docs/rules/animation-duration.md" };

// ---------------------------------------------------------------------------------------------
// systomic/dropdown-scroll-padding

const DROPDOWN_SCROLL_PADDING = "systomic/dropdown-scroll-padding";

const scrollPaddingMessages = ruleMessages(DROPDOWN_SCROLL_PADDING, {
  rejected: (selector: string, padding: string, replacement: string) =>
    `\`${selector}\` scrolls and has \`${padding}\`, but no scroll padding: an item scrolled into view with the keyboard sits flush against the edge. Add \`${replacement}\`.`,
});

/** Per rule: dropdown selector + `overflow(-y): auto|scroll` + block padding, without `scroll-padding`. */
const dropdownScrollPadding: Rule = (primary) => (root, result) => {
  if (!validateOptions(result, DROPDOWN_SCROLL_PADDING, { actual: primary })) return;
  root.walkRules((rule) => {
    const selectors = [rule.selector, ...selectorsOf(rule)];
    // CSS doesn't show whether a popover lists items, so only a list counts (`.menu { .popover {…} }`), not a popover alone.
    const links = selectors.map((selector) => {
      const category = categoryOfName(kebabName(selector));
      const kind = category === null ? null : category !== "dropdown" ? "other" : isPopoverOnly(selector) ? "popover" : "list";
      return { kind, part: isListPart(selector) } as const;
    });
    if (resolveDropdownKind(links) !== "list") return;
    let scrolls = false;
    let scrollPadding = false;
    let padding: { found: string; replacement: string } | null = null;
    for (const child of rule.nodes ?? []) {
      if (child.type === "decl") {
        if (/^overflow(-y|-block)?$/.test(child.prop) && /\b(auto|scroll)\b/.test(child.value)) scrolls = true;
        if (child.prop.startsWith("scroll-padding")) scrollPadding = true;
        if (/^padding(-block|-top|-bottom|-block-start|-block-end)?$/.test(child.prop) && !/^0(px)?$/.test(child.value.trim())) {
          const block = child.prop === "padding" ? (child.value.trim().split(/\s+/)[0] as string) : child.value;
          const property = child.prop === "padding-top" || child.prop === "padding-block-start" ? "scroll-padding-top" : child.prop === "padding-bottom" || child.prop === "padding-block-end" ? "scroll-padding-bottom" : "scroll-padding-block";
          padding ??= { found: `${child.prop}: ${child.value}`, replacement: `${property}: ${block}` };
        }
      }
      if (child.type === "atrule" && child.name === "apply") {
        for (const raw of child.params.split(/\s+/).filter(Boolean)) {
          const token = parseClass(raw);
          if (/^overflow(-y)?-(auto|scroll)$/.test(token.utility)) scrolls = true;
          if (/^scroll-(p|py|pt|pb)-/.test(token.utility)) scrollPadding = true;
          const match = /^(p|py|pt|pb)-(.+)$/.exec(token.utility);
          if (match && !/^0$/.test(match[2] as string)) {
            const side = match[1] === "p" ? "py" : (match[1] as string);
            padding ??= { found: `@apply ${raw}`, replacement: formatClass({ ...token, utility: `scroll-${side}-${match[2]}` }) };
          }
        }
      }
    }
    if (!scrolls || scrollPadding || !padding) return;
    report({ ruleName: DROPDOWN_SCROLL_PADDING, result, node: rule, message: scrollPaddingMessages.rejected(rule.selector, padding.found, padding.replacement) });
  });
};
dropdownScrollPadding.ruleName = DROPDOWN_SCROLL_PADDING;
dropdownScrollPadding.messages = scrollPaddingMessages;
dropdownScrollPadding.meta = { url: "https://github.com/iduuck/systomic/blob/main/docs/rules/dropdown-scroll-padding.md" };

// ---------------------------------------------------------------------------------------------
// systomic/no-native-scrollbar

const NO_NATIVE_SCROLLBAR = "systomic/no-native-scrollbar";
const PAGE_SELECTOR = /^(html|body|:root)$/;

const scrollbarMessages = ruleMessages(NO_NATIVE_SCROLLBAR, {
  rejected: (selector: string, overflow: string) =>
    `\`${selector}\` scrolls (\`${overflow}\`) with the default scrollbar, which is wide and gray on Windows and Linux. Add \`scrollbar-width: thin\` or use a scroll area component.`,
});

/**
 * Rules that make a selector scroll (`overflow(-x|-y): auto|scroll`, `@apply overflow-y-auto`) without any rule in
 * the stylesheet styling that selector's scrollbar (`scrollbar-width`, `::-webkit-scrollbar`, `@apply scrollbar-thin`).
 */
const noNativeScrollbar: Rule = (primary) => (root, result) => {
  if (!validateOptions(result, NO_NATIVE_SCROLLBAR, { actual: primary })) return;
  const parts = (selector: string) => selector.split(",").map((part) => part.trim()).filter(Boolean);
  const selectorOf = (node: CssRule | AtRule) => (node.type === "rule" ? resolveSelector(node) : utilitySelector(node));
  const containers = (callback: (node: CssRule | AtRule, selector: string) => void) => {
    root.walkRules((rule) => {
      if (rule.parent?.type === "atrule" && (rule.parent as AtRule).name.endsWith("keyframes")) return;
      callback(rule, selectorOf(rule) as string);
    });
    root.walkAtRules("utility", (atRule) => {
      const selector = selectorOf(atRule);
      if (selector) callback(atRule, selector);
    });
  };

  // Selectors whose scrollbar is styled somewhere in the stylesheet.
  const styled = new Set<string>();
  containers((node, selector) => {
    for (const part of parts(selector)) {
      if (WEBKIT_SCROLLBAR.test(part)) styled.add(part.replace(/::-webkit-scrollbar[\w-]*(:[\w-]+)*$/, "").trim());
    }
    const styles = (node.nodes ?? []).some(
      (child) =>
        (child.type === "decl" && child.prop === "scrollbar-width") ||
        (child.type === "atrule" && child.name === "apply" && child.params.split(/\s+/).some((raw) => raw && isScrollbarClass(parseClass(raw).utility))),
    );
    if (styles) for (const part of parts(selector)) styled.add(part);
  });

  containers((node, selector) => {
    let overflow: string | null = null;
    for (const child of node.nodes ?? []) {
      if (child.type === "decl" && OVERFLOW_STYLE.test(toCamelCase(child.prop)) && SCROLL_VALUE.test(child.value)) overflow ??= `${child.prop}: ${child.value}`;
      if (child.type === "atrule" && child.name === "apply") {
        const raw = child.params.split(/\s+/).find((candidate) => candidate && SCROLL_CLASS.test(parseClass(candidate).utility));
        if (raw) overflow ??= `@apply ${raw}`;
      }
    }
    if (!overflow) return;
    const unstyled = parts(selector).filter((part) => !PAGE_SELECTOR.test(part) && !SCROLL_AREA_SELECTOR.test(part) && !styled.has(part));
    if (unstyled.length === 0) return;
    report({ ruleName: NO_NATIVE_SCROLLBAR, result, node, message: scrollbarMessages.rejected(unstyled.join(", "), overflow) });
  });
};
noNativeScrollbar.ruleName = NO_NATIVE_SCROLLBAR;
noNativeScrollbar.messages = scrollbarMessages;
noNativeScrollbar.meta = { url: "https://github.com/iduuck/systomic/blob/main/docs/rules/no-native-scrollbar.md" };

// ---------------------------------------------------------------------------------------------
// systomic/concentric-radius

const CONCENTRIC_RADIUS = "systomic/concentric-radius";

const concentricMessages = ruleMessages(CONCENTRIC_RADIUS, {
  rejected: (found: string, px: string, outer: string, inset: string, expected: string, replacement: string) =>
    `\`${found}\` is ${px}, but its parent's corners are ${outer} with ${inset} of padding: a concentric inner radius is ${outer} − ${inset} = ${expected}. Use \`${replacement}\`.`,
});

/**
 * Child rules (`.card > .media`, nested `& > .media`) against their parent rule in the same stylesheet:
 * the child's radius should be the parent's radius minus its padding and border.
 */
const concentricRadius: Rule = (primary, secondary: { spacing?: number; radii?: Record<string, number> } = {}) => (root, result) => {
  if (
    !validateOptions(result, CONCENTRIC_RADIUS, { actual: primary }, {
      actual: secondary,
      possible: { spacing: [(value: unknown) => typeof value === "number"], radii: [(value: unknown) => typeof value === "object"] },
      optional: true,
    })
  ) {
    return;
  }
  const scales: Scales = { spacing: secondary?.spacing ?? 4, radii: { ...TAILWIND_RADII, ...secondary?.radii } };
  const boxes = new Map<string, Box>();
  const children: { parent: string; rule: CssRule }[] = [];

  root.walkRules((rule) => {
    if (insideConditionalAtRule(rule) || rule.selector.includes(",")) return;
    const selector = resolveSelector(rule).trim().replace(/\s+/g, " ");
    const box = boxes.get(selector) ?? emptyBox();
    for (const child of rule.nodes ?? []) {
      if (child.type === "decl") applyDeclaration(box, toCamelCase(child.prop), child.value, `${child.prop}: ${child.value}`);
      if (child.type === "atrule" && child.name === "apply") applyClasses(box, child.params.split(/\s+/).filter(Boolean).map((raw) => parseClass(raw)), scales);
    }
    boxes.set(selector, box);
    const match = /^(.+?)\s*>\s*[^\s>+~]+$/.exec(selector);
    if (match) children.push({ parent: (match[1] as string).trim(), rule });
  });

  for (const { parent, rule } of children) {
    const box = boxes.get(parent);
    const check = box ? concentricCheck(box, scales) : null;
    if (!check) continue;
    const passes = (px: number | null) => px === null || px <= 0 || !Number.isFinite(px) || check.accepted.includes(px);
    const data = (found: string, px: number, replacement: string) =>
      concentricMessages.rejected(found, formatPx(px), formatPx(check.outer), formatPx(check.inset), formatPx(check.expected), replacement);
    for (const child of rule.nodes ?? []) {
      if (child.type === "decl" && /^border(-(top|bottom)-(left|right)|-(start|end)-(start|end))?-radius$/.test(child.prop)) {
        const px = applyDeclaration(emptyBox(), "borderRadius", child.value, child.prop).radius;
        if (passes(px)) continue;
        const replacement = `${child.prop}: ${formatPx(check.expected)}`;
        report({ ruleName: CONCENTRIC_RADIUS, result, node: child, message: data(`${child.prop}: ${child.value}`, px as number, replacement) });
      }
      if (child.type === "atrule" && child.name === "apply") {
        for (const raw of child.params.split(/\s+/).filter(Boolean)) {
          const token = parseClass(raw);
          const radius = token.variants.length === 0 ? parseRadiusClass(token.utility, scales) : null;
          if (!radius || passes(radius.px)) continue;
          const value = check.name ?? `[${formatPx(check.expected)}]`;
          const replacement = formatClass({ ...token, utility: radius.corner ? `rounded-${radius.corner}-${value}` : `rounded-${value}` });
          report({ ruleName: CONCENTRIC_RADIUS, result, node: child, word: raw, message: data(raw, radius.px as number, replacement) });
        }
      }
    }
  }
};
concentricRadius.ruleName = CONCENTRIC_RADIUS;
concentricRadius.messages = concentricMessages;
concentricRadius.meta = { url: "https://github.com/iduuck/systomic/blob/main/docs/rules/concentric-radius.md" };

// ---------------------------------------------------------------------------------------------
// systomic/hit-slop

const HIT_SLOP = "systomic/hit-slop";

const hitSlopMessages = ruleMessages(HIT_SLOP, {
  missing: (selector: string, size: string, min: number, replacement: string) =>
    `\`${selector}\` is ${size}: too small to hit reliably. Extend its hit area to ${min}px with a pseudo-element, without changing how it looks: \`${replacement}\`.`,
  tooSmall: (selector: string, size: string, area: string, min: number) =>
    `\`${selector}\` is ${size} and its hit area only reaches ${area}, under ${min}px. Grow the pseudo-element's negative inset.`,
  notPositioned: (selector: string) =>
    `\`${selector}\` has a hit area pseudo-element, but isn't positioned itself: the pseudo-element is placed against another ancestor. Add \`position: relative\`.`,
});

/** The last compound of a selector names a control: `button`, `a`, `[role=switch]`, `.icon-button`, `.color-knob`. */
function interactiveSelector(compound: string): boolean {
  if (/^(button|a|input|select|summary)(?![\w-])/.test(compound)) return true;
  const role = /\[role=["']?([\w-]+)/.exec(compound)?.[1];
  if (role && INTERACTIVE_ROLES.has(role)) return true;
  return [...compound.matchAll(/\.([\w-]+)/g)].some((match) => isInteractiveName(match[1] as string));
}

/** Small controls (`width` / `height` under 24px) need a `::after` / `::before` hit area in the same stylesheet. */
const hitSlop: Rule = (primary, secondary: { minSize?: number; spacing?: number; hitAreaClasses?: Record<string, number> } = {}) => (root, result) => {
  if (
    !validateOptions(result, HIT_SLOP, { actual: primary }, {
      actual: secondary,
      possible: {
        minSize: [(value: unknown) => typeof value === "number"],
        spacing: [(value: unknown) => typeof value === "number"],
        hitAreaClasses: [
          (value: unknown) =>
            typeof value === "object" && value !== null && !Array.isArray(value) && Object.values(value).every((px) => typeof px === "number"),
        ],
      },
      optional: true,
    })
  ) {
    return;
  }
  const minSize = secondary?.minSize ?? DEFAULT_MIN_SIZE;
  const spacing = secondary?.spacing ?? 4;
  const hitAreaClasses = secondary?.hitAreaClasses ?? {};
  const targets = new Map<string, { target: Target; rule: CssRule | AtRule }>();
  // Reports go on the selector's first rule in source order, though layered rules are applied first.
  const order = new Map<CssRule | AtRule, number>();
  const entry = (selector: string, rule: CssRule | AtRule) => {
    const found = targets.get(selector) ?? { target: emptyTarget(), rule };
    if ((order.get(rule) ?? 0) < (order.get(found.rule) ?? 0)) found.rule = rule;
    targets.set(selector, found);
    return found.target;
  };

  // Rules and `@utility` blocks in cascade order: layered CSS (`@utility`, `@layer`) first, then unlayered CSS, which
  // beats every layer whatever the source order; source order within each. A utility's own declarations
  // (`position: relative`) style `.name`.
  const layered: (CssRule | AtRule)[] = [];
  const unlayered: (CssRule | AtRule)[] = [];
  root.walk((node) => {
    if (node.type !== "rule" && !(node.type === "atrule" && node.name === "utility")) return;
    const rule = node as CssRule | AtRule;
    order.set(rule, order.size);
    (insideLayer(rule) ? layered : unlayered).push(rule);
  });
  for (const rule of [...layered, ...unlayered]) {
    if (insideConditionalAtRule(rule)) continue;
    const selectorList = rule.type === "rule" ? resolveSelector(rule) : utilitySelector(rule);
    if (!selectorList) continue;
    for (const raw of selectorList.split(",")) {
      const selector = raw.trim().replace(/\s+/g, " ");
      const pseudoMatch = /^(.*?)::?(after|before)$/.exec(selector);
      const base = pseudoMatch ? (pseudoMatch[1] as string) : selector;
      // States (`:hover`, `[data-active]`) aren't the base size.
      if (/:(?!:?(after|before)$)/.test(selector)) continue;
      const pseudo = pseudoMatch?.[2] as PseudoName | undefined;
      const target = entry(base, rule);
      for (const child of rule.nodes ?? []) {
        if (child.type === "decl") applyHitDeclaration(target, toCamelCase(child.prop), child.value, pseudo);
        if (child.type === "atrule" && child.name === "apply") {
          const tokens = child.params.split(/\s+/).filter(Boolean).map((token) => parseClass(token));
          applyHitClasses(target, pseudo ? tokens.map((token) => ({ ...token, variants: [pseudo, ...token.variants] })) : tokens, spacing, hitAreaClasses);
        }
      }
    }
  }

  for (const [selector, { target, rule }] of targets) {
    const compound = selector.split(/\s*[\s>+~]\s*/).at(-1) ?? "";
    if (!interactiveSelector(compound)) continue;
    const area = hitArea(target, minSize);
    if (!area) continue;
    const enough = area.pseudo !== null && area.width >= minSize && area.height >= minSize;
    if (enough) {
      if (!target.positioned) report({ ruleName: HIT_SLOP, result, node: rule, message: hitSlopMessages.notPositioned(selector) });
      continue;
    }
    if (area.pseudo) {
      report({ ruleName: HIT_SLOP, result, node: rule, message: hitSlopMessages.tooSmall(selector, area.size, `${area.width}×${area.height}px`, minSize) });
      continue;
    }
    const inset = Number(slopStep(target, minSize, spacing)) * spacing;
    const replacement = `${target.positioned ? "" : "position: relative; "}${selector}::${freePseudo(target) ?? "after"} { content: ""; position: absolute; inset: -${inset}px; }`;
    report({ ruleName: HIT_SLOP, result, node: rule, message: hitSlopMessages.missing(selector, area.size, minSize, replacement) });
  }
};
hitSlop.ruleName = HIT_SLOP;
hitSlop.messages = hitSlopMessages;
hitSlop.meta = { url: "https://github.com/iduuck/systomic/blob/main/docs/rules/hit-slop.md" };

// ---------------------------------------------------------------------------------------------
// systomic/max-blur

const MAX_BLUR = "systomic/max-blur";

const blurMessages = ruleMessages(MAX_BLUR, {
  tooHigh: (found: string, px: number, kind: BlurKind, limit: number) =>
    `\`${found}\` blurs ${px}px. Large blur radii are expensive to paint (especially in Safari and over large areas): keep ${BLUR_LABELS[kind]} at or under ${limit}px.`,
});

/** `filter` / `backdrop-filter` / `-webkit-backdrop-filter` with `blur()` over the limit, and `@apply blur-*`. Fixes to the limit. */
const maxBlur: Rule = (primary, secondary: { limits?: Partial<Record<BlurKind, number>>; blurs?: Record<string, number> } = {}) => (root, result) => {
  if (
    !validateOptions(result, MAX_BLUR, { actual: primary }, {
      actual: secondary,
      possible: { limits: [(value: unknown) => typeof value === "object"], blurs: [(value: unknown) => typeof value === "object"] },
      optional: true,
    })
  ) {
    return;
  }
  const limits = { ...DEFAULT_BLUR_LIMITS, ...secondary?.limits };
  const scale = { ...TAILWIND_BLURS, ...secondary?.blurs };
  root.walkDecls((decl) => {
    const kind = blurKindOfProperty(decl.prop);
    if (!kind) return;
    for (const found of blursInValue(decl.value)) {
      if (found.px <= limits[kind]) continue;
      report({
        ruleName: MAX_BLUR,
        result,
        node: decl,
        word: found.raw,
        message: blurMessages.tooHigh(`${decl.prop}: ${decl.value}`, found.px, kind, limits[kind]),
        fix: () => {
          decl.value = decl.value.replace(found.raw, `blur(${limits[kind]}px)`);
        },
      });
    }
  });
  root.walkAtRules("apply", (atRule) => {
    for (const raw of atRule.params.split(/\s+/).filter(Boolean)) {
      const token = parseClass(raw);
      const blur = blurClass(token.utility, scale);
      if (!blur || blur.px === null || blur.px <= limits[blur.kind]) continue;
      const step = largestStepWithin(limits[blur.kind], scale);
      const replacement = formatClass({ ...token, utility: `${blur.prefix}-${step ?? `[${limits[blur.kind]}px]`}` });
      report({
        ruleName: MAX_BLUR,
        result,
        node: atRule,
        word: raw,
        message: blurMessages.tooHigh(raw, blur.px, blur.kind, limits[blur.kind]),
        fix: () => {
          atRule.params = atRule.params.split(/\s+/).map((part) => (part === raw ? replacement : part)).join(" ");
        },
      });
    }
  });
};
maxBlur.ruleName = MAX_BLUR;
maxBlur.messages = blurMessages;
maxBlur.meta = { url: "https://github.com/iduuck/systomic/blob/main/docs/rules/max-blur.md", fixable: true };

// ---------------------------------------------------------------------------------------------
// systomic/interactive-cursor

const INTERACTIVE_CURSOR = "systomic/interactive-cursor";

const cursorMessages = ruleMessages(INTERACTIVE_CURSOR, {
  missingPointer: (selector: string) =>
    `\`${selector}\` styles a clickable element but sets no cursor. Clickable elements show the pointer cursor in this product: add \`cursor: pointer\`.`,
  unexpectedPointer: (selector: string) =>
    `\`${selector}\` sets \`cursor: pointer\`. Clickable elements keep the default cursor in this product, like native buttons.`,
});

/**
 * `cursor: "pointer"`: class selectors that name a control (`.icon-button`, `.tab-trigger`) need a cursor in one of their rules.
 * `cursor: "default"`: `cursor: pointer` on those selectors, and on `button` / `[role=…]`, is removed.
 */
const interactiveCursor: Rule = (primary, secondary: { cursor?: "pointer" | "default" } = {}) => (root, result) => {
  if (
    !validateOptions(result, INTERACTIVE_CURSOR, { actual: primary }, {
      actual: secondary,
      possible: { cursor: ["pointer", "default"] },
      optional: true,
    })
  ) {
    return;
  }
  const mode = secondary?.cursor ?? "pointer";
  /** Class compound without states (`.icon-button`) to its stateless rule, if any, and whether any of its rules sets a cursor. */
  const controls = new Map<string, { rule: CssRule | null; cursor: boolean }>();

  root.walkRules((rule) => {
    for (const raw of resolveSelector(rule).split(",")) {
      const compound = raw.trim().split(/\s*[\s>+~]\s*/).at(-1) ?? "";
      const base = compound.replace(/::?[\w-]+(\([^)]*\))?/g, "").replace(/\[[^\]]*\]/g, (attr) => (attr.startsWith("[role=") ? attr : ""));
      if (!base || !interactiveSelector(base)) continue;
      const cursorDecls = (rule.nodes ?? []).filter((child) => child.type === "decl" && child.prop === "cursor") as Declaration[];
      const applied = (rule.nodes ?? []).some(
        (child) => child.type === "atrule" && child.name === "apply" && child.params.split(/\s+/).some((token) => parseClass(token).utility.startsWith("cursor-")),
      );
      if (mode === "default") {
        for (const decl of cursorDecls) {
          if (decl.value.trim() !== "pointer") continue;
          report({ ruleName: INTERACTIVE_CURSOR, result, node: decl, message: cursorMessages.unexpectedPointer(raw.trim()), fix: () => {
            decl.remove();
          } });
        }
        continue;
      }
      // Pointer: only class selectors; `button` / `[role=…]` rules are resets that may live in another file.
      if (!/\.[\w-]/.test(base)) continue;
      const entry = controls.get(base) ?? { rule: null, cursor: false };
      if (base === compound) entry.rule = rule;
      entry.cursor ||= cursorDecls.length > 0 || applied;
      controls.set(base, entry);
    }
  });

  for (const [selector, { rule, cursor }] of controls) {
    // Only selectors with a stateless rule here: `.button:focus` alone styles a state of a control defined elsewhere.
    if (rule && !cursor) report({ ruleName: INTERACTIVE_CURSOR, result, node: rule, message: cursorMessages.missingPointer(selector) });
  }
};
interactiveCursor.ruleName = INTERACTIVE_CURSOR;
interactiveCursor.messages = cursorMessages;
interactiveCursor.meta = { url: "https://github.com/iduuck/systomic/blob/main/docs/rules/interactive-cursor.md", fixable: true };

// ---------------------------------------------------------------------------------------------
// systomic/interactive-select-none

const INTERACTIVE_SELECT_NONE = "systomic/interactive-select-none";

const selectNoneMessages = ruleMessages(INTERACTIVE_SELECT_NONE, {
  missingSelectNone: (selector: string) =>
    `\`${selector}\` styles a clickable element but sets no \`user-select\`. A double click or a drag across it selects its label: add \`-webkit-user-select: none; user-select: none\` (Safari needs the prefix).`,
});

/**
 * The class in a compound that names a control other than a link, without a BEM modifier
 * (`.button--primary` to `.button`). Link text is content people copy, so `.nav-link` stays
 * selectable; a class with another control word is a control: `.link-button`, `.btn-link`.
 */
const selectNoneControl = (compound: string): string | null => {
  for (const [, name] of compound.matchAll(/\.([\w-]+)/g)) {
    if (isInteractiveName(kebabName(name as string).replace(/(^|-)link(?=-|$)/g, "$1x"))) return `.${(name as string).replace(/--.*$/, "")}`;
  }
  return null;
};

/** Class selectors that name a control (`.icon-button`, `.tab-trigger`) need `user-select` in one of their rules. */
const interactiveSelectNone: Rule = (primary) => (root, result) => {
  if (!validateOptions(result, INTERACTIVE_SELECT_NONE, { actual: primary })) return;
  /** Class compound without states (`.icon-button`) to its stateless rule, if any, and whether any of its rules sets `user-select`. */
  const controls = new Map<string, { rule: CssRule | null; rank: number; userSelect: boolean }>();
  /** Rules with a selector that isn't a control (`.icon-button, .nav-link`): a fix there would reach it too. */
  const mixed = new Set<CssRule>();
  /** The control classes each rule styles. */
  const ruleControls = new Map<CssRule, string[]>();
  /** Where a fix applies most widely: outside `@media` / `@supports`, then the bare class over `.toolbar .icon-button`. */
  const rankOf = (rule: CssRule, raw: string, compound: string) => (insideConditionalAtRule(rule) ? 0 : 2) + (raw.trim() === compound ? 1 : 0);

  root.walkRules((rule) => {
    for (const raw of resolveSelector(rule).split(",")) {
      const compound = raw.trim().split(/\s*[\s>+~]\s*/).at(-1) ?? "";
      // Only class selectors; `button` / `[role=…]` rules are resets that may live in another file.
      // Modifiers count toward their control: `.icon-button.is-active`, `.button--primary` and
      // `.icon-button:hover` are states of `.icon-button`, not controls of their own.
      const base = selectNoneControl(compound.replace(/::?[\w-]+(\([^)]*\))?/g, "").replace(/\[[^\]]*\]/g, ""));
      if (!base) {
        mixed.add(rule);
        continue;
      }
      ruleControls.set(rule, [...(ruleControls.get(rule) ?? []), base]);
      const declared = (rule.nodes ?? []).some((child) => child.type === "decl" && /^(-webkit-)?user-select$/.test(child.prop));
      const applied = (rule.nodes ?? []).some(
        (child) => child.type === "atrule" && child.name === "apply" && child.params.split(/\s+/).some((token) => /^select-(none|text|all|auto)$/.test(parseClass(token).utility)),
      );
      const entry = controls.get(base) ?? { rule: null, rank: -1, userSelect: false };
      if (base === compound && rankOf(rule, raw, compound) > entry.rank) {
        entry.rule = rule;
        entry.rank = rankOf(rule, raw, compound);
      }
      entry.userSelect ||= declared || applied;
      controls.set(base, entry);
    }
  });

  /** One report per CSS rule, naming its unset control selectors (`.icon-button, .close-button { … }`). */
  const missing = new Map<CssRule, string[]>();
  for (const [selector, { rule, userSelect }] of controls) {
    // Only selectors with a stateless rule here: `.button:focus` alone styles a state of a control defined elsewhere.
    if (!rule || userSelect) continue;
    missing.set(rule, [...(missing.get(rule) ?? []), selector]);
  }
  for (const [rule, selectors] of missing) {
    // No fix for a rule that also styles a link (`.icon-button, .nav-link`) or a control with its own
    // `user-select` (`.copy-button { user-select: text }`): the fix would override it.
    const others = mixed.has(rule) || (ruleControls.get(rule) ?? []).some((base) => controls.get(base)?.userSelect);
    report({
      ruleName: INTERACTIVE_SELECT_NONE,
      result,
      node: rule,
      message: selectNoneMessages.missingSelectNone(selectors.join(", ")),
      fix: others
        ? undefined
        : () => {
            rule.append({ prop: "-webkit-user-select", value: "none" }, { prop: "user-select", value: "none" });
          },
    });
  }
};
interactiveSelectNone.ruleName = INTERACTIVE_SELECT_NONE;
interactiveSelectNone.messages = selectNoneMessages;
interactiveSelectNone.meta = { url: "https://github.com/iduuck/systomic/blob/main/docs/rules/interactive-select-none.md", fixable: true };

// ---------------------------------------------------------------------------------------------
// systomic/prefer-transition

const PREFER_TRANSITION = "systomic/prefer-transition";

const transitionMessages = ruleMessages(PREFER_TRANSITION, {
  rejected: (found: string, trigger: string) =>
    `\`${found}\` runs keyframes when \`${trigger}\` changes. Keyframes always start from their first frame, so changing it mid-animation (closing a drawer while it opens) makes the element jump. Consider a transition: it starts from where the element is.`,
});

/** The state part of the selector a node sits in (`[data-state="open"]`, `[data-open]`, `.is-open`), nesting resolved. */
function stateOfSelector(node: { parent?: unknown }): string | null {
  // Every enclosing rule, also across at-rules: `.drawer[data-state="open"] { @media (…) { .panel { animation: … } } }`.
  let parent = node.parent as { type?: string; parent?: unknown } | undefined;
  while (parent && parent.type !== "root") {
    if (parent.type === "rule") {
      const state = stateInSelector(resolveSelector(parent as CssRule));
      if (state) return state;
    }
    parent = parent.parent as typeof parent;
  }
  return null;
}

/** What sets the animation names in a rule: an `animation` / `animation-name` declaration, or an `@apply` with `animate-*`. */
type AnimationSetter =
  | { kind: "decl"; node: Declaration; important: boolean }
  | { kind: "apply"; node: AtRule; token: ClassToken; important: boolean };

/** Variant-less `animate-*` utilities that set the animation (not modifiers like `animate-duration-300`). */
const setsAnimation = (token: ClassToken) =>
  token.variants.length === 0 && (isKeyframeClass(token.utility) || token.utility === "animate-none");

/**
 * The setter whose animation names apply in a rule, in source order (`@apply` sits where it stands):
 * the last `!important` one, else the last one.
 */
function winningSetter(rule: { nodes?: unknown[] } | undefined): AnimationSetter | undefined {
  const setters: AnimationSetter[] = [];
  for (const node of (rule?.nodes ?? []) as (Declaration | AtRule)[]) {
    if (node.type === "decl" && /^animation(-name)?$/.test(node.prop)) {
      setters.push({ kind: "decl", node, important: Boolean(node.important) });
    } else if (node.type === "atrule" && node.name === "apply") {
      const important = /!important\b/.test(node.params);
      const token = node.params
        .split(/\s+/)
        .filter(Boolean)
        .map((raw) => parseClass(raw))
        .findLast(setsAnimation);
      if (token) setters.push({ kind: "apply", node, token, important: important || token.important });
    }
  }
  return setters.findLast((setter) => setter.important) ?? setters.at(-1);
}

/** A suggestion, so no autofix: switching to a transition means restructuring the styles. */
const preferTransition: Rule = (primary) => (root, result) => {
  if (!validateOptions(result, PREFER_TRANSITION, { actual: primary })) return;
  root.walkDecls(/^animation(-name)?$/, (decl) => {
    // Once per rule, on what sets the names last (`!important` first), also counting `@apply animate-*`.
    const winner = winningSetter(decl.parent as { nodes?: unknown[] });
    if (winner?.node !== decl || !namesKeyframes(decl.value, decl.prop === "animation")) return;
    // Loops from the rule's winning `animation-iteration-count` / shorthands, as animation-duration reads them.
    if (!cascadeRunsOnce(ruleAnimationCascade(decl))) return;
    const trigger = stateOfSelector(decl);
    if (!trigger) return;
    report({ ruleName: PREFER_TRANSITION, result, node: decl, message: transitionMessages.rejected(`${decl.prop}: ${decl.value}`, trigger) });
  });
  root.walkAtRules("apply", (atRule) => {
    const selectorState = stateOfSelector(atRule);
    const tokens = atRule.params.split(/\s+/).filter(Boolean).map((raw) => parseClass(raw));
    const modifiers = tokens.filter((token) => isLoopModifier(token.utility));
    const siblings = (atRule.parent as CssRule | undefined)?.nodes ?? [];
    const winner = winningSetter(atRule.parent as { nodes?: unknown[] });
    // Loops set after the `@apply` (`animation-iteration-count: infinite`): the utility's shorthand resets earlier ones.
    const after = siblings.slice(siblings.indexOf(atRule) + 1).filter((node): node is Declaration => node.type === "decl");
    const loopsAfter = !cascadeRunsOnce(animationCascade(after.map((node) => ({ property: node.prop, value: node.value, important: node.important }))));
    for (const token of tokens) {
      if (!isKeyframeClass(token.utility)) continue;
      const variant = stateVariant(token.variants);
      // A loop modifier without variants (it sets a variable the animation reads) or under the same variants, as in Oxlint.
      const sameVariants = (modifier: ClassToken) => modifier.variants.length === 0 || modifier.variants.join(":") === token.variants.join(":");
      if (variant) {
        // A variant makes its own nested rule, so what the parent rule sets doesn't override it.
        if (modifiers.some(sameVariants)) continue;
      } else {
        // Only the utility that wins the rule plays (not one overridden by a later `@apply` or declaration).
        const wins = winner?.kind === "apply" && winner.node === atRule && winner.token.raw === token.raw;
        if (!selectorState || !wins || loopsAfter || modifiers.some(sameVariants)) continue;
      }
      report({
        ruleName: PREFER_TRANSITION,
        result,
        node: atRule,
        word: token.raw,
        message: transitionMessages.rejected(`@apply ${token.raw}`, variant ?? (selectorState as string)),
      });
    }
  });
};
preferTransition.ruleName = PREFER_TRANSITION;
preferTransition.messages = transitionMessages;
preferTransition.meta = { url: "https://github.com/iduuck/systomic/blob/main/docs/rules/prefer-transition.md" };

// ---------------------------------------------------------------------------------------------
// systomic/letter-spacing

const LETTER_SPACING = "systomic/letter-spacing";

const letterSpacingMessages = ruleMessages(LETTER_SPACING, {
  outOfRange: (found: string, value: string, direction: string, min: string, max: string) =>
    `\`${found}\` sets letter spacing to ${value}, ${direction} the allowed ${min} to ${max} range.`,
  outOfRangeSign: (found: string, sign: string, direction: string, min: string, max: string) =>
    `\`${found}\` sets ${sign} letter spacing, ${direction} the allowed ${min} to ${max} range.`,
});

interface LetterSpacingOptions {
  min?: string;
  max?: string;
  baseFontSize?: number;
  trackings?: Record<string, string>;
  fontSizes?: Record<string, number>;
}

const isNumber = (value: unknown) => typeof value === "number" && Number.isFinite(value);
const isObject = (value: unknown) => typeof value === "object" && value !== null;

/** Font size in px declared on the same CSS rule (from `font-size`, `font` or `@apply text-*`). */
function ruleFontSizePx(parent: { nodes?: unknown[] } | undefined, customFontSizes: Record<string, number>): number | undefined {
  let found: number | undefined;
  for (const child of (parent?.nodes ?? []) as (Declaration | AtRule)[]) {
    if (child.type === "decl") {
      const px = fontSizeFromCssValue(child.prop, child.value);
      if (px !== undefined) found = px;
    } else if (child.type === "atrule" && child.name === "apply") {
      const tokens = child.params.split(/\s+/).filter(Boolean).map((raw) => parseClass(raw));
      const px = fontSizeFromTokens(tokens, customFontSizes);
      if (px !== undefined) found = px;
    }
  }
  return found;
}

const letterSpacing: Rule = (primary, secondary: LetterSpacingOptions = {}) => (root, result) => {
  if (
    !validateOptions(result, LETTER_SPACING, { actual: primary }, {
      actual: secondary,
      possible: {
        min: [isString],
        max: [isString],
        baseFontSize: [isNumber],
        trackings: [isObject],
        fontSizes: [isObject],
      },
      optional: true,
    })
  ) {
    return;
  }
  const baseFontSize = secondary?.baseFontSize ?? DEFAULT_BASE_FONT_SIZE;
  const minEm = parseBound(secondary?.min ?? DEFAULT_MIN, baseFontSize);
  const maxEm = parseBound(secondary?.max ?? DEFAULT_MAX, baseFontSize);
  if (minEm === null || maxEm === null || minEm > maxEm) return;

  const minLabel = formatPercent(minEm);
  const maxLabel = formatPercent(maxEm);
  const scale = buildTrackingScale(secondary?.trackings, baseFontSize);
  const fontSizes = secondary?.fontSizes ?? {};

  root.walkDecls(/^letter-spacing$/i, (decl) => {
    const fontSizePx = ruleFontSizePx(decl.parent as { nodes?: unknown[] }, fontSizes);
    const parsed = parseLetterSpacing(decl.value, { fontSizePx, rootFontSize: baseFontSize });
    if (!parsed) return;
    const violation = checkLetterSpacingRange(parsed, minEm, maxEm);
    if (!violation) return;
    const message =
      parsed.kind === "exact"
        ? letterSpacingMessages.outOfRange(`${decl.prop}: ${decl.value}`, formatPercent(parsed.em), violation.direction, minLabel, maxLabel)
        : letterSpacingMessages.outOfRangeSign(`${decl.prop}: ${decl.value}`, parsed.sign === 1 ? "positive" : "negative", violation.direction, minLabel, maxLabel);
    report({
      ruleName: LETTER_SPACING,
      result,
      node: decl,
      word: decl.value,
      message,
      fix: () => {
        decl.value = formatCssEm(violation.boundEm);
      },
    });
  });

  root.walkAtRules("apply", (atRule) => {
    const parts = atRule.params.split(/\s+/).filter(Boolean);
    const tokens = parts.map((raw) => parseClass(raw));
    const fontSizePx = fontSizeFromTokens(tokens, fontSizes) ?? ruleFontSizePx(atRule.parent as { nodes?: unknown[] }, fontSizes);
    const parseOpts = { fontSizePx, rootFontSize: baseFontSize };

    for (const token of tokens) {
      const tracked = trackingClass(token, scale, parseOpts);
      if (tracked) {
        const violation = checkLetterSpacingRange(tracked, minEm, maxEm);
        if (!violation) continue;
        const replacement = formatClass({ ...token, negative: false, utility: trackingUtilityFor(violation.boundEm, scale) });
        const message =
          tracked.kind === "exact"
            ? letterSpacingMessages.outOfRange(token.raw, formatPercent(tracked.em), violation.direction, minLabel, maxLabel)
            : letterSpacingMessages.outOfRangeSign(token.raw, tracked.sign === 1 ? "positive" : "negative", violation.direction, minLabel, maxLabel);
        report({
          ruleName: LETTER_SPACING,
          result,
          node: atRule,
          word: token.raw,
          message,
          fix: () => {
            atRule.params = atRule.params.split(/\s+/).map((part) => (part === token.raw ? replacement : part)).join(" ");
          },
        });
        continue;
      }

      const rawProp = arbitraryLetterSpacing(token.utility);
      if (rawProp !== null) {
        const parsed = parseLetterSpacing(rawProp, parseOpts);
        if (!parsed) continue;
        const violation = checkLetterSpacingRange(parsed, minEm, maxEm);
        if (!violation) continue;
        const replacement = formatClass({ ...token, negative: false, utility: `[letter-spacing:${formatCssEm(violation.boundEm)}]` });
        const message =
          parsed.kind === "exact"
            ? letterSpacingMessages.outOfRange(token.raw, formatPercent(parsed.em), violation.direction, minLabel, maxLabel)
            : letterSpacingMessages.outOfRangeSign(token.raw, parsed.sign === 1 ? "positive" : "negative", violation.direction, minLabel, maxLabel);
        report({
          ruleName: LETTER_SPACING,
          result,
          node: atRule,
          word: token.raw,
          message,
          fix: () => {
            atRule.params = atRule.params.split(/\s+/).map((part) => (part === token.raw ? replacement : part)).join(" ");
          },
        });
      }
    }
  });
};
letterSpacing.ruleName = LETTER_SPACING;
letterSpacing.messages = letterSpacingMessages;
letterSpacing.meta = { url: "https://github.com/iduuck/systomic/blob/main/docs/rules/letter-spacing.md", fixable: true };

// ---------------------------------------------------------------------------------------------
// systomic/prefer-semantic-colors

const PREFER_SEMANTIC_COLORS = "systomic/prefer-semantic-colors";

const preferSemanticColorsMessages = ruleMessages(PREFER_SEMANTIC_COLORS, {
  palette: (found: string, color: string) =>
    `\`${found}\` uses the palette color \`${color}\`. Use a semantic color token that says what the color is for.`,
  hardcoded: (found: string) => `\`${found}\` hardcodes a color. Use a semantic color token that says what the color is for.`,
});

interface SemanticColorsOptions {
  palette?: string[];
  extendTailwind?: boolean;
  hardcoded?: boolean;
  allow?: string[];
}

const isBoolean = (value: unknown) => typeof value === "boolean";
const globPattern = (glob: string) => new RegExp(`^${glob.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*")}$`);

const preferSemanticColors: Rule = (primary, secondary: SemanticColorsOptions = {}) => (root, result) => {
  if (
    !validateOptions(result, PREFER_SEMANTIC_COLORS, { actual: primary }, {
      actual: secondary,
      possible: { palette: [isString], extendTailwind: [isBoolean], hardcoded: [isBoolean], allow: [isString] },
      optional: true,
    })
  ) {
    return;
  }
  const palette = new Palette(secondary ?? {});
  // No other Stylelint rule reports raw colors, so they count here by default.
  const checkHardcoded = secondary?.hardcoded ?? true;
  const allow = (secondary?.allow ?? []).map(globPattern);
  const allowed = (...candidates: string[]) => candidates.some((candidate) => allow.some((pattern) => pattern.test(candidate)));

  root.walkDecls((decl) => {
    // Custom properties and preprocessor variables define tokens (`--primary: var(--color-blue-600)`).
    if (/^(--|\$|@)/.test(decl.prop)) return;
    const found = `${decl.prop}: ${decl.value}`;
    const reference = palette.referencesIn(decl.value).find((color) => !allowed(decl.value, color));
    if (reference) {
      report({ ruleName: PREFER_SEMANTIC_COLORS, result, node: decl, word: decl.value, message: preferSemanticColorsMessages.palette(found, reference) });
      return;
    }
    if (!checkHardcoded || allowed(decl.value)) return;
    if (!hardcodesColor(toCamelCase(decl.prop.toLowerCase()), decl.value)) return;
    report({ ruleName: PREFER_SEMANTIC_COLORS, result, node: decl, word: decl.value, message: preferSemanticColorsMessages.hardcoded(found) });
  });

  root.walkAtRules("apply", (atRule) => {
    for (const raw of atRule.params.split(/\s+/).filter(Boolean)) {
      const token = parseClass(raw);
      const colors = [palette.ofUtility(token.utility) ?? [], palette.referencesIn(token.utility)].flat();
      if (colors.length) {
        const color = colors.find((name) => !allowed(raw, token.utility, name));
        if (!color) continue;
        report({ ruleName: PREFER_SEMANTIC_COLORS, result, node: atRule, word: raw, message: preferSemanticColorsMessages.palette(raw, color) });
        continue;
      }
      if (!checkHardcoded) continue;
      const parsed = arbitraryValue(token.utility);
      if (!parsed || TOKEN_REFERENCE.test(parsed.value) || /url\(/.test(parsed.value) || !COLOR.test(parsed.value)) continue;
      if (allowed(raw, token.utility, parsed.value)) continue;
      report({ ruleName: PREFER_SEMANTIC_COLORS, result, node: atRule, word: raw, message: preferSemanticColorsMessages.hardcoded(raw) });
    }
  });
};
preferSemanticColors.ruleName = PREFER_SEMANTIC_COLORS;
preferSemanticColors.messages = preferSemanticColorsMessages;
preferSemanticColors.meta = { url: "https://github.com/iduuck/systomic/blob/main/docs/rules/prefer-semantic-colors.md" };

export default [
  createPlugin(INPUT_FONT_SIZE, inputFontSize),
  createPlugin(FOCUS_VISIBLE, focusVisible),
  createPlugin(PREFER_DVH, preferDvh),
  createPlugin(ORIGIN_AWARE_SCALE, originAwareScale),
  createPlugin(ANIMATION_DURATION, animationDuration),
  createPlugin(DROPDOWN_SCROLL_PADDING, dropdownScrollPadding),
  createPlugin(NO_NATIVE_SCROLLBAR, noNativeScrollbar),
  createPlugin(CONCENTRIC_RADIUS, concentricRadius),
  createPlugin(HIT_SLOP, hitSlop),
  createPlugin(LETTER_SPACING, letterSpacing),
  createPlugin(MAX_BLUR, maxBlur),
  createPlugin(PREFER_TRANSITION, preferTransition),
  createPlugin(INTERACTIVE_CURSOR, interactiveCursor),
  createPlugin(INTERACTIVE_SELECT_NONE, interactiveSelectNone),
  createPlugin(PREFER_SEMANTIC_COLORS, preferSemanticColors),
];
