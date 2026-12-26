import { definePlugin } from "@oxlint/plugins";
import allowedChildren from "./rules/allowed-children.ts";
import animatedIconSwap from "./rules/animated-icon-swap.ts";
import animatedTextSwap from "./suggestions/animated-text-swap.ts";
import animationDuration from "./rules/animation-duration.ts";
import concentricRadius from "./rules/concentric-radius.ts";
import componentIcons from "./rules/component-icons.ts";
import componentOverrides from "./rules/component-overrides.ts";
import dropdownScrollPadding from "./rules/dropdown-scroll-padding.ts";
import enforceSkeleton from "./rules/enforce-skeleton.ts";
import focusVisible from "./rules/focus-visible.ts";
import hitSlop from "./rules/hit-slop.ts";
import interactiveCursor from "./rules/interactive-cursor.ts";
import interactiveSelectNone from "./rules/interactive-select-none.ts";
import inputFontSize from "./rules/input-font-size.ts";
import letterSpacing from "./rules/letter-spacing.ts";
import maxBlur from "./suggestions/max-blur.ts";
import noConditionalExitContent from "./rules/no-conditional-exit-content.ts";
import noConditionalOverlay from "./rules/no-conditional-overlay.ts";
import noNativeScrollbar from "./rules/no-native-scrollbar.ts";
import noHardcodedValues from "./rules/no-hardcoded-values.ts";
import originAwareScale from "./rules/origin-aware-scale.ts";
import preferComponent from "./rules/prefer-component.ts";
import preferSemanticColors from "./rules/prefer-semantic-colors.ts";
import preferTemporal from "./rules/prefer-temporal.ts";
import preferTemporalOverLibraries from "./rules/prefer-temporal-over-libraries.ts";
import requiredParent from "./rules/required-parent.ts";
import requiredParts from "./rules/required-parts.ts";
import tabularNums from "./rules/tabular-nums.ts";
import preferDvh from "./suggestions/prefer-dvh.ts";
import preferTransition from "./suggestions/prefer-transition.ts";

const plugin = definePlugin({
  meta: { name: "systomic" },
  rules: {
    "allowed-children": allowedChildren,
    "animated-icon-swap": animatedIconSwap,
    "animated-text-swap": animatedTextSwap,
    "animation-duration": animationDuration,
    "component-icons": componentIcons,
    "component-overrides": componentOverrides,
    "concentric-radius": concentricRadius,
    "dropdown-scroll-padding": dropdownScrollPadding,
    "enforce-skeleton": enforceSkeleton,
    "focus-visible": focusVisible,
    "hit-slop": hitSlop,
    "input-font-size": inputFontSize,
    "interactive-cursor": interactiveCursor,
    "interactive-select-none": interactiveSelectNone,
    "letter-spacing": letterSpacing,
    "max-blur": maxBlur,
    "no-conditional-exit-content": noConditionalExitContent,
    "no-conditional-overlay": noConditionalOverlay,
    "no-hardcoded-values": noHardcodedValues,
    "no-native-scrollbar": noNativeScrollbar,
    "origin-aware-scale": originAwareScale,
    "prefer-component": preferComponent,
    "prefer-dvh": preferDvh,
    "prefer-semantic-colors": preferSemanticColors,
    "prefer-temporal": preferTemporal,
    "prefer-transition": preferTransition,
    "prefer-temporal-over-libraries": preferTemporalOverLibraries,
    "required-parent": requiredParent,
    "required-parts": requiredParts,
    "tabular-nums": tabularNums,
  },
});

export default plugin;
