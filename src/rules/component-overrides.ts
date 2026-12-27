import path from "node:path";
import { defineRule, type ESTree } from "@oxlint/plugins";
import { allowsAll, type ChildPolicies, describePolicy, forbidsProp, type Policy, policyMatcher, type PropPolicy } from "../utils/annotations.ts";
import { classMatcher, styleMatcher } from "../utils/class-groups.ts";
import { classLoc, classLiteralsOfAttribute, currentModule, DEFAULT_ATTRIBUTES, DEFAULT_CALLEES, resolveSettings, splitClasses } from "../utils/classes.ts";
import { childPoliciesOfComponent, policyOfComponent } from "../utils/components.ts";
import { CssLookup } from "../utils/css.ts";
import { jsxName } from "../utils/jsx.ts";
import { importedName, type ParsedModule } from "../utils/modules.ts";
import { DEFAULT_STYLE_ATTRIBUTES, isStylexProps, StyleResolver, styleEntries } from "../utils/styles.ts";

interface Options {
  attributes?: string[];
  callees?: string[];
  styleAttributes?: string[];
}

function attributeName(node: ESTree.JSXAttribute): string {
  return node.name.type === "JSXIdentifier" ? node.name.name : `${node.name.namespace.name}:${node.name.name.name}`;
}

/** Static string value of a JSX attribute, or `undefined` if it is computed. */
function staticValue(node: ESTree.JSXAttribute): string | undefined {
  const value = node.value;
  if (!value) return "true";
  if (value.type === "Literal") return String(value.value);
  if (value.type !== "JSXExpressionContainer") return undefined;
  const expr = value.expression;
  if (expr.type === "Literal" && expr.value !== null) return String(expr.value);
  if (expr.type === "TemplateLiteral" && expr.expressions.length === 0) return expr.quasis[0]?.value.cooked ?? undefined;
  return undefined;
}

export default defineRule({
  meta: {
    type: "problem",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/component-overrides.md",
      description:
        "Enforce the `@systomic-allow` and `@systomic-disallow` annotations of a component (which classes, style properties and prop values call sites may pass), and the `@systomic-child-allow` / `@systomic-child-disallow` annotations of a parent for components inside it.",
    },
    messages: {
      propNotAllowed: "`<{{ component }}>` doesn't accept `{{ prop }}` from call sites (see {{ file }}).",
      classNotAllowed:
        "`<{{ component }}>` doesn't accept `{{ found }}` (allowed classes: {{ allowed }}). It changes how the component looks; use a prop or variant instead.",
      styleNotAllowed: "`<{{ component }}>` doesn't accept `{{ property }}` in `{{ prop }}`. Allowed: {{ allowed }}.",
      valueNotAllowed: "`<{{ component }}>` doesn't accept {{ prop }}=`{{ found }}`. Allowed: {{ allowed }}.",
      childPropNotAllowed: "`<{{ component }}>` inside `<{{ parent }}>` doesn't accept `{{ prop }}` (see {{ file }}).",
      childClassNotAllowed: "`<{{ component }}>` inside `<{{ parent }}>` doesn't accept `{{ found }}` (allowed classes: {{ allowed }}).",
      childStyleNotAllowed: "`<{{ component }}>` inside `<{{ parent }}>` doesn't accept `{{ property }}` in `{{ prop }}`. Allowed: {{ allowed }}.",
      childValueNotAllowed: "`<{{ component }}>` inside `<{{ parent }}>` doesn't accept {{ prop }}=`{{ found }}`. Allowed: {{ allowed }}.",
    },
    schema: [
      {
        type: "object",
        properties: {
          attributes: { type: "array", items: { type: "string" } },
          callees: { type: "array", items: { type: "string" } },
          styleAttributes: { type: "array", items: { type: "string" } },
        },
        additionalProperties: false,
      },
    ],
  },
  create(context) {
    const options = (context.options[0] ?? {}) as Options;
    const classAttributes = options.attributes ?? DEFAULT_ATTRIBUTES;
    const callees = options.callees ?? DEFAULT_CALLEES;
    const styleAttributes = options.styleAttributes ?? DEFAULT_STYLE_ATTRIBUTES;
    const styles = new StyleResolver(context.sourceCode.ast as unknown as ESTree.Program);
    const css = CssLookup.for(context);
    const settings = resolveSettings(context);
    const cwd = context.cwd;

    let current: ParsedModule | null = null;
    const getCurrent = (): ParsedModule => (current ??= currentModule(context));

    /**
     * Report style declarations the policy doesn't allow. Inline objects are reported on the declaration,
     * StyleX styles (declared elsewhere in the file) on the attribute that passes them.
     */
    function checkStyles(
      objects: ESTree.ObjectExpression[],
      attribute: ESTree.JSXAttribute | ESTree.JSXSpreadAttribute,
      prop: string,
      rule: PropPolicy,
      component: string,
      parent: string | null,
    ) {
      const matches = styleMatcher(rule);
      const allowed = describePolicy(rule);
      const reported = new Set<string>();
      for (const object of objects) {
        const inline = object.start >= attribute.start && object.end <= attribute.end;
        for (const entry of styleEntries(object)) {
          if (matches(entry.name)) continue;
          if (!inline) {
            if (reported.has(entry.name)) continue;
            reported.add(entry.name);
          }
          context.report({
            messageId: parent ? "childStyleNotAllowed" : "styleNotAllowed",
            node: inline ? entry.property : attribute,
            data: { component, parent: parent ?? "", property: entry.name, prop, allowed },
          });
        }
      }
    }

    /**
     * CSS-module classes (`className={styles.big}`): the declarations behind them must fit the same groups,
     * for example `placement` allows `margin-top` but not `height`. `@apply`'d utilities are checked like classes.
     */
    function checkModuleClasses(
      opening: ESTree.JSXOpeningElement,
      attribute: ESTree.JSXAttribute,
      rule: PropPolicy,
      component: string,
      parent: string | null,
    ) {
      const sheet = css.ofElement({ ...opening, attributes: [attribute] } as ESTree.JSXOpeningElement, classAttributes, callees);
      const matchesStyle = styleMatcher(rule);
      const matchesClass = classMatcher(rule);
      const allowed = describePolicy(rule);
      const reported = new Set<string>();
      const report = (found: string) => {
        if (reported.has(found)) return;
        reported.add(found);
        context.report({
          messageId: parent ? "childClassNotAllowed" : "classNotAllowed",
          node: attribute,
          data: { component, parent: parent ?? "", allowed, found },
        });
      };
      for (const declaration of sheet.declarations) {
        if (declaration.fromModule && !matchesStyle(declaration.prop)) report(`.${declaration.className} { ${declaration.prop} }`);
      }
      for (const { token, className, fromModule } of sheet.appliedFrom) {
        if (fromModule && !matchesClass(token.utility)) report(`.${className} { @apply ${token.raw} }`);
      }
    }

    /**
     * Check the attributes of `node` against `policy`: the component's own (`parent` is `null`) or the one
     * an enclosing `parent` sets for it through `@systomic-child-allow`.
     */
    function checkAttributes(node: ESTree.JSXOpeningElement, policy: Policy, component: string, parent: string | null, file: string) {
    for (const attribute of node.attributes) {
      if (attribute.type === "JSXSpreadAttribute") {
        // `{...stylex.props(...)}` passes `className` + `style`; governed by the `style` annotation.
        const rule = policy.get("style");
        if (!rule || allowsAll(rule) || !isStylexProps(attribute.argument, styles.imports)) continue;
        if (forbidsProp(rule)) {
          context.report({ messageId: parent ? "childPropNotAllowed" : "propNotAllowed", node: attribute, data: { component, parent: parent ?? "", prop: "style", file } });
          continue;
        }
        checkStyles(styles.objectsOf(attribute.argument), attribute, "style", rule, component, parent);
        continue;
      }
      const prop = attributeName(attribute);
      const rule = policy.get(prop);
      if (!rule || allowsAll(rule)) continue;

      if (forbidsProp(rule)) {
        context.report({ messageId: parent ? "childPropNotAllowed" : "propNotAllowed", node: attribute, data: { component, parent: parent ?? "", prop, file } });
        continue;
      }

      if (classAttributes.includes(prop)) {
        const matches = classMatcher(rule);
        const allowed = describePolicy(rule);
        for (const literal of classLiteralsOfAttribute(context, attribute, callees)) {
          for (const token of splitClasses(literal.value)) {
            if (matches(token.utility)) continue;
            context.report({
              messageId: parent ? "childClassNotAllowed" : "classNotAllowed",
              // Report where the classes are passed, not where a shared variable defines them.
              loc: literal.via ? literal.via.loc : classLoc(context, literal, token),
              data: { component, parent: parent ?? "", allowed, found: token.raw },
            });
          }
        }
        checkModuleClasses(node, attribute, rule, component, parent);
        continue;
      }

      if (styleAttributes.includes(prop)) {
        const value = attribute.value;
        if (value?.type !== "JSXExpressionContainer") continue;
        checkStyles(styles.objectsOf(value.expression), attribute, prop, rule, component, parent);
        continue;
      }

      const found = staticValue(attribute);
      if (found === undefined || policyMatcher(rule, (value) => (input: string) => input === value)(found)) continue;
      context.report({
        messageId: parent ? "childValueNotAllowed" : "valueNotAllowed",
        node: attribute,
        data: { component, parent: parent ?? "", prop, allowed: describePolicy(rule), found },
      });
    }
    }

    /** Enclosing components with child policies, outermost first. */
    const parents: Array<{ name: string; policies: ChildPolicies; file: string; element: ESTree.JSXElement }> = [];

    /** Names a child can be listed under: as written, as imported (`Button as Btn`), and `UI.Button` -> `Button`. */
    function childNames(tag: string): string[] {
      const names = [tag];
      const dot = tag.indexOf(".");
      const root = dot === -1 ? tag : tag.slice(0, dot);
      const rest = dot === -1 ? null : tag.slice(dot + 1);
      const imported = importedName(getCurrent(), root);
      if (imported === "*") {
        if (rest) names.push(rest);
      } else if (imported && imported !== "default") {
        names.push(rest ? `${imported}.${rest}` : imported);
      }
      return names;
    }

    return {
      JSXElement(node: ESTree.JSXElement) {
        const tag = jsxName(node.openingElement.name);
        if (!/^[A-Z]/.test(tag)) return;
        if (parents.length > 0) {
          const names = childNames(tag);
          for (const parent of parents) {
            const policy = names.map((name) => parent.policies.get(name)).find(Boolean);
            if (policy) checkAttributes(node.openingElement, policy, tag, parent.name, parent.file);
          }
        }
        // Only plain names: `<Dialog.Footer>` must not pick up the annotations of `Dialog`.
        if (tag.includes(".")) return;
        const resolved = childPoliciesOfComponent(getCurrent(), tag, settings);
        if (resolved) {
          const file = path.relative(cwd, resolved.file) || path.basename(resolved.file);
          parents.push({ name: tag, policies: resolved.policies, file, element: node });
        }
      },
      "JSXElement:exit"(node: ESTree.JSXElement) {
        if (parents.at(-1)?.element === node) parents.pop();
      },
      JSXOpeningElement(node: ESTree.JSXOpeningElement) {
        if (node.name.type !== "JSXIdentifier" || !/^[A-Z]/.test(node.name.name)) return;
        const component = node.name.name;
        const resolved = policyOfComponent(getCurrent(), component, settings);
        if (!resolved) return;
        const file = path.relative(cwd, resolved.file) || path.basename(resolved.file);
        checkAttributes(node, resolved.policy, component, null, file);
      },
    };
  },
});
