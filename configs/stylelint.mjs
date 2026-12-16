// Stylelint preset: the CSS counterparts of the Oxlint rules.
// Usage: `export default { extends: ["systomic/configs/stylelint.mjs"] }`
import plugins from "../src/stylelint/index.ts";

export default {
  plugins,
  rules: {
    "systomic/focus-visible": true,
    "systomic/origin-aware-scale": true,
    "systomic/input-font-size": [true, { severity: "warning" }],
    "systomic/animation-duration": [true, { severity: "warning" }],
    "systomic/dropdown-scroll-padding": [true, { severity: "warning" }],
    "systomic/concentric-radius": [true, { severity: "warning" }],
    "systomic/hit-slop": [true, { severity: "warning" }],
    "systomic/letter-spacing": [true, { severity: "warning" }],
    "systomic/no-native-scrollbar": [true, { severity: "warning" }],
    "systomic/prefer-semantic-colors": [true, { severity: "warning" }],
    // Suggestions: never fail CI.
    "systomic/max-blur": [true, { severity: "warning" }],
    "systomic/prefer-dvh": [true, { severity: "warning" }],
    "systomic/prefer-transition": [true, { severity: "warning" }],
  },
};
