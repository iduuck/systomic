import { Checkbox, FieldTitle } from "@/design-system/field";

export function Settings() {
  return (
    <div>
      {/* expect-next-line: systomic/required-parent */}
      <FieldTitle>Notifications</FieldTitle>
      {/* expect-next-line: systomic/required-parent */}
      <Checkbox />
    </div>
  );
}
