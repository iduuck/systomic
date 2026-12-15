import * as stylex from "@stylexjs/stylex";

export const colors = stylex.defineVars({ blue500: "#3b82f6", gray900: "#111827" });

const styles = stylex.create({
  title: {
    // expect-next-line: systomic/prefer-semantic-colors
    color: colors.gray900,
  },
});

export function UpgradeBanner() {
  return (
    <>
      {/* expect-next-line: systomic/prefer-semantic-colors systomic/prefer-semantic-colors */}
      <div className="rounded-xl bg-blue-500 p-4 text-white">Upgrade</div>
      {/* expect-next-line: systomic/prefer-semantic-colors */}
      <p className="text-(--color-gray-600)">Billed yearly</p>
      {/* expect-next-line: systomic/prefer-semantic-colors */}
      <div style={{ borderColor: "var(--color-gray-200)" }} />
      <h2 {...stylex.props(styles.title)}>Pro</h2>
    </>
  );
}
