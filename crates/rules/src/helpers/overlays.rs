use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use oxc_ast::ast::{
    Expression, JSXAttributeItem, JSXAttributeName, JSXAttributeValue, JSXChild, JSXElement,
    JSXOpeningElement, Program, Statement,
};
use regex::Regex;
use serde_json::Value;
use systomic_config::OverlaysConfig;

use crate::helpers::annotations::comment_has_tag;
use crate::helpers::jsx::jsx_name;
use crate::helpers::project_index::{ModuleSummary, ProjectIndex};

pub const OVERLAY_TAG: &str = "@systomic-overlay";

fn default_overlay_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"^(Dialog|AlertDialog|Sheet|Drawer|Modal|Popover|DropdownMenu|ContextMenu|Menubar|Tooltip|HoverCard|PreviewCard|Select|Combobox|CommandDialog)(\.?(Root|Portal|Content|Popup|Positioner|Backdrop|Overlay))?$|[a-z0-9](Dialog|Modal|Sheet|Drawer|Popover)$",
        )
        .unwrap()
    })
}

/// Overlay packages whose components are recognized automatically.
fn overlay_packages() -> &'static [&'static str] {
    &[
        "radix-ui",
        "@radix-ui/",
        "@base-ui/react",
        "@base-ui-components/react",
        "@headlessui/react",
        "react-aria-components",
        "@ariakit/react",
        "vaul",
        "cmdk",
        "@floating-ui/react",
        "@mantine/core",
        "@chakra-ui/react",
        "@mui/material",
        "antd",
        "sonner",
        "framer-motion",
        "motion/react",
    ]
}

fn known_overlay_roots() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| {
        [
            "Dialog",
            "AlertDialog",
            "Popover",
            "Tooltip",
            "HoverCard",
            "DropdownMenu",
            "ContextMenu",
            "Menubar",
            "NavigationMenu",
            "Select",
            "Combobox",
            "Drawer",
            "Modal",
            "Sheet",
            "SlideOver",
            "Flyout",
            "ActionSheet",
            "BottomSheet",
            "CommandDialog",
            "ModalTrigger",
            "DialogTrigger",
            "PopoverTrigger",
            "TooltipTrigger",
            "MenuTrigger",
            "SelectTrigger",
            "Disclosure",
        ]
        .into_iter()
        .collect()
    })
}

fn known_overlay_subparts() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| {
        [
            "Root",
            "Content",
            "Popup",
            "Panel",
            "Overlay",
            "Backdrop",
            "Portal",
            "Positioner",
        ]
        .into_iter()
        .collect()
    })
}

fn known_open_props() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| {
        [
            "open",
            "isOpen",
            "opened",
            "visible",
            "show",
            "active",
            "expanded",
        ]
        .into_iter()
        .collect()
    })
}

pub fn is_overlay_package(specifier: &str) -> bool {
    overlay_packages()
        .iter()
        .any(|p| specifier == *p || specifier.starts_with(p))
}

#[derive(Debug, Default)]
pub struct OverlayClassifier {
    /// Local identifier -> import source package (when imported).
    imports: HashMap<String, String>,
    /// Extra overlay names from config + rule options.
    extra_overlays: HashSet<String>,
    /// Ignored overlay names from config + rule options.
    ignored_overlays: HashSet<String>,
}

impl OverlayClassifier {
    pub fn new(
        program: &Program<'_>,
        config_overlays: &OverlaysConfig,
        rule_options: &Value,
    ) -> Self {
        let mut imports = HashMap::new();
        for stmt in &program.body {
            if let Statement::ImportDeclaration(decl) = stmt {
                let source = decl.source.value.as_str();
                if let Some(specifiers) = &decl.specifiers {
                    for spec in specifiers {
                        let local = match spec {
                            oxc_ast::ast::ImportDeclarationSpecifier::ImportSpecifier(s) => {
                                s.local.name.as_str()
                            }
                            oxc_ast::ast::ImportDeclarationSpecifier::ImportDefaultSpecifier(s) => {
                                s.local.name.as_str()
                            }
                            oxc_ast::ast::ImportDeclarationSpecifier::ImportNamespaceSpecifier(
                                s,
                            ) => s.local.name.as_str(),
                        };
                        imports.insert(local.to_string(), source.to_string());
                    }
                }
            }
        }

        let mut extra_overlays: HashSet<String> = config_overlays.include.iter().cloned().collect();
        let mut ignored_overlays: HashSet<String> =
            config_overlays.exclude.iter().cloned().collect();

        if let Some(arr) = rule_options.get("overlays").and_then(|v| v.as_array()) {
            for v in arr {
                if let Some(s) = v.as_str() {
                    extra_overlays.insert(s.to_string());
                }
            }
        }
        if let Some(arr) = rule_options
            .get("ignoreOverlays")
            .and_then(|v| v.as_array())
        {
            for v in arr {
                if let Some(s) = v.as_str() {
                    ignored_overlays.insert(s.to_string());
                }
            }
        }

        Self {
            imports,
            extra_overlays,
            ignored_overlays,
        }
    }

    pub fn is_ignored(&self, tag: &str) -> bool {
        if self.ignored_overlays.contains(tag) {
            return true;
        }
        if let Some(root) = tag.split('.').next() {
            if self.ignored_overlays.contains(root) {
                return true;
            }
        }
        false
    }

    /// Whether a JSX tag is recognized as an overlay element (either root or content/popup).
    pub fn is_overlay_tag(
        &self,
        tag: &str,
        current_summary: &ModuleSummary,
        project: &ProjectIndex,
    ) -> bool {
        if self.is_ignored(tag) {
            return false;
        }
        if self.extra_overlays.contains(tag) {
            return true;
        }
        let (root, subpart) = match tag.split_once('.') {
            Some((r, s)) => (r, Some(s)),
            None => (tag, None),
        };
        if self.extra_overlays.contains(root) {
            return true;
        }
        // Check package imports
        if let Some(src) = self.imports.get(root) {
            if is_overlay_package(src) {
                if let Some(sub) = subpart {
                    if sub == "Trigger" || sub == "Close" || sub == "Title" || sub == "Description"
                    {
                        return false;
                    }
                    return known_overlay_subparts().contains(sub)
                        || known_overlay_roots().contains(root);
                }
                return known_overlay_roots().contains(root)
                    || root.ends_with("Dialog")
                    || root.ends_with("Modal")
                    || root.ends_with("Drawer")
                    || root.ends_with("Sheet")
                    || root.ends_with("Popover")
                    || root.ends_with("Tooltip")
                    || root.ends_with("Menu");
            }
        }
        // Check `@systomic-overlay` tag or component returning an overlay (local or cross-file)
        if let Some((_, decl)) = project.resolve_declaration(current_summary, root) {
            if decl
                .comment
                .as_deref()
                .is_some_and(|c| comment_has_tag(c, OVERLAY_TAG))
            {
                return true;
            }
            if decl.renders_overlay_root {
                return true;
            }
        }
        // Name-based fallback matching DEFAULT_OVERLAY_PATTERN (`Dialog.Root`, `ConfirmDialog`, `EditUserSheet`, etc.)
        if default_overlay_regex().is_match(tag) {
            return true;
        }
        false
    }

    /// Whether a JSX element is an overlay component (matching `no-conditional-overlay` and `no-conditional-exit-content`).
    pub fn is_overlay_element(
        &self,
        opening: &JSXOpeningElement<'_>,
        current_summary: &ModuleSummary,
        project: &ProjectIndex,
    ) -> bool {
        let tag = jsx_name(&opening.name);
        if tag.starts_with(|c: char| c.is_ascii_lowercase()) {
            return false;
        }
        self.is_overlay_tag(&tag, current_summary, project)
    }

    /// Whether an opening element carries a known open-state prop (`open`, `isOpen`, `opened`, `visible`, `show`).
    pub fn has_open_prop(opening: &JSXOpeningElement<'_>) -> bool {
        opening.attributes.iter().any(|attr| {
            let JSXAttributeItem::Attribute(a) = attr else {
                return false;
            };
            let JSXAttributeName::Identifier(id) = &a.name else {
                return false;
            };
            known_open_props().contains(id.name.as_str())
        })
    }

    /// Return the expression of the open-state prop (`open={...}` / `isOpen={...}`), if present.
    pub fn open_prop_expr<'a>(opening: &'a JSXOpeningElement<'a>) -> Option<&'a Expression<'a>> {
        for attr in &opening.attributes {
            let JSXAttributeItem::Attribute(a) = attr else {
                continue;
            };
            let JSXAttributeName::Identifier(id) = &a.name else {
                continue;
            };
            if !known_open_props().contains(id.name.as_str()) {
                continue;
            }
            if let Some(JSXAttributeValue::ExpressionContainer(c)) = &a.value {
                return c.expression.as_expression();
            }
        }
        None
    }

    /// Return the expression of an onOpenChange-like handler prop if present.
    pub fn on_open_change_expr<'a>(
        opening: &'a JSXOpeningElement<'a>,
    ) -> Option<&'a Expression<'a>> {
        for attr in &opening.attributes {
            let JSXAttributeItem::Attribute(a) = attr else {
                continue;
            };
            let JSXAttributeName::Identifier(id) = &a.name else {
                continue;
            };
            if !matches!(
                id.name.as_str(),
                "onOpenChange" | "onClose" | "onDismiss" | "onRequestClose" | "onVisibleChange"
            ) {
                continue;
            }
            if let Some(JSXAttributeValue::ExpressionContainer(c)) = &a.value {
                return c.expression.as_expression();
            }
        }
        None
    }

    /// Whether an overlay element contains its own trigger (e.g. `<Dialog.Trigger>` or `trigger={...}`)
    /// so conditionally rendering it is NOT an open-state toggle — it's an entire trigger+overlay pair.
    pub fn has_self_trigger(el: &JSXElement<'_>) -> bool {
        // Prop like `trigger={...}`
        for attr in &el.opening_element.attributes {
            if let JSXAttributeItem::Attribute(a) = attr {
                if let JSXAttributeName::Identifier(id) = &a.name {
                    if id.name.as_str() == "trigger" {
                        return true;
                    }
                }
            }
        }
        // Direct or nested `<*.Trigger>` child
        fn contains_trigger(children: &[JSXChild<'_>]) -> bool {
            for child in children {
                if let JSXChild::Element(inner) = child {
                    let tag = jsx_name(&inner.opening_element.name);
                    if tag.ends_with(".Trigger") || tag.ends_with("Trigger") {
                        return true;
                    }
                    if contains_trigger(&inner.children) {
                        return true;
                    }
                } else if let JSXChild::Fragment(frag) = child {
                    if contains_trigger(&frag.children) {
                        return true;
                    }
                }
            }
            false
        }
        contains_trigger(&el.children)
    }
}
