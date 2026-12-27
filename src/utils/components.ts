import type { ChildPolicies, Policy } from "./annotations.ts";
import { commentAbove, parseChildPolicies, policyAbove } from "./annotations.ts";
import { findDeclaration, type ParsedModule, type ResolveSettings, settingsKey } from "./modules.ts";

export interface ResolvedPolicy {
  policy: Policy;
  /** File that holds the annotation. */
  file: string;
}

const policyCache = new WeakMap<ParsedModule, Map<string, ResolvedPolicy | null>>();
const childPolicyCache = new WeakMap<ParsedModule, Map<string, { policies: ChildPolicies; file: string } | null>>();
const tagBoolCache = new WeakMap<ParsedModule, Map<string, boolean>>();
const tagValuesCache = new WeakMap<ParsedModule, Map<string, { values: string[]; file: string } | null>>();
const tagLinesCache = new WeakMap<ParsedModule, Map<string, { lines: string[]; file: string } | null>>();
const tagHasRegexCache = new Map<string, RegExp>();
const tagValuesRegexCache = new Map<string, RegExp>();

/** `@systomic-allow` policy of a component used in `current`, declared locally or imported. */
export function policyOfComponent(current: ParsedModule, local: string, settings: ResolveSettings): ResolvedPolicy | null {
  const key = `${local}\0${settingsKey(settings)}`;
  let cache = policyCache.get(current);
  if (cache?.has(key)) return cache.get(key) ?? null;
  let result: ResolvedPolicy | null = null;
  const found = findDeclaration(current, local, settings);
  if (found) {
    for (const anchor of found.anchors) {
      const policy = policyAbove(found.module.text, found.module.comments, anchor);
      if (policy) {
        result = { policy, file: found.module.file };
        break;
      }
    }
  }
  if (!cache) {
    cache = new Map();
    policyCache.set(current, cache);
  }
  cache.set(key, result);
  return result;
}

/** `@systomic-child-allow` / `@systomic-child-disallow` policies of a component used in `current`. */
export function childPoliciesOfComponent(
  current: ParsedModule,
  local: string,
  settings: ResolveSettings,
): { policies: ChildPolicies; file: string } | null {
  const key = `${local}\0${settingsKey(settings)}`;
  let cache = childPolicyCache.get(current);
  if (cache?.has(key)) return cache.get(key) ?? null;
  let result: { policies: ChildPolicies; file: string } | null = null;
  const found = findDeclaration(current, local, settings);
  if (found) {
    for (const anchor of found.anchors) {
      const comment = commentAbove(found.module.text, found.module.comments, anchor);
      if (comment === null || !comment.includes("@systomic-child-")) continue;
      const policies = parseChildPolicies(comment);
      if (policies.size > 0) {
        result = { policies, file: found.module.file };
        break;
      }
    }
  }
  if (!cache) {
    cache = new Map();
    childPolicyCache.set(current, cache);
  }
  cache.set(key, result);
  return result;
}

/** Whether a component used in `current` carries a tag like `@systomic-overlay` in the comment above its declaration. */
export function componentHasTag(current: ParsedModule, local: string, tag: string, settings: ResolveSettings): boolean {
  const key = `${local}\0${tag}\0${settingsKey(settings)}`;
  let cache = tagBoolCache.get(current);
  if (cache?.has(key)) return cache.get(key)!;
  let result = false;
  const found = findDeclaration(current, local, settings);
  if (found) {
    let pattern = tagHasRegexCache.get(tag);
    if (!pattern) {
      pattern = new RegExp(`${tag.replace(/[-]/g, "\\-")}(?![\\w-])`);
      tagHasRegexCache.set(tag, pattern);
    }
    result = found.anchors.some((anchor) => {
      const comment = commentAbove(found.module.text, found.module.comments, anchor);
      return comment !== null && pattern!.test(comment);
    });
  }
  if (!cache) {
    cache = new Map();
    tagBoolCache.set(current, cache);
  }
  cache.set(key, result);
  return result;
}

/**
 * Values of a tag like `@systomic-parts A B|C` in the comment above a component's declaration,
 * one array per tag line. `null` when the component has no such tag.
 */
export function componentTagValues(
  current: ParsedModule,
  local: string,
  tag: string,
  settings: ResolveSettings,
): { values: string[]; file: string } | null {
  const key = `${local}\0${tag}\0${settingsKey(settings)}`;
  let cache = tagValuesCache.get(current);
  if (cache?.has(key)) return cache.get(key) ?? null;
  let result: { values: string[]; file: string } | null = null;
  const found = findDeclaration(current, local, settings);
  if (found) {
    let pattern = tagValuesRegexCache.get(tag);
    if (!pattern) {
      pattern = new RegExp(`${tag.replace(/[-]/g, "\\-")}(?![\\w-])([^\\n]*)`, "g");
      tagValuesRegexCache.set(tag, pattern);
    }
    for (const anchor of found.anchors) {
      const comment = commentAbove(found.module.text, found.module.comments, anchor);
      if (comment === null) continue;
      const values = [...comment.matchAll(pattern)].flatMap((match) =>
        (match[1] ?? "")
          .replace(/\*\/.*$/, "")
          .replace(/^\s*\*?/, "")
          .split(/[\s,]+/)
          .filter(Boolean),
      );
      if (values.length > 0) {
        result = { values, file: found.module.file };
        break;
      }
    }
  }
  if (!cache) {
    cache = new Map();
    tagValuesCache.set(current, cache);
  }
  cache.set(key, result);
  return result;
}

/**
 * Raw lines of a tag like `@systomic-icons from:@/icons/16/* size=16` in the comment above a component's declaration,
 * one string per tag line. `null` when the component has no such tag.
 */
export function componentTagLines(
  current: ParsedModule,
  local: string,
  tag: string,
  settings: ResolveSettings,
): { lines: string[]; file: string } | null {
  const key = `${local}\0${tag}\0${settingsKey(settings)}`;
  let cache = tagLinesCache.get(current);
  if (cache?.has(key)) return cache.get(key) ?? null;
  let result: { lines: string[]; file: string } | null = null;
  const found = findDeclaration(current, local, settings);
  if (found) {
    let pattern = tagValuesRegexCache.get(tag);
    if (!pattern) {
      pattern = new RegExp(`${tag.replace(/[-]/g, "\\-")}(?![\\w-])([^\\n]*)`, "g");
      tagValuesRegexCache.set(tag, pattern);
    }
    for (const anchor of found.anchors) {
      const comment = commentAbove(found.module.text, found.module.comments, anchor);
      if (comment === null) continue;
      const lines = [...comment.matchAll(pattern)]
        .map((match) => (match[1] ?? "").replace(/\*\/.*$/, "").trim())
        .filter(Boolean);
      if (lines.length > 0) {
        result = { lines, file: found.module.file };
        break;
      }
    }
  }
  if (!cache) {
    cache = new Map();
    tagLinesCache.set(current, cache);
  }
  cache.set(key, result);
  return result;
}
