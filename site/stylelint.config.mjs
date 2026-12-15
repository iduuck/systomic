// Dogfood: the site's CSS, including <style> blocks in .astro files, against our own Stylelint preset.
export default {
  extends: ["../configs/stylelint.mjs"],
  overrides: [
    { files: ["**/*.astro"], customSyntax: "postcss-html" },
    {
      // Explanatory animations (fake cursors, taps, highlights) run slow on purpose so they can be followed.
      files: ["src/components/demos/**"],
      rules: { "systomic/animation-duration": null },
    },
    {
      // Demos are mockups of other apps' UIs (the "before" sides hardcode colors on purpose), and the logo is artwork.
      files: ["src/components/demos/**", "src/components/Logo.astro"],
      rules: { "systomic/prefer-semantic-colors": null },
    },
  ],
};
