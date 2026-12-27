import { Banner } from "@/design-system/banner";
import { Button } from "@/design-system/button";
import { Card } from "@/design-system/card";
import { DialogFooter } from "@/design-system/dialog";

export function Toolbar() {
  return (
    <>
      <Button className="mt-4 self-end">Save</Button>
      <Button>Cancel</Button>
    </>
  );
}

export function Settings() {
  return (
    <>
      <Banner className="mb-4 w-full" tone="info">
        Changes are saved automatically.
      </Banner>
      <Card className="mt-6 bg-muted p-8" style={{ marginTop: 24 }}>
        Profile
      </Card>
    </>
  );
}

export function ConfirmFooter() {
  return (
    <DialogFooter>
      <Button>Cancel</Button>
      <Button size={28}>Delete</Button>
    </DialogFooter>
  );
}
