import * as stylex from "@stylexjs/stylex";

// The palette is mapped to semantic tokens once, in the theme.
const palette = stylex.defineVars({ blue500: "#3b82f6", gray900: "#111827" });
export const colors = stylex.defineVars({ primary: palette.blue500, foreground: palette.gray900 });

const styles = stylex.create({
  title: { color: colors.foreground },
});

export function UpgradeBanner() {
  return (
    <>
      <div className="rounded-xl bg-primary p-4 text-primary-foreground">Upgrade</div>
      <p className="text-muted-foreground">Billed yearly</p>
      <div style={{ borderColor: "var(--color-border)" }} />
      <h2 {...stylex.props(styles.title)}>Pro</h2>
    </>
  );
}
