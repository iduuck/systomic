/**
 * Animation duration limits per kind of element.
 *
 * | Element                  | Max     |
 * | ------------------------ | ------- |
 * | Button press feedback    | 160ms   |
 * | Tooltips, hover cards    | 200ms   |
 * | Dropdowns, selects, menus, popovers | 250ms |
 * | Everything else          | 300ms   |
 * | Toasts                   | 400ms   |
 * | Modals, drawers, sheets  | 500ms   |
 */
export type DurationCategory = "press" | "tooltip" | "dropdown" | "default" | "toast" | "modal";

export const DEFAULT_LIMITS: Record<DurationCategory, number> = {
  press: 160,
  tooltip: 200,
  dropdown: 250,
  default: 300,
  toast: 400,
  modal: 500,
};

export const CATEGORY_LABELS: Record<DurationCategory, string> = {
  press: "Press feedback",
  tooltip: "Tooltips",
  dropdown: "Dropdowns, selects and menus",
  default: "UI animations",
  toast: "Toasts",
  modal: "Modals, drawers and sheets",
};

/** Words that name a dropdown list; `popover` names a dropdown that may hold anything. */
const LIST_WORDS = ["dropdown", "menu", "menubar", "select", "combobox", "listbox", "autocomplete", "command"];
const LIST_PART = /(^|-)(item|trigger|label|group|separator|icon)(-|$)/;
const LIST_NAME = new RegExp(`(^|-)(${LIST_WORDS.join("|")})(-|$)`);

/** Checked in this order against kebab-cased names (`DropdownMenuContent` to `dropdown-menu-content`). */
const NAME_PATTERNS: [DurationCategory, RegExp][] = [
  ["toast", /(^|-)(toast|toaster|snackbar|sonner)(-|$)/],
  ["tooltip", /(^|-)(tooltip|hover-card|hovercard|preview-card)(-|$)/],
  ["modal", /(^|-)(dialog|modal|drawer|sheet|lightbox)(-|$)/],
  ["dropdown", new RegExp(`(^|-)(${[...LIST_WORDS, "popover"].join("|")})(-|$)`)],
];

/** `DropdownMenu.Content` to `dropdown-menu-content`; `.toast > .title` to `toast-title`. */
export function kebabName(name: string): string {
  return name
    .replace(/([a-z0-9])([A-Z])/g, "$1-$2")
    .replace(/[^a-zA-Z0-9]+/g, "-")
    .replace(/^-|-$/g, "")
    .toLowerCase();
}

const ROLE_CATEGORIES: Record<string, DurationCategory> = {
  dialog: "modal",
  alertdialog: "modal",
  tooltip: "tooltip",
  menu: "dropdown",
  listbox: "dropdown",
};

export function categoryOfName(name: string): DurationCategory | null {
  const kebab = kebabName(name);
  for (const [category, pattern] of NAME_PATTERNS) if (pattern.test(kebab)) return category;
  return null;
}

/**
 * Whether a dropdown name only says "popover" (`PopoverContent`, `.popover .list`), not a list (`PopoverMenu`). A popover
 * can hold anything, text or a form, so rules about lists need items inside it before it counts.
 */
export function isPopoverOnly(name: string): boolean {
  const kebab = kebabName(name);
  // `MenuItemPopover`: the list word names an item it belongs to, not a list.
  if (!/(^|-)popover(-|$)/.test(kebab)) return false;
  if (!LIST_NAME.test(kebab)) return true;
  // `menu-item-popover` belongs to an item; `popover-menu-item` is an item in a popover.
  const part = kebab.search(LIST_PART);
  return part !== -1 && kebab.lastIndexOf("popover") > part;
}

/** Parts of a list that may hold a popover of their own (`MenuItemHelp`, `.menu-item`), not the list itself. */
export function isListPart(name: string): boolean {
  // `FormItem`, `InputGroup`, `<label>` aren't parts of a list; `MenuItem`, `.select-trigger` are.
  const kebab = kebabName(name);
  return LIST_PART.test(kebab) && LIST_NAME.test(kebab);
}

/** One name around a scrolling element, innermost first: its kind, and whether it names a part of a list (`.menu-item`). */
export interface DropdownLink {
  kind: "list" | "popover" | "other" | null;
  part: boolean;
}

/**
 * Whether a scrolling element is a dropdown list, from the names around it, innermost first. The nearest kind decides,
 * but a popover can hold anything: inside a list (`function ComboboxContent()`, `.menu { .popover {…} }`) it is that
 * list; a list part between them (`<Menu.Item>`, `.menu-item`), or one in its own name (`MenuItemPopover`), ends the
 * search, since the popover then belongs to that item. `"popover"`: a popover outside any list, which needs items to count.
 */
export function resolveDropdownKind(links: Iterable<DropdownLink>): "list" | "popover" | null {
  let popover = false;
  for (const { kind, part } of links) {
    if (kind === "popover") {
      if (part) return "popover";
      popover = true;
      continue;
    }
    if (popover && part) return "popover";
    if (kind === "list") return "list";
    if (kind === "other") return popover ? "popover" : null;
  }
  return popover ? "popover" : null;
}

export function categoryOfRole(role: string): DurationCategory | null {
  return ROLE_CATEGORIES[role] ?? null;
}

/** `150ms` / `.2s` to ms. */
export function timeToMs(value: string): number | null {
  const match = /^\s*(\d*\.?\d+)(ms|s)\s*$/i.exec(value);
  if (!match) return null;
  const number = Number(match[1]);
  return (match[2] as string).toLowerCase() === "s" ? number * 1000 : number;
}

const TIME = /(?<![\w.-])(\d*\.?\d+)(ms|s)(?![\w-])/gi;

/**
 * The animations in effect next to an animation duration, from the `animation-name` and
 * `animation-iteration-count` that win the cascade (see `animationCascade`).
 */
export interface AnimationCascade {
  /** Number of animations from `animation-name` (or the shorthand); `undefined` when unknown. */
  names?: number;
  /** Per animation, repeating like CSS lists: whether its iteration count is `infinite`. Empty: none loop. */
  loops: boolean[];
}

/**
 * One declaration of a style object or CSS rule, in source order. `value: null` is unknown (a spread, a dynamic value);
 * a list holds the branches of a StyleX conditional value (`{ default: "infinite", ":hover": 1 }`).
 */
export interface AnimationDeclaration {
  property: string;
  value: string | string[] | null;
  important?: boolean;
}

const gcd = (a: number, b: number): number => (b === 0 ? a : gcd(b, a % b));

/** Per animation, loops only where every branch loops; the merged list repeats every lcm(lengths) items. */
function mergeBranches(branches: boolean[][]): boolean[] {
  if (branches.some((branch) => branch.length === 0)) return [];
  const length = branches.reduce((lcm, branch) => (lcm * branch.length) / gcd(lcm, branch.length), 1);
  // A cut-short list would repeat out of step, so a huge one is unknown instead.
  if (length > 1000) return [];
  return Array.from({ length }, (_, index) => branches.every((branch) => branch[index % branch.length]));
}

/** `infinite` as the whole count, not inside `var(--infinite-count)`. */
const isInfinite = (count: string) => count.trim().toLowerCase() === "infinite";

/** Whether a list item has a top-level `var()` word, which can expand to several items (`var(--counts, 1, 1)`). */
const hasVarWord = (item: string) => splitTopLevel(item, /\s/).some((word) => /^\s*var\(/i.test(word.text));

/**
 * Per item of an `animation-iteration-count` list: whether it is `infinite`. Empty (no loops known) when a `var()`
 * can change the list's length, since the items after it would no longer line up with their animations.
 */
function countLoops(value: string): boolean[] {
  const items = splitTopLevel(value);
  return items.some((item) => hasVarWord(item.text)) ? [] : items.map((item) => isInfinite(item.text));
}

/**
 * Per item of an `animation` shorthand: whether one of its words (outside functions) is `infinite`. A `var()` here
 * (`var(--spin) 1s infinite`) can't cancel a literal `infinite`, so the item still loops.
 */
function shorthandLoops(value: string): boolean[] {
  return splitTopLevel(value).map((item) => splitTopLevel(item.text, /\s/).some((word) => isInfinite(word.text)));
}

/** Number of items in an `animation-name` list or shorthand; `undefined` when a `var()` can hide more. */
function nameCount(value: string): number | undefined {
  return /\bvar\(/i.test(value) ? undefined : splitTopLevel(value).length;
}

/**
 * Follows the cascade of a style object or CSS rule for `animation-name` and `animation-iteration-count`:
 * the last declaration wins (the `animation` shorthand sets both), and `!important` wins over order.
 */
export function animationCascade(declarations: AnimationDeclaration[]): AnimationCascade {
  const out: AnimationCascade = { names: undefined, loops: [] };
  let namesImportant = false;
  let loopsImportant = false;
  for (const { property, value, important = false } of declarations) {
    const kind = kebabName(property);
    const setsNames = kind === "animation" || kind === "animation-name";
    const setsLoops = kind === "animation" || kind === "animation-iteration-count";
    const branches = value === null ? null : typeof value === "string" ? [value] : value;
    if (setsNames && (important || !namesImportant)) {
      const counts = new Set(branches?.map(nameCount));
      out.names = counts.size === 1 ? [...counts][0] : undefined;
      namesImportant ||= important;
    }
    if (setsLoops && (important || !loopsImportant)) {
      out.loops = branches === null || branches.length === 0 ? [] : mergeBranches(branches.map(kind === "animation" ? shorthandLoops : countLoops));
      loopsImportant ||= important;
    }
  }
  return out;
}

/**
 * Durations in a CSS value, with their offset in it. For `transition` / `animation` shorthands only the first time
 * of each comma-separated item counts (the second is the delay). Looping animations are skipped: the animation
 * count comes from `animation-name` (else the duration list), and durations and counts repeat to it, as in CSS.
 * Without a cascade, the shorthand's own `infinite` counts.
 */
export function durationsOf(property: string, value: string, cascade?: AnimationCascade): { ms: number; raw: string; offset: number }[] {
  const shorthand = /^(transition|animation)$/i.test(property);
  const items = splitTopLevel(value);
  const { names, loops } = cascade ?? { names: undefined, loops: shorthand ? shorthandLoops(value) : [] };
  const used = new Set<number>();
  for (let animation = 0; animation < (names ?? items.length); animation++) {
    if (!(loops.length > 0 && loops[animation % loops.length])) used.add(animation % items.length);
  }
  const out: { ms: number; raw: string; offset: number }[] = [];
  for (const [index, item] of items.entries()) {
    if (!used.has(index)) continue;
    const times = [...item.text.matchAll(TIME)];
    for (const time of shorthand ? times.slice(0, 1) : times) {
      const ms = timeToMs(time[0]);
      if (ms !== null) out.push({ ms, raw: time[0], offset: item.offset + (time.index ?? 0) });
    }
  }
  return out;
}

/** Splits at commas (or another separator) outside parentheses, so `var(--speed, 1)` stays in one item. */
function splitTopLevel(value: string, separator: RegExp = /,/): { text: string; offset: number }[] {
  const items: { text: string; offset: number }[] = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < value.length; i++) {
    const char = value[i] as string;
    if (char === "(") depth++;
    else if (char === ")") depth = Math.max(0, depth - 1);
    else if (depth === 0 && separator.test(char)) {
      items.push({ text: value.slice(start, i), offset: start });
      start = i + 1;
    }
  }
  items.push({ text: value.slice(start), offset: start });
  return items;
}

export const DURATION_PROPERTIES = /^(transition|transition-duration|animation|animation-duration|transitionDuration|animationDuration)$/;

/** `animation` / `animation-duration` (any casing): durations that `animation-iteration-count: infinite` turns into loops. */
export const ANIMATION_PROPERTY = /^(animation|animation-duration|animationDuration)$/;

/** Tailwind `duration-*` in ms: `duration-500`, `duration-[0.5s]`. `null` for tokens (`duration-(--x)`) and non-durations. */
export function tailwindDuration(utility: string): number | null {
  const match = /^duration-(\d+|\[[^\]]+\])$/.exec(utility);
  if (!match) return null;
  const value = match[1] as string;
  if (value.startsWith("[")) return timeToMs(value.slice(1, -1));
  return Number(value);
}

/** Looping utilities: their duration is a cycle, not a UI transition (spinners, pulses). */
export const LOOPING_CLASS = /^animate-(spin|ping|pulse|bounce)$/;

export function formatMs(ms: number): string {
  return `${Number.isInteger(ms) ? ms : Number(ms.toFixed(1))}ms`;
}
