import { useState } from "react";
import { Dialog } from "radix-ui";

type Item = { id: string; name: string };

export function Items({ items }: { items: Item[] }) {
  const [selected, setSelected] = useState<Item | null>(null);
  return (
    <>
      {items.map((item) => (
        <button key={item.id} type="button" onClick={() => setSelected(item)}>
          {item.name}
        </button>
      ))}
      <Dialog.Root open={selected !== null} onOpenChange={(open) => !open && setSelected(null)}>
        <Dialog.Portal>
          <Dialog.Content>
            {/* expect-next-line: systomic/no-conditional-exit-content */}
            {selected && <Dialog.Title>{selected.name}</Dialog.Title>}
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    </>
  );
}

export function Rename({ item }: { item: Item }) {
  const [open, setOpen] = useState(false);
  const [draft, setDraft] = useState<string | null>(null);
  const close = () => {
    setOpen(false);
    setDraft(null);
  };
  return (
    <Dialog.Root open={open} onOpenChange={setOpen}>
      <Dialog.Trigger onClick={() => setDraft(item.name)}>Rename</Dialog.Trigger>
      <Dialog.Content>
        {/* expect-next-line: systomic/no-conditional-exit-content */}
        {draft !== null && <input value={draft} onChange={(event) => setDraft(event.target.value)} />}
        <button type="button" onClick={close}>
          Cancel
        </button>
      </Dialog.Content>
    </Dialog.Root>
  );
}
