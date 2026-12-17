// The assets binding keeps Astro's HTML redirects and static caching. Only document
// responses are negotiated; scripts, images, robots.txt and sitemap.xml pass through.
interface Env {
  ASSETS: { fetch(request: Request): Promise<Response> };
}

type Representation = "html" | "markdown";

export function negotiate(accept: string | null): Representation | null {
  if (!accept?.trim()) return "html";
  const ranges = accept.toLowerCase().split(",").map((entry) => {
    const [type, ...parameters] = entry.trim().split(";");
    const quality = parameters.find((p) => p.trim().startsWith("q="))?.trim().slice(2) ?? "1";
    return { type: type.trim(), q: /^(?:0(?:\.\d{0,3})?|1(?:\.0{0,3})?)$/.test(quality) ? Number(quality) : 0 };
  });
  const quality = (type: string) => {
    // More specific ranges override wildcards, including explicit exclusions.
    for (const match of [type, "text/*", "*/*"]) {
      const matches = ranges.filter((r) => r.type === match);
      if (matches.length) return Math.max(...matches.map((r) => r.q));
    }
    return 0;
  };
  const html = quality("text/html");
  const markdown = quality("text/markdown");
  if (!html && !markdown) return null;
  // Wildcard-only browser requests keep HTML. Explicit Markdown wins a tie.
  return markdown > html || (markdown === html && ranges.some((r) => r.type === "text/markdown" && r.q > 0))
    ? "markdown" : "html";
}

function documentResponse(response: Response, request: Request, markdownUrl?: string) {
  const headers = new Headers(response.headers);
  const vary = headers.get("Vary");
  if (vary !== "*" && !vary?.split(",").some((v) => v.trim().toLowerCase() === "accept")) {
    headers.set("Vary", [vary, "Accept"].filter(Boolean).join(", "));
  }
  // Cloudflare's default CDN cache key does not vary by Accept. The asset binding
  // still caches each underlying file; shared caches must not mix representations.
  headers.set("Cache-Control", "private, max-age=0, must-revalidate");
  headers.append("Link", `${markdownUrl ? `<${markdownUrl}>; rel="alternate"; type="text/markdown", ` : ""}</llms.txt>; rel="describedby"`);
  return new Response(request.method === "HEAD" ? null : response.body, { status: response.status, headers });
}

function notFound(request: Request, markdown: boolean, asset?: Response) {
  const body = markdown
    ? "# Page not found\n\nThe requested page does not exist on next.systomic.dev. Start with the [API docs](/api), [agent guide](/llms.txt), or [sitemap](/sitemap.xml).\n"
    : '<!doctype html><html lang="en"><meta charset="utf-8"><meta name="robots" content="noindex"><title>Page not found · systomic</title><h1>Page not found</h1><p>The requested page does not exist. Visit the <a href="/">homepage</a>, <a href="/api">API docs</a>, or <a href="/llms.txt">agent guide</a>.</p></html>';
  return documentResponse(new Response(!markdown && asset?.body ? asset.body : body, {
    status: 404,
    headers: { "Content-Type": `text/${markdown ? "markdown" : "html"}; charset=utf-8`, "X-Robots-Tag": "noindex" },
  }), request);
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    if (request.method !== "GET" && request.method !== "HEAD") return env.ASSETS.fetch(request);
    const url = new URL(request.url);
    // Probe the HTML representation without its validators; an HTML ETag must not
    // produce a 304 when the caller has switched to the Markdown representation.
    const probeHeaders = new Headers(request.headers);
    probeHeaders.delete("If-None-Match");
    probeHeaders.delete("If-Modified-Since");
    const asset = await env.ASSETS.fetch(new Request(request, { headers: probeHeaders }));
    const original = () => request.headers.has("If-None-Match") || request.headers.has("If-Modified-Since")
      ? env.ASSETS.fetch(request) : Promise.resolve(asset);
    const explicitMarkdown = url.pathname.endsWith(".md");
    if (asset.status === 404) return notFound(request, explicitMarkdown || negotiate(request.headers.get("Accept")) === "markdown", asset);
    if (explicitMarkdown && asset.ok) {
      const response = await original();
      const headers = new Headers(response.headers);
      headers.set("Content-Type", "text/markdown; charset=utf-8");
      headers.append("Link", '</llms.txt>; rel="describedby"');
      return new Response(response.body, { status: response.status, headers });
    }
    if (!asset.headers.get("Content-Type")?.includes("text/html")) {
      return original();
    }
    const representation = negotiate(request.headers.get("Accept"));
    if (!representation) return documentResponse(new Response("Supported representations: text/html, text/markdown.\n", {
      status: 406, headers: { "Content-Type": "text/plain; charset=utf-8" },
    }), request);
    const pathname = url.pathname.replace(/\.html$/, "").replace(/\/$/, "") || "/index";
    const markdownUrl = `${pathname}.md`;
    if (representation === "html") return documentResponse(await original(), request, markdownUrl);
    url.pathname = markdownUrl;
    const response = await env.ASSETS.fetch(new Request(url, request));
    if (response.status === 404) return notFound(request, true);
    const headers = new Headers(response.headers);
    headers.set("Content-Type", "text/markdown; charset=utf-8");
    return documentResponse(new Response(response.body, { status: response.status, headers }), request, markdownUrl);
  },
};
