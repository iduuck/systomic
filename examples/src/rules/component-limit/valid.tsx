import { forwardRef } from "react";
import { Action, PageHeader } from "@/design-system/page-header";

/** One primary next to secondary actions. */
export function EditDialog() {
  return (
    <footer>
      <Action variant="secondary">Cancel</Action>
      <Action variant="primary">Save</Action>
    </footer>
  );
}

/** Exclusive branches don't add up. */
export function Wizard({ step }: { step: "start" | "review" | "done" }) {
  switch (step) {
    case "start":
      return <Action variant="primary">Next</Action>;
    case "review":
      return <Action variant="primary">Submit</Action>;
    default:
      return null;
  }
}

export function Toolbar({ editing }: { editing: boolean }) {
  return <div>{editing ? <Action variant="primary">Save</Action> : <Action variant="primary">Edit</Action>}</div>;
}

/** Dynamic variants can't be known, so they never count. */
export function Dynamic({ variant }: { variant: "primary" | "secondary" }) {
  return (
    <>
      <Action variant="primary">Save</Action>
      <Action variant={variant}>Maybe</Action>
    </>
  );
}

/** Each component is its own view, including components defined inside another one. */
export function Settings() {
  const Heading = forwardRef<HTMLDivElement, { title: string }>(function render(props, ref) {
    return (
      <div ref={ref}>
        <PageHeader title={props.title} />
      </div>
    );
  });
  return (
    <>
      <PageHeader title="Settings" />
      <Heading title="Profile" />
    </>
  );
}
