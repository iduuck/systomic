// Markdown versions of the pages, for agents: every page is also served at its URL + ".md"
// (/installation.md, /rules/prefer-dvh.md, /index.md for the home page), and /llms.txt lists them.
// The content is the same as on the page, minus the demos: guide sources, the rule docs from
// docs/, rule metadata and the lint examples with their real findings.
import { readFileSync } from "node:fs";
import path from "node:path";
import { byLinter, examplesFor, type Example } from "./examples";
import { flatNav } from "./nav";
import { fixLabel, groups, orderedRules, ruleById, rulesInGroup, type Rule } from "./rules";
import { rewriteDocLink } from "./remark-rule-docs.mjs";
import { AGENT_PROMPT } from "./agent-prompt";

const root = path.resolve(process.cwd(), "..");
const pagesDir = path.join(process.cwd(), "src/pages");

export const INTRO =
  "systomic is an Oxlint plugin that turns your design system into fixed rules: components used the way they're built, animations within their duration limits, styles from the scale, focus rings only for keyboards.";

/** Site route to its Markdown URL. "/" to "/index.md", "/rules/x#a" to "/rules/x.md#a". */
export function markdownHref(href: string) {
  if (/^[a-z]+:/i.test(href) || href.startsWith("#")) return href;
  const [pathname, hash = ""] = href.split(/(?=#)/);
  const base = pathname === "/" || pathname === "" ? "/index" : pathname.replace(/\/$/, "");
  return `${base}.md${hash}`;
}

/** Rewrites Markdown links (outside fenced code) to the Markdown URLs of the site. */
function rewriteLinks(md: string, fromRepoDocs: boolean) {
  let fenced = false;
  return md
    .split("\n")
    .map((line) => {
      if (/^\s*(```|~~~)/.test(line)) fenced = !fenced;
      if (fenced) return line;
      return line.replace(/\]\(([^)\s]+)\)/g, (_m, url: string) => {
        const site = fromRepoDocs ? rewriteDocLink(url) : url;
        return `](${site.startsWith("/") ? markdownHref(site) : site})`;
      });
    })
    .join("\n");
}

function stripFrontmatter(md: string) {
  return md.replace(/^---\n[^]*?\n---\n/, "");
}

/** docs/*.md without the H1, the back link and the Category table (the page header shows those). */
function repoDoc(file: string) {
  const md = readFileSync(path.join(root, file), "utf8")
    .replace(/^# .*\n+/, "")
    .replace(/^\[← [^\]]*\]\([^)]*\)\n+/, "")
    .replace(/^\| Category \|.*\n\|[- |]+\|\n(\|.*\|\n)+\n*/, "");
  return rewriteLinks(md, true).trim();
}

function frontmatter(md: string) {
  const fm = md.match(/^---\n([^]*?)\n---\n/)?.[1] ?? "";
  const get = (key: string) => fm.match(new RegExp(`^${key}:\\s*(.*)$`, "m"))?.[1]?.trim();
  return { title: get("title") ?? "", lede: get("lede") ?? "" };
}

function page(title: string, lede: string, body: string) {
  return `# ${title}\n\n> ${lede}\n\n${body.trim()}\n`;
}

const fence = (code: string, lang = "") => {
  const ticks = code.includes("```") ? "````" : "```";
  return `${ticks}${lang}\n${code.replace(/\n+$/, "")}\n${ticks}`;
};

function exampleSection(title: string, examples: Example[], empty: string) {
  if (!examples.length) return "";
  const groups = byLinter(examples);
  const split = groups.length > 1;
  const file = (e: Example) => {
    const lang = path.extname(e.name).slice(1);
    const findings = e.flags.length
      ? `Findings:\n\n${e.flags.map((f) => `- Line ${f.line}: \`${f.rule}\` (${f.severity}): ${f.message}`).join("\n")}`
      : empty;
    return `${split ? "####" : "###"} ${e.name}\n\n${fence(e.contents, lang)}\n\n${findings}`;
  };
  const body = groups
    .map((g) => (split ? `### ${g.title}\n\n` : "") + g.files.map(file).join("\n\n"))
    .join("\n\n");
  return `## ${title}\n\n${body}`;
}

function rulePage(rule: Rule) {
  const { invalid, valid } = examplesFor(rule.id);
  const meta = [
    `- Rule: \`systomic/${rule.id}\``,
    `- Preset: ${rule.preset === "suggestion" ? "`suggestions` (good practice, only warns)" : "`recommended`"}`,
    `- Default severity: \`${rule.severity}\``,
    `- Stylelint: ${rule.stylelint ? "yes, the same check runs on .css/.scss files" : "no"}`,
    `- Fix: ${rule.fix ? fixLabel[rule.fix] : "manual"}`,
    rule.related.length
      ? `- Pairs with: ${rule.related.map((id) => `[${ruleById.get(id)?.title ?? id}](/rules/${id}.md)`).join(", ")}`
      : "",
  ]
    .filter(Boolean)
    .join("\n");
  const config = fence(`"systomic/${rule.id}": "${rule.severity}"`, "jsonc");
  return page(
    rule.title,
    rule.lede.replace(/\n/g, " "),
    [
      meta,
      `Enable it on its own in \`.oxlintrc.json\` under \`rules\`:\n\n${config}`,
      exampleSection("What doesn't work", invalid, "No findings."),
      exampleSection("What works", valid, "No findings."),
      `## Details\n\n${repoDoc(`docs/rules/${rule.id}.md`)}`,
    ]
      .filter(Boolean)
      .join("\n\n"),
  );
}

function rulesList(heading = "##") {
  return groups
    .map(
      (g) =>
        `${heading} ${g.title}\n\n${rulesInGroup(g.id)
          .map((r) => `- [${r.title}](/rules/${r.id}.md) (\`${r.severity}\`): ${r.summary}`)
          .join("\n")}`,
    )
    .join("\n\n");
}

function guidePage(file: string) {
  const md = readFileSync(path.join(pagesDir, file), "utf8");
  const { title, lede } = frontmatter(md);
  const body = stripFrontmatter(md).replace(
    "<!-- agent-prompt -->",
    `Or set it up with a coding agent. Give it this prompt:\n\n${fence(AGENT_PROMPT, "text")}`,
  );
  return page(title, lede, rewriteLinks(body, false));
}

function homePage() {
  const pages = flatNav
    .filter((item) => !item.rule && item.href !== "/")
    .map((item) => `- [${item.title}](${markdownHref(item.href)})`)
    .join("\n");
  return page(
    "systomic: lint rules for the design system",
    INTRO,
    [
      `Install:\n\n${fence("pnpm add -D systomic oxlint", "sh")}`,
      `## How it works

1. **Extend a preset.** [Install](/installation.md) the plugin and extend \`recommended\`, \`suggestions\` or both.
2. **Annotate components.** Comments like \`@systomic-allow\` and \`@systomic-parts\` describe each component's [contract](/annotations.md).
3. **Lint every call site.** Classes are followed through variables, \`cva\`, imports and stylesheets. See [Styling](/styling.md).`,
      `## Pages\n\n${pages}`,
      `## Rules\n\n${rulesList("###")}`,
    ].join("\n\n"),
  );
}

/** Every Markdown page: its path without ".md" (as Astro's rest param) and its content. */
export function markdownPages(): { slug: string; body: () => string }[] {
  return [
    { slug: "index", body: homePage },
    { slug: "installation", body: () => guidePage("installation.md") },
    { slug: "configuration", body: () => guidePage("configuration.md") },
    { slug: "annotations", body: () => guidePage("annotations.md") },
    { slug: "next", body: () => guidePage("next.md") },
    { slug: "next-configuration", body: () => guidePage("next-configuration.md") },
    ...["api", "cli", "about", "contact", "privacy"].map((slug) => ({ slug, body: () => guidePage(`${slug}.md`) })),
    {
      slug: "styling",
      body: () =>
        page(
          "Styling",
          "Every rule that looks at styles reads all the ways to write them: Tailwind classes, inline styles, StyleX and stylesheets.",
          repoDoc("docs/styling.md"),
        ),
    },
    {
      slug: "rules",
      body: () =>
        page(
          "All rules",
          "Rules in `recommended.json` are violations of the design-system contract. Suggestions are good practice and only ever warn.",
          rulesList(),
        ),
    },
    ...orderedRules.map((rule) => ({ slug: `rules/${rule.id}`, body: () => rulePage(rule) })),
  ];
}

/** /llms.txt (https://llmstxt.org): what the site is and where the Markdown pages are. */
export function llmsTxt() {
  const guides = flatNav
    .filter((item) => !item.rule)
    .map((item) => `- [${item.title}](${markdownHref(item.href)})`)
    .join("\n");
  const rules = orderedRules.map((r) => `- [${r.title}](/rules/${r.id}.md): ${r.summary.replace(/`/g, "")}`).join("\n");
  return `# systomic\n\n> ${INTRO}\n\nEvery page is also available as Markdown: append \`.md\` to its URL (\`/index.md\` for the home page).\n\n### When to use systomic\n\nUse systomic when a coding task needs to enforce design system contracts: allowed component props and classes, required component parts, overlay composition, motion duration, keyboard focus, touch targets, or spacing and color tokens. It checks UI code locally using Oxlint and, optionally, CSS/SCSS using Stylelint. It is not a hosted API or MCP server.\n\n### How an agent should call it\n\nRead the installation and configuration guides, inspect the project’s existing linter setup, and use its package manager. Install systomic and Oxlint as development dependencies, extend the recommended preset, then run \`pnpm oxlint\` (or the project’s existing lint script). For CSS/SCSS, add Stylelint and extend \`systomic/configs/stylelint.mjs\`. Read each relevant rule before changing code; apply supported fixes, review the diff, and rerun lint. Use warnings during rollout when required by the project.\n\n## Docs\n\n${guides}\n\n## Rules\n\n${rules}\n\n## Project\n\n- [About](/about.md): Project scope and source.\n- [Contact](/contact.md): Official support channels.\n- [Privacy](/privacy.md): Site storage and external services.\n- [GitHub](https://github.com/iduuck/systomic): Source, issues, and releases.\n`;
}
