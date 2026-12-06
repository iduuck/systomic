import { useState } from "react";
import { Dialog } from "@base-ui/react/dialog";

type Item = { id: string; name: string };

export function Items({ items, error }: { items: Item[]; error: string | null }) {
  const [open, setOpen] = useState(false);
  const [selected, setSelected] = useState<Item | null>(null);
  return (
    <>
      {items.map((item) => (
        <button
          key={item.id}
          type="button"
          onClick={() => {
            setSelected(item);
            setOpen(true);
          }}
        >
          {item.name}
        </button>
      ))}
      {/* `selected` stays set while the dialog animates out and is cleared once it has closed. */}
      <Dialog.Root open={open} onOpenChange={setOpen} onOpenChangeComplete={(isOpen) => !isOpen && setSelected(null)}>
        <Dialog.Portal>
          <Dialog.Popup>
            {selected && <Dialog.Title>{selected.name}</Dialog.Title>}
            {error && <p>{error}</p>}
          </Dialog.Popup>
        </Dialog.Portal>
      </Dialog.Root>
    </>
  );
}
