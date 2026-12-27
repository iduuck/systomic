/**
 * Footer buttons stay at the default 28px; the large 32px size is for page-level actions.
 * @systomic-child-allow Button size 28
 */
export function DialogFooter(props: { children?: unknown }) {
  return <div className="flex justify-end gap-2" {...props} />;
}
