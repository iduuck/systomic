/**
 * Items and separators only, so `:first-child` / `:last-child` styles stay right.
 * @systomic-children BreadcrumbItem BreadcrumbSeparator
 */
export function BreadcrumbList(props: { children?: unknown }) {
  return <ol {...props} />;
}
export function BreadcrumbItem(props: { children?: unknown }) {
  return <li {...props} />;
}
export function BreadcrumbSeparator() {
  return <li role="presentation">/</li>;
}

/** Compound API: `<Breadcrumb.List>` with `<Breadcrumb.Item>`. */
export const Breadcrumb = { List: BreadcrumbList, Item: BreadcrumbItem, Separator: BreadcrumbSeparator };
