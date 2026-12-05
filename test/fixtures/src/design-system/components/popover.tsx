/**
 * A popover opens from its trigger, or from `open` with an `anchor` on the content.
 * @systomic-parts PopoverTrigger|anchor PopoverContent
 */
export function Popover(props: { children?: unknown; open?: boolean; onOpenChange?: (open: boolean) => void }) {
  return <div {...props} />;
}
export function PopoverTrigger(props: { children?: unknown }) {
  return <button {...props} />;
}
export function PopoverContent(props: { children?: unknown; anchor?: unknown }) {
  return <div {...props} />;
}
