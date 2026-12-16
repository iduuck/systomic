use std::collections::HashMap;
use std::sync::OnceLock;

use oxc_ast::ast::{
    ArrowFunctionExpression, AssignmentExpression, AssignmentOperator, AssignmentTarget,
    ConditionalExpression, Expression, Function, JSXChild, JSXElement, JSXFragment,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;
use serde::Deserialize;

use crate::diagnostic::Diagnostic;
use crate::helpers::jsx::jsx_name;
use crate::JsRuleContext;

pub const RULE_NAME: &str = "require-animated-text-swap";

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawOptions {
    animated_wrappers: Option<Vec<String>>,
    check_dom: Option<bool>,
}

fn unwrap_parens<'a>(mut expr: &'a Expression<'a>) -> &'a Expression<'a> {
    while let Expression::ParenthesizedExpression(p) = expr {
        expr = &p.expression;
    }
    expr
}

fn static_text(expr: &Expression<'_>) -> Option<String> {
    match unwrap_parens(expr) {
        Expression::StringLiteral(lit) => Some(lit.value.trim().to_string()),
        Expression::TemplateLiteral(tpl) if tpl.expressions.is_empty() => tpl
            .quasis
            .first()
            .map(|q| {
                q.value
                    .cooked
                    .as_ref()
                    .map(|c| c.as_str())
                    .unwrap_or(q.value.raw.as_str())
                    .trim()
                    .to_string()
            }),
        _ => None,
    }
}

fn text_swap(cond: &ConditionalExpression<'_>) -> Option<(String, String)> {
    let a = static_text(&cond.consequent)?;
    let b = static_text(&cond.alternate)?;
    if !a.is_empty() && !b.is_empty() && a != b {
        Some((a, b))
    } else {
        None
    }
}

struct DomAssignment {
    start: usize,
    end: usize,
    /// Enclosing function stack (span starts of enclosing functions, outermost to innermost).
    fn_stack: Vec<usize>,
    target: String,
    property: String,
    swaps_itself: bool,
}

fn default_wrappers() -> &'static [String] {
    static WRAPPERS: OnceLock<Vec<String>> = OnceLock::new();
    WRAPPERS.get_or_init(|| vec!["TextMorph".to_string()])
}

pub fn check_js(ctx: &mut JsRuleContext<'_, '_>) {
    if !ctx.source.contains('?')
        && !ctx.source.contains("textContent")
        && !ctx.source.contains("innerText")
    {
        return;
    }
    let raw: RawOptions = if ctx.has_custom_options() {
        serde_json::from_value(ctx.options.clone()).unwrap_or_default()
    } else {
        RawOptions::default()
    };
    let custom_wrappers = raw.animated_wrappers.is_some();
    let wrappers: &[String] = raw
        .animated_wrappers
        .as_deref()
        .unwrap_or_else(|| default_wrappers());
    let check_dom = raw.check_dom.unwrap_or(true);
    let program = ctx.program;

    let mut visitor = JsVisitor {
        ctx,
        custom_wrappers,
        wrappers,
        check_dom,
        jsx_ancestors: Vec::new(),
        fn_stack: Vec::new(),
        assignments: HashMap::new(),
    };
    visitor.visit_program(program);
    visitor.finish_dom();
}

struct JsVisitor<'a, 'b, 'c> {
    ctx: &'c mut JsRuleContext<'a, 'b>,
    custom_wrappers: bool,
    wrappers: &'c [String],
    check_dom: bool,
    jsx_ancestors: Vec<String>,
    fn_stack: Vec<usize>,
    assignments: HashMap<String, Vec<DomAssignment>>,
}

impl<'a, 'b, 'c> JsVisitor<'a, 'b, 'c> {
    fn check_children(&mut self, children: &[JSXChild<'a>]) {
        for child in children {
            let JSXChild::ExpressionContainer(c) = child else {
                continue;
            };
            let Some(Expression::ConditionalExpression(cond)) = c.expression.as_expression() else {
                continue;
            };
            let Some((consequent_text, alternate_text)) = text_swap(cond) else {
                continue;
            };
            if self
                .jsx_ancestors
                .iter()
                .any(|a| self.wrappers.iter().any(|w| w == a))
            {
                continue;
            }
            let wrappers_desc = if self.custom_wrappers {
                self.wrappers
                    .iter()
                    .map(|w| format!("`<{w}>`"))
                    .collect::<Vec<_>>()
                    .join(" or ")
            } else {
                "Torph (`<TextMorph>` from `torph/react`)".to_string()
            };
            let start = cond.span.start as usize;
            let end = cond.span.end as usize;
            let lc = self.ctx.line_col(start);
            self.ctx.diagnostics.push(Diagnostic {
                rule: RULE_NAME.to_string(),
                severity: self.ctx.severity,
                message: format!(
                    "The label swaps from `{alternate_text}` to `{consequent_text}` without animation, so the button jumps to the new width. Consider morphing it with {wrappers_desc}."
                ),
                file: self.ctx.file.to_path_buf(),
                start,
                end,
                line: lc.line,
                column: lc.column,
                fix: None,
            });
        }
    }

    fn finish_dom(&mut self) {
        let mut keys: Vec<_> = self.assignments.keys().cloned().collect();
        keys.sort();
        for key in keys {
            let list = &self.assignments[&key];
            for (i, entry) in list.iter().enumerate() {
                let entry_scope = entry.fn_stack.last().copied();
                let pairs = list.iter().enumerate().any(|(j, other)| {
                    if i == j {
                        return false;
                    }
                    let other_scope = other.fn_stack.last().copied();
                    let other_within_entry =
                        entry_scope.is_none() || other.fn_stack.contains(&entry_scope.unwrap());
                    let entry_within_other =
                        other_scope.is_none() || entry.fn_stack.contains(&other_scope.unwrap());
                    other_within_entry || entry_within_other
                });
                if !entry.swaps_itself && !pairs {
                    continue;
                }
                let lc = self.ctx.line_col(entry.start);
                self.ctx.diagnostics.push(Diagnostic {
                    rule: RULE_NAME.to_string(),
                    severity: self.ctx.severity,
                    message: format!(
                        "`{}.{}` swaps text without animation, so its box jumps to the new width. Consider morphing it with Torph: `new TextMorph({{ element }}).update(text)` from `torph`.",
                        entry.target, entry.property
                    ),
                    file: self.ctx.file.to_path_buf(),
                    start: entry.start,
                    end: entry.end,
                    line: lc.line,
                    column: lc.column,
                    fix: None,
                });
                break;
            }
        }
    }
}

impl<'a, 'b, 'c> Visit<'a> for JsVisitor<'a, 'b, 'c> {
    fn visit_jsx_element(&mut self, el: &JSXElement<'a>) {
        self.jsx_ancestors.push(jsx_name(&el.opening_element.name));
        self.check_children(&el.children);
        walk::walk_jsx_element(self, el);
        self.jsx_ancestors.pop();
    }

    fn visit_jsx_fragment(&mut self, frag: &JSXFragment<'a>) {
        self.check_children(&frag.children);
        walk::walk_jsx_fragment(self, frag);
    }

    fn visit_function(&mut self, func: &Function<'a>, flags: oxc_semantic::ScopeFlags) {
        self.fn_stack.push(func.span.start as usize);
        walk::walk_function(self, func, flags);
        self.fn_stack.pop();
    }

    fn visit_arrow_function_expression(&mut self, func: &ArrowFunctionExpression<'a>) {
        self.fn_stack.push(func.span.start as usize);
        walk::walk_arrow_function_expression(self, func);
        self.fn_stack.pop();
    }

    fn visit_assignment_expression(&mut self, assign: &AssignmentExpression<'a>) {
        if self.check_dom && assign.operator == AssignmentOperator::Assign {
            if let AssignmentTarget::StaticMemberExpression(member) = &assign.left {
                let prop = member.property.name.as_str();
                if matches!(prop, "textContent" | "innerText") {
                    let obj_span = member.object.span();
                    let target = self
                        .ctx
                        .source
                        .get(obj_span.start as usize..obj_span.end as usize)
                        .unwrap_or("")
                        .to_string();
                    let swaps_itself = !self.fn_stack.is_empty()
                        && matches!(
                            unwrap_parens(&assign.right),
                            Expression::ConditionalExpression(cond) if text_swap(cond).is_some()
                        );
                    let key = format!("{target}.{prop}");
                    self.assignments
                        .entry(key)
                        .or_default()
                        .push(DomAssignment {
                            start: assign.span.start as usize,
                            end: assign.span.end as usize,
                            fn_stack: self.fn_stack.clone(),
                            target,
                            property: prop.to_string(),
                            swaps_itself,
                        });
                }
            }
        }
        walk::walk_assignment_expression(self, assign);
    }
}
