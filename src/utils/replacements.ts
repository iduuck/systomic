import { closeSync, fstatSync, globSync, openSync, readdirSync, readFileSync, readSync, statSync } from "node:fs";
import path from "node:path";
import type { ESTree } from "@oxlint/plugins";
import { parseSync } from "oxc-parser";
import { componentTagLines } from "./components.ts";
import type { ParsedModule, ResolveSettings } from "./modules.ts";

/**
 * Components that replace a raw HTML element, declared in a comment above the component:
 *
 * ```tsx
 * /** @systomic-replaces button *\/
 * export function Button(props: ButtonProps) {}
 *
 * /** @systomic-replaces input except:hidden,file *\/
 * export function Input(props: InputProps) {}
 * ```
 */
export const REPLACES_TAG = "@systomic-replaces";

/** An element that stays allowed: `<input type="hidden">` (`type=hidden`) or any `prop=value`. */
export interface Exception {
  prop: string;
  value: string;
}

export interface Replacement {
  /** Intrinsic element name, e.g. `button`. */
  tag: string;
  /** Component to use instead, e.g. `Button`. */
  component: string;
  except: Exception[];
  /** File that declares the component through `@systomic-replaces`, `null` for the `replace` option. */
  file: string | null;
}

export interface ReplacementIndex {
  replacements: Replacement[];
  byTag: Map<string, Replacement[]>;
  declaringFiles: Set<string>;
}

const ELEMENT = /^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$/;
/** PascalCase component names (`Button`, `IconButton`), not constants like `DEFAULT_TAG`. */
const COMPONENT = /^[A-Z]\w*[a-z]/;
const EMPTY_SETTINGS: ResolveSettings = {};
const REPLACES_TAG_BUF = Buffer.from(REPLACES_TAG);
/** Reusable read buffer for files up to 64 KiB to avoid per-file Buffer and UTF-8 string allocations during scans. */
const SCAN_BUFFER = Buffer.allocUnsafe(64 * 1024);

function isParseableFile(name: string): boolean {
  const dot = name.lastIndexOf(".");
  if (dot === -1 || dot === name.length - 1) return false;
  switch (name.slice(dot + 1)) {
    case "tsx":
    case "ts":
    case "jsx":
    case "js":
    case "mts":
    case "cts":
    case "mjs":
    case "cjs":
      return true;
    default:
      return false;
  }
}

/** `hidden` → `type=hidden`, `rel=noopener` → `rel=noopener`. */
export function parseException(raw: string): Exception | null {
  const value = raw.trim();
  if (!value) return null;
  const index = value.indexOf("=");
  if (index === -1) return { prop: "type", value };
  const prop = value.slice(0, index).trim();
  return prop ? { prop, value: value.slice(index + 1).trim() } : null;
}

/** One `@systomic-replaces` line: element names plus an optional `except:a,b`. */
export function parseReplacesLine(line: string): { tags: string[]; except: Exception[] } {
  const tags: string[] = [];
  const except: Exception[] = [];
  for (const token of line.split(/\s+/)) {
    if (token.startsWith("except:")) {
      for (const raw of token.slice("except:".length).split(",")) {
        const exception = parseException(raw);
        if (exception) except.push(exception);
      }
      continue;
    }
    const tag = token.replace(/,$/, "");
    if (ELEMENT.test(tag)) tags.push(tag);
  }
  return { tags, except };
}

/**
 * Top-level component names declared in a module (`function Button`, `const Button = …`, `class Button`), including
 * declaration files (`export declare function Button(…): JSX.Element`, `export declare const Button: FC`).
 */
function declaredComponents(module: ParsedModule): string[] {
  const names: string[] = [];
  for (const statement of module.program.body) {
    const declaration =
      statement.type === "ExportNamedDeclaration" || statement.type === "ExportDefaultDeclaration"
        ? statement.declaration
        : statement;
    if (!declaration) continue;
    if (
      (declaration.type === "FunctionDeclaration" || declaration.type === "TSDeclareFunction" || declaration.type === "ClassDeclaration") &&
      declaration.id
    ) {
      names.push(declaration.id.name);
    } else if (declaration.type === "VariableDeclaration") {
      for (const declarator of declaration.declarations) {
        if (declarator.id.type === "Identifier") names.push(declarator.id.name);
      }
    }
  }
  return names.filter((name) => COMPONENT.test(name));
}

/** `@systomic-replaces` declarations of one module. */
export function replacementsOfModule(module: ParsedModule, settings: ResolveSettings = EMPTY_SETTINGS): Replacement[] {
  const replacements: Replacement[] = [];
  for (const component of declaredComponents(module)) {
    const found = componentTagLines(module, component, REPLACES_TAG, settings);
    if (!found || found.file !== module.file) continue;
    for (const line of found.lines) {
      const { tags, except } = parseReplacesLine(line);
      for (const tag of tags) replacements.push({ tag, component, except, file: module.file });
    }
  }
  return replacements;
}

/** Folders the default `sources` never descend into. */
const SKIPPED_DIRS = new Set(["node_modules", "dist", "build", "out", "coverage"]);
export const DEFAULT_SOURCES = ["**/*.{tsx,jsx,ts,mts,cts,js,mjs,cjs}"];

/**
 * Default scan: walk the linted file's package with `readdirSync` instead of `globSync`. Skips `node_modules`,
 * build output, dot folders and nested packages (folders with their own `package.json`) without extra `stat`/`exists` calls.
 */
function walkDefault(root: string): string[] {
  const resolvedRoot = path.resolve(root);
  const files: string[] = [];
  const stack: string[] = [resolvedRoot];
  while (stack.length > 0) {
    const dir = stack.pop()!;
    let entries;
    try {
      entries = readdirSync(dir, { withFileTypes: true });
    } catch {
      continue;
    }
    if (dir !== resolvedRoot) {
      let nestedPackage = false;
      for (let i = 0; i < entries.length; i++) {
        if (entries[i]!.name === "package.json") {
          nestedPackage = true;
          break;
        }
      }
      if (nestedPackage) continue;
    }
    const prefix = dir.endsWith(path.sep) ? dir : `${dir}${path.sep}`;
    for (let i = 0; i < entries.length; i++) {
      const entry = entries[i]!;
      const name = entry.name;
      if (entry.isDirectory()) {
        if (name.charCodeAt(0) === 46 || SKIPPED_DIRS.has(name)) continue;
        stack.push(prefix + name);
      } else if (entry.isFile()) {
        if (isParseableFile(name)) files.push(prefix + name);
      } else if (entry.isSymbolicLink() && isParseableFile(name)) {
        const full = prefix + name;
        try {
          if (statSync(full).isFile()) files.push(full);
        } catch {
          // broken symlink
        }
      }
    }
  }
  return files;
}

/** Custom `sources` only skip `node_modules`, unless the pattern names it. */
function collectCustomFiles(root: string, sources: string[]): string[] {
  const files = new Set<string>();
  for (const pattern of sources) {
    let matches: string[];
    try {
      const exclude = pattern.includes("node_modules") ? undefined : (name: string) => path.basename(name) === "node_modules";
      matches = globSync(pattern, { cwd: root, exclude });
    } catch {
      continue;
    }
    for (const match of matches) {
      if (isParseableFile(match)) files.add(path.resolve(root, match));
    }
  }
  return [...files];
}

function parseModule(file: string, text: string): ParsedModule {
  const result = parseSync(file, text);
  return { file, text, program: result.program as unknown as ESTree.Program, comments: result.comments };
}

const fileCache = new Map<string, { mtimeMs: number; replacements: Replacement[] }>();
const scanCache = new Map<string, { checkedAt: number; index: ReplacementIndex }>();
const EMPTY_INDEX: ReplacementIndex = { replacements: [], byTag: new Map(), declaringFiles: new Set() };
/** How long one scan is reused. Long enough for a CLI run to scan a few times at most, short enough for editors. */
const SCAN_TTL_MS = 2000;

/**
 * Scan one file for `@systomic-replaces`. On cache hit, `statSync` avoids reading unchanged files. On cache miss,
 * `openSync` + `fstatSync` + `readSync` resolves the path once, reads raw bytes into a shared buffer without UTF-8
 * decoding, and parses directly (never through `loadModule`'s short stat cache).
 */
function scanFile(file: string): Replacement[] {
  const cached = fileCache.get(file);
  if (cached) {
    let mtimeMs: number;
    try {
      const stat = statSync(file);
      if (!stat.isFile()) {
        fileCache.delete(file);
        return [];
      }
      mtimeMs = stat.mtimeMs;
    } catch {
      fileCache.delete(file);
      return [];
    }
    if (cached.mtimeMs === mtimeMs) return cached.replacements;
  }

  let fd: number;
  try {
    fd = openSync(file, "r");
  } catch {
    fileCache.delete(file);
    return [];
  }

  let mtimeMs: number;
  let found: Replacement[] = [];
  try {
    const stat = fstatSync(fd);
    if (!stat.isFile()) return [];
    mtimeMs = stat.mtimeMs;
    const size = stat.size;
    if (size >= REPLACES_TAG_BUF.length) {
      let buf: Buffer;
      if (size <= SCAN_BUFFER.length) {
        let offset = 0;
        while (offset < size) {
          const bytes = readSync(fd, SCAN_BUFFER, offset, size - offset, offset);
          if (bytes === 0) break;
          offset += bytes;
        }
        buf = SCAN_BUFFER.subarray(0, offset);
      } else {
        buf = readFileSync(fd);
      }
      if (buf.includes(REPLACES_TAG_BUF)) {
        found = replacementsOfModule(parseModule(file, buf.toString("utf8")));
      }
    }
  } catch {
    return [];
  } finally {
    closeSync(fd);
  }
  fileCache.set(file, { mtimeMs, replacements: found });
  return found;
}

export function buildReplacementIndex(replacements: Replacement[]): ReplacementIndex {
  if (replacements.length === 0) return EMPTY_INDEX;
  const byTag = new Map<string, Replacement[]>();
  const declaringFiles = new Set<string>();
  for (let i = 0; i < replacements.length; i++) {
    const replacement = replacements[i]!;
    if (replacement.file) declaringFiles.add(replacement.file);
    let list = byTag.get(replacement.tag);
    if (!list) {
      list = [];
      byTag.set(replacement.tag, list);
    }
    list.push(replacement);
  }
  return { replacements, byTag, declaringFiles };
}

/**
 * Indexed `@systomic-replaces` declarations in `sources` (globs relative to `root`). Files are read only when
 * they changed since the last scan, and parsed only when they mention the tag.
 */
export function scanReplacementIndex(root: string, sources: string[] | undefined): ReplacementIndex {
  const key = sources === undefined ? root : `${root}\0${sources.join("\0")}`;
  const now = Date.now();
  const cached = scanCache.get(key);
  if (cached && now - cached.checkedAt < SCAN_TTL_MS) return cached.index;

  const files = sources === undefined ? walkDefault(root) : collectCustomFiles(root, sources);
  const replacements: Replacement[] = [];
  for (let i = 0; i < files.length; i++) {
    const found = scanFile(files[i]!);
    if (found.length > 0) replacements.push(...found);
  }
  if (replacements.length > 1) {
    replacements.sort((a, b) => {
      const fa = a.file ?? "";
      const fb = b.file ?? "";
      return fa < fb ? -1 : fa > fb ? 1 : 0;
    });
  }

  const index = buildReplacementIndex(replacements);
  scanCache.set(key, { checkedAt: now, index });
  return index;
}

/**
 * All `@systomic-replaces` declarations in `sources` (globs relative to `root`). Files are read only when
 * they changed since the last scan, and parsed only when they mention the tag.
 */
export function scanReplacements(root: string, sources: string[] | undefined, _settings?: ResolveSettings): Replacement[] {
  return scanReplacementIndex(root, sources).replacements;
}
