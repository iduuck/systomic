import { PlusIcon } from "@heroicons/react/16/solid";
import { Check } from "lucide-react";
import { ActionButton, Chip, StatusAlert } from "@/design-system/icon-hosts";

function InfoIcon() {
  return <svg />;
}

export function Toolbar() {
  return (
    <div>
      <ActionButton>
        <PlusIcon size={16} />
        Add item
      </ActionButton>
      <ActionButton icon={<PlusIcon size="sm" />}>Quick add</ActionButton>
      <StatusAlert>
        <InfoIcon />
        Saved
      </StatusAlert>
      <Chip>
        <Check size={16} />
        Ready
      </Chip>
      <Chip size="lg">
        <Check size={20} />
        Ready
      </Chip>
    </div>
  );
}
