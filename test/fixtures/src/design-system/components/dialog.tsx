import type { ComponentProps } from "react";

type Size = 28 | 32;

/**
 * Buttons in a dialog footer stay small.
 *
 * @systomic-child-allow Button|AlertDialogAction|AlertDialogCancel size 28
 */
export function AlertDialogFooter(props: ComponentProps<"div">) {
  return <div {...props} />;
}

/** @systomic-child-allow Button size 28 */
export function DialogFooter(props: ComponentProps<"div">) {
  return <div {...props} />;
}

export function AlertDialogAction(props: ComponentProps<"button"> & { size?: Size }) {
  return <button {...props} />;
}

export function AlertDialogCancel(props: ComponentProps<"button"> & { size?: Size }) {
  return <button {...props} />;
}

/** @systomic-child-disallow Button tone danger */
export function SafeArea(props: ComponentProps<"div">) {
  return <div {...props} />;
}
