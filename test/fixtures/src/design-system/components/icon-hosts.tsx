/**
 * @systomic-icons from:@heroicons/react/16/solid size=16|sm
 */
export function ActionButton(props: { size?: string; icon?: unknown; children?: unknown }) {
  return <button {...props} />;
}

/**
 * @systomic-icons InfoIcon WarningIcon ErrorIcon
 * @systomic-icons from:@/icons/status/* size=20
 */
export function StatusAlert(props: { children?: unknown }) {
  return <div {...props} />;
}

/**
 * @systomic-icons size=16
 * @systomic-icons when:size=lg size=20
 * @systomic-icons when:size=xs none
 */
export function SizedChip(props: { size?: string; children?: unknown }) {
  return <span {...props} />;
}

/**
 * @systomic-icons none
 */
export function PlainDivider(props: { children?: unknown }) {
  return <div {...props} />;
}
