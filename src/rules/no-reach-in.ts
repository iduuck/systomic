import { defineRule, type ESTree } from "@oxlint/plugins";
import { commentAbove } from "../utils/annotations.ts";
import {
  classLiteralsOfAttribute,
  classLoc,
  currentModule,
  DEFAULT_ATTRIBUTES,
  DEFAULT_CALLEES,
  formatClass,
  parseClass,
  resolveSettings,
  splitClasses,
  type ClassToken,
} from "../utils/classes.ts";
import { globToRegExp, importBindings, resolveJsxName } from "../utils/icons.ts";
import { findDeclaration, findExport, findLocal, type Found, type ParsedModule, resolveImport } from "../utils/modules.ts";

interface Options {
  /** Components to treat as sealed without an annotation, by name as written or imported (`Button`, `Select.Trigger`). */
  components?: string[];
  attributes?: string[];
  callees?: string[];
}

const TAG = "@systomic-sealed";
const TAG_PATTERN = /@systomic-sealed(?![\w-])([^\n]*)/g;

/** A sealed component: classes it still accepts from call sites, and the file it is declared in (if known). */
interface Sealed {
  except: string[];
  file: string | null;
}

/**
 * Split `except:` values on whitespace and top-level commas, so `except:a,b`, `except:a b` and
 * `except:a except:b` all work. Commas inside `[...]` / `(...)` belong to the class.
 */
function exceptionsOf(line: string): string[] {
  const out: string[] = [];
  let collecting = false;
  for (const word of line.split(/\s+/)) {
    if (!word) continue;
    let rest = word;
    if (rest.startsWith("except:")) {
      collecting = true;
      rest = rest.slice("except:".length);
    } else if (!collecting) {
      continue;
    }
    let depth = 0;
    let start = 0;
    for (let i = 0; i < rest.length; i++) {
      const char = rest[i];
      if (char === "[" || char === "(") depth++;
      else if (char === "]" || char === ")") depth = Math.max(0, depth - 1);
      else if (char === "," && depth === 0) {
        if (i > start) out.push(rest.slice(start, i));
        start = i + 1;
      }
    }
    if (rest.length > start) out.push(rest.slice(start));
  }
  return out;
}

/** `@systomic-sealed` lines in the comment above a declaration, or `null` without the tag. */
function sealedOf(found: Found): Sealed | null {
  for (const anchor of found.anchors) {
    const comment = commentAbove(found.module.text, found.module.comments, anchor);
    if (comment === null || !comment.includes(TAG)) continue;
    const except: string[] = [];
    let tagged = false;
    for (const match of comment.matchAll(TAG_PATTERN)) {
      tagged = true;
      const line = (match[1] ?? "").replace(/\*\/.*$/, "");
      except.push(...exceptionsOf(line));
    }
    if (tagged) return { except, file: found.module.file };
  }
  return null;
}

/** Index of the last `&` outside `(...)` and nested `[...]`, or -1. */
function lastTopLevelAmpersand(selector: string): number {
  let depth = 0;
  let last = -1;
  for (let i = 0; i < selector.length; i++) {
    const char = selector[i];
    if (char === "\\") {
      i++;
      continue;
    }
    if (char === "(" || char === "[") depth++;
    else if (char === ")" || char === "]") depth = Math.max(0, depth - 1);
    else if (char === "&" && depth === 0) last = i;
  }
  return last;
}

/**
 * Whether an arbitrary variant's selector (`&_svg`, `&>div`, `.dark_&`) targets elements inside `&`.
 * After the last `&`, the compound selector on `&` itself (`:hover`, `[data-open]`) is skipped; the first
 * combinator then decides: a descendant (`_`, a space) or child (`>`) combinator reaches inside, a sibling
 * combinator (`+`, `~`) or none at all doesn't. Anything inside `(...)` (like `:has(>img)`) is a condition.
 */
export function selectorReachesIn(selector: string): boolean {
  const amp = lastTopLevelAmpersand(selector);
  if (amp === -1) return false;
  let depth = 0;
  for (let i = amp + 1; i < selector.length; i++) {
    const char = selector[i];
    if (char === "\\") {
      // `\_` is a literal underscore in Tailwind, `\ ` an escaped space: a descendant combinator.
      if (depth === 0 && selector[i + 1] === " ") return true;
      i++;
      continue;
    }
    if (char === "(" || char === "[") {
      depth++;
      continue;
    }
    if (char === ")" || char === "]") {
      depth = Math.max(0, depth - 1);
      continue;
    }
    if (depth > 0) continue;
    if (char === "_" || char === " " || char === ">") return true;
    if (char === "+" || char === "~" || char === ",") return false;
  }
  return false;
}

/** Whether one variant segment (`[&_svg]`, `*`, `**`, `hover`) styles elements inside the component. */
export function variantReachesIn(variant: string): boolean {
  if (variant === "*" || variant === "**") return true;
  // Only a bare arbitrary variant is a selector on the element; `group-[...]`, `has-[...]`, `not-[...]`,
  // `data-[...]` and friends are conditions on the element, its ancestors or siblings.
  if (variant.startsWith("[") && variant.endsWith("]") && !variant.startsWith("[@")) {
    return selectorReachesIn(variant.slice(1, -1));
  }
  return false;
}

export function classReachesIn(token: Pick<ClassToken, "variants">): boolean {
  return token.variants.some(variantReachesIn);
}

/**
 * Matcher for `except:` entries. An entry matches a class exactly, or with `*` in its utility as a wildcard
 * (`[&_svg]:size-*`, `[&_svg]:*`). Variants always match exactly, so `*:` and `[&_*]` stay literal.
 */
function exceptionMatcher(except: string[]): (token: ClassToken) => boolean {
  if (except.length === 0) return () => false;
  const exact = new Set(except);
  const globs = except
    .map((entry) => parseClass(entry))
    .filter((entry) => entry.utility.includes("*"))
    .map((entry) => ({ variants: entry.variants.join(":"), utility: globToRegExp(formatClass({ ...entry, variants: [] })) }));
  return (token) =>
    exact.has(token.raw) ||
    globs.some((glob) => glob.variants === token.variants.join(":") && glob.utility.test(formatClass({ ...token, variants: [] })));
}

function attributeName(node: ESTree.JSXAttribute): string {
  return node.name.type === "JSXIdentifier" ? node.name.name : `${node.name.namespace.name}:${node.name.name.name}`;
}

export default defineRule({
  meta: {
    type: "problem",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/no-reach-in.md",
      description:
        "Classes on a sealed component's call site that style what is inside it (`[&_svg]:size-5`, `*:p-2`), bypassing its props and variants.",
    },
    messages: {
      reachIn:
        "`{{ found }}` styles what is inside `<{{ component }}>`. The component decides how its insides look; use a prop or variant instead.",
    },
    schema: [
      {
        type: "object",
        properties: {
          components: { type: "array", items: { type: "string" } },
          attributes: { type: "array", items: { type: "string" } },
          callees: { type: "array", items: { type: "string" } },
        },
        additionalProperties: false,
      },
    ],
  },
  create(context) {
    const options = (context.options[0] ?? {}) as Options;
    const configured = new Set(options.components ?? []);
    const classAttributes = options.attributes ?? DEFAULT_ATTRIBUTES;
    const callees = options.callees ?? DEFAULT_CALLEES;
    const settings = resolveSettings(context);
    const program = context.sourceCode.ast as unknown as ESTree.Program;
    const bindings = importBindings(program);
    const filename = context.filename;

    let module: ParsedModule | null = null;
    const current = () => (module ??= currentModule(context));
    const cache = new Map<string, Sealed | null>();

    /** Declaration of a JSX element name: `Button` (local or imported) or `Ui.Button` (namespace import). */
    function declarationOf(name: ESTree.JSXElementName): Found | null {
      if (name.type === "JSXIdentifier") return findDeclaration(current(), name.name, settings);
      if (name.type !== "JSXMemberExpression" || name.object.type !== "JSXIdentifier") return null;
      const binding = bindings.get(name.object.name);
      if (binding?.imported !== "*") return null;
      const target = resolveImport(filename, binding.source, settings);
      return target ? findExport(target, name.property.name, settings) : null;
    }

    function sealedFor(name: ESTree.JSXElementName, local: string, canonical: string): Sealed | null {
      if (cache.has(local)) return cache.get(local)!;
      let result: Sealed | null = null;
      if (name.type === "JSXMemberExpression" || /^[A-Z]/.test(local)) {
        const found = declarationOf(name);
        if (found) result = sealedOf(found);
      }
      if (!result && (configured.has(local) || configured.has(canonical))) {
        // Declared in this file: its own definition, free to style its insides.
        const root = resolveJsxName(name, bindings).root;
        const ownFile = root !== null && findLocal(current(), root) !== null;
        result = { except: [], file: ownFile ? filename : null };
      }
      cache.set(local, result);
      return result;
    }

    return {
      JSXOpeningElement(node: ESTree.JSXOpeningElement) {
        if (node.name.type === "JSXNamespacedName") return;
        const { local, canonical } = resolveJsxName(node.name, bindings);
        if (node.name.type === "JSXIdentifier" && !/^[A-Z]/.test(local) && !configured.has(local) && !configured.has(canonical)) return;
        const sealed = sealedFor(node.name, local, canonical);
        // A component may style its own insides in the file that defines it.
        if (!sealed || sealed.file === filename) return;
        const excepted = exceptionMatcher(sealed.except);

        for (const attribute of node.attributes) {
          if (attribute.type !== "JSXAttribute" || !classAttributes.includes(attributeName(attribute))) continue;
          for (const literal of classLiteralsOfAttribute(context, attribute, callees)) {
            for (const token of splitClasses(literal.value)) {
              if (!classReachesIn(token) || excepted(token)) continue;
              context.report({
                messageId: "reachIn",
                // Report where the classes are passed, not where a shared variable defines them.
                loc: literal.via ? literal.via.loc : classLoc(context, literal, token),
                data: { component: local, found: token.raw },
              });
            }
          }
        }
      },
    };
  },
});
