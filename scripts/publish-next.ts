// Publishes the packed Rust v1 packages in `dist-next/` to npm in dependency order:
// 1. All platform binary packages (`@systomic/*`)
// 2. The main `systomic` wrapper package (whose `optionalDependencies` reference the platform packages)
//
// Idempotent: skips any package@version that already exists on npm.
// Usage: node scripts/publish-next.ts [--tag next] [--dry-run]
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import { PLATFORM_TARGETS } from "./pack-next.ts";

const root = path.resolve(import.meta.dirname, "..");
const outRoot = path.join(root, "dist-next");

function parseArgs(argv: string[]) {
  let tag = "next";
  let dryRun = false;
  let provenance = process.env.GITHUB_ACTIONS === "true";
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--tag" && argv[i + 1]) tag = argv[++i]!;
    else if (arg === "--dry-run") dryRun = true;
    else if (arg === "--no-provenance") provenance = false;
  }
  return { tag, dryRun, provenance };
}

function alreadyPublished(name: string, version: string): boolean {
  const res = spawnSync("npm", ["view", `${name}@${version}`, "version", "--json"], { encoding: "utf8" });
  return res.status === 0 && res.stdout.trim().length > 0;
}

function publishDir(dir: string, tag: string, dryRun: boolean, provenance: boolean) {
  const pkgPath = path.join(dir, "package.json");
  if (!existsSync(pkgPath)) {
    throw new Error(`Missing package.json in ${dir}`);
  }
  const pkg = JSON.parse(readFileSync(pkgPath, "utf8")) as { name: string; version: string };

  if (!dryRun && alreadyPublished(pkg.name, pkg.version)) {
    console.log(`↷ ${pkg.name}@${pkg.version} is already on npm, skipping`);
    return;
  }

  const args = ["publish", "--access", "public", "--tag", tag];
  if (provenance) args.push("--provenance");
  if (dryRun) args.push("--dry-run");

  console.log(`${dryRun ? "[dry-run] " : ""}Publishing ${pkg.name}@${pkg.version} (tag: ${tag})`);
  execFileSync("npm", args, { cwd: dir, stdio: "inherit" });
}

const { tag, dryRun, provenance } = parseArgs(process.argv.slice(2));

for (const target of PLATFORM_TARGETS) {
  publishDir(path.join(outRoot, target.dirName), tag, dryRun, provenance);
}
publishDir(path.join(outRoot, "systomic"), tag, dryRun, provenance);
