import { IconButton } from "@/design-system/icon-button";
import { Card } from "@/design-system/card";

export function Toolbar() {
  return (
    <>
      {/* Classes on the button itself, an ancestor or a sibling. */}
      <IconButton className="mt-4 [&:hover]:opacity-90 [.dark_&]:mt-2 [&+&]:ml-2">Save</IconButton>
      {/* The icon size is the button's own prop. */}
      <IconButton iconSize="lg">Next</IconButton>
      {/* Allowed by `@systomic-sealed except:[&_svg]:shrink-0`. */}
      <IconButton className="[&_svg]:shrink-0">Back</IconButton>
    </>
  );
}

export function Profile() {
  return (
    <Card className="mt-6">
      <div>Profile</div>
    </Card>
  );
}
