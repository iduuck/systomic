import { existsSync, globSync, readFileSync, statSync } from "node:fs";
import path from "node:path";
import type { ESTree } from "@oxlint/plugins";
import { parseSync } from "oxc-parser";
import { componentTagLines } from "./components.ts";
import type { ParsedModule, ResolveSettings } from "./modules.ts";
import { settingsKey } from "./modules.ts";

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

const ELEMENT = /^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$/;
const PARSEABLE_FILE = /\.(m|c)?[jt]sx?$/;
/** PascalCase component names (`Button`, `IconButton`), not constants like `DEFAULT_TAG`. */
const COMPONENT = /^[A-Z]\w*[a-z]/;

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
export function replacementsOfModule(module: ParsedModule, settings: ResolveSettings): Replacement[] {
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
 * Default scan: the package of the linted file only. Skips `node_modules`, build output, dot folders and
 * nested packages (folders with their own `package.json`). Custom `sources` only skip `node_modules`,
 * unless the pattern names it.
 */
function excluder(root: string, pattern: string, custom: boolean): (name: string) => boolean {
  const followsNodeModules = pattern.includes("node_modules");
  return (name) => {
    const base = path.basename(name);
    if (base === "node_modules") return !followsNodeModules;
    if (custom || PARSEABLE_FILE.test(base)) return false;
    if (SKIPPED_DIRS.has(base) || (base.startsWith(".") && base !== "." && base !== "..")) return true;
    const dir = path.resolve(root, name);
    return dir !== root && existsSync(path.join(dir, "package.json"));
  };
}

function parseModule(file: string, text: string): ParsedModule {
  const result = parseSync(file, text);
  return { file, text, program: result.program as unknown as ESTree.Program, comments: result.comments };
}

const fileCache = new Map<string, { mtimeMs: number; key: string; replacements: Replacement[] }>();
const scanCache = new Map<string, { checkedAt: number; replacements: Replacement[] }>();
/** How long one scan is reused. Long enough for a CLI run to scan a few times at most, short enough for editors. */
const SCAN_TTL_MS = 2000;

/**
 * All `@systomic-replaces` declarations in `sources` (globs relative to `root`). Files are read only when
 * they changed since the last scan, and parsed only when they mention the tag.
 */
export function scanReplacements(root: string, sources: string[] | undefined, settings: ResolveSettings): Replacement[] {
  const sKey = settingsKey(settings);
  const key = `${root}\0${JSON.stringify(sources ?? null)}\0${sKey}`;
  const now = Date.now();
  const cached = scanCache.get(key);
  if (cached && now - cached.checkedAt < SCAN_TTL_MS) return cached.replacements;

  const files = new Set<string>();
  for (const pattern of sources ?? DEFAULT_SOURCES) {
    let matches: string[];
    try {
      matches = globSync(pattern, { cwd: root, exclude: excluder(root, pattern, sources !== undefined) });
    } catch {
      continue;
    }
    for (const match of matches) {
      if (PARSEABLE_FILE.test(match)) files.add(path.resolve(root, match));
    }
  }

  const replacements: Replacement[] = [];
  for (const file of files) {
    let mtimeMs: number;
    try {
      const stat = statSync(file);
      if (!stat.isFile()) continue;
      mtimeMs = stat.mtimeMs;
    } catch {
      continue;
    }
    let entry = fileCache.get(file);
    if (!entry || entry.mtimeMs !== mtimeMs || entry.key !== sKey) {
      let found: Replacement[] = [];
      try {
        // Parse the text read here, not through `loadModule`: its short stat cache could hand back the previous
        // version of a file that just changed, and that would be cached under the new mtime.
        const text = readFileSync(file, "utf8");
        if (text.includes(REPLACES_TAG)) found = replacementsOfModule(parseModule(file, text), settings);
      } catch {
        found = [];
      }
      entry = { mtimeMs, key: sKey, replacements: found };
      fileCache.set(file, entry);
    }
    replacements.push(...entry.replacements);
  }

  scanCache.set(key, { checkedAt: now, replacements });
  return replacements;
}
