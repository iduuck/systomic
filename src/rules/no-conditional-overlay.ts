import { defineRule, type ESTree, type Fixer, type Node } from "@oxlint/plugins";
import { componentHasTag } from "../utils/components.ts";
import {
  collectConditionPaths,
  hasAttribute,
  jsxName,
  openPropState,
  overlayResolver,
  PART,
  pathsOverlap,
  TAG,
  unwrap,
} from "../utils/overlays.ts";

interface Options {
  /** Regex for overlay component names. Matches count wherever the component comes from. */
  overlayPattern?: string;
  /** Extra overlay component names. */
  overlays?: string[];
  /** Regex for names that look like open state, for `if (!open) return null`. */
  openStatePattern?: string;
}

const DEFAULT_OPEN_STATE = "(^is|^show|open|visible|shown|^selected|^active|^editing)";
const DEFAULT_OPEN_STATE_REGEX = new RegExp(DEFAULT_OPEN_STATE, "i");

/** Identifiers read in an expression. */
function identifiers(node: ESTree.Node | null | undefined, out: string[] = []): string[] {
  if (!node) return out;
  switch (node.type) {
    case "Identifier":
      out.push(node.name);
      break;
    case "UnaryExpression":
      identifiers(node.argument, out);
      break;
    case "LogicalExpression":
    case "BinaryExpression":
      identifiers(node.left as ESTree.Node, out);
      identifiers(node.right, out);
      break;
    case "MemberExpression":
      identifiers(node.object, out);
      if (!node.computed && node.property.type === "Identifier") out.push(node.property.name);
      break;
    case "CallExpression":
      identifiers(node.callee as ESTree.Node, out);
      break;
    case "ParenthesizedExpression":
    case "TSNonNullExpression":
      identifiers(node.expression, out);
      break;
    default:
      break;
  }
  return out;
}

/** `return null`, `return`, `return false` and `return <></>` all render nothing. */
function returnsNothing(statement: ESTree.Node | null | undefined): boolean {
  if (!statement) return false;
  if (statement.type === "BlockStatement") return statement.body.length === 1 && returnsNothing(statement.body[0]);
  if (statement.type !== "ReturnStatement") return false;
  const argument = unwrap(statement.argument as ESTree.Node | null);
  if (!argument) return true;
  if (argument.type === "Literal") return argument.value === null || argument.value === false;
  if (argument.type === "Identifier") return argument.name === "undefined";
  return argument.type === "JSXFragment" && argument.children.every((child) => child.type === "JSXText" && child.value.trim() === "");
}

export default defineRule({
  meta: {
    type: "problem",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/no-conditional-overlay.md",
      description:
        "Dialogs, sheets, popovers and menus stay mounted and open through `open`, instead of being rendered conditionally, so they can animate out and restore focus.",
    },
    hasSuggestions: true,
    messages: {
      conditional:
        "`<{{ name }}>` is rendered conditionally, so it can't animate out or return focus. Always render it and pass the condition to `open` (with `onOpenChange`).",
      earlyReturn:
        "This early return unmounts `<{{ name }}>` instead of closing it. Always render it and pass the condition to `open` (with `onOpenChange`).",
      useOpen: "Always render it and pass `{{ condition }}` to `open`",
    },
    schema: [
      {
        type: "object",
        properties: {
          overlayPattern: { type: "string" },
          overlays: { type: "array", items: { type: "string" } },
          openStatePattern: { type: "string" },
        },
        additionalProperties: false,
      },
    ],
  },
  create(context) {
    if (!context.sourceCode.text.includes("<")) return {};
    const options = (context.options[0] ?? {}) as Options;
    const openState = options.openStatePattern ? new RegExp(options.openStatePattern, "i") : DEFAULT_OPEN_STATE_REGEX;
    const resolver = overlayResolver(context, options);
    const { current, extra, fallbackPattern, isOverlayElement, selfTriggered, settings } = resolver;

    /** The overlay element a branch renders: the element itself or a direct child of a fragment. */
    function overlayIn(node: ESTree.Node | null | undefined): ESTree.JSXElement | null {
      const branch = unwrap(node);
      if (!branch) return null;
      if (branch.type === "JSXElement") return isOverlayElement(branch) ? branch : null;
      if (branch.type === "JSXFragment") {
        for (const child of branch.children) {
          const found = child.type === "JSXElement" ? overlayIn(child as ESTree.Node) : null;
          if (found) return found;
        }
      }
      return null;
    }

    function inJsx(node: ESTree.Node): boolean {
      const parent = node.parent as ESTree.Node | undefined;
      return parent?.type === "JSXExpressionContainer" || parent?.type === "ParenthesizedExpression" || parent?.type === "ReturnStatement" || parent?.type === "ArrowFunctionExpression";
    }

    function reportConditional(node: ESTree.Node, overlay: ESTree.JSXElement, condition: ESTree.Node | null) {
      const name = jsxName(overlay.openingElement.name);
      const suggest = [];
      const container = node.parent as ESTree.Node | undefined;
      if (
        condition?.type === "Identifier" &&
        // Components that are overlays only by what they render may not take `open`.
        (extra.has(name) || fallbackPattern.test(name) || (!name.includes(".") && componentHasTag(current(), name, TAG, settings))) &&
        // Parts (`Dialog.Content`) are opened by their root; only roots and app components take `open`.
        !PART.test(name) &&
        !hasAttribute(overlay, "open") &&
        unwrap((node as ESTree.LogicalExpression).right) === overlay &&
        container?.type === "JSXExpressionContainer"
      ) {
        const text = context.sourceCode.getText(overlay as Node);
        const nameEnd = overlay.openingElement.name.end - overlay.start;
        const replacement = `${text.slice(0, nameEnd)} open={${condition.name}}${text.slice(nameEnd)}`;
        suggest.push({
          messageId: "useOpen",
          data: { condition: condition.name },
          fix: (fixer: Fixer) => fixer.replaceText(container as Node, replacement),
        });
      }
      context.report({ messageId: "conditional", node, data: { name }, suggest });
    }

    function conditionControlsOverlay(condition: ESTree.Node | null | undefined, overlay: ESTree.JSXElement): boolean {
      const state = openPropState(overlay);
      if (state.kind === "always-false") return false;
      if (state.kind === "dynamic") {
        return pathsOverlap(collectConditionPaths(condition), state.paths);
      }
      return true;
    }

    function checkFunction(fn: ESTree.Function | ESTree.ArrowFunctionExpression) {
      const body = fn.body as ESTree.Node | null;
      if (body?.type !== "BlockStatement") return;
      const last = [...body.body].reverse().find((statement) => statement.type === "ReturnStatement") as ESTree.ReturnStatement | undefined;
      const overlay = last ? overlayIn(last.argument as ESTree.Node | null) : null;
      if (!overlay || selfTriggered(current(), overlay, 0)) return;
      const state = openPropState(overlay);
      if (state.kind === "always-false") return;
      for (const statement of body.body) {
        if (statement === last) break;
        if (statement.type !== "IfStatement" || !returnsNothing(statement.consequent as ESTree.Node)) continue;
        const shouldReport =
          state.kind === "dynamic"
            ? pathsOverlap(collectConditionPaths(statement.test), state.paths)
            : identifiers(statement.test).some((name) => openState.test(name));
        if (shouldReport) {
          context.report({ messageId: "earlyReturn", node: statement, data: { name: jsxName(overlay.openingElement.name) } });
        }
      }
    }

    return {
      LogicalExpression(node: ESTree.LogicalExpression) {
        if (node.operator !== "&&" || !inJsx(node)) return;
        const overlay = overlayIn(node.right);
        if (overlay && !selfTriggered(current(), overlay, 0) && conditionControlsOverlay(node.left, overlay)) {
          reportConditional(node, overlay, unwrap(node.left));
        }
      },
      ConditionalExpression(node: ESTree.ConditionalExpression) {
        if (!inJsx(node)) return;
        const consequent = overlayIn(node.consequent);
        const alternate = overlayIn(node.alternate);
        // `isMobile ? <Drawer /> : <Dialog />` picks an overlay, it doesn't open one.
        if (consequent && alternate) return;
        const overlay = consequent ?? alternate;
        if (overlay && !selfTriggered(current(), overlay, 0) && conditionControlsOverlay(node.test, overlay)) {
          reportConditional(node, overlay, null);
        }
      },
      FunctionDeclaration: checkFunction,
      FunctionExpression: checkFunction,
      ArrowFunctionExpression: checkFunction,
    };
  },
});
