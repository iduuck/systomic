export function Eyebrow() {
  // expect-next-line: systomic/letter-spacing
  return <span className="text-xs uppercase tracking-wider">Changelog</span>;
}

export function TightHeading() {
  // expect-next-line: systomic/letter-spacing
  return <h1 className="text-4xl tracking-tighter">Release notes</h1>;
}

export function InlineLabel() {
  // expect-next-line: systomic/letter-spacing
  return <span style={{ letterSpacing: "0.08rem" }}>Beta</span>;
}
