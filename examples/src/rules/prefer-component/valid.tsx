import { Button } from "@/design-system/button";
import { Input } from "@/design-system/input";

function Link(props: { href: string; children?: unknown }) {
  return <span {...props} />;
}

function Trigger(props: { asChild?: boolean; render?: unknown; children?: unknown }) {
  return <span {...props} />;
}

export function Signup(props: { onSubmit: () => void; token: string }) {
  const Tag = "button";
  return (
    <form onSubmit={props.onSubmit}>
      <Input type="email" placeholder="you@example.com" />
      {/* `except:hidden,file` */}
      <input type="hidden" name="token" value={props.token} />
      <input type="file" />
      <Button>Sign up</Button>
      <Link href="/terms">Terms</Link>
      {/* Composition: prop values and `asChild` children. */}
      <Trigger render={<button />} />
      <Trigger asChild>
        <a href="/help">Help</a>
      </Trigger>
      {/* Dynamic tags aren't checked. */}
      <Tag />
    </form>
  );
}
