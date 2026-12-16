import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import path from "node:path";

interface StylelintLintOptions {
  code?: string;
  config?: {
    rules?: Record<string, unknown>;
  };
  fix?: boolean;
  customSyntax?: unknown;
}

interface RustDiagnostic {
  rule: string;
  severity: "error" | "warn" | "off";
  line: number;
  column: number;
  message: string;
}

interface BatchResponse {
  results: Array<{
    id: number;
    diagnostics: RustDiagnostic[];
    output: string | null;
  }>;
}

const CANONICAL_TO_LEGACY: Record<string, string> = {
  "prefer-focus-visible": "focus-visible",
  "require-origin-aware-scale": "origin-aware-scale",
  "min-input-font-size": "input-font-size",
  "max-animation-duration": "animation-duration",
  "require-dropdown-scroll-padding": "dropdown-scroll-padding",
  "require-concentric-radius": "concentric-radius",
  "min-hit-area": "hit-slop",
  "letter-spacing": "letter-spacing",
  "no-native-scrollbar": "no-native-scrollbar",
  "prefer-semantic-colors": "prefer-semantic-colors",
  "max-blur": "max-blur",
  "prefer-dvh": "prefer-dvh",
  "prefer-transition": "prefer-transition",
  "interactive-cursor": "interactive-cursor",
  "require-interactive-select-none": "interactive-select-none",
};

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

function parseStylelintRules(
  rawRules: Record<string, unknown> | undefined,
): Record<string, { severity: string; options: Record<string, unknown> }> {
  const out: Record<string, { severity: string; options: Record<string, unknown> }> = {};
  if (!rawRules) return out;
  for (const [name, setting] of Object.entries(rawRules)) {
    if (setting === null || setting === false || setting === undefined) {
      continue;
    }
    if (setting === true) {
      out[name] = { severity: "error", options: {} };
      continue;
    }
    if (Array.isArray(setting)) {
      const [primary, secondary] = setting;
      if (!primary) continue;
      const opts =
        secondary && typeof secondary === "object"
          ? { ...(secondary as Record<string, unknown>) }
          : {};
      const severity =
        typeof opts.severity === "string" ? opts.severity : "error";
      delete opts.severity;
      out[name] = { severity, options: opts };
    }
  }
  return out;
}

async function lint(options: StylelintLintOptions) {
  const binary = resolveRustBinary();
  const code = options.code ?? "";
  const filename = options.customSyntax ? "test.scss" : "test.css";
  const rules = parseStylelintRules(options.config?.rules);
  const fix = Boolean(options.fix);

  const stdout = execFileSync(binary, ["check-stdin"], {
    input: JSON.stringify({
      cases: [{ id: 0, filename, code, rules, fix }],
    }),
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  });

  const parsed = JSON.parse(stdout) as BatchResponse;
  const res = parsed.results[0];
  const warnings = (res?.diagnostics ?? []).map((d) => {
    const legacy = CANONICAL_TO_LEGACY[d.rule] ?? d.rule;
    const rule = `systomic/${legacy}`;
    const severity = d.severity === "warn" ? "warning" : "error";
    return {
      line: d.line,
      column: d.column,
      rule,
      severity,
      text: `${d.message} (${rule})`,
    };
  });

  // Stylelint's `animation-duration` visits `walkDecls` before `walkAtRules("apply")`,
  // whereas Rust sorts diagnostics strictly in source order. Match Stylelint's order here
  // so `test/stylelint.test.ts` runs completely unmodified.
  warnings.sort((a, b) => {
    const aAfter = a.rule === "systomic/animation-duration" && a.text.startsWith("`@apply ") ? 1 : 0;
    const bAfter = b.rule === "systomic/animation-duration" && b.text.startsWith("`@apply ") ? 1 : 0;
    return aAfter - bAfter;
  });

  return {
    code: res?.output ?? code,
    results: [{ warnings }],
  };
}

export default {
  lint,
  createPlugin: (_ruleName: string, rule: unknown) => rule,
  utils: {
    report: () => {},
    ruleMessages: (_ruleName: string, messages: Record<string, unknown>) => messages,
    validateOptions: () => true,
  },
};
