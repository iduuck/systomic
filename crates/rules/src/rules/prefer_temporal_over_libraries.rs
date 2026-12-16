use std::sync::OnceLock;

use oxc_ast::ast::{
    CallExpression, ExportAllDeclaration, ExportNamedDeclaration, Expression, ImportDeclaration,
    ImportExpression, ImportOrExportKind, Statement,
};
use oxc_ast_visit::{Visit, walk};
use regex::Regex;
use serde::Deserialize;

use crate::diagnostic::Diagnostic;
use crate::helpers::jsx::{file_matches_ignore, glob_to_regex};
use crate::JsRuleContext;

pub const RULE_NAME: &str = "prefer-temporal-over-libraries";

const DEFAULT_LIBRARIES: &[&str] = &[
    "moment",
    "moment-timezone",
    "dayjs",
    "date-fns",
    "date-fns-tz",
    "@date-fns/*",
    "luxon",
    "spacetime",
    "timeago.js",
];

fn default_library_regexes() -> &'static [Regex] {
    static RE: OnceLock<Vec<Regex>> = OnceLock::new();
    RE.get_or_init(|| DEFAULT_LIBRARIES.iter().map(|g| glob_to_regex(g)).collect())
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    libraries: Option<Vec<String>>,
    allow: Option<Vec<String>>,
    ignore: Option<Vec<String>>,
}

fn hint_for(pkg: &str) -> &'static str {
    match pkg {
        "moment" => "Temporal is immutable and covers parsing, math (`add`, `until`, `round`) and formatting (`toLocaleString`)",
        "moment-timezone" => "`Temporal.ZonedDateTime` handles time zones natively (`withTimeZone`, `timeZoneId`)",
        "dayjs" => "Temporal covers parsing, math (`add`, `until`, `round`) and formatting (`toLocaleString`) without plugins",
        "date-fns" => "date-fns works on `Date`; Temporal has the same operations as methods (`add`, `subtract`, `until`, `since`, `round`, `compare`)",
        "date-fns-tz" | "@date-fns/tz" => "`Temporal.ZonedDateTime` handles time zones natively",
        "luxon" => "Temporal is the standard for what Luxon does (`ZonedDateTime`, `Duration`, `PlainDate`)",
        _ => "Temporal covers parsing, math and formatting of dates and times",
    }
}

fn package_name(specifier: &str) -> String {
    let parts: Vec<&str> = specifier.split('/').collect();
    if specifier.starts_with('@') && parts.len() >= 2 {
        format!("{}/{}", parts[0], parts[1])
    } else {
        parts.first().copied().unwrap_or(specifier).to_string()
    }
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    let raw: RawOptions = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        RawOptions::default()
    };
    if file_matches_ignore(ctx.rel_path, raw.ignore.as_deref()) {
        return;
    }

    let custom_libs: Option<Vec<Regex>> = raw
        .libraries
        .map(|list| list.iter().map(|g| glob_to_regex(g)).collect());
    let libraries: &[Regex] = custom_libs
        .as_deref()
        .unwrap_or_else(|| default_library_regexes());
    let allow: Vec<Regex> = raw
        .allow
        .unwrap_or_default()
        .iter()
        .map(|g| glob_to_regex(g))
        .collect();

    // Fast path: check top-level static imports/exports first, and only walk the full AST
    // when dynamic `import(` or `require(` appears in the file.
    let needs_full_walk = ctx.source.contains("require(") || ctx.source.contains("import(");

    let mut visitor = JsVisitor {
        ctx,
        libraries,
        allow: &allow,
    };

    if needs_full_walk {
        visitor.visit_program(visitor.ctx.program);
    } else {
        for stmt in &visitor.ctx.program.body {
            match stmt {
                Statement::ImportDeclaration(decl) => visitor.visit_import_declaration(decl),
                Statement::ExportNamedDeclaration(decl) => {
                    if decl.export_kind != ImportOrExportKind::Type {
                        if let Some(src) = &decl.source {
                            visitor.check_source(
                                src.value.as_str(),
                                decl.span.start as usize,
                                decl.span.end as usize,
                            );
                        }
                    }
                }
                Statement::ExportAllDeclaration(decl) => {
                    visitor.visit_export_all_declaration(decl);
                }
                _ => {}
            }
        }
    }
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    libraries: &'c [Regex],
    allow: &'c [Regex],
}

impl<'a, 'b, 'c> JsVisitor<'a, 'b, 'c> {
    fn check_source(&mut self, specifier: &str, start: usize, end: usize) {
        if specifier.starts_with('.') || specifier.starts_with('/') {
            return;
        }
        let name = package_name(specifier);
        if !self.libraries.iter().any(|r| r.is_match(&name)) {
            return;
        }
        if self.allow.iter().any(|r| r.is_match(&name)) {
            return;
        }
        let lc = self.ctx.line_col(start);
        self.ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: self.ctx.severity,
            message: format!("`{name}`: use Temporal instead. {}.", hint_for(&name)),
            file: self.ctx.file.to_path_buf(),
            start,
            end,
            line: lc.line,
            column: lc.column,
            fix: None,
        });
    }
}

impl<'a, 'b, 'c> Visit<'a> for JsVisitor<'a, 'b, 'c> {
    fn visit_import_declaration(&mut self, decl: &ImportDeclaration<'a>) {
        if decl.import_kind != ImportOrExportKind::Type {
            self.check_source(
                decl.source.value.as_str(),
                decl.span.start as usize,
                decl.span.end as usize,
            );
        }
    }

    fn visit_export_named_declaration(&mut self, decl: &ExportNamedDeclaration<'a>) {
        if decl.export_kind != ImportOrExportKind::Type {
            if let Some(src) = &decl.source {
                self.check_source(
                    src.value.as_str(),
                    decl.span.start as usize,
                    decl.span.end as usize,
                );
            }
        }
        walk::walk_export_named_declaration(self, decl);
    }

    fn visit_export_all_declaration(&mut self, decl: &ExportAllDeclaration<'a>) {
        if decl.export_kind != ImportOrExportKind::Type {
            self.check_source(
                decl.source.value.as_str(),
                decl.span.start as usize,
                decl.span.end as usize,
            );
        }
    }

    fn visit_import_expression(&mut self, expr: &ImportExpression<'a>) {
        if let Expression::StringLiteral(lit) = &expr.source {
            self.check_source(
                lit.value.as_str(),
                expr.span.start as usize,
                expr.span.end as usize,
            );
        }
        walk::walk_import_expression(self, expr);
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if let Expression::Identifier(id) = &call.callee {
            if id.name.as_str() == "require" {
                if let Some(Some(Expression::StringLiteral(lit))) =
                    call.arguments.first().map(|a| a.as_expression())
                {
                    self.check_source(
                        lit.value.as_str(),
                        call.span.start as usize,
                        call.span.end as usize,
                    );
                }
            }
        }
        walk::walk_call_expression(self, call);
    }
}
