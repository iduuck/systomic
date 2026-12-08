/** Shared by the Oxlint and Stylelint `no-native-scrollbar` rules. */

/** Tailwind classes that make an element scroll: `overflow-auto`, `overflow-y-scroll` … */
export const SCROLL_CLASS = /^overflow(-[xy])?-(auto|scroll)$/;

/** Overflow properties, camelCase. */
export const OVERFLOW_STYLE = /^overflow(X|Y|Block|Inline)?$/;
export const SCROLL_VALUE = /\b(auto|scroll)\b/;

/** Scrollbar classes that keep the default width: colors (`scrollbar-thumb-*`, `scrollbar-track-*`, `scrollbar-color`) and `scrollbar-gutter`. */
const KEEPS_WIDTH = /^(scrollbar-(thumb|track|corner|color|gutter)|\[scrollbar-(color|gutter):)/;

/**
 * A class that styles the scrollbar: any utility naming it, such as Tailwind's `scrollbar-thin` /
 * `scrollbar-none` / `scrollbar-auto`, `[scrollbar-width:thin]`, the tailwind-scrollbar plugin's `scrollbar` and
 * `scrollbar-w-2`, `scrollbar-hide`, or a project's own `scrollbar-hidden` or `no-scrollbar`. Colors and the
 * gutter don't count: the scrollbar keeps its default width.
 */
export function isScrollbarClass(utility: string): boolean {
  return utility.includes("scrollbar") && !KEEPS_WIDTH.test(utility);
}

/** `::-webkit-scrollbar` in a selector or a Tailwind variant (`[&::-webkit-scrollbar]:w-1.5`). */
export const WEBKIT_SCROLLBAR = /::-webkit-scrollbar/;

/** Components that draw their own scrollbar: Base UI / Radix `ScrollArea`, shadcn `ScrollArea`, SimpleBar, OverlayScrollbars, react-custom-scrollbars. */
export const SCROLL_AREA = /ScrollArea|SimpleBar|OverlayScrollbars|^Scrollbars$/;

/** Same, as kebab-case class names in CSS (`.scroll-area-viewport`, `.simplebar-content`). */
export const SCROLL_AREA_SELECTOR = /(^|[^\w-])(scroll-area|simplebar|os-viewport|os-content)/i;
