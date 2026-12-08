import { ScrollArea } from "@base-ui/react/scroll-area";

export function ActivityFeed() {
  return (
    <ol className="max-h-80 overflow-y-auto scrollbar-thin">
      <li>Invoice paid</li>
    </ol>
  );
}

export function CodeBlock({ code }: { code: string }) {
  return <pre style={{ overflowX: "auto", scrollbarWidth: "thin" }}>{code}</pre>;
}

/** A scroll area draws its own scrollbar. */
export function Members() {
  return (
    <ScrollArea.Root>
      <ScrollArea.Viewport className="max-h-80">
        <ScrollArea.Content>…</ScrollArea.Content>
      </ScrollArea.Viewport>
      <ScrollArea.Scrollbar>
        <ScrollArea.Thumb />
      </ScrollArea.Scrollbar>
    </ScrollArea.Root>
  );
}
