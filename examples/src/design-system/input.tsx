/**
 * Text fields. Hidden and file inputs stay raw.
 * @systomic-replaces input except:hidden,file
 * @systomic-replaces textarea
 */
export function Input(props: { type?: string; name?: string; value?: string; placeholder?: string }) {
  return <input className="rounded-md focus-visible:ring-2" {...props} />;
}
