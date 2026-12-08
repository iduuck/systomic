import { defineRule, type ESTree, type Fixer } from "@oxlint/plugins";
import { fileMatches } from "../utils/files.ts";

interface Options {
  /** Module `Temporal` must be imported from, for example `"temporal-polyfill"`. Unset: the global is fine. */
  source?: string;
  /** Allow `Date.now()` (a plain number for timings and keys). Default `true`. */
  allowDateNow?: boolean;
  /** Files where `Date` is fine (globs relative to the package root), for example `["src/db/**", "**\/*.test.ts"]`. */
  ignore?: string[];
}

const DATE_ONLY = /^\d{4}-\d{2}-\d{2}$/;
const LOCAL_DATE_TIME = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(:\d{2}(\.\d+)?)?$/;
const EPOCH_PROPERTIES = new Set(["epochMilliseconds", "epochNanoseconds"]);

function unwrap(node: ESTree.Node): ESTree.Node {
  let current = node;
  while (current.type === "ParenthesizedExpression" || current.type === "TSAsExpression" || current.type === "TSNonNullExpression") {
    current = current.expression;
  }
  return current;
}

function numberLiteral(node: ESTree.Node | undefined): number | null {
  if (!node) return null;
  const value = unwrap(node);
  return value.type === "Literal" && typeof value.value === "number" ? value.value : null;
}

export default defineRule({
  meta: {
    type: "suggestion",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/prefer-temporal.md",
      description: "Use Temporal instead of `Date`: immutable, 1-based months, explicit time zones and calendar dates.",
    },
    fixable: "code",
    messages: {
      now: "`new Date()` to `Temporal.Now.instant()` for a timestamp, `Temporal.Now.zonedDateTimeISO()` for local date and time, `Temporal.Now.plainDateISO()` for today.",
      dateOnlyString:
        '`new Date("{{ value }}")` is parsed as UTC midnight and can show the previous day locally. Use `Temporal.PlainDate.from("{{ value }}")`.',
      localString:
        '`new Date("{{ value }}")` is parsed in the local time zone. Use `Temporal.PlainDateTime.from("{{ value }}")`, or `Temporal.ZonedDateTime.from(...)` with an explicit zone.',
      parseString: "Parsing with `Date` depends on the string format. Use `Temporal.Instant.from(...)` for ISO timestamps with offset, `Temporal.PlainDate.from(...)` for dates.",
      components:
        "`new Date(year, month, …)` counts months from 0. Use `Temporal.PlainDate.from({{ example }})` (or `PlainDateTime`), where months start at 1.",
      epoch: "`new Date(ms)` to `Temporal.Instant.fromEpochMilliseconds(ms)`.",
      call: "`Date()` returns a string of the current time. Use `Temporal.Now.zonedDateTimeISO().toString()` or `toLocaleString()`.",
      dateNow: "`Date.now()` to `Temporal.Now.instant().epochMilliseconds`.",
      dateParse: "`Date.parse()` depends on the string format. Use `Temporal.Instant.from(...).epochMilliseconds`.",
      dateUtc: "`Date.UTC()` counts months from 0. Use `Temporal.ZonedDateTime.from({ ..., timeZone: \"UTC\" })` or `Temporal.PlainDateTime.from(...).toZonedDateTime(\"UTC\")`.",
      type: "`Date` mixes a moment in time with a local calendar date. Pick `Temporal.Instant` (a moment), `Temporal.ZonedDateTime` (a moment in a zone), `Temporal.PlainDate` (a calendar date) or `Temporal.PlainDateTime`.",
      instanceOf: "`instanceof Date` to `instanceof Temporal.Instant` / `Temporal.PlainDate` / … for the type you migrated to.",
      importTemporal: "Import `Temporal` from `{{ source }}`: Safari doesn't ship it natively yet.",
    },
    schema: [
      {
        type: "object",
        properties: {
          source: { type: "string" },
          allowDateNow: { type: "boolean" },
          ignore: { type: "array", items: { type: "string" } },
        },
        additionalProperties: false,
      },
    ],
  },
  create(context) {
    const options = (context.options[0] ?? {}) as Options;
    if (fileMatches(context, options.ignore)) return {};
    const allowDateNow = options.allowDateNow ?? true;
    const { sourceCode } = context;
    const fileText = sourceCode.text;
    const hasDate = fileText.includes("Date");
    const checkTemporal = Boolean(options.source) && fileText.includes("Temporal");
    if (!hasDate && !checkTemporal) return {};
    type ScopeNode = Parameters<typeof sourceCode.getScope>[0];
    /**
     * Not declared anywhere in this file (no import, class, variable or parameter of that name).
     * `isGlobalReference` needs configured globals, so walk the scopes instead.
     */
    const isGlobal = (node: ESTree.Node): boolean => {
      if (node.type !== "Identifier") return false;
      let scope: ReturnType<typeof sourceCode.getScope> | null = sourceCode.getScope(node as unknown as ScopeNode);
      while (scope) {
        const variable = scope.set.get(node.name);
        if (variable && variable.defs.length > 0) return false;
        scope = scope.upper;
      }
      return true;
    };

    /** `Date` that refers to the global, not a local class or import named `Date`. */
    const isGlobalDate = (node: ESTree.Node): boolean =>
      node.type === "Identifier" && node.name === "Date" && isGlobal(node);

    function checkConstruction(node: ESTree.NewExpression) {
      const args = node.arguments as ESTree.Node[];
      if (args.length === 0) {
        context.report({ messageId: "now", node });
        return;
      }
      if (args.length === 1) {
        const arg = unwrap(args[0] as ESTree.Node);
        // Converting back at a boundary: `new Date(instant.epochMilliseconds)`.
        if (
          arg.type === "MemberExpression" &&
          !arg.computed &&
          arg.property.type === "Identifier" &&
          EPOCH_PROPERTIES.has(arg.property.name)
        ) {
          return;
        }
        if (arg.type === "Literal" && typeof arg.value === "string") {
          const value = arg.value;
          const messageId = DATE_ONLY.test(value) ? "dateOnlyString" : LOCAL_DATE_TIME.test(value) ? "localString" : "parseString";
          context.report({ messageId, node, data: { value } });
          return;
        }
        if (arg.type === "TemplateLiteral") {
          context.report({ messageId: "parseString", node });
          return;
        }
        context.report({ messageId: "epoch", node });
        return;
      }
      const [year, month, day] = [numberLiteral(args[0]), numberLiteral(args[1]), numberLiteral(args[2])];
      const example =
        year !== null && month !== null
          ? `{ year: ${year}, month: ${month + 1}, day: ${day ?? 1} }`
          : "{ year, month: month + 1, day }";
      context.report({ messageId: "components", node, data: { example } });
    }

    let importReported = false;
    let temporalImported = false;
    const program = sourceCode.ast as unknown as ESTree.Program;
    if (options.source) {
      temporalImported = program.body.some(
        (statement) =>
          statement.type === "ImportDeclaration" &&
          statement.specifiers.some((specifier) => specifier.local.name === "Temporal"),
      );
    }

    const visitors: Record<string, (node: never) => void> = {};
    if (hasDate) {
      visitors.NewExpression = (node: ESTree.NewExpression) => {
        if (isGlobalDate(node.callee as ESTree.Node)) checkConstruction(node);
      };
      visitors.CallExpression = (node: ESTree.CallExpression) => {
        const callee = node.callee as ESTree.Node;
        if (callee.type === "Identifier") {
          if (isGlobalDate(callee)) context.report({ messageId: "call", node });
          return;
        }
        if (callee.type !== "MemberExpression" || callee.computed || callee.property.type !== "Identifier") return;
        const method = callee.property.name;
        if (method === "now") {
          if (!allowDateNow && isGlobalDate(callee.object)) context.report({ messageId: "dateNow", node });
        } else if (method === "parse") {
          if (isGlobalDate(callee.object)) context.report({ messageId: "dateParse", node });
        } else if (method === "UTC") {
          if (isGlobalDate(callee.object)) context.report({ messageId: "dateUtc", node });
        }
      };
      visitors.BinaryExpression = (node: ESTree.BinaryExpression) => {
        if (node.operator === "instanceof" && isGlobalDate(node.right)) context.report({ messageId: "instanceOf", node });
      };
      visitors.TSTypeReference = (node: ESTree.TSTypeReference) => {
        if (node.typeName.type === "Identifier" && node.typeName.name === "Date") {
          // A type named `Date` declared or imported in this file is not the global one.
          const local = program.body.some(
            (statement) =>
              (statement.type === "ImportDeclaration" && statement.specifiers.some((s) => s.local.name === "Date")) ||
              ((statement.type === "TSTypeAliasDeclaration" || statement.type === "TSInterfaceDeclaration" || statement.type === "ClassDeclaration") &&
                statement.id?.name === "Date"),
          );
          if (!local) context.report({ messageId: "type", node });
        }
      };
    }
    if (checkTemporal && !temporalImported) {
      const source = options.source as string;
      visitors.Identifier = (node: ESTree.IdentifierReference) => {
        if (node.name !== "Temporal") return;
        if (!isGlobal(node)) return;
        context.report({
          messageId: "importTemporal",
          node,
          data: { source },
          // One fix per file: add the import once.
          fix: importReported
            ? undefined
            : (fixer: Fixer) => fixer.insertTextBeforeRange([0, 0], `import { Temporal } from "${source}";\n`),
        });
        importReported = true;
      };
    }
    return visitors;
  },
});
