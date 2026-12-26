use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use rayon::prelude::*;

use globset::{Glob, GlobSetBuilder};
use oxc_allocator::Allocator;
use oxc_ast::ast::{
    ArrowFunctionExpression, BindingPatternKind, CallExpression, Declaration,
    ExportDefaultDeclarationKind, Expression, Function, ImportDeclarationSpecifier,
    JSXAttributeItem, JSXAttributeName, JSXAttributeValue, JSXChild, JSXElement,
    ModuleExportName, ObjectPropertyKind, Program, PropertyKey, Statement, TSSignature, TSType,
    TSTypeName,
};
use oxc_span::GetSpan;
use systomic_config::ResolveConfig;
use systomic_project::{ModuleResolver, parse_js, source_type_for_path};

use crate::classes::split_classes;
use crate::helpers::annotations::{
    ReplaceException, comment_above, comment_has_tag, comment_tag_lines, parse_replaces_line,
};
use crate::helpers::jsx::{expr_static_string, jsx_name, unwrap_parens};
use crate::helpers::overlays::{
    OVERLAY_TAG, is_library_overlay_name, is_overlay_package, is_self_triggered_tooltip_element,
};

const MAX_RESOLVE_DEPTH: usize = 8;
const REPLACES_TAG: &str = "@systomic-replaces";
const SKIPPED_DIRS: &[&str] = &["node_modules", "dist", "build", "out", "coverage"];

#[derive(Debug, Clone)]
pub struct ImportBinding {
    pub source: String,
    pub imported: String,
    pub is_namespace: bool,
}

#[derive(Debug, Clone)]
pub enum ExportTarget {
    Local {
        local: String,
        comment: Option<String>,
    },
    Reexport {
        source: String,
        imported: String,
    },
    Inline(Box<DeclSummary>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StrokeValue {
    Missing,
    Dynamic,
    Static(String),
}

#[derive(Debug, Clone, Default)]
pub struct HostStrokeSummary {
    pub root_tag_name: Option<String>,
    pub children_stroke: Option<StrokeValue>,
    pub prop_strokes: HashMap<String, StrokeValue>,
    /// Variant-conditioned stroke widths from `cva(...)` / `sizeClasses[size]` / `size === "lg" ? 2 : 1.5`:
    /// `(prop_name, prop_value, stroke_value)`
    pub variant_strokes: Vec<(String, String, StrokeValue)>,
    /// Default values for variant props (from `cva.defaultVariants` or destructured param defaults `{ size = "sm" }`).
    pub default_variants: HashMap<String, String>,
    /// Whether the host uses variant-conditioned stroke widths (so a call-site `{...spread}` makes stroke dynamic).
    pub has_variant_strokes: bool,
}

#[derive(Debug, Clone)]
pub struct DeclSummary {
    pub name: String,
    pub comment: Option<String>,
    pub returns_numeric: bool,
    pub rendered_tags: Vec<String>,
    pub wraps_children_with: Vec<String>,
    pub renders_overlay_root: bool,
    pub self_triggers_overlay: bool,
    /// Top-level PascalCase JSX tags returned by this component (used for multi-hop overlay resolution).
    pub returned_root_tags: Vec<String>,
    /// True when the declaration is an opaque wrapper/object/lazy call (`withModal(...)`, `lazy(...)`, `{ Root }`, `Object.assign(...)`)
    /// whose rendered JSX cannot be inspected statically, so name-based overlay rules should still apply.
    pub is_opaque_decl: bool,
    /// Static class string literals collected from exported class constants / `cva` / `tv` / helper functions.
    pub class_strings: Vec<String>,
    pub host_stroke: Option<HostStrokeSummary>,
}

/// Compact owned representation of a TypeScript type for cross-file numeric inference.
#[derive(Debug, Clone)]
pub enum TypeRefSummary {
    Numeric,
    Named(String),
    Array(Box<TypeRefSummary>),
    Object(HashMap<String, TypeRefSummary>),
    Union(Vec<TypeRefSummary>),
    Intersection(Vec<TypeRefSummary>),
    Nullish,
    Other,
}

#[derive(Debug, Clone)]
pub struct TypeSummary {
    pub kind: TypeRefSummary,
    pub extends: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Replacement {
    pub tag: String,
    pub component: String,
    pub except: Vec<ReplaceException>,
    pub file: Option<PathBuf>,
}

#[derive(Debug, Default)]
pub struct ReplacementIndex {
    pub replacements: Vec<Replacement>,
    pub by_tag: HashMap<String, Vec<Replacement>>,
    pub declaring_files: HashSet<PathBuf>,
}

impl ReplacementIndex {
    pub fn from_replacements(replacements: Vec<Replacement>) -> Self {
        let mut by_tag: HashMap<String, Vec<Replacement>> = HashMap::new();
        let mut declaring_files: HashSet<PathBuf> = HashSet::new();
        for rep in &replacements {
            if let Some(f) = &rep.file {
                declaring_files.insert(f.clone());
            }
            by_tag.entry(rep.tag.clone()).or_default().push(rep.clone());
        }
        Self {
            replacements,
            by_tag,
            declaring_files,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ModuleSummary {
    pub file: PathBuf,
    pub imports: HashMap<String, ImportBinding>,
    pub locals: HashMap<String, DeclSummary>,
    pub exports: HashMap<String, ExportTarget>,
    pub star_exports: Vec<String>,
    pub types: HashMap<String, TypeSummary>,
    pub local_replacements: Vec<Replacement>,
}

/// Shared, thread-safe project index for cross-file annotation/component/type/replacement lookups.
pub struct ProjectIndex {
    pub root_dir: PathBuf,
    pub resolver: ModuleResolver,
    modules: RwLock<HashMap<PathBuf, Option<Arc<ModuleSummary>>>>,
    stylesheets: RwLock<HashMap<PathBuf, Option<Arc<crate::helpers::css_lookup::OwnedStylesheet>>>>,
    replacements: RwLock<HashMap<String, Arc<ReplacementIndex>>>,
    scan_lock: Mutex<()>,
}

impl ProjectIndex {
    pub fn new(root_dir: PathBuf, resolve_config: &ResolveConfig) -> Self {
        let resolver = ModuleResolver::new(root_dir.clone(), resolve_config);
        Self {
            root_dir,
            resolver,
            modules: RwLock::new(HashMap::new()),
            stylesheets: RwLock::new(HashMap::new()),
            replacements: RwLock::new(HashMap::new()),
            scan_lock: Mutex::new(()),
        }
    }

    pub fn resolve_path(&self, from_file: &Path, specifier: &str) -> Option<PathBuf> {
        self.resolver.resolve(from_file, specifier)
    }

    pub fn load_stylesheet(
        &self,
        path: &Path,
    ) -> Option<Arc<crate::helpers::css_lookup::OwnedStylesheet>> {
        let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if let Ok(guard) = self.stylesheets.read() {
            if let Some(hit) = guard.get(&canonical) {
                return hit.clone();
            }
        }
        let parsed = crate::helpers::css_lookup::load_stylesheet_uncached(&canonical);
        if let Ok(mut guard) = self.stylesheets.write() {
            guard.insert(canonical, parsed.clone());
        }
        parsed
    }

    pub fn package_root(&self, file: &Path) -> PathBuf {
        let dir = file.parent().unwrap_or(&self.root_dir);
        self.resolver.package_root(dir)
    }

    /// Summarize an already-parsed program (used for the currently linted file without re-parsing).
    pub fn summarize_program(file: &Path, source: &str, program: &Program<'_>) -> ModuleSummary {
        extract_module_summary(file, source, program)
    }

    /// Load & cache a module's summary from disk (parsed at most once across all worker threads).
    pub fn load_module(&self, path: &Path) -> Option<Arc<ModuleSummary>> {
        if let Ok(guard) = self.modules.read() {
            if let Some(cached) = guard.get(path) {
                return cached.clone();
            }
        }

        let summary = parse_file_summary(path).map(Arc::new);
        if let Ok(mut guard) = self.modules.write() {
            guard.insert(path.to_path_buf(), summary.clone());
        }
        summary
    }

    /// Resolve a local or imported class helper / constant to its static class strings.
    pub fn resolve_class_strings(
        &self,
        current: &ModuleSummary,
        local: &str,
    ) -> Option<Vec<String>> {
        let (_, decl) = self.resolve_declaration(current, local)?;
        if decl.class_strings.is_empty() {
            None
        } else {
            Some(decl.class_strings)
        }
    }

    /// Resolve a local or imported declaration from `current` (following re-exports & `export *`).
    pub fn resolve_declaration(
        &self,
        current: &ModuleSummary,
        local: &str,
    ) -> Option<(PathBuf, DeclSummary)> {
        if let Some(decl) = current.locals.get(local) {
            return Some((current.file.clone(), decl.clone()));
        }
        let imp = current.imports.get(local)?;
        if imp.is_namespace {
            return None;
        }
        let target = self.resolver.resolve(&current.file, &imp.source)?;
        let mut seen = HashSet::new();
        self.find_export_decl(&target, &imp.imported, 0, &mut seen)
    }

    /// Resolve `member` of a namespace import (`import * as UI from "./ui"`, then `UI.TabsList`),
    /// following re-exports & `export *` in the imported module.
    pub fn resolve_namespace_member(
        &self,
        current: &ModuleSummary,
        namespace: &str,
        member: &str,
    ) -> Option<(PathBuf, DeclSummary)> {
        let imp = current.imports.get(namespace)?;
        if !imp.is_namespace {
            return None;
        }
        let target = self.resolver.resolve(&current.file, &imp.source)?;
        let mut seen = HashSet::new();
        self.find_export_decl(&target, member, 0, &mut seen)
    }

    fn find_export_decl(
        &self,
        file: &Path,
        name: &str,
        depth: usize,
        seen: &mut HashSet<(PathBuf, String)>,
    ) -> Option<(PathBuf, DeclSummary)> {
        if depth > MAX_RESOLVE_DEPTH {
            return None;
        }
        let canonical = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
        if !seen.insert((canonical.clone(), name.to_string())) {
            return None;
        }
        let module = self.load_module(&canonical)?;
        if let Some(target) = module.exports.get(name) {
            match target {
                ExportTarget::Inline(decl) => return Some((module.file.clone(), (**decl).clone())),
                ExportTarget::Local { local, comment } => {
                    if let Some(mut decl) = module.locals.get(local).cloned() {
                        if decl.comment.is_none() && comment.is_some() {
                            decl.comment = comment.clone();
                        }
                        return Some((module.file.clone(), decl));
                    }
                    if let Some(imp) = module.imports.get(local) {
                        if let Some(next_file) = self.resolver.resolve(&module.file, &imp.source) {
                            let mut found =
                                self.find_export_decl(&next_file, &imp.imported, depth + 1, seen)?;
                            if found.1.comment.is_none() && comment.is_some() {
                                found.1.comment = comment.clone();
                            }
                            return Some(found);
                        }
                    }
                }
                ExportTarget::Reexport { source, imported } => {
                    if let Some(next_file) = self.resolver.resolve(&module.file, source) {
                        return self.find_export_decl(&next_file, imported, depth + 1, seen);
                    }
                }
            }
        }
        for star_source in &module.star_exports {
            if let Some(next_file) = self.resolver.resolve(&module.file, star_source) {
                if let Some(found) = self.find_export_decl(&next_file, name, depth + 1, seen) {
                    return Some(found);
                }
            }
        }
        None
    }

    /// Resolve a local or imported TypeScript interface / type alias for numeric inference.
    pub fn resolve_type(
        &self,
        current: &Arc<ModuleSummary>,
        name: &str,
    ) -> Option<(Arc<ModuleSummary>, TypeSummary)> {
        if let Some(ty) = current.types.get(name) {
            return Some((Arc::clone(current), ty.clone()));
        }
        let imp = current.imports.get(name)?;
        if imp.is_namespace {
            return None;
        }
        let target = self.resolver.resolve(&current.file, &imp.source)?;
        let mut seen = HashSet::new();
        self.find_export_type(&target, &imp.imported, 0, &mut seen)
    }

    fn find_export_type(
        &self,
        file: &Path,
        name: &str,
        depth: usize,
        seen: &mut HashSet<(PathBuf, String)>,
    ) -> Option<(Arc<ModuleSummary>, TypeSummary)> {
        if depth > MAX_RESOLVE_DEPTH {
            return None;
        }
        let canonical = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
        if !seen.insert((canonical.clone(), name.to_string())) {
            return None;
        }
        let module = self.load_module(&canonical)?;
        if let Some(ty) = module.types.get(name) {
            return Some((Arc::clone(&module), ty.clone()));
        }
        if let Some(target) = module.exports.get(name) {
            match target {
                ExportTarget::Local { local, .. } => {
                    if let Some(ty) = module.types.get(local) {
                        return Some((Arc::clone(&module), ty.clone()));
                    }
                    if let Some(imp) = module.imports.get(local) {
                        if let Some(next_file) = self.resolver.resolve(&module.file, &imp.source) {
                            return self.find_export_type(&next_file, &imp.imported, depth + 1, seen);
                        }
                    }
                }
                ExportTarget::Reexport { source, imported } => {
                    if let Some(next_file) = self.resolver.resolve(&module.file, source) {
                        return self.find_export_type(&next_file, imported, depth + 1, seen);
                    }
                }
                ExportTarget::Inline(_) => {}
            }
        }
        for star_source in &module.star_exports {
            if let Some(next_file) = self.resolver.resolve(&module.file, star_source) {
                if let Some(found) = self.find_export_type(&next_file, name, depth + 1, seen) {
                    return Some(found);
                }
            }
        }
        None
    }

    /// Scan `root` once for `@systomic-replaces` annotations (only parsing files whose bytes contain the tag).
    pub fn scan_replacements(
        &self,
        root: &Path,
        sources: Option<&[String]>,
    ) -> Arc<ReplacementIndex> {
        let cache_key = match sources {
            None => root.to_string_lossy().into_owned(),
            Some(list) => format!("{}\0{}", root.display(), list.join("\0")),
        };

        if let Ok(guard) = self.replacements.read() {
            if let Some(hit) = guard.get(&cache_key) {
                return Arc::clone(hit);
            }
        }

        // Prevent thundering herd: only one worker scans the project; others wait and reuse the cached index.
        let _scan_guard = self.scan_lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(guard) = self.replacements.read() {
            if let Some(hit) = guard.get(&cache_key) {
                return Arc::clone(hit);
            }
        }

        let files = match sources {
            None => walk_default_sources(root),
            Some(globs) => walk_custom_sources(root, globs),
        };

        let needle = REPLACES_TAG.as_bytes();
        let mut replacements: Vec<Replacement> = files
            .par_iter()
            .filter_map(|file| {
                let bytes = fs::read(file).ok()?;
                if !bytes_contain(&bytes, needle) {
                    return None;
                }
                let module = self.load_module(file)?;
                if module.local_replacements.is_empty() {
                    return None;
                }
                let canon = fs::canonicalize(file).unwrap_or_else(|_| file.clone());
                Some(
                    module
                        .local_replacements
                        .iter()
                        .cloned()
                        .map(|mut r| {
                            r.file = Some(canon.clone());
                            r
                        })
                        .collect::<Vec<_>>(),
                )
            })
            .flatten()
            .collect();

        replacements.sort_by(|a, b| a.file.cmp(&b.file).then_with(|| a.component.cmp(&b.component)));
        let index = Arc::new(ReplacementIndex::from_replacements(replacements));

        if let Ok(mut guard) = self.replacements.write() {
            guard.insert(cache_key, Arc::clone(&index));
        }
        index
    }
}

fn bytes_contain(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn is_parseable_ext(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("tsx" | "ts" | "jsx" | "js" | "mts" | "cts" | "mjs" | "cjs")
    )
}

fn walk_default_sources(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        let entries: Vec<_> = rd.flatten().collect();
        if dir != root
            && entries
                .iter()
                .any(|e| e.file_name().to_str() == Some("package.json"))
        {
            continue;
        }
        for entry in entries {
            let path = entry.path();
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_dir() {
                if name_str.starts_with('.') || SKIPPED_DIRS.contains(&name_str) {
                    continue;
                }
                stack.push(path);
            } else if ft.is_file() && is_parseable_ext(&path) {
                files.push(path);
            }
        }
    }
    files
}

fn walk_custom_sources(root: &Path, patterns: &[String]) -> Vec<PathBuf> {
    let mut builder = GlobSetBuilder::new();
    let mut include_node_modules = false;
    for pat in patterns {
        if pat.contains("node_modules") {
            include_node_modules = true;
        }
        if let Ok(g) = Glob::new(pat) {
            builder.add(g);
        }
    }
    let Ok(globset) = builder.build() else {
        return Vec::new();
    };

    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_dir() {
                if !include_node_modules && name_str == "node_modules" {
                    continue;
                }
                stack.push(path);
            } else if ft.is_file() && is_parseable_ext(&path) {
                if let Ok(rel) = path.strip_prefix(root) {
                    if globset.is_match(rel) {
                        files.push(path);
                    }
                }
            }
        }
    }
    files
}

fn parse_file_summary(path: &Path) -> Option<ModuleSummary> {
    let source_type = source_type_for_path(path)?;
    let source = fs::read_to_string(path).ok()?;
    let allocator = Allocator::default();
    let parsed = parse_js(&allocator, &source, source_type);
    Some(extract_module_summary(path, &source, &parsed.program))
}

fn module_export_name(name: &ModuleExportName<'_>) -> String {
    match name {
        ModuleExportName::IdentifierName(id) => id.name.to_string(),
        ModuleExportName::IdentifierReference(id) => id.name.to_string(),
        ModuleExportName::StringLiteral(s) => s.value.to_string(),
    }
}

fn is_pascal_component(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_uppercase() && chars.any(|c| c.is_ascii_lowercase())
}

fn extract_module_summary(file: &Path, source: &str, program: &Program<'_>) -> ModuleSummary {
    let mut imports: HashMap<String, ImportBinding> = HashMap::new();
    let mut locals: HashMap<String, DeclSummary> = HashMap::new();
    let mut exports: HashMap<String, ExportTarget> = HashMap::new();
    let mut star_exports: Vec<String> = Vec::new();
    let mut types: HashMap<String, TypeSummary> = HashMap::new();
    let mut local_replacements: Vec<Replacement> = Vec::new();

    // First pass: collect imports so component analysis knows which packages are overlays.
    for stmt in &program.body {
        if let Statement::ImportDeclaration(decl) = stmt {
            let src = decl.source.value.to_string();
            if let Some(specifiers) = &decl.specifiers {
                for spec in specifiers {
                    match spec {
                        ImportDeclarationSpecifier::ImportSpecifier(s) => {
                            imports.entry(s.local.name.to_string()).or_insert_with(|| {
                                ImportBinding {
                                    source: src.clone(),
                                    imported: module_export_name(&s.imported),
                                    is_namespace: false,
                                }
                            });
                        }
                        ImportDeclarationSpecifier::ImportDefaultSpecifier(s) => {
                            imports.entry(s.local.name.to_string()).or_insert_with(|| {
                                ImportBinding {
                                    source: src.clone(),
                                    imported: "default".to_string(),
                                    is_namespace: false,
                                }
                            });
                        }
                        ImportDeclarationSpecifier::ImportNamespaceSpecifier(s) => {
                            imports.entry(s.local.name.to_string()).or_insert_with(|| {
                                ImportBinding {
                                    source: src.clone(),
                                    imported: "*".to_string(),
                                    is_namespace: true,
                                }
                            });
                        }
                    }
                }
            }
        }
    }

    // Second pass: collect local declarations, exports, types, and `@systomic-replaces`.
    for stmt in &program.body {
        let stmt_start = stmt.span().start;
        let stmt_comment = comment_above(source, &program.comments, stmt_start).map(str::to_string);

        match stmt {
            Statement::ExportNamedDeclaration(exp) => {
                if let Some(decl) = &exp.declaration {
                    collect_declaration(
                        decl,
                        stmt_comment.as_deref(),
                        &imports,
                        &mut locals,
                        &mut types,
                        true,
                        &mut exports,
                    );
                }
                for spec in &exp.specifiers {
                    let exported = module_export_name(&spec.exported);
                    let local = module_export_name(&spec.local);
                    if exports.contains_key(&exported) {
                        continue;
                    }
                    if let Some(src) = &exp.source {
                        exports.insert(
                            exported,
                            ExportTarget::Reexport {
                                source: src.value.to_string(),
                                imported: local,
                            },
                        );
                    } else {
                        exports.insert(
                            exported,
                            ExportTarget::Local {
                                local,
                                comment: stmt_comment.clone(),
                            },
                        );
                    }
                }
            }
            Statement::ExportDefaultDeclaration(exp) => {
                if !exports.contains_key("default") {
                    match &exp.declaration {
                        ExportDefaultDeclarationKind::Identifier(id) => {
                            exports.insert(
                                "default".to_string(),
                                ExportTarget::Local {
                                    local: id.name.to_string(),
                                    comment: stmt_comment.clone(),
                                },
                            );
                        }
                        ExportDefaultDeclarationKind::FunctionDeclaration(f) => {
                            let name = f
                                .id
                                .as_ref()
                                .map(|i| i.name.to_string())
                                .unwrap_or_else(|| "default".to_string());
                            let summary =
                                summarize_function(&name, f, stmt_comment.as_deref(), &imports);
                            if f.id.is_some() {
                                locals.entry(name.clone()).or_insert_with(|| summary.clone());
                            }
                            exports.insert("default".to_string(), ExportTarget::Inline(Box::new(summary)));
                        }
                        ExportDefaultDeclarationKind::ClassDeclaration(c) => {
                            let name = c
                                .id
                                .as_ref()
                                .map(|i| i.name.to_string())
                                .unwrap_or_else(|| "default".to_string());
                            let summary = DeclSummary {
                                name: name.clone(),
                                comment: stmt_comment.clone(),
                                returns_numeric: false,
                                rendered_tags: Vec::new(),
                                wraps_children_with: Vec::new(),
                                renders_overlay_root: false,
                                self_triggers_overlay: false,
                                returned_root_tags: Vec::new(),
                                is_opaque_decl: true,
                                class_strings: Vec::new(),
                                host_stroke: None,
                            };
                            if c.id.is_some() {
                                locals.entry(name).or_insert_with(|| summary.clone());
                            }
                            exports.insert("default".to_string(), ExportTarget::Inline(Box::new(summary)));
                        }
                        other => {
                            if let Some(expr) = other.as_expression() {
                                let summary = summarize_expr_decl(
                                    "default",
                                    expr,
                                    stmt_comment.as_deref(),
                                    &imports,
                                    &locals,
                                );
                                exports.insert("default".to_string(), ExportTarget::Inline(Box::new(summary)));
                            }
                        }
                    }
                }
            }
            Statement::ExportAllDeclaration(exp) => {
                if exp.exported.is_none() {
                    star_exports.push(exp.source.value.to_string());
                }
            }
            other => {
                if let Some(decl) = other.as_declaration() {
                    collect_declaration(
                        decl,
                        stmt_comment.as_deref(),
                        &imports,
                        &mut locals,
                        &mut types,
                        false,
                        &mut exports,
                    );
                }
            }
        }
    }

    // Enrich `host_stroke` for components with `cva`, local class maps, returned JSX vars, or forwarded icon props.
    if source.contains("stroke") {
        enrich_host_strokes(program, &mut locals, &mut exports);
    }

    // Collect `@systomic-replaces` from declared PascalCase components in this module.
    for decl in locals.values() {
        if !is_pascal_component(&decl.name) {
            continue;
        }
        let Some(comment) = &decl.comment else {
            continue;
        };
        if !comment.contains(REPLACES_TAG) {
            continue;
        }
        for line in comment_tag_lines(comment, REPLACES_TAG) {
            let (tags, except) = parse_replaces_line(&line);
            for tag in tags {
                local_replacements.push(Replacement {
                    tag,
                    component: decl.name.clone(),
                    except: except.clone(),
                    file: Some(file.to_path_buf()),
                });
            }
        }
    }

    ModuleSummary {
        file: file.to_path_buf(),
        imports,
        locals,
        exports,
        star_exports,
        types,
        local_replacements,
    }
}

fn collect_declaration(
    decl: &Declaration<'_>,
    comment: Option<&str>,
    imports: &HashMap<String, ImportBinding>,
    locals: &mut HashMap<String, DeclSummary>,
    types: &mut HashMap<String, TypeSummary>,
    is_exported: bool,
    exports: &mut HashMap<String, ExportTarget>,
) {
    match decl {
        Declaration::FunctionDeclaration(f) => {
            if let Some(id) = &f.id {
                let name = id.name.to_string();
                let summary = summarize_function(&name, f, comment, imports);
                locals.entry(name.clone()).or_insert_with(|| summary.clone());
                if is_exported {
                    exports
                        .entry(name)
                        .or_insert_with(|| ExportTarget::Inline(Box::new(summary)));
                }
            }
        }
        Declaration::ClassDeclaration(c) => {
            if let Some(id) = &c.id {
                let name = id.name.to_string();
                let summary = DeclSummary {
                    name: name.clone(),
                    comment: comment.map(str::to_string),
                    returns_numeric: false,
                    rendered_tags: Vec::new(),
                    wraps_children_with: Vec::new(),
                    renders_overlay_root: false,
                    self_triggers_overlay: false,
                    returned_root_tags: Vec::new(),
                    is_opaque_decl: true,
                    class_strings: Vec::new(),
                    host_stroke: None,
                };
                locals.entry(name.clone()).or_insert_with(|| summary.clone());
                if is_exported {
                    exports
                        .entry(name)
                        .or_insert_with(|| ExportTarget::Inline(Box::new(summary)));
                }
            }
        }
        Declaration::VariableDeclaration(v) => {
            for declarator in &v.declarations {
                if let BindingPatternKind::BindingIdentifier(id) = &declarator.id.kind {
                    let name = id.name.to_string();
                    let summary = match &declarator.init {
                        Some(init) => summarize_expr_decl(&name, init, comment, imports, locals),
                        None => DeclSummary {
                            name: name.clone(),
                            comment: comment.map(str::to_string),
                            returns_numeric: false,
                            rendered_tags: Vec::new(),
                            wraps_children_with: Vec::new(),
                            renders_overlay_root: false,
                            self_triggers_overlay: false,
                            returned_root_tags: Vec::new(),
                            is_opaque_decl: true,
                            class_strings: Vec::new(),
                            host_stroke: None,
                        },
                    };
                    locals.entry(name.clone()).or_insert_with(|| summary.clone());
                    if is_exported {
                        exports
                            .entry(name)
                            .or_insert_with(|| ExportTarget::Inline(Box::new(summary)));
                    }
                }
            }
        }
        Declaration::TSTypeAliasDeclaration(alias) => {
            let name = alias.id.name.to_string();
            types.insert(
                name,
                TypeSummary {
                    kind: summarize_ts_type(&alias.type_annotation),
                    extends: Vec::new(),
                },
            );
        }
        Declaration::TSInterfaceDeclaration(iface) => {
            let name = iface.id.name.to_string();
            let mut fields = HashMap::new();
            for sig in &iface.body.body {
                if let TSSignature::TSPropertySignature(prop) = sig {
                    if let Some(key) = property_key_name(&prop.key) {
                        if let Some(ann) = &prop.type_annotation {
                            fields.insert(key, summarize_ts_type(&ann.type_annotation));
                        }
                    }
                }
            }
            let mut extends = Vec::new();
            for h in &iface.extends {
                if let Expression::Identifier(id) = &h.expression {
                    extends.push(id.name.to_string());
                }
            }
            types.insert(
                name,
                TypeSummary {
                    kind: TypeRefSummary::Object(fields),
                    extends,
                },
            );
        }
        _ => {}
    }
}

pub fn summarize_ts_type(ty: &TSType<'_>) -> TypeRefSummary {
    match ty {
        TSType::TSNumberKeyword(_) | TSType::TSBigIntKeyword(_) => TypeRefSummary::Numeric,
        TSType::TSNullKeyword(_) | TSType::TSUndefinedKeyword(_) => TypeRefSummary::Nullish,
        TSType::TSLiteralType(lit) => match &lit.literal {
            oxc_ast::ast::TSLiteral::NumericLiteral(_)
            | oxc_ast::ast::TSLiteral::BigIntLiteral(_)
            | oxc_ast::ast::TSLiteral::UnaryExpression(_) => TypeRefSummary::Numeric,
            _ => TypeRefSummary::Other,
        },
        TSType::TSParenthesizedType(p) => summarize_ts_type(&p.type_annotation),
        TSType::TSArrayType(arr) => {
            TypeRefSummary::Array(Box::new(summarize_ts_type(&arr.element_type)))
        }
        TSType::TSTypeOperatorType(op) => summarize_ts_type(&op.type_annotation),
        TSType::TSTypeLiteral(lit) => {
            let mut fields = HashMap::new();
            for sig in &lit.members {
                if let TSSignature::TSPropertySignature(prop) = sig {
                    if let Some(key) = property_key_name(&prop.key) {
                        if let Some(ann) = &prop.type_annotation {
                            fields.insert(key, summarize_ts_type(&ann.type_annotation));
                        }
                    }
                }
            }
            TypeRefSummary::Object(fields)
        }
        TSType::TSUnionType(u) => {
            TypeRefSummary::Union(u.types.iter().map(summarize_ts_type).collect())
        }
        TSType::TSIntersectionType(i) => {
            TypeRefSummary::Intersection(i.types.iter().map(summarize_ts_type).collect())
        }
        TSType::TSTypeReference(r) => {
            if let TSTypeName::IdentifierReference(id) = &r.type_name {
                let name = id.name.as_str();
                if name == "Number" {
                    return TypeRefSummary::Numeric;
                }
                if matches!(name, "Array" | "ReadonlyArray") {
                    if let Some(arg) = r
                        .type_arguments
                        .as_ref()
                        .and_then(|ta| ta.params.first())
                    {
                        return TypeRefSummary::Array(Box::new(summarize_ts_type(arg)));
                    }
                }
                if matches!(name, "Readonly" | "Partial" | "Required" | "NonNullable") {
                    if let Some(arg) = r
                        .type_arguments
                        .as_ref()
                        .and_then(|ta| ta.params.first())
                    {
                        return summarize_ts_type(arg);
                    }
                }
                return TypeRefSummary::Named(name.to_string());
            }
            TypeRefSummary::Other
        }
        _ => TypeRefSummary::Other,
    }
}

fn property_key_name(key: &PropertyKey<'_>) -> Option<String> {
    match key {
        PropertyKey::StaticIdentifier(id) => Some(id.name.to_string()),
        PropertyKey::StringLiteral(s) => Some(s.value.to_string()),
        PropertyKey::NumericLiteral(n) => Some(n.value.to_string()),
        _ => None,
    }
}

fn ts_type_is_directly_numeric(ty: &TSType<'_>) -> bool {
    match summarize_ts_type(ty) {
        TypeRefSummary::Numeric => true,
        TypeRefSummary::Union(parts) => {
            let non_null: Vec<_> = parts
                .into_iter()
                .filter(|p| !matches!(p, TypeRefSummary::Nullish))
                .collect();
            !non_null.is_empty() && non_null.iter().all(|p| matches!(p, TypeRefSummary::Numeric))
        }
        _ => false,
    }
}

fn extract_body_children_local(stmts: &[Statement<'_>], props_param: Option<&str>) -> Option<String> {
    let pp = props_param?;
    for stmt in stmts {
        let Statement::VariableDeclaration(v) = stmt else {
            continue;
        };
        for decl in &v.declarations {
            let Some(init) = &decl.init else { continue };
            if !matches!(unwrap_parens(init), Expression::Identifier(id) if id.name.as_str() == pp) {
                continue;
            }
            let BindingPatternKind::ObjectPattern(obj) = &decl.id.kind else {
                continue;
            };
            for prop in &obj.properties {
                if property_key_name(&prop.key).as_deref() == Some("children") {
                    let inner = match &prop.value.kind {
                        BindingPatternKind::AssignmentPattern(ap) => &ap.left.kind,
                        other => other,
                    };
                    if let BindingPatternKind::BindingIdentifier(id) = inner {
                        return Some(id.name.to_string());
                    }
                }
            }
        }
    }
    None
}

fn summarize_function(
    name: &str,
    f: &Function<'_>,
    comment: Option<&str>,
    imports: &HashMap<String, ImportBinding>,
) -> DeclSummary {
    let returns_numeric = f
        .return_type
        .as_ref()
        .is_some_and(|rt| ts_type_is_directly_numeric(&rt.type_annotation));
    let mut rendered_tags = Vec::new();
    let mut wraps_children_with = Vec::new();
    let mut renders_overlay_root = comment.is_some_and(|c| comment_has_tag(c, OVERLAY_TAG));
    let mut returned_root_tags = Vec::new();
    let mut host_stroke = HostStrokeSummary::default();

    let (mut children_local, props_param) =
        extract_props_param_info(f.params.items.first().map(|p| &p.pattern));

    if let Some(body) = &f.body {
        if children_local.is_none() {
            children_local = extract_body_children_local(&body.statements, props_param.as_deref());
        }
        for stmt in &body.statements {
            inspect_stmt_for_component(
                stmt,
                &children_local,
                props_param.as_deref(),
                imports,
                &mut rendered_tags,
                &mut wraps_children_with,
                &mut renders_overlay_root,
                &mut returned_root_tags,
                &mut host_stroke,
                false,
            );
        }
        // Check local JSX variable return (`const content = <Dialog.Root>...</Dialog.Root>; return content;`)
        // or `createPortal(children, document.body)` on an overlay-named component (`ConfirmModal`).
        if !renders_overlay_root {
            renders_overlay_root = check_extra_overlay_root(name, &body.statements, imports, false);
        }
    }

    let has_stroke = host_stroke.root_tag_name.is_some()
        || host_stroke.children_stroke.is_some()
        || !host_stroke.prop_strokes.is_empty();
    let self_triggers_overlay = component_self_triggers(
        f.body.as_ref().map(|b| b.statements.as_slice()).unwrap_or(&[]),
        imports,
        false,
    );
    let mut class_strings = Vec::new();
    if rendered_tags.is_empty() {
        if let Some(body) = &f.body {
            collect_static_class_strings_from_stmts(&body.statements, &mut class_strings);
        }
    }

    DeclSummary {
        name: name.to_string(),
        comment: comment.map(str::to_string),
        returns_numeric,
        rendered_tags,
        wraps_children_with,
        renders_overlay_root,
        self_triggers_overlay,
        returned_root_tags,
        is_opaque_decl: false,
        class_strings,
        host_stroke: if has_stroke { Some(host_stroke) } else { None },
    }
}

fn collect_static_class_strings_from_stmts(stmts: &[Statement<'_>], out: &mut Vec<String>) {
    for stmt in stmts {
        match stmt {
            Statement::ReturnStatement(r) => {
                if let Some(arg) = &r.argument {
                    collect_static_class_strings_from_expr(arg, out, 0);
                }
            }
            Statement::ExpressionStatement(e) => {
                collect_static_class_strings_from_expr(&e.expression, out, 0);
            }
            Statement::BlockStatement(b) => {
                collect_static_class_strings_from_stmts(&b.body, out);
            }
            Statement::IfStatement(i) => {
                collect_static_class_strings_from_stmts(std::slice::from_ref(&i.consequent), out);
                if let Some(alt) = &i.alternate {
                    collect_static_class_strings_from_stmts(std::slice::from_ref(alt), out);
                }
            }
            _ => {}
        }
    }
}

fn collect_static_class_strings_from_expr(expr: &Expression<'_>, out: &mut Vec<String>, depth: u8) {
    if depth > 8 {
        return;
    }
    match unwrap_parens(expr) {
        Expression::StringLiteral(s) => {
            if !s.value.trim().is_empty() {
                out.push(s.value.to_string());
            }
        }
        Expression::TemplateLiteral(tpl) => {
            for q in &tpl.quasis {
                let s = q
                    .value
                    .cooked
                    .as_ref()
                    .map(|c| c.as_str())
                    .unwrap_or(q.value.raw.as_str());
                if !s.trim().is_empty() {
                    out.push(s.to_string());
                }
            }
            for e in &tpl.expressions {
                collect_static_class_strings_from_expr(e, out, depth + 1);
            }
        }
        Expression::ConditionalExpression(c) => {
            collect_static_class_strings_from_expr(&c.consequent, out, depth + 1);
            collect_static_class_strings_from_expr(&c.alternate, out, depth + 1);
        }
        Expression::LogicalExpression(l) => {
            if l.operator != oxc_ast::ast::LogicalOperator::And {
                collect_static_class_strings_from_expr(&l.left, out, depth + 1);
            }
            collect_static_class_strings_from_expr(&l.right, out, depth + 1);
        }
        Expression::ArrayExpression(arr) => {
            for el in &arr.elements {
                if let Some(e) = el.as_expression() {
                    collect_static_class_strings_from_expr(e, out, depth + 1);
                }
            }
        }
        Expression::ObjectExpression(obj) => {
            for prop in &obj.properties {
                if let ObjectPropertyKind::ObjectProperty(p) = prop {
                    if let PropertyKey::StringLiteral(s) = &p.key {
                        if !s.value.trim().is_empty() {
                            out.push(s.value.to_string());
                        }
                    }
                    collect_static_class_strings_from_expr(&p.value, out, depth + 1);
                }
            }
        }
        Expression::CallExpression(call) => {
            let cname = match unwrap_parens(&call.callee) {
                Expression::Identifier(id) => Some(id.name.as_str()),
                Expression::StaticMemberExpression(m) => Some(m.property.name.as_str()),
                _ => None,
            };
            if matches!(cname, Some("cn" | "clsx" | "cx" | "twMerge" | "cva" | "tv")) {
                for arg in &call.arguments {
                    if let Some(e) = arg.as_expression() {
                        collect_static_class_strings_from_expr(e, out, depth + 1);
                    }
                }
            }
        }
        _ => {}
    }
}

fn summarize_arrow(
    name: &str,
    arrow: &ArrowFunctionExpression<'_>,
    comment: Option<&str>,
    imports: &HashMap<String, ImportBinding>,
) -> DeclSummary {
    let returns_numeric = arrow
        .return_type
        .as_ref()
        .is_some_and(|rt| ts_type_is_directly_numeric(&rt.type_annotation));
    let mut rendered_tags = Vec::new();
    let mut wraps_children_with = Vec::new();
    let mut renders_overlay_root = comment.is_some_and(|c| comment_has_tag(c, OVERLAY_TAG));
    let mut returned_root_tags = Vec::new();
    let mut host_stroke = HostStrokeSummary::default();

    let (mut children_local, props_param) =
        extract_props_param_info(arrow.params.items.first().map(|p| &p.pattern));
    if children_local.is_none() {
        children_local = extract_body_children_local(&arrow.body.statements, props_param.as_deref());
    }

    for stmt in &arrow.body.statements {
        inspect_stmt_for_component(
            stmt,
            &children_local,
            props_param.as_deref(),
            imports,
            &mut rendered_tags,
            &mut wraps_children_with,
            &mut renders_overlay_root,
            &mut returned_root_tags,
            &mut host_stroke,
            arrow.expression,
        );
    }
    if !renders_overlay_root {
        renders_overlay_root =
            check_extra_overlay_root(name, &arrow.body.statements, imports, arrow.expression);
    }

    let has_stroke = host_stroke.root_tag_name.is_some()
        || host_stroke.children_stroke.is_some()
        || !host_stroke.prop_strokes.is_empty();
    let self_triggers_overlay =
        component_self_triggers(&arrow.body.statements, imports, arrow.expression);
    let mut class_strings = Vec::new();
    if rendered_tags.is_empty() {
        collect_static_class_strings_from_stmts(&arrow.body.statements, &mut class_strings);
    }

    DeclSummary {
        name: name.to_string(),
        comment: comment.map(str::to_string),
        returns_numeric,
        rendered_tags,
        wraps_children_with,
        renders_overlay_root,
        self_triggers_overlay,
        returned_root_tags,
        is_opaque_decl: false,
        class_strings,
        host_stroke: if has_stroke { Some(host_stroke) } else { None },
    }
}

fn is_content_tag_name(tag: &str) -> bool {
    let last = tag.rsplit('.').next().unwrap_or(tag);
    matches!(last, "Content" | "Popup" | "Panel" | "Viewport")
        || tag.ends_with("Content")
        || tag.ends_with("Popup")
        || tag.ends_with("Panel")
}

fn jsx_tree_has_outer_trigger(children: &[JSXChild<'_>], imports: &HashMap<String, ImportBinding>) -> bool {
    for child in children {
        match child {
            JSXChild::Element(el) => {
                let tag = jsx_name(&el.opening_element.name);
                if is_content_tag_name(&tag) {
                    continue;
                }
                if tag.ends_with(".Trigger")
                    || tag.ends_with("Trigger")
                    || tag == "MenuButton"
                    || tag.ends_with(".Button")
                    || tag == "Combobox.Input"
                    || tag == "ComboboxInput"
                {
                    return true;
                }
                if let Some(imp) = imports.get(tag.split('.').next().unwrap_or(&tag)) {
                    if is_overlay_package(&imp.source)
                        && (imp.imported.ends_with("Trigger") || imp.imported == "MenuButton")
                    {
                        return true;
                    }
                }
                if jsx_tree_has_outer_trigger(&el.children, imports) {
                    return true;
                }
            }
            JSXChild::Fragment(f) => {
                if jsx_tree_has_outer_trigger(&f.children, imports) {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

fn expr_returns_self_triggered_overlay(
    expr: &Expression<'_>,
    own_open_vars: &HashSet<String>,
    imports: &HashMap<String, ImportBinding>,
) -> Option<bool> {
    match unwrap_parens(expr) {
        Expression::JSXElement(el) => {
            let tag = jsx_name(&el.opening_element.name);
            let root = tag.split('.').next().unwrap_or(&tag);
            // Transparent wrapper (`React.Fragment`, `Transition`, `*Provider`)
            if matches!(tag.as_str(), "Fragment" | "React.Fragment") || tag.ends_with("Provider") {
                for c in &el.children {
                    if let JSXChild::Element(sub) = c {
                        if let Some(res) = expr_returns_self_triggered_overlay_el(sub, own_open_vars, imports) {
                            return Some(res);
                        }
                    }
                }
                return None;
            }
            if tag == "Transition" {
                // `<Transition show={open}><Dialog .../></Transition>`
                let own_show = el.opening_element.attributes.iter().any(|a| {
                    if let JSXAttributeItem::Attribute(attr) = a {
                        if matches!(&attr.name, JSXAttributeName::Identifier(id) if id.name.as_str() == "show") {
                            if let Some(JSXAttributeValue::ExpressionContainer(c)) = &attr.value {
                                return c.expression.as_expression().is_some_and(|e| expr_uses_only_own_open(e, own_open_vars));
                            }
                        }
                    }
                    false
                });
                return Some(own_show);
            }
            // `@radix-ui/themes` `<Tooltip content="...">{children}</Tooltip>` wraps its trigger as children!
            if let Some(imp) = imports.get(root) {
                if imp.source == "@radix-ui/themes" && imp.imported == "Tooltip" {
                    return Some(true);
                }
                if (imp.source == "react-aria-components" && imp.imported == "Select")
                    || (imp.source == "@headlessui/react" && imp.imported == "Listbox")
                {
                    return Some(true);
                }
            }
            expr_returns_self_triggered_overlay_el(el, own_open_vars, imports)
        }
        Expression::JSXFragment(frag) => {
            // Sibling button + controlled overlay: `<><Button onClick={() => setOpen(true)} /><Dialog.Root open={open} /></>`
            let mut has_overlay = false;
            let mut overlay_self_trig = false;
            for c in &frag.children {
                if let JSXChild::Element(sub) = c {
                    if let Some(res) = expr_returns_self_triggered_overlay_el(sub, own_open_vars, imports) {
                        has_overlay = true;
                        overlay_self_trig = res;
                    }
                }
            }
            if has_overlay {
                Some(overlay_self_trig)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn expr_uses_only_own_open(expr: &Expression<'_>, own_open_vars: &HashSet<String>) -> bool {
    match unwrap_parens(expr) {
        Expression::Identifier(id) => own_open_vars.contains(id.name.as_str()),
        Expression::StaticMemberExpression(m) => {
            if let Expression::Identifier(obj) = unwrap_parens(&m.object) {
                own_open_vars.contains(obj.name.as_str())
            } else {
                false
            }
        }
        _ => false,
    }
}

fn expr_returns_self_triggered_overlay_el(
    el: &JSXElement<'_>,
    own_open_vars: &HashSet<String>,
    imports: &HashMap<String, ImportBinding>,
) -> Option<bool> {
    let tag = jsx_name(&el.opening_element.name);
    if matches!(tag.as_str(), "Fragment" | "React.Fragment") || tag.ends_with("Provider") {
        for c in &el.children {
            if let JSXChild::Element(sub) = c {
                if let Some(res) = expr_returns_self_triggered_overlay_el(sub, own_open_vars, imports) {
                    return Some(res);
                }
            }
        }
        return None;
    }
    let root = tag.split('.').next().unwrap_or(&tag);
    let is_ov = is_library_overlay_name(&tag)
        || imports
            .get(root)
            .is_some_and(|imp| is_overlay_package(&imp.source));
    if !is_ov {
        return None;
    }
    if is_self_triggered_tooltip_element(el, None) {
        return Some(true);
    }
    if jsx_tree_has_outer_trigger(&el.children, imports) {
        return Some(true);
    }
    // Check if `open={...}` / `isOpen={...}` / `show={...}` is driven by own closed-initially state
    for attr in &el.opening_element.attributes {
        if let JSXAttributeItem::Attribute(a) = attr {
            if let JSXAttributeName::Identifier(id) = &a.name {
                if matches!(id.name.as_str(), "open" | "isOpen" | "show" | "visible" | "opened") {
                    if let Some(JSXAttributeValue::ExpressionContainer(c)) = &a.value {
                        if let Some(e) = c.expression.as_expression() {
                            if expr_uses_only_own_open(e, own_open_vars) {
                                return Some(true);
                            }
                        }
                    }
                }
            }
        }
    }
    Some(false)
}

fn is_truthy_setter_call(call: &CallExpression<'_>, setters: &HashSet<String>) -> bool {
    let matches_setter = match unwrap_parens(&call.callee) {
        Expression::Identifier(id) => setters.contains(id.name.as_str()),
        Expression::StaticMemberExpression(m) => {
            if let Expression::Identifier(obj) = unwrap_parens(&m.object) {
                setters.contains(obj.name.as_str())
                    && matches!(m.property.name.as_str(), "setOpen" | "onOpen" | "open")
            } else {
                false
            }
        }
        _ => false,
    };
    if !matches_setter {
        return false;
    }
    match call.arguments.first().and_then(|a| a.as_expression()) {
        None => true, // `onOpen()`
        Some(arg) => !matches!(unwrap_parens(arg), Expression::BooleanLiteral(b) if !b.value),
    }
}

fn expr_opens_on_mount(
    expr: &Expression<'_>,
    setters: &HashSet<String>,
    helpers: &HashMap<String, Vec<&Statement<'_>>>,
    visited: &mut HashSet<String>,
) -> bool {
    match unwrap_parens(expr) {
        Expression::CallExpression(call) => {
            if is_truthy_setter_call(call, setters) {
                return true;
            }
            // Ignore `addEventListener("keydown", ...)` — event listener opens later on user input!
            if let Expression::StaticMemberExpression(m) = unwrap_parens(&call.callee) {
                if m.property.name.as_str() == "addEventListener" {
                    return false;
                }
            }
            if let Expression::Identifier(id) = unwrap_parens(&call.callee) {
                let name = id.name.as_str();
                if matches!(name, "requestAnimationFrame" | "setTimeout" | "queueMicrotask") {
                    for arg in &call.arguments {
                        if let Some(e) = arg.as_expression() {
                            if expr_opens_on_mount(e, setters, helpers, visited) {
                                return true;
                            }
                        }
                    }
                    return false;
                }
                if let Some(body) = helpers.get(name) {
                    if visited.insert(name.to_string()) {
                        for s in body {
                            if stmt_opens_on_mount(s, setters, helpers, visited) {
                                return true;
                            }
                        }
                    }
                }
            }
            false
        }
        Expression::ArrowFunctionExpression(a) => a
            .body
            .statements
            .iter()
            .any(|s| stmt_opens_on_mount(s, setters, helpers, visited)),
        Expression::FunctionExpression(f) => f.body.as_ref().is_some_and(|b| {
            b.statements
                .iter()
                .any(|s| stmt_opens_on_mount(s, setters, helpers, visited))
        }),
        Expression::Identifier(id) => {
            let name = id.name.as_str();
            if let Some(body) = helpers.get(name) {
                if visited.insert(name.to_string()) {
                    return body
                        .iter()
                        .any(|s| stmt_opens_on_mount(s, setters, helpers, visited));
                }
            }
            false
        }
        Expression::LogicalExpression(l) => {
            expr_opens_on_mount(&l.left, setters, helpers, visited)
                || expr_opens_on_mount(&l.right, setters, helpers, visited)
        }
        Expression::ConditionalExpression(c) => {
            expr_opens_on_mount(&c.consequent, setters, helpers, visited)
                || expr_opens_on_mount(&c.alternate, setters, helpers, visited)
        }
        Expression::ObjectExpression(obj) => obj.properties.iter().any(|p| {
            if let ObjectPropertyKind::ObjectProperty(prop) = p {
                expr_opens_on_mount(&prop.value, setters, helpers, visited)
            } else {
                false
            }
        }),
        _ => false,
    }
}

fn stmt_opens_on_mount(
    stmt: &Statement<'_>,
    setters: &HashSet<String>,
    helpers: &HashMap<String, Vec<&Statement<'_>>>,
    visited: &mut HashSet<String>,
) -> bool {
    match stmt {
        Statement::ExpressionStatement(e) => {
            expr_opens_on_mount(&e.expression, setters, helpers, visited)
        }
        Statement::ReturnStatement(r) => r
            .argument
            .as_ref()
            .is_some_and(|a| expr_opens_on_mount(a, setters, helpers, visited)),
        Statement::BlockStatement(b) => b
            .body
            .iter()
            .any(|s| stmt_opens_on_mount(s, setters, helpers, visited)),
        Statement::IfStatement(i) => {
            stmt_opens_on_mount(&i.consequent, setters, helpers, visited)
                || i.alternate
                    .as_ref()
                    .is_some_and(|a| stmt_opens_on_mount(a, setters, helpers, visited))
        }
        _ => false,
    }
}

fn component_self_triggers(
    stmts: &[Statement<'_>],
    imports: &HashMap<String, ImportBinding>,
    allow_expr_stmt_root: bool,
) -> bool {
    // 1. Collect closed-initially local open state (`useState(false)` / `useDisclosure()`) and its setters
    let mut own_open_vars: HashSet<String> = HashSet::new();
    let mut own_setters: HashSet<String> = HashSet::new();
    let mut helpers: HashMap<String, Vec<&Statement<'_>>> = HashMap::new();

    for stmt in stmts {
        match stmt {
            Statement::FunctionDeclaration(f) => {
                if let (Some(id), Some(body)) = (&f.id, &f.body) {
                    helpers.insert(id.name.to_string(), body.statements.iter().collect());
                }
            }
            Statement::VariableDeclaration(v) => {
                for decl in &v.declarations {
                    let Some(init) = &decl.init else { continue };
                    let unwrapped = unwrap_parens(init);
                    if let BindingPatternKind::BindingIdentifier(id) = &decl.id.kind {
                        match unwrapped {
                            Expression::ArrowFunctionExpression(a) => {
                                helpers.insert(id.name.to_string(), a.body.statements.iter().collect());
                                continue;
                            }
                            Expression::FunctionExpression(f) => {
                                if let Some(b) = &f.body {
                                    helpers.insert(id.name.to_string(), b.statements.iter().collect());
                                }
                                continue;
                            }
                            Expression::CallExpression(c) => {
                                let cname = match unwrap_parens(&c.callee) {
                                    Expression::Identifier(cid) => Some(cid.name.as_str()),
                                    Expression::StaticMemberExpression(m) => Some(m.property.name.as_str()),
                                    _ => None,
                                };
                                if cname == Some("useCallback") {
                                    if let Some(arg) = c.arguments.first().and_then(|a| a.as_expression()) {
                                        if let Expression::ArrowFunctionExpression(a) = unwrap_parens(arg) {
                                            helpers.insert(id.name.to_string(), a.body.statements.iter().collect());
                                        } else if let Expression::FunctionExpression(f) = unwrap_parens(arg) {
                                            if let Some(b) = &f.body {
                                                helpers.insert(id.name.to_string(), b.statements.iter().collect());
                                            }
                                        }
                                    }
                                    continue;
                                }
                            }
                            _ => {}
                        }
                    }

                    let Expression::CallExpression(call) = unwrapped else {
                        continue;
                    };
                    let hook_name = match &call.callee {
                        Expression::Identifier(id) => Some(id.name.as_str()),
                        Expression::StaticMemberExpression(m) => Some(m.property.name.as_str()),
                        _ => None,
                    };
                    if hook_name == Some("useState") {
                        // Must start closed (`false` or omitted — NOT `true` or `!!user`!)
                        let starts_closed = match call.arguments.first().and_then(|a| a.as_expression()) {
                            None => true,
                            Some(arg) => matches!(unwrap_parens(arg), Expression::BooleanLiteral(b) if !b.value),
                        };
                        if !starts_closed {
                            continue;
                        }
                        if let BindingPatternKind::ArrayPattern(arr) = &decl.id.kind {
                            if let Some(Some(first)) = arr.elements.first() {
                                if let BindingPatternKind::BindingIdentifier(id) = &first.kind {
                                    own_open_vars.insert(id.name.to_string());
                                }
                            }
                            if let Some(Some(second)) = arr.elements.get(1) {
                                if let BindingPatternKind::BindingIdentifier(id) = &second.kind {
                                    own_setters.insert(id.name.to_string());
                                }
                            }
                        }
                    } else if hook_name == Some("useDisclosure") {
                        match &decl.id.kind {
                            BindingPatternKind::BindingIdentifier(id) => {
                                own_open_vars.insert(id.name.to_string());
                                own_setters.insert(id.name.to_string());
                            }
                            BindingPatternKind::ObjectPattern(obj) => {
                                for prop in &obj.properties {
                                    if let Some(k) = property_key_name(&prop.key) {
                                        if let BindingPatternKind::BindingIdentifier(local) = &prop.value.kind {
                                            if matches!(k.as_str(), "isOpen" | "open") {
                                                own_open_vars.insert(local.name.to_string());
                                            } else if matches!(k.as_str(), "onOpen" | "setOpen") {
                                                own_setters.insert(local.name.to_string());
                                            }
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }

    // 2. If `useEffect` or `useImperativeHandle` opens the own state on mount / via ref, invalidate `own_open_vars`!
    if !own_setters.is_empty() {
        let mut opened_on_mount = false;
        for stmt in stmts {
            let Statement::ExpressionStatement(es) = stmt else {
                continue;
            };
            let Expression::CallExpression(call) = unwrap_parens(&es.expression) else {
                continue;
            };
            let cname = match unwrap_parens(&call.callee) {
                Expression::Identifier(id) => Some(id.name.as_str()),
                Expression::StaticMemberExpression(m) => Some(m.property.name.as_str()),
                _ => None,
            };
            if matches!(cname, Some("useEffect" | "useLayoutEffect")) {
                if let Some(cb) = call.arguments.first().and_then(|a| a.as_expression()) {
                    let mut visited = HashSet::new();
                    if expr_opens_on_mount(cb, &own_setters, &helpers, &mut visited) {
                        opened_on_mount = true;
                        break;
                    }
                }
            } else if cname == Some("useImperativeHandle") {
                if let Some(cb) = call.arguments.get(1).and_then(|a| a.as_expression()) {
                    let mut visited = HashSet::new();
                    if expr_opens_on_mount(cb, &own_setters, &helpers, &mut visited) {
                        opened_on_mount = true;
                        break;
                    }
                }
            }
        }
        if opened_on_mount {
            own_open_vars.clear();
        }
    }

    // 3. Collect ALL return branches that return an overlay; ALL of them must be self-triggered!
    fn collect_return_branches<'s>(
        stmts: &'s [Statement<'s>],
        own_open_vars: &HashSet<String>,
        imports: &HashMap<String, ImportBinding>,
        allow_expr_stmt_root: bool,
        out: &mut Vec<bool>,
    ) {
        for stmt in stmts {
            match stmt {
                Statement::ReturnStatement(r) => {
                    if let Some(arg) = &r.argument {
                        if let Some(st) = expr_returns_self_triggered_overlay(arg, own_open_vars, imports) {
                            out.push(st);
                        }
                    }
                }
                Statement::ExpressionStatement(e) if allow_expr_stmt_root => {
                    if let Some(st) = expr_returns_self_triggered_overlay(&e.expression, own_open_vars, imports) {
                        out.push(st);
                    }
                }
                Statement::BlockStatement(b) => {
                    collect_return_branches(&b.body, own_open_vars, imports, false, out);
                }
                Statement::IfStatement(i) => {
                    collect_return_branches(
                        std::slice::from_ref(&i.consequent),
                        own_open_vars,
                        imports,
                        false,
                        out,
                    );
                    if let Some(alt) = &i.alternate {
                        collect_return_branches(
                            std::slice::from_ref(alt),
                            own_open_vars,
                            imports,
                            false,
                            out,
                        );
                    }
                }
                _ => {}
            }
        }
    }

    let mut branches = Vec::new();
    collect_return_branches(stmts, &own_open_vars, imports, allow_expr_stmt_root, &mut branches);
    !branches.is_empty() && branches.iter().all(|&b| b)
}

fn summarize_expr_decl(
    name: &str,
    expr: &Expression<'_>,
    comment: Option<&str>,
    imports: &HashMap<String, ImportBinding>,
    locals: &HashMap<String, DeclSummary>,
) -> DeclSummary {
    let mut current = unwrap_parens(expr);
    // Unwrap ONLY React `memo(...)` / `forwardRef(...)` (NOT `withModal(...)` or `lazy(...)`!)
    while let Expression::CallExpression(call) = current {
        let cname = match unwrap_parens(&call.callee) {
            Expression::Identifier(id) => Some(id.name.as_str()),
            Expression::StaticMemberExpression(m) => Some(m.property.name.as_str()),
            _ => None,
        };
        if matches!(cname, Some("memo" | "forwardRef")) {
            if let Some(arg) = call.arguments.first().and_then(|a| a.as_expression()) {
                current = unwrap_parens(arg);
                continue;
            }
        }
        break;
    }
    match current {
        Expression::FunctionExpression(f) => summarize_function(name, f.as_ref(), comment, imports),
        Expression::ArrowFunctionExpression(a) => summarize_arrow(name, a.as_ref(), comment, imports),
        Expression::Identifier(id) => {
            if let Some(existing) = locals.get(id.name.as_str()) {
                let mut cloned = existing.clone();
                cloned.name = name.to_string();
                if cloned.comment.is_none() && comment.is_some() {
                    cloned.comment = comment.map(str::to_string);
                }
                return cloned;
            }
            DeclSummary {
                name: name.to_string(),
                comment: comment.map(str::to_string),
                returns_numeric: false,
                rendered_tags: Vec::new(),
                wraps_children_with: Vec::new(),
                renders_overlay_root: comment.is_some_and(|c| comment_has_tag(c, OVERLAY_TAG)),
                self_triggers_overlay: false,
                returned_root_tags: Vec::new(),
                is_opaque_decl: true,
                class_strings: Vec::new(),
                host_stroke: None,
            }
        }
        Expression::StaticMemberExpression(m) => {
            // e.g. `export const Dialog = DialogPrimitive.Root`
            let mut renders_overlay_root = comment.is_some_and(|c| comment_has_tag(c, OVERLAY_TAG));
            let mut rendered_tags = Vec::new();
            if let Expression::Identifier(obj) = unwrap_parens(&m.object) {
                let prop = m.property.name.as_str();
                rendered_tags.push(format!("{}.{prop}", obj.name.as_str()));
                if let Some(imp) = imports.get(obj.name.as_str()) {
                    if is_overlay_package(&imp.source)
                        && matches!(prop, "Root" | "Content" | "Popup" | "Portal" | "Overlay" | "Panel")
                    {
                        renders_overlay_root = true;
                    }
                }
            }
            DeclSummary {
                name: name.to_string(),
                comment: comment.map(str::to_string),
                returns_numeric: false,
                rendered_tags,
                wraps_children_with: Vec::new(),
                renders_overlay_root,
                self_triggers_overlay: false,
                returned_root_tags: Vec::new(),
                is_opaque_decl: !renders_overlay_root,
                class_strings: Vec::new(),
                host_stroke: None,
            }
        }
        other => {
            let mut class_strings = Vec::new();
            collect_static_class_strings_from_expr(other, &mut class_strings, 0);
            DeclSummary {
                name: name.to_string(),
                comment: comment.map(str::to_string),
                returns_numeric: false,
                rendered_tags: Vec::new(),
                wraps_children_with: Vec::new(),
                renders_overlay_root: comment.is_some_and(|c| comment_has_tag(c, OVERLAY_TAG)),
                self_triggers_overlay: false,
                returned_root_tags: Vec::new(),
                is_opaque_decl: true,
                class_strings,
                host_stroke: None,
            }
        }
    }
}

fn check_extra_overlay_root(
    comp_name: &str,
    stmts: &[Statement<'_>],
    imports: &HashMap<String, ImportBinding>,
    allow_expr_stmt_root: bool,
) -> bool {
    let mut local_jsx: HashMap<&str, &Expression<'_>> = HashMap::new();
    for stmt in stmts {
        if let Statement::VariableDeclaration(v) = stmt {
            for d in &v.declarations {
                if let BindingPatternKind::BindingIdentifier(id) = &d.id.kind {
                    if let Some(init) = &d.init {
                        local_jsx.insert(id.name.as_str(), init);
                    }
                }
            }
        }
    }
    let name_looks_overlay = [
        "Dialog", "Modal", "Sheet", "Drawer", "Popover", "Lightbox",
    ]
    .iter()
    .any(|suf| comp_name.ends_with(suf));

    for stmt in stmts {
        let ret_expr = match stmt {
            Statement::ReturnStatement(r) => r.argument.as_ref(),
            Statement::ExpressionStatement(e) if allow_expr_stmt_root => Some(&e.expression),
            _ => None,
        };
        let Some(expr) = ret_expr else { continue };
        let mut cur = unwrap_parens(expr);
        if let Expression::Identifier(id) = cur {
            if let Some(init) = local_jsx.get(id.name.as_str()) {
                cur = unwrap_parens(init);
                let mut dummy_tags = Vec::new();
                let mut dummy_wraps = Vec::new();
                let mut dummy_anc = Vec::new();
                let mut dummy_root_tags = Vec::new();
                let mut dummy_stroke = HostStrokeSummary::default();
                let mut found = false;
                inspect_jsx_expr(
                    cur,
                    &None,
                    None,
                    imports,
                    &mut dummy_anc,
                    &mut dummy_tags,
                    &mut dummy_wraps,
                    &mut found,
                    &mut dummy_root_tags,
                    &mut dummy_stroke,
                    true,
                );
                if found {
                    return true;
                }
            }
        }
        // `createPortal(children, document.body)` in an overlay-named component like `ConfirmModal`
        if name_looks_overlay {
            if let Expression::CallExpression(call) = cur {
                let cname = match unwrap_parens(&call.callee) {
                    Expression::Identifier(id) => Some(id.name.as_str()),
                    Expression::StaticMemberExpression(m) => Some(m.property.name.as_str()),
                    _ => None,
                };
                if cname == Some("createPortal") {
                    return true;
                }
            }
        }
    }
    false
}

fn is_home_made_dialog_el(el: &JSXElement<'_>) -> bool {
    for attr in &el.opening_element.attributes {
        if let JSXAttributeItem::Attribute(a) = attr {
            if let JSXAttributeName::Identifier(id) = &a.name {
                let name = id.name.as_str();
                if name == "role" {
                    if let Some(JSXAttributeValue::StringLiteral(s)) = &a.value {
                        if matches!(s.value.as_str(), "dialog" | "alertdialog") {
                            return true;
                        }
                    }
                } else if name == "aria-modal" {
                    if let Some(JSXAttributeValue::StringLiteral(s)) = &a.value {
                        if s.value.as_str() == "true" {
                            return true;
                        }
                    } else if let Some(JSXAttributeValue::ExpressionContainer(c)) = &a.value {
                        if matches!(
                            c.expression.as_expression().map(unwrap_parens),
                            Some(Expression::BooleanLiteral(b)) if b.value
                        ) {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

fn is_non_overlay_lib_import(imp: &ImportBinding) -> bool {
    (imp.source == "react-aria-components" && matches!(imp.imported.as_str(), "Select" | "Menu"))
        || (imp.source == "@headlessui/react" && imp.imported == "Listbox")
        || (imp.source == "@ariakit/react" && imp.imported == "Select")
}

fn is_transparent_root_wrapper(tag: &str) -> bool {
    matches!(tag, "Fragment" | "React.Fragment" | "Transition") || tag.ends_with("Provider")
}

fn single_meaningful_child<'a>(children: &'a [JSXChild<'a>]) -> Option<&'a JSXChild<'a>> {
    let mut found: Option<&JSXChild<'a>> = None;
    for c in children {
        if let JSXChild::Text(t) = c {
            if t.value.trim().is_empty() {
                continue;
            }
        }
        if found.is_some() {
            return None;
        }
        found = Some(c);
    }
    found
}

fn extract_props_param_info(
    pattern: Option<&oxc_ast::ast::BindingPattern<'_>>,
) -> (Option<String>, Option<String>) {
    let Some(pat) = pattern else {
        return (None, None);
    };
    let kind = match &pat.kind {
        BindingPatternKind::AssignmentPattern(ap) => &ap.left.kind,
        other => other,
    };
    match kind {
        BindingPatternKind::BindingIdentifier(id) => (None, Some(id.name.to_string())),
        BindingPatternKind::ObjectPattern(obj) => {
            let mut children_local = None;
            let mut rest_local = None;
            for prop in &obj.properties {
                if let Some(k) = property_key_name(&prop.key) {
                    if k == "children" {
                        let inner = match &prop.value.kind {
                            BindingPatternKind::AssignmentPattern(ap) => &ap.left.kind,
                            other => other,
                        };
                        if let BindingPatternKind::BindingIdentifier(id) = inner {
                            children_local = Some(id.name.to_string());
                        }
                    }
                }
            }
            if children_local.is_none() {
                if let Some(rest) = &obj.rest {
                    if let BindingPatternKind::BindingIdentifier(id) = &rest.argument.kind {
                        rest_local = Some(id.name.to_string());
                    }
                }
            }
            (children_local, rest_local)
        }
        _ => (None, None),
    }
}

#[allow(clippy::too_many_arguments)]
fn inspect_stmt_for_component(
    stmt: &Statement<'_>,
    children_local: &Option<String>,
    props_param: Option<&str>,
    imports: &HashMap<String, ImportBinding>,
    rendered_tags: &mut Vec<String>,
    wraps_children_with: &mut Vec<String>,
    renders_overlay_root: &mut bool,
    returned_root_tags: &mut Vec<String>,
    host_stroke: &mut HostStrokeSummary,
    allow_expr_stmt_root: bool,
) {
    match stmt {
        Statement::ReturnStatement(ret) => {
            if let Some(arg) = &ret.argument {
                let mut ancestors = Vec::new();
                inspect_jsx_expr(
                    arg,
                    children_local,
                    props_param,
                    imports,
                    &mut ancestors,
                    rendered_tags,
                    wraps_children_with,
                    renders_overlay_root,
                    returned_root_tags,
                    host_stroke,
                    true,
                );
            }
        }
        Statement::ExpressionStatement(expr_stmt) => {
            let mut ancestors = Vec::new();
            inspect_jsx_expr(
                &expr_stmt.expression,
                children_local,
                props_param,
                imports,
                &mut ancestors,
                rendered_tags,
                wraps_children_with,
                renders_overlay_root,
                returned_root_tags,
                host_stroke,
                allow_expr_stmt_root,
            );
        }
        Statement::BlockStatement(block) => {
            for s in &block.body {
                inspect_stmt_for_component(
                    s,
                    children_local,
                    props_param,
                    imports,
                    rendered_tags,
                    wraps_children_with,
                    renders_overlay_root,
                    returned_root_tags,
                    host_stroke,
                    false,
                );
            }
        }
        Statement::IfStatement(if_stmt) => {
            inspect_stmt_for_component(
                &if_stmt.consequent,
                children_local,
                props_param,
                imports,
                rendered_tags,
                wraps_children_with,
                renders_overlay_root,
                returned_root_tags,
                host_stroke,
                false,
            );
            if let Some(alt) = &if_stmt.alternate {
                inspect_stmt_for_component(
                    alt,
                    children_local,
                    props_param,
                    imports,
                    rendered_tags,
                    wraps_children_with,
                    renders_overlay_root,
                    returned_root_tags,
                    host_stroke,
                    false,
                );
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn inspect_jsx_expr(
    expr: &Expression<'_>,
    children_local: &Option<String>,
    props_param: Option<&str>,
    imports: &HashMap<String, ImportBinding>,
    ancestors: &mut Vec<String>,
    rendered_tags: &mut Vec<String>,
    wraps_children_with: &mut Vec<String>,
    renders_overlay_root: &mut bool,
    returned_root_tags: &mut Vec<String>,
    host_stroke: &mut HostStrokeSummary,
    is_root: bool,
) {
    let expr = unwrap_parens(expr);
    match expr {
        Expression::JSXElement(el) => {
            inspect_jsx_element(
                el.as_ref(),
                children_local,
                props_param,
                imports,
                ancestors,
                rendered_tags,
                wraps_children_with,
                renders_overlay_root,
                returned_root_tags,
                host_stroke,
                is_root,
            );
        }
        Expression::JSXFragment(frag) => {
            let single_root = is_root && single_meaningful_child(&frag.children).is_some();
            for child in &frag.children {
                if single_root {
                    match child {
                        JSXChild::Element(el) => inspect_jsx_element(
                            el,
                            children_local,
                            props_param,
                            imports,
                            ancestors,
                            rendered_tags,
                            wraps_children_with,
                            renders_overlay_root,
                            returned_root_tags,
                            host_stroke,
                            true,
                        ),
                        JSXChild::Fragment(sub_f) => {
                            let sub_single = single_meaningful_child(&sub_f.children).is_some();
                            for sc in &sub_f.children {
                                if sub_single {
                                    if let JSXChild::Element(el) = sc {
                                        inspect_jsx_element(
                                            el,
                                            children_local,
                                            props_param,
                                            imports,
                                            ancestors,
                                            rendered_tags,
                                            wraps_children_with,
                                            renders_overlay_root,
                                            returned_root_tags,
                                            host_stroke,
                                            true,
                                        );
                                        continue;
                                    }
                                }
                                inspect_jsx_child(
                                    sc,
                                    children_local,
                                    props_param,
                                    imports,
                                    ancestors,
                                    rendered_tags,
                                    wraps_children_with,
                                    renders_overlay_root,
                                    returned_root_tags,
                                    host_stroke,
                                );
                            }
                        }
                        _ => inspect_jsx_child(
                            child,
                            children_local,
                            props_param,
                            imports,
                            ancestors,
                            rendered_tags,
                            wraps_children_with,
                            renders_overlay_root,
                            returned_root_tags,
                            host_stroke,
                        ),
                    }
                } else {
                    inspect_jsx_child(
                        child,
                        children_local,
                        props_param,
                        imports,
                        ancestors,
                        rendered_tags,
                        wraps_children_with,
                        renders_overlay_root,
                        returned_root_tags,
                        host_stroke,
                    );
                }
            }
        }
        Expression::ConditionalExpression(c) => {
            inspect_jsx_expr(
                &c.consequent,
                children_local,
                props_param,
                imports,
                ancestors,
                rendered_tags,
                wraps_children_with,
                renders_overlay_root,
                returned_root_tags,
                host_stroke,
                is_root,
            );
            inspect_jsx_expr(
                &c.alternate,
                children_local,
                props_param,
                imports,
                ancestors,
                rendered_tags,
                wraps_children_with,
                renders_overlay_root,
                returned_root_tags,
                host_stroke,
                is_root,
            );
        }
        Expression::LogicalExpression(l) => {
            inspect_jsx_expr(
                &l.left,
                children_local,
                props_param,
                imports,
                ancestors,
                rendered_tags,
                wraps_children_with,
                renders_overlay_root,
                returned_root_tags,
                host_stroke,
                is_root,
            );
            inspect_jsx_expr(
                &l.right,
                children_local,
                props_param,
                imports,
                ancestors,
                rendered_tags,
                wraps_children_with,
                renders_overlay_root,
                returned_root_tags,
                host_stroke,
                is_root,
            );
        }
        Expression::Identifier(id) => {
            if children_local.as_deref() == Some(id.name.as_str()) {
                for a in ancestors.iter() {
                    if !wraps_children_with.contains(a) {
                        wraps_children_with.push(a.clone());
                    }
                }
            }
        }
        Expression::StaticMemberExpression(m) => {
            if m.property.name.as_str() == "children" {
                if let Expression::Identifier(obj) = unwrap_parens(&m.object) {
                    if props_param == Some(obj.name.as_str()) {
                        for a in ancestors.iter() {
                            if !wraps_children_with.contains(a) {
                                wraps_children_with.push(a.clone());
                            }
                        }
                    }
                }
            }
        }
        Expression::CallExpression(call) => {
            if is_root {
                let cname = match unwrap_parens(&call.callee) {
                    Expression::Identifier(id) => Some(id.name.as_str()),
                    Expression::StaticMemberExpression(m) => Some(m.property.name.as_str()),
                    _ => None,
                };
                if cname == Some("createPortal") {
                    if let Some(first) = call.arguments.first().and_then(|a| a.as_expression()) {
                        inspect_jsx_expr(
                            first,
                            children_local,
                            props_param,
                            imports,
                            ancestors,
                            rendered_tags,
                            wraps_children_with,
                            renders_overlay_root,
                            returned_root_tags,
                            host_stroke,
                            true,
                        );
                    }
                    return;
                }
            }
            inspect_call_for_jsx(
                call.as_ref(),
                children_local,
                props_param,
                imports,
                ancestors,
                rendered_tags,
                wraps_children_with,
                host_stroke,
            );
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn inspect_call_for_jsx(
    call: &CallExpression<'_>,
    children_local: &Option<String>,
    props_param: Option<&str>,
    imports: &HashMap<String, ImportBinding>,
    ancestors: &mut Vec<String>,
    rendered_tags: &mut Vec<String>,
    wraps_children_with: &mut Vec<String>,
    host_stroke: &mut HostStrokeSummary,
) {
    // Nested callbacks (`items.map(() => <Tooltip />)`, render props, etc.) never determine
    // whether the enclosing component itself renders an overlay root.
    let mut ignored_overlay_root = false;
    let mut ignored_root_tags = Vec::new();
    for arg in &call.arguments {
        if let Some(expr) = arg.as_expression() {
            match unwrap_parens(expr) {
                Expression::ArrowFunctionExpression(a) => {
                    for s in &a.body.statements {
                        inspect_stmt_for_component(
                            s,
                            children_local,
                            props_param,
                            imports,
                            rendered_tags,
                            wraps_children_with,
                            &mut ignored_overlay_root,
                            &mut ignored_root_tags,
                            host_stroke,
                            false,
                        );
                    }
                }
                Expression::FunctionExpression(f) => {
                    if let Some(body) = &f.body {
                        for s in &body.statements {
                            inspect_stmt_for_component(
                                s,
                                children_local,
                                props_param,
                                imports,
                                rendered_tags,
                                wraps_children_with,
                                &mut ignored_overlay_root,
                                &mut ignored_root_tags,
                                host_stroke,
                                false,
                            );
                        }
                    }
                }
                other => inspect_jsx_expr(
                    other,
                    children_local,
                    props_param,
                    imports,
                    ancestors,
                    rendered_tags,
                    wraps_children_with,
                    &mut ignored_overlay_root,
                    &mut ignored_root_tags,
                    host_stroke,
                    false,
                ),
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn inspect_jsx_element(
    el: &JSXElement<'_>,
    children_local: &Option<String>,
    props_param: Option<&str>,
    imports: &HashMap<String, ImportBinding>,
    ancestors: &mut Vec<String>,
    rendered_tags: &mut Vec<String>,
    wraps_children_with: &mut Vec<String>,
    renders_overlay_root: &mut bool,
    returned_root_tags: &mut Vec<String>,
    host_stroke: &mut HostStrokeSummary,
    is_root: bool,
) {
    let tag_name = jsx_name(&el.opening_element.name);
    if !rendered_tags.contains(&tag_name) {
        rendered_tags.push(tag_name.clone());
    }
    if is_root
        && host_stroke.root_tag_name.is_none()
        && tag_name.starts_with(|c: char| c.is_ascii_lowercase())
    {
        host_stroke.root_tag_name = Some(tag_name.clone());
    }
    let pass_root_to_children = is_root && is_transparent_root_wrapper(&tag_name);
    if is_root && !pass_root_to_children {
        if tag_name.starts_with(|c: char| c.is_ascii_uppercase())
            && !returned_root_tags.contains(&tag_name)
        {
            returned_root_tags.push(tag_name.clone());
        }
        if is_home_made_dialog_el(el) {
            *renders_overlay_root = true;
        } else {
            let root_ident = tag_name.split('.').next().unwrap_or(&tag_name);
            if let Some(imp) = imports.get(root_ident) {
                if is_overlay_package(&imp.source) {
                    if !is_non_overlay_lib_import(imp) {
                        let canonical = if tag_name.contains('.') {
                            let rest = &tag_name[root_ident.len()..];
                            format!("{}{rest}", imp.imported)
                        } else {
                            imp.imported.clone()
                        };
                        if is_library_overlay_name(&canonical)
                            || is_library_overlay_name(&tag_name)
                            || matches!(
                                canonical.as_str(),
                                "Root" | "Content" | "Popup" | "Portal" | "Overlay" | "Panel"
                            )
                        {
                            *renders_overlay_root = true;
                        }
                    }
                } else if is_library_overlay_name(&tag_name) {
                    *renders_overlay_root = true;
                }
            } else if is_library_overlay_name(&tag_name) {
                *renders_overlay_root = true;
            }
        }
    }
    // Check for host `[&_svg]:stroke-*` classes on this element (only if it wraps children or spreads props)
    let element_can_wrap = !el.children.is_empty()
        || el
            .opening_element
            .attributes
            .iter()
            .any(|a| matches!(a, JSXAttributeItem::SpreadAttribute(_)));
    if element_can_wrap {
        for attr in &el.opening_element.attributes {
            if let JSXAttributeItem::Attribute(a) = attr {
                if let JSXAttributeName::Identifier(id) = &a.name {
                    if matches!(id.name.as_str(), "className" | "class") {
                        if let Some(stroke) = extract_host_stroke_from_attr(&a.value) {
                            host_stroke.children_stroke = Some(stroke);
                        }
                    }
                }
            }
        }
    }
    ancestors.push(tag_name);

    // Spread `{...props}` forwards children implicitly when element has no children
    // and no explicit `children` attribute overrides the spread.
    let mut spread_forwards_children = false;
    if let Some(pp) = props_param {
        for attr in &el.opening_element.attributes {
            match attr {
                JSXAttributeItem::SpreadAttribute(s) => {
                    if matches!(unwrap_parens(&s.argument), Expression::Identifier(id) if id.name.as_str() == pp)
                    {
                        spread_forwards_children = true;
                    }
                }
                JSXAttributeItem::Attribute(a) => {
                    if matches!(&a.name, JSXAttributeName::Identifier(id) if id.name.as_str() == "children")
                    {
                        spread_forwards_children = false;
                    }
                }
            }
        }
    }
    let has_meaningful_children = el.children.iter().any(|c| match c {
        JSXChild::Text(t) => !t.value.trim().is_empty(),
        _ => true,
    });
    if spread_forwards_children && !has_meaningful_children {
        for a in ancestors.iter() {
            if !wraps_children_with.contains(a) {
                wraps_children_with.push(a.clone());
            }
        }
    }

    // Check JSX attributes that may contain JSX elements (e.g. `render={<... />}`)
    for attr in &el.opening_element.attributes {
        if let JSXAttributeItem::Attribute(a) = attr {
            if let Some(JSXAttributeValue::ExpressionContainer(c)) = &a.value {
                if let Some(expr) = c.expression.as_expression() {
                    inspect_jsx_expr(
                        expr,
                        children_local,
                        props_param,
                        imports,
                        ancestors,
                        rendered_tags,
                        wraps_children_with,
                        renders_overlay_root,
                        returned_root_tags,
                        host_stroke,
                        false,
                    );
                }
            }
        }
    }

    let child_is_root =
        pass_root_to_children && single_meaningful_child(&el.children).is_some();
    for child in &el.children {
        if child_is_root {
            if let JSXChild::Element(sub) = child {
                inspect_jsx_element(
                    sub,
                    children_local,
                    props_param,
                    imports,
                    ancestors,
                    rendered_tags,
                    wraps_children_with,
                    renders_overlay_root,
                    returned_root_tags,
                    host_stroke,
                    true,
                );
                continue;
            }
        }
        inspect_jsx_child(
            child,
            children_local,
            props_param,
            imports,
            ancestors,
            rendered_tags,
            wraps_children_with,
            renders_overlay_root,
            returned_root_tags,
            host_stroke,
        );
    }

    ancestors.pop();
}

#[allow(clippy::too_many_arguments)]
fn inspect_jsx_child(
    child: &JSXChild<'_>,
    children_local: &Option<String>,
    props_param: Option<&str>,
    imports: &HashMap<String, ImportBinding>,
    ancestors: &mut Vec<String>,
    rendered_tags: &mut Vec<String>,
    wraps_children_with: &mut Vec<String>,
    renders_overlay_root: &mut bool,
    returned_root_tags: &mut Vec<String>,
    host_stroke: &mut HostStrokeSummary,
) {
    match child {
        JSXChild::Element(el) => inspect_jsx_element(
            el,
            children_local,
            props_param,
            imports,
            ancestors,
            rendered_tags,
            wraps_children_with,
            renders_overlay_root,
            returned_root_tags,
            host_stroke,
            false,
        ),
        JSXChild::Fragment(frag) => {
            for c in &frag.children {
                inspect_jsx_child(
                    c,
                    children_local,
                    props_param,
                    imports,
                    ancestors,
                    rendered_tags,
                    wraps_children_with,
                    renders_overlay_root,
                    returned_root_tags,
                    host_stroke,
                );
            }
        }
        JSXChild::ExpressionContainer(c) => {
            if let Some(expr) = c.expression.as_expression() {
                inspect_jsx_expr(
                    expr,
                    children_local,
                    props_param,
                    imports,
                    ancestors,
                    rendered_tags,
                    wraps_children_with,
                    renders_overlay_root,
                    returned_root_tags,
                    host_stroke,
                    false,
                );
            }
        }
        _ => {}
    }
}

/// Check whether an arbitrary Tailwind variant like `[&_svg]`, `[&>svg]`, `[&_svg:not(...)]`
/// targets `svg` elements (and NOT class names like `[&_.svg-icon]`).
fn variant_targets_tag(variant: &str, tag: &str) -> bool {
    if !variant.starts_with("[&") || !variant.ends_with(']') {
        return false;
    }
    let bytes = variant.as_bytes();
    let tag_bytes = tag.as_bytes();
    let mut start = 0usize;
    while let Some(pos) = variant[start..].find(tag) {
        let idx = start + pos;
        let end = idx + tag_bytes.len();
        let prev_ok = idx == 0
            || !matches!(
                bytes[idx - 1],
                b'.' | b'#' | b'-' | b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9'
            );
        let next_ok = end == bytes.len()
            || !matches!(
                bytes[end],
                b'-' | b'_' | b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9'
            );
        if prev_ok && next_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

/// Extract `[&_svg]:stroke-*` / `[&_svg]:[stroke-width:...]` from a Tailwind class string.
pub fn extract_host_stroke_from_class_str(text: &str) -> Option<StrokeValue> {
    let mut found: Option<StrokeValue> = None;
    for tok in split_classes(text) {
        if tok.variants.is_empty() {
            continue;
        }
        let is_svg_host = tok.variants.iter().all(|v| {
            matches!(*v, "*" | "**" | "[&_*]" | "[&>*]") || variant_targets_tag(v, "svg")
        });
        if !is_svg_host {
            continue;
        }
        if let Some(sv) = parse_stroke_utility(tok.utility) {
            found = Some(sv);
        }
    }
    found
}

/// Parse a standalone Tailwind stroke utility (`stroke-2`, `stroke-[1.5]`, `stroke-[.5]`, `[stroke-width:1.5]`).
pub fn parse_stroke_utility(utility: &str) -> Option<StrokeValue> {
    if let Some(inner) = utility
        .strip_prefix("[stroke-width:")
        .and_then(|s| s.strip_suffix(']'))
    {
        let inner = inner.trim();
        if inner.contains("var(") || inner.contains("calc(") {
            return Some(StrokeValue::Dynamic);
        }
        return normalize_stroke_num(inner).map(StrokeValue::Static);
    }
    if let Some(rest) = utility.strip_prefix("stroke-") {
        if let Some(norm) = normalize_stroke_num(rest) {
            return Some(StrokeValue::Static(norm));
        }
        if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let inner = inner
                .strip_prefix("length:")
                .or_else(|| inner.strip_prefix("number:"))
                .unwrap_or(inner)
                .trim();
            if inner.contains("var(") || inner.contains("calc(") {
                return Some(StrokeValue::Dynamic);
            }
            if let Some(norm) = normalize_stroke_num(inner) {
                return Some(StrokeValue::Static(norm));
            }
        }
    }
    None
}

fn extract_host_stroke_from_attr(value: &Option<JSXAttributeValue<'_>>) -> Option<StrokeValue> {
    let text = match value {
        Some(JSXAttributeValue::StringLiteral(s)) => s.value.as_str().to_string(),
        Some(JSXAttributeValue::ExpressionContainer(c)) => {
            let expr = c.expression.as_expression()?;
            expr_static_string(expr)?
        }
        _ => return None,
    };
    extract_host_stroke_from_class_str(&text)
}

#[derive(Debug, Default)]
struct CvaStrokeInfo {
    base: Option<StrokeValue>,
    variants: Vec<(String, String, StrokeValue)>,
    defaults: HashMap<String, String>,
}

fn parse_cva_stroke_info(call: &CallExpression<'_>) -> Option<CvaStrokeInfo> {
    let callee = match unwrap_parens(&call.callee) {
        Expression::Identifier(id) => Some(id.name.as_str()),
        Expression::StaticMemberExpression(m) => Some(m.property.name.as_str()),
        _ => None,
    };
    if !matches!(callee, Some("cva" | "tv")) {
        return None;
    }
    let mut info = CvaStrokeInfo::default();
    let config_obj = if callee == Some("cva") {
        if let Some(base_str) = call
            .arguments
            .first()
            .and_then(|a| a.as_expression())
            .and_then(expr_static_string)
        {
            info.base = extract_host_stroke_from_class_str(&base_str);
        }
        call.arguments
            .get(1)
            .and_then(|a| a.as_expression())
            .and_then(|e| match unwrap_parens(e) {
                Expression::ObjectExpression(o) => Some(o.as_ref()),
                _ => None,
            })
    } else {
        call.arguments
            .first()
            .and_then(|a| a.as_expression())
            .and_then(|e| match unwrap_parens(e) {
                Expression::ObjectExpression(o) => Some(o.as_ref()),
                _ => None,
            })
    };

    if let Some(obj) = config_obj {
        for prop in &obj.properties {
            let ObjectPropertyKind::ObjectProperty(p) = prop else {
                continue;
            };
            let Some(k) = property_key_name(&p.key) else {
                continue;
            };
            if k == "base" {
                if let Some(s) = expr_static_string(&p.value) {
                    if let Some(sv) = extract_host_stroke_from_class_str(&s) {
                        info.base = Some(sv);
                    }
                }
            } else if k == "variants" {
                if let Expression::ObjectExpression(vobj) = unwrap_parens(&p.value) {
                    for vp in &vobj.properties {
                        let ObjectPropertyKind::ObjectProperty(vprop) = vp else {
                            continue;
                        };
                        let Some(prop_name) = property_key_name(&vprop.key) else {
                            continue;
                        };
                        if let Expression::ObjectExpression(gobj) = unwrap_parens(&vprop.value) {
                            for gp in &gobj.properties {
                                let ObjectPropertyKind::ObjectProperty(gprop) = gp else {
                                    continue;
                                };
                                let Some(val_name) = property_key_name(&gprop.key) else {
                                    continue;
                                };
                                if let Some(s) = expr_static_string(&gprop.value) {
                                    if let Some(sv) = extract_host_stroke_from_class_str(&s) {
                                        info.variants.push((prop_name.clone(), val_name, sv));
                                    }
                                }
                            }
                        }
                    }
                }
            } else if k == "defaultVariants" {
                if let Expression::ObjectExpression(dobj) = unwrap_parens(&p.value) {
                    for dp in &dobj.properties {
                        let ObjectPropertyKind::ObjectProperty(dprop) = dp else {
                            continue;
                        };
                        let Some(prop_name) = property_key_name(&dprop.key) else {
                            continue;
                        };
                        if let Some(val) = static_primitive_str(&dprop.value) {
                            info.defaults.insert(prop_name, val);
                        }
                    }
                }
            }
        }
    }
    if info.base.is_some() || !info.variants.is_empty() {
        Some(info)
    } else {
        None
    }
}

fn static_primitive_str(expr: &Expression<'_>) -> Option<String> {
    match unwrap_parens(expr) {
        Expression::StringLiteral(s) => Some(s.value.to_string()),
        Expression::NumericLiteral(n) => {
            if n.value.fract() == 0.0 {
                Some(format!("{}", n.value as i64))
            } else {
                Some(format!("{}", n.value))
            }
        }
        Expression::BooleanLiteral(b) => Some(if b.value { "true" } else { "false" }.to_string()),
        Expression::TemplateLiteral(_) => expr_static_string(expr),
        _ => None,
    }
}

struct ModuleStrokeEnv {
    cvas: HashMap<String, CvaStrokeInfo>,
    str_consts: HashMap<String, String>,
    obj_maps: HashMap<String, HashMap<String, String>>,
}

fn collect_module_stroke_env(program: &Program<'_>) -> ModuleStrokeEnv {
    let mut env = ModuleStrokeEnv {
        cvas: HashMap::new(),
        str_consts: HashMap::new(),
        obj_maps: HashMap::new(),
    };
    for stmt in &program.body {
        let var_decl = match stmt {
            Statement::VariableDeclaration(v) => Some(v.as_ref()),
            Statement::ExportNamedDeclaration(e) => match &e.declaration {
                Some(Declaration::VariableDeclaration(v)) => Some(v.as_ref()),
                _ => None,
            },
            _ => None,
        };
        let Some(v) = var_decl else { continue };
        for d in &v.declarations {
            let BindingPatternKind::BindingIdentifier(id) = &d.id.kind else {
                continue;
            };
            let Some(init) = &d.init else { continue };
            let name = id.name.to_string();
            match unwrap_parens(init) {
                Expression::CallExpression(call) => {
                    if let Some(info) = parse_cva_stroke_info(call) {
                        env.cvas.insert(name, info);
                    }
                }
                Expression::ObjectExpression(obj) => {
                    let mut map = HashMap::new();
                    for prop in &obj.properties {
                        if let ObjectPropertyKind::ObjectProperty(p) = prop {
                            if let (Some(k), Some(val)) =
                                (property_key_name(&p.key), expr_static_string(&p.value))
                            {
                                map.insert(k, val);
                            }
                        }
                    }
                    if !map.is_empty() {
                        env.obj_maps.insert(name, map);
                    }
                }
                other => {
                    if let Some(s) = expr_static_string(other) {
                        env.str_consts.insert(name, s);
                    }
                }
            }
        }
    }
    env
}

fn extract_param_stroke_info(
    params: &oxc_ast::ast::FormalParameters<'_>,
) -> (HashMap<String, String>, HashMap<String, String>) {
    let mut defaults = HashMap::new();
    let mut icon_locals = HashMap::new();
    let Some(first) = params.items.first() else {
        return (defaults, icon_locals);
    };
    let kind = match &first.pattern.kind {
        BindingPatternKind::AssignmentPattern(ap) => &ap.left.kind,
        other => other,
    };
    if let BindingPatternKind::ObjectPattern(obj) = kind {
        for prop in &obj.properties {
            let Some(prop_key) = property_key_name(&prop.key) else {
                continue;
            };
            let (local_name, def_val) = match &prop.value.kind {
                BindingPatternKind::BindingIdentifier(id) => (Some(id.name.to_string()), None),
                BindingPatternKind::AssignmentPattern(ap) => {
                    let name = match &ap.left.kind {
                        BindingPatternKind::BindingIdentifier(id) => Some(id.name.to_string()),
                        _ => None,
                    };
                    (name, static_primitive_str(&ap.right))
                }
                _ => (None, None),
            };
            if let Some(val) = def_val {
                defaults.insert(prop_key.clone(), val);
            }
            if let Some(local) = local_name {
                if local.starts_with(|c: char| c.is_ascii_uppercase()) {
                    icon_locals.insert(local, prop_key);
                }
            }
        }
    }
    (defaults, icon_locals)
}

fn eval_host_class_expr(
    expr: &Expression<'_>,
    env: &ModuleStrokeEnv,
    local_strs: &HashMap<String, String>,
    summary: &mut HostStrokeSummary,
) {
    match unwrap_parens(expr) {
        Expression::StringLiteral(s) => {
            if let Some(sv) = extract_host_stroke_from_class_str(s.value.as_str()) {
                summary.children_stroke = Some(sv);
            }
        }
        Expression::TemplateLiteral(_) => {
            if let Some(s) = expr_static_string(expr) {
                if let Some(sv) = extract_host_stroke_from_class_str(&s) {
                    summary.children_stroke = Some(sv);
                }
            }
        }
        Expression::Identifier(id) => {
            let name = id.name.as_str();
            if let Some(s) = local_strs.get(name).or_else(|| env.str_consts.get(name)) {
                if let Some(sv) = extract_host_stroke_from_class_str(s) {
                    summary.children_stroke = Some(sv);
                }
            }
        }
        Expression::StaticMemberExpression(m) => {
            if let Expression::Identifier(obj_id) = unwrap_parens(&m.object) {
                if let Some(map) = env.obj_maps.get(obj_id.name.as_str()) {
                    if let Some(s) = map.get(m.property.name.as_str()) {
                        if let Some(sv) = extract_host_stroke_from_class_str(s) {
                            summary.children_stroke = Some(sv);
                        }
                    }
                }
            }
        }
        Expression::ComputedMemberExpression(m) => {
            // `sizeClasses[size]`
            if let (Expression::Identifier(obj_id), Expression::Identifier(prop_id)) =
                (unwrap_parens(&m.object), unwrap_parens(&m.expression))
            {
                if let Some(map) = env.obj_maps.get(obj_id.name.as_str()) {
                    let prop_name = prop_id.name.to_string();
                    for (k, v) in map {
                        if let Some(sv) = extract_host_stroke_from_class_str(v) {
                            summary.variant_strokes.push((prop_name.clone(), k.clone(), sv));
                            summary.has_variant_strokes = true;
                        }
                    }
                }
            }
        }
        Expression::LogicalExpression(l) => {
            // For `sizeClasses[size] || "[&_svg]:stroke-2"`, evaluate fallback first so specific variant wins!
            if l.operator == oxc_ast::ast::LogicalOperator::Or
                || l.operator == oxc_ast::ast::LogicalOperator::Coalesce
            {
                eval_host_class_expr(&l.right, env, local_strs, summary);
                eval_host_class_expr(&l.left, env, local_strs, summary);
            } else {
                eval_host_class_expr(&l.left, env, local_strs, summary);
                eval_host_class_expr(&l.right, env, local_strs, summary);
            }
        }
        Expression::CallExpression(call) => {
            if let Expression::Identifier(id) = unwrap_parens(&call.callee) {
                if let Some(cva) = env.cvas.get(id.name.as_str()) {
                    if let Some(base) = &cva.base {
                        summary.children_stroke = Some(base.clone());
                    }
                    if !cva.variants.is_empty() {
                        summary.variant_strokes.extend(cva.variants.iter().cloned());
                        summary.has_variant_strokes = true;
                    }
                    for (k, v) in &cva.defaults {
                        summary.default_variants.entry(k.clone()).or_insert_with(|| v.clone());
                    }
                    return;
                }
            }
            for arg in &call.arguments {
                if let Some(e) = arg.as_expression() {
                    eval_host_class_expr(e, env, local_strs, summary);
                }
            }
        }
        Expression::ArrayExpression(arr) => {
            for el in &arr.elements {
                if let Some(e) = el.as_expression() {
                    eval_host_class_expr(e, env, local_strs, summary);
                }
            }
        }
        _ => {}
    }
}

fn enrich_jsx_expr_stroke<'a>(
    expr: &Expression<'a>,
    env: &ModuleStrokeEnv,
    local_strs: &HashMap<String, String>,
    local_jsx: &HashMap<String, &'a Expression<'a>>,
    icon_locals: &HashMap<String, String>,
    summary: &mut HostStrokeSummary,
) {
    match unwrap_parens(expr) {
        Expression::Identifier(id) => {
            if let Some(target) = local_jsx.get(id.name.as_str()) {
                enrich_jsx_expr_stroke(target, env, local_strs, local_jsx, icon_locals, summary);
            }
        }
        Expression::JSXElement(el) => {
            let tag = jsx_name(&el.opening_element.name);
            // Check forwarded icon element `<IconStart strokeWidth={...} />`
            if let Some(prop_name) = icon_locals.get(&tag) {
                for attr in &el.opening_element.attributes {
                    if let JSXAttributeItem::Attribute(a) = attr {
                        if let JSXAttributeName::Identifier(aid) = &a.name {
                            if matches!(aid.name.as_str(), "strokeWidth" | "stroke-width") {
                                match &a.value {
                                    Some(JSXAttributeValue::StringLiteral(s)) => {
                                        if let Some(norm) = normalize_stroke_num(s.value.as_str()) {
                                            summary
                                                .prop_strokes
                                                .insert(prop_name.clone(), StrokeValue::Static(norm));
                                        }
                                    }
                                    Some(JSXAttributeValue::ExpressionContainer(c)) => {
                                        if let Some(e) = c.expression.as_expression() {
                                            if let Expression::ConditionalExpression(cond) =
                                                unwrap_parens(e)
                                            {
                                                if let Expression::BinaryExpression(b) =
                                                    unwrap_parens(&cond.test)
                                                {
                                                    if let (
                                                        Expression::Identifier(pid),
                                                        Some(cmp_val),
                                                    ) = (
                                                        unwrap_parens(&b.left),
                                                        static_primitive_str(&b.right),
                                                    ) {
                                                        if let Some(cons) =
                                                            static_primitive_str(&cond.consequent)
                                                                .and_then(|s| normalize_stroke_num(&s))
                                                        {
                                                            summary.variant_strokes.push((
                                                                pid.name.to_string(),
                                                                cmp_val,
                                                                StrokeValue::Static(cons),
                                                            ));
                                                            summary.has_variant_strokes = true;
                                                        }
                                                        if let Some(alt) =
                                                            static_primitive_str(&cond.alternate)
                                                                .and_then(|s| normalize_stroke_num(&s))
                                                        {
                                                            summary.prop_strokes.insert(
                                                                prop_name.clone(),
                                                                StrokeValue::Static(alt),
                                                            );
                                                        }
                                                    }
                                                }
                                            } else if let Some(norm) = static_primitive_str(e)
                                                .and_then(|s| normalize_stroke_num(&s))
                                            {
                                                summary.prop_strokes.insert(
                                                    prop_name.clone(),
                                                    StrokeValue::Static(norm),
                                                );
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }
            for attr in &el.opening_element.attributes {
                if let JSXAttributeItem::Attribute(a) = attr {
                    if let JSXAttributeName::Identifier(aid) = &a.name {
                        if matches!(aid.name.as_str(), "className" | "class") {
                            if let Some(JSXAttributeValue::ExpressionContainer(c)) = &a.value {
                                if let Some(e) = c.expression.as_expression() {
                                    eval_host_class_expr(e, env, local_strs, summary);
                                }
                            } else if let Some(JSXAttributeValue::StringLiteral(s)) = &a.value {
                                if let Some(sv) =
                                    extract_host_stroke_from_class_str(s.value.as_str())
                                {
                                    summary.children_stroke = Some(sv);
                                }
                            }
                        } else if let Some(JSXAttributeValue::ExpressionContainer(c)) = &a.value {
                            if let Some(e) = c.expression.as_expression() {
                                enrich_jsx_expr_stroke(
                                    e,
                                    env,
                                    local_strs,
                                    local_jsx,
                                    icon_locals,
                                    summary,
                                );
                            }
                        }
                    }
                }
            }
            for child in &el.children {
                match child {
                    JSXChild::Element(sub) => {
                        let sub_expr_tag = jsx_name(&sub.opening_element.name);
                        let _ = sub_expr_tag;
                        enrich_jsx_element_child(
                            sub,
                            env,
                            local_strs,
                            local_jsx,
                            icon_locals,
                            summary,
                        );
                    }
                    JSXChild::Fragment(f) => {
                        for fc in &f.children {
                            if let JSXChild::Element(sub) = fc {
                                enrich_jsx_element_child(
                                    sub,
                                    env,
                                    local_strs,
                                    local_jsx,
                                    icon_locals,
                                    summary,
                                );
                            } else if let JSXChild::ExpressionContainer(c) = fc {
                                if let Some(e) = c.expression.as_expression() {
                                    enrich_jsx_expr_stroke(
                                        e,
                                        env,
                                        local_strs,
                                        local_jsx,
                                        icon_locals,
                                        summary,
                                    );
                                }
                            }
                        }
                    }
                    JSXChild::ExpressionContainer(c) => {
                        if let Some(e) = c.expression.as_expression() {
                            enrich_jsx_expr_stroke(
                                e,
                                env,
                                local_strs,
                                local_jsx,
                                icon_locals,
                                summary,
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
        Expression::JSXFragment(f) => {
            for fc in &f.children {
                if let JSXChild::Element(sub) = fc {
                    enrich_jsx_element_child(sub, env, local_strs, local_jsx, icon_locals, summary);
                } else if let JSXChild::ExpressionContainer(c) = fc {
                    if let Some(e) = c.expression.as_expression() {
                        enrich_jsx_expr_stroke(e, env, local_strs, local_jsx, icon_locals, summary);
                    }
                }
            }
        }
        Expression::LogicalExpression(l) => {
            enrich_jsx_expr_stroke(&l.left, env, local_strs, local_jsx, icon_locals, summary);
            enrich_jsx_expr_stroke(&l.right, env, local_strs, local_jsx, icon_locals, summary);
        }
        Expression::ConditionalExpression(c) => {
            enrich_jsx_expr_stroke(
                &c.consequent,
                env,
                local_strs,
                local_jsx,
                icon_locals,
                summary,
            );
            enrich_jsx_expr_stroke(
                &c.alternate,
                env,
                local_strs,
                local_jsx,
                icon_locals,
                summary,
            );
        }
        _ => {}
    }
}

fn enrich_jsx_element_child<'a>(
    el: &JSXElement<'a>,
    env: &ModuleStrokeEnv,
    local_strs: &HashMap<String, String>,
    local_jsx: &HashMap<String, &'a Expression<'a>>,
    icon_locals: &HashMap<String, String>,
    summary: &mut HostStrokeSummary,
) {
    let tag = jsx_name(&el.opening_element.name);
    if let Some(prop_name) = icon_locals.get(&tag) {
        for attr in &el.opening_element.attributes {
            if let JSXAttributeItem::Attribute(a) = attr {
                if let JSXAttributeName::Identifier(aid) = &a.name {
                    if matches!(aid.name.as_str(), "strokeWidth" | "stroke-width") {
                        match &a.value {
                            Some(JSXAttributeValue::StringLiteral(s)) => {
                                if let Some(norm) = normalize_stroke_num(s.value.as_str()) {
                                    summary
                                        .prop_strokes
                                        .insert(prop_name.clone(), StrokeValue::Static(norm));
                                }
                            }
                            Some(JSXAttributeValue::ExpressionContainer(c)) => {
                                if let Some(e) = c.expression.as_expression() {
                                    if let Expression::ConditionalExpression(cond) =
                                        unwrap_parens(e)
                                    {
                                        if let Expression::BinaryExpression(b) =
                                            unwrap_parens(&cond.test)
                                        {
                                            if let (
                                                Expression::Identifier(pid),
                                                Some(cmp_val),
                                            ) = (
                                                unwrap_parens(&b.left),
                                                static_primitive_str(&b.right),
                                            ) {
                                                if let Some(cons) =
                                                    static_primitive_str(&cond.consequent)
                                                        .and_then(|s| normalize_stroke_num(&s))
                                                {
                                                    summary.variant_strokes.push((
                                                        pid.name.to_string(),
                                                        cmp_val,
                                                        StrokeValue::Static(cons),
                                                    ));
                                                    summary.has_variant_strokes = true;
                                                }
                                                if let Some(alt) =
                                                    static_primitive_str(&cond.alternate)
                                                        .and_then(|s| normalize_stroke_num(&s))
                                                {
                                                    summary.prop_strokes.insert(
                                                        prop_name.clone(),
                                                        StrokeValue::Static(alt),
                                                    );
                                                }
                                            }
                                        }
                                    } else if let Some(norm) = static_primitive_str(e)
                                        .and_then(|s| normalize_stroke_num(&s))
                                    {
                                        summary
                                            .prop_strokes
                                            .insert(prop_name.clone(), StrokeValue::Static(norm));
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    let can_wrap = !el.children.is_empty()
        || el
            .opening_element
            .attributes
            .iter()
            .any(|a| matches!(a, JSXAttributeItem::SpreadAttribute(_)));
    for attr in &el.opening_element.attributes {
        if let JSXAttributeItem::Attribute(a) = attr {
            if let JSXAttributeName::Identifier(aid) = &a.name {
                if matches!(aid.name.as_str(), "className" | "class") {
                    if can_wrap {
                        if let Some(JSXAttributeValue::ExpressionContainer(c)) = &a.value {
                            if let Some(e) = c.expression.as_expression() {
                                eval_host_class_expr(e, env, local_strs, summary);
                            }
                        }
                    }
                } else if let Some(JSXAttributeValue::ExpressionContainer(c)) = &a.value {
                    if let Some(e) = c.expression.as_expression() {
                        enrich_jsx_expr_stroke(e, env, local_strs, local_jsx, icon_locals, summary);
                    }
                }
            }
        }
    }
    for child in &el.children {
        match child {
            JSXChild::Element(sub) => {
                enrich_jsx_element_child(sub, env, local_strs, local_jsx, icon_locals, summary);
            }
            JSXChild::ExpressionContainer(c) => {
                if let Some(e) = c.expression.as_expression() {
                    enrich_jsx_expr_stroke(e, env, local_strs, local_jsx, icon_locals, summary);
                }
            }
            _ => {}
        }
    }
}

fn enrich_component_body<'a>(
    params: &oxc_ast::ast::FormalParameters<'a>,
    stmts: &'a [Statement<'a>],
    env: &ModuleStrokeEnv,
    existing: Option<HostStrokeSummary>,
) -> Option<HostStrokeSummary> {
    let mut summary = existing.unwrap_or_default();
    let (defaults, icon_locals) = extract_param_stroke_info(params);
    for (k, v) in defaults {
        summary.default_variants.entry(k).or_insert(v);
    }
    let mut local_strs: HashMap<String, String> = HashMap::new();
    let mut local_jsx: HashMap<String, &'a Expression<'a>> = HashMap::new();
    for stmt in stmts {
        if let Statement::VariableDeclaration(v) = stmt {
            for d in &v.declarations {
                if let BindingPatternKind::BindingIdentifier(id) = &d.id.kind {
                    if let Some(init) = &d.init {
                        if let Some(s) = expr_static_string(init) {
                            local_strs.insert(id.name.to_string(), s);
                        } else if matches!(
                            unwrap_parens(init),
                            Expression::JSXElement(_) | Expression::JSXFragment(_)
                        ) {
                            local_jsx.insert(id.name.to_string(), init);
                        }
                    }
                }
            }
        }
    }
    for stmt in stmts {
        match stmt {
            Statement::ReturnStatement(r) => {
                if let Some(arg) = &r.argument {
                    enrich_jsx_expr_stroke(arg, env, &local_strs, &local_jsx, &icon_locals, &mut summary);
                }
            }
            Statement::ExpressionStatement(e) => {
                enrich_jsx_expr_stroke(
                    &e.expression,
                    env,
                    &local_strs,
                    &local_jsx,
                    &icon_locals,
                    &mut summary,
                );
            }
            _ => {}
        }
    }
    if summary.root_tag_name.is_some()
        || summary.children_stroke.is_some()
        || !summary.prop_strokes.is_empty()
        || !summary.variant_strokes.is_empty()
    {
        Some(summary)
    } else {
        None
    }
}

fn enrich_host_strokes(
    program: &Program<'_>,
    locals: &mut HashMap<String, DeclSummary>,
    exports: &mut HashMap<String, ExportTarget>,
) {
    let env = collect_module_stroke_env(program);
    for stmt in &program.body {
        let decl_opt = match stmt {
            Statement::ExportNamedDeclaration(e) => e.declaration.as_ref(),
            other => other.as_declaration(),
        };
        let Some(decl) = decl_opt else { continue };
        match decl {
            Declaration::FunctionDeclaration(f) => {
                let Some(id) = &f.id else { continue };
                let Some(body) = &f.body else { continue };
                let name = id.name.as_str();
                if let Some(entry) = locals.get_mut(name) {
                    let enriched = enrich_component_body(
                        &f.params,
                        &body.statements,
                        &env,
                        entry.host_stroke.clone(),
                    );
                    entry.host_stroke = enriched.clone();
                    if let Some(ExportTarget::Inline(exp_decl)) = exports.get_mut(name) {
                        exp_decl.host_stroke = enriched;
                    }
                }
            }
            Declaration::VariableDeclaration(v) => {
                for d in &v.declarations {
                    let BindingPatternKind::BindingIdentifier(id) = &d.id.kind else {
                        continue;
                    };
                    let Some(init) = &d.init else { continue };
                    let name = id.name.as_str();
                    let Some(entry) = locals.get_mut(name) else {
                        continue;
                    };
                    let mut cur = unwrap_parens(init);
                    while let Expression::CallExpression(call) = cur {
                        if let Some(arg) = call.arguments.first().and_then(|a| a.as_expression()) {
                            cur = unwrap_parens(arg);
                        } else {
                            break;
                        }
                    }
                    let enriched = match cur {
                        Expression::ArrowFunctionExpression(a) => enrich_component_body(
                            &a.params,
                            &a.body.statements,
                            &env,
                            entry.host_stroke.clone(),
                        ),
                        Expression::FunctionExpression(f) => f.body.as_ref().and_then(|b| {
                            enrich_component_body(
                                &f.params,
                                &b.statements,
                                &env,
                                entry.host_stroke.clone(),
                            )
                        }),
                        _ => entry.host_stroke.clone(),
                    };
                    entry.host_stroke = enriched.clone();
                    if let Some(ExportTarget::Inline(exp_decl)) = exports.get_mut(name) {
                        exp_decl.host_stroke = enriched;
                    }
                }
            }
            _ => {}
        }
    }
}

pub fn normalize_stroke_num(raw: &str) -> Option<String> {
    let trimmed = raw.trim().strip_suffix("px").unwrap_or(raw.trim());
    if trimmed.is_empty() {
        return None;
    }
    let val: f64 = trimmed.parse().ok()?;
    if !val.is_finite() {
        return None;
    }
    if val.fract() == 0.0 {
        Some(format!("{}", val as i64))
    } else {
        Some(format!("{val}"))
    }
}

/// Extract static string property key from an ObjectPropertyKind.
pub fn object_prop_key(prop: &ObjectPropertyKind<'_>) -> Option<String> {
    match prop {
        ObjectPropertyKind::ObjectProperty(p) => property_key_name(&p.key),
        ObjectPropertyKind::SpreadProperty(_) => None,
    }
}
