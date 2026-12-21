import { Action, PageHeader } from "@/design-system/page-header";

export function EditDialog() {
  return (
    <footer>
      <Action variant="primary">Save</Action>
      {/* expect-next-line: systomic/component-limit */}
      <Action variant="primary">Save and close</Action>
    </footer>
  );
}

export function Settings() {
  return (
    <>
      <PageHeader title="Settings" />
      {/* expect-next-line: systomic/component-limit */}
      <PageHeader title="Profile" />
    </>
  );
}
