import { defineRule, type ESTree, type Fixer, type Node } from "@oxlint/plugins";
import { type ClassOptions, classLoc, classVisitor, formatClass, replaceClassFix, splitClasses } from "../utils/classes.ts";
import {
  ANIMATION_PROPERTY,
  CATEGORY_LABELS,
  DEFAULT_LIMITS,
  DURATION_PROPERTIES,
  type AnimationCascade,
  type AnimationDeclaration,
  type DurationCategory,
  LOOPING_CLASS,
  animationCascade,
  categoryOfName,
  categoryOfRole,
  durationsOf,
  formatMs,
  kebabName,
  tailwindDuration,
} from "../utils/durations.ts";
import { fileMatches } from "../utils/files.ts";
import { DEFAULT_STYLE_ATTRIBUTES, type StyleOptions, StyleResolver, propertyKey, staticStyleValue, toCamelCase } from "../utils/styles.ts";

interface Options extends ClassOptions, StyleOptions {
  /** Max duration in ms per category, merged over the defaults. */
  limits?: Partial<Record<DurationCategory, number>>;
  /** Component, variable or class names to category, for names the defaults don't recognize. */
  components?: Record<string, DurationCategory>;
  /** Files where longer animations are fine (marketing pages, onboarding), globs relative to the package root. */
  ignore?: string[];
}

/** Motion props whose objects can hold a `transition`. */
const MOTION_PROPS = new Set(["transition", "animate", "initial", "exit", "whileHover", "whileTap", "whileFocus", "whileDrag", "whileInView", "variants"]);
const MOTION_DURATION_KEYS = new Set(["duration", "visualDuration"]);
const CATEGORIES = Object.keys(DEFAULT_LIMITS);

/** The cascade for one leaf value of the declaration that holds the duration. */
type CascadeFor = (leaf: string) => AnimationCascade;

/** The declaration that holds the duration, read as one of its leaves; `skipUnknown` drops unknown spreads. */
interface OwnDeclaration {
  node: ESTree.Node;
  leaf: string;
  skipUnknown: boolean;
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

function stringAttribute(element: ESTree.JSXOpeningElement, name: string): string | null {
  for (const attribute of element.attributes) {
    if (attribute.type !== "JSXAttribute" || attribute.name.type !== "JSXIdentifier" || attribute.name.name !== name) continue;
    if (attribute.value?.type === "Literal" && typeof attribute.value.value === "string") return attribute.value.value;
  }
  return null;
}

/** React Aria Components: `<TooltipTrigger>` / `<DialogTrigger>` wrap the overlay too, and a bare `<Tooltip>` is the overlay. */
const WRAPPING_TRIGGER_PACKAGES = new Set(["react-aria-components"]);
/** Ariakit: a bare `<Tooltip>` / `<Hovercard>` is the popup, its children are the popup's content. */
const POPUP_PACKAGES = new Set(["@ariakit/react", "@ariakit/react-core"]);
/** Props through which a root renders the overlay itself (`<Tooltip content={…}>`, MUI's `title`). */
const OVERLAY_PROPS = new Set(["content", "title", "label", "overlay", "popup"]);
/** A bare overlay name (`Menu`, `DropdownMenu`, `Popover`), not a part (`MenuItems`, `PopoverContent`): around a trigger, it's the root. */
const BARE_OVERLAY = /(^|-)(tooltip|hover-?card|preview-card|dialog|modal|drawer|sheet|dropdown|menu|menubar|select|combobox|popover|listbox|autocomplete|command)$/;

/**
 * Overlay parts outside the overlay itself: a trigger (`TooltipTrigger`, `Menu.Trigger`, Headless UI's `MenuButton`,
 * not a submenu's `SubTrigger`) or a root around it (`Tooltip.Root`, `Popover.Provider`, a bare `Tooltip` / `HoverCard`).
 * Toasts have no trigger and `Toast.Root` is the toast.
 */
function overlayPart(name: string, category: DurationCategory | null): "trigger" | "root" | null {
  if (!category || category === "toast") return null;
  const kebab = kebabName(name);
  if (/(^|-)trigger(-(styles?|variants|class(es|-name)?))?$/.test(kebab) && !/(^|-)sub-?(menu-)?trigger(-|$)/.test(kebab)) return "trigger";
  // Headless UI (`MenuButton`) and Ariakit (`TooltipAnchor`, `PopoverDisclosure`, `MenuButton`).
  if (/(^|-)(menu|popover|listbox|combobox)-button$/.test(kebab) || /(^|-)(tooltip|hovercard|hover-card)-anchor$/.test(kebab) || /(^|-)disclosure$/.test(kebab)) return "trigger";
  if (/(^|-)(root|provider)$/.test(kebab) || (category === "tooltip" && /(^|-)(tooltip|hover-?card|preview-card)$/.test(kebab))) return "root";
  return null;
}

/** Overlay content parts: what the overlay shows, not the button that opens it. */
const OVERLAY_CONTENT = /(^|-)(content|popup|positioner|portal|panel|items|options|viewport|backdrop|overlay)$/;

/** Overlays a `trigger` style slot opens: selects, menus, tooltips. Not dialogs: a `trigger` slot inside a dialog (an accordion's) is more often content than the dialog's own trigger. */
function slotOverlay(category: DurationCategory | null): boolean {
  return category === "dropdown" || category === "tooltip";
}

/** `trigger: …` in a style object or slot map. */
function isTriggerSlot(node: ESTree.Node): boolean {
  if (node.type !== "Property") return false;
  const key = propertyKey(node as ESTree.ObjectProperty);
  return key !== null && /^trigger(-(styles?|variants|class(es|-name)?))?$/.test(kebabName(key));
}

export default defineRule({
  meta: {
    type: "suggestion",
    docs: {
      url: "https://github.com/iduuck/systomic/blob/main/docs/rules/animation-duration.md",
      description:
        "UI animations stay short: 300ms by default, less for press feedback, tooltips and dropdowns, up to 400ms for toasts and 500ms for modals and drawers.",
    },
    hasSuggestions: true,
    messages: {
      tooLong: "`{{ found }}` is {{ ms }}. {{ label }} stay at or under {{ limit }}ms: shorter animations feel more responsive.",
      shorten: "Use {{ replacement }}",
    },
    schema: [
      {
        type: "object",
        properties: {
          limits: { type: "object", properties: Object.fromEntries(CATEGORIES.map((c) => [c, { type: "number" }])), additionalProperties: false },
          components: { type: "object", additionalProperties: { enum: CATEGORIES } },
          ignore: { type: "array", items: { type: "string" } },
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
    if (fileMatches(context, options.ignore)) return {};
    const fileText = context.sourceCode.text;
    if (!fileText.includes("duration") && !fileText.includes("Duration") && !fileText.includes("transition") && !fileText.includes("animation")) {
      return {};
    }
    const limits = { ...DEFAULT_LIMITS, ...options.limits };
    const minLimit = Math.min(...Object.values(limits));
    const configured = options.components ?? {};
    const styleAttributes = options.styleAttributes ?? DEFAULT_STYLE_ATTRIBUTES;
    const program = context.sourceCode.ast as unknown as ESTree.Program;
    const styles = new StyleResolver(program);
    /** Local names imported from packages whose triggers wrap the overlay: no trigger/root split for those. */
    const wrapping = new Set<string>();
    const popups = new Set<string>();
    for (const statement of program.body) {
      if (statement.type !== "ImportDeclaration") continue;
      const into = WRAPPING_TRIGGER_PACKAGES.has(statement.source.value) ? wrapping : POPUP_PACKAGES.has(statement.source.value) ? popups : null;
      for (const specifier of statement.specifiers) into?.add(specifier.local.name);
    }
    /** Imported from Ariakit, by name or through a namespace (`Ariakit.Dialog`). */
    const isPopup = (name: string) => popups.has(name) || popups.has(name.split(".")[0] as string);
    /** Names from `components` and React Aria imports keep their category: no trigger/root split. */
    const keepsCategory = (name: string) => {
      const head = name.split(".")[0] as string;
      return !!configured[name] || !!configured[head] || wrapping.has(head);
    };
    const partOf = (name: string, category: DurationCategory | null) => {
      if (keepsCategory(name)) return null;
      const part = overlayPart(name, category);
      return part === "root" && isPopup(name) && !/(^|-)(root|provider)$/.test(kebabName(name)) ? null : part;
    };

    const named = (name: string | null | undefined): DurationCategory | null =>
      name ? (configured[name] ?? categoryOfName(name)) : null;

    function categoryOfElement(element: ESTree.JSXOpeningElement): DurationCategory | null {
      const role = stringAttribute(element, "role");
      return named(jsxName(element.name)) ?? (role ? categoryOfRole(role) : null);
    }

    /** Name and category of one ancestor, and the JSX attribute it was reached through. */
    interface Step {
      node: ESTree.Node;
      name: string | null;
      category: DurationCategory | null;
      via: string | null;
    }

    function stepsOf(node: ESTree.Node): Step[] {
      const ancestors = (context.sourceCode.getAncestors(node as Node) as unknown as ESTree.Node[]).toReversed();
      const steps: Step[] = [];
      let attribute: string | null = null;
      for (const ancestor of ancestors) {
        if (ancestor.type === "JSXAttribute") {
          attribute = ancestor.name.type === "JSXIdentifier" ? ancestor.name.name : null;
          continue;
        }
        let name: string | null = null;
        let category: DurationCategory | null = null;
        let via: string | null = null;
        if (ancestor.type === "JSXElement") {
          name = jsxName(ancestor.openingElement.name);
          category = categoryOfElement(ancestor.openingElement);
          via = attribute;
          attribute = null;
        } else if (ancestor.type === "VariableDeclarator" && ancestor.id.type === "Identifier") name = ancestor.id.name;
        else if ((ancestor.type === "FunctionDeclaration" || ancestor.type === "ClassDeclaration") && ancestor.id) name = ancestor.id.name;
        else if (ancestor.type === "Property") name = propertyKey(ancestor as ESTree.ObjectProperty);
        if (name === null) continue;
        steps.push({ node: ancestor, name, category: category ?? named(name), via });
      }
      return steps;
    }

    /** `Select.Control` / `SettingsMenu` belong to the `select` / `menu` family. */
    function sameFamily(name: string, family: string): boolean {
      const kebab = kebabName(name);
      const tail = family.split("-").at(-1) as string; // `UserMenu` for a `DropdownMenuTrigger`
      return kebab === family || kebab.startsWith(`${family}-`) || kebab === tail || kebab.endsWith(`-${tail}`);
    }

    /** The overlay a trigger belongs to, by name: `select` for `Select.Trigger`, `dropdown-menu` for `DropdownMenuTrigger`. */
    function familyOf(step: Step): string | null {
      if (isTriggerSlot(step.node)) return null;
      return kebabName(step.name!).replace(/-(trigger(-(styles?|variants|class(es|-name)?))?|button|anchor|disclosure)$/, "") || null;
    }

    /** A trigger: `TooltipTrigger`, `MenuButton`, `function SelectTrigger`, or a `trigger` style slot (`tv({ slots: { trigger } })`). */
    function triggerKind(step: Step): DurationCategory | "slot" | null {
      if (isTriggerSlot(step.node)) return "slot";
      return step.name && partOf(step.name, step.category) === "trigger" ? step.category : null;
    }

    /**
     * What is animating. Inside a trigger (its children, `render`, its parts like `Select.Icon`): the button, so press
     * feedback or the limit of whatever encloses the trigger's overlay (a dialog), skipping that overlay's root and
     * the components named after it (`function UserMenu`). Otherwise the nearest named element, component, variable
     * or style key (`DialogContent`, `tooltipStyles`), skipping roots whose children are the trigger (MUI's `Tooltip`).
     */
    function categoryOf(node: ESTree.Node, press: boolean): DurationCategory {
      const steps = stepsOf(node);
      let index = steps.findIndex((step) => triggerKind(step) !== null);
      // Overlay content inside something named `…Trigger` (a React Aria wrapper, `function TooltipTrigger`) is still the overlay.
      const isContent = (step: Step) => {
        if (!step.category || !step.name) return false;
        if (step.via !== null && OVERLAY_PROPS.has(step.via)) return true;
        if (OVERLAY_CONTENT.test(kebabName(step.name))) return true;
        if (step.node.type !== "JSXElement") return false;
        // A bare overlay inside a trigger component (`function MenuTrigger() { … <Menu open> }`) is the popup;
        // inside a JSX trigger it's a part of the button (lucide's `<Menu />` icon in a `SheetTrigger`).
        const inComponent = index !== -1 && steps[index]!.node.type !== "JSXElement";
        if (keepsCategory(step.name) || partOf(step.name, step.category) !== null) return keepsCategory(step.name);
        if (BARE_OVERLAY.test(kebabName(step.name))) return inComponent;
        // A part of another overlay made into the trigger (`<DialogTrigger asChild><DropdownMenuItem />`) sits in that overlay.
        // Only its items count (`DropdownMenuItem`); an icon named after an overlay (`MenuIcon`) is part of the button.
        const family = index === -1 ? null : familyOf(steps[index]!);
        return family !== null && !sameFamily(step.name, family) && /(^|-)(item|option)$/.test(kebabName(step.name));
      };
      if (steps.slice(0, Math.max(index, 0)).some(isContent)) index = -1;
      if (index === -1) {
        // The element's own name first: a root's own classes are its own (Ariakit's bare `<Tooltip>` is the popup).
        const own = steps.find((step) => step.node.type === "JSXElement");
        if (own?.category) return own.category;
        if (press) return "press";
        for (const step of steps) {
          if (!step.category) continue;
          // Reached through its children (nested or `children={…}`), a root wraps its trigger (MUI's `Tooltip`); through `render`, `content` or `title`, the overlay (Ariakit).
          // Only tooltips wrap an implicit trigger; a `Command.Root` without one is the overlay.
          const wraps = step.node.type === "JSXElement" && step.category === "tooltip" && partOf(step.name!, step.category) === "root";
          if (wraps && (step.via === null || step.via === "children")) continue;
          return step.category;
        }
        return "default";
      }
      if (press) return "press";
      // Stacked triggers (`<TooltipTrigger><DropdownMenuTrigger>…`) are all the same button: each one's overlay root is skipped.
      /** Trigger kinds still waiting for their root, one entry per stacked trigger. */
      const kinds: (DurationCategory | "slot")[] = [triggerKind(steps[index]!)!];
      /** Overlays whose root was skipped: components named after them (`function UserMenu`) wrap the trigger too. */
      const rooted = new Set<DurationCategory>();
      const ofKind = (category: DurationCategory | null) => kinds.includes(category!) || (kinds.includes("slot") && slotOverlay(category));
      /** Name prefixes of the stacked triggers' overlays (`select` for `Select.Trigger`, `dropdown-menu`); `null` for a slot. */
      const families = [familyOf(steps[index]!)];
      const ofFamily = (name: string) => families.some((family) => family === null || sameFamily(name, family));
      /**
       * A component, variable or style key of the trigger's kind (`function UserMenu`, shadcn's `function Combobox` around
       * a `Popover`) renders that overlay itself, so it wraps the trigger; only one named after content doesn't.
       */
      const wrapsOwnTrigger = (step: Step) => (ofKind(step.category) || rooted.has(step.category!)) && !OVERLAY_CONTENT.test(kebabName(step.name!));
      for (const step of steps.slice(index + 1)) {
        if (!step.category) continue;
        // A menubar or a group of popovers (`PopoverGroup`) is a static bar of triggers, not an overlay.
        if (/(^|-)(menubar(-root)?|popover-group)$/.test(kebabName(step.name!))) continue;
        if (step.node.type === "JSXElement") {
          const part = partOf(step.name!, step.category);
          if (part === "trigger") {
            kinds.push(step.category);
            families.push(familyOf(step));
            continue;
          }
          // Providers (`TooltipProvider`) render nothing; a tooltip's root and its wrappers (`Tooltip` in `Tooltip.Root`) wrap the same trigger.
          // An Ariakit provider (`DialogProvider`) is the trigger's own root, so it's only skipped here when it isn't.
          // A tooltip root wraps whatever it's around (MUI's `<Tooltip title><MenuButton /></Tooltip>`), as on the path without a trigger.
          const tooltipAround = step.category === "tooltip" && (rooted.has("tooltip") || step.via === null || step.via === "children");
          if (part === "root" && !ofKind(step.category) && (/(^|-)provider$/.test(kebabName(step.name!)) || tooltipAround)) continue;
          // Only the trigger's own overlay's root is skipped: a menu trigger inside an open dialog or a `Command.Root` gets that one's limit.
          /** A part of the trigger's own overlay, by name only: not configured, not an Ariakit popup. */
          const ownPart = part === null && !keepsCategory(step.name!) && !isPopup(step.name!) && ofKind(step.category) && ofFamily(step.name!);
          const root = (part === "root" && ofKind(step.category)) || (ownPart && BARE_OVERLAY.test(kebabName(step.name!)));
          if (root && (step.via === null || !OVERLAY_PROPS.has(step.via))) {
            // Only the nearest root of each kind: a dialog further out (a confirm dialog's parent) is open around it.
            const own = kinds.indexOf(step.category);
            kinds.splice(own === -1 ? kinds.indexOf("slot") : own, 1);
            rooted.add(step.category);
            continue;
          }
          // Other parts of the trigger's own overlay around it (`Select.Control`, `Popover.Anchor`, `NavigationMenuItem`) are not its content.
          if (ownPart && !OVERLAY_CONTENT.test(kebabName(step.name!)) && (step.via === null || !OVERLAY_PROPS.has(step.via))) continue;
        } else if (triggerKind(step) !== null || wrapsOwnTrigger(step)) continue;
        return step.category;
      }
      return "default";
    }

    function report(found: string, ms: number, category: DurationCategory, loc: { node: ESTree.Node } | { loc: ESTree.Node["loc"] }, fix?: { replacement: string; fix: (fixer: Fixer) => unknown }) {
      const limit = limits[category];
      if (ms <= limit) return;
      context.report({
        messageId: "tooLong",
        data: { found, ms: formatMs(ms), label: CATEGORY_LABELS[category], limit: String(limit) },
        ...loc,
        suggest: fix ? [{ messageId: "shorten", data: { replacement: fix.replacement }, fix: fix.fix as never }] : [],
      } as never);
    }

    const classes = classVisitor(context, options, (literal) => {
      if (!literal.value.includes("duration-")) return;
      const tokens = splitClasses(literal.value);
      if (tokens.some((token) => LOOPING_CLASS.test(token.utility))) return;
      let press: boolean | undefined;
      for (const token of tokens) {
        const ms = tailwindDuration(token.utility);
        if (ms === null || ms <= minLimit) continue;
        press ??= tokens.some((t) => t.variants.includes("active"));
        const category = categoryOf(literal.via ?? literal.node, press);
        if (ms <= limits[category]) continue;
        const replacement = formatClass({ ...token, utility: `duration-${limits[category]}` });
        const fix = replaceClassFix(literal, token, replacement);
        report(token.raw, ms, category, { loc: classLoc(context, literal, token) }, fix ? { replacement: `\`${replacement}\``, fix } : undefined);
      }
    });

    /** Style declarations: `transition: "transform 400ms"`, `animationDuration: "0.5s"`. */
    function checkStyleValue(property: string, value: ESTree.Node, press: boolean, cascadeFor?: CascadeFor) {
      const raw = staticStyleValue(value);
      if (raw === null || typeof raw !== "string") return;
      const durations = durationsOf(property, raw, cascadeFor?.(raw));
      if (durations.length === 0) return;
      const category = categoryOf(value, press);
      for (const duration of durations) {
        const replacement = `${raw.slice(0, duration.offset)}${limits[category]}ms${raw.slice(duration.offset + duration.raw.length)}`;
        const quote = context.sourceCode.getText(value as Node)[0];
        const fixable = value.type === "Literal" && durations.length === 1;
        report(`${property}: ${context.sourceCode.getText(value as Node)}`, duration.ms, category, { node: value }, fixable
          ? { replacement: `\`${replacement}\``, fix: (fixer: Fixer) => fixer.replaceText(value as Node, `${quote}${replacement}${quote}`) }
          : undefined);
      }
    }

    function checkLeaves(property: string, node: ESTree.Node, press: boolean, cascadeFor?: CascadeFor) {
      if (node.type === "ObjectExpression") {
        for (const child of node.properties) {
          if (child.type !== "Property") continue;
          checkLeaves(property, child.value, press || propertyKey(child) === ":active", cascadeFor);
        }
        return;
      }
      checkStyleValue(property, node, press, cascadeFor);
    }

    /** `const spring = { duration: 0.5 }` in this file, for `transition={spring}`. */
    function resolveObject(node: ESTree.Node): ESTree.ObjectExpression | null {
      if (node.type === "ObjectExpression") return node;
      if (node.type !== "Identifier") return null;
      let scope: ReturnType<typeof context.sourceCode.getScope> | null = context.sourceCode.getScope(node as never);
      while (scope) {
        const variable = scope.set.get(node.name);
        const definition = variable?.defs[0];
        if (definition) {
          const declarator = definition.node as unknown as ESTree.Node;
          if (declarator.type === "VariableDeclarator" && declarator.init?.type === "ObjectExpression") return declarator.init;
          return null;
        }
        scope = scope.upper;
      }
      return null;
    }

    /** Motion: `duration` / `visualDuration` (seconds) anywhere in a motion prop's objects, unless it repeats. */
    function checkMotion(object: ESTree.ObjectExpression, press: boolean, seen = new Set<ESTree.Node>()) {
      if (seen.has(object)) return;
      seen.add(object);
      const repeats = object.properties.some((property) => property.type === "Property" && propertyKey(property) === "repeat");
      for (const property of object.properties) {
        if (property.type !== "Property") continue;
        const key = propertyKey(property);
        const value = property.value as ESTree.Node;
        if (key && MOTION_DURATION_KEYS.has(key) && !repeats && value.type === "Literal" && typeof value.value === "number") {
          const category = categoryOf(value, press);
          const seconds = limits[category] / 1000;
          report(`${key}: ${value.value}`, value.value * 1000, category, { node: value }, {
            replacement: `\`${key}: ${seconds}\``,
            fix: (fixer: Fixer) => fixer.replaceText(value as Node, String(seconds)),
          });
          continue;
        }
        const nested = resolveObject(value);
        if (nested) checkMotion(nested, press || key === "whileTap", seen);
      }
    }

    /** A StyleX conditional value (`{ default: "infinite", ":hover": 1 }`) as its branches; `null` if one is dynamic. */
    function styleValueBranches(node: ESTree.Node): string | string[] | null {
      if (node.type !== "ObjectExpression") return staticStyleValue(node);
      const branches: string[] = [];
      for (const child of node.properties) {
        if (child.type !== "Property") return null;
        const value = styleValueBranches(child.value as ESTree.Node);
        if (value === null) return null;
        branches.push(...(typeof value === "string" ? [value] : value));
      }
      return branches;
    }

    /**
     * The one object a spread always applies: an object literal, a `const` object, or a single style object the
     * StyleResolver finds. `null` for anything else, including conditional spreads (`...(on && { … })`).
     */
    function spreadObject(node: ESTree.Node): ESTree.ObjectExpression | null {
      let argument = node;
      while (argument.type === "ParenthesizedExpression" || argument.type === "TSAsExpression" || argument.type === "TSSatisfiesExpression" || argument.type === "TSNonNullExpression") {
        argument = argument.expression as ESTree.Node;
      }
      if (argument.type === "ConditionalExpression" || argument.type === "LogicalExpression") return null;
      const resolved = resolveObject(argument);
      if (resolved) return resolved;
      const objects = styles.objectsOf(argument);
      return objects.length === 1 ? (objects[0] as ESTree.ObjectExpression) : null;
    }

    /**
     * Declarations of a style object in order, with spreads of static objects inlined; other spreads are unknown, or
     * skipped with `own.skipUnknown`. `own` is the declaration that holds the duration, read as one of its leaves.
     */
    function declarationsOf(object: ESTree.ObjectExpression, own: OwnDeclaration, out: AnimationDeclaration[] = [], path = new Set<ESTree.Node>()): AnimationDeclaration[] {
      // Only a spread of an object on the current path is a cycle; spreading the same object twice applies it twice.
      if (path.has(object)) return out;
      path.add(object);
      for (const child of object.properties) {
        if (child.type === "SpreadElement") {
          const spread = spreadObject(child.argument as ESTree.Node);
          if (spread) declarationsOf(spread, own, out, path);
          else if (!own.skipUnknown) out.push({ property: "animation", value: null });
          continue;
        }
        const key = propertyKey(child);
        if (key) out.push({ property: key, value: child === own.node ? own.leaf : styleValueBranches(child.value as ESTree.Node) });
      }
      path.delete(object);
      return out;
    }

    /**
     * The animations in effect next to an animation duration (`infinite` counts make them loops): the last
     * `animationName` / `animationIterationCount` or `animation` shorthand of the same style object, spreads included.
     * Per leaf, so each branch of a StyleX conditional shorthand keeps its own count. A shorthand ignores unknown
     * spreads, as before cascades were read: they rarely set the count, and one that resets `animation` drops the
     * duration with it.
     */
    function animationCascadeOf(node: ESTree.ObjectProperty, property: string): CascadeFor | undefined {
      const parent = (node as ESTree.Node & { parent?: ESTree.Node }).parent;
      if (parent?.type !== "ObjectExpression") return undefined;
      const skipUnknown = property === "animation";
      return (leaf) => animationCascade(declarationsOf(parent, { node, leaf, skipUnknown }));
    }

    return {
      ...classes,
      Property(node: ESTree.ObjectProperty) {
        const key = propertyKey(node);
        if (!key) return;
        const property = key.includes("-") ? toCamelCase(key) : key;
        if (!DURATION_PROPERTIES.test(property)) return;
        if (!styles.inStyleContext(context, node, styleAttributes)) return;
        const ancestors = context.sourceCode.getAncestors(node as Node) as unknown as ESTree.Node[];
        const press = ancestors.some((ancestor) => ancestor.type === "Property" && propertyKey(ancestor as ESTree.ObjectProperty) === ":active");
        checkLeaves(property, node.value, press, ANIMATION_PROPERTY.test(property) ? animationCascadeOf(node, property) : undefined);
      },
      JSXAttribute(node: ESTree.JSXAttribute) {
        classes.JSXAttribute(node);
        if (node.name.type !== "JSXIdentifier" || !MOTION_PROPS.has(node.name.name)) return;
        if (node.value?.type !== "JSXExpressionContainer") return;
        const object = resolveObject(node.value.expression as ESTree.Node);
        if (object) checkMotion(object, node.name.name === "whileTap");
      },
    };
  },
});
