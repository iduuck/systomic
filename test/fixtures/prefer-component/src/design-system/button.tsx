/** @systomic-replaces button */
export function Button(props: { children?: unknown }) {
  return <button type="button" {...props} />;
}

/**
 * Links that look like buttons.
 * @systomic-replaces a
 */
export const ButtonLink = (props: { href: string }) => <a {...props} />;
