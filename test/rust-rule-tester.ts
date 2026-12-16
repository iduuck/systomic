import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import path from "node:path";
import { beforeAll, describe, expect, it } from "vitest";

interface TestCaseObj {
  code: string;
  filename?: string;
  options?: unknown[];
  settings?: Record<string, unknown>;
  errors?: number | unknown[];
  output?: string | null;
}

type ValidCase = string | TestCaseObj;
type InvalidCase = TestCaseObj;

interface BatchResult {
  id: number;
  diagnostics: Array<{
    rule: string;
    line: number;
    column: number;
    message: string;
  }>;
  output: string | null;
}

const repoRoot = path.resolve(import.meta.dirname, "..");

function resolveRustBinary(): string {
  if (process.env.SYSTOMIC_BINARY) return process.env.SYSTOMIC_BINARY;
  const exe = process.platform === "win32" ? "systomic.exe" : "systomic";
  const release = path.join(repoRoot, "target/release", exe);
  if (existsSync(release)) return release;
  const debug = path.join(repoRoot, "target/debug", exe);
  if (existsSync(debug)) return debug;
  throw new Error(
    `Could not find compiled systomic Rust binary at ${release} or ${debug}. Run \`cargo build --release --bin systomic\` first.`,
  );
}

function normalizeValid(entry: ValidCase): TestCaseObj {
  return typeof entry === "string" ? { code: entry } : entry;
}

function summarizeCode(code: string): string {
  const oneLine = code.replace(/\s+/g, " ").trim();
  return oneLine.length > 72 ? `${oneLine.slice(0, 69)}...` : oneLine;
}

function runBatch(
  binary: string,
  cases: Array<{
    id: number;
    filename: string;
    code: string;
    rule: string;
    options: unknown;
    settings: unknown;
    fix: boolean;
  }>,
): Map<number, BatchResult> {
  if (cases.length === 0) return new Map();
  const stdout = execFileSync(binary, ["check-stdin"], {
    input: JSON.stringify({ cases }),
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  });
  const parsed = JSON.parse(stdout) as { results: BatchResult[] };
  return new Map(parsed.results.map((r) => [r.id, r]));
}

export const ruleTester = {
  run(
    suiteName: string,
    _rule: unknown,
    tests: { valid: ValidCase[]; invalid: InvalidCase[] },
  ) {
    const legacyRuleName = suiteName.split(" ")[0]!;
    const validCases = tests.valid.map(normalizeValid);
    const invalidCases = tests.invalid;

    describe(`[rust] ${suiteName}`, () => {
      let results = new Map<number, BatchResult>();

      beforeAll(() => {
        const binary = resolveRustBinary();
        const batch: Array<{
          id: number;
          filename: string;
          code: string;
          rule: string;
          options: unknown;
          settings: unknown;
          fix: boolean;
        }> = [];

        let id = 0;
        for (const tc of validCases) {
          batch.push({
            id: id++,
            filename: tc.filename ?? "test.tsx",
            code: tc.code,
            rule: legacyRuleName,
            options: tc.options?.[0] ?? {},
            settings: tc.settings ?? {},
            fix: false,
          });
        }
        for (const tc of invalidCases) {
          batch.push({
            id: id++,
            filename: tc.filename ?? "test.tsx",
            code: tc.code,
            rule: legacyRuleName,
            options: tc.options?.[0] ?? {},
            settings: tc.settings ?? {},
            fix: typeof tc.output === "string",
          });
        }

        results = runBatch(binary, batch);
      });

      if (validCases.length > 0) {
        describe("valid", () => {
          validCases.forEach((tc, idx) => {
            it(`#${idx + 1}: ${summarizeCode(tc.code)}`, () => {
              const res = results.get(idx);
              expect(res, "missing batch result").toBeDefined();
              expect(res!.diagnostics).toEqual([]);
            });
          });
        });
      }

      if (invalidCases.length > 0) {
        describe("invalid", () => {
          const offset = validCases.length;
          invalidCases.forEach((tc, idx) => {
            it(`#${idx + 1}: ${summarizeCode(tc.code)}`, () => {
              const res = results.get(offset + idx);
              expect(res, "missing batch result").toBeDefined();
              const expectedCount =
                typeof tc.errors === "number"
                  ? tc.errors
                  : Array.isArray(tc.errors)
                    ? tc.errors.length
                    : 1;
              expect(
                res!.diagnostics.length,
                `expected ${expectedCount} diagnostic(s), got ${res!.diagnostics.length}:\n${JSON.stringify(res!.diagnostics, null, 2)}`,
              ).toBe(expectedCount);

              if (typeof tc.output === "string") {
                expect(res!.output ?? tc.code).toBe(tc.output);
              }
            });
          });
        });
      }
    });
  },
};
