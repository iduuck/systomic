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

const strokeButtonVariants = cva("inline-flex items-center", {
  variants: {
    size: {
      sm: "h-8 [&_svg]:stroke-[1.5]",
      lg: "h-12 [&_svg]:stroke-2",
    },
  },
  defaultVariants: {
    size: "sm",
  },
});

/**
 * @systomic-icons from:@heroicons/react/16/solid
 * @systomic-icons from:@heroicons/react/16/outline strokeWidth=1.5
 * @systomic-icons when:size=lg from:@heroicons/react/24/solid
 * @systomic-icons when:size=lg from:@heroicons/react/24/outline strokeWidth=2
 */
export function StrokeButton({
  size,
  iconStart: IconStart,
  children,
}: {
  size?: "sm" | "lg";
  iconStart?: any;
  children?: unknown;
}) {
  return (
    <button className={strokeButtonVariants({ size })}>
      {IconStart && <IconStart />}
      {children}
    </button>
  );
}

/**
 * @systomic-icons from:@heroicons/react/16/solid
 * @systomic-icons from:@heroicons/react/16/outline strokeWidth=1.5
 * @systomic-icons when:size=lg from:@heroicons/react/24/outline strokeWidth=2
 */
export function UnstyledStrokeButton({
  size,
  iconStart,
  children,
}: {
  size?: "sm" | "lg";
  iconStart?: unknown;
  children?: unknown;
}) {
  return (
    <button data-size={size}>
      {iconStart}
      {children}
    </button>
  );
}
