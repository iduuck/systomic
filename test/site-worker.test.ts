import { describe, expect, it } from "vitest";
import { canonicalPath } from "../site/src/lib/paths.ts";
import worker, { negotiate } from "../site/worker.ts";

describe("document negotiation", () => {
  it.each([
    [null, "html"], ["", "html"], ["*/*", "html"], ["text/*", "html"],
    ["text/html", "html"], ["text/markdown", "markdown"],
    ["TEXT/MARKDOWN; charset=utf-8", "markdown"],
    ["text/html, text/markdown", "markdown"],
    ["text/markdown;q=0.5,text/html;q=0.9", "html"],
    ["text/markdown;q=1,text/html;q=0.9", "markdown"],
    ["text/markdown;q=0,*/*;q=1", "html"],
    ["text/html;q=0,text/*;q=0.5", "markdown"],
    ["text/markdown;q=0,text/html;q=0", null],
    ["application/json", null], ["*/*;q=0", null],
    ["text/markdown;q=invalid,text/html;q=0.5", "html"],
    ["text/markdown;q=1.1,text/html;q=0.5", "html"],
  ])("%s selects %s", (accept, selected) => {
    expect(negotiate(accept)).toBe(selected);
  });

  it("keeps Vary values and never returns an HTML 304 for a Markdown request", async () => {
    const env = { ASSETS: { async fetch(request: Request) {
      const markdown = new URL(request.url).pathname.endsWith(".md");
      const etag = markdown ? '"markdown"' : '"html"';
      return new Response(request.headers.get("If-None-Match") === etag ? null : markdown ? "# Markdown\n" : "<h1>HTML</h1>", {
        status: request.headers.get("If-None-Match") === etag ? 304 : 200,
        headers: { "Content-Type": markdown ? "text/plain" : "text/html", Vary: "Accept-Encoding", ETag: etag },
      });
    } } };
    const request = new Request("https://next.systomic.dev/", { headers: { Accept: "text/markdown", "If-None-Match": '"html"' } });
    const response = await worker.fetch(request, env);
    expect(response.status).toBe(200);
    expect(response.headers.get("Content-Type")).toContain("text/markdown");
    expect(response.headers.get("Vary")).toBe("Accept-Encoding, Accept");
    expect(response.headers.get("ETag")).toBe('"markdown"');
    expect(await response.text()).toBe("# Markdown\n");
    request.headers.set("If-None-Match", '"markdown"');
    expect((await worker.fetch(request, env)).status).toBe(304);
  });
});

describe("canonical document paths", () => {
  it.each([
    ["/", "/"], ["/index.html", "/"], ["/installation.html", "/installation"],
    ["/rules/prefer-focus-visible.html", "/rules/prefer-focus-visible"], ["/installation/", "/installation"],
    ["/404.html", "/404"],
  ])("%s maps to %s", (input, expected) => expect(canonicalPath(input)).toBe(expected));
});
