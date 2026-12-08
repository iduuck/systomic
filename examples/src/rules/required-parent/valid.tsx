import { Checkbox, Field, FieldLabel, FieldTitle } from "@/design-system/field";

export function Settings() {
  return (
    <Field>
      <FieldTitle>Notifications</FieldTitle>
      <FieldLabel>
        <Checkbox />
        Email updates
      </FieldLabel>
      <Checkbox aria-label="Select all" />
    </Field>
  );
}

/** Wrappers that return the element directly at their root aren't checked. */
export function TermsCheckbox(props: { checked?: boolean }) {
  return <Checkbox {...props} />;
}
