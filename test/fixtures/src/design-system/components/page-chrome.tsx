/** @systomic-max 1 */
export function PageHeader(props: { title?: string }) {
  return <header {...props} />;
}

/**
 * One primary action per view; secondary buttons are free.
 * @systomic-max 1 when variant=primary
 * @systomic-max 3 when variant=danger
 */
export function FormAction(props: { variant?: "primary" | "secondary" | "danger"; primary?: boolean; children?: unknown }) {
  return <button type="button" {...props} />;
}

/** @systomic-max 1 when primary */
export function CtaLink(props: { primary?: boolean; href?: string }) {
  return <a {...props} />;
}
