import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { Resvg } from "@resvg/resvg-js";
import satori, { type Font } from "satori";
import type { Rule } from "./rules";

export const OG_WIDTH = 1200;
export const OG_HEIGHT = 630;

const require = createRequire(import.meta.url);
const orb = `data:image/svg+xml;base64,${readFileSync("public/favicon.svg").toString("base64")}`;

let fontsPromise: Promise<Font[]> | undefined;

function loadFonts(): Promise<Font[]> {
  fontsPromise ??= Promise.resolve([
    {
      name: "Inter",
      data: readFileSync(require.resolve("@fontsource/inter/files/inter-latin-400-normal.woff")),
      weight: 400 as const,
      style: "normal" as const,
    },
    {
      name: "Inter",
      data: readFileSync(require.resolve("@fontsource/inter/files/inter-latin-600-normal.woff")),
      weight: 600 as const,
      style: "normal" as const,
    },
    {
      name: "JetBrains Mono",
      data: readFileSync(require.resolve("@fontsource/jetbrains-mono/files/jetbrains-mono-latin-400-normal.woff")),
      weight: 400 as const,
      style: "normal" as const,
    },
    {
      name: "JetBrains Mono",
      data: readFileSync(require.resolve("@fontsource/jetbrains-mono/files/jetbrains-mono-latin-500-normal.woff")),
      weight: 500 as const,
      style: "normal" as const,
    },
  ]);
  return fontsPromise;
}

function titleFontSize(title: string): number {
  if (title.length > 26) return 72;
  if (title.length > 20) return 80;
  return 88;
}

/**
 * Renders a 1200x630 light-mode PNG OG image for a single rule.
 * Keeps the bottom-left clear so X's link overlay pill never covers text,
 * placing the domain in the bottom-right corner.
 */
export async function renderRuleOgImage(rule: Pick<Rule, "id" | "title">): Promise<Uint8Array> {
  const fonts = await loadFonts();

  const tree = {
    type: "div",
    props: {
      style: {
        position: "relative",
        width: `${OG_WIDTH}px`,
        height: `${OG_HEIGHT}px`,
        boxSizing: "border-box",
        display: "flex",
        flexDirection: "column",
        justifyContent: "center",
        backgroundColor: "#fafafb",
        padding: "0 80px",
        fontFamily: "Inter",
        color: "#16161b",
      },
      children: [
        // Rule name block — vertically centered across the entire card
        {
          type: "div",
          props: {
            style: {
              display: "flex",
              flexDirection: "column",
              gap: "20px",
            },
            children: [
              {
                type: "div",
                props: {
                  style: {
                    display: "flex",
                    alignItems: "center",
                    fontFamily: "JetBrains Mono",
                    fontSize: "28px",
                    fontWeight: 500,
                    letterSpacing: "-0.01em",
                  },
                  children: [
                    {
                      type: "img",
                      props: { src: orb, width: 36, height: 36, style: { marginRight: "12px" } },
                    },
                    {
                      type: "span",
                      props: {
                        style: { color: "#8e8e9a" },
                        children: "systomic(",
                      },
                    },
                    {
                      type: "span",
                      props: {
                        style: { color: "#2d58cc" },
                        children: rule.id,
                      },
                    },
                    {
                      type: "span",
                      props: {
                        style: { color: "#8e8e9a" },
                        children: ")",
                      },
                    },
                  ],
                },
              },
              {
                type: "div",
                props: {
                  style: {
                    fontSize: `${titleFontSize(rule.title)}px`,
                    fontWeight: 600,
                    lineHeight: 1.06,
                    letterSpacing: "-0.02em",
                    color: "#16161b",
                  },
                  children: rule.title,
                },
              },
            ],
          },
        },
        // Bottom-right domain (positioned independently so it doesn't shift vertical centering)
        {
          type: "span",
          props: {
            style: {
              position: "absolute",
              right: "80px",
              bottom: "48px",
              fontFamily: "JetBrains Mono",
              fontSize: "22px",
              fontWeight: 400,
              color: "#8e8e9a",
            },
            children: "systomic.dev",
          },
        },
      ],
    },
  };

  const svg = await satori(tree as Parameters<typeof satori>[0], {
    width: OG_WIDTH,
    height: OG_HEIGHT,
    fonts,
  });

  const resvg = new Resvg(svg, {
    fitTo: { mode: "width", value: OG_WIDTH },
  });
  return resvg.render().asPng();
}
