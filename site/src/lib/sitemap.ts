/* oxlint-disable systomic/prefer-temporal -- The build supports Node.js 22 without Temporal. */
import { execFileSync } from "node:child_process";
import { statSync } from "node:fs";
import path from "node:path";
import { markdownPages } from "./markdown";
import { SITE_URL } from "./identity";

const root = path.resolve(process.cwd(), "..");
const xml = (value: string) => value.replace(/[<>&"']/g, (c) => ({ "<": "&lt;", ">": "&gt;", "&": "&amp;", '"': "&quot;", "'": "&apos;" })[c]!);

function lastModified(slug: string) {
  // Shared renderers and examples affect the generated pages too. Use source
  // history, not the build time, so redeploys do not invent content changes.
  const pageSource = slug.startsWith("rules/") ? `docs/${slug}.md`
    : slug === "styling" ? "docs/styling.md"
    : `site/src/pages/${slug === "rules" ? "rules/index.astro" : slug === "index" ? "index.astro" : `${slug}.md`}`;
  const sources = [
    "site/src/components", "site/src/layouts", "site/src/styles", "site/src/lib",
    "src", "configs", "examples", "package.json", pageSource,
  ];
  const committed = execFileSync("git", ["log", "-1", "--format=%cI", "--", ...sources], { cwd: root, encoding: "utf8" }).trim();
  const dirty = execFileSync("git", ["ls-files", "-z", "--modified", "--others", "--exclude-standard", "--", ...sources], { cwd: root, encoding: "utf8" }).split("\0").filter(Boolean);
  const dates = [Date.parse(committed), ...dirty.map((file) => {
    try { return statSync(path.join(root, file)).mtimeMs; } catch { return Date.now(); }
  })];
  const modified = Math.max(...dates.filter(Number.isFinite));
  if (!Number.isFinite(modified)) throw new Error(`Missing modification date for ${slug}`);
  return new Date(modified).toISOString();
}

export function sitemapXml() {
  const entries = markdownPages().map(({ slug }) => {
    const url = new URL(slug === "index" ? "/" : `/${slug}`, SITE_URL).href;
    return `  <url><loc>${xml(url)}</loc><lastmod>${lastModified(slug)}</lastmod></url>`;
  });
  return `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${entries.join("\n")}\n</urlset>\n`;
}
