// The setup prompt for coding agents, shown collapsed on the home page and on Installation
// ("or install with Claude, Codex and other agents."). The copy button copies the full prompt.
// Markup comes from here so Markdown (<!-- agent-prompt -->) and Astro pages render the same;
// styles live in global.css, the toggle and copy scripts in DocsLayout.

import { CLAUDE_LOGO } from "./brand-icons";

const SITE = (import.meta.env.SITE ?? "https://next.systomic.dev").replace(/\/$/, "");

export const AGENT_PROMPT = `Set up systomic in this project. systomic is a standalone Rust CLI that checks JS, TS, JSX, CSS, SCSS, Astro, Vue, and Svelte files against the design system in one pass. Docs for agents: ${SITE}/llms.txt (every page is also available as Markdown at its URL + ".md"). Read ${SITE}/installation.md and ${SITE}/configuration.md before you change anything.

The settings matter: with the wrong packages, class helpers, or stylesheets, rules silently miss components and classes. Don't guess them, and don't just copy the defaults.

1. Look at the project first, without changing anything:
   - package manager, monorepo layout, existing lint scripts, and whether an older v0.x systomic Oxlint/Stylelint setup already exists (if so, read ${SITE}/migration.md and plan to use \`systomic migrate\`)
   - tsconfig "paths" and import aliases, where the design-system components live (app folder, workspace package, or published package)
   - how styles are written: Tailwind, CSS modules, global stylesheets, StyleX, inline styles, Astro/Vue/Svelte \`<style>\` blocks; custom class helpers beyond cn/clsx/cva/tv
   - UI and overlay libraries (Radix, Base UI, ...), the icon library, the animation library, and date libraries (date-fns, dayjs, moment, Luxon)

2. Ask me about the settings before you write them. If you have a tool for asking questions with options (question cards, for example AskUserQuestion in Claude Code or request_user_input in Codex), use it; otherwise ask in chat, a few questions at a time. Put your recommendation first, based on what you found, and say why. Ask about:
   - presets in \`extends\`: \`["recommended"]\` only, or \`["recommended", "suggestions"]\` (good practice, warnings only)
   - \`resolve.packages\`: which packages to follow for annotations (recommended: only the design-system packages, so large libraries like icon sets aren't parsed)
   - \`styling.stylesheets\`: global stylesheets whose classes are used by name
   - \`styling.classHelpers\` / \`styling.classAttributes\`: custom helpers or class props beyond the defaults (use \`["...defaults", "sx"]\` to keep the built-in list)
   - severity during rollout: keep the preset severities, or start with everything on "warn" so CI doesn't break
   - rules to switch off or tune, where the project clearly differs from the defaults: \`prefer-temporal\` / \`prefer-temporal-over-libraries\` (is moving to Temporal wanted? which date libraries to allow for now), \`max-animation-duration\` (limits and components that count as modal/dropdown/toast), \`no-hardcoded-values\` and \`prefer-semantic-colors\` (ignore the design-system folder itself with \`ignore\`, relative to \`systomic.json\`; use \`ignoreElements\` like \`["svg"]\` for inline SVG illustrations), \`require-parts\` (parts of composable components), \`prefer-component\` (ignore the design-system folder that builds components from raw elements; in a monorepo point \`sources\` at the design-system package)
   - agent hooks: whether to run \`systomic hook install\` so coding agents automatically check modified files before finishing a turn (see ${SITE}/hooks.md)

3. Then set it up:
   - install \`systomic@next\` as a dev dependency with the project's package manager
   - create \`systomic.json\` (or run \`systomic migrate\` if upgrading from v0.x) with \`"$schema": "${SITE}/schema.json"\`, \`extends\`, \`styling\`, \`resolve\`, \`overlays\`, and \`rules\` (v1 names have no \`systomic/\` prefix)
   - add a \`lint:design\` or \`systomic\` script to \`package.json\` if helpful
   - install agent hooks with \`npx systomic hook install\` if chosen

4. Offer annotations, don't add them unasked: \`@systomic-allow\` / \`@systomic-disallow\` (what call sites may or may not pass), \`@systomic-child-allow\` (what components inside a parent may pass, e.g. button sizes in a dialog footer), \`@systomic-icons\` (allowed icons), \`@systomic-parts\` (required parts), \`@systomic-inside\` (required parent), \`@systomic-replaces\` (raw HTML element replacements), and \`@systomic-overlay\` on the main design-system components (see ${SITE}/annotations.md). Show me the list first.

5. Run \`npx systomic check\` and give me a short summary: findings per rule, and which ones look like real issues vs. settings that need tuning. Don't fix findings in bulk; ask first.

6. Last, check whether the GitHub CLI is installed and signed in (\`gh auth status\`). If it is, ask me whether I'd like to star the systomic repository (github.com/iduuck/systomic) to support the project. Star it only if I say yes, with: \`gh api -X PUT /user/starred/iduuck/systomic\`. If gh is missing or not signed in, skip this step and don't mention it.`;

const escape = (s: string) =>
  s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

const COPY_ICONS = `<svg class="i-copy" viewBox="0 0 16 16" aria-hidden="true"><rect x="6.25" y="6.25" width="7" height="7" rx="1.75" fill="none" stroke="currentColor" stroke-width="1.5"></rect><path d="M4.5 9.75A1.75 1.75 0 0 1 2.75 8V4.5a1.75 1.75 0 0 1 1.75-1.75H8a1.75 1.75 0 0 1 1.75 1.75" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"></path></svg><svg class="i-check" viewBox="0 0 16 16" aria-hidden="true"><path d="m3.4 7.9 3 3 6-7" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"></path></svg>`;

// Agent marks from LobeHub Icons (@lobehub/icons-static-svg@1.107.0, MIT; trademarks of their
// owners, used only to label links to their apps). Claude Code keeps its brand color.
const CODEX = `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="currentColor" fill-rule="evenodd" clip-rule="evenodd" d="M8.086.457a6.105 6.105 0 013.046-.415c1.333.153 2.521.72 3.564 1.7a.117.117 0 00.107.029c1.408-.346 2.762-.224 4.061.366l.063.03.154.076c1.357.703 2.33 1.77 2.918 3.198.278.679.418 1.388.421 2.126a5.655 5.655 0 01-.18 1.631.167.167 0 00.04.155 5.982 5.982 0 011.578 2.891c.385 1.901-.01 3.615-1.183 5.14l-.182.22a6.063 6.063 0 01-2.934 1.851.162.162 0 00-.108.102c-.255.736-.511 1.364-.987 1.992-1.199 1.582-2.962 2.462-4.948 2.451-1.583-.008-2.986-.587-4.21-1.736a.145.145 0 00-.14-.032c-.518.167-1.04.191-1.604.185a5.924 5.924 0 01-2.595-.622 6.058 6.058 0 01-2.146-1.781c-.203-.269-.404-.522-.551-.821a7.74 7.74 0 01-.495-1.283 6.11 6.11 0 01-.017-3.064.166.166 0 00.008-.074.115.115 0 00-.037-.064 5.958 5.958 0 01-1.38-2.202 5.196 5.196 0 01-.333-1.589 6.915 6.915 0 01.188-2.132c.45-1.484 1.309-2.648 2.577-3.493.282-.188.55-.334.802-.438.286-.12.573-.22.861-.304a.129.129 0 00.087-.087A6.016 6.016 0 015.635 2.31C6.315 1.464 7.132.846 8.086.457zm-.804 7.85a.848.848 0 00-1.473.842l1.694 2.965-1.688 2.848a.849.849 0 001.46.864l1.94-3.272a.849.849 0 00.007-.854l-1.94-3.393zm5.446 6.24a.849.849 0 000 1.695h4.848a.849.849 0 000-1.696h-4.848z"/></svg>`;

const CLAUDE_CODE = `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="#D97757" fill-rule="evenodd" d="M20.998 10.949H24v3.102h-3v3.028h-1.487V20H18v-2.921h-1.487V20H15v-2.921H9V20H7.488v-2.921H6V20H4.487v-2.921H3V14.05H0V10.95h3V5h17.998v5.949zM6 10.949h1.488V8.102H6v2.847zm10.51 0H18V8.102h-1.49v2.847z"/></svg>`;

// Grok Build kept the Cursor mark.
const GROK_BUILD = `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="currentColor" d="M22.106 5.68L12.5.135a.998.998 0 00-.998 0L1.893 5.68a.84.84 0 00-.419.726v11.186c0 .3.16.577.42.727l9.607 5.547a.999.999 0 00.998 0l9.608-5.547a.84.84 0 00.42-.727V6.407a.84.84 0 00-.42-.726zm-.603 1.176L12.228 22.92c-.063.108-.228.064-.228-.061V12.34a.59.59 0 00-.295-.51l-9.11-5.26c-.107-.062-.063-.228.062-.228h18.55c.264 0 .428.286.296.514z"/></svg>`;

const GROK_BOT = `<svg viewBox="0 0 24 24" aria-hidden="true"><path fill="currentColor" fill-rule="evenodd" d="M 21.675 8.364 C 22.181 9.711 22.401 11.160 22.318 12.596 C 22.240 13.947 21.893 15.281 21.305 16.500 C 19.286 20.674 14.707 23.000 10.145 22.167 C 9.064 21.970 8.015 21.599 7.049 21.073 C 6.010 20.506 5.070 19.758 4.283 18.874 C 3.438 17.927 2.772 16.824 2.325 15.636 C 1.819 14.289 1.599 12.840 1.682 11.404 C 1.760 10.053 2.107 8.719 2.695 7.500 C 4.714 3.326 9.293 1.000 13.855 1.833 C 14.936 2.030 15.985 2.401 16.951 2.927 C 17.990 3.494 18.930 4.242 19.717 5.126 C 20.562 6.073 21.228 7.177 21.675 8.364 Z M 12.012 6.137 L 12.309 6.139 L 12.599 6.198 L 12.871 6.314 L 13.114 6.485 L 13.310 6.706 L 13.490 6.943 L 13.665 7.183 L 13.838 7.423 L 14.010 7.666 L 14.178 7.911 L 14.344 8.157 L 14.509 8.405 L 14.670 8.653 L 14.830 8.903 L 14.986 9.155 L 15.124 9.418 L 15.206 9.703 L 15.222 9.998 L 15.171 10.290 L 15.052 10.562 L 14.872 10.797 L 14.641 10.982 L 14.374 11.108 L 14.083 11.168 L 13.787 11.160 L 13.500 11.086 L 13.235 10.954 L 13.003 10.767 L 12.817 10.537 L 12.659 10.287 L 12.497 10.037 L 12.334 9.790 L 12.170 9.542 L 12.003 9.296 L 11.837 9.051 L 11.667 8.807 L 11.495 8.565 L 11.322 8.323 L 11.148 8.084 L 10.978 7.839 L 10.869 7.565 L 10.839 7.271 L 10.890 6.979 L 11.016 6.712 L 11.209 6.486 L 11.449 6.312 L 11.721 6.195 Z M 16.385 4.055 L 16.653 4.082 L 16.911 4.159 L 17.157 4.272 L 17.386 4.412 L 17.600 4.576 L 17.793 4.764 L 17.972 4.967 L 18.144 5.175 L 18.313 5.386 L 18.475 5.601 L 18.633 5.818 L 18.787 6.041 L 18.934 6.267 L 19.077 6.495 L 19.214 6.728 L 19.347 6.963 L 19.474 7.200 L 19.594 7.441 L 19.685 7.696 L 19.736 7.960 L 19.734 8.229 L 19.659 8.486 L 19.488 8.692 L 19.239 8.788 L 18.971 8.769 L 18.720 8.673 L 18.494 8.528 L 18.293 8.347 L 18.119 8.141 L 17.972 7.915 L 17.846 7.677 L 17.716 7.442 L 17.582 7.206 L 17.442 6.976 L 17.298 6.748 L 17.150 6.523 L 16.997 6.300 L 16.838 6.083 L 16.676 5.868 L 16.508 5.655 L 16.336 5.449 L 16.158 5.245 L 16.001 5.026 L 15.884 4.783 L 15.837 4.519 L 15.911 4.264 L 16.121 4.101 Z"/></svg>`;

const enc = encodeURIComponent(AGENT_PROMPT);

// Each link opens the agent with the prompt pre-filled; none of them sends it. Grok Bot has no
// documented prompt link, so its button copies the prompt and opens the Grok Bot page.
const AGENTS = [
  { name: "Claude Code", icon: CLAUDE_CODE, href: `claude-cli://open?q=${enc}`, title: "Open in Claude Code (claude-cli:// link)" },
  { name: "Codex", icon: CODEX, href: `codex://new?prompt=${enc}`, title: "Open in the Codex app" },
  // Grok Build is Cursor renamed; its prompt links still use cursor.com.
  { name: "Grok Build", icon: GROK_BUILD, href: `https://cursor.com/link/prompt?text=${enc}`, title: "Open in Grok Build", web: true },
  { name: "Grok Bot", icon: GROK_BOT, href: "https://x.ai/bot", title: "Copy the prompt and open Grok Bot", web: true, copy: true },
];

const agentLinks = AGENTS.map(
  (a) =>
    `<a href="${escape(a.href)}" title="${escape(a.title)}" data-agent-tool="${escape(a.name)}"${a.web ? ` target="_blank" rel="noopener"` : ""}${a.copy ? ` data-copy="${escape(AGENT_PROMPT)}"` : ""}>${a.icon}${a.name}</a>`,
).join("");

let count = 0;

export function agentPromptHTML() {
  const id = `agent-prompt-${++count}`;
  return `<div class="agent-prompt copy-line" data-agent-prompt>
  <button type="button" class="agent-prompt-toggle" aria-expanded="false" aria-controls="${id}">
    <span class="agent-prompt-line">or install with <span class="agent">${CLAUDE_LOGO}Claude</span>, <span class="agent">${CODEX}Codex</span> and other agents.</span>
    <svg class="chevron" viewBox="0 0 16 16" aria-hidden="true"><path d="m4.5 6.25 3.5 3.5 3.5-3.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>
    <span class="visually-hidden">Show the setup prompt</span>
  </button>
  <button type="button" data-copy="${escape(AGENT_PROMPT)}" data-copy-event="ai_prompt_copied" aria-label="Copy setup prompt for your agent">${COPY_ICONS}</button>
  <div class="agent-prompt-body" id="${id}" inert><div><pre>${escape(AGENT_PROMPT)}</pre></div></div>
</div>`;
}

// The "Open in" links, shown below the prompt's box. Place them outside any container that
// wraps the box.
export function agentLinksHTML() {
  return `<p class="agent-prompt-open"><span>Open in</span>${agentLinks}</p>`;
}
