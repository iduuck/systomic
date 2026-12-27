import { existsSync, readFileSync, statSync } from "node:fs";
import path from "node:path";
import type { ESTree } from "@oxlint/plugins";
import { parseSync } from "oxc-parser";
import { followsPackage, resolvePackage, splitSpecifier } from "./packages.ts";

const EXTENSIONS = [".tsx", ".ts", ".d.ts", ".jsx", ".js", ".mts", ".d.mts", ".mjs"];
/** For a `.js` path, try the source / declaration file next to it first. */
const TS_SIBLINGS = [".tsx", ".ts", ".d.ts", ".mts", ".d.mts"];
const JS_EXTENSION = /\.(m|c)?jsx?$/;
const MAX_DEPTH = 8;

interface CommentLike {
  type: string;
  value: string;
  start?: number;
  end?: number;
  range?: [number, number];
}

export interface ParsedModule {
  file: string;
  text: string;
  program: ESTree.Program;
  comments: readonly CommentLike[];
}

export interface ResolveSettings {
  /** Import alias prefix to folder relative to the package root. Default `{ "@/": "src/" }`. */
  alias?: Record<string, string>;
  /** Packages (globs) whose components are checked. Default: every installed package. */
  packages?: string[];
  /** `exports` conditions, in order. Default `["source", "types", "import", "module", "default", "require"]`. */
  conditions?: string[];
}

const moduleCache = new Map<string, { mtimeMs: number; checkedAt: number; module: ParsedModule | null }>();
const STAT_TTL_MS = 200;
const RESOLVE_TTL_MS = 500;
const PARSEABLE_FILE = /\.(m|c)?[jt]sx?$/;

/** Bumped whenever a cached module is reloaded after changing on disk, invalidating cross-file derived caches. */
let moduleEpoch = 0;

export function currentModuleEpoch(): number {
  return moduleEpoch;
}

export function loadModule(file: string): ParsedModule | null {
  if (!PARSEABLE_FILE.test(file)) return null;
  const cached = moduleCache.get(file);
  const now = Date.now();
  if (cached && now - cached.checkedAt < STAT_TTL_MS) return cached.module;
  let mtimeMs: number;
  try {
    mtimeMs = statSync(file).mtimeMs;
  } catch {
    if (cached) {
      moduleCache.delete(file);
      moduleEpoch++;
    }
    return null;
  }
  if (cached && cached.mtimeMs === mtimeMs) {
    cached.checkedAt = now;
    return cached.module;
  }
  let module: ParsedModule | null = null;
  try {
    const text = readFileSync(file, "utf8");
    const result = parseSync(file, text);
    module = { file, text, program: result.program as unknown as ESTree.Program, comments: result.comments };
  } catch {
    module = null;
  }
  if (cached) moduleEpoch++;
  moduleCache.set(file, { mtimeMs, checkedAt: now, module });
  return module;
}

const rootCache = new Map<string, string>();
const extensionCache = new Map<string, { value: string | null; checkedAt: number }>();
const resolveImportCache = new Map<string, { value: string | null; checkedAt: number }>();
const settingsKeyCache = new WeakMap<ResolveSettings, string>();

export function settingsKey(settings: ResolveSettings): string {
  let key = settingsKeyCache.get(settings);
  if (key !== undefined) return key;
  // Preserve alias order: resolveImport matches prefixes in insertion order.
  const alias = settings.alias ? Object.entries(settings.alias) : null;
  const packages = settings.packages ?? null;
  const conditions = settings.conditions ?? null;
  key = JSON.stringify([alias, packages, conditions]);
  settingsKeyCache.set(settings, key);
  return key;
}

/** Nearest folder with a `package.json`, starting at `dir`. */
export function packageRoot(dir: string): string {
  const cached = rootCache.get(dir);
  if (cached) return cached;
  const visited: string[] = [];
  let current = dir;
  while (true) {
    const hit = rootCache.get(current);
    if (hit) {
      current = hit;
      break;
    }
    visited.push(current);
    if (existsSync(path.join(current, "package.json"))) break;
    const parent = path.dirname(current);
    if (parent === current) {
      current = dir;
      break;
    }
    current = parent;
  }
  for (const step of visited) rootCache.set(step, current);
  return current;
}

function withExtension(base: string): string | null {
  const now = Date.now();
  const hit = extensionCache.get(base);
  if (hit && now - hit.checkedAt < RESOLVE_TTL_MS) return hit.value;
  const stem = base.replace(JS_EXTENSION, "");
  const candidates = [
    ...(stem !== base ? TS_SIBLINGS.map((ext) => stem + ext) : []),
    base,
    ...EXTENSIONS.map((ext) => base + ext),
    ...EXTENSIONS.map((ext) => path.join(base, `index${ext}`)),
  ];
  let found: string | null = null;
  for (const candidate of candidates) {
    try {
      if (statSync(candidate).isFile()) {
        found = candidate;
        break;
      }
    } catch {
      // try next
    }
  }
  extensionCache.set(base, { value: found, checkedAt: now });
  return found;
}

/** Resolve a relative, aliased or package import to a file. */
export function resolveImport(fromFile: string, specifier: string, settings: ResolveSettings): string | null {
  const dir = path.dirname(fromFile);
  const now = Date.now();
  if (specifier.startsWith("./") || specifier.startsWith("../")) {
    const key = `rel\0${dir}\0${specifier}`;
    const hit = resolveImportCache.get(key);
    if (hit && now - hit.checkedAt < RESOLVE_TTL_MS) return hit.value;
    const resolved = withExtension(path.resolve(dir, specifier));
    resolveImportCache.set(key, { value: resolved, checkedAt: now });
    return resolved;
  }
  const alias = settings.alias ?? { "@/": "src/" };
  for (const [prefix, target] of Object.entries(alias)) {
    if (specifier.startsWith(prefix)) {
      const root = packageRoot(dir);
      const key = `alias\0${root}\0${specifier}\0${settingsKey(settings)}`;
      const hit = resolveImportCache.get(key);
      if (hit && now - hit.checkedAt < RESOLVE_TTL_MS) return hit.value;
      const resolved = withExtension(path.resolve(root, target, specifier.slice(prefix.length)));
      resolveImportCache.set(key, { value: resolved, checkedAt: now });
      return resolved;
    }
  }
  // Include importing directory so nested node_modules under the same package root resolve independently.
  const key = `pkg\0${dir}\0${specifier}\0${settingsKey(settings)}`;
  const hit = resolveImportCache.get(key);
  if (hit && now - hit.checkedAt < RESOLVE_TTL_MS) return hit.value;
  let resolved: string | null = null;
  const parsed = splitSpecifier(specifier);
  if (parsed && followsPackage(parsed.name, settings.packages)) {
    resolved = resolvePackage(fromFile, specifier, withExtension, settings.conditions);
  }
  resolveImportCache.set(key, { value: resolved, checkedAt: now });
  return resolved;
}

type Statement = ESTree.Program["body"][number];

/** A top-level declaration found in some module. */
export interface Found {
  module: ParsedModule;
  /** The declaration: function, class, variable declarator, interface or type alias. */
  node: ESTree.Node;
  /** Offsets where a leading comment may describe the declaration, most specific first. */
  anchors: number[];
}

function declarationOf(statement: Statement): ESTree.Node | null {
  if (statement.type === "ExportNamedDeclaration" || statement.type === "ExportDefaultDeclaration") {
    return (statement.declaration as ESTree.Node | null) ?? null;
  }
  return statement as ESTree.Node;
}

/** Collect all names declared by a declaration statement. */
function collectDeclared(node: ESTree.Node, out: Array<{ name: string; node: ESTree.Node }>) {
  switch (node.type) {
    case "FunctionDeclaration":
    case "TSDeclareFunction":
    case "ClassDeclaration":
    case "TSInterfaceDeclaration":
    case "TSTypeAliasDeclaration":
    case "TSEnumDeclaration":
      if (node.id?.name) out.push({ name: node.id.name, node });
      break;
    case "VariableDeclaration":
      for (const declarator of node.declarations) {
        if (declarator.id.type === "Identifier") out.push({ name: declarator.id.name, node: declarator });
      }
      break;
    default:
      break;
  }
}

function exportedName(node: ESTree.ModuleExportName): string {
  return node.type === "Identifier" ? node.name : String(node.value);
}

type ExportEntry =
  | { kind: "found"; found: Found }
  | { kind: "reexport"; source: string; imported: string }
  | { kind: "local"; local: string; anchor?: number };

interface ModuleIndex {
  locals: Map<string, Found>;
  imports: Map<string, { source: string; imported: string }>;
  exports: Map<string, ExportEntry>;
  starSources: string[];
}

const moduleIndexCache = new WeakMap<ParsedModule, ModuleIndex>();
const exportResultCache = new WeakMap<ParsedModule, Map<string, Found | null>>();
const declarationResultCache = new WeakMap<ParsedModule, Map<string, Found | null>>();

function indexOf(module: ParsedModule): ModuleIndex {
  let idx = moduleIndexCache.get(module);
  if (idx) return idx;
  const locals = new Map<string, Found>();
  const imports = new Map<string, { source: string; imported: string }>();
  const exports = new Map<string, ExportEntry>();
  const starSources: string[] = [];
  const decls: Array<{ name: string; node: ESTree.Node }> = [];

  for (const statement of module.program.body) {
    if (statement.type === "ImportDeclaration") {
      const source = statement.source.value;
      for (const specifier of statement.specifiers) {
        if (specifier.type === "ImportNamespaceSpecifier") continue;
        const imported = specifier.type === "ImportDefaultSpecifier" ? "default" : exportedName(specifier.imported);
        if (!imports.has(specifier.local.name)) imports.set(specifier.local.name, { source, imported });
      }
      continue;
    }

    const declaration = declarationOf(statement);
    if (declaration) {
      decls.length = 0;
      collectDeclared(declaration, decls);
      for (const item of decls) {
        if (!locals.has(item.name)) locals.set(item.name, { module, node: item.node, anchors: [statement.start] });
      }
    }

    if (statement.type === "ExportDefaultDeclaration") {
      if (!exports.has("default")) {
        const decl = statement.declaration as ESTree.Node;
        if (decl.type === "Identifier") {
          exports.set("default", { kind: "local", local: decl.name, anchor: statement.start });
        } else {
          exports.set("default", { kind: "found", found: { module, node: decl, anchors: [statement.start] } });
        }
      }
    } else if (statement.type === "ExportNamedDeclaration") {
      if (statement.declaration) {
        decls.length = 0;
        collectDeclared(statement.declaration as ESTree.Node, decls);
        for (const item of decls) {
          if (!exports.has(item.name)) {
            exports.set(item.name, { kind: "found", found: { module, node: item.node, anchors: [statement.start] } });
          }
        }
      }
      for (const specifier of statement.specifiers) {
        const exp = exportedName(specifier.exported);
        if (exports.has(exp)) continue;
        const local = exportedName(specifier.local);
        if (statement.source) {
          exports.set(exp, { kind: "reexport", source: statement.source.value, imported: local });
        } else {
          exports.set(exp, { kind: "local", local });
        }
      }
    } else if (statement.type === "ExportAllDeclaration" && !statement.exported) {
      starSources.push(statement.source.value);
    }
  }

  idx = { locals, imports, exports, starSources };
  moduleIndexCache.set(module, idx);
  return idx;
}

/**
 * How `local` was imported into `module`: the imported name (`import { Button as Btn }` gives `Button`),
 * `"*"` for a namespace import, or `null` when it isn't imported.
 */
export function importedName(module: ParsedModule, local: string): string | null {
  const imp = indexOf(module).imports.get(local);
  if (imp) return imp.imported;
  for (const statement of module.program.body) {
    if (statement.type !== "ImportDeclaration") continue;
    for (const specifier of statement.specifiers) {
      if (specifier.type === "ImportNamespaceSpecifier" && specifier.local.name === local) return "*";
    }
  }
  return null;
}

/** Top-level declaration of `local` in `module` (not following imports). */
export function findLocal(module: ParsedModule, local: string): Found | null {
  return indexOf(module).locals.get(local) ?? null;
}

/** Find the export `name` of `file`, following re-exports and barrel files. */
export function findExport(
  file: string,
  name: string,
  settings: ResolveSettings,
  depth = 0,
  seen = new Set<string>(),
): Found | null {
  const key = `${file}#${name}`;
  if (depth > MAX_DEPTH || seen.has(key)) return null;
  const module = loadModule(file);
  if (!module) return null;

  const canCache = seen.size === 0;
  let cacheKey = "";
  let modCache: Map<string, Found | null> | undefined;
  if (canCache) {
    cacheKey = `${moduleEpoch}\0${name}\0${settingsKey(settings)}`;
    modCache = exportResultCache.get(module);
    if (modCache?.has(cacheKey)) return modCache.get(cacheKey) ?? null;
  }

  seen.add(key);

  const follow = (source: string, imported: string) => {
    const target = resolveImport(file, source, settings);
    return target ? findExport(target, imported, settings, depth + 1, seen) : null;
  };

  const idx = indexOf(module);
  let result: Found | null = null;
  const direct = idx.exports.get(name);
  if (direct) {
    if (direct.kind === "found") {
      result = direct.found;
    } else if (direct.kind === "reexport") {
      result = follow(direct.source, direct.imported);
    } else {
      const local = idx.locals.get(direct.local) ?? findImported(module, direct.local, settings, depth, seen);
      result = local ? (direct.anchor !== undefined ? { ...local, anchors: [direct.anchor, ...local.anchors] } : local) : null;
    }
  } else {
    for (const source of idx.starSources) {
      const found = follow(source, name);
      if (found) {
        result = found;
        break;
      }
    }
  }

  if (canCache) {
    if (!modCache) {
      modCache = new Map();
      exportResultCache.set(module, modCache);
    }
    modCache.set(cacheKey, result);
  }
  return result;
}

/** Follow `import { X } from "./x"` for the local name `X`. */
export function findImported(
  module: ParsedModule,
  local: string,
  settings: ResolveSettings,
  depth = 0,
  seen = new Set<string>(),
): Found | null {
  const imp = indexOf(module).imports.get(local);
  if (!imp) return null;
  const target = resolveImport(module.file, imp.source, settings);
  return target ? findExport(target, imp.imported, settings, depth + 1, seen) : null;
}

/** Declaration of a name used in `module`, declared locally or imported. */
export function findDeclaration(module: ParsedModule, local: string, settings: ResolveSettings): Found | null {
  const localFound = indexOf(module).locals.get(local);
  if (localFound) return localFound;
  const key = `${local}\0${settingsKey(settings)}`;
  let cache = declarationResultCache.get(module);
  if (cache?.has(key)) return cache.get(key) ?? null;
  const result = findImported(module, local, settings);
  if (!cache) {
    cache = new Map();
    declarationResultCache.set(module, cache);
  }
  cache.set(key, result);
  return result;
}
