export default {
  extends: ["../configs/stylelint.mjs"],
  overrides: [
    {
      // Scrollbars only count in their own folder, as in examples/.oxlintrc.json.
      files: ["src/rules/**"],
      rules: { "systomic/no-native-scrollbar": null },
    },
    {
      files: ["src/rules/no-native-scrollbar/**"],
      rules: { "systomic/no-native-scrollbar": [true, { severity: "warning" }] },
    },
  ],
};
