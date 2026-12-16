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
use crate::helpers::overlays::{OVERLAY_TAG, is_library_overlay_name, is_overlay_package};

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
    Inline(DeclSummary),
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
            replacements: RwLock::new(HashMap::new()),
            scan_lock: Mutex::new(()),
        }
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
                ExportTarget::Inline(decl) => return Some((module.file.clone(), decl.clone())),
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
                            exports.insert("default".to_string(), ExportTarget::Inline(summary));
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
                                host_stroke: None,
                            };
                            if c.id.is_some() {
                                locals.entry(name).or_insert_with(|| summary.clone());
                            }
                            exports.insert("default".to_string(), ExportTarget::Inline(summary));
                        }
                        other => {
                            if let Some(expr) = other.as_expression() {
                                let summary = summarize_expr_decl(
                                    "default",
                                    expr,
                                    stmt_comment.as_deref(),
                                    &imports,
                                );
                                exports.insert("default".to_string(), ExportTarget::Inline(summary));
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
                        .or_insert_with(|| ExportTarget::Inline(summary));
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
                    host_stroke: None,
                };
                locals.entry(name.clone()).or_insert_with(|| summary.clone());
                if is_exported {
                    exports
                        .entry(name)
                        .or_insert_with(|| ExportTarget::Inline(summary));
                }
            }
        }
        Declaration::VariableDeclaration(v) => {
            for declarator in &v.declarations {
                if let BindingPatternKind::BindingIdentifier(id) = &declarator.id.kind {
                    let name = id.name.to_string();
                    let summary = match &declarator.init {
                        Some(init) => summarize_expr_decl(&name, init, comment, imports),
                        None => DeclSummary {
                            name: name.clone(),
                            comment: comment.map(str::to_string),
                            returns_numeric: false,
                            rendered_tags: Vec::new(),
                            wraps_children_with: Vec::new(),
                            renders_overlay_root: false,
                            self_triggers_overlay: false,
                            host_stroke: None,
                        },
                    };
                    locals.entry(name.clone()).or_insert_with(|| summary.clone());
                    if is_exported {
                        exports
                            .entry(name)
                            .or_insert_with(|| ExportTarget::Inline(summary));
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
    let mut host_stroke = HostStrokeSummary::default();

    let (children_local, props_param) = extract_props_param_info(f.params.items.first().map(|p| &p.pattern));

    if let Some(body) = &f.body {
        for stmt in &body.statements {
            inspect_stmt_for_component(
                stmt,
                &children_local,
                props_param.as_deref(),
                imports,
                &mut rendered_tags,
                &mut wraps_children_with,
                &mut renders_overlay_root,
                &mut host_stroke,
            );
        }
    }

    let has_stroke = host_stroke.root_tag_name.is_some()
        || host_stroke.children_stroke.is_some()
        || !host_stroke.prop_strokes.is_empty();
    let self_triggers_overlay = component_self_triggers(
        &rendered_tags,
        f.body.as_ref().map(|b| b.statements.as_slice()).unwrap_or(&[]),
    );

    DeclSummary {
        name: name.to_string(),
        comment: comment.map(str::to_string),
        returns_numeric,
        rendered_tags,
        wraps_children_with,
        renders_overlay_root,
        self_triggers_overlay,
        host_stroke: if has_stroke { Some(host_stroke) } else { None },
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
    let mut host_stroke = HostStrokeSummary::default();

    let (children_local, props_param) =
        extract_props_param_info(arrow.params.items.first().map(|p| &p.pattern));

    for stmt in &arrow.body.statements {
        inspect_stmt_for_component(
            stmt,
            &children_local,
            props_param.as_deref(),
            imports,
            &mut rendered_tags,
            &mut wraps_children_with,
            &mut renders_overlay_root,
            &mut host_stroke,
        );
    }

    let has_stroke = host_stroke.root_tag_name.is_some()
        || host_stroke.children_stroke.is_some()
        || !host_stroke.prop_strokes.is_empty();
    let self_triggers_overlay = component_self_triggers(&rendered_tags, &arrow.body.statements);

    DeclSummary {
        name: name.to_string(),
        comment: comment.map(str::to_string),
        returns_numeric,
        rendered_tags,
        wraps_children_with,
        renders_overlay_root,
        self_triggers_overlay,
        host_stroke: if has_stroke { Some(host_stroke) } else { None },
    }
}

fn component_self_triggers(rendered_tags: &[String], stmts: &[Statement<'_>]) -> bool {
    // Renders its own overlay trigger matching any overlay root kind it renders
    // (e.g. `Tooltip` + `TooltipTrigger`, `Select` + `SelectTrigger`, `Dialog` + `DialogTrigger`, `*.Trigger`).
    let root_tag = rendered_tags.first().map(String::as_str).unwrap_or("");
    let root_kind = root_tag.split('.').next().unwrap_or(root_tag);
    for tag in rendered_tags {
        if tag.ends_with(".Trigger") || tag.ends_with("Trigger") {
            // If root is a Dialog/Sheet/Drawer/Modal, ignore inner triggers like SelectTrigger/TooltipTrigger
            let is_modal_root = matches!(
                root_kind,
                "Dialog" | "AlertDialog" | "Sheet" | "Drawer" | "Modal"
            );
            let is_inner_trigger = matches!(
                tag.as_str(),
                "SelectTrigger"
                    | "Select.Trigger"
                    | "ComboboxTrigger"
                    | "Combobox.Trigger"
                    | "TooltipTrigger"
                    | "Tooltip.Trigger"
                    | "HoverCardTrigger"
                    | "HoverCard.Trigger"
                    | "PopoverTrigger"
                    | "Popover.Trigger"
                    | "DropdownMenuTrigger"
                    | "DropdownMenu.Trigger"
                    | "ContextMenuTrigger"
                    | "ContextMenu.Trigger"
                    | "AccordionTrigger"
                    | "Accordion.Trigger"
                    | "CollapsibleTrigger"
                    | "Collapsible.Trigger"
            );
            if !(is_modal_root && is_inner_trigger) {
                return true;
            }
        }
    }
    // Or owns its own `useState` for open state (`const [open, setOpen] = useState(false)`)
    for stmt in stmts {
        let Statement::VariableDeclaration(v) = stmt else {
            continue;
        };
        for decl in &v.declarations {
            let Some(init) = &decl.init else { continue };
            let Expression::CallExpression(call) = unwrap_parens(init) else {
                continue;
            };
            let is_use_state = match &call.callee {
                Expression::Identifier(id) => id.name.as_str() == "useState",
                Expression::StaticMemberExpression(m) => m.property.name.as_str() == "useState",
                _ => false,
            };
            if !is_use_state {
                continue;
            }
            if let BindingPatternKind::ArrayPattern(arr) = &decl.id.kind {
                if let Some(Some(first)) = arr.elements.first() {
                    if let BindingPatternKind::BindingIdentifier(id) = &first.kind {
                        let n = id.name.as_str().to_ascii_lowercase();
                        if n.contains("open") || n.contains("show") || n.contains("visible") {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

fn summarize_expr_decl(
    name: &str,
    expr: &Expression<'_>,
    comment: Option<&str>,
    imports: &HashMap<String, ImportBinding>,
) -> DeclSummary {
    let mut current = unwrap_parens(expr);
    // Unwrap HOC wrappers like `forwardRef((props, ref) => ...)` or `memo(function ...)`
    while let Expression::CallExpression(call) = current {
        if let Some(arg) = call.arguments.first().and_then(|a| a.as_expression()) {
            current = unwrap_parens(arg);
        } else {
            break;
        }
    }
    match current {
        Expression::FunctionExpression(f) => summarize_function(name, f.as_ref(), comment, imports),
        Expression::ArrowFunctionExpression(a) => summarize_arrow(name, a.as_ref(), comment, imports),
        _ => DeclSummary {
            name: name.to_string(),
            comment: comment.map(str::to_string),
            returns_numeric: false,
            rendered_tags: Vec::new(),
            wraps_children_with: Vec::new(),
            renders_overlay_root: comment.is_some_and(|c| comment_has_tag(c, OVERLAY_TAG)),
            self_triggers_overlay: false,
            host_stroke: None,
        },
    }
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
            if let Some(rest) = &obj.rest {
                if let BindingPatternKind::BindingIdentifier(id) = &rest.argument.kind {
                    rest_local = Some(id.name.to_string());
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
    host_stroke: &mut HostStrokeSummary,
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
                host_stroke,
                true,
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
                    host_stroke,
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
                host_stroke,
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
                    host_stroke,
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
                host_stroke,
                is_root,
            );
        }
        Expression::JSXFragment(frag) => {
            for child in &frag.children {
                inspect_jsx_child(
                    child,
                    children_local,
                    props_param,
                    imports,
                    ancestors,
                    rendered_tags,
                    wraps_children_with,
                    renders_overlay_root,
                    host_stroke,
                );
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
            inspect_call_for_jsx(
                call.as_ref(),
                children_local,
                props_param,
                imports,
                ancestors,
                rendered_tags,
                wraps_children_with,
                renders_overlay_root,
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
    renders_overlay_root: &mut bool,
    host_stroke: &mut HostStrokeSummary,
) {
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
                            renders_overlay_root,
                            host_stroke,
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
                                renders_overlay_root,
                                host_stroke,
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
                    renders_overlay_root,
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
    if is_root {
        let root_ident = tag_name.split('.').next().unwrap_or(&tag_name);
        if let Some(imp) = imports.get(root_ident) {
            if is_overlay_package(&imp.source) {
                let canonical = if tag_name.contains('.') {
                    let rest = &tag_name[root_ident.len()..];
                    format!("{}{rest}", imp.imported)
                } else {
                    imp.imported.clone()
                };
                if is_library_overlay_name(&canonical) || is_library_overlay_name(&tag_name) {
                    *renders_overlay_root = true;
                }
            }
        }
        if is_library_overlay_name(&tag_name) {
            *renders_overlay_root = true;
        }
    }
    // Check for host `[&_svg]:stroke-*` classes on this element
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
    ancestors.push(tag_name);

    // Spread `{...props}` forwards children implicitly when element has no children
    let has_props_spread = el
        .opening_element
        .attributes
        .iter()
        .any(|a| matches!(a, JSXAttributeItem::SpreadAttribute(_)));
    if has_props_spread && el.children.is_empty() {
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
                        host_stroke,
                        false,
                    );
                }
            }
        }
    }

    for child in &el.children {
        inspect_jsx_child(
            child,
            children_local,
            props_param,
            imports,
            ancestors,
            rendered_tags,
            wraps_children_with,
            renders_overlay_root,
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
                    host_stroke,
                    false,
                );
            }
        }
        _ => {}
    }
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
    let mut found: Option<StrokeValue> = None;
    for tok in split_classes(&text) {
        if tok.variants.is_empty() {
            continue;
        }
        let is_svg_host = tok.variants.iter().all(|v| {
            matches!(*v, "*" | "**" | "[&_*]" | "[&>*]")
                || (v.starts_with("[&") && v.contains("svg") && v.ends_with(']'))
        });
        if !is_svg_host {
            continue;
        }
        if let Some(rest) = tok.utility.strip_prefix("stroke-") {
            if let Some(norm) = normalize_stroke_num(rest) {
                found = Some(StrokeValue::Static(norm));
            } else if let Some(inner) = rest.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                let inner = inner
                    .strip_prefix("length:")
                    .or_else(|| inner.strip_prefix("number:"))
                    .unwrap_or(inner)
                    .trim();
                if inner.contains("var(") || inner.contains("calc(") {
                    found = Some(StrokeValue::Dynamic);
                } else if let Some(norm) = normalize_stroke_num(inner) {
                    found = Some(StrokeValue::Static(norm));
                }
            }
        }
    }
    found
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
