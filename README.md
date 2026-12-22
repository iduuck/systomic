<h1>
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="assets/header-still.webp">
    <img src="assets/header.webp" alt="systomic" width="100%">
  </picture>
</h1>

[![npm version](https://img.shields.io/npm/v/systomic)](https://www.npmjs.com/package/systomic)
[![npm downloads](https://img.shields.io/npm/dm/systomic)](https://www.npmjs.com/package/systomic)
[![CI](https://img.shields.io/github/actions/workflow/status/iduuck/systomic/ci.yml?branch=main&label=CI)](https://github.com/iduuck/systomic/actions/workflows/ci.yml)
[![Docs](https://img.shields.io/badge/docs-systomic.dev-blue)](https://systomic.dev)
[![License: MIT](https://img.shields.io/github/license/iduuck/systomic)](https://github.com/iduuck/systomic/blob/main/LICENSE)

Oxlint rules (JS plugin) that turn your design system into fixed rules.

The plugin is called `systomic`, so every rule is `systomic/<rule>`, and settings live under `settings.systomic`.

## Usage

```sh
npm install --save-dev systomic oxlint
# optional, for .css / .scss files:
npm install --save-dev stylelint
```

```jsonc
// .oxlintrc.json
{
  "extends": ["./node_modules/systomic/configs/recommended.json", "./node_modules/systomic/configs/suggestions.json"],
  "settings": {
    // Import alias prefix and the folder it maps to, relative to the nearest package.json. This is the default.
    "systomic": { "alias": { "@/": "src/" } }
  }
}
```

```js
// stylelint.config.mjs: the same rules for .css / .scss files
export default { extends: ["systomic/configs/stylelint.mjs"] };
```

Two presets:

- **Rules** (`configs/recommended.json`): violations of the design-system contract. Severity `error` or `warn`.
- **Suggestions** (`configs/suggestions.json`): good practice that is not strictly part of the design system. Always `warn`, never failing CI.

## Rules

| Rule | Default | Stylelint | What it catches |
| --- | --- | :---: | --- |
| [`component-icons`](docs/rules/component-icons.md) | error | | Icons inside components that don't match the allowed name, props or import specifier, based on `@systomic-icons` or the `components` option. |
| [`component-overrides`](docs/rules/component-overrides.md) | error | | Props, classes and styles a component doesn't allow, based on its `@systomic-allow` and `@systomic-disallow` annotations. |
| [`focus-visible`](docs/rules/focus-visible.md) | error | ✓ | `focus:` / `:focus` instead of `focus-visible`. Autofix. |
| [`no-conditional-overlay`](docs/rules/no-conditional-overlay.md) | error | | Dialogs, sheets, popovers and menus rendered conditionally instead of opened through `open`. |
| [`origin-aware-scale`](docs/rules/origin-aware-scale.md) | error | ✓ | Dropdowns, popovers, menus and tooltips that scale in from their center instead of their trigger. |
| [`prefer-component`](docs/rules/prefer-component.md) | error | | Raw HTML elements (`<button>`, `<input>`, …) where the design system has a component that replaces them, based on `@systomic-replaces` or the `replace` option. |
| [`required-parent`](docs/rules/required-parent.md) | error | | Child components (Checkbox, FieldTitle, …) rendered outside a required parent, based on `@systomic-inside` or the `parents` option. |
| [`required-parts`](docs/rules/required-parts.md) | error | | Accordion, Dialog, Tabs, … without a required part, based on `@systomic-parts` or the `parts` option. |
| [`animated-icon-swap`](docs/rules/animated-icon-swap.md) | warn | | `{on ? <IconA /> : <IconB />}` without animation. |
| [`animation-duration`](docs/rules/animation-duration.md) | warn | ✓ | Animations longer than their element allows: 160ms press, 200ms tooltip, 250ms dropdown, 300ms default, 400ms toast, 500ms modal. |
| [`component-limit`](docs/rules/component-limit.md) | warn | | Components rendered more often in one view than allowed (two primary buttons, two page headers), based on `@systomic-max` or the `limits` option. Exclusive branches (`?:`, `if`/`else`, `switch`) don't add up. |
| [`concentric-radius`](docs/rules/concentric-radius.md) | warn | ✓ | Nested rounded corners that aren't concentric: the inner radius should be the outer radius minus padding and border. |
| [`dropdown-scroll-padding`](docs/rules/dropdown-scroll-padding.md) | warn | ✓ | Scrolling selects, comboboxes and menus with padding but no `scroll-padding-block`. Autofix. |
| [`enforce-skeleton`](docs/rules/enforce-skeleton.md) | warn | | Loading content that renders nothing (`{data && …}`, `if (isPending) return null`, `<Suspense fallback={null}>`) instead of a skeleton: layout shift. |
| [`hit-slop`](docs/rules/hit-slop.md) | warn | ✓ | Small buttons, links and controls (under 24px) without a pseudo-element that extends their hit area. |
| [`input-font-size`](docs/rules/input-font-size.md) | warn | ✓ | Text fields below 16px on phones (iOS Safari zooms in on focus). |
| [`interactive-cursor`](docs/rules/interactive-cursor.md) | warn | opt-in | Clickable elements without `cursor-pointer`, or with it, depending on the team's `cursor` choice. Autofix. |
| [`interactive-select-none`](docs/rules/interactive-select-none.md) | warn | opt-in | Clickable elements without `select-none` (or `user-select: none`), so a double click selects their label. Autofix. |
| [`letter-spacing`](docs/rules/letter-spacing.md) | warn | ✓ | Letter spacing outside the allowed range (default `-2%` to `0%`), across all CSS units and Tailwind `tracking-*` classes. |
| [`no-conditional-exit-content`](docs/rules/no-conditional-exit-content.md) | warn | | Content in a dialog, popover or collapsible hidden by a value that is cleared as it closes (`{selected && …}` with `open={!!selected}`), so it disappears before the exit animation ends. |
| [`no-hardcoded-values`](docs/rules/no-hardcoded-values.md) | warn | | Hardcoded lengths and colors (`p-[12px]`, `bg-[#fff]`, `padding: 12`). Autofix to the scale. |
| [`no-native-scrollbar`](docs/rules/no-native-scrollbar.md) | warn | ✓ | Scrolling elements with the default scrollbar, which is wide and gray on Windows and Linux. Autofix to `scrollbar-thin`. |
| [`prefer-temporal`](docs/rules/prefer-temporal.md) | warn | | `Date` instead of Temporal (`new Date()`, `Date.parse`, `: Date`, …), with the trap each pattern hides. |
| [`prefer-temporal-over-libraries`](docs/rules/prefer-temporal-over-libraries.md) | warn | | Imports of date libraries (moment, dayjs, date-fns, luxon, …). |
| [`prefer-semantic-colors`](docs/rules/prefer-semantic-colors.md) | warn | ✓ | Palette colors (`bg-blue-500`, `var(--color-gray-200)`, `colors.blue500`) instead of semantic tokens (`bg-primary`). |
| [`tabular-nums`](docs/rules/tabular-nums.md) | warn | | Elements that only show a number, without tabular figures. |

### Suggestions

| Rule | Default | Stylelint | What it suggests |
| --- | --- | :---: | --- |
| [`animated-text-swap`](docs/rules/animated-text-swap.md) | warn | | Labels that swap text without animation (`{copied ? "Copied" : "Copy"}`, `el.textContent = …`). Suggests [Torph](https://torph.lochie.me). |
| [`max-blur`](docs/rules/max-blur.md) | warn | ✓ | Blur and backdrop blur over 20px, which get expensive to paint. |
| [`prefer-dvh`](docs/rules/prefer-dvh.md) | warn | ✓ | `dvh` instead of `h-screen` / `100vh`. |
| [`prefer-transition`](docs/rules/prefer-transition.md) | warn | ✓ | Keyframe animations on state changes people can interrupt (drawers, sheets, accordions), which jump when interrupted. Transitions start from where the element is. |

## Styling

Rules check Tailwind classes, inline styles, StyleX and stylesheets (CSS modules, imported CSS, `@apply`), and follow class strings through variables, `cva` / `tv` and imports. Details: [docs/styling.md](docs/styling.md).

Each rule has its own page in [docs/rules](docs/rules) with examples, what is and isn't reported, and options.

## Inspiration

Most of these rules grew out of the design engineering notes [@n___vc](https://x.com/n___vc) posts on X. Rules that build on someone else's work credit it on their own page.

## Development

```sh
pnpm install
pnpm test         # rule tests + the examples check below
pnpm examples     # run Oxlint and Stylelint on examples/ and compare with the expected diagnostics
pnpm typecheck
pnpm build        # compile the npm package into dist/
pnpm smoke:package # install dist/ into a temp project and lint through the published presets
pnpm example      # lint examples/ with both Oxlint presets
pnpm example:css  # lint examples/ CSS with the Stylelint preset
```

Every rule has a folder in [`examples/src/rules`](examples/src/rules) with `invalid.*` and `valid.*` files (plus `.css` for rules with a Stylelint counterpart). Each expected diagnostic is marked on the line above:

```tsx
{/* expect-next-line: systomic/component-overrides */}
<Button className="bg-red-500">Save</Button>
```

`pnpm examples` fails when a diagnostic is missing, when one shows up without a comment (so `valid.*` files must stay clean), or when a rule has no examples.

CI ([`.github/workflows/ci.yml`](.github/workflows/ci.yml)) runs typecheck, lint, tests, the examples check and the package smoke test on every push to `main` and on pull requests.

## Documentation site

The Astro site builds static HTML and Markdown files. A Cloudflare Worker in `site/worker.ts` negotiates document responses and Markdown 404s; `wrangler.jsonc` routes requests through it before the asset binding. The existing Workers Builds deployment uses this configuration.

```sh
pnpm --dir site install --frozen-lockfile
pnpm test:site           # build, then test all documents in the local Cloudflare runtime
pnpm exec wrangler dev  # preview the built site including negotiation
```

`pnpm --dir site dev` runs Astro alone and does not exercise the Worker. After deployment, check the final response headers and bodies:

```sh
curl -sS -L -i -H 'Accept: text/markdown' https://systomic.dev/
curl -sS -L -i -H 'Accept: text/html' https://systomic.dev/
curl -sS -L -i -H 'Accept: text/markdown' https://systomic.dev/__agent-404-check
curl -sS -L -i https://systomic.dev/llms.txt
curl -sS -L -i https://systomic.dev/sitemap.xml
```

Markdown document responses include `Content-Type: text/markdown` and `Vary: Accept`; the nonexistent path must keep HTTP 404. The sitemap uses source modification dates from Git history, including local edits during development. Trust pages describe verified project facts; public contact email and postal address are intentionally omitted.

## Releasing

Releases go through [Changesets](https://github.com/changesets/changesets) and the [Release workflow](.github/workflows/release.yml):

1. A PR that changes what users get from the package adds a changeset: `pnpm changeset`, pick `patch` / `minor` / `major`, write one changelog line. Docs-site, CI and test-only PRs don't need one.
2. When it merges, the workflow opens (or updates) a **"chore: release"** PR that bumps `version` in `package.json` and writes `CHANGELOG.md` from all pending changesets.
3. Merging that PR releases: the workflow runs `pnpm release`, which builds `dist/`, runs the package smoke test and publishes to npm through trusted publishing (OIDC, with provenance, no npm token in the repo). Then it pushes the `v<version>` tag and creates the GitHub release with the changelog entry.

The package is published from `dist/`, not from the repo root: the repo runs the TypeScript sources directly, but Node won't strip types under `node_modules`, so `pnpm build` compiles them into `dist/lib` and points the presets there. The root `package.json` stays private.
