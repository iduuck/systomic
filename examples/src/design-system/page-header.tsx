/**
 * One per screen.
 * @systomic-max 1
 */
export function PageHeader(props: { title: string }) {
  return <h1>{props.title}</h1>;
}

/**
 * One primary action per view; secondary actions are free.
 * @systomic-max 1 when variant=primary
 */
export function Action(props: { variant?: "primary" | "secondary"; children?: unknown }) {
  return <button type="button" className="rounded-md focus-visible:ring-2" {...props} />;
}
