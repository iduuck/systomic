/**
 * Sizes its own icons through `iconSize`; call sites may only keep them from shrinking.
 * @systomic-sealed except:[&_svg]:shrink-0
 */
export function IconButton({
  iconSize = "md",
  className = "",
  ...props
}: { className?: string; iconSize?: "sm" | "md" | "lg"; children?: unknown }) {
  // Styling its own insides here, in its own file, is fine.
  const icon = { sm: "[&_svg]:size-3", md: "[&_svg]:size-4", lg: "[&_svg]:size-5" }[iconSize];
  return <button className={`inline-flex items-center gap-2 rounded-md focus-visible:ring-2 ${icon} ${className}`} {...props} />;
}
