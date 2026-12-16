import { groups, rulesInGroup, type Rule } from "./rules";

export interface NavItem {
  title: string;
  href: string;
  rule?: Rule;
}

export interface NavSection {
  title: string;
  items: NavItem[];
}

export const nav: NavSection[] = [
  {
    title: "Get started",
    items: [
      { title: "Introduction", href: "/" },
      { title: "Installation", href: "/installation" },
      { title: "Configuration", href: "/configuration" },
      { title: "API reference", href: "/api" },
      { title: "CLI usage", href: "/cli" },
    ],
  },
  {
    title: "Guides",
    items: [
      { title: "Annotations", href: "/annotations" },
      { title: "Styling", href: "/styling" },
      { title: "All rules", href: "/rules" },
    ],
  },
  {
    title: "Next (Rust v1)",
    items: [
      { title: "Rewrite status", href: "/next" },
      { title: "v1 Configuration", href: "/next-configuration" },
    ],
  },
  ...groups.map((g) => ({
    title: g.title,
    items: rulesInGroup(g.id).map((rule) => ({ title: rule.title, href: `/rules/${rule.id}`, rule })),
  })),
];

export const flatNav = nav.flatMap((s) => s.items);

export function neighbours(href: string) {
  const i = flatNav.findIndex((item) => item.href === href);
  return { prev: i > 0 ? flatNav[i - 1] : undefined, next: i >= 0 ? flatNav[i + 1] : undefined };
}
