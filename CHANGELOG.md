# systomic

## 0.7.0

### Minor Changes

- [#58](https://github.com/iduuck/systomic/pull/58) [`ec7d49b`](https://github.com/iduuck/systomic/commit/ec7d49b3946a0196168d6a40660d26fd2e3db77b) Thanks [@iduuck](https://github.com/iduuck)! - `prefer-semantic-colors` gets an `ignoreElements` option, the same as `no-hardcoded-values`. It skips matching JSX elements and everything inside them, for example `["svg", "*.svg"]` for inline SVG illustrations and logos.

- [#55](https://github.com/iduuck/systomic/pull/55) [`f67c254`](https://github.com/iduuck/systomic/commit/f67c254f933d53e44d41dda5afa79d900d88bfb9) Thanks [@iduuck](https://github.com/iduuck)! - New rule `prefer-semantic-colors` (`warn` in `recommended` and the Stylelint preset): reports palette colors where a semantic color token belongs, in Tailwind classes (`bg-blue-500`, `text-white`, `hover:border-gray-200/50`), palette variables (`var(--color-blue-500)`, `bg-(--gray-9)`, `theme(colors.blue.500)`), StyleX / inline styles (`colors.blue500`) and color attributes. Add your own palette families with `palette`. Raw colors stay with `no-hardcoded-values` by default; `hardcoded: true` reports them here as well (pair it with `no-hardcoded-values`' `colors: false`). In stylesheets, raw colors are reported by default.
  
  `no-hardcoded-values` now also reports named colors inside shorthands (`border: "1px solid red"`) and no longer reports words that aren't colors (`background: "repeat"`) or quoted text (`content: "'#fff'"`).

## 0.6.0

### Minor Changes

- [#50](https://github.com/iduuck/systomic/pull/50) [`7d70bd2`](https://github.com/iduuck/systomic/commit/7d70bd2b1081f1103215ddfc92b2cc99cf332e3d) Thanks [@iduuck](https://github.com/iduuck)! - `systomic/no-hardcoded-values`: add `ignoreElements` option to skip JSX elements and their descendants (such as `["svg"]`), and allow matching JSX color attributes by attribute name in `allow` (such as `'fill="*"'`).

- [#49](https://github.com/iduuck/systomic/pull/49) [`0b7ee14`](https://github.com/iduuck/systomic/commit/0b7ee1459fdae2f32bcd849db87a14b5c68b00df) Thanks [@iduuck](https://github.com/iduuck)! - New rule `prefer-component` (`error` in `recommended`): report raw HTML elements (`<button>`, `<input>`, `<a>`, …) where the design system has a component that replaces them. Declare it on the component with `@systomic-replaces <element>` (with `except:hidden,file` or `except:<prop>=<value>` for elements that stay allowed), or with the `replace` option for components you don't own. Annotations are found by scanning the package once per run (`sources` to change where). Files that declare the component, `ignore` globs, prop-value elements (`render={<button />}`), `asChild` children and dynamic tags aren't reported. Silent until something is declared.

### Patch Changes

- [#53](https://github.com/iduuck/systomic/pull/53) [`62f8d52`](https://github.com/iduuck/systomic/commit/62f8d52fc63e68595f13acdf501d8fea09176887) Thanks [@iduuck](https://github.com/iduuck)! - Resolve `tailwind-variants` slot calls in element rules. `className={styles.count()}` and destructured slots (`const { count } = styles(); className={count()}`) now resolve to the slot's classes from `slots`, `base`, variants, compound variants, compound slots and `extend`, so `tabular-nums` (on the element and through ancestors), `interactive-cursor`, `interactive-select-none` and other element rules no longer report classes a slot already sets. Slots that can't be resolved statically are no longer reported as missing a class.

## 0.5.0

### Minor Changes

- [#47](https://github.com/iduuck/systomic/pull/47) [`89160a9`](https://github.com/iduuck/systomic/commit/89160a9f01b317ea4aad5a4555793f1b78351421) Thanks [@iduuck](https://github.com/iduuck)! - `component-icons`: resolve `strokeWidth` requirements across icon usage (JSX props, Tailwind `stroke-*` / `[stroke-width:*]` utilities, inline `style` / StyleX, CSS modules), host SVG selectors (`[&_svg]:stroke-*` on call sites and inside component declarations including `cva`/`tv` per-size variants and CSS modules), and global stylesheets (`svg { stroke-width }`) or the new `defaultProps` option. Applies to children, JSX prop slots (`iconStart={<Icon />}`), and component-reference props (`iconStart={Icon}`).

- [#46](https://github.com/iduuck/systomic/pull/46) [`b1203b8`](https://github.com/iduuck/systomic/commit/b1203b8c85325be89e71660bb21ca7c8bdfbcb39) Thanks [@iduuck](https://github.com/iduuck)! - New rule `component-icons` (`error` in `recommended`): restrict which icons may be rendered inside specific components — by icon name, props (such as `size` or `strokeWidth`), or import specifier. Declare policies via `@systomic-icons` annotations on the component (across files, barrel exports and packages, with `from:`, `when:` conditional host-prop matchers, `none` and `*`) or via the `components` option in config. Checks icons in children, JSX prop slots, and component-reference props.

- [#40](https://github.com/iduuck/systomic/pull/40) [`8747379`](https://github.com/iduuck/systomic/commit/8747379a90a99495bd23f2502411103903800ef5) Thanks [@iduuck](https://github.com/iduuck)! - New rule `no-native-scrollbar` (`warn` in `recommended`, also in the Stylelint preset): elements that scroll (`overflow-y-auto`, `overflow: auto` in styles or stylesheets) without `scrollbar-width` show the wide default scrollbar on Windows and Linux. The autofix appends `scrollbar-thin`. Scroll area components (Base UI and Radix `ScrollArea`, SimpleBar, OverlayScrollbars) and elements inside them are skipped.

## 0.4.0

### Minor Changes

- [#30](https://github.com/iduuck/systomic/pull/30) [`a2f1dc7`](https://github.com/iduuck/systomic/commit/a2f1dc773c47a1caa6e9ee7f1c23265086634f23) Thanks [@iduuck](https://github.com/iduuck)! - New rule `letter-spacing` (`warn` in `recommended`, with a Stylelint counterpart): keeps `letter-spacing` inside a configured range (`-2%` to `0%` by default) across `em`, `%`, `rem`, `px`, `pt`, `pc`, `in`, `cm`, `mm`, `q`, `ch`, `ex`, `cap`, `ic`, `lh`, viewport units and Tailwind `tracking-*` classes. Resolves `px` and `rem` against the element or rule's `font-size` when present, or `baseFontSize` (`16`px). Configurable with `min`, `max`, `baseFontSize`, `trackings` and `fontSizes`.

- [#26](https://github.com/iduuck/systomic/pull/26) [`6fac3c2`](https://github.com/iduuck/systomic/commit/6fac3c2e42ccfedaec0a405d2aa3644864f6c0cd) Thanks [@iduuck](https://github.com/iduuck)! - New rule `no-conditional-exit-content` (`warn` in `recommended`): content inside a dialog, popover or collapsible that is rendered by a condition turning false as it closes (`{selected && …}` with `open={selected !== null}`, or a close handler that calls `setSelected(null)`) disappears before the exit animation ends. Clear the value once it has closed (`onOpenChangeComplete`, `onAnimationEnd`). Overlays are recognized as in `no-conditional-overlay`. The new `settings.systomic.overlays` and `settings.systomic.ignoreOverlays` add or leave out overlays for both rules; the rules' `overlays` option still works and adds to the setting.

### Patch Changes

- [#29](https://github.com/iduuck/systomic/pull/29) [`044217b`](https://github.com/iduuck/systomic/commit/044217b6852c935a1a5c3f412617aefb13dfa5ea) Thanks [@iduuck](https://github.com/iduuck)! - `dropdown-scroll-padding`: a popover only counts as a dropdown when it lists items (`role="option"` / `"menuitem"`, focusable elements such as `<button>` or `<a href>`, item components such as `Select.Item`, also through components in the same file), or carries `role="listbox"` / `"menu"`, so popovers with only text are no longer reported. In CSS a selector that only names a popover no longer counts. Padding on the content of the scrolling element is now found too: a single wrapping child (`<div className="p-1">`), classes for children (`*:p-1`, `**:data-[slot=scroll-area-content]:p-1`), and scroll areas (`ScrollArea`, `ScrollArea.Viewport`), where the fix goes to the viewport's class attribute (`viewportClassName`). On a scroll area only scroll padding on the viewport counts.

## 0.3.0

### Minor Changes

- [#19](https://github.com/iduuck/systomic/pull/19) [`dd5cdfe`](https://github.com/iduuck/systomic/commit/dd5cdfedf404d89612cd14c75f5d803b098f3664) Thanks [@iduuck](https://github.com/iduuck)! - New suggestion `prefer-transition` (Oxlint and Stylelint): keyframe animations that play on a state change people can interrupt (drawers, sheets, accordions, menus). Keyframes start from their first frame, so interrupting one makes the element jump; a transition starts from where the element is.

- [#25](https://github.com/iduuck/systomic/pull/25) [`b3cf896`](https://github.com/iduuck/systomic/commit/b3cf8962d66872d9d9ac950647ea57fdb1eb60a8) Thanks [@iduuck](https://github.com/iduuck)! - `required-parts`: a lowercase alternative also counts as a prop set on the component or anything below it (a lowercase part on its own stays an element). With `@systomic-parts PopoverTrigger|anchor PopoverContent` (or `[["MenuTrigger", "anchor"], "MenuContent"]` in the config), a menu or popover opened with `open` and placed by an `anchor` on its content or positioner no longer reports a missing trigger. `anchor={undefined}`, `{void 0}` and `{null}` don't count.

### Patch Changes

- [#21](https://github.com/iduuck/systomic/pull/21) [`168e2cb`](https://github.com/iduuck/systomic/commit/168e2cb8c6f7233b52cefcb64e88d2fe05bc0554) Thanks [@iduuck](https://github.com/iduuck)! - `prefer-transition`: check shared class strings where they're used (`open && enter`), only let loop modifiers apply alongside the animation (not from the other branch of a ternary), match StyleX iteration counts to the same condition, report `animate-[a_300ms,b_2s_infinite]` for its finite part, skip shorthands that name no keyframes (`animation: none 200ms`, `animation: 200ms ease`), and in Stylelint follow which declaration or `@apply` wins, including `!important`.

## 0.2.0

### Minor Changes

- [#12](https://github.com/iduuck/systomic/pull/12) [`128d801`](https://github.com/iduuck/systomic/commit/128d8018fa8cf26155e4f447493b58308e079814) Thanks [@iduuck](https://github.com/iduuck)! - `hit-slop`: count custom hit area utilities. A Tailwind v4 `@utility` (or a plain class) whose `::after` / `::before` has a negative inset now counts when its stylesheet is imported or listed in `settings.systomic.stylesheets`, and the new `hitAreaClasses` option (`{ "touch-hitbox": 8 }`, px per side) names such classes for Oxlint and Stylelint.
  
  Stylesheet lookups now read a Tailwind v4 `@utility name { … }` as `.name` in source order, so the other rules that read stylesheets (`tabular-nums`, `origin-aware-scale`, `component-overrides`, `input-font-size`) also see classes defined that way.

- [#17](https://github.com/iduuck/systomic/pull/17) [`471a5b7`](https://github.com/iduuck/systomic/commit/471a5b7ed38043af3fb4855b7a1c173a719f5445) Thanks [@iduuck](https://github.com/iduuck)! - `no-conditional-overlay` follows app components into their definition: a component that returns an overlay together with its trigger (or opened by its own state) counts as feature gating, and overlays are recognized by origin (overlay libraries and local wrappers around them) instead of by name, so a local `HoverCard` that isn't an overlay is no longer reported. A configured `overlayPattern` now replaces the built-in names for library imports too, so it can leave library overlays out; use `overlays` to add names. Local overlays built without a library count when they return `role="dialog"`/`aria-modal`, or a portal under an overlay name; annotate others with `@systomic-overlay`.

- [#9](https://github.com/iduuck/systomic/pull/9) [`8301764`](https://github.com/iduuck/systomic/commit/83017647e5d541e159f0b9725a0e03de86f5b481) Thanks [@iduuck](https://github.com/iduuck)! - `no-hardcoded-values`: names from `radii` and `fontSizes` now win over Tailwind's names for the same value (`rounded-[4px]` with `radii: { control: 4 }` is fixed to `rounded-control`, not `rounded-sm`). New `extendTailwind: false` option uses only the configured scales.

### Patch Changes

- [#10](https://github.com/iduuck/systomic/pull/10) [`1347b2a`](https://github.com/iduuck/systomic/commit/1347b2af655a08d4c8be2882b9dbe3602a3a4c7a) Thanks [@iduuck](https://github.com/iduuck)! - `animation-duration` no longer reports looping animations whose `infinite` is set with `animation-iteration-count` (`animationIterationCount`) next to `animation` or `animation-duration`, in inline styles, StyleX and CSS. The count follows the cascade (last declaration wins, `!important` first, static spreads included), durations and counts are matched to the animations of `animation-name`, StyleX conditional counts loop only when every branch is `infinite`, and `infinite` inside a custom property name (`var(--infinite-count, 1)`) no longer counts as a loop. The suggestion (and the stylelint warning position) now points at the reported item when a list holds the same time twice.

- [#14](https://github.com/iduuck/systomic/pull/14) [`36fb279`](https://github.com/iduuck/systomic/commit/36fb2798f7a514d4e47815252ccb11415d1c6553) Thanks [@iduuck](https://github.com/iduuck)! - `animation-duration`: triggers (`TooltipTrigger`, `Menu.Trigger`, `PopoverTrigger`, Headless UI's `MenuButton` …), the roots around them and their `render` props no longer get the overlay's limit; only the overlay's content does. Components imported directly from `react-aria-components`, where the trigger wraps the overlay, keep the overlay's limit. The Stylelint rule, which works from selectors, is unchanged: `.tooltip-trigger` there still gets the tooltip's limit.

- [#8](https://github.com/iduuck/systomic/pull/8) [`ca220d6`](https://github.com/iduuck/systomic/commit/ca220d617c8a74fb65efb4c4d11cd3fd8763b95b) Thanks [@iduuck](https://github.com/iduuck)! - `enforce-skeleton`: don't report error-state checks on a query object (`query.isError`, `query.failureReason`, `query.status === "error"` …) as rendering nothing while loading.

- [#15](https://github.com/iduuck/systomic/pull/15) [`330da4e`](https://github.com/iduuck/systomic/commit/330da4ecd176496c783694778cc47917d41fa1e9) Thanks [@iduuck](https://github.com/iduuck)! - `hit-slop` no longer reports decorative parts like `Radio.Indicator` or `Checkbox.Indicator`, or a `Switch.Thumb` inside its `Switch.Root`: the control is the hit target. It now does report what `asChild` or `render` puts in place of a control or trigger (`<Switch.Root asChild><Switch.Thumb className="size-4" /></Switch.Root>`, `render={(props) => <span {...props} className="size-4" />}`), whatever its name, since that element takes the control's props.

- [#18](https://github.com/iduuck/systomic/pull/18) [`2becca4`](https://github.com/iduuck/systomic/commit/2becca4578dcf7ee7a3241b2d687c439a0a86211) Thanks [@iduuck](https://github.com/iduuck)! - `hit-slop`: a hit area class repeated in a class list applies once, so the repeat no longer replaces a larger `::after` area. Stylelint now lets unlayered CSS beat a later `@utility` (or `@layer`), as the cascade does, so an unlayered `::after { inset: 0 }` still reports.
