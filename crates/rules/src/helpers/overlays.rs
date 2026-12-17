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
use crate::helpers::jsx::{JsRegex, jsx_name};
use crate::helpers::project_index::{ModuleSummary, ProjectIndex};

pub const OVERLAY_TAG: &str = "@systomic-overlay";

fn default_overlay_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"^(Dialog|AlertDialog|Sheet|Drawer|Modal|Popover|DropdownMenu|ContextMenu|Menubar|Tooltip|HoverCard|Hovercard|PreviewCard|Select|Combobox|CommandDialog|Collapsible)(\.?(Root|Portal|Content|Popup|Positioner|Backdrop|Overlay|Panel))?$|[a-z0-9](Dialog|Modal|Sheet|Drawer|Popover|Collapsible)$",
        )
        .unwrap()
    })
}

/// Overlay packages whose components are recognized automatically (matches `OVERLAY_PACKAGE` in `src/utils/overlays.ts`).
fn overlay_packages() -> &'static [&'static str] {
    &[
        "radix-ui",
        "@radix-ui/",
        "@base-ui/",
        "@base-ui-components/",
        "@headlessui/",
        "@ark-ui/",
        "@ariakit/",
        "react-aria-components",
        "vaul",
    ]
}

fn library_overlay_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"^(Dialog|AlertDialog|Sheet|Drawer|Modal|Popover|DropdownMenu|ContextMenu|Menubar|Menu|Tooltip|HoverCard|Hovercard|PreviewCard|Select|SelectPopover|Combobox|Listbox|Collapsible)(\.?(Root|Portal|Content|Popup|Positioner|Backdrop|Overlay|Panel))?$",
        )
        .unwrap()
    })
}

pub fn is_library_overlay_name(tag: &str) -> bool {
    library_overlay_regex().is_match(tag)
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
        ]
        .into_iter()
        .collect()
    })
}

fn is_tooltip_root_tag(tag: &str) -> bool {
    matches!(tag, "Tooltip" | "Tooltip.Root")
        || tag.ends_with("Tooltip")
        || tag.ends_with("Tooltip.Root")
}

fn is_overlay_part_tag(tag: &str) -> bool {
    let last = tag.rsplit('.').next().unwrap_or(tag);
    matches!(
        last,
        "Content" | "Popup" | "Panel" | "Portal" | "Positioner" | "Backdrop" | "Overlay" | "Arrow"
    ) || tag.ends_with("Content")
        || tag.ends_with("Popup")
        || tag.ends_with("Panel")
        || tag.ends_with("Portal")
        || tag.ends_with("Positioner")
        || tag.ends_with("Backdrop")
        || tag.ends_with("Overlay")
        || tag.ends_with("Arrow")
}

/// Whether a `<Tooltip>` (or `<Tooltip.Root>`) element acts as a self-triggered hover/focus wrapper
/// around its trigger child (e.g. `<Tooltip content="Copy"><Button /></Tooltip>` or `<Tooltip><Icon /></Tooltip>`),
/// rather than a controlled overlay without a trigger.
pub fn is_self_triggered_tooltip_element(el: &JSXElement<'_>, canonical_tag: Option<&str>) -> bool {
    let tag = jsx_name(&el.opening_element.name);
    if !is_tooltip_root_tag(&tag) && !canonical_tag.is_some_and(is_tooltip_root_tag) {
        return false;
    }

    let mut has_content_prop = false;
    for attr in &el.opening_element.attributes {
        let JSXAttributeItem::Attribute(a) = attr else {
            continue;
        };
        let JSXAttributeName::Identifier(id) = &a.name else {
            continue;
        };
        let name = id.name.as_str();
        if known_open_props().contains(name) || name == "defaultOpen" {
            return false;
        }
        if matches!(
            name,
            "content" | "label" | "title" | "text" | "tip" | "tooltip" | "description" | "message"
        ) {
            has_content_prop = true;
        }
    }
    if has_content_prop {
        return true;
    }

    // Without a content prop, a `<Tooltip>` that wraps non-part children (e.g. `<button>`, `<Icon />`, `{children}`)
    // uses its children as the hover/focus trigger. Only a tooltip whose children are exclusively overlay parts
    // (like `<Tooltip.Root><Tooltip.Content /></Tooltip.Root>`) lacks a trigger.
    let mut has_non_part_child = false;
    let mut has_part_child = false;
    for child in &el.children {
        match child {
            JSXChild::Text(t) => {
                if !t.value.trim().is_empty() {
                    has_non_part_child = true;
                }
            }
            JSXChild::Element(sub) => {
                let sub_tag = jsx_name(&sub.opening_element.name);
                if is_overlay_part_tag(&sub_tag) {
                    has_part_child = true;
                } else {
                    has_non_part_child = true;
                }
            }
            JSXChild::Fragment(_) | JSXChild::ExpressionContainer(_) | JSXChild::Spread(_) => {
                has_non_part_child = true;
            }
        }
    }
    has_non_part_child && !has_part_child
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenPropState {
    /// No `open` / `isOpen` / `show` / `opened` / `visible` attribute on the element.
    None,
    /// Shorthand `open`, `open={true}`, or a non-dynamic truthy expression.
    AlwaysTrue,
    /// Explicitly `open={false}`.
    AlwaysFalse,
    /// Dynamic expression (e.g. `open={isOpen}`, `open={state.open}`) with extracted reference paths.
    Dynamic(Vec<String>),
}

fn member_path_of(expr: &Expression<'_>) -> Option<String> {
    match crate::helpers::jsx::unwrap_parens(expr) {
        Expression::Identifier(id) => Some(id.name.to_string()),
        Expression::ThisExpression(_) => Some("this".to_string()),
        Expression::StaticMemberExpression(m) => {
            let base = member_path_of(&m.object)?;
            Some(format!("{base}.{}", m.property.name.as_str()))
        }
        Expression::ChainExpression(c) => match &c.expression {
            oxc_ast::ast::ChainElement::StaticMemberExpression(m) => {
                let base = member_path_of(&m.object)?;
                Some(format!("{base}.{}", m.property.name.as_str()))
            }
            _ => None,
        },
        _ => None,
    }
}

pub fn collect_condition_paths(expr: &Expression<'_>, out: &mut Vec<String>) {
    let expr = crate::helpers::jsx::unwrap_parens(expr);
    if let Some(path) = member_path_of(expr) {
        if !matches!(path.as_str(), "undefined" | "null" | "true" | "false" | "Boolean") {
            out.push(path);
        }
        return;
    }
    match expr {
        Expression::UnaryExpression(u) => collect_condition_paths(&u.argument, out),
        Expression::LogicalExpression(l) => {
            collect_condition_paths(&l.left, out);
            collect_condition_paths(&l.right, out);
        }
        Expression::BinaryExpression(b) => {
            collect_condition_paths(&b.left, out);
            collect_condition_paths(&b.right, out);
        }
        Expression::ConditionalExpression(c) => {
            collect_condition_paths(&c.test, out);
            collect_condition_paths(&c.consequent, out);
            collect_condition_paths(&c.alternate, out);
        }
        Expression::ComputedMemberExpression(m) => {
            collect_condition_paths(&m.object, out);
        }
        Expression::CallExpression(c) => {
            collect_condition_paths(&c.callee, out);
            for arg in &c.arguments {
                if let Some(e) = arg.as_expression() {
                    collect_condition_paths(e, out);
                }
            }
        }
        Expression::ChainExpression(c) => match &c.expression {
            oxc_ast::ast::ChainElement::CallExpression(call) => {
                collect_condition_paths(&call.callee, out);
                for arg in &call.arguments {
                    if let Some(e) = arg.as_expression() {
                        collect_condition_paths(e, out);
                    }
                }
            }
            oxc_ast::ast::ChainElement::ComputedMemberExpression(m) => {
                collect_condition_paths(&m.object, out);
            }
            oxc_ast::ast::ChainElement::TSNonNullExpression(n) => {
                collect_condition_paths(&n.expression, out);
            }
            _ => {}
        },
        _ => {}
    }
}

/// Whether a guard condition (`cond_paths`) controls or invalidates the overlay's `open` prop (`open_paths`).
/// Exact path matches always overlap (`props.open` == `props.open`, `open` == `open`), while sibling
/// properties (`props.canEdit` vs `props.open`, `modal.enabled` vs `modal.open`) do not.
pub fn paths_overlap(cond_paths: &[String], open_paths: &[String]) -> bool {
    for c in cond_paths {
        for o in open_paths {
            if c == o {
                return true;
            }
            // A non-`props`/`this` bare identifier guarding a property of itself (e.g. `modal && <Dialog open={modal.open} />`)
            // also unmounts the dialog when `modal` clears.
            if !c.contains('.')
                && !matches!(c.as_str(), "props" | "this")
                && o.starts_with(c.as_str())
                && o.as_bytes().get(c.len()) == Some(&b'.')
            {
                return true;
            }
            if !o.contains('.')
                && !matches!(o.as_str(), "props" | "this")
                && c.starts_with(o.as_str())
                && c.as_bytes().get(o.len()) == Some(&b'.')
            {
                return true;
            }
        }
    }
    false
}

pub fn is_overlay_package(specifier: &str) -> bool {
    overlay_packages().iter().any(|p| {
        if p.ends_with('/') {
            specifier.starts_with(p)
        } else {
            specifier == *p
        }
    })
}

/// Map a scoped overlay package (e.g. `@radix-ui/react-dialog`, `@radix-ui/react-tooltip`,
/// `@base-ui-components/react/menu`) to its canonical PascalCase family name (`Dialog`, `Tooltip`, `Menu`).
fn package_family_name(source: &str) -> Option<&'static str> {
    let low = source.to_ascii_lowercase();
    if low.contains("alert-dialog") {
        Some("AlertDialog")
    } else if low.contains("dialog") {
        Some("Dialog")
    } else if low.contains("popover") {
        Some("Popover")
    } else if low.contains("tooltip") {
        Some("Tooltip")
    } else if low.contains("hover-card") || low.contains("hovercard") {
        Some("HoverCard")
    } else if low.contains("dropdown-menu") {
        Some("DropdownMenu")
    } else if low.contains("context-menu") {
        Some("ContextMenu")
    } else if low.contains("menubar") {
        Some("Menubar")
    } else if low.contains("combobox") {
        Some("Combobox")
    } else if low.contains("select") {
        Some("Select")
    } else if low.contains("collapsible") {
        Some("Collapsible")
    } else if low.contains("drawer") || low == "vaul" {
        Some("Drawer")
    } else if low.contains("sheet") {
        Some("Sheet")
    } else if low.contains("/menu") {
        Some("Menu")
    } else {
        None
    }
}

#[derive(Debug, Clone)]
struct ImportedSymbol {
    source: String,
    imported: String,
    is_namespace: bool,
}

#[derive(Default)]
pub struct OverlayClassifier {
    imports: HashMap<String, ImportedSymbol>,
    extra_overlays: HashSet<String>,
    ignored_overlays: HashSet<String>,
    custom_pattern: Option<JsRegex>,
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
                        match spec {
                            oxc_ast::ast::ImportDeclarationSpecifier::ImportSpecifier(s) => {
                                let imported = match &s.imported {
                                    oxc_ast::ast::ModuleExportName::IdentifierName(i) => {
                                        i.name.to_string()
                                    }
                                    oxc_ast::ast::ModuleExportName::IdentifierReference(i) => {
                                        i.name.to_string()
                                    }
                                    oxc_ast::ast::ModuleExportName::StringLiteral(l) => {
                                        l.value.to_string()
                                    }
                                };
                                imports.insert(
                                    s.local.name.to_string(),
                                    ImportedSymbol {
                                        source: source.to_string(),
                                        imported,
                                        is_namespace: false,
                                    },
                                );
                            }
                            oxc_ast::ast::ImportDeclarationSpecifier::ImportDefaultSpecifier(s) => {
                                imports.insert(
                                    s.local.name.to_string(),
                                    ImportedSymbol {
                                        source: source.to_string(),
                                        imported: "default".to_string(),
                                        is_namespace: false,
                                    },
                                );
                            }
                            oxc_ast::ast::ImportDeclarationSpecifier::ImportNamespaceSpecifier(
                                s,
                            ) => {
                                imports.insert(
                                    s.local.name.to_string(),
                                    ImportedSymbol {
                                        source: source.to_string(),
                                        imported: "*".to_string(),
                                        is_namespace: true,
                                    },
                                );
                            }
                        }
                    }
                }
            }
        }

        let mut extra_overlays: HashSet<String> = config_overlays.include.iter().cloned().collect();
        let mut ignored_overlays: HashSet<String> =
            config_overlays.exclude.iter().cloned().collect();

        for key in ["overlays", "components"] {
            if let Some(arr) = rule_options.get(key).and_then(|v| v.as_array()) {
                for v in arr {
                    if let Some(s) = v.as_str() {
                        extra_overlays.insert(s.to_string());
                    }
                }
            }
        }
        for key in ["ignoreOverlays", "ignoreComponents"] {
            if let Some(arr) = rule_options.get(key).and_then(|v| v.as_array()) {
                for v in arr {
                    if let Some(s) = v.as_str() {
                        ignored_overlays.insert(s.to_string());
                    }
                }
            }
        }

        let custom_pattern = rule_options
            .get("overlayPattern")
            .and_then(|v| v.as_str())
            .and_then(JsRegex::compile);

        Self {
            imports,
            extra_overlays,
            ignored_overlays,
            custom_pattern,
        }
    }

    /// Compute canonical library tag (e.g. `import * as T from "@radix-ui/react-tooltip"; <T.Content />` -> `"Tooltip.Content"`,
    /// `import { Root } from "@radix-ui/react-dialog"; <Root />` -> `"Dialog.Root"`).
    fn canonical_library_tag(&self, tag: &str) -> Option<String> {
        let mut parts = tag.splitn(2, '.');
        let root = parts.next()?;
        let member = parts.next();
        let imp = self.imports.get(root)?;
        if !is_overlay_package(&imp.source) {
            return None;
        }
        if imp.is_namespace {
            let fam = package_family_name(&imp.source)?;
            return match member {
                Some(m) => Some(format!("{fam}.{m}")),
                None => Some(fam.to_string()),
            };
        }
        if imp.imported != "default" {
            if matches!(
                imp.imported.as_str(),
                "Root" | "Content" | "Popup" | "Portal" | "Overlay" | "Panel" | "Trigger"
            ) {
                if let Some(fam) = package_family_name(&imp.source) {
                    return Some(format!("{fam}.{}", imp.imported));
                }
            }
            return match member {
                Some(m) => Some(format!("{}.{m}", imp.imported)),
                None => Some(imp.imported.clone()),
            };
        }
        None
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
        if let Some(canon) = self.canonical_library_tag(tag) {
            if self.ignored_overlays.contains(&canon) {
                return true;
            }
            if let Some(root) = canon.split('.').next() {
                if self.ignored_overlays.contains(root) {
                    return true;
                }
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
        let root = tag.split('.').next().unwrap_or(tag);
        if self.extra_overlays.contains(root) {
            return true;
        }

        let canon = self.canonical_library_tag(tag);

        // When `overlayPattern` is explicitly configured, it replaces built-in overlay name matching
        // and applies directly to written and canonical library names (even for local components).
        if let Some(re) = &self.custom_pattern {
            if re.is_match(tag) || canon.as_deref().is_some_and(|c| re.is_match(c)) {
                return true;
            }
            return false;
        }

        // Check package imports
        if let Some(imp) = self.imports.get(root) {
            if is_overlay_package(&imp.source) {
                // Non-overlay library exports: React Aria `Select`/`Menu`, Headless UI `Listbox`, Ariakit `Select`, Radix Themes `Tooltip`
                if (imp.source == "react-aria-components"
                    && matches!(imp.imported.as_str(), "Select" | "Menu"))
                    || (imp.source == "@headlessui/react" && imp.imported == "Listbox")
                    || (imp.source == "@ariakit/react" && imp.imported == "Select")
                    || (imp.source == "@radix-ui/themes" && imp.imported == "Tooltip")
                {
                    return false;
                }
                if let Some(c) = &canon {
                    return is_library_overlay_name(c);
                }
                return is_library_overlay_name(tag);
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
            // If `tag` is a member expression (`Dialog.Root`, `Dialog.Content`) on an opaque object/Object.assign,
            // or an opaque wrapper (`withModal(...)`, `lazy(...)`), fall back to name matching!
            if !decl.is_opaque_decl && !tag.contains('.') {
                return false;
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

    /// Classify the `open` / `isOpen` / `show` / `opened` / `visible` attribute on an overlay opening element.
    pub fn open_prop_state(opening: &JSXOpeningElement<'_>) -> OpenPropState {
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
            return match &a.value {
                None => OpenPropState::AlwaysTrue,
                Some(JSXAttributeValue::ExpressionContainer(c)) => {
                    let Some(expr) = c.expression.as_expression() else {
                        return OpenPropState::None;
                    };
                    match crate::helpers::jsx::unwrap_parens(expr) {
                        Expression::BooleanLiteral(b) => {
                            if b.value {
                                OpenPropState::AlwaysTrue
                            } else {
                                OpenPropState::AlwaysFalse
                            }
                        }
                        other => {
                            let mut paths = Vec::new();
                            collect_condition_paths(other, &mut paths);
                            if paths.is_empty() {
                                OpenPropState::AlwaysTrue
                            } else {
                                OpenPropState::Dynamic(paths)
                            }
                        }
                    }
                }
                Some(_) => OpenPropState::AlwaysTrue,
            };
        }
        OpenPropState::None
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

    /// Whether an overlay element brings its own trigger (either at call site, as a trigger-wrapping
    /// `<Tooltip>`, or inside its own component declaration / multi-hop wrapper chain).
    pub fn is_self_triggered(
        &self,
        el: &JSXElement<'_>,
        current_summary: &ModuleSummary,
        project: &ProjectIndex,
    ) -> bool {
        let tag = jsx_name(&el.opening_element.name);
        let canon = self.canonical_library_tag(&tag);
        if is_self_triggered_tooltip_element(el, canon.as_deref()) {
            return true;
        }
        if Self::has_self_trigger(el, current_summary, project) {
            return true;
        }
        let root = tag.split('.').next().unwrap_or(&tag);
        let mut seen = HashSet::new();
        Self::decl_is_self_triggered(current_summary, root, project, 0, &mut seen)
    }

    fn decl_is_self_triggered(
        summary: &ModuleSummary,
        root: &str,
        project: &ProjectIndex,
        depth: usize,
        seen: &mut HashSet<(std::path::PathBuf, String)>,
    ) -> bool {
        if depth >= 4 {
            return false;
        }
        let Some((decl_file, decl)) = project.resolve_declaration(summary, root) else {
            return false;
        };
        if !seen.insert((decl_file.clone(), decl.name.clone())) {
            return false;
        }
        if decl.self_triggers_overlay {
            return true;
        }
        if decl.returned_root_tags.is_empty() {
            return false;
        }
        let decl_module = if decl_file == summary.file {
            None
        } else {
            project.load_module(&decl_file)
        };
        let target_summary = decl_module.as_deref().unwrap_or(summary);
        let mut checked_any = false;
        for returned_tag in &decl.returned_root_tags {
            let returned_root = returned_tag.split('.').next().unwrap_or(returned_tag);
            if returned_root == root && decl_file == summary.file {
                continue;
            }
            if Self::decl_is_self_triggered(target_summary, returned_root, project, depth + 1, seen) {
                checked_any = true;
            } else {
                return false;
            }
        }
        checked_any
    }

    /// Whether an overlay element contains its own trigger (e.g. `<Dialog.Trigger>`, `<MenuButton>`,
    /// `<Combobox.Input>`, `trigger={...}`, or a local/imported trigger wrapper like `<OpenButton />`).
    /// Never counts triggers inside `<*Content>` / `<*Popup>` / `<*Panel>` (those belong to nested overlays!).
    pub fn has_self_trigger(
        el: &JSXElement<'_>,
        current_summary: &ModuleSummary,
        project: &ProjectIndex,
    ) -> bool {
        for attr in &el.opening_element.attributes {
            if let JSXAttributeItem::Attribute(a) = attr {
                if let JSXAttributeName::Identifier(id) = &a.name {
                    if id.name.as_str() == "trigger" {
                        return true;
                    }
                }
            }
        }

        let outer_tag = jsx_name(&el.opening_element.name);
        let outer_kind = overlay_kind_of(&outer_tag);

        fn is_content_part(tag: &str) -> bool {
            let last = tag.rsplit('.').next().unwrap_or(tag);
            matches!(last, "Content" | "Popup" | "Panel" | "Viewport")
                || tag.ends_with("Content")
                || tag.ends_with("Popup")
                || tag.ends_with("Panel")
        }

        fn overlay_kind_of(tag: &str) -> Option<&'static str> {
            let low = tag.to_ascii_lowercase();
            if low.contains("alertdialog") {
                Some("alertdialog")
            } else if low.contains("dialog") || low.contains("modal") {
                Some("dialog")
            } else if low.contains("popover") {
                Some("popover")
            } else if low.contains("dropdownmenu") || low.contains("menu") {
                Some("menu")
            } else if low.contains("tooltip") {
                Some("tooltip")
            } else if low.contains("sheet") {
                Some("sheet")
            } else if low.contains("drawer") {
                Some("drawer")
            } else if low.contains("combobox") {
                Some("combobox")
            } else if low.contains("select") {
                Some("select")
            } else {
                None
            }
        }

        fn is_trigger_tag(
            tag: &str,
            outer_kind: Option<&str>,
            inside_nested_overlay: bool,
            current_summary: &ModuleSummary,
            project: &ProjectIndex,
        ) -> bool {
            let direct = tag.ends_with(".Trigger")
                || tag.ends_with("Trigger")
                || tag == "MenuButton"
                || tag.ends_with(".Button")
                || tag == "Combobox.Input"
                || tag == "ComboboxInput";
            if direct {
                if inside_nested_overlay {
                    // Inside a nested `<Tooltip>` or `<DropdownMenu>`, only count a trigger that explicitly
                    // matches the outer overlay's kind (e.g. `<DialogTrigger>` inside `<Tooltip>` inside `<Dialog>`).
                    return outer_kind.is_some() && overlay_kind_of(tag) == outer_kind;
                }
                return true;
            }
            if !inside_nested_overlay {
                let root = tag.split('.').next().unwrap_or(tag);
                if let Some((_, decl)) = project.resolve_declaration(current_summary, root) {
                    if decl.rendered_tags.iter().any(|t| {
                        t.ends_with(".Trigger")
                            || t.ends_with("Trigger")
                            || t == "MenuButton"
                            || t.ends_with(".Button")
                    }) {
                        return true;
                    }
                }
            }
            false
        }

        fn contains_trigger(
            children: &[JSXChild<'_>],
            outer_kind: Option<&str>,
            inside_nested_overlay: bool,
            current_summary: &ModuleSummary,
            project: &ProjectIndex,
        ) -> bool {
            for child in children {
                match child {
                    JSXChild::Element(inner) => {
                        let tag = jsx_name(&inner.opening_element.name);
                        if is_trigger_tag(
                            &tag,
                            outer_kind,
                            inside_nested_overlay,
                            current_summary,
                            project,
                        ) {
                            return true;
                        }
                        if is_content_part(&tag) {
                            // Never look inside `<DialogContent>` for the outer dialog's trigger!
                            // Only descend inside `<DropdownMenuContent>` if we're ALREADY inside a nested overlay
                            // looking for `<DialogTrigger asChild>` (valid #50: `<Dialog><DropdownMenu><DropdownMenuContent><DialogTrigger ...>`).
                            if !inside_nested_overlay {
                                continue;
                            }
                        }
                        let enters_nested = inside_nested_overlay
                            || (is_library_overlay_name(&tag) && !is_content_part(&tag));
                        if contains_trigger(
                            &inner.children,
                            outer_kind,
                            enters_nested,
                            current_summary,
                            project,
                        ) {
                            return true;
                        }
                    }
                    JSXChild::Fragment(frag) => {
                        if contains_trigger(
                            &frag.children,
                            outer_kind,
                            inside_nested_overlay,
                            current_summary,
                            project,
                        ) {
                            return true;
                        }
                    }
                    _ => {}
                }
            }
            false
        }

        contains_trigger(&el.children, outer_kind, false, current_summary, project)
    }
}
