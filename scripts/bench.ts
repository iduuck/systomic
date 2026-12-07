import { execFileSync } from "node:child_process";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";

/**
 * Generates a realistic multi-file React/TypeScript app fixture (pages, UI components behind
 * barrel files, CSS modules, global stylesheets, simulated node_modules packages, and pure TS
 * modules) and runs `oxlint --debug=timings` with all systomic rules enabled.
 */

const root = path.resolve(import.meta.dirname, "..");
const oxlintBin = path.join(root, "node_modules", ".bin", "oxlint");
const pluginPath = path.join(root, "src", "index.ts");

function write(dir: string, rel: string, content: string) {
  const full = path.join(dir, rel);
  mkdirSync(path.dirname(full), { recursive: true });
  writeFileSync(full, content);
}

function buildFixture(dir: string) {
  write(
    dir,
    "package.json",
    JSON.stringify({
      name: "bench-app",
      private: true,
      type: "module",
      dependencies: {
        react: "19.0.0",
        "lucide-react": "0.500.0",
        "@radix-ui/react-dialog": "1.1.0",
        "@radix-ui/react-popover": "1.1.0",
        "@acme/design-system": "1.0.0",
      },
    }),
  );

  // Simulated node_modules packages with package.json exports and .d.ts files
  write(
    dir,
    "node_modules/lucide-react/package.json",
    JSON.stringify({
      name: "lucide-react",
      version: "0.500.0",
      exports: { ".": { types: "./dist/index.d.ts", import: "./dist/index.js" } },
    }),
  );
  const iconNames = ["Check", "X", "ChevronDown", "ChevronRight", "Plus", "Trash2", "Search", "Settings", "Bell", "User", "Edit", "Copy", "Filter", "Download", "Upload", "Calendar", "Clock", "Info", "AlertCircle", "Sparkles"];
  write(
    dir,
    "node_modules/lucide-react/dist/index.d.ts",
    iconNames.map((n) => `export declare function ${n}(props: { className?: string; size?: number }): JSX.Element;`).join("\n"),
  );

  write(
    dir,
    "node_modules/@radix-ui/react-dialog/package.json",
    JSON.stringify({
      name: "@radix-ui/react-dialog",
      version: "1.1.0",
      exports: { ".": { types: "./dist/index.d.ts", import: "./dist/index.js" } },
    }),
  );
  write(
    dir,
    "node_modules/@radix-ui/react-dialog/dist/index.d.ts",
    [
      "export declare function Root(props: { open?: boolean; onOpenChange?: (v: boolean) => void; children?: any }): JSX.Element;",
      "export declare function Trigger(props: { asChild?: boolean; children?: any }): JSX.Element;",
      "export declare function Portal(props: { children?: any }): JSX.Element;",
      "export declare function Overlay(props: { className?: string }): JSX.Element;",
      "export declare function Content(props: { className?: string; children?: any }): JSX.Element;",
      "export declare function Title(props: { children?: any }): JSX.Element;",
      "export declare function Close(props: { children?: any }): JSX.Element;",
    ].join("\n"),
  );

  write(
    dir,
    "node_modules/@radix-ui/react-popover/package.json",
    JSON.stringify({
      name: "@radix-ui/react-popover",
      version: "1.1.0",
      exports: { ".": { types: "./dist/index.d.ts", import: "./dist/index.js" } },
    }),
  );
  write(
    dir,
    "node_modules/@radix-ui/react-popover/dist/index.d.ts",
    [
      "export declare function Root(props: { open?: boolean; onOpenChange?: (v: boolean) => void; children?: any }): JSX.Element;",
      "export declare function Trigger(props: { children?: any }): JSX.Element;",
      "export declare function Content(props: { className?: string; children?: any }): JSX.Element;",
    ].join("\n"),
  );

  write(
    dir,
    "node_modules/@acme/design-system/package.json",
    JSON.stringify({
      name: "@acme/design-system",
      version: "1.0.0",
      exports: { ".": { types: "./dist/index.d.ts", import: "./dist/index.js" } },
    }),
  );
  write(
    dir,
    "node_modules/@acme/design-system/dist/index.d.ts",
    [
      "/** @systomic-allow className placement */",
      "export declare function DsButton(props: { className?: string; variant?: string; onClick?: () => void; children?: any }): JSX.Element;",
      "/** @systomic-parts DsCardHeader DsCardBody */",
      "export declare function DsCard(props: { className?: string; children?: any }): JSX.Element;",
      "export declare function DsCardHeader(props: { className?: string; children?: any }): JSX.Element;",
      "export declare function DsCardBody(props: { className?: string; children?: any }): JSX.Element;",
    ].join("\n"),
  );

  // Global stylesheets (typical Tailwind v4 + app CSS)
  const cssRules: string[] = [
    "@keyframes fadeIn { from { opacity: 0; } to { opacity: 1; } }",
    "@keyframes slideUp { from { transform: translateY(8px); opacity: 0; } to { transform: translateY(0); opacity: 1; } }",
    "@utility touch-hitbox { position: relative; &::before { content: ''; position: absolute; inset: -8px; } }",
  ];
  for (let i = 0; i < 60; i++) {
    cssRules.push(
      `.app-surface-${i} { border-radius: 12px; padding: 16px; transition: opacity 150ms ease; }`,
      `.app-surface-${i}:hover { opacity: 0.95; }`,
    );
  }
  write(dir, "src/styles/globals.css", cssRules.join("\n"));
  write(
    dir,
    "src/styles/components.css",
    [
      ".card-shell { border-radius: 16px; padding: 12px; background: white; }",
      ".card-shell:focus-visible { outline: 2px solid blue; }",
      ".popover-panel { animation: fadeIn 150ms ease-out; transform-origin: top left; }",
      ".metric-value { font-variant-numeric: tabular-nums; }",
    ].join("\n"),
  );

  // Shared utilities and types
  write(dir, "src/lib/cn.ts", `export function cn(...inputs: (string | boolean | undefined | null)[]): string { return inputs.filter(Boolean).join(" "); }\n`);
  write(
    dir,
    "src/types/models.ts",
    [
      "export interface MetricItem {",
      "  id: string;",
      "  label: string;",
      "  count: number;",
      "  amount: number;",
      "  delta: number;",
      "  updatedAt: string;",
      "}",
      "export interface UserRecord {",
      "  id: string;",
      "  name: string;",
      "  email: string;",
      "  age: number;",
      "  score: number;",
      "}",
    ].join("\n"),
  );

  // 25 UI components behind a barrel file (src/components/ui/index.ts)
  const uiExports: string[] = [];
  write(
    dir,
    "src/components/ui/dialog.tsx",
    [
      `import * as DialogPrimitive from "@radix-ui/react-dialog";`,
      `import { cn } from "@/lib/cn";`,
      `export const Dialog = DialogPrimitive.Root;`,
      `export const DialogTrigger = DialogPrimitive.Trigger;`,
      `export function DialogContent({ className, children }: { className?: string; children?: React.ReactNode }) {`,
      `  return (`,
      `    <DialogPrimitive.Portal>`,
      `      <DialogPrimitive.Overlay className="fixed inset-0 bg-black/50 duration-200" />`,
      `      <DialogPrimitive.Content className={cn("fixed left-1/2 top-1/2 rounded-xl p-6 bg-white duration-200 origin-center", className)}>`,
      `        {children}`,
      `      </DialogPrimitive.Content>`,
      `    </DialogPrimitive.Portal>`,
      `  );`,
      `}`,
    ].join("\n"),
  );
  uiExports.push(`export * from "./dialog";`);

  write(
    dir,
    "src/components/ui/popover.tsx",
    [
      `import * as PopoverPrimitive from "@radix-ui/react-popover";`,
      `import { cn } from "@/lib/cn";`,
      `export const Popover = PopoverPrimitive.Root;`,
      `export const PopoverTrigger = PopoverPrimitive.Trigger;`,
      `export function PopoverContent({ className, children }: { className?: string; children?: React.ReactNode }) {`,
      `  return <PopoverPrimitive.Content className={cn("rounded-lg p-3 bg-white shadow-md origin-top duration-150", className)}>{children}</PopoverPrimitive.Content>;`,
      `}`,
    ].join("\n"),
  );
  uiExports.push(`export * from "./popover";`);

  for (let i = 0; i < 24; i++) {
    const name = `UiWidget${i}`;
    write(
      dir,
      `src/components/ui/widget-${i}.tsx`,
      [
        `import { cn } from "@/lib/cn";`,
        `const baseStyles = "flex items-center gap-2 rounded-lg px-3 py-2 text-sm transition-colors duration-150";`,
        `/**`,
        ` * @systomic-allow className placement`,
        ` */`,
        `export function ${name}({ className, title, children }: { className?: string; title?: string; children?: React.ReactNode }) {`,
        `  return (`,
        `    <div className={cn(baseStyles, "bg-white border border-gray-200", className)}>`,
        `      {title && <span className="font-medium text-gray-900">{title}</span>}`,
        `      {children}`,
        `    </div>`,
        `  );`,
        `}`,
      ].join("\n"),
    );
    uiExports.push(`export * from "./widget-${i}";`);
  }
  write(dir, "src/components/ui/index.ts", uiExports.join("\n"));

  // 40 pure .ts files (non-JSX business logic, API clients, helpers)
  for (let i = 0; i < 40; i++) {
    const lines: string[] = [
      `import type { MetricItem, UserRecord } from "@/types/models";`,
      `export function computeService${i}(items: MetricItem[], users: UserRecord[], flag: boolean) {`,
      `  const now = Date.now();`,
      `  let total = 0;`,
      `  for (const item of items) {`,
      `    const val = flag ? item.amount * 1.1 : item.amount;`,
      `    if (val > 0 && item.count > 0) total += val / item.count;`,
      `  }`,
      `  const filtered = users.filter((u) => u.age > 18 && u.score > ${i});`,
      `  return { total, count: filtered.length, timestamp: now };`,
      `}`,
    ];
    for (let j = 0; j < 8; j++) {
      lines.push(
        `export function helper${i}_${j}(a: number, b: string, opts?: { enabled?: boolean; limit?: number }) {`,
        `  const enabled = opts?.enabled ?? false;`,
        `  const limit = opts?.limit ?? ${j + 10};`,
        `  return enabled && a < limit ? \`\${b}-\${a}\` : null;`,
        `}`,
      );
    }
    write(dir, `src/lib/service-${i}.ts`, lines.join("\n"));
  }

  // 100 realistic React feature pages with JSX, CSS modules, barrel imports, lucide icons, overlays, queries, tables, conditionals
  for (let i = 0; i < 100; i++) {
    const hasCssModule = i % 3 === 0;
    if (hasCssModule) {
      write(
        dir,
        `src/features/feature-${i}/page.module.css`,
        [
          `.panel { border-radius: 12px; padding: 16px; transition: transform 150ms ease; }`,
          `.panel:hover { transform: scale(1.01); }`,
          `.trigger { min-height: 44px; min-width: 44px; cursor: pointer; user-select: none; }`,
        ].join("\n"),
      );
    }

    const widgetA = `UiWidget${i % 24}`;
    const widgetB = `UiWidget${(i + 7) % 24}`;
    const iconA = iconNames[i % iconNames.length];
    const iconB = iconNames[(i + 5) % iconNames.length];

    write(
      dir,
      `src/features/feature-${i}/page.tsx`,
      [
        `import { useState, useMemo } from "react";`,
        `import { ${iconA}, ${iconB} } from "lucide-react";`,
        `import { DsButton, DsCard, DsCardHeader, DsCardBody } from "@acme/design-system";`,
        `import { Dialog, DialogTrigger, DialogContent, Popover, PopoverTrigger, PopoverContent, ${widgetA}, ${widgetB} } from "@/components/ui";`,
        `import { cn } from "@/lib/cn";`,
        `import type { MetricItem, UserRecord } from "@/types/models";`,
        hasCssModule ? `import styles from "./page.module.css";` : "",
        ``,
        `const rowClass = "flex items-center justify-between px-4 py-2 rounded-md hover:bg-gray-50 transition-colors duration-150";`,
        ``,
        `interface PageProps {`,
        `  items: MetricItem[];`,
        `  users: UserRecord[];`,
        `  isLoading?: boolean;`,
        `  showDetails?: boolean;`,
        `}`,
        ``,
        `export function FeaturePage${i}({ items, users, isLoading, showDetails }: PageProps) {`,
        `  const [open, setOpen] = useState(false);`,
        `  const [selected, setSelected] = useState<MetricItem | null>(null);`,
        `  const [query, setQuery] = useState("");`,
        `  const [copied, setCopied] = useState(false);`,
        ``,
        `  const filtered = useMemo(() => items.filter((it) => it.label.includes(query)), [items, query]);`,
        `  const totalAmount = useMemo(() => filtered.reduce((acc, it) => acc + it.amount, 0), [filtered]);`,
        ``,
        `  return (`,
        `    <div className={cn("min-h-dvh p-6 space-y-6 app-surface-${i % 60}", ${hasCssModule ? "styles.panel" : '""'})}>`,
        `      <header className="flex items-center justify-between gap-4">`,
        `        <h1 className="text-xl font-semibold text-gray-900">Feature ${i}</h1>`,
        `        <div className="flex items-center gap-2">`,
        `          <input`,
        `            type="search"`,
        `            value={query}`,
        `            onChange={(e) => setQuery(e.target.value)}`,
        `            className="h-10 rounded-lg border px-3 text-base focus-visible:outline-none focus-visible:ring-2"`,
        `            placeholder="Filter..."`,
        `          />`,
        `          <DsButton className="ml-2" onClick={() => setCopied((v) => !v)}>`,
        `            {copied ? <${iconA} className="size-4" /> : <${iconB} className="size-4" />}`,
        `            <span>Toggle</span>`,
        `          </DsButton>`,
        `          <Popover>`,
        `            <PopoverTrigger>`,
        `              <button type="button" className="min-h-11 min-w-11 px-3 rounded-lg cursor-pointer select-none focus-visible:ring-2">`,
        `                Options`,
        `              </button>`,
        `            </PopoverTrigger>`,
        `            <PopoverContent className="w-64 scroll-py-2">`,
        `              <div className="space-y-1">`,
        `                {showDetails && <p className="text-sm text-gray-600">Details enabled</p>}`,
        `                <button type="button" className="w-full text-left px-2 py-2 rounded cursor-pointer select-none focus-visible:ring-2">Action</button>`,
        `              </div>`,
        `            </PopoverContent>`,
        `          </Popover>`,
        `        </div>`,
        `      </header>`,
        ``,
        `      <DsCard className="p-4 rounded-2xl">`,
        `        <DsCardHeader>`,
        `          <div className="flex items-center justify-between">`,
        `            <span className="text-sm font-medium">Summary</span>`,
        `            <span className="tabular-nums font-semibold">{totalAmount.toFixed(2)}</span>`,
        `          </div>`,
        `        </DsCardHeader>`,
        `        <DsCardBody>`,
        `          <div className="grid grid-cols-3 gap-4">`,
        `            <${widgetA} className="mt-1" title="Metric A">`,
        `              <span className="tabular-nums text-lg">{filtered.length}</span>`,
        `            </${widgetA}>`,
        `            <${widgetB} className="mt-1" title="Metric B">`,
        `              <span className="tabular-nums text-lg">{users.length}</span>`,
        `            </${widgetB}>`,
        `            <div className="rounded-xl p-3 bg-gray-50">`,
        `              {isLoading ? (`,
        `                <div className="h-6 w-24 animate-pulse rounded bg-gray-200" />`,
        `              ) : (`,
        `                <span className="tabular-nums text-lg">{totalAmount}</span>`,
        `              )}`,
        `            </div>`,
        `          </div>`,
        `          <ul className="mt-4 divide-y">`,
        `            {filtered.map((item) => (`,
        `              <li key={item.id} className={rowClass} onClick={() => { setSelected(item); setOpen(true); }}>`,
        `                <span className="text-sm font-medium">{item.label}</span>`,
        `                <div className="flex items-center gap-4">`,
        `                  <span className="tabular-nums text-sm">{item.count}</span>`,
        `                  <span className="tabular-nums text-sm">{item.amount.toFixed(2)}</span>`,
        `                  {item.delta > 0 && <span className="tabular-nums text-xs text-green-600">+{item.delta}</span>}`,
        `                  {item.delta < 0 && <span className="tabular-nums text-xs text-red-600">{item.delta}</span>}`,
        `                </div>`,
        `              </li>`,
        `            ))}`,
        `          </ul>`,
        `        </DsCardBody>`,
        `      </DsCard>`,
        ``,
        `      <Dialog open={open} onOpenChange={(next) => setOpen(next)}>`,
        `        <DialogTrigger>`,
        `          <button type="button" className="min-h-11 px-4 rounded-lg cursor-pointer select-none focus-visible:ring-2">Open</button>`,
        `        </DialogTrigger>`,
        `        <DialogContent>`,
        `          <h2 className="text-lg font-semibold">{selected?.label ?? "Item"}</h2>`,
        `          <p className="text-sm text-gray-500 mt-2">Amount: <span className="tabular-nums">{selected?.amount ?? 0}</span></p>`,
        `          {showDetails ? <div className="mt-4 text-sm">Extra info</div> : null}`,
        `        </DialogContent>`,
        `      </Dialog>`,
        `    </div>`,
        `  );`,
        `}`,
      ].join("\n"),
    );
  }

  // Oxlint config with all 23 systomic rules + global stylesheets
  write(
    dir,
    ".oxlintrc.json",
    JSON.stringify(
      {
        jsPlugins: [pluginPath],
        settings: {
          systomic: {
            stylesheets: ["src/styles/*.css"],
          },
        },
        rules: {
          "systomic/animated-icon-swap": "warn",
          "systomic/animated-text-swap": "warn",
          "systomic/animation-duration": "warn",
          "systomic/component-overrides": "error",
          "systomic/concentric-radius": "warn",
          "systomic/dropdown-scroll-padding": "warn",
          "systomic/enforce-skeleton": "warn",
          "systomic/focus-visible": "error",
          "systomic/hit-slop": "warn",
          "systomic/input-font-size": "warn",
          "systomic/interactive-cursor": "warn",
          "systomic/interactive-select-none": "warn",
          "systomic/max-blur": "warn",
          "systomic/no-conditional-exit-content": "warn",
          "systomic/no-conditional-overlay": "error",
          "systomic/no-hardcoded-values": "warn",
          "systomic/origin-aware-scale": "error",
          "systomic/prefer-dvh": "warn",
          "systomic/prefer-temporal": "warn",
          "systomic/prefer-temporal-over-libraries": "warn",
          "systomic/prefer-transition": "warn",
          "systomic/required-parts": "error",
          "systomic/tabular-nums": "warn",
        },
      },
      null,
      2,
    ),
  );
}

interface RuleTiming {
  rule: string;
  ms: number;
  relative: string;
  calls: number;
}

function runOxlint(dir: string, threads?: number) {
  const args = ["--debug=timings", "--silent", "-c", path.join(dir, ".oxlintrc.json"), path.join(dir, "src")];
  if (threads) args.push(`--threads=${threads}`);
  const start = performance.now();
  let output = "";
  try {
    output = execFileSync(oxlintBin, args, { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
  } catch (err: any) {
    output = (err.stdout ?? "") + "\n" + (err.stderr ?? "");
  }
  const wallMs = performance.now() - start;

  const timings: RuleTiming[] = [];
  for (const line of output.split("\n")) {
    const m = /^(systomic\/\S+)\s+([\d.]+)\s+([\d.]+%)\s+(\d+)\s+js-plugin/.exec(line.trim());
    if (m) {
      timings.push({
        rule: m[1]!,
        ms: Number(m[2]),
        relative: m[3]!,
        calls: Number(m[4]),
      });
    }
  }
  const totalMatch = /JS plugin runtime:\s*\n\s*Total:\s*([\d.]+)ms\s*\n\s*Rule callbacks:\s*([\d.]+)ms\s*\n\s*Shared overhead:\s*([\d.]+)ms/.exec(output);
  const finishedMatch = /Finished in ([\d.]+)(ms|s) on (\d+) files/.exec(output);
  return {
    wallMs,
    finished: finishedMatch ? `${finishedMatch[1]}${finishedMatch[2]} on ${finishedMatch[3]} files` : "?",
    jsTotalMs: totalMatch ? Number(totalMatch[1]) : 0,
    ruleCallbacksMs: totalMatch ? Number(totalMatch[2]) : 0,
    sharedOverheadMs: totalMatch ? Number(totalMatch[3]) : 0,
    timings,
  };
}

const tmpDir = mkdtempSync(path.join(os.tmpdir(), "systomic-bench-"));
try {
  buildFixture(tmpDir);

  // Warmup + 3 measured runs (threads=1 for deterministic per-rule CPU timings, plus default threads for wall time)
  const runs = 3;
  const singleRuns = [];
  for (let i = 0; i < runs; i++) singleRuns.push(runOxlint(tmpDir, 1));
  const multiRun = runOxlint(tmpDir);

  const byRule = new Map<string, number[]>();
  const callsByRule = new Map<string, number>();
  for (const r of singleRuns) {
    for (const t of r.timings) {
      const arr = byRule.get(t.rule) ?? [];
      arr.push(t.ms);
      byRule.set(t.rule, arr);
      callsByRule.set(t.rule, t.calls);
    }
  }

  const median = (nums: number[]) => {
    const sorted = [...nums].sort((a, b) => a - b);
    return sorted[Math.floor(sorted.length / 2)] ?? 0;
  };

  const rows = [...byRule.entries()]
    .map(([rule, vals]) => ({ rule, ms: median(vals), calls: callsByRule.get(rule) ?? 0 }))
    .sort((a, b) => b.ms - a.ms);

  const sumRuleMs = rows.reduce((a, b) => a + b.ms, 0);

  console.log(`\n=== Systomic Rule Performance Benchmark (168 files, 23 rules) ===`);
  console.log(`Single-thread median (${runs} runs):`);
  console.log(`  Wall time:       ${median(singleRuns.map((r) => r.wallMs)).toFixed(1)} ms`);
  console.log(`  JS plugin total: ${median(singleRuns.map((r) => r.jsTotalMs)).toFixed(1)} ms`);
  console.log(`  Rule callbacks:  ${median(singleRuns.map((r) => r.ruleCallbacksMs)).toFixed(1)} ms`);
  console.log(`  Shared overhead: ${median(singleRuns.map((r) => r.sharedOverheadMs)).toFixed(1)} ms`);
  console.log(`Multi-thread (${multiRun.finished}):`);
  console.log(`  Wall time:       ${multiRun.wallMs.toFixed(1)} ms`);
  console.log(`  JS plugin total: ${multiRun.jsTotalMs.toFixed(1)} ms\n`);

  console.log(`${"Rule".padEnd(42)} ${"Median (ms)".padStart(12)} ${"Share".padStart(8)} ${"Calls".padStart(8)}`);
  console.log("-".repeat(74));
  for (const row of rows) {
    const share = sumRuleMs > 0 ? `${((row.ms / sumRuleMs) * 100).toFixed(1)}%` : "0.0%";
    console.log(`${row.rule.padEnd(42)} ${row.ms.toFixed(2).padStart(12)} ${share.padStart(8)} ${String(row.calls).padStart(8)}`);
  }
  console.log("-".repeat(74));
  console.log(`${"TOTAL (sum of rule callbacks)".padEnd(42)} ${sumRuleMs.toFixed(2).padStart(12)} ${"100.0%".padStart(8)}`);
} finally {
  rmSync(tmpDir, { recursive: true, force: true });
}
