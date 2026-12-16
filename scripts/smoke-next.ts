// End-to-end smoke test for the standalone Rust `systomic` npm wrapper + host binary package.
// Packs `dist-next/systomic` and the current host's `dist-next/<target>`, installs both tarballs into
// a throwaway project via `npm install`, and runs the real `systomic` CLI through `node_modules/.bin/systomic`.
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { detectHostTarget } from "./pack-next.ts";

const root = path.resolve(import.meta.dirname, "..");
const outRoot = path.join(root, "dist-next");
const host = detectHostTarget();
const mainDir = path.join(outRoot, "systomic");
const platformDir = path.join(outRoot, host.dirName);

if (!existsSync(path.join(mainDir, "package.json"))) {
  throw new Error("dist-next/systomic is missing — run `pnpm build:next` first");
}
if (!existsSync(path.join(platformDir, "package.json"))) {
  throw new Error(`dist-next/${host.dirName} is missing — build the release binary for ${host.triple} first`);
}

const project = mkdtempSync(path.join(tmpdir(), "systomic-next-smoke-"));
const systomicBin = path.join(project, "node_modules/.bin", process.platform === "win32" ? "systomic.cmd" : "systomic");

const run = (args: string[]) =>
  spawnSync(systomicBin, args, {
    cwd: project,
    encoding: "utf8",
    shell: process.platform === "win32",
  });

try {
  execFileSync("npm", ["pack", platformDir, "--pack-destination", project], { stdio: "ignore" });
  execFileSync("npm", ["pack", mainDir, "--pack-destination", project], { stdio: "ignore" });

  const tarballs = readdirSync(project).filter((f) => f.endsWith(".tgz")).sort();
  if (tarballs.length !== 2) {
    throw new Error(`Expected 2 tarballs, got: ${tarballs.join(", ")}`);
  }

  writeFileSync(path.join(project, "package.json"), JSON.stringify({ name: "smoke-next", private: true, type: "module" }));
  execFileSync(
    "npm",
    ["install", "--no-audit", "--no-fund", ...tarballs.map((t) => `./${t}`)],
    { cwd: project, stdio: "ignore" },
  );

  // 1. --version
  const ver = run(["--version"]);
  if (ver.status !== 0 || !ver.stdout.includes("systomic")) {
    throw new Error(`--version failed (status ${ver.status}):\n${ver.stdout}\n${ver.stderr}`);
  }
  console.log(`✓ version: ${ver.stdout.trim()}`);

  // 2. rules --json -> all 29 implemented
  const rulesRes = run(["rules", "--json"]);
  if (rulesRes.status !== 0) {
    throw new Error(`rules --json failed:\n${rulesRes.stderr}`);
  }
  const rules = JSON.parse(rulesRes.stdout) as { name: string; status: string }[];
  const implemented = rules.filter((r) => r.status === "implemented").length;
  if (rules.length !== 29 || implemented !== 29) {
    throw new Error(`Expected 29/29 implemented rules, got ${implemented}/${rules.length}`);
  }
  console.log(`✓ rules: ${implemented}/${rules.length} implemented`);

  // 3. check JS + CSS
  writeFileSync(
    path.join(project, "systomic.json"),
    JSON.stringify({ extends: ["recommended", "suggestions"] }, null, 2),
  );
  writeFileSync(
    path.join(project, "button.tsx"),
    `export const Button = () => <button className="focus:ring-2 h-screen">Save</button>;\n`,
  );
  writeFileSync(path.join(project, "button.css"), `.button:focus { outline: 2px solid; }\n`);

  const checkRes = run(["check", "button.tsx", "button.css"]);
  const checkOut = `${checkRes.stdout}${checkRes.stderr}`;
  if (checkRes.status !== 1) {
    throw new Error(`Expected exit code 1 on violations, got ${checkRes.status}:\n${checkOut}`);
  }
  for (const expected of ["prefer-focus-visible", "prefer-dvh"]) {
    if (!checkOut.includes(expected)) {
      throw new Error(`Expected diagnostic for ${expected}, got:\n${checkOut}`);
    }
  }
  console.log("✓ check: caught JS + CSS diagnostics (prefer-focus-visible, prefer-dvh)");

  // 4. check --fix
  const fixRes = run(["check", "--fix", "button.tsx", "button.css"]);
  if (fixRes.status !== 0) {
    throw new Error(`Expected exit code 0 after --fix (only warnings left), got ${fixRes.status}:\n${fixRes.stdout}\n${fixRes.stderr}`);
  }
  const fixedTsx = readFileSync(path.join(project, "button.tsx"), "utf8");
  const fixedCss = readFileSync(path.join(project, "button.css"), "utf8");
  if (!fixedTsx.includes("focus-visible:ring-2") || !fixedCss.includes(".button:focus-visible")) {
    throw new Error(`Autofix did not update JS/CSS:\n${fixedTsx}\n${fixedCss}`);
  }
  console.log("✓ check --fix: autofixed both JS and CSS");

  // 5. migrate --dry-run
  writeFileSync(
    path.join(project, ".oxlintrc.json"),
    JSON.stringify({
      extends: ["./node_modules/systomic/configs/recommended.json"],
      rules: { "systomic/focus-visible": "error", "systomic/hit-slop": "warn" },
    }),
  );
  const migRes = run(["migrate", "--dry-run"]);
  if (migRes.status !== 0 || !migRes.stdout.includes("prefer-focus-visible") || !migRes.stdout.includes("min-hit-area")) {
    throw new Error(`migrate --dry-run failed:\n${migRes.stdout}\n${migRes.stderr}`);
  }
  console.log("✓ migrate --dry-run: mapped legacy rules to v1 names");
} finally {
  rmSync(project, { recursive: true, force: true });
}
