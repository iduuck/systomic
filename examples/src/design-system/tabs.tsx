export function Tabs(props: { children?: unknown }) {
  return <div {...props} />;
}
/**
 * Only triggers, so arrow-key focus moves from tab to tab.
 * @systomic-children TabsTrigger
 */
export function TabsList(props: { children?: unknown }) {
  return <div {...props} />;
}
export function TabsTrigger(props: { children?: unknown; value: string }) {
  return <button {...props} />;
}
export function TabsPanel(props: { children?: unknown; value: string }) {
  return <div {...props} />;
}
