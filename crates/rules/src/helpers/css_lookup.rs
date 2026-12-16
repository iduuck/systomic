use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use globset::Glob;
use oxc_ast::ast::{
    Expression, ImportDeclarationSpecifier, JSXAttribute, JSXAttributeValue, Program, Statement,
};
use systomic_project::{CssSyntax, parse_css};

use crate::classes::{LocalConsts, collect_from_jsx_attribute, split_classes};
use crate::helpers::css_walk::collect_css_sheet;
use crate::helpers::jsx::unwrap_parens;
use crate::helpers::project_index::ProjectIndex;

#[derive(Debug, Clone)]
pub struct OwnedCssDecl {
    pub prop: String,
    pub value: String,
    pub stmt_index: usize,
}

#[derive(Debug, Clone)]
pub struct OwnedCssApply {
    pub params: String,
    pub stmt_index: usize,
}

#[derive(Debug, Clone)]
pub struct OwnedCssRule {
    pub resolved_selector: String,
    pub conditional: bool,
    pub desktop_only: bool,
    pub layered: bool,
    pub decls: Vec<OwnedCssDecl>,
    pub applies: Vec<OwnedCssApply>,
    pub order: usize,
}

#[derive(Debug, Clone, Default)]
pub struct OwnedStylesheet {
    pub rules: Vec<OwnedCssRule>,
    pub keyframes: HashMap<String, Vec<(String, String)>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectorTarget {
    Base,
    State,
    After,
    Before,
    WebkitScrollbar,
}

#[derive(Debug, Clone)]
pub struct MatchedCssRule {
    pub sheet_order: usize,
    pub rule_order: usize,
    pub class_name: String,
    pub selector: String,
    pub target: SelectorTarget,
    pub conditional: bool,
    pub desktop_only: bool,
    pub layered: bool,
    pub decls: Vec<OwnedCssDecl>,
    pub applies: Vec<OwnedCssApply>,
}

pub fn parse_owned_stylesheet(path: &Path) -> Option<OwnedStylesheet> {
    let source = fs::read_to_string(path).ok()?;
    let syntax = match path.extension().and_then(|e| e.to_str()) {
        Some("scss") => CssSyntax::Scss,
        _ => CssSyntax::Css,
    };
    let parsed = parse_css(&source, syntax).ok()?;
    let data = collect_css_sheet(&parsed, &source, 0);

    let rules = data
        .rules
        .into_iter()
        .enumerate()
        .map(|(order, r)| OwnedCssRule {
            resolved_selector: r.resolved_selector,
            conditional: r.conditional,
            desktop_only: r.desktop_only,
            layered: r.layered,
            decls: r
                .decls
                .into_iter()
                .map(|d| OwnedCssDecl {
                    prop: d.prop.to_string(),
                    value: d.value.to_string(),
                    stmt_index: d.stmt_index,
                })
                .collect(),
            applies: r
                .applies
                .into_iter()
                .map(|a| OwnedCssApply {
                    params: a.params.to_string(),
                    stmt_index: a.stmt_index,
                })
                .collect(),
            order,
        })
        .collect();

    let keyframes = data
        .keyframes
        .into_iter()
        .map(|(k, v)| {
            (
                k.to_string(),
                v.into_iter()
                    .map(|d| (d.prop.to_string(), d.value.to_string()))
                    .collect(),
            )
        })
        .collect();

    Some(OwnedStylesheet { rules, keyframes })
}

fn is_stylesheet_specifier(spec: &str) -> bool {
    spec.ends_with(".css")
        || spec.ends_with(".scss")
        || spec.ends_with(".sass")
        || spec.ends_with(".less")
}

/// Per-file stylesheet imports (CSS modules + side-effect CSS imports + global stylesheets).
#[derive(Debug, Default)]
pub struct FileStylesheets {
    /// Local default/namespace import name -> resolved CSS module path (`import styles from "./menu.module.css"`).
    pub css_modules: HashMap<String, PathBuf>,
    /// Ordered list of side-effect imported CSS files + configured global stylesheets (deduplicated).
    pub global_sheets: Vec<PathBuf>,
}

impl FileStylesheets {
    pub fn is_empty(&self) -> bool {
        self.css_modules.is_empty() && self.global_sheets.is_empty()
    }

    pub fn collect(
        file: &Path,
        program: &Program<'_>,
        configured_globs: &[String],
        project: &ProjectIndex,
    ) -> Self {
        let mut css_modules = HashMap::new();
        let mut global_sheets = Vec::new();
        let mut seen_paths: HashSet<PathBuf> = HashSet::new();

        let mut push_global = |p: PathBuf| {
            let canon = fs::canonicalize(&p).unwrap_or(p);
            if seen_paths.insert(canon.clone()) {
                global_sheets.push(canon);
            }
        };

        // 1. Configured global stylesheets (ordered before or alongside side-effect imports)
        if !configured_globs.is_empty() {
            let pkg_root = project.package_root(file);
            for path in expand_stylesheet_globs(&pkg_root, configured_globs) {
                push_global(path);
            }
        }

        // 2. File's own imports
        for stmt in &program.body {
            let Statement::ImportDeclaration(decl) = stmt else {
                continue;
            };
            let spec = decl.source.value.as_str();
            if !is_stylesheet_specifier(spec) {
                continue;
            }
            let Some(resolved) = project.resolve_path(file, spec) else {
                continue;
            };
            let specs: &[ImportDeclarationSpecifier<'_>] =
                decl.specifiers.as_deref().map_or(&[], |v| v.as_slice());
            if specs.is_empty() {
                push_global(resolved);
            } else {
                for s in specs {
                    match s {
                        ImportDeclarationSpecifier::ImportDefaultSpecifier(d) => {
                            css_modules.insert(d.local.name.to_string(), resolved.clone());
                        }
                        ImportDeclarationSpecifier::ImportNamespaceSpecifier(n) => {
                            css_modules.insert(n.local.name.to_string(), resolved.clone());
                        }
                        ImportDeclarationSpecifier::ImportSpecifier(_) => {
                            push_global(resolved.clone());
                        }
                    }
                }
            }
        }

        Self {
            css_modules,
            global_sheets,
        }
    }

    /// Collect all CSS rules matching a JSX element's class attribute (both CSS module refs like `styles.content`
    /// and plain class tokens matched against side-effect + configured global stylesheets).
    /// Also returns `all_keyframes` merged across all relevant sheets, and `has_css_module_ref` (true when
    /// `class_attr` referenced a resolved CSS module member like `styles.spacing`).
    pub fn lookup_for_class_attr(
        &self,
        source: &str,
        class_attr: &JSXAttribute<'_>,
        class_helpers: &[String],
        consts: Option<&LocalConsts<'_, '_>>,
        project: &ProjectIndex,
    ) -> ElementCssMatches {
        let mut out = ElementCssMatches::default();
        if self.is_empty() {
            return out;
        }

        // 1. Extract CSS module references (`styles.content`, `styles["content"]`)
        let mut module_refs: Vec<(PathBuf, String)> = Vec::new();
        if !self.css_modules.is_empty() {
            if let Some(JSXAttributeValue::ExpressionContainer(c)) = &class_attr.value {
                if let Some(expr) = c.expression.as_expression() {
                    collect_css_module_refs(expr, &self.css_modules, &mut module_refs, 0);
                }
            }
        }
        out.has_css_module_ref = !module_refs.is_empty();

        // 2. Extract plain class names from the class attribute
        let mut plain_classes: Vec<String> = Vec::new();
        if !self.global_sheets.is_empty() {
            let mut lits = Vec::new();
            collect_from_jsx_attribute(source, class_attr, class_helpers, consts, &mut lits);
            for lit in &lits {
                for tok in split_classes(&lit.value) {
                    if tok.variants.is_empty() && !plain_classes.iter().any(|c| c == tok.utility) {
                        plain_classes.push(tok.utility.to_string());
                    }
                }
            }
        }

        let mut sheet_order = 0usize;

        // 3. Match global & side-effect stylesheets (preserving stylesheet order!)
        if !plain_classes.is_empty() {
            for path in &self.global_sheets {
                let Some(sheet) = project.load_stylesheet(path) else {
                    continue;
                };
                for (k, v) in &sheet.keyframes {
                    out.keyframes.entry(k.clone()).or_insert_with(|| v.clone());
                }
                for rule in &sheet.rules {
                    for cls in &plain_classes {
                        for (sel, target) in match_class_in_selector(&rule.resolved_selector, cls) {
                            out.rules.push(MatchedCssRule {
                                sheet_order,
                                rule_order: rule.order,
                                class_name: cls.clone(),
                                selector: sel,
                                target,
                                conditional: rule.conditional,
                                desktop_only: rule.desktop_only,
                                layered: rule.layered,
                                decls: rule.decls.clone(),
                                applies: rule.applies.clone(),
                            });
                        }
                    }
                }
                sheet_order += 1;
            }
        }

        // 4. Match CSS module references
        for (path, cls) in &module_refs {
            let Some(sheet) = project.load_stylesheet(path) else {
                continue;
            };
            for (k, v) in &sheet.keyframes {
                out.keyframes.entry(k.clone()).or_insert_with(|| v.clone());
            }
            for rule in &sheet.rules {
                for (sel, target) in match_class_in_selector(&rule.resolved_selector, cls) {
                    out.rules.push(MatchedCssRule {
                        sheet_order,
                        rule_order: rule.order,
                        class_name: cls.clone(),
                        selector: sel,
                        target,
                        conditional: rule.conditional,
                        desktop_only: rule.desktop_only,
                        layered: rule.layered,
                        decls: rule.decls.clone(),
                        applies: rule.applies.clone(),
                    });
                }
            }
            sheet_order += 1;
        }

        // Keep stylesheet order, then rule order (independent of className token order!)
        out.rules.sort_by_key(|r| (r.sheet_order, r.rule_order));
        out
    }

    /// Look up a base CSS declaration on a bare HTML/SVG element selector (e.g. `svg { stroke-width: 1.5; }`)
    /// across all configured/side-effect stylesheets.
    pub fn lookup_tag_decl(&self, tag: &str, prop: &str, project: &ProjectIndex) -> Option<String> {
        let mut found = None;
        for path in &self.global_sheets {
            let Some(sheet) = project.load_stylesheet(path) else {
                continue;
            };
            for rule in &sheet.rules {
                if rule.conditional {
                    continue;
                }
                let matches_tag = split_selector_list(&rule.resolved_selector)
                    .iter()
                    .any(|s| s.trim().eq_ignore_ascii_case(tag));
                if !matches_tag {
                    continue;
                }
                for d in &rule.decls {
                    if d.prop.eq_ignore_ascii_case(prop) {
                        found = Some(d.value.clone());
                    }
                }
            }
        }
        found
    }

    pub fn load_all_global_keyframes(&self, project: &ProjectIndex) -> HashMap<String, Vec<(String, String)>> {
        let mut out = HashMap::new();
        for path in &self.global_sheets {
            if let Some(sheet) = project.load_stylesheet(path) {
                for (k, v) in &sheet.keyframes {
                    out.entry(k.clone()).or_insert_with(|| v.clone());
                }
            }
        }
        out
    }
}

#[derive(Debug, Default)]
pub struct ElementCssMatches {
    pub rules: Vec<MatchedCssRule>,
    pub keyframes: HashMap<String, Vec<(String, String)>>,
    pub has_css_module_ref: bool,
}

fn collect_css_module_refs(
    expr: &Expression<'_>,
    css_modules: &HashMap<String, PathBuf>,
    out: &mut Vec<(PathBuf, String)>,
    depth: u8,
) {
    if depth > 8 {
        return;
    }
    match unwrap_parens(expr) {
        Expression::StaticMemberExpression(m) => {
            if let Expression::Identifier(obj) = unwrap_parens(&m.object) {
                if let Some(path) = css_modules.get(obj.name.as_str()) {
                    out.push((path.clone(), m.property.name.to_string()));
                }
            }
        }
        Expression::ComputedMemberExpression(m) => {
            if let (Expression::Identifier(obj), Expression::StringLiteral(key)) =
                (unwrap_parens(&m.object), unwrap_parens(&m.expression))
            {
                if let Some(path) = css_modules.get(obj.name.as_str()) {
                    out.push((path.clone(), key.value.to_string()));
                }
            }
        }
        Expression::CallExpression(call) => {
            for arg in &call.arguments {
                if let Some(e) = arg.as_expression() {
                    collect_css_module_refs(e, css_modules, out, depth + 1);
                }
            }
        }
        Expression::ArrayExpression(arr) => {
            for el in &arr.elements {
                if let Some(e) = el.as_expression() {
                    collect_css_module_refs(e, css_modules, out, depth + 1);
                }
            }
        }
        Expression::ConditionalExpression(c) => {
            collect_css_module_refs(&c.consequent, css_modules, out, depth + 1);
            collect_css_module_refs(&c.alternate, css_modules, out, depth + 1);
        }
        Expression::LogicalExpression(l) => {
            collect_css_module_refs(&l.left, css_modules, out, depth + 1);
            collect_css_module_refs(&l.right, css_modules, out, depth + 1);
        }
        Expression::TemplateLiteral(tpl) => {
            for e in &tpl.expressions {
                collect_css_module_refs(e, css_modules, out, depth + 1);
            }
        }
        _ => {}
    }
}

fn split_selector_list(sel: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0u32;
    let mut start = 0usize;
    for (i, b) in sel.bytes().enumerate() {
        match b {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                parts.push(sel[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    let tail = sel[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

/// Match a single CSS class name against a resolved CSS selector list (e.g. `.grouped-hit::after, .grouped-hit::before`).
/// Only matches when `.{class_name}` is on the subject (rightmost) compound selector (NOT a descendant like `.nested .special path`).
pub fn match_class_in_selector(selector_list: &str, class_name: &str) -> Vec<(String, SelectorTarget)> {
    let needle = format!(".{class_name}");
    let mut out = Vec::new();

    for branch in split_selector_list(selector_list) {
        // Must have NO combinator after `.{class_name}` (i.e. `.{class_name}` must be in the rightmost compound!)
        let rightmost = rightmost_compound(branch);
        if !contains_exact_class(rightmost, &needle) {
            continue;
        }
        // Reject compound selectors with ancestor combinators (e.g. `.parent .child` might be conditional on ancestor)
        if rightmost.len() != branch.len() {
            continue;
        }

        let target = classify_compound_target(rightmost);
        out.push((branch.to_string(), target));
    }

    out
}

fn rightmost_compound(sel: &str) -> &str {
    let bytes = sel.as_bytes();
    let mut depth = 0u32;
    let mut last_sep = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth = depth.saturating_sub(1),
            b' ' | b'\t' | b'\n' | b'>' | b'+' | b'~' if depth == 0 => {
                last_sep = i + 1;
            }
            _ => {}
        }
    }
    sel[last_sep..].trim()
}

fn contains_exact_class(compound: &str, needle: &str) -> bool {
    let bytes = compound.as_bytes();
    let mut start = 0usize;
    while let Some(pos) = compound[start..].find(needle) {
        let idx = start + pos;
        let end = idx + needle.len();
        let next_ok = end == bytes.len()
            || !matches!(
                bytes[end],
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_'
            );
        if next_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

fn classify_compound_target(compound: &str) -> SelectorTarget {
    if compound.contains("::-webkit-scrollbar") || compound.contains(":-webkit-scrollbar") {
        return SelectorTarget::WebkitScrollbar;
    }
    if compound.ends_with("::after") || compound.ends_with(":after") {
        return SelectorTarget::After;
    }
    if compound.ends_with("::before") || compound.ends_with(":before") {
        return SelectorTarget::Before;
    }
    if compound.contains('[') || compound.contains(':') {
        return SelectorTarget::State;
    }
    SelectorTarget::Base
}

fn expand_stylesheet_globs(pkg_root: &Path, globs: &[String]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for pattern in globs {
        let candidate = pkg_root.join(pattern);
        if !pattern.contains('*') && !pattern.contains('?') && !pattern.contains('[') {
            if candidate.is_file() {
                out.push(candidate);
            }
            continue;
        }
        let Ok(matcher) = Glob::new(pattern).map(|g| g.compile_matcher()) else {
            continue;
        };
        let mut found = Vec::new();
        walk_dir_for_glob(pkg_root, pkg_root, &matcher, &mut found);
        found.sort();
        out.extend(found);
    }
    out
}

fn walk_dir_for_glob(
    root: &Path,
    dir: &Path,
    matcher: &globset::GlobMatcher,
    out: &mut Vec<PathBuf>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if path.is_dir() {
            if matches!(name_str.as_ref(), "node_modules" | ".git" | "dist" | "target") {
                continue;
            }
            walk_dir_for_glob(root, &path, matcher, out);
        } else if let Ok(rel) = path.strip_prefix(root) {
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if matcher.is_match(&rel_str) {
                out.push(path);
            }
        }
    }
}

/// Convenience helper for loading an `Arc<OwnedStylesheet>` directly from disk when not cached.
pub fn load_stylesheet_uncached(path: &Path) -> Option<Arc<OwnedStylesheet>> {
    parse_owned_stylesheet(path).map(Arc::new)
}
