/**
 * @systomic-icons from:@heroicons/react/16/solid size=16|sm
 */
export function ActionButton(props: { icon?: unknown; children?: unknown }) {
  return <button className="rounded-md focus-visible:ring-2" {...props} />;
}

/**
 * @systomic-icons InfoIcon WarningIcon ErrorIcon
 */
export function StatusAlert(props: { children?: unknown }) {
  return <div {...props} />;
}

/**
 * @systomic-icons size=16
 * @systomic-icons when:size=lg size=20
 * @systomic-icons when:size=xs none
 */
export function Chip(props: { size?: string; children?: unknown }) {
  return <span {...props} />;
}
