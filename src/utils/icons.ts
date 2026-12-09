import type { ESTree } from "@oxlint/plugins";

export const DEFAULT_ICON_SOURCES = [
  "lucide-react",
  "@heroicons/react/*",
  "@phosphor-icons/react",
  "@phosphor-icons/react/*",
  "@radix-ui/react-icons",
  "@tabler/icons-react",
  "react-icons/*",
  "@/icons",
  "@/icons/*",
];

export const DEFAULT_ICON_NAME_PATTERN = "^[A-Z][A-Za-z0-9]*Icon$|^Icon[A-Z][A-Za-z0-9]*$";

const REGEX_META = /[.+?^${}()|[\]\\]/g;

/** Compile a simple `*`-wildcard glob (e.g. `*16Icon`, `Icons.*`) into an anchored RegExp. */
export function globToRegExp(glob: string): RegExp {
  return new RegExp(`^${glob.replace(REGEX_META, "\\$&").replace(/\*/g, ".*")}$`);
}

/**
 * Compile module source patterns into a fast matcher.
 * - Exact specifiers use a `Set` lookup (`lucide-react`).
 * - Trailing `/*` patterns match both the base specifier and any subpath (`@heroicons/react/*`).
 * - Other patterns containing `*` fall back to a compiled glob RegExp.
 */
export function compileSourceMatcher(patterns: readonly string[]): (source: string) => boolean {
  const exact = new Set<string>();
  const prefixes: string[] = [];
  const globs: RegExp[] = [];

  for (const pattern of patterns) {
    if (!pattern.includes("*")) {
      exact.add(pattern);
    } else if (pattern.endsWith("/*") && !pattern.slice(0, -2).includes("*")) {
      const base = pattern.slice(0, -2);
      exact.add(base);
      prefixes.push(`${base}/`);
    } else {
      globs.push(globToRegExp(pattern));
    }
  }

  return (source: string): boolean => {
    if (exact.has(source)) return true;
    for (let i = 0; i < prefixes.length; i++) {
      if (source.startsWith(prefixes[i]!)) return true;
    }
    for (let i = 0; i < globs.length; i++) {
      if (globs[i]!.test(source)) return true;
    }
    return false;
  };
}

export function matchesSource(source: string, patterns: readonly string[]): boolean {
  return patterns.some((pattern) => {
    if (!pattern.includes("*")) return source === pattern;
    if (pattern.endsWith("/*") && !pattern.slice(0, -2).includes("*")) {
      return source === pattern.slice(0, -2) || source.startsWith(pattern.slice(0, -1));
    }
    return globToRegExp(pattern).test(source);
  });
}

export interface ImportBinding {
  /** Module specifier as written in the import declaration (e.g. `"lucide-react"`). */
  source: string;
  /** Exported name (`"default"` for default imports, `"*"` for namespace imports, or the named export). */
  imported: string;
}

const importBindingsCache = new WeakMap<ESTree.Program, Map<string, ImportBinding>>();

/** Local identifier -> `{ source, imported }` for every import in `program`. */
export function importBindings(program: ESTree.Program): Map<string, ImportBinding> {
  let map = importBindingsCache.get(program);
  if (map) return map;
  map = new Map<string, ImportBinding>();
  for (const statement of program.body) {
    if (statement.type !== "ImportDeclaration") continue;
    const source = statement.source.value;
    for (const specifier of statement.specifiers) {
      if (specifier.type === "ImportNamespaceSpecifier") {
        map.set(specifier.local.name, { source, imported: "*" });
      } else if (specifier.type === "ImportDefaultSpecifier") {
        map.set(specifier.local.name, { source, imported: "default" });
      } else {
        const imported = specifier.imported.type === "Identifier" ? specifier.imported.name : String(specifier.imported.value);
        map.set(specifier.local.name, { source, imported });
      }
    }
  }
  importBindingsCache.set(program, map);
  return map;
}

export interface ResolvedJsxName {
  /** Name as written in JSX (e.g. `Arrow`, `Icons.Check`). */
  local: string;
  /** Canonical name with named import aliases resolved (e.g. `ArrowRight`, `Icons.Check`). */
  canonical: string;
  /** Root identifier name (e.g. `Arrow`, `Icons`), or `null` for namespaced JSX names. */
  root: string | null;
  /** Import source of the root identifier, if imported. */
  source: string | undefined;
  /** Leaf identifier name (e.g. `ArrowRight`, `Check`), useful for name pattern matching. */
  leaf: string;
}

export function resolveJsxName(name: ESTree.JSXElementName, bindings: Map<string, ImportBinding>): ResolvedJsxName {
  if (name.type === "JSXIdentifier") {
    const binding = bindings.get(name.name);
    const canonical = binding && binding.imported !== "default" && binding.imported !== "*" ? binding.imported : name.name;
    return { local: name.name, canonical, root: name.name, source: binding?.source, leaf: canonical };
  }
  if (name.type === "JSXNamespacedName") {
    const full = `${name.namespace.name}:${name.name.name}`;
    return { local: full, canonical: full, root: null, source: undefined, leaf: name.name.name };
  }
  const obj = resolveJsxName(name.object as ESTree.JSXElementName, bindings);
  const prop = name.property.name;
  return {
    local: `${obj.local}.${prop}`,
    canonical: `${obj.canonical}.${prop}`,
    root: obj.root,
    source: obj.source,
    leaf: prop,
  };
}
