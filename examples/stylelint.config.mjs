export default {
  extends: ["../configs/stylelint.mjs"],
  overrides: [
    {
      // Scrollbars and palette colors only count in their own folder, as in examples/.oxlintrc.json.
      files: ["src/rules/**"],
      rules: { "systomic/no-native-scrollbar": null, "systomic/prefer-semantic-colors": null },
    },
    {
      files: ["src/rules/prefer-semantic-colors/**"],
      rules: { "systomic/prefer-semantic-colors": [true, { severity: "warning" }] },
    },
    {
      files: ["src/rules/no-native-scrollbar/**"],
      rules: { "systomic/no-native-scrollbar": [true, { severity: "warning" }] },
    },
  ],
};
