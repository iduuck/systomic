import { readFileSync, realpathSync, statSync } from "node:fs";
import path from "node:path";

/**
 * Conditions tried in `exports`, in order. `source` points workspace packages at their sources,
 * `types` at declaration files, which keep the `@systomic-allow` comments of published packages.
 */
export const DEFAULT_CONDITIONS = ["source", "types", "import", "module", "default", "require"];

interface PackageJson {
  exports?: unknown;
  source?: string;
  types?: string;
  typings?: string;
  module?: string;
  main?: string;
}

/** Split `@scope/name/sub/path` into package name and subpath (`./sub/path` or `.`). */
export function splitSpecifier(specifier: string): { name: string; subpath: string } | null {
  if (specifier.startsWith(".") || specifier.startsWith("/") || specifier.startsWith("node:")) return null;
  const parts = specifier.split("/");
  const count = specifier.startsWith("@") ? 2 : 1;
  if (parts.length < count || parts.slice(0, count).some((part) => !part)) return null;
  const rest = parts.slice(count).join("/");
  return { name: parts.slice(0, count).join("/"), subpath: rest ? `./${rest}` : "." };
}

const globCache = new Map<string, RegExp>();

function globToRegExp(glob: string): RegExp {
  let re = globCache.get(glob);
  if (!re) {
    re = new RegExp(`^${glob.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*")}$`);
    globCache.set(glob, re);
  }
  return re;
}

/** Whether `name` is in the `packages` allow-list (globs). No list means every package. */
export function followsPackage(name: string, packages: string[] | undefined): boolean {
  return !packages || packages.some((pattern) => globToRegExp(pattern).test(name));
}

const dirCache = new Map<string, string | null>();
const pkgJsonCache = new Map<string, PackageJson | null>();

/** Find `node_modules/<name>` from `fromDir` upwards. Symlinked workspace packages resolve to their real path. */
function findPackageDir(fromDir: string, name: string): string | null {
  const key = `${fromDir}\0${name}`;
  if (dirCache.has(key)) return dirCache.get(key) ?? null;
  const visited: string[] = [];
  let current = fromDir;
  let found: string | null = null;
  while (true) {
    const stepKey = `${current}\0${name}`;
    if (dirCache.has(stepKey)) {
      found = dirCache.get(stepKey) ?? null;
      break;
    }
    visited.push(stepKey);
    const candidate = path.join(current, "node_modules", name);
    try {
      if (statSync(path.join(candidate, "package.json")).isFile()) {
        found = realpathSync(candidate);
        break;
      }
    } catch {
      // keep walking up
    }
    const parent = path.dirname(current);
    if (parent === current) break;
    current = parent;
  }
  for (const stepKey of visited) dirCache.set(stepKey, found);
  return found;
}

function readPackageJson(dir: string): PackageJson | null {
  if (pkgJsonCache.has(dir)) return pkgJsonCache.get(dir) ?? null;
  let pkg: PackageJson | null = null;
  try {
    pkg = JSON.parse(readFileSync(path.join(dir, "package.json"), "utf8")) as PackageJson;
  } catch {
    pkg = null;
  }
  pkgJsonCache.set(dir, pkg);
  return pkg;
}

/** Turns a path from `package.json` into an existing file, or `null`. */
type Accept = (target: string) => string | null;

/**
 * Resolve one `exports` target with the given conditions. `*` in the target is replaced by `star`.
 * A condition whose file doesn't exist (for example `source` in a published package) falls through to the next one.
 */
function resolveTarget(target: unknown, conditions: string[], star: string | null, accept: Accept): string | null {
  if (typeof target === "string") return accept(star === null ? target : target.replaceAll("*", star));
  if (Array.isArray(target)) {
    for (const item of target) {
      const resolved = resolveTarget(item, conditions, star, accept);
      if (resolved) return resolved;
    }
    return null;
  }
  if (target && typeof target === "object") {
    const map = target as Record<string, unknown>;
    for (const condition of conditions) {
      if (condition in map) {
        const resolved = resolveTarget(map[condition], conditions, star, accept);
        if (resolved) return resolved;
      }
    }
  }
  return null;
}

/** Resolve a subpath through `exports`, including `./*` patterns. */
function resolveExports(exportsField: unknown, subpath: string, conditions: string[], accept: Accept): string | null {
  const isSubpathMap =
    exportsField !== null &&
    typeof exportsField === "object" &&
    !Array.isArray(exportsField) &&
    Object.keys(exportsField).some((key) => key.startsWith("."));
  if (!isSubpathMap) return subpath === "." ? resolveTarget(exportsField, conditions, null, accept) : null;

  const map = exportsField as Record<string, unknown>;
  if (subpath in map) return resolveTarget(map[subpath], conditions, null, accept);
  let best: { key: string; star: string } | null = null;
  for (const key of Object.keys(map)) {
    const index = key.indexOf("*");
    if (index === -1) continue;
    const prefix = key.slice(0, index);
    const suffix = key.slice(index + 1);
    if (!subpath.startsWith(prefix) || !subpath.endsWith(suffix) || subpath.length < key.length - 1) continue;
    if (!best || prefix.length > best.key.indexOf("*")) {
      best = { key, star: subpath.slice(prefix.length, subpath.length - suffix.length) };
    }
  }
  return best ? resolveTarget(map[best.key], conditions, best.star, accept) : null;
}

/**
 * Resolve a bare package import to a file. `toFile` adds extensions and checks the file exists.
 * Returns `null` for packages that aren't installed or don't export the subpath.
 */
export function resolvePackage(
  fromFile: string,
  specifier: string,
  toFile: (absolutePath: string) => string | null,
  conditions = DEFAULT_CONDITIONS,
): string | null {
  const parsed = splitSpecifier(specifier);
  if (!parsed) return null;
  const dir = findPackageDir(path.dirname(fromFile), parsed.name);
  if (!dir) return null;
  const pkg = readPackageJson(dir);
  if (!pkg) return null;
  const accept: Accept = (target) => toFile(path.resolve(dir, target));
  if (pkg.exports !== undefined) return resolveExports(pkg.exports, parsed.subpath, conditions, accept);
  if (parsed.subpath !== ".") return accept(parsed.subpath);
  for (const entry of [pkg.source, pkg.types, pkg.typings, pkg.module, pkg.main, "index"]) {
    const file = entry ? accept(entry) : null;
    if (file) return file;
  }
  return null;
}
