/**
 * Colors in classes, style values and CSS: raw values (`#fff`, `rgb(…)`, `red`) and references to palette
 * primitives (`bg-blue-500`, `var(--color-blue-500)`, `colors.blue500`) instead of semantic tokens.
 * Shared by `no-hardcoded-values` (raw values) and `prefer-semantic-colors` (palette primitives).
 */

/** A raw color value: hex or a color function. */
export const COLOR = /#[\da-f]{3,8}\b|\b(rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)\(/i;
/** A reference to a token (`var(--x)`, `theme(…)`, `--x`), not a raw value. */
export const TOKEN_REFERENCE = /var\(|theme\(|--/;

/** Style properties (camelCase) whose value is a single color. */
export const COLOR_PROPERTIES = new Set([
  "color", "background", "backgroundColor", "borderColor", "borderTopColor", "borderRightColor", "borderBottomColor",
  "borderLeftColor", "outlineColor", "fill", "stroke", "caretColor", "accentColor", "textDecorationColor", "stopColor",
]);
/** Color values that aren't colors from a palette. */
export const COLOR_KEYWORDS = new Set(["transparent", "currentcolor", "inherit", "initial", "unset", "revert", "none", "auto"]);
/** JSX attributes that take a color. */
export const COLOR_ATTRIBUTES = new Set(["color", "fill", "stroke", "stopColor", "floodColor", "lightingColor", "bgcolor"]);

/** Shorthands (camelCase) that can contain a color next to other values (`border: 1px solid red`). */
const COLOR_SHORTHANDS = new Set([
  "border", "borderTop", "borderRight", "borderBottom", "borderLeft", "borderBlock", "borderInline", "borderBlockStart",
  "borderBlockEnd", "borderInlineStart", "borderInlineEnd", "outline", "boxShadow", "textShadow", "textDecoration", "columnRule",
]);

/** CSS named colors. */
const NAMED_COLORS = new Set([
  "aliceblue", "antiquewhite", "aqua", "aquamarine", "azure", "beige", "bisque", "black", "blanchedalmond", "blue",
  "blueviolet", "brown", "burlywood", "cadetblue", "chartreuse", "chocolate", "coral", "cornflowerblue", "cornsilk",
  "crimson", "cyan", "darkblue", "darkcyan", "darkgoldenrod", "darkgray", "darkgreen", "darkgrey", "darkkhaki",
  "darkmagenta", "darkolivegreen", "darkorange", "darkorchid", "darkred", "darksalmon", "darkseagreen",
  "darkslateblue", "darkslategray", "darkslategrey", "darkturquoise", "darkviolet", "deeppink", "deepskyblue",
  "dimgray", "dimgrey", "dodgerblue", "firebrick", "floralwhite", "forestgreen", "fuchsia", "gainsboro", "ghostwhite",
  "gold", "goldenrod", "gray", "green", "greenyellow", "grey", "honeydew", "hotpink", "indianred", "indigo", "ivory",
  "khaki", "lavender", "lavenderblush", "lawngreen", "lemonchiffon", "lightblue", "lightcoral", "lightcyan",
  "lightgoldenrodyellow", "lightgray", "lightgreen", "lightgrey", "lightpink", "lightsalmon", "lightseagreen",
  "lightskyblue", "lightslategray", "lightslategrey", "lightsteelblue", "lightyellow", "lime", "limegreen", "linen",
  "magenta", "maroon", "mediumaquamarine", "mediumblue", "mediumorchid", "mediumpurple", "mediumseagreen",
  "mediumslateblue", "mediumspringgreen", "mediumturquoise", "mediumvioletred", "midnightblue", "mintcream",
  "mistyrose", "moccasin", "navajowhite", "navy", "oldlace", "olive", "olivedrab", "orange", "orangered", "orchid",
  "palegoldenrod", "palegreen", "paleturquoise", "palevioletred", "papayawhip", "peachpuff", "peru", "pink", "plum",
  "powderblue", "purple", "rebeccapurple", "red", "rosybrown", "royalblue", "saddlebrown", "salmon", "sandybrown",
  "seagreen", "seashell", "sienna", "silver", "skyblue", "slateblue", "slategray", "slategrey", "snow", "springgreen",
  "steelblue", "tan", "teal", "thistle", "tomato", "turquoise", "violet", "wheat", "white", "whitesmoke", "yellow",
  "yellowgreen",
]);

/** Quoted text (`content: "#fff"`) and URLs (`url(#gradient)`) can't hold a color. */
const withoutTextAndUrls = (value: string) => value.replace(/(["'])(?:\\.|(?!\1).)*\1/g, "").replace(/url\([^)]*\)/gi, "");

/** A named color as a whole word of the value, outside `var(…)` names (`--red`). */
const hasNamedColor = (value: string) => value.split(/[\s,()/]+/).some((word) => NAMED_COLORS.has(word.toLowerCase()));

/** Whether a static style value hardcodes a color (`color: "red"`, `border: "1px solid red"`, `boxShadow: "0 1px 2px #0003"`). */
export function hardcodesColor(property: string, raw: string): boolean {
  const value = withoutTextAndUrls(raw);
  const takesColor = COLOR_PROPERTIES.has(property);
  if ((takesColor || COLOR_SHORTHANDS.has(property)) && hasNamedColor(value)) return true;
  if (takesColor) return COLOR.test(value);
  return COLOR.test(value) && !TOKEN_REFERENCE.test(value);
}

/** Tailwind's default color families (`blue-500`). `white` and `black` are single colors. */
export const TAILWIND_COLOR_FAMILIES = [
  "slate", "gray", "zinc", "neutral", "stone", "red", "orange", "amber", "yellow", "lime", "green", "emerald",
  "teal", "cyan", "sky", "blue", "indigo", "violet", "purple", "fuchsia", "pink", "rose", "mauve", "olive", "mist", "taupe",
];
export const TAILWIND_SINGLE_COLORS = ["white", "black"];

/** Utilities that take a color (`bg-*`, `text-*`, `ring-offset-*`, …). */
const COLOR_UTILITY =
  "bg|text|border(?:-[xytrblse]|-b[se])?|outline|ring|ring-offset|inset-ring|shadow|inset-shadow|drop-shadow|text-shadow|divide|fill|stroke|from|via|to|decoration|placeholder|caret|accent";

const escape = (value: string) => value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** A palette color found in a class, value or name. */
export interface PaletteMatch {
  /** As written, for example `bg-blue-500/50` or `var(--color-blue-500)`. */
  found: string;
  /** The palette color, for example `blue-500`. */
  color: string;
}

export interface PaletteOptions {
  /** Extra color families that are palette primitives (`["brand"]` for `bg-brand-500`). */
  palette?: string[];
  /** Merge `palette` with Tailwind's families (and `white` / `black`). `false` uses only `palette`. Default `true`. */
  extendTailwind?: boolean;
}

/** Matchers for palette primitives, built once per option set. */
export class Palette {
  private readonly classPattern: RegExp;
  private readonly referencePattern: RegExp;
  private readonly themePattern: RegExp;
  private readonly namePattern: RegExp;
  private readonly families: Set<string>;
  private readonly singles: Set<string>;
  readonly empty: boolean;

  constructor(options: PaletteOptions = {}) {
    const extend = options.extendTailwind ?? true;
    const families = [...(extend ? TAILWIND_COLOR_FAMILIES : []), ...(options.palette ?? [])];
    const singles = extend ? TAILWIND_SINGLE_COLORS : [];
    this.families = new Set(families.map((name) => name.toLowerCase()));
    this.singles = new Set(singles);
    this.empty = families.length === 0 && singles.length === 0;
    // Longest first, so `blue-gray` wins over `blue` when both are configured.
    const familyAlt = [...families].sort((a, b) => b.length - a.length).map(escape).join("|") || "(?!)";
    const singleAlt = singles.map(escape).join("|") || "(?!)";
    const color = `(?:(?:${familyAlt})-\\d+|(?:${singleAlt}))`;
    this.classPattern = new RegExp(`^(?:${COLOR_UTILITY})-(${color})(?:\\/.+)?$`);
    // `--color-blue-500`, `--blue-500`, `--colors-blue-500` (Tailwind v4 theme variables, Radix `--gray-9`, …).
    this.referencePattern = new RegExp(`--(?:colors?-)?(${color})(?![\\w-])`, "g");
    // Tailwind v3 `theme(colors.blue.500)` / `theme('colors.blue.500')`.
    this.themePattern = new RegExp(`theme\\(\\s*['"]?colors\\.((?:${familyAlt})\\.\\d+|(?:${singleAlt}))(?![\\w.-])`, "g");
    // JS names: `blue500`, `blue_500`, `blue-500`.
    this.namePattern = new RegExp(`^(${familyAlt})[-_]?(\\d+)$`, "i");
  }

  /** `bg-blue-500/50` (utility without variants) to `blue-500`. */
  ofUtility(utility: string): string | null {
    if (this.empty) return null;
    return this.classPattern.exec(utility)?.[1] ?? null;
  }

  /** Palette references inside a CSS value or arbitrary class value: `var(--color-blue-500)`, `theme(colors.blue.500)`. */
  referencesIn(value: string): string[] {
    if (this.empty || (!value.includes("--") && !value.includes("theme("))) return [];
    const out: string[] = [];
    for (const match of value.matchAll(this.referencePattern)) out.push(match[1] as string);
    for (const match of value.matchAll(this.themePattern)) out.push((match[1] as string).replace(".", "-"));
    return out;
  }

  /** A JS member path (`colors.blue500`, `colors.blue[500]`, `palette.white`) to its palette color. */
  ofPath(path: string[]): string | null {
    if (this.empty || path.length < 2) return null;
    const last = path[path.length - 1] as string;
    const previous = path[path.length - 2] as string;
    if (/^\d+$/.test(last) && this.families.has(previous.toLowerCase())) return `${previous.toLowerCase()}-${last}`;
    const named = this.namePattern.exec(last);
    if (named) return `${(named[1] as string).toLowerCase()}-${named[2]}`;
    if (this.singles.has(last.toLowerCase())) return last.toLowerCase();
    return null;
  }
}
