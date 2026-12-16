use std::collections::{HashMap, HashSet};

use oxc_ast::ast::{
    ArrayExpressionElement, BindingPatternKind, CallExpression, Declaration, Expression,
    ImportDeclarationSpecifier, JSXAttributeItem, JSXAttributeName, JSXAttributeValue,
    JSXOpeningElement, ModuleExportName, ObjectExpression, ObjectProperty, ObjectPropertyKind,
    Program, PropertyKey, Statement, UnaryOperator,
};

#[derive(Debug, Default)]
pub struct StylexImports {
    pub namespaces: HashSet<String>,
    pub create_names: HashSet<String>,
    pub props_names: HashSet<String>,
}

impl StylexImports {
    pub fn collect(program: &Program<'_>) -> Self {
        let mut out = Self::default();
        for stmt in &program.body {
            let Statement::ImportDeclaration(decl) = stmt else {
                continue;
            };
            let src = decl.source.value.as_str();
            if src != "@stylexjs/stylex" && src != "stylex" {
                continue;
            }
            let Some(specifiers) = &decl.specifiers else {
                continue;
            };
            for spec in specifiers {
                match spec {
                    ImportDeclarationSpecifier::ImportNamespaceSpecifier(ns) => {
                        out.namespaces.insert(ns.local.name.to_string());
                    }
                    ImportDeclarationSpecifier::ImportDefaultSpecifier(def) => {
                        out.namespaces.insert(def.local.name.to_string());
                    }
                    ImportDeclarationSpecifier::ImportSpecifier(named) => {
                        let imported = match &named.imported {
                            ModuleExportName::IdentifierName(id) => id.name.as_str(),
                            ModuleExportName::IdentifierReference(id) => id.name.as_str(),
                            ModuleExportName::StringLiteral(s) => s.value.as_str(),
                        };
                        if imported == "create" {
                            out.create_names.insert(named.local.name.to_string());
                        } else if imported == "props" || imported == "attrs" {
                            out.props_names.insert(named.local.name.to_string());
                        }
                    }
                }
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.namespaces.is_empty() && self.create_names.is_empty() && self.props_names.is_empty()
    }

    pub fn is_create(&self, call: &CallExpression<'_>) -> bool {
        match &call.callee {
            Expression::Identifier(id) => self.create_names.contains(id.name.as_str()),
            Expression::StaticMemberExpression(member) => {
                member.property.name.as_str() == "create"
                    && matches!(
                        &member.object,
                        Expression::Identifier(id) if self.namespaces.contains(id.name.as_str())
                    )
            }
            _ => false,
        }
    }

    pub fn is_props(&self, call: &CallExpression<'_>) -> bool {
        match &call.callee {
            Expression::Identifier(id) => self.props_names.contains(id.name.as_str()),
            Expression::StaticMemberExpression(member) => {
                matches!(member.property.name.as_str(), "props" | "attrs")
                    && matches!(
                        &member.object,
                        Expression::Identifier(id) if self.namespaces.contains(id.name.as_str())
                    )
            }
            _ => false,
        }
    }
}

pub struct StyleResolver<'a, 'b> {
    pub imports: StylexImports,
    pub sheets: HashMap<&'b str, &'b ObjectExpression<'a>>,
}

impl<'a, 'b> StyleResolver<'a, 'b> {
    pub fn new(program: &'b Program<'a>) -> Self {
        let imports = StylexImports::collect(program);
        let mut sheets = HashMap::new();
        if !imports.is_empty() {
            for stmt in &program.body {
                let var_decl = match stmt {
                    Statement::VariableDeclaration(v) => Some(v.as_ref()),
                    Statement::ExportNamedDeclaration(exp) => match &exp.declaration {
                        Some(Declaration::VariableDeclaration(v)) => Some(v.as_ref()),
                        _ => None,
                    },
                    _ => None,
                };
                let Some(var_decl) = var_decl else { continue };
                for declarator in &var_decl.declarations {
                    let BindingPatternKind::BindingIdentifier(id) = &declarator.id.kind else {
                        continue;
                    };
                    let Some(Expression::CallExpression(call)) = &declarator.init else {
                        continue;
                    };
                    if imports.is_create(call) {
                        if let Some(Some(Expression::ObjectExpression(obj))) =
                            call.arguments.first().map(|a| a.as_expression())
                        {
                            sheets.insert(id.name.as_str(), obj.as_ref());
                        }
                    }
                }
            }
        }
        Self { imports, sheets }
    }

    pub fn is_stylex_props_expr(&self, expr: &Expression<'_>) -> bool {
        matches!(expr, Expression::CallExpression(call) if self.imports.is_props(call))
    }

    pub fn objects_of<'e>(&self, expr: &'e Expression<'a>, out: &mut Vec<&'e ObjectExpression<'a>>)
    where
        'b: 'e,
    {
        match expr {
            Expression::ObjectExpression(obj) => out.push(obj.as_ref()),
            Expression::ParenthesizedExpression(p) => self.objects_of(&p.expression, out),
            Expression::TSAsExpression(a) => self.objects_of(&a.expression, out),
            Expression::TSSatisfiesExpression(s) => self.objects_of(&s.expression, out),
            Expression::TSNonNullExpression(n) => self.objects_of(&n.expression, out),
            Expression::ArrayExpression(arr) => {
                for el in &arr.elements {
                    match el {
                        ArrayExpressionElement::SpreadElement(s) => self.objects_of(&s.argument, out),
                        ArrayExpressionElement::Elision(_) => {}
                        _ => {
                            if let Some(inner) = el.as_expression() {
                                self.objects_of(inner, out);
                            }
                        }
                    }
                }
            }
            Expression::ConditionalExpression(c) => {
                self.objects_of(&c.consequent, out);
                self.objects_of(&c.alternate, out);
            }
            Expression::LogicalExpression(l) => {
                self.objects_of(&l.left, out);
                self.objects_of(&l.right, out);
            }
            Expression::CallExpression(call) if self.imports.is_props(call) => {
                for arg in &call.arguments {
                    if let Some(inner) = arg.as_expression() {
                        self.objects_of(inner, out);
                    }
                }
            }
            Expression::StaticMemberExpression(m) => {
                if let Expression::Identifier(id) = &m.object {
                    if let Some(sheet) = self.sheets.get(id.name.as_str()) {
                        let key = m.property.name.as_str();
                        for prop in &sheet.properties {
                            if let ObjectPropertyKind::ObjectProperty(p) = prop {
                                if property_key(p).as_deref() == Some(key) {
                                    if let Expression::ObjectExpression(obj) = &p.value {
                                        out.push(obj.as_ref());
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Expression::ComputedMemberExpression(m) => {
                if let Expression::Identifier(id) = &m.object {
                    if let Some(sheet) = self.sheets.get(id.name.as_str()) {
                        let static_key = match &m.expression {
                            Expression::StringLiteral(s) => Some(s.value.as_str()),
                            _ => None,
                        };
                        for prop in &sheet.properties {
                            if let ObjectPropertyKind::ObjectProperty(p) = prop {
                                if static_key.is_none()
                                    || property_key(p).as_deref() == static_key
                                {
                                    if let Expression::ObjectExpression(obj) = &p.value {
                                        out.push(obj.as_ref());
                                    }
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    pub fn objects_of_element<'e>(
        &self,
        elem: &'e JSXOpeningElement<'a>,
        style_attributes: &[String],
    ) -> Vec<&'e ObjectExpression<'a>>
    where
        'b: 'e,
    {
        let mut out = Vec::new();
        for item in &elem.attributes {
            match item {
                JSXAttributeItem::SpreadAttribute(spread) => {
                    if self.is_stylex_props_expr(&spread.argument) {
                        self.objects_of(&spread.argument, &mut out);
                    }
                }
                JSXAttributeItem::Attribute(attr) => {
                    let JSXAttributeName::Identifier(id) = &attr.name else {
                        continue;
                    };
                    if !style_attributes.iter().any(|s| s == id.name.as_str()) {
                        continue;
                    }
                    if let Some(JSXAttributeValue::ExpressionContainer(c)) = &attr.value {
                        if let Some(expr) = c.expression.as_expression() {
                            self.objects_of(expr, &mut out);
                        }
                    }
                }
            }
        }
        out
    }
}

pub fn property_key(prop: &ObjectProperty<'_>) -> Option<String> {
    match &prop.key {
        PropertyKey::StaticIdentifier(id) if !prop.computed => Some(id.name.to_string()),
        PropertyKey::StringLiteral(s) => Some(s.value.to_string()),
        PropertyKey::NumericLiteral(n) => Some(n.value.to_string()),
        _ => None,
    }
}

pub fn to_camel_case(name: &str) -> String {
    if name.starts_with("--") {
        return name.to_string();
    }
    let mut out = String::with_capacity(name.len());
    let mut upper_next = false;
    for ch in name.chars() {
        if ch == '-' {
            upper_next = true;
        } else if upper_next {
            out.push(ch.to_ascii_uppercase());
            upper_next = false;
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn static_style_value(expr: &Expression<'_>) -> Option<String> {
    match expr {
        Expression::StringLiteral(s) => Some(s.value.to_string()),
        Expression::NumericLiteral(n) => Some(format_number(n.value)),
        Expression::UnaryExpression(u) if matches!(u.operator, UnaryOperator::UnaryNegation | UnaryOperator::UnaryPlus) => {
            if let Expression::NumericLiteral(n) = &u.argument {
                let v = if u.operator == UnaryOperator::UnaryNegation {
                    -n.value
                } else {
                    n.value
                };
                return Some(format_number(v));
            }
            None
        }
        Expression::TemplateLiteral(t) if t.expressions.is_empty() => t
            .quasis
            .first()
            .map(|q| q.value.cooked.as_ref().map(|c| c.as_str()).unwrap_or(q.value.raw.as_str()).to_string()),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub enum StaticValue {
    Str(String),
    Num(f64),
}

pub fn static_value(expr: &Expression<'_>) -> Option<StaticValue> {
    match expr {
        Expression::StringLiteral(s) => Some(StaticValue::Str(s.value.to_string())),
        Expression::NumericLiteral(n) => Some(StaticValue::Num(n.value)),
        Expression::UnaryExpression(u)
            if matches!(u.operator, UnaryOperator::UnaryNegation | UnaryOperator::UnaryPlus) =>
        {
            if let Expression::NumericLiteral(n) = &u.argument {
                let v = if u.operator == UnaryOperator::UnaryNegation {
                    -n.value
                } else {
                    n.value
                };
                return Some(StaticValue::Num(v));
            }
            None
        }
        Expression::TemplateLiteral(t) if t.expressions.is_empty() => t.quasis.first().map(|q| {
            StaticValue::Str(
                q.value
                    .cooked
                    .as_ref()
                    .map(|c| c.as_str())
                    .unwrap_or(q.value.raw.as_str())
                    .to_string(),
            )
        }),
        _ => None,
    }
}

pub fn format_number(n: f64) -> String {
    if n.fract() == 0.0 {
        format!("{}", n as i64)
    } else {
        let s = format!("{n:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}
