// Publishes an alpha of the next version to npm. Run by the Release workflow on every push to main that has
// pending changesets, i.e. while the "Version Packages" PR is open.
//
// The version is the one the pending changesets lead to, with an `-alpha.<n>` suffix: 0.4.0-alpha.0, 0.4.0-alpha.1, …
// <n> continues from the alphas of that version already on npm. The bump only lives in this CI checkout: nothing is
// committed or tagged, so the "Version Packages" PR and the stable release stay as they are.
import { execFileSync, spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "..");
const packageJsonPath = path.join(root, "package.json");
const pkg = JSON.parse(readFileSync(packageJsonPath, "utf8")) as { name: string; version: string };

const pending = readdirSync(path.join(root, ".changeset")).filter((file) => file.endsWith(".md") && file !== "README.md");
if (pending.length === 0) {
  console.log("No pending changesets, no prerelease.");
  process.exit(0);
}

const run = (command: string, args: string[], cwd = root) => execFileSync(command, args, { cwd, stdio: "inherit" });

// The version the pending changesets lead to, as `changeset version` would compute it.
const statusFile = path.join(mkdtempSync(path.join(tmpdir(), "systomic-")), "status.json");
run("pnpm", ["changeset", "status", `--output=${statusFile}`]);
const status = JSON.parse(readFileSync(statusFile, "utf8")) as { releases: { name: string; newVersion: string }[] };
const next = status.releases.find((release) => release.name === pkg.name)?.newVersion;
if (!next) {
  console.log(`The pending changesets don't release ${pkg.name}, no prerelease.`);
  process.exit(0);
}

// npm prints a string for a single version, an array for several, and fails (E404) for an unknown package.
const view = spawnSync("npm", ["view", pkg.name, "versions", "--json"], { encoding: "utf8" });
const versions: string[] = view.status === 0 ? [JSON.parse(view.stdout)].flat() : [];
if (view.status !== 0 && !view.stdout.includes("E404")) throw new Error(`npm view ${pkg.name} failed:\n${view.stderr}`);
const prefix = `${next}-alpha.`;
const taken = versions
  .filter((version) => version.startsWith(prefix))
  .map((version) => Number(version.slice(prefix.length)))
  .filter(Number.isInteger);
const version = `${prefix}${taken.length === 0 ? 0 : Math.max(...taken) + 1}`;

writeFileSync(packageJsonPath, `${JSON.stringify({ ...pkg, version }, null, 2)}\n`);
console.log(`Publishing ${pkg.name}@${version}`);

run("pnpm", ["build"]);
run("pnpm", ["smoke:package"]);
// Alphas go to `next` like every prerelease (see scripts/release.ts), so `npm install systomic` stays on stable.
run("npm", ["publish", "--access", "public", "--tag", "next"], path.join(root, "dist"));
