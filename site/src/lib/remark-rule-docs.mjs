// Adapts the repo's GitHub-flavoured docs (docs/rules/*.md, docs/styling.md) to the site:
// - drops the H1, the "← All rules" / "← README" back link and the Category/Default/Stylelint table
//   (the page header shows those),
// - rewrites links between .md files to site routes,
// - renders code blocks with @pierre/diffs (see code.ts). A first line like `// .oxlintrc.json`
//   becomes the file header.
import { renderCode } from "./code.ts";
import { copyLineHTML } from "./copy-line.ts";
import { agentLinksHTML, agentPromptHTML } from "./agent-prompt.ts";
import { legacyToV1Id } from "./rules.ts";

const RULE_LINK = /^(?:\.\/|\.\.\/rules\/|rules\/)?([a-z0-9-]+)\.md(#.*)?$/;

/** @param {string} url */
export function rewriteDocLink(url) {
  if (/^[a-z]+:/i.test(url) || url.startsWith("#") || url.startsWith("/")) return url;
  if (/(^|\/)README\.md#rules$/.test(url)) return "/rules";
  if (/(^|\/)README\.md(#.*)?$/.test(url)) return "/";
  const styling = url.match(/^(?:\.\.\/|\.\/)?styling\.md(#.*)?$/);
  if (styling) return `/styling${styling[1] ?? ""}`;
  const rule = url.match(RULE_LINK);
  if (rule) {
    const id = legacyToV1Id.get(rule[1]) ?? rule[1];
    return `/rules/${id}${rule[2] ?? ""}`;
  }
  // Anything else in the repo (examples/, .github/) points at GitHub.
  return `https://github.com/iduuck/systomic/blob/next/${url.replace(/^(\.\.\/)+/, "")}`;
}

/** @param {any} node */
function textOf(node) {
  if (node.value) return node.value;
  return (node.children ?? []).map(textOf).join("");
}

/** @param {any} node */
function visitLinks(node) {
  if (node.type === "link" && typeof node.url === "string") node.url = rewriteDocLink(node.url);
  for (const child of node.children ?? []) visitLinks(child);
}

const EXT = { sh: "sh", bash: "sh", shell: "sh", jsonc: "jsonc", json: "json", js: "js", mjs: "mjs", ts: "ts", tsx: "tsx", jsx: "jsx", css: "css", scss: "scss" };
const HEADER = /^\s*(?:\/\/|#)\s*([\w.-]+\.[a-z]+)\s*$/;

/** @param {any} node @param {(node: any) => void} fn */
function visitCode(node, fn) {
  for (const child of node.children ?? []) {
    if (child.type === "code") fn(child);
    else visitCode(child, fn);
  }
}

export function remarkRuleDocs() {
  /** @param {any} tree */
  return async (tree) => {
    const children = tree.children;
    let i = 0;
    // Leading H1, back link and meta table, in that order, each optional.
    if (children[i]?.type === "heading" && children[i].depth === 1) children.splice(i, 1);
    if (children[i]?.type === "paragraph" && textOf(children[i]).trim().startsWith("←")) children.splice(i, 1);
    if (children[i]?.type === "table" && textOf(children[i].children[0]).trim().startsWith("Category")) children.splice(i, 1);
    visitLinks(tree);
    // <!-- agent-prompt --> becomes the collapsed setup prompt for coding agents.
    for (const node of tree.children) {
      if (node.type === "html" && node.value.trim() === "<!-- agent-prompt -->") node.value = agentPromptHTML() + agentLinksHTML();
    }

    /** @type {any[]} */
    const blocks = [];
    visitCode(tree, (node) => blocks.push(node));
    await Promise.all(
      blocks.map(async (node) => {
        const ext = EXT[/** @type {keyof typeof EXT} */ (node.lang ?? "")] ?? "txt";
        // Shell commands: the same copy line as on the home page.
        if (ext === "sh") {
          const code = String(node.value);
          const isInstall = /^(?:pnpm|npm|yarn|bun)\s+(?:add|i|install)\b/.test(code.trim());
          node.type = "html";
          node.value = copyLineHTML(code, {
            prefix: "$",
            label: "Copy command",
            track: isInstall ? "install_script_copied" : undefined,
          });
          delete node.lang;
          delete node.meta;
          return;
        }
        let contents = String(node.value);
        let name = `snippet.${ext}`;
        let header = false;
        const first = contents.split("\n", 1)[0] ?? "";
        const named = first.match(HEADER);
        if (named) {
          name = named[1];
          header = true;
          contents = contents.slice(first.length + 1);
        }
        const html = await renderCode({ name, contents, header, lang: ext === "jsonc" ? "jsonc" : undefined });
        node.type = "html";
        node.value = html;
        delete node.lang;
        delete node.meta;
      }),
    );
  };
}
