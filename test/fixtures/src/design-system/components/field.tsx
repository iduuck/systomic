export function Field(props: { children?: unknown }) {
  return <div {...props} />;
}

export function FieldLabel(props: { children?: unknown; control?: unknown }) {
  return <label {...props} />;
}

/**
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

/**
 * @systomic-inside Field
 */
export function FieldDescription(props: { children?: unknown }) {
  return <p {...props} />;
}
