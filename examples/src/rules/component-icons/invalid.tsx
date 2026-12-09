import { PlusIcon } from "@heroicons/react/16/solid";
import { Check } from "lucide-react";
import { ActionButton, Chip, StatusAlert } from "@/design-system/icon-hosts";

function TrashIcon() {
  return <svg />;
}

export function Toolbar() {
  return (
    <div>
      <ActionButton>
        {/* expect-next-line: systomic/component-icons */}
        <Check size={16} />
        Wrong source
      </ActionButton>
      <ActionButton>
        {/* expect-next-line: systomic/component-icons */}
        <PlusIcon size={24} />
        Wrong size
      </ActionButton>
      <StatusAlert>
        {/* expect-next-line: systomic/component-icons */}
        <TrashIcon />
        Wrong icon name
      </StatusAlert>
      <Chip size="lg">
        {/* expect-next-line: systomic/component-icons */}
        <Check size={16} />
        Needs 20px icon
      </Chip>
      <Chip size="xs">
        {/* expect-next-line: systomic/component-icons */}
        <Check size={16} />
        No icons allowed
      </Chip>
    </div>
  );
}
