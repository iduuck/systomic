// "What doesn't work" / "What works" come from examples/src/rules/<rule>/{invalid,valid}.*,
// the same files CI lints (scripts/check-examples.ts). The marks are real: the site runs Oxlint
// and Stylelint on the examples at build time and maps their diagnostics onto the snippets.
import { spawnSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import type { Flag } from "./code";
import { legacyToV1Id, ruleById } from "./rules";

function toV1RuleId(raw: string): string {
  const bare = raw.replace(/^systomic\//, "");
  return legacyToV1Id.get(bare) ?? bare;
}

// Astro runs from site/; the bundled module has no stable location of its own.
const root = path.resolve(process.cwd(), "..");
const rulesDir = path.join(root, "examples/src/rules");
const EXPECT = /expect-next-line:/;

interface RawDiagnostic {
  file: string; // relative to the repo root
  start: { line: number; column: number }; // 1-based line, 0-based column
  end: { line: number; column: number };
  severity: "error" | "warning";
  rule: string;
  message: string;
}

function oxlint(): RawDiagnostic[] {
  const result = spawnSync(
    path.join(root, "node_modules/.bin/oxlint"),
    ["-c", "examples/.oxlintrc.json", "examples/src/rules", "--format", "json"],
    { cwd: root, encoding: "utf8" },
  );
  if (!result.stdout) throw new Error(`oxlint produced no output:\n${result.stderr}`);
  const { diagnostics } = JSON.parse(result.stdout) as {
    diagnostics: {
      code: string;
      message: string;
      severity: string;
      filename: string;
      labels: { span: { offset: number; length: number } }[];
    }[];
  };
  return diagnostics.flatMap((d) => {
    const span = d.labels[0]?.span;
    if (!span) return [];
    // Spans are UTF-8 byte offsets.
    const bytes = readFileSync(path.join(root, d.filename));
    const before = bytes.subarray(0, span.offset).toString("utf8");
    const through = bytes.subarray(0, span.offset + span.length).toString("utf8");
    const pos = (text: string) => {
      const lines = text.split("\n");
      return { line: lines.length, column: lines.at(-1)!.length };
    };
    return [
      {
        file: d.filename,
        start: pos(before),
        end: pos(through),
        severity: d.severity === "error" ? "error" : "warning",
        rule: d.code.replace(/^(\w[\w-]*)\((.+)\)$/, "$1/$2"),
        message: d.message,
      },
    ];
  });
}

function stylelint(): RawDiagnostic[] {
  const result = spawnSync(
    path.join(root, "node_modules/.bin/stylelint"),
    ["--config", "examples/stylelint.config.mjs", "--formatter", "json", "examples/src/rules/**/*.css"],
    { cwd: root, encoding: "utf8" },
  );
  const output = (result.stderr || result.stdout).trim();
  if (!output.startsWith("[")) throw new Error(`stylelint produced no JSON output:\n${output}`);
  const files = JSON.parse(output) as {
    source: string;
    warnings: {
      line: number;
      column: number;
      endLine?: number;
      endColumn?: number;
      rule: string;
      severity: string;
      text: string;
    }[];
  }[];
  return files.flatMap((f) =>
    f.warnings.map((w) => ({
      file: path.relative(root, f.source),
      start: { line: w.line, column: w.column - 1 },
      end: { line: w.endLine ?? w.line, column: (w.endColumn ?? w.column + 1) - 1 },
      severity: w.severity === "error" ? ("error" as const) : ("warning" as const),
      rule: w.rule,
      message: w.text.replace(/\s*\([\w/-]+\)$/, ""),
    })),
  );
}

let cache: RawDiagnostic[] | undefined;
function diagnostics() {
  cache ??= [...oxlint(), ...stylelint()];
  return cache;
}

export interface Example {
  name: string;
  contents: string;
  flags: Flag[];
}

/** Drops the `expect-next-line` comments and moves the diagnostics to the remaining lines. */
function load(file: string): Example {
  const rel = path.relative(root, file);
  const lines = readFileSync(file, "utf8").split("\n");
  const newLine: number[] = []; // original line (1-based) to new line
  const kept: string[] = [];
  lines.forEach((text, i) => {
    if (EXPECT.test(text)) return;
    kept.push(text);
    newLine[i + 1] = kept.length;
  });
  const flags = diagnostics()
    .filter((d) => d.file === rel && newLine[d.start.line] && newLine[d.end.line])
    .map((d) => ({
      line: newLine[d.start.line]!,
      column: d.start.column,
      endLine: newLine[d.end.line]!,
      endColumn: d.end.column,
      severity: d.severity,
      rule: toV1RuleId(d.rule),
      message: d.message,
    }));
  // Name the file after the rule, so the header reads like a real file.
  return { name: path.basename(file), contents: kept.join("\n"), flags };
}

const ORDER = [".tsx", ".ts", ".jsx", ".js", ".css", ".scss"];

export function examplesFor(rule: string) {
  const folder = ruleById.get(rule)?.legacyId ?? rule;
  const dir = path.join(rulesDir, folder);
  if (!existsSync(dir)) return { invalid: [], valid: [] };
  const files = readdirSync(dir).sort((a, b) => ORDER.indexOf(path.extname(a)) - ORDER.indexOf(path.extname(b)));
  const pick = (kind: string) => files.filter((f) => f.startsWith(`${kind}.`)).map((f) => load(path.join(dir, f)));
  return { invalid: pick("invalid"), valid: pick("valid") };
}

export interface LinterGroup {
  id: "js" | "css";
  title: string;
  files: Example[];
}

/** Splits example files into JSX / TS and CSS / SCSS groups. */
export function byLinter(examples: Example[]): LinterGroup[] {
  const isCss = (e: Example) => /\.(css|scss)$/.test(e.name);
  const groups: LinterGroup[] = [
    { id: "js", title: "JSX / TS", files: examples.filter((e) => !isCss(e)) },
    { id: "css", title: "CSS / SCSS", files: examples.filter(isCss) },
  ];
  return groups.filter((g) => g.files.length > 0);
}
