/** Primary action. Its icons and label are sized by `iconSize`, not by call sites. */
/** @systomic-sealed */
export function SealedButton(props: { className?: string; iconSize?: string; iconClassName?: string; children?: unknown }) {
  // Styling its own insides here is fine.
  return <button className={`inline-flex [&_svg]:size-4 ${props.className ?? ""}`}>{props.children as never}</button>;
}

/**
 * A card with fixed padding on its sections.
 * @systomic-sealed
 */
export const SealedCard = (props: { className?: string; children?: unknown }) => <div className={props.className}>{props.children as never}</div>;

/**
 * Icons inside may be kept from shrinking, and resized.
 * @systomic-sealed except:[&_svg]:shrink-0,[&_svg]:size-*
 * @systomic-sealed except:*:min-w-0 except:[&>p]:truncate
 */
export function Tile(props: { className?: string; children?: unknown }) {
  return <div className={props.className}>{props.children as never}</div>;
}

/** Inner wrapper that also uses a sealed component inside its own file. */
export function SealedToolbar() {
  return <SealedButton className="[&_svg]:size-3">Save</SealedButton>;
}
