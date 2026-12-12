/**
 * @systomic-allow className placement
 * @systomic-replaces input except:hidden,file
 * @systomic-replaces textarea
 */
export function Input(props: { type?: string }) {
  return <input {...props} />;
}
