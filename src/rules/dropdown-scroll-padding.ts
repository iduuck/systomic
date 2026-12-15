import { defineRule, type ESTree, type Fixer } from "@oxlint/plugins";
import { type ClassOptions, DEFAULT_ATTRIBUTES, DEFAULT_CALLEES, classLiteralsOfAttribute, formatClass, hasUnresolvedClasses, splitClasses, type ClassToken } from "../utils/classes.ts";
import { categoryOfName, categoryOfRole, type DropdownLink, isListPart, isPopoverOnly, kebabName, resolveDropdownKind } from "../utils/durations.ts";
import { DEFAULT_STYLE_ATTRIBUTES, type StyleEntry, type StyleOptions, StyleResolver, staticStyleValue, styleEntries } from "../utils/styles.ts";

interface Options extends ClassOptions, StyleOptions {
  /** Extra component names that are dropdown lists (`["PeoplePicker"]`). */
  components?: string[];
}

const OVERFLOW_CLASS = /^overflow(-y)?-(auto|scroll)$/;
const BLOCK_PADDING_CLASS = /^(p|py|pt|pb)-(.+)$/;
const SCROLL_PADDING_CLASS = /^scroll-(p|py|pt|pb)-/;
const ZERO = /^(0|0px|\[0(px)?\])$/;
const BLOCK_PADDING_STYLES = new Set(["padding", "paddingBlock", "paddingTop", "paddingBottom", "paddingBlockStart", "paddingBlockEnd"]);
const SCROLL_PADDING_STYLES = /^scrollPadding/;

/** `ScrollArea`, `ScrollArea.Viewport`: scroll without an overflow class. Root, scrollbar and content parts don't. */
const SCROLL_AREA = /(^|-)scroll-area(-|$)/;
const SCROLL_AREA_PART = /(^|-)(root|scrollbar|scroll-bar|thumb|corner|content)$/;
/** A descendant variant naming the content wrapper (`**:data-[slot=scroll-area-content]`), not items in it (`menu-item-content`). */
const WRAPPER_SELECTOR = /^(?!.*(^|[-_.=[:])(item|option|row|cell)($|[-_\]:])).*(^|[-_.=[:])(content|viewport|wrapper|inner)($|[-_\]:])/;
/** Variants that style children instead of the element: `*:`, `**:`, `[&>div]:`, `[&_li]:`. Not siblings (`[&+div]`). */
// `[&[data-state=open]_div]`, `[&:not(.x)>div]`: a condition on the element, then a combinator to a child.
// Combinators inside `:has(>input)`, `:not(.a_.b)` or `[data-x=a_b]` are conditions on the element itself.
const CHILD_VARIANT = { test: (variant: string) => variant === "*" || variant === "**" || (/^\[&.*\]$/.test(variant) && /[>_]/.test(withoutGroups(variant.slice(2, -1)))) };

/** `[data-x=a_b]:has(>input)>div` to `>div`: drops bracket and parenthesis groups. */
function withoutGroups(selector: string): string {
  let out = "";
  let depth = 0;
  for (const char of selector) {
    if (char === "(" || char === "[") depth++;
    else if (char === ")" || char === "]") depth = Math.max(0, depth - 1);
    else if (depth === 0) out += char;
  }
  return out;
}

const ITEM_ROLES = new Set(["option", "menuitem", "menuitemcheckbox", "menuitemradio"]);
const FOCUSABLE_ELEMENTS = new Set(["button", "input", "select", "textarea", "summary"]);
/** `Select.Item`, `CommandItem`, `Button`, `NavLink`. */
const ITEM_COMPONENT = /(^|-)(item|option|button|link|input|textarea|checkbox|radio|switch)$/;
/** Icon packages (not local paths or aliases such as `@/components/icon-button`). */
const ICON_PACKAGE = /^(lucide-react|lucide-preact|lucide-solid|@heroicons\/|@phosphor-icons\/|phosphor-react|@tabler\/icons|react-feather|react-icons|@radix-ui\/react-icons|@mui\/icons-material|@iconify\/|@fortawesome\/)/;
/** `Close`, `Close popover`; not `Close tab` or `Dismiss notification`, which act on something. */
const CLOSE_LABEL = /^(close|dismiss)( (popover|dialog|menu|panel|popup|sheet))?$/i;
/** `PopoverClose`, `Dialog.Close`, `CloseButton`; not `CloseReasonPicker`. */
const CLOSE = /(^|-)(close|dismiss)(-button|-trigger)?$/;
/** How deep to follow components defined in the same file (`<Entry>` rendering a `<button>`). */
const COMPONENT_DEPTH = 3;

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

function attributeNamed(element: ESTree.JSXOpeningElement, names: string[]): ESTree.JSXAttribute | null {
  for (const attribute of element.attributes) {
    if (attribute.type === "JSXAttribute" && attribute.name.type === "JSXIdentifier" && names.includes(attribute.name.name)) return attribute;
  }
  return null;
}

function stringValue(attribute: ESTree.JSXAttribute | null): string | null {
  const value = attribute?.value;
  if (value?.type === "Literal" && typeof value.value === "string") return value.value;
  if (value?.type === "JSXExpressionContainer" && value.expression.type === "Literal" && typeof value.expression.value === "string") return value.expression.value;
  return null;
}

/** The first of `names` (in that order) on the element, wherever it sits among the attributes. */
function firstAttribute(element: ESTree.JSXOpeningElement, names: string[]): ESTree.JSXAttribute | null {
  for (const name of names) {
    const found = attributeNamed(element, [name]);
    if (found) return found;
  }
  return null;
}

/** `Select.Viewport`, `ScrollArea.Viewport`: viewports that scroll a list; not `NavigationMenu.Viewport` or `CarouselViewport`. */
const isListViewport = (kebab: string) =>
  /(^|-)viewport$/.test(kebab) && (SCROLL_AREA.test(kebab) || /(^|-)(select|combobox|listbox|autocomplete|command|dropdown-menu|context-menu)(-|$)/.test(kebab));

/** Index of the first variant that styles children (`*`, `**`, `[&>div]`), or -1. */
const childVariantIndex = (token: ClassToken) => token.variants.findIndex((variant) => CHILD_VARIANT.test(variant));

/** Pseudo-element variants: padding there isn't around the content. */
const PSEUDO_ELEMENT = /^(before|after|placeholder|file|marker|selection|backdrop|first-letter|first-line)$/;
/** Variants that select the element they follow (state, attributes, position); others (breakpoints, `@md`, `supports-*`) are about the page. */
const SELECTOR_VARIANT =
  /^(\[(?!@)|\*|data-|aria-|has-|not-|in-|group|peer|nth-|first|last|only|odd|even|hover|focus|active|visited|target|disabled|enabled|checked|indeterminate|default|required|valid|invalid|user-|open|empty|placeholder|read-|autofill|before|after|marker|selection|file|backdrop|details-content)/;

/**
 * `p-1` to `scroll-py-1`, `md:pt-2` to `md:scroll-pt-2`, `*:p-1` and `**:data-[slot=content]:p-1` to `scroll-py-1`,
 * `*:md:py-2` to `md:scroll-py-2`: after a child variant, only variants about the page still apply to the scroll container.
 */
function scrollPaddingFor(token: ClassToken): string {
  const [, side, value] = BLOCK_PADDING_CLASS.exec(token.utility) as RegExpExecArray;
  const scrollSide = side === "p" ? "py" : (side as string);
  const child = childVariantIndex(token);
  const variants =
    child === -1 ? token.variants : [...token.variants.slice(0, child), ...token.variants.slice(child + 1).filter((variant) => !SELECTOR_VARIANT.test(variant))];
  return formatClass({ variants, utility: `scroll-${scrollSide}-${value}`, important: false, negative: false });
}

/** Vertical padding of the element (or a child), not of a pseudo-element (`before:py-2`). */
const isBlockPadding = (token: ClassToken) => {
  const match = BLOCK_PADDING_CLASS.exec(token.utility);
  return match !== null && !ZERO.test(match[2] as string) && !token.negative && !token.variants.some((variant) => PSEUDO_ELEMENT.test(variant));
};

/** Open state of a popup (`data-[state=open]`, `data-open`, `open`): always on while its list is visible. */
const OPEN_VARIANT = /^(open|data-open|data-\[state=open\]|group-data-\[state=open\].*|aria-expanded)$/;

/**
 * Whether padding on content (a wrapper or a child variant) holds while the list shows: page variants and the open state
 * do; interaction or position (`hover:`, `first:`, `group-hover:`) make it conditional, so it doesn't count.
 */
const holdsOnContent = (variants: string[]) =>
  // Another child variant (`*:*:p-1`, `*:[&_li]:p-1`) pads the items; `[&:hover]` is a condition like `hover:`.
  variants.every((variant) => !SELECTOR_VARIANT.test(variant) || OPEN_VARIANT.test(variant) || variant.startsWith("data-[slot="));

/** The child nodes of an AST node, for walking it. */
function childNodes(node: Record<string, unknown>): unknown[] {
  const out: unknown[] = [];
  for (const key in node) {
    if (key === "parent" || key === "loc" || key === "range") continue;
    const value = node[key];
    if (!value || typeof value !== "object") continue;
    if (Array.isArray(value)) {
      for (let i = 0; i < value.length; i++) out.push(value[i]);
    } else {
      out.push(value);
    }
  }
  return out;
}

/** Children that are elements, unwrapping fragments; `null` when other content (text, expressions) sits beside them. */
function elementChildren(node: ESTree.JSXElement | ESTree.JSXFragment): ESTree.JSXElement[] | null {
  const out: ESTree.JSXElement[] = [];
  for (const child of node.children) {
    if (child.type === "JSXText" && child.value.trim() === "") continue;
    if (child.type === "JSXExpressionContainer" && child.expression.type === "JSXEmptyExpression") continue;
    if (child.type === "JSXElement") out.push(child);
    else if (child.type === "JSXFragment") {
      const inner = elementChildren(child);
      if (inner === null) return null;
      out.push(...inner);
    } else return null;
  }
  return out;
}

type Padding = { tokens: ClassToken[]; style: StyleEntry | null };

export default defineRule({
  meta: {
    type: "suggestion",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/dropdown-scroll-padding.md",
      description:
        "Scrolling dropdown lists (select, combobox, menu) with vertical padding need matching scroll padding, so items scrolled into view keep the gap to the edge.",
    },
    fixable: "code",
    messages: {
      missing:
        "`<{{ name }}>` scrolls and has `{{ padding }}`, but no scroll padding: an item scrolled into view with the keyboard sits flush against the edge. Add `{{ replacement }}`.",
      missingContent:
        "`<{{ name }}>` scrolls and its content has `{{ padding }}`, but no scroll padding: an item scrolled into view with the keyboard sits flush against the edge. Add `{{ replacement }}` to `<{{ name }}>`.",
      missingViewport:
        "`<{{ name }}>` scrolls in its viewport and has `{{ padding }}`, but no scroll padding: an item scrolled into view with the keyboard sits flush against the edge. Add `{{ replacement }}` to the viewport.",
    },
    schema: [
      {
        type: "object",
        properties: {
          components: { type: "array", items: { type: "string" } },
          attributes: { type: "array", items: { type: "string" } },
          callees: { type: "array", items: { type: "string" } },
          styleAttributes: { type: "array", items: { type: "string" } },
        },
        additionalProperties: false,
      },
    ],
  },
  create(context) {
    if (!context.sourceCode.text.includes("<")) return {};
    const options = (context.options[0] ?? {}) as Options;
    const attributes = options.attributes ?? DEFAULT_ATTRIBUTES;
    const callees = options.callees ?? DEFAULT_CALLEES;
    const styleAttributes = options.styleAttributes ?? DEFAULT_STYLE_ATTRIBUTES;
    const extra = new Set(options.components ?? []);
    const program = context.sourceCode.ast as unknown as ESTree.Program;
    const styles = new StyleResolver(program);

    /** Own name or role decides; otherwise the nearest enclosing element or component with a category. */
    function dropdownKind(node: ESTree.JSXElement): "list" | "popover" | null {
      const kindOfElement = (element: ESTree.JSXOpeningElement): "list" | "popover" | "other" | null => {
        const name = jsxName(element.name);
        if (extra.has(name)) return "list";
        const category = categoryOfName(name) ?? (() => {
          const role = stringValue(attributeNamed(element, ["role"]));
          return role ? categoryOfRole(role) : null;
        })();
        if (!category) return null;
        if (category !== "dropdown") return "other";
        if (!isPopoverOnly(name)) return "list";
        // `<PopoverContent role="listbox">` says it is a list.
        const role = stringValue(attributeNamed(element, ["role"]));
        return role && categoryOfRole(role) === "dropdown" ? "list" : "popover";
      };
      const kindOfFunction = (name: string): "list" | "popover" | "other" | null => {
        if (extra.has(name)) return "list";
        const category = categoryOfName(name);
        if (!category) return null;
        if (category !== "dropdown") return "other";
        return isPopoverOnly(name) ? "popover" : "list";
      };
      const isListPartName = (name: string) => !extra.has(name) && isListPart(name);
      function* links(): Generator<DropdownLink> {
        yield { kind: kindOfElement(node.openingElement), part: isListPartName(jsxName(node.openingElement.name)) };
        for (let ancestor = node.parent as ESTree.Node | undefined; ancestor; ancestor = ancestor.parent as ESTree.Node | undefined) {
          if (ancestor.type === "JSXElement") {
            const name = jsxName(ancestor.openingElement.name);
            // `<li role="menuitem">` is a list part too.
            const role = stringValue(attributeNamed(ancestor.openingElement, ["role"]));
            yield { kind: kindOfElement(ancestor.openingElement), part: isListPartName(name) || (role !== null && ITEM_ROLES.has(role)) };
          } else {
            const name =
              ancestor.type === "FunctionDeclaration" && ancestor.id ? ancestor.id.name : ancestor.type === "VariableDeclarator" && ancestor.id.type === "Identifier" ? ancestor.id.name : null;
            if (name) yield { kind: kindOfFunction(name), part: isListPartName(name) };
          }
        }
      }
      return resolveDropdownKind(links());
    }

    /** Components defined in this file, by name: `function Entry() {…}`, `const Entry = () => …`. */
    let components: Map<string, ESTree.Node> | null = null;
    function localComponent(name: string): ESTree.Node | null {
      if (!components) {
        components = new Map();
        for (let statement of program.body as ESTree.Node[]) {
          if ((statement.type === "ExportNamedDeclaration" || statement.type === "ExportDefaultDeclaration") && statement.declaration) {
            statement = statement.declaration as ESTree.Node;
          }
          if (statement.type === "FunctionDeclaration" && statement.id) components.set(statement.id.name, statement);
          if (statement.type === "VariableDeclaration") {
            for (const declarator of statement.declarations) {
              let init = declarator.init as ESTree.Node | null | undefined;
              // `forwardRef(…)`, `React.memo(…)`: the component is the first argument.
              while (init?.type === "CallExpression" && /(^|\.)(forwardRef|memo)$/.test(context.sourceCode.getText(init.callee as never))) {
                init = init.arguments[0] as ESTree.Node | undefined;
              }
              if (declarator.id.type === "Identifier" && init && (init.type === "ArrowFunctionExpression" || init.type === "FunctionExpression")) {
                components.set(declarator.id.name, init);
              }
            }
          }
        }
      }
      return components.get(name) ?? null;
    }

    /** Whether an element is an item someone moves to: `role="option"` / `"menuitem"`, or something focusable. */
    function isItem(element: ESTree.JSXOpeningElement): boolean {
      const role = stringValue(attributeNamed(element, ["role"]));
      if (role && ITEM_ROLES.has(role)) return true;
      const editable = attributeNamed(element, ["contentEditable"]);
      if (editable) {
        const value = editable.value?.type === "JSXExpressionContainer" ? context.sourceCode.getText(editable.value.expression as never) : stringValue(editable);
        if (!/^["']?false["']?$/.test((value ?? "true").trim())) return true;
      }
      // `tabIndex={-1}` makes a focus target (a wrapper focused on open), not something to tab or arrow to.
      const tabIndex = attributeNamed(element, ["tabIndex"]);
      if (tabIndex) {
        const value = tabIndex.value?.type === "JSXExpressionContainer" ? context.sourceCode.getText(tabIndex.value.expression as never) : stringValue(tabIndex);
        if (value === null || !/^-\s*1$/.test(value.trim())) return true;
      }
      const name = jsxName(element.name);
      if (/^[a-z]/.test(name)) {
        // `motion.button` renders a `button`.
        const tag = name.split(".").at(-1) as string;
        if (tag === "a") return attributeNamed(element, ["href"]) !== null;
        if (tag === "input") return stringValue(attributeNamed(element, ["type"])) !== "hidden";
        return FOCUSABLE_ELEMENTS.has(tag);
      }
      return !isIcon(name) && ITEM_COMPONENT.test(kebabName(name));
    }

    /** Names imported from icon packages (`lucide-react`, `@heroicons/react`): `<Menu />` there is an icon. */
    const iconImports = new Set<string>();
    for (const statement of program.body) {
      if (statement.type !== "ImportDeclaration") continue;
      const source = String(statement.source.value);
      if (!ICON_PACKAGE.test(source)) continue;
      for (const specifier of statement.specifiers) iconImports.add(specifier.local.name);
    }
    const isIcon = (name: string) => iconImports.has(name.split(".")[0] as string) || /(^|-)icon$/.test(kebabName(name));

    /** Lists inside a popover (`<Listbox>`, `components`) render items of their own. */
    const isList = (element: ESTree.JSXOpeningElement) => {
      const name = jsxName(element.name);
      if (extra.has(name) || (/^[A-Z]/.test(name) && !isIcon(name) && categoryOfName(name) === "dropdown" && !isPopoverOnly(name))) return true;
      // `<div role="listbox">` renders options of its own.
      const role = stringValue(attributeNamed(element, ["role"]));
      return role !== null && categoryOfRole(role) === "dropdown";
    };

    function isClose(element: ESTree.JSXOpeningElement): boolean {
      if (CLOSE.test(kebabName(jsxName(element.name)))) return true;
      // Labels and text only mark the control itself (`<button aria-label="Close">`), not a group around items.
      if (!isItem(element)) return false;
      const label = stringValue(attributeNamed(element, ["aria-label", "title"]));
      if (label !== null && CLOSE_LABEL.test(label.trim())) return true;
      // `<Button>Close</Button>`, `<Button><X /><span className="sr-only">Close</span></Button>`
      const parent = (element as unknown as { parent?: ESTree.JSXElement }).parent;
      if (!parent) return false;
      const text = textOf(parent).trim();
      // `Done` / `Cancel` close on a button; a link `Done` goes somewhere.
      return CLOSE_LABEL.test(text) || (/^(button|Button)$/.test(jsxName(element.name).split(".").at(-1) as string) && /^(done|cancel|ok)$/i.test(text));
    }

    /** The elements a component returns: `return <a…>`, `() => <a…>`, both branches of `cond ? <a/> : <span/>`. */
    function renderedElements(component: ESTree.Node): ESTree.JSXElement[] {
      const out: ESTree.JSXElement[] = [];
      const collect = (node: ESTree.Node | null | undefined) => {
        if (!node) return;
        if (node.type === "JSXElement") out.push(node);
        else if (node.type === "JSXFragment") {
          for (const child of node.children) collect(child as ESTree.Node);
        } else if (node.type === "JSXExpressionContainer") collect(node.expression as ESTree.Node);
        else if (node.type === "ConditionalExpression") {
          collect(node.consequent);
          collect(node.alternate);
        }
        else if (node.type === "LogicalExpression") collect(node.right);
        else if (node.type === "ParenthesizedExpression") collect(node.expression as ESTree.Node);
      };
      const body = (component as ESTree.Function | ESTree.ArrowFunctionExpression).body as ESTree.Node | null;
      if (body && body.type !== "BlockStatement") collect(body);
      const stack: unknown[] = body?.type === "BlockStatement" ? [body] : [];
      while (stack.length > 0) {
        const node = stack.pop() as Record<string, unknown> | null;
        if (!node || typeof node !== "object" || typeof node.type !== "string") continue;
        // Returns of nested functions (callbacks, hooks) aren't the component's.
        if (/Function/.test(node.type)) continue;
        if (node.type === "ReturnStatement") collect(node.argument as ESTree.Node | null);
        stack.push(...childNodes(node));
      }
      return out;
    }

    /** The static text inside an element. */
    function textOf(element: ESTree.JSXElement | ESTree.JSXFragment): string {
      return element.children
        .map((child) => (child.type === "JSXText" ? child.value : child.type === "JSXElement" || child.type === "JSXFragment" ? ` ${textOf(child)} ` : ""))
        .join("")
        .replace(/\s+/g, " ");
    }

    /** Text or an expression anywhere inside (`<span>Docs</span>`, `{link.title}`); icons alone don't count. */
    function hasVisibleContent(element: ESTree.JSXElement | ESTree.JSXFragment): boolean {
      return element.children.some((child) => {
        if (child.type === "JSXText") return child.value.trim() !== "";
        // `{icon}`, `{closeIcon}` render an icon.
        if (child.type === "JSXExpressionContainer") return child.expression.type !== "JSXEmptyExpression" && !(child.expression.type === "Identifier" && /icon$/i.test(child.expression.name));
        if (child.type === "JSXElement" && isIcon(jsxName(child.openingElement.name))) return false;
        return (child.type === "JSXElement" || child.type === "JSXFragment") && hasVisibleContent(child);
      });
    }

    /** Whether items sit anywhere inside, following components defined in this file. */
    /** `seen`: components already searched, with the depth left then; a deeper search may look again. */
    function containsItems(roots: unknown[], depth: number, seen: Map<string, number>): boolean {
      const stack: unknown[] = [...roots];
      while (stack.length > 0) {
        const node = stack.pop() as Record<string, unknown> | null;
        if (!node || typeof node !== "object" || typeof node.type !== "string") continue;
        // A close control (`<PopoverClose>`, `<Button aria-label="Close">`) is no item, but items it wraps
        // (`<PopoverClose asChild><a href>…`) are.
        if (node.type === "JSXElement" && isClose((node as unknown as ESTree.JSXElement).openingElement)) {
          const close = node as unknown as ESTree.JSXElement;
          // With `asChild`, its one child is the control: with only an icon (`<Button size="icon"><XIcon /></Button>`) it
          // closes; with content of its own (`<a href={l}>{l.title}</a>`) it is an item that also closes.
          const only = attributeNamed(close.openingElement, ["asChild"]) ? elementChildren(close) : null;
          const control = only?.length === 1 ? (only[0] as ESTree.JSXElement) : null;
          const hasContent = control ? hasVisibleContent(control) : false;
          if (control && hasContent && isItem(control.openingElement) && !isClose(control.openingElement)) return true;
          stack.push(...(control ? control.children : close.children));
          // `<PopoverClose asChild><EntryLink /></PopoverClose>`: the component from this file renders the control. With
          // content of its own (`<a href>Docs</a>`) it is an item; an icon (`<button><XIcon /></button>`) just closes.
          const controlName = control?.openingElement.name;
          const component = controlName?.type === "JSXIdentifier" ? localComponent(controlName.name) : null;
          const rendered = component ? renderedElements(component) : [];
          for (const element of rendered) {
            // An item at the top is the control; anything else wraps items (`<li><a href>Docs</a></li>`).
            if (isItem(element.openingElement)) {
              if (!isClose(element.openingElement) && hasVisibleContent(element)) return true;
            } else if (depth > 0 && containsItems(element.children, depth - 1, seen)) return true;
          }
          continue;
        }
        if (node.type === "JSXOpeningElement") {
          const element = node as unknown as ESTree.JSXOpeningElement;
          if (isItem(element) || isList(element)) return true;
          if (element.name.type === "JSXIdentifier" && /^[A-Z]/.test(element.name.name) && depth > 0 && (seen.get(element.name.name) ?? -1) < depth) {
            seen.set(element.name.name, depth);
            const component = localComponent(element.name.name);
            if (component && containsItems([component], depth - 1, seen)) return true;
          }
        }
        stack.push(...childNodes(node));
      }
      return false;
    }

    /**
     * The element's own class attributes (`className`, `class`, `tw`), `className` / `class` first. `…ClassName` ones
     * (`inputClassName`, `listClassName`) style other parts; viewport ones belong to a scroll area's viewport.
     */
    const isPartClassAttribute = (attribute: string) => /^.+ClassName$/.test(attribute);
    const partAttributes = attributes.filter(isPartClassAttribute);
    const classAttributes = attributes
      .filter((attribute) => !isPartClassAttribute(attribute))
      .sort((a, b) => Number(!/^(className|class)$/.test(a)) - Number(!/^(className|class)$/.test(b)));
    const viewportAttributes = [...new Set([...attributes.filter((attribute) => /viewport/i.test(attribute)), "viewportClassName"])];
    const ownClassAttribute = (element: ESTree.JSXOpeningElement) => firstAttribute(element, classAttributes);
    const ownTokens = (element: ESTree.JSXOpeningElement) => {
      const out: ClassToken[] = [];
      for (const attr of element.attributes) {
        if (attr.type === "JSXAttribute" && attr.name.type === "JSXIdentifier" && classAttributes.includes(attr.name.name)) {
          out.push(...classTokensOf(attr));
        }
      }
      return out;
    };

    /** Classes of the element and its content; ones for siblings (`[&+div]:`, `[&~div]:`) style neither. */
    function classTokensOf(attribute: ESTree.JSXAttribute | null): ClassToken[] {
      if (!attribute) return [];
      const out: ClassToken[] = [];
      for (const literal of classLiteralsOfAttribute(context, attribute, callees)) {
        for (const token of splitClasses(literal.value)) {
          if (!token.variants.some((variant) => /^\[&.*\]$/.test(variant) && /[+~]/.test(withoutGroups(variant.slice(2, -1))))) {
            out.push(token);
          }
        }
      }
      return out;
    }

    function styleEntriesOf(element: ESTree.JSXOpeningElement): StyleEntry[] {
      const objects = styles.objectsOfElement(element, styleAttributes);
      if (objects.length === 0) return [];
      return objects.flatMap((object) => styleEntries(object));
    }

    const styleValue = (entry: StyleEntry) => entry.values.map((value) => staticStyleValue(value)).find((value) => value !== null) ?? null;

    function blockPaddingStyle(entries: StyleEntry[]): StyleEntry | null {
      return (
        entries.find((entry) => {
          if (!BLOCK_PADDING_STYLES.has(entry.name)) return false;
          const value = styleValue(entry);
          return value !== null && !/^0(px)?$/.test(value.trim());
        }) ?? null
      );
    }

    /** Overflow classes or styles, a scroll area (not its parts) or a list viewport (`Select.Viewport`): scrolls itself. */
    function scrollsItself(element: ESTree.JSXOpeningElement, kebab = kebabName(jsxName(element.name))): boolean {
      if (SCROLL_AREA.test(kebab)) return !SCROLL_AREA_PART.test(kebab);
      if (isListViewport(kebab)) return true;
      for (const attr of element.attributes) {
        if (attr.type === "JSXAttribute" && attr.name.type === "JSXIdentifier" && classAttributes.includes(attr.name.name)) {
          for (const literal of classLiteralsOfAttribute(context, attr, callees)) {
            if (!literal.value.includes("overflow")) continue;
            for (const token of splitClasses(literal.value)) {
              if (
                childVariantIndex(token) === -1 &&
                OVERFLOW_CLASS.test(token.utility) &&
                !token.variants.some((variant) => /^\[&.*\]$/.test(variant) && /[+~]/.test(withoutGroups(variant.slice(2, -1))))
              ) {
                return true;
              }
            }
          }
        }
      }
      const entries = styleEntriesOf(element);
      return entries.some((entry) => (entry.name === "overflow" || entry.name === "overflowY") && /^(auto|scroll)\b/.test(styleValue(entry) ?? ""));
    }

    /** Appends to a plain string class attribute (`className="…"`). */
    function appendFix(attribute: ESTree.JSXAttribute | null, replacement: string) {
      const value = attribute?.value;
      return value?.type === "Literal" && typeof value.value === "string"
        ? (fixer: Fixer) => fixer.insertTextBeforeRange([value.end - 1, value.end - 1], ` ${replacement}`)
        : undefined;
    }

    return {
      JSXElement(node: ESTree.JSXElement) {
        const opening = node.openingElement;
        const name = jsxName(opening.name);
        const kebab = kebabName(name);
        // A `ScrollArea` takes its classes on the root; its viewport scrolls.
        const scrollArea = SCROLL_AREA.test(kebab);
        if (scrollArea && SCROLL_AREA_PART.test(kebab)) return;
        const wrapsViewport = scrollArea && !/(^|-)viewport$/.test(kebab);

        let dropdown: boolean | undefined;
        // Only its children: a scroll container's own `tabIndex={0}` (for keyboard scrolling) is no item.
        const isDropdown = () => {
          if (dropdown === undefined) {
            const kind = dropdownKind(node);
            dropdown = kind === "list" || (kind === "popover" && containsItems(node.children, COMPONENT_DEPTH, new Map()));
          }
          return dropdown;
        };

        // The element's class attribute (`className`). Other configured ones (`listClassName`) style other parts of a
        // component: each is checked on its own. A scroll area's viewport takes its own (`viewportClassName`).
        for (const part of partAttributes) {
          if (wrapsViewport && /viewport/i.test(part)) continue;
          const attribute = attributeNamed(opening, [part]);
          if (!attribute || hasUnresolvedClasses(classLiteralsOfAttribute(context, attribute, callees))) continue;
          const partTokens = classTokensOf(attribute).filter((token) => childVariantIndex(token) === -1);
          if (!partTokens.some((token) => OVERFLOW_CLASS.test(token.utility)) || partTokens.some((token) => SCROLL_PADDING_CLASS.test(token.utility))) continue;
          const partPadding = partTokens.filter(isBlockPadding);
          if (partPadding.length === 0 || !isDropdown()) continue;
          const replacement = partPadding.map(scrollPaddingFor).join(" ");
          context.report({
            messageId: "missing",
            node: opening.name,
            data: { name, padding: partPadding.map((token) => token.raw).join(" "), replacement },
            fix: appendFix(attribute, replacement),
          });
        }
        // Most elements don't scroll: stop before resolving their classes again.
        if (!scrollsItself(opening, kebab)) return;
        const classAttribute = ownClassAttribute(opening);
        const viewportAttribute = wrapsViewport ? firstAttribute(opening, viewportAttributes) : null;
        // A `tv()` slot we can't resolve may set the scroll padding.
        if ([classAttribute, viewportAttribute].some((attr) => attr && hasUnresolvedClasses(classLiteralsOfAttribute(context, attr, callees)))) return;
        const tokens = ownTokens(opening);
        const viewportTokens = classTokensOf(viewportAttribute).filter((token) => childVariantIndex(token) === -1);
        const entries = styleEntriesOf(opening);
        // A scroll area's root doesn't scroll: only scroll padding on its viewport counts (`viewportClassName`, or a
        // class for children such as `**:data-[slot=scroll-area-viewport]:scroll-py-1`).
        const scrollPaddingTokens = wrapsViewport
          ? [
              ...viewportTokens,
              ...tokens.filter((token) => {
                const child = childVariantIndex(token);
                if (child === -1) return false;
                // `*:scroll-py-1`, `**:md:scroll-py-1`: the viewport is a child; page variants after it still apply.
                // `[&>div]:scroll-py-1`: Radix renders the viewport as the root's direct child.
                const reaches = /^(\*\*?|\[&(_*)>.*\])$/.test(token.variants[child] as string) && token.variants.slice(child + 1).every((variant) => !SELECTOR_VARIANT.test(variant));
                return reaches || /viewport/.test(token.variants.slice(child).join(":"));
              }),
            ]
          : tokens.filter((token) => childVariantIndex(token) === -1);
        const hasScrollPadding =
          scrollPaddingTokens.some((token) => SCROLL_PADDING_CLASS.test(token.utility)) ||
          (!wrapsViewport && entries.some((entry) => SCROLL_PADDING_STYLES.test(entry.name)));
        if (hasScrollPadding) return;

        const children = elementChildren(node);

        // Padding on the scrolling element itself; for a scroll area, only what reaches its viewport.
        const own: Padding = wrapsViewport
          ? {
              // `*:p-1` on a scroll area's root styles its viewport.
              tokens: [
                ...viewportTokens,
                // `*:p-1` / `[&>div]:p-1` on the root: Radix renders the viewport as its direct child.
                ...tokens.filter(
                  (token) =>
                    /^(\*|\[&(_*)>[^\]]*\])$/.test(token.variants[childVariantIndex(token)] ?? "") &&
                    holdsOnContent(token.variants.filter((_, index) => index !== childVariantIndex(token))),
                ),
              ].filter(isBlockPadding),
              style: null,
            }
          : { tokens: tokens.filter((token) => childVariantIndex(token) === -1 && isBlockPadding(token)), style: blockPaddingStyle(entries) };
        // Padding on its content. One child that isn't an item itself (`<li role="option">`, `<Select.Item>`) wraps it.
        const only = children?.length === 1 ? (children[0] as ESTree.JSXElement) : null;
        const single = only && !isItem(only.openingElement) ? only : null;
        const content: Padding = { tokens: [], style: null };
        content.tokens = tokens.filter((token) => {
          const child = childVariantIndex(token);
          if (child === -1 || !isBlockPadding(token) || !holdsOnContent(token.variants.filter((_, index) => index !== child))) return false;
          // `[&_>_div]` is `[&>div]`.
          const variant = (token.variants[child] as string).replace(/_*>_*/g, ">");
          // `*:p-1`, `[&>*]:p-1`, `[&>div]:p-1` pad the one visible wrapper; around `{items.map(…)}` they pad the items.
          const target = variant === "*" ? "*" : /^\[&>([\w*.-]+)\]$/.exec(variant)?.[1];
          if (target !== undefined) return single !== null && (target === "*" || target === jsxName(single.openingElement.name));
          // A descendant variant reaches the items too, unless it names the wrapper (`**:data-[slot=scroll-area-content]:p-1`).
          return WRAPPER_SELECTOR.test(token.variants.slice(child).join(":"));
        });
        // A wrapper that scrolls itself is reported on its own.
        if (single && scrollsItself(single.openingElement)) content.tokens = [];
        else if (single) {
          // The wrapper's own state (`data-[state=open]:p-1`) isn't the scroll container's: keep only page variants.
          content.tokens.push(
            ...ownTokens(single.openingElement)
              .filter((token) => childVariantIndex(token) === -1 && isBlockPadding(token))
              .filter((token) => holdsOnContent(token.variants))
              .map((token) => ({ ...token, variants: token.variants.filter((variant) => !SELECTOR_VARIANT.test(variant)) })),
          );
          content.style = blockPaddingStyle(styleEntriesOf(single.openingElement));
        }
        const report = (padding: Padding, messageId: "missing" | "missingContent" | "missingViewport") => {
          const target = messageId === "missingViewport" ? viewportAttribute : classAttribute;
          if (padding.tokens.length > 0) {
            const replacement = [...new Set(padding.tokens.map(scrollPaddingFor))].join(" ");
            context.report({
              messageId,
              node: opening.name,
              data: { name, padding: padding.tokens.map((token) => token.raw).join(" "), replacement },
              fix: appendFix(target, replacement),
            });
            return;
          }
          const entry = padding.style as StyleEntry;
          const value = styleValue(entry) as string;
          const numeric = entry.values[0]?.type === "Literal" && typeof entry.values[0].value === "number";
          // `padding: "4px 8px"`: the block padding is the first value.
          const block = entry.name === "padding" ? (value.trim().split(/\s+/)[0] as string) : value;
          context.report({
            messageId,
            node: opening.name,
            data: {
              name,
              padding: `${entry.name}: ${numeric ? value : JSON.stringify(value)}`,
              replacement: `scrollPaddingBlock: ${numeric ? block : JSON.stringify(block)}`,
            },
          });
        };

        const padding = own.tokens.length > 0 || own.style ? own : content.tokens.length > 0 || content.style ? content : null;
        if (!padding || !isDropdown()) return;
        report(padding, wrapsViewport ? "missingViewport" : padding === own ? "missing" : "missingContent");
      },
    };
  },
});
