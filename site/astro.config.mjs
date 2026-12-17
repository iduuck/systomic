// @ts-check
import { defineConfig } from "astro/config";
import { remarkRuleDocs } from "./src/lib/remark-rule-docs.mjs";
import { rehypeTableWrap } from "./src/lib/rehype-table-wrap.mjs";

export default defineConfig({
  site: "https://next.systomic.dev",
  trailingSlash: "never",
  build: { format: "file" },
  devToolbar: { enabled: false },
  markdown: {
    remarkPlugins: [remarkRuleDocs],
    rehypePlugins: [rehypeTableWrap],
  },
  server: { host: "0.0.0.0" },
  vite: {
    server: {
      // The site reads ../docs; let Vite serve and watch it.
      fs: { allow: [".."] },
    },
  },
});
