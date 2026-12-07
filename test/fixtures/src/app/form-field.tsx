import { FieldLabel } from "@/design-system";

export function FormField({ children }: { children?: unknown }) {
  return <FieldLabel>{children}</FieldLabel>;
}
