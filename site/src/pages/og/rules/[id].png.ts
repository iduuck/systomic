import type { APIRoute, GetStaticPaths } from "astro";
import { renderRuleOgImage } from "../../../lib/og";
import { rules, type Rule } from "../../../lib/rules";

export const getStaticPaths: GetStaticPaths = () =>
  rules.map((rule) => ({
    params: { id: rule.id },
    props: { rule },
  }));

export const GET: APIRoute = async ({ props }) => {
  const png = await renderRuleOgImage(props.rule as Rule);
  return new Response(Buffer.from(png), {
    headers: { "Content-Type": "image/png" },
  });
};
