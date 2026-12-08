import { defineRule, type ESTree, type Node } from "@oxlint/plugins";
import { fileMatches } from "../utils/files.ts";

interface Options {
  /** Extra hooks whose result is `undefined` while loading, or whose `data` is (`["useProject"]`). */
  hooks?: string[];
  /** Regex for loading flags, replacing the default (`isLoading`, `isPending`, `loading`, `isUserLoading` …). */
  loadingPattern?: string;
  /** Files to skip, globs relative to the package root. */
  ignore?: string[];
}

/**
 * Data hooks: TanStack / tRPC (`useQuery`, `useInfiniteQuery`), SWR, Convex (`useQuery` returns the data,
 * `undefined` while loading), Dexie `useLiveQuery`, `useFetch`. Suspense hooks always have data.
 */
const QUERY_HOOK = /^use(\w*Query|SWR\w*|Fetch\w*)$/;
const DEFAULT_LOADING = "^(is|show)?(Initial)?(Loading|Pending|Fetching)$|^is\\w+(Loading|Pending)$|^(loading|pending|fetching)$";
/**
 * Properties that mark a variable as a query result object (`query.isError`), not the data. Of these, only `data`, `status` and
 * `isSuccess` (plus loading flags) are known while loading; error state is also falsy after a success, so it doesn't gate content.
 */
const RESULT_PROPERTY =
  /^(data|isLoading|isPending|isFetching|isSuccess|status|error|isError|failureReason|failureCount|isLoadingError|isRefetchError|errorUpdatedAt|errorUpdateCount)$/;
/** Statuses a loading check compares against; `status === "error"` gates error UI, not content. */
const LOADING_STATUS = new Set(["pending", "success"]);
/** Overlays popping in don't shift the layout (and `no-conditional-overlay` covers them). */
const OVERLAY = /(Dialog|Sheet|Drawer|Modal|Popover|Tooltip|Toast|Toaster|Menu)(\.\w+)?$/;

/** Three-valued evaluation of a condition while loading. */
const UNKNOWN = Symbol("unknown");
/** A value known to be truthy (a query result object). */
const TRUTHY = Symbol("truthy");
type Value = undefined | null | boolean | number | string | typeof UNKNOWN | typeof TRUTHY;

function truthiness(value: Value): boolean | typeof UNKNOWN {
  if (value === UNKNOWN) return UNKNOWN;
  if (value === TRUTHY) return true;
  return Boolean(value);
}

function unwrap(node: ESTree.Node | null | undefined): ESTree.Node | null {
  let current = node ?? null;
  while (
    current &&
    (current.type === "ParenthesizedExpression" ||
      current.type === "TSAsExpression" ||
      current.type === "TSNonNullExpression" ||
      current.type === "ChainExpression")
  ) {
    current = current.expression as ESTree.Node;
  }
  return current;
}

function calleeName(node: ESTree.Node): string | null {
  const call = unwrap(node);
  if (call?.type === "AwaitExpression") return null;
  if (call?.type !== "CallExpression") return null;
  const callee = unwrap(call.callee as ESTree.Node);
  if (callee?.type === "Identifier") return callee.name;
  if (callee?.type === "MemberExpression" && callee.property.type === "Identifier") return callee.property.name;
  return null;
}

/** Renders nothing: `null`, `undefined`, `false`, `""`, `<></>`. */
function isEmpty(node: ESTree.Node | null | undefined): boolean {
  const value = unwrap(node);
  if (!value) return true;
  if (value.type === "Literal") return value.value === null || value.value === false || value.value === "";
  if (value.type === "Identifier") return value.name === "undefined";
  if (value.type === "JSXFragment") return value.children.every((child) => child.type === "JSXText" && child.value.trim() === "");
  return false;
}

function isJsx(node: ESTree.Node | null | undefined): node is ESTree.JSXElement | ESTree.JSXFragment {
  const value = unwrap(node);
  return value?.type === "JSXElement" || value?.type === "JSXFragment";
}

function jsxName(name: ESTree.JSXElementName): string {
  switch (name.type) {
    case "JSXIdentifier":
      return name.name;
    case "JSXNamespacedName":
      return `${name.namespace.name}:${name.name.name}`;
    case "JSXMemberExpression":
      return `${jsxName(name.object as ESTree.JSXElementName)}.${name.property.name}`;
  }
}

const isOverlay = (node: ESTree.Node | null | undefined): boolean => {
  const value = unwrap(node);
  return value?.type === "JSXElement" && OVERLAY.test(jsxName(value.openingElement.name));
};

/** Whether a function renders JSX (a component, or a render callback). */
function returnsJsx(fn: ESTree.Node): boolean {
  if (fn.type === "ArrowFunctionExpression" && fn.body.type !== "BlockStatement") return isJsx(fn.body as ESTree.Node);
  let found = false;
  const visit = (node: ESTree.Node) => {
    if (found || !node || typeof node !== "object") return;
    if (node.type === "ReturnStatement" && isJsx(node.argument)) found = true;
    if (node !== fn && (node.type === "FunctionDeclaration" || node.type === "FunctionExpression" || node.type === "ArrowFunctionExpression")) return;
    for (const [key, value] of Object.entries(node)) {
      if (key === "parent" || key === "loc" || key === "range") continue;
      for (const child of Array.isArray(value) ? value : [value]) if (child && typeof child === "object" && typeof child.type === "string") visit(child);
    }
  };
  visit(fn);
  return found;
}

export default defineRule({
  meta: {
    type: "suggestion",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/enforce-skeleton.md",
      description: "Loading content renders a skeleton with its final size, not nothing: content that pops in shifts the layout.",
    },
    messages: {
      empty:
        "`{{ condition }}` renders nothing while loading, then the content pops in and shifts the layout. Render a skeleton with the final size while loading.",
      earlyReturn:
        "Returning nothing while loading (`{{ condition }}`) makes the component pop in and shift the layout. Return a skeleton with the final size.",
      suspense: "`<Suspense>` {{ reason }} renders nothing while loading, then the content pops in and shifts the layout. Pass a skeleton: `fallback={<…Skeleton />}`.",
    },
    schema: [
      {
        type: "object",
        properties: {
          hooks: { type: "array", items: { type: "string" } },
          loadingPattern: { type: "string" },
          ignore: { type: "array", items: { type: "string" } },
        },
        additionalProperties: false,
      },
    ],
  },
  create(context) {
    const options = (context.options[0] ?? {}) as Options;
    if (fileMatches(context, options.ignore)) return {};
    if (!context.sourceCode.text.includes("<")) return {};
    const loading = new RegExp(options.loadingPattern ?? DEFAULT_LOADING);
    const extraHooks = new Set(options.hooks ?? []);
    const isQueryHook = (name: string | null) => name !== null && (extraHooks.has(name) || (QUERY_HOOK.test(name) && !/Suspense/.test(name)));

    /** Variables holding loading data (`undefined` while loading) and query result objects (`query.data`, `query.isLoading`). */
    const data = new Set<string>();
    const statuses = new Set<string>();
    const results = new Set<string>();
    const memberAccessed = new Set<string>();

    const logicals: ESTree.LogicalExpression[] = [];
    const conditionals: ESTree.ConditionalExpression[] = [];
    const ifs: { node: ESTree.IfStatement; consequent: ESTree.ReturnStatement }[] = [];

    /** Value of `node` while loading. */
    function evaluate(input: ESTree.Node | null | undefined): Value {
      const node = unwrap(input);
      if (!node) return UNKNOWN;
      switch (node.type) {
        case "Identifier":
          if (node.name === "undefined") return undefined;
          if (data.has(node.name)) return undefined;
          if (statuses.has(node.name)) return "pending";
          if (results.has(node.name)) return TRUTHY;
          if (loading.test(node.name)) return true;
          return UNKNOWN;
        case "Literal":
          return typeof node.value === "object" && node.value !== null ? UNKNOWN : (node.value as Value);
        case "MemberExpression": {
          const property = !node.computed && node.property.type === "Identifier" ? node.property.name : null;
          const object = unwrap(node.object as ESTree.Node);
          if (object?.type === "Identifier" && results.has(object.name) && memberAccessed.has(object.name)) {
            if (property === "data") return undefined;
            if (property === "status") return "pending";
            if (property === "isSuccess") return false;
          }
          const base = evaluate(object);
          if (base === undefined || base === null) return undefined;
          return property && loading.test(property) ? true : UNKNOWN;
        }
        case "UnaryExpression": {
          if (node.operator !== "!") return UNKNOWN;
          const value = truthiness(evaluate(node.argument as ESTree.Node));
          return value === UNKNOWN ? UNKNOWN : !value;
        }
        case "LogicalExpression": {
          const left = evaluate(node.left as ESTree.Node);
          const leftTruth = truthiness(left);
          if (node.operator === "&&") {
            if (leftTruth === false) return left;
            if (leftTruth === true) return evaluate(node.right as ESTree.Node);
            return truthiness(evaluate(node.right as ESTree.Node)) === false ? false : UNKNOWN;
          }
          if (node.operator === "||") {
            if (leftTruth === true) return left;
            if (leftTruth === false) return evaluate(node.right as ESTree.Node);
            return truthiness(evaluate(node.right as ESTree.Node)) === true ? TRUTHY : UNKNOWN;
          }
          if (left === UNKNOWN || left === TRUTHY) return left;
          return left === undefined || left === null ? evaluate(node.right as ESTree.Node) : left;
        }
        case "BinaryExpression": {
          if (!["===", "!==", "==", "!="].includes(node.operator)) return UNKNOWN;
          const left = evaluate(node.left as ESTree.Node);
          const right = evaluate(node.right as ESTree.Node);
          // Only presence (`=== undefined`, `== null`) and status (`=== "pending"`, `=== "success"`) checks; `data?.length === 0` is an empty state.
          const presence = (value: Value) => value === undefined || value === null;
          const status = (value: Value) => typeof value === "string";
          if (left === UNKNOWN || right === UNKNOWN) return UNKNOWN;
          let equal: boolean;
          if (presence(left) && presence(right)) equal = node.operator.length === 3 ? left === right : true;
          else if ((presence(left) && right === TRUTHY) || (presence(right) && left === TRUTHY)) equal = false;
          else if (status(left) && status(right) && LOADING_STATUS.has(left as string) && LOADING_STATUS.has(right as string)) equal = left === right;
          else return UNKNOWN;
          return node.operator.startsWith("!") ? !equal : equal;
        }
        case "CallExpression": {
          const callee = unwrap(node.callee as ESTree.Node);
          if (callee?.type === "Identifier" && callee.name === "Boolean" && node.arguments[0]) {
            const value = truthiness(evaluate(node.arguments[0] as ESTree.Node));
            return value === UNKNOWN ? UNKNOWN : value;
          }
          return UNKNOWN;
        }
        default:
          return UNKNOWN;
      }
    }

    const text = (node: ESTree.Node) => {
      const source = context.sourceCode.getText(node as Node).replace(/\s+/g, " ");
      return source.length > 60 ? `${source.slice(0, 57)}…` : source;
    };

    return {
      VariableDeclarator(node: ESTree.VariableDeclarator) {
        if (!node.init || !isQueryHook(calleeName(node.init as ESTree.Node))) return;
        if (node.id.type === "Identifier") {
          results.add(node.id.name);
        } else if (node.id.type === "ObjectPattern") {
          for (const property of node.id.properties) {
            if (property.type !== "Property" || property.key.type !== "Identifier") continue;
            const value = property.value.type === "AssignmentPattern" ? null : property.value;
            if (value?.type !== "Identifier") continue;
            if (property.key.name === "data") data.add(value.name);
            if (property.key.name === "status") statuses.add(value.name);
          }
        }
      },
      MemberExpression(node: ESTree.MemberExpression) {
        if (node.object.type === "Identifier" && !node.computed && node.property.type === "Identifier" && RESULT_PROPERTY.test(node.property.name)) {
          memberAccessed.add(node.object.name);
        }
      },
      LogicalExpression(node: ESTree.LogicalExpression) {
        // `{data && <Content />}`: nothing while loading.
        if (node.operator !== "&&" || !isJsx(node.right) || isOverlay(node.right)) return;
        if (unwrap(node.parent as ESTree.Node)?.type === "LogicalExpression") return;
        logicals.push(node);
      },
      ConditionalExpression(node: ESTree.ConditionalExpression) {
        // `{isLoading ? null : <Content />}`
        const consEmpty = isEmpty(node.consequent as ESTree.Node) && isJsx(node.alternate as ESTree.Node) && !isOverlay(node.alternate as ESTree.Node);
        const altEmpty = isEmpty(node.alternate as ESTree.Node) && isJsx(node.consequent as ESTree.Node) && !isOverlay(node.consequent as ESTree.Node);
        if (consEmpty || altEmpty) conditionals.push(node);
      },
      IfStatement(node: ESTree.IfStatement) {
        // `if (!data) return null;` in a component.
        const consequent = node.consequent.type === "BlockStatement" && node.consequent.body.length === 1 ? node.consequent.body[0] : node.consequent;
        if (consequent?.type !== "ReturnStatement" || !isEmpty(consequent.argument as ESTree.Node)) return;
        ifs.push({ node, consequent });
      },
      "Program:exit"() {
        if (logicals.length === 0 && conditionals.length === 0 && ifs.length === 0) return;
        // `const tasks = useQuery(api.tasks.list)` (Convex) is the data; `const query = useQuery({…})` used as `query.data` is an object.
        for (const name of results) if (!memberAccessed.has(name)) data.add(name);

        for (const node of logicals) {
          if (truthiness(evaluate(node.left as ESTree.Node)) !== false) continue;
          context.report({ messageId: "empty", node, data: { condition: text(node.left as ESTree.Node) } });
        }
        for (const node of conditionals) {
          const whileLoading = truthiness(evaluate(node.test as ESTree.Node));
          if (whileLoading === UNKNOWN) continue;
          const [shown, other] = whileLoading ? [node.consequent, node.alternate] : [node.alternate, node.consequent];
          if (!isEmpty(shown as ESTree.Node) || !isJsx(other as ESTree.Node) || isOverlay(other as ESTree.Node)) continue;
          context.report({ messageId: "empty", node, data: { condition: text(node.test as ESTree.Node) } });
        }
        for (const { node, consequent } of ifs) {
          if (truthiness(evaluate(node.test as ESTree.Node)) !== true) continue;
          const ancestors = context.sourceCode.getAncestors(node as Node) as unknown as ESTree.Node[];
          const fn = ancestors.findLast((ancestor) => ancestor.type === "FunctionDeclaration" || ancestor.type === "FunctionExpression" || ancestor.type === "ArrowFunctionExpression");
          if (!fn || !returnsJsx(fn)) continue;
          context.report({ messageId: "earlyReturn", node: consequent, data: { condition: text(node.test as ESTree.Node) } });
        }
      },
      JSXOpeningElement(node: ESTree.JSXOpeningElement) {
        // `<Suspense>` without a fallback, or `fallback={null}`.
        const name = jsxName(node.name);
        if (name !== "Suspense" && name !== "React.Suspense") return;
        const fallback = node.attributes.find((attribute) => attribute.type === "JSXAttribute" && attribute.name.type === "JSXIdentifier" && attribute.name.name === "fallback");
        if (node.attributes.some((attribute) => attribute.type === "JSXSpreadAttribute")) return;
        if (!fallback) {
          context.report({ messageId: "suspense", node: node.name, data: { reason: "without a fallback" } });
          return;
        }
        if (fallback.type !== "JSXAttribute" || fallback.value?.type !== "JSXExpressionContainer") return;
        const expression = fallback.value.expression;
        if (expression.type !== "JSXEmptyExpression" && isEmpty(expression as ESTree.Node)) {
          context.report({ messageId: "suspense", node: fallback, data: { reason: `with \`fallback={${context.sourceCode.getText(expression as Node)}}\`` } });
        }
      },
    };
  },
});
