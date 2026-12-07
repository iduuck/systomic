export function Field(props: { children?: unknown }) {
  return <div {...props} />;
}

export function FieldLabel(props: { children?: unknown }) {
  return <label {...props} />;
}

/**
 * Must sit inside a `FieldLabel`, or carry its own accessible name.
 * @systomic-inside FieldLabel|aria-label|aria-labelledby
 */
export function Checkbox(props: { "aria-label"?: string; "aria-labelledby"?: string; checked?: boolean }) {
  return <input type="checkbox" {...props} />;
}

/**
 * @systomic-inside Field
 */
export function FieldTitle(props: { children?: unknown }) {
  return <div {...props} />;
}
