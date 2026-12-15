/**
 * @systomic-allow className placement
 * @systomic-allow style none
 * @systomic-replaces button
 */
export function Button(props: { className?: string; style?: object; children?: unknown }) {
  return <button className="rounded-md focus-visible:ring-2" {...props} />;
}
