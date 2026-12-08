// One or more commands with a copy button: the install line on the home page, the rule config
// on rule pages and every ```sh block in the docs. Styles and the copy script are global
// (global.css, DocsLayout), so Markdown can emit the same markup.

const escape = (s: string) =>
  s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

export const COPY_ICONS = `<svg class="i-copy" viewBox="0 0 16 16" aria-hidden="true"><rect x="6.25" y="6.25" width="7" height="7" rx="1.75" fill="none" stroke="currentColor" stroke-width="1.5"></rect><path d="M4.5 9.75A1.75 1.75 0 0 1 2.75 8V4.5a1.75 1.75 0 0 1 1.75-1.75H8a1.75 1.75 0 0 1 1.75 1.75" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"></path></svg><svg class="i-check" viewBox="0 0 16 16" aria-hidden="true"><path d="m3.4 7.9 3 3 6-7" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"></path></svg>`;

export function copyLineHTML(
  code: string,
  { prefix, label = "Copy", track }: { prefix?: string; label?: string; track?: string } = {},
) {
  const lines = code.replace(/\n+$/, "").split("\n");
  const rows = lines
    .map(
      (line) =>
        `<span class="copy-line-row">${prefix ? `<span class="prefix" aria-hidden="true">${escape(prefix)}</span>` : ""}<code>${escape(line)}</code></span>`,
    )
    .join("");
  const trackAttr = track ? ` data-copy-event="${escape(track)}"` : "";
  return `<button type="button" class="copy-line" data-copy="${escape(lines.join("\n"))}"${trackAttr} aria-label="${escape(label)}"><span class="copy-line-rows">${rows}</span><span class="copy-line-icon" aria-hidden="true">${COPY_ICONS}</span></button>`;
}
