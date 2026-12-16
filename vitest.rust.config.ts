import path from "node:path";
import { defineConfig } from "vitest/config";

const root = import.meta.dirname;

export default defineConfig({
  resolve: {
    alias: [
      {
        find: /^\.\/rule-tester\.ts$/,
        replacement: path.join(root, "test/rust-rule-tester.ts"),
      },
      {
        find: /^stylelint$/,
        replacement: path.join(root, "test/rust-stylelint-shim.ts"),
      },
    ],
  },
  test: {
    include: ["test/*.test.ts"],
    exclude: [
      "test/classes.test.ts",
      "test/css-index.test.ts",
      "test/packages.test.ts",
      "test/site-worker.test.ts",
      "test/smoke.test.ts",
    ],
  },
});
