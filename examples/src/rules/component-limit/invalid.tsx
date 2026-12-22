import { Action, Action as SubmitAction, PageHeader } from "@/design-system/page-header";

export function EditDialog() {
  return (
    <footer>
      <Action variant="primary">Save</Action>
      {/* expect-next-line: systomic/component-limit */}
      <Action variant="primary">Save and close</Action>
    </footer>
  );
}

/** Another local name for the same component shares its count. */
export function CheckoutFooter() {
  return (
    <footer>
      <Action variant="primary">Pay now</Action>
      {/* expect-next-line: systomic/component-limit */}
      <SubmitAction variant="primary">Pay later</SubmitAction>
    </footer>
  );
}

/** A mapped list stored in a variable still belongs to the view that renders it. */
export function Sections({ titles }: { titles: string[] }) {
  const headers = titles.map((title) => <PageHeader key={title} title={title} />);
  return (
    <>
      {/* expect-next-line: systomic/component-limit */}
      <PageHeader title="Settings" />
      {headers}
    </>
  );
}
