import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { unstable_dev, type Unstable_DevWorker } from "wrangler";

let server: Unstable_DevWorker;
const dist = path.resolve("site/dist");
const files = readdirSync(dist, { recursive: true }).map(String);
const pages = files.filter((f) => f.endsWith(".html") && f !== "404.html").map((f) => f === "index.html" ? "/" : `/${f.slice(0, -5)}`);
const fetchPage = (route: string, accept = "text/html", init: RequestInit = {}) => server.fetch(`http://localhost${route}`, { ...init, headers: { Accept: accept, ...init.headers } });

beforeAll(async () => {
  server = await unstable_dev("site/worker.ts", {
    config: "wrangler.jsonc", local: true, port: 0, inspectorPort: 0, logLevel: "error",
    experimental: { disableExperimentalWarning: true, disableDevRegistry: true, watch: false },
  });
});
afterAll(async () => { await server?.stop(); });

describe("built public documents through Cloudflare's asset runtime", () => {
  it.each(pages)("%s serves HTML and equivalent Markdown", async (route) => {
    const html = await fetchPage(route);
    expect(html.status).toBe(200);
    expect(html.headers.get("Content-Type")).toContain("text/html");
    expect(html.headers.get("Vary")).toMatch(/\bAccept\b/);
    const source = await html.text();
    expect(source).toContain('<link rel="describedby" href="/llms.txt"');
    expect(source).toContain(`<link rel="canonical" href="https://systomic.dev${route}"`);
    expect(source).not.toContain('.html.md');
    const mdUrl = source.match(/<link rel="alternate" type="text\/markdown" href="([^"]+)"/)?.[1];
    expect(mdUrl).toBeDefined();
    const markdown = await fetchPage(route, "text/markdown");
    expect(markdown.status).toBe(200);
    expect(markdown.headers.get("Content-Type")).toContain("text/markdown");
    expect(markdown.headers.get("Vary")).toMatch(/\bAccept\b/);
    expect(markdown.headers.get("Cache-Control")).toContain("private");
    const direct = await fetchPage(mdUrl!, "text/markdown");
    expect(direct.status).toBe(200);
    expect(direct.headers.get("Content-Type")).toContain("text/markdown");
    const body = await markdown.text();
    expect(body).toMatch(/^# .+/);
    expect(body.length).toBeGreaterThan(20);
    expect(body).toBe(await direct.text());
  });

  it.each(["/__ora-404-probe-test", "/rules/missing", "/missing.md", "/nested/missing/"])("%s returns a useful Markdown 404", async (route) => {
    const response = await fetchPage(route, "text/markdown");
    expect(response.status).toBe(404);
    expect(response.headers.get("Content-Type")).toContain("text/markdown");
    expect(response.headers.get("Vary")).toMatch(/\bAccept\b/);
    const body = await response.text();
    expect(body).toMatch(/^# Page not found/);
    expect(body.length).toBeGreaterThan(20);
    expect(body).toMatch(/\[[^\]]+\]\(\/llms.txt\)/);
  });

  it("preserves HTML errors, redirects, HEAD responses, and static assets", async () => {
    const missing = await fetchPage("/missing");
    expect(missing.status).toBe(404);
    expect(missing.headers.get("Content-Type")).toContain("text/html");
    expect(await missing.text()).toContain("Page not found");
    for (const accept of ["text/html", "text/markdown"]) {
      const head = await fetchPage("/", accept, { method: "HEAD" });
      expect(head.status).toBe(200);
      expect(head.headers.get("Content-Type")).toContain(accept);
      expect(await head.text()).toBe("");
      const missingHead = await fetchPage("/missing", accept, { method: "HEAD" });
      expect(missingHead.status).toBe(404);
      expect(missingHead.headers.get("Content-Type")).toContain(accept);
      expect(await missingHead.text()).toBe("");
    }
    const redirect = await fetchPage("/installation/", "text/html", { redirect: "manual" });
    expect([301, 307, 308]).toContain(redirect.status);
    expect(redirect.headers.get("Location")).toMatch(/\/installation$/);
    const initial = await fetchPage("/favicon.svg", "*/*");
    const etag = initial.headers.get("ETag");
    expect(etag).toBeTruthy();
    const cached = await fetchPage("/favicon.svg", "*/*", { headers: { "If-None-Match": etag! } });
    expect(cached.status).toBe(304);
    for (const file of files.filter((f) => /\.(css|js|svg|png|webp|woff2)$/.test(f))) {
      const response = await fetchPage(`/${file}`, "*/*");
      expect(response.status, file).toBe(200);
      expect((await response.arrayBuffer()).byteLength, file).toBeGreaterThan(0);
      if (file.startsWith("_astro/")) expect(response.headers.get("Cache-Control")).toContain("immutable");
    }
  });

  it.each([
    ["application/json", 406, "text/plain"],
    ["text/markdown;q=0,*/*;q=1", 200, "text/html"],
    ["text/html;q=0.5,text/markdown;q=0.9", 200, "text/markdown"],
    ["text/html,text/markdown", 200, "text/markdown"],
    ["text/html;q=1,text/markdown;q=0.2", 200, "text/html"],
  ])("honors %s", async (accept, status, type) => {
    const response = await fetchPage("/", accept);
    expect(response.status).toBe(status);
    expect(response.headers.get("Content-Type")).toContain(type);
    expect(response.headers.get("Vary")).toMatch(/\bAccept\b/);
  });

  it("publishes a complete sitemap, robots declaration, and llms.txt with valid local links", async () => {
    const sitemap = await fetchPage("/sitemap.xml", "application/xml");
    expect(sitemap.status).toBe(200);
    expect(sitemap.headers.get("Content-Type")).toContain("application/xml");
    const xml = await sitemap.text();
    expect(xml).toContain('<?xml version="1.0" encoding="UTF-8"?>');
    expect(xml).toContain('xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"');
    const urls = [...xml.matchAll(/<loc>(.*?)<\/loc>/g)].map((m) => m[1]);
    expect(urls.sort()).toEqual(pages.map((route) => `https://systomic.dev${route}`).sort());
    const dates = [...xml.matchAll(/<lastmod>(.*?)<\/lastmod>/g)].map((m) => m[1]);
    expect(dates).toHaveLength(pages.length);
    for (const date of dates) expect(Number.isFinite(Date.parse(date))).toBe(true);
    expect(Buffer.byteLength(xml)).toBeLessThan(50 * 1024 * 1024);
    const robots = await fetchPage("/robots.txt", "text/plain");
    expect(robots.status).toBe(200);
    expect(await robots.text()).toContain("Sitemap: https://systomic.dev/sitemap.xml");
    const llms = await fetchPage("/llms.txt", "text/plain");
    expect(llms.status).toBe(200);
    expect(llms.headers.get("Content-Type")).toContain("text/plain");
    const guide = await llms.text();
    expect(guide).toMatch(/^# systomic\n\n> /);
    expect(guide).toContain("### When to use systomic");
    expect(guide).toContain("pnpm oxlint");
    // H2 sections follow the llms.txt format: lists of linked resources.
    for (const section of guide.split(/^## /m).slice(1)) expect(section).toMatch(/^- \[[^\]]+\]\([^)]+\)/m);
    for (const [, link] of guide.matchAll(/\]\((\/[^)]+)\)/g)) {
      expect((await fetchPage(link, "text/markdown")).status, link).toBe(200);
    }
  });

  it("publishes truthful identity, discovery metadata, and substantive trust pages", async () => {
    const home = await (await fetchPage("/")).text();
    expect(home).toContain("systomic · Design system lint rules for Oxlint and Stylelint");
    const schema = JSON.parse(home.match(/<script type="application\/ld\+json">([^]*?)<\/script>/)![1]);
    expect(schema["@context"]).toBe("https://schema.org");
    const organization = schema["@graph"].find((item: any) => item["@type"] === "Organization");
    expect(organization.contactPoint.url).toBe("https://github.com/iduuck/systomic/issues");
    expect(organization.contactPoint.contactType).toBe("developer support");
    expect(organization).not.toHaveProperty("address");
    expect(organization.contactPoint).not.toHaveProperty("email");
    const software = schema["@graph"].find((item: any) => item["@type"] === "SoftwareApplication");
    expect(software.keywords).toContain("design system lint rules");
    expect(software.offers.price).toBe("0");
    for (const route of ["/api", "/cli", "/about", "/contact", "/privacy"]) {
      expect(home).toContain(`href="${route}"`);
      const body = await (await fetchPage(route, "text/markdown")).text();
      expect(body.length).toBeGreaterThan(500);
    }
    const api = await (await fetchPage("/api")).text();
    expect(api.match(/<h1[^>]*>([^<]+)<\/h1>/)?.[1]).toBe("systomic API reference");
    const cli = await (await fetchPage("/cli", "text/markdown")).text();
    expect(cli).toContain("does not ship a separate `systomic` executable");
    const notFound = readFileSync(path.join(dist, "404.html"), "utf8");
    expect(notFound).toContain('name="robots" content="noindex"');
  });

  it("publishes the homepage icon and social preview at the URLs in the page metadata", async () => {
    const home = await (await fetchPage("/")).text();
    const icon = home.match(/<link rel="icon" href="([^"]+)"/)?.[1];
    expect(icon).toBeDefined();
    const favicon = await fetchPage(icon!, "*/*");
    expect(favicon.status).toBe(200);
    expect(favicon.headers.get("Content-Type")).toContain("image/svg+xml");

    const url = new URL(home.match(/<meta property="og:image" content="([^"]+)"/)![1]);
    expect(url.origin).toBe("https://systomic.dev");
    const og = await fetchPage(url.pathname + url.search, "*/*");
    expect(og.status).toBe(200);
    expect(og.headers.get("Content-Type")).toContain("image/png");
    const png = Buffer.from(await og.arrayBuffer());
    expect([png.readUInt32BE(16), png.readUInt32BE(20)]).toEqual([1200, 630]);
  });

  it("publishes dynamic PNG OG images for every rule page", async () => {
    const rulePages = pages.filter((route) => route.startsWith("/rules/"));
    expect(rulePages.length).toBeGreaterThan(0);
    for (const route of rulePages) {
      const id = route.slice("/rules/".length);
      const html = await (await fetchPage(route)).text();
      expect(html).toContain(`<meta property="og:image" content="https://systomic.dev/og/rules/${id}.png">`);
      const og = await fetchPage(`/og/rules/${id}.png`, "*/*");
      expect(og.status, id).toBe(200);
      expect(og.headers.get("Content-Type")).toContain("image/png");
      const bytes = new Uint8Array(await og.arrayBuffer());
      expect(Array.from(bytes.slice(0, 4))).toEqual([0x89, 0x50, 0x4e, 0x47]);
    }
  });
});
