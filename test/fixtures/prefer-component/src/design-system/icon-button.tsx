/** @systomic-replaces button */
export function IconButton(props: { label: string }) {
  return <button type="button" aria-label={props.label} />;
}
