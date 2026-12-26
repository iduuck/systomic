/**
 * Tabs need a list with triggers and at least one panel.
 * @systomic-parts TabsList TabsTrigger TabsPanel|TabsContent
 */
export function Tabs(props: { children?: unknown; defaultValue?: string }) {
  return <div {...props} />;
}
/** Only triggers keep roving focus working. @systomic-children TabsTrigger */
export function TabsList(props: { children?: unknown }) {
  return <div role="tablist" {...props} />;
}
export function TabsTrigger(props: { children?: unknown; value: string }) {
  return <button role="tab" {...props} />;
}
export function TabsPanel(props: { children?: unknown; value: string }) {
  return <div role="tabpanel" {...props} />;
}
export function TabsContent(props: { children?: unknown; value: string }) {
  return <div role="tabpanel" {...props} />;
}
