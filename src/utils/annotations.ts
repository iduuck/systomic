/**
 * Component annotations.
 *
 * ```tsx
 * /**
 *  * @systomic-allow className placement
 *  * @systomic-allow style none
 *  * @systomic-allow tone neutral danger
 *  * @systomic-disallow xstyle sizing
 *  *\/
 * export function Button(props: ButtonProps) {}
 * ```
 *
 * `@systomic-allow <prop> <values...>` lists what a prop may take, `@systomic-disallow <prop> <values...>` what
 * it may not. Both on one prop: allowed values minus disallowed ones. Props without a line are not checked.
 */
export interface PropPolicy {
  /** Values of `@systomic-allow`, or `null` without such a line (everything is allowed). */
  allow: string[] | null;
  /** Values of `@systomic-disallow`. */
  disallow: string[];
}

export type Policy = Map<string, PropPolicy>;

const TAG = /@systomic-(allow|disallow)\s+([\w:-]+)([^\n]*)/g;

export function parsePolicy(comment: string): Policy {
  const policy: Policy = new Map();
  for (const match of comment.matchAll(TAG)) {
    const kind = match[1] as "allow" | "disallow";
    const prop = match[2] as string;
    const values = (match[3] ?? "")
      .replace(/\*\/.*$/, "")
      .split(/[\s,]+/)
      .filter(Boolean);
    const entry = policy.get(prop) ?? { allow: null, disallow: [] };
    if (kind === "allow") entry.allow = [...(entry.allow ?? []), ...values];
    else entry.disallow.push(...values);
    policy.set(prop, entry);
  }
  return policy;
}

/**
 * Policies a parent sets for components inside it, keyed by child name:
 *
 * ```tsx
 * /** @systomic-child-allow Button|AlertDialogAction size 28 *\/
 * export function AlertDialogFooter(props: FooterProps) {}
 * ```
 */
export type ChildPolicies = Map<string, Policy>;

const CHILD_TAG = /@systomic-child-(allow|disallow)\s+([\w.|-]+)\s+([\w:-]+)([^\n]*)/g;

export function parseChildPolicies(comment: string): ChildPolicies {
  const out: ChildPolicies = new Map();
  for (const match of comment.matchAll(CHILD_TAG)) {
    const kind = match[1] as "allow" | "disallow";
    const prop = match[3] as string;
    const values = (match[4] ?? "")
      .replace(/\*\/.*$/, "")
      .split(/[\s,]+/)
      .filter(Boolean);
    for (const child of (match[2] as string).split("|").filter(Boolean)) {
      const policy = out.get(child) ?? new Map();
      const entry = policy.get(prop) ?? { allow: null, disallow: [] };
      if (kind === "allow") entry.allow = [...(entry.allow ?? []), ...values];
      else entry.disallow.push(...values);
      policy.set(prop, entry);
      out.set(child, policy);
    }
  }
  return out;
}

/** Whether a prop can't be passed at all: `allow none` (or no values), or `disallow *`. */
export function forbidsProp(rule: PropPolicy): boolean {
  if (rule.allow && (rule.allow.length === 0 || rule.allow.includes("none"))) return true;
  return rule.disallow.includes("*");
}

/** Whether every value passes: no allow-list (or `*`) and nothing disallowed. */
export function allowsAll(rule: PropPolicy): boolean {
  return (rule.allow === null || rule.allow.includes("*")) && rule.disallow.filter((value) => value !== "none").length === 0;
}

/**
 * Build a matcher for one prop. `expand` turns one annotation value (a group, glob or literal) into a test;
 * `*` matches everything, `none` nothing.
 */
export function policyMatcher<T>(rule: PropPolicy, expand: (value: string) => (input: T) => boolean): (input: T) => boolean {
  const compile = (values: string[]) => {
    if (values.includes("*")) return () => true;
    const tests = values.filter((value) => value !== "none").map(expand);
    return (input: T) => tests.some((test) => test(input));
  };
  const allowed = rule.allow === null ? () => true : compile(rule.allow);
  const disallowed = compile(rule.disallow);
  return (input) => allowed(input) && !disallowed(input);
}

/** The rule in words for messages: "`placement`", "anything but `sizing`", "`layout` but not `h-*`". */
export function describePolicy(rule: PropPolicy): string {
  const list = (values: string[]) => values.map((value) => `\`${value}\``).join(", ");
  const allow = rule.allow && !rule.allow.includes("*") ? list(rule.allow) : null;
  const disallow = rule.disallow.filter((value) => value !== "none");
  if (disallow.length === 0) return allow ?? "anything";
  return allow ? `${allow} but not ${list(disallow)}` : `anything but ${list(disallow)}`;
}

interface CommentLike {
  type: string;
  value: string;
  start?: number;
  end?: number;
  range?: [number, number];
}

const rangeOf = (comment: CommentLike): [number, number] =>
  comment.range ?? [comment.start ?? 0, comment.end ?? 0];

/** Text of the block comment directly above `offset` (only whitespace in between). */
export function commentAbove(text: string, comments: readonly CommentLike[], offset: number): string | null {
  let best: CommentLike | null = null;
  for (const comment of comments) {
    const [, end] = rangeOf(comment);
    if (end <= offset && (!best || end > rangeOf(best)[1])) best = comment;
  }
  if (!best || best.type !== "Block") return null;
  if (text.slice(rangeOf(best)[1], offset).trim() !== "") return null;
  return best.value;
}

/** Policy from the block comment directly above `offset`. */
export function policyAbove(text: string, comments: readonly CommentLike[], offset: number): Policy | null {
  const comment = commentAbove(text, comments, offset);
  if (comment === null) return null;
  const policy = parsePolicy(comment);
  return policy.size > 0 ? policy : null;
}
