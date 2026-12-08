export function ActivityFeed() {
  return (
    // expect-next-line: systomic/no-native-scrollbar
    <ol className="max-h-80 overflow-y-auto">
      <li>Invoice paid</li>
    </ol>
  );
}

export function CodeBlock({ code }: { code: string }) {
  return (
    // expect-next-line: systomic/no-native-scrollbar
    <pre style={{ overflowX: "auto" }}>{code}</pre>
  );
}
