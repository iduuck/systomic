use std::sync::OnceLock;

use oxc_ast::ast::{
    BinaryExpression, BinaryOperator, CallExpression, Expression, IdentifierReference,
    ImportDeclarationSpecifier, NewExpression, Statement, TSTypeName, TSTypeReference,
};
use oxc_ast_visit::{Visit, walk};
use regex::Regex;
use serde::Deserialize;

use crate::diagnostic::{Diagnostic, TextEdit};
use crate::helpers::jsx::file_matches_ignore;
use crate::JsRuleContext;

pub const RULE_NAME: &str = "prefer-temporal";

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    source: Option<String>,
    allow_date_now: Option<bool>,
    ignore: Option<Vec<String>>,
}

fn date_only_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\d{4}-\d{2}-\d{2}$").unwrap())
}

fn local_date_time_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(:\d{2}(\.\d+)?)?$").unwrap())
}

fn unwrap_expr<'a>(mut expr: &'a Expression<'a>) -> &'a Expression<'a> {
    loop {
        match expr {
            Expression::ParenthesizedExpression(p) => expr = &p.expression,
            Expression::TSAsExpression(a) => expr = &a.expression,
            Expression::TSNonNullExpression(n) => expr = &n.expression,
            _ => return expr,
        }
    }
}

fn number_literal(expr: Option<&Expression<'_>>) -> Option<f64> {
    let inner = unwrap_expr(expr?);
    match inner {
        Expression::NumericLiteral(n) => Some(n.value),
        _ => None,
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

    let allow_date_now = raw.allow_date_now.unwrap_or(true);
    let has_date = ctx.source.contains("Date");
    let check_temporal = raw.source.is_some() && ctx.source.contains("Temporal");
    if !has_date && !check_temporal {
        return;
    }

    let mut temporal_imported = false;
    let mut local_date_type = false;

    for stmt in &ctx.program.body {
        match stmt {
            Statement::ImportDeclaration(decl) => {
                if let Some(specs) = &decl.specifiers {
                    for s in specs {
                        let local = match s {
                            ImportDeclarationSpecifier::ImportSpecifier(sp) => sp.local.name.as_str(),
                            ImportDeclarationSpecifier::ImportDefaultSpecifier(sp) => sp.local.name.as_str(),
                            ImportDeclarationSpecifier::ImportNamespaceSpecifier(sp) => sp.local.name.as_str(),
                        };
                        if local == "Temporal" {
                            temporal_imported = true;
                        }
                        if local == "Date" {
                            local_date_type = true;
                        }
                    }
                }
            }
            Statement::TSTypeAliasDeclaration(t) if t.id.name.as_str() == "Date" => {
                local_date_type = true;
            }
            Statement::TSInterfaceDeclaration(i) if i.id.name.as_str() == "Date" => {
                local_date_type = true;
            }
            Statement::ClassDeclaration(c) if c.id.as_ref().is_some_and(|id| id.name.as_str() == "Date") => {
                local_date_type = true;
            }
            _ => {}
        }
    }

    let mut visitor = JsVisitor {
        ctx,
        allow_date_now,
        has_date,
        local_date_type,
        temporal_source: if check_temporal && !temporal_imported {
            raw.source
        } else {
            None
        },
        import_reported: false,
    };
    visitor.visit_program(visitor.ctx.program);
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    allow_date_now: bool,
    has_date: bool,
    local_date_type: bool,
    temporal_source: Option<String>,
    import_reported: bool,
}

impl<'a, 'b, 'c> JsVisitor<'a, 'b, 'c> {
    fn is_global_ident(&self, id: &IdentifierReference<'a>) -> bool {
        let semantic = self.ctx.semantic();
        let Some(ref_id) = id.reference_id.get() else {
            return true;
        };
        semantic.scoping().get_reference(ref_id).symbol_id().is_none()
    }

    fn is_global_date(&self, expr: &Expression<'a>) -> bool {
        matches!(expr, Expression::Identifier(id) if id.name.as_str() == "Date" && self.is_global_ident(id))
    }

    fn report(&mut self, start: usize, end: usize, message: String, fix: Option<TextEdit>) {
        let lc = self.ctx.line_col(start);
        self.ctx.diagnostics.push(Diagnostic {
            rule: RULE_NAME.to_string(),
            severity: self.ctx.severity,
            message,
            file: self.ctx.file.to_path_buf(),
            start,
            end,
            line: lc.line,
            column: lc.column,
            fix,
        });
    }
}

impl<'a, 'b, 'c> Visit<'a> for JsVisitor<'a, 'b, 'c> {
    fn visit_new_expression(&mut self, expr: &NewExpression<'a>) {
        if self.has_date && self.is_global_date(&expr.callee) {
            let start = expr.span.start as usize;
            let end = expr.span.end as usize;
            let args = &expr.arguments;
            if args.is_empty() {
                self.report(
                    start,
                    end,
                    "`new Date()` to `Temporal.Now.instant()` for a timestamp, `Temporal.Now.zonedDateTimeISO()` for local date and time, `Temporal.Now.plainDateISO()` for today.".to_string(),
                    None,
                );
            } else if args.len() == 1 {
                if let Some(arg) = args[0].as_expression() {
                    let inner = unwrap_expr(arg);
                    // Allow `new Date(instant.epochMilliseconds)` / `epochNanoseconds` boundary conversion.
                    let is_epoch_prop = matches!(
                        inner,
                        Expression::StaticMemberExpression(m)
                            if matches!(m.property.name.as_str(), "epochMilliseconds" | "epochNanoseconds")
                    );
                    if !is_epoch_prop {
                        match inner {
                            Expression::StringLiteral(lit) => {
                                let value = lit.value.as_str();
                                let msg = if date_only_regex().is_match(value) {
                                    format!("`new Date(\"{value}\")` is parsed as UTC midnight and can show the previous day locally. Use `Temporal.PlainDate.from(\"{value}\")`.")
                                } else if local_date_time_regex().is_match(value) {
                                    format!("`new Date(\"{value}\")` is parsed in the local time zone. Use `Temporal.PlainDateTime.from(\"{value}\")`, or `Temporal.ZonedDateTime.from(...)` with an explicit zone.")
                                } else {
                                    "Parsing with `Date` depends on the string format. Use `Temporal.Instant.from(...)` for ISO timestamps with offset, `Temporal.PlainDate.from(...)` for dates.".to_string()
                                };
                                self.report(start, end, msg, None);
                            }
                            Expression::TemplateLiteral(_) => {
                                self.report(
                                    start,
                                    end,
                                    "Parsing with `Date` depends on the string format. Use `Temporal.Instant.from(...)` for ISO timestamps with offset, `Temporal.PlainDate.from(...)` for dates.".to_string(),
                                    None,
                                );
                            }
                            _ => {
                                self.report(
                                    start,
                                    end,
                                    "`new Date(ms)` to `Temporal.Instant.fromEpochMilliseconds(ms)`.".to_string(),
                                    None,
                                );
                            }
                        }
                    }
                }
            } else {
                let year = number_literal(args.first().and_then(|a| a.as_expression()));
                let month = number_literal(args.get(1).and_then(|a| a.as_expression()));
                let day = number_literal(args.get(2).and_then(|a| a.as_expression()));
                let example = match (year, month) {
                    (Some(y), Some(m)) => format!(
                        "{{ year: {}, month: {}, day: {} }}",
                        y as i64,
                        (m as i64) + 1,
                        day.map(|d| d as i64).unwrap_or(1)
                    ),
                    _ => "{ year, month: month + 1, day }".to_string(),
                };
                self.report(
                    start,
                    end,
                    format!("`new Date(year, month, …)` counts months from 0. Use `Temporal.PlainDate.from({example})` (or `PlainDateTime`), where months start at 1."),
                    None,
                );
            }
        }
        walk::walk_new_expression(self, expr);
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if self.has_date {
            let start = call.span.start as usize;
            let end = call.span.end as usize;
            match &call.callee {
                Expression::Identifier(_) if self.is_global_date(&call.callee) => {
                    self.report(
                        start,
                        end,
                        "`Date()` returns a string of the current time. Use `Temporal.Now.zonedDateTimeISO().toString()` or `toLocaleString()`.".to_string(),
                        None,
                    );
                }
                Expression::StaticMemberExpression(m) if self.is_global_date(&m.object) => {
                    match m.property.name.as_str() {
                        "now" if !self.allow_date_now => {
                            self.report(
                                start,
                                end,
                                "`Date.now()` to `Temporal.Now.instant().epochMilliseconds`.".to_string(),
                                None,
                            );
                        }
                        "parse" => {
                            self.report(
                                start,
                                end,
                                "`Date.parse()` depends on the string format. Use `Temporal.Instant.from(...).epochMilliseconds`.".to_string(),
                                None,
                            );
                        }
                        "UTC" => {
                            self.report(
                                start,
                                end,
                                "`Date.UTC()` counts months from 0. Use `Temporal.ZonedDateTime.from({ ..., timeZone: \"UTC\" })` or `Temporal.PlainDateTime.from(...).toZonedDateTime(\"UTC\")`.".to_string(),
                                None,
                            );
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        walk::walk_call_expression(self, call);
    }

    fn visit_binary_expression(&mut self, expr: &BinaryExpression<'a>) {
        if self.has_date
            && expr.operator == BinaryOperator::Instanceof
            && self.is_global_date(&expr.right)
        {
            self.report(
                expr.span.start as usize,
                expr.span.end as usize,
                "`instanceof Date` to `instanceof Temporal.Instant` / `Temporal.PlainDate` / … for the type you migrated to.".to_string(),
                None,
            );
        }
        walk::walk_binary_expression(self, expr);
    }

    fn visit_ts_type_reference(&mut self, ty: &TSTypeReference<'a>) {
        if self.has_date && !self.local_date_type {
            if let TSTypeName::IdentifierReference(id) = &ty.type_name {
                if id.name.as_str() == "Date" {
                    self.report(
                        ty.span.start as usize,
                        ty.span.end as usize,
                        "`Date` mixes a moment in time with a local calendar date. Pick `Temporal.Instant` (a moment), `Temporal.ZonedDateTime` (a moment in a zone), `Temporal.PlainDate` (a calendar date) or `Temporal.PlainDateTime`.".to_string(),
                        None,
                    );
                }
            }
        }
        walk::walk_ts_type_reference(self, ty);
    }

    fn visit_identifier_reference(&mut self, id: &IdentifierReference<'a>) {
        if let Some(source) = self.temporal_source.clone() {
            if id.name.as_str() == "Temporal" && self.is_global_ident(id) {
                let fix = if self.import_reported {
                    None
                } else {
                    Some(TextEdit {
                        start: 0,
                        end: 0,
                        replacement: format!("import {{ Temporal }} from \"{source}\";\n"),
                    })
                };
                self.import_reported = true;
                self.report(
                    id.span.start as usize,
                    id.span.end as usize,
                    format!("Import `Temporal` from `{source}`: Safari doesn't ship it natively yet."),
                    fix,
                );
            }
        }
    }
}
