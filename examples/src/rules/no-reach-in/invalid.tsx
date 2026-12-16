import { IconButton } from "@/design-system/icon-button";
import { Card } from "@/design-system/card";

export function Toolbar() {
  return (
    <>
      {/* expect-next-line: systomic/no-reach-in */}
      <IconButton className="[&_svg]:size-5">Save</IconButton>
      {/* expect-next-line: systomic/no-reach-in systomic/no-reach-in */}
      <IconButton className="mt-4 *:font-bold rtl:[&>svg]:rotate-180">Next</IconButton>
    </>
  );
}

export function Profile() {
  return (
    // expect-next-line: systomic/no-reach-in
    <Card className="mt-6 [&>div]:p-6">
      <div>Profile</div>
    </Card>
  );
}
