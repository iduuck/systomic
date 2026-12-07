import type { ClassToken } from "./classes.ts";
import { cssLengthToPx, fontShorthandSize, tailwindFontSize } from "./font-size.ts";

/**
 * Letter-spacing range checks across CSS units and Tailwind `tracking-*` utilities.
 * Shared by the Oxlint rule and Stylelint.
 */

export const DEFAULT_MIN = "-2%";
export const DEFAULT_MAX = "0%";
export const DEFAULT_BASE_FONT_SIZE = 16;

/** Tailwind's default `tracking-*` scale in em. */
export const TAILWIND_TRACKINGS: Record<string, number> = {
  tighter: -0.05,
  tight: -0.025,
  normal: 0,
  wide: 0.025,
  wider: 0.05,
  widest: 0.1,
};

const EPSILON = 1e-9;

const NUMBER_AND_UNIT = /^\s*([+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?)\s*([a-z%]*)\s*$/i;

/** Viewport and container units whose sign is known, but not their em magnitude. */
const RELATIVE_VIEWPORT_UNITS = new Set([
  "vw", "vh", "vi", "vb", "vmin", "vmax",
  "svw", "svh", "svi", "svb", "svmin", "svmax",
  "lvw", "lvh", "lvi", "lvb", "lvmin", "lvmax",
  "dvw", "dvh", "dvi", "dvb", "dvmin", "dvmax",
  "cqw", "cqh", "cqi", "cqb", "cqmin", "cqmax",
]);

export type ParsedLetterSpacing =
  | { kind: "exact"; em: number }
  | { kind: "sign"; sign: 1 | -1 };

export interface ParseOptions {
  /** Element font size in px for converting absolute/root units. Defaults to `rootFontSize`. */
  fontSizePx?: number;
  /** Root font size in px for `rem` and friends. Defaults to `16`. */
  rootFontSize?: number;
  /** Treat a unitless non-zero number as px (React inline style behaviour). */
  unitlessAsPx?: boolean;
}

const normalizeZero = (n: number) => (Math.abs(n) < EPSILON ? 0 : n);

/**
 * Parse a CSS `letter-spacing` value into `em` (where `1%` = `0.01em`), or a sign-only result
 * for viewport/container units. Returns `null` for dynamic values (`var()`, `calc()`, CSS-wide keywords).
 */
export function parseLetterSpacing(value: string | number, options: ParseOptions = {}): ParsedLetterSpacing | null {
  const rootFontSize = options.rootFontSize ?? DEFAULT_BASE_FONT_SIZE;
  const fontSizePx = options.fontSizePx ?? rootFontSize;

  if (typeof value === "number") {
    if (!Number.isFinite(value)) return null;
    if (value === 0) return { kind: "exact", em: 0 };
    if (!options.unitlessAsPx) return null;
    return { kind: "exact", em: normalizeZero(value / fontSizePx) };
  }

  const trimmed = value.trim();
  if (!trimmed) return null;
  const lower = trimmed.toLowerCase();
  if (lower === "normal") return { kind: "exact", em: 0 };

  const match = NUMBER_AND_UNIT.exec(trimmed);
  if (!match) return null;

  const num = Number(match[1]);
  if (!Number.isFinite(num)) return null;
  const unit = (match[2] ?? "").toLowerCase();

  if (num === 0) {
    if (unit === "" || unit === "%" || isKnownLengthUnit(unit)) return { kind: "exact", em: 0 };
    return null;
  }

  switch (unit) {
    case "":
      return options.unitlessAsPx ? { kind: "exact", em: normalizeZero(num / fontSizePx) } : null;
    // Font-relative units (independent of element font-size)
    case "em":
      return { kind: "exact", em: normalizeZero(num) };
    case "%":
      return { kind: "exact", em: normalizeZero(num / 100) };
    case "ch":
    case "ex":
      return { kind: "exact", em: normalizeZero(num * 0.5) };
    case "cap":
      return { kind: "exact", em: normalizeZero(num * 0.7) };
    case "ic":
      return { kind: "exact", em: normalizeZero(num) };
    case "lh":
      return { kind: "exact", em: normalizeZero(num * 1.2) };
    // Root-relative units
    case "rem":
      return { kind: "exact", em: normalizeZero((num * rootFontSize) / fontSizePx) };
    case "rch":
    case "rex":
      return { kind: "exact", em: normalizeZero((num * 0.5 * rootFontSize) / fontSizePx) };
    case "rcap":
      return { kind: "exact", em: normalizeZero((num * 0.7 * rootFontSize) / fontSizePx) };
    case "ric":
      return { kind: "exact", em: normalizeZero((num * rootFontSize) / fontSizePx) };
    case "rlh":
      return { kind: "exact", em: normalizeZero((num * 1.2 * rootFontSize) / fontSizePx) };
    // Absolute length units (CSS Values & Units Level 4: 1in = 96px)
    case "px":
      return { kind: "exact", em: normalizeZero(num / fontSizePx) };
    case "pt":
      return { kind: "exact", em: normalizeZero((num * (96 / 72)) / fontSizePx) };
    case "pc":
      return { kind: "exact", em: normalizeZero((num * 16) / fontSizePx) };
    case "in":
      return { kind: "exact", em: normalizeZero((num * 96) / fontSizePx) };
    case "cm":
      return { kind: "exact", em: normalizeZero((num * (96 / 2.54)) / fontSizePx) };
    case "mm":
      return { kind: "exact", em: normalizeZero((num * (96 / 25.4)) / fontSizePx) };
    case "q":
      return { kind: "exact", em: normalizeZero((num * (96 / 101.6)) / fontSizePx) };
    default:
      if (RELATIVE_VIEWPORT_UNITS.has(unit)) return { kind: "sign", sign: num > 0 ? 1 : -1 };
      return null;
  }
}

const KNOWN_LENGTH_UNITS = new Set([
  "em", "ch", "ex", "cap", "ic", "lh",
  "rem", "rch", "rex", "rcap", "ric", "rlh",
  "px", "pt", "pc", "in", "cm", "mm", "q",
  ...RELATIVE_VIEWPORT_UNITS,
]);

function isKnownLengthUnit(unit: string): boolean {
  return KNOWN_LENGTH_UNITS.has(unit);
}

/** Parse a config bound (`"-2%"`, `"-0.02em"`, `"0%"`, `"0"`, `"-0.5px"`) to `em`. */
export function parseBound(value: string, baseFontSize = DEFAULT_BASE_FONT_SIZE): number | null {
  const parsed = parseLetterSpacing(value, { fontSizePx: baseFontSize, rootFontSize: baseFontSize });
  return parsed?.kind === "exact" ? parsed.em : null;
}

/** Build a merged Tailwind `tracking-*` scale from defaults and user-supplied custom values. */
export function buildTrackingScale(
  custom: Record<string, string> | undefined,
  baseFontSize = DEFAULT_BASE_FONT_SIZE,
): Record<string, number> {
  const scale: Record<string, number> = { ...TAILWIND_TRACKINGS };
  if (!custom) return scale;
  for (const [name, raw] of Object.entries(custom)) {
    const em = parseBound(raw, baseFontSize);
    if (em !== null) scale[name] = em;
  }
  return scale;
}

/** Parse a Tailwind `tracking-*` class token into a `ParsedLetterSpacing`. Returns `null` if not a tracking class or dynamic. */
export function trackingClass(
  token: Pick<ClassToken, "utility" | "negative">,
  scale: Record<string, number>,
  options: ParseOptions = {},
): ParsedLetterSpacing | null {
  if (!token.utility.startsWith("tracking-")) return null;
  const value = token.utility.slice("tracking-".length);
  if (!value) return null;

  let parsed: ParsedLetterSpacing | null = null;
  if (value in scale) {
    parsed = { kind: "exact", em: scale[value] as number };
  } else {
    const arbitrary = /^\[(?:length:)?([^\]]+)\]$/.exec(value);
    if (arbitrary) {
      parsed = parseLetterSpacing((arbitrary[1] as string).replace(/_/g, " "), options);
    }
  }
  if (!parsed) return null;
  if (!token.negative) return parsed;
  if (parsed.kind === "exact") return { kind: "exact", em: normalizeZero(-parsed.em) };
  return { kind: "sign", sign: parsed.sign === 1 ? -1 : 1 };
}

/** Extract the raw value from an arbitrary `[letter-spacing:...]` Tailwind utility, or `null`. */
export function arbitraryLetterSpacing(utility: string): string | null {
  const match = /^\[letter-spacing:(.+)\]$/i.exec(utility);
  return match ? (match[1] as string).replace(/_/g, " ") : null;
}

/** Whether a CSS / JS property name is `letter-spacing` / `letterSpacing`. */
export function isLetterSpacingProperty(property: string): boolean {
  return property === "letterSpacing" || property.toLowerCase() === "letter-spacing";
}

export interface RangeCheck {
  direction: "above" | "below";
  boundEm: number;
}

/** Check whether a parsed letter-spacing falls outside `[minEm, maxEm]`. */
export function checkLetterSpacingRange(parsed: ParsedLetterSpacing, minEm: number, maxEm: number): RangeCheck | null {
  if (parsed.kind === "exact") {
    if (parsed.em > maxEm + EPSILON) return { direction: "above", boundEm: maxEm };
    if (parsed.em < minEm - EPSILON) return { direction: "below", boundEm: minEm };
    return null;
  }
  if (parsed.sign === 1 && maxEm <= EPSILON) return { direction: "above", boundEm: maxEm };
  if (parsed.sign === -1 && minEm >= -EPSILON) return { direction: "below", boundEm: minEm };
  return null;
}

/** Format an `em` value as a percentage string (`-0.02` -> `"-2%"`, `0.025` -> `"2.5%"`). */
export function formatPercent(em: number): string {
  const pct = normalizeZero(em * 100);
  const rounded = Number(pct.toFixed(2));
  return `${rounded === 0 ? 0 : rounded}%`;
}

/** Format an `em` value as a CSS length (`0` -> `"0"`, `-0.02` -> `"-0.02em"`). */
export function formatCssEm(em: number): string {
  const clean = normalizeZero(em);
  if (clean === 0) return "0";
  const rounded = Number(clean.toFixed(4));
  return `${rounded}em`;
}

/** Best Tailwind `tracking-*` utility for a target `em` value (named step if exact, else arbitrary). */
export function trackingUtilityFor(em: number, scale: Record<string, number>): string {
  const clean = normalizeZero(em);
  for (const [name, stepEm] of Object.entries(scale)) {
    if (Math.abs(stepEm - clean) < EPSILON) return `tracking-${name}`;
  }
  return `tracking-[${formatCssEm(clean)}]`;
}

/** Find a font-size in px from a list of Tailwind class tokens (ignoring responsive/pseudo variants). */
export function fontSizeFromTokens(tokens: ClassToken[], customFontSizes: Record<string, number> = {}): number | undefined {
  let found: number | undefined;
  for (const token of tokens) {
    if (token.variants.length > 0) continue;
    const px = tailwindFontSize(token.utility, customFontSizes);
    if (typeof px === "number" && px > 0) found = px;
  }
  return found;
}

/** Parse a `font-size` or `font` declaration value to px (positive only). */
export function fontSizeFromCssValue(prop: string, value: string | number): number | undefined {
  const lower = prop.toLowerCase();
  const px =
    lower === "font" && typeof value === "string"
      ? fontShorthandSize(value)
      : lower === "font-size" || lower === "fontsize"
        ? cssLengthToPx(value)
        : null;
  return px !== null && px > 0 ? px : undefined;
}
