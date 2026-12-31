//! Code a program makes while it runs: `new Function`, `eval`, `node:vm`.
//!
//! The one place that decides what such a text may be. It is JavaScript, never
//! TypeScript or JSX, and an early error makes the whole text a SyntaxError.
//! SWC records some of those errors and goes on; [`EarlyErrors`] finds those it
//! does not report.

use crate::{
    normalize_swc_class_syntax_with_metadata, normalize_unicode_identifier_escapes_with_metadata,
    parser_for_source_file_with_syntax,
};
use std::collections::{HashMap, HashSet};
use swc_common::{BytePos, FileName, SourceMap, Spanned, sync::Lrc};
use swc_ecma_ast as ast;
use swc_ecma_parser::{EsSyntax, Syntax, error::SyntaxError};
use swc_ecma_visit::{Visit, VisitWith};

/// Where the text runs, which decides the names it may take from outside.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TextPlace {
    /// A script, or a function expression made of the `Function` arguments.
    Global,
    /// A direct `eval`: private names, `super` and `new.target` may belong to
    /// the caller, so whoever runs the text finds out.
    DirectEval,
}

/// The statements of `source`, or the message of its SyntaxError.
pub fn parse_run_time_text(source: &str, place: TextPlace) -> Result<Vec<ast::Stmt>, String> {
    let unicode_source = normalize_unicode_identifier_escapes_with_metadata(source);
    let class_source = normalize_swc_class_syntax_with_metadata(&unicode_source.source);
    let normalized = unicode_source.then(class_source);
    let source_map: Lrc<SourceMap> = Default::default();
    let source_file = source_map.new_source_file(
        Lrc::new(FileName::Custom("run-time text".to_string())),
        normalized.source.clone(),
    );
    let syntax = Syntax::Es(EsSyntax {
        explicit_resource_management: true,
        allow_super_outside_method: place == TextPlace::DirectEval,
        ..Default::default()
    });
    let mut parser = parser_for_source_file_with_syntax(&source_file, syntax);
    let script = match parser.parse_script() {
        Ok(script) => script,
        Err(error) => return Err(message(error.kind())),
    };
    let mut early = EarlyErrors {
        strict: has_use_strict(&script.body),
        direct_eval: place == TextPlace::DirectEval,
        super_call: place == TextPlace::DirectEval,
        ..Default::default()
    };
    early.scope(&script.body, &[], true);
    script.body.visit_with(&mut early);
    if let Some(error) = early.error {
        return Err(error);
    }
    let recorded = parser.take_errors();
    if let Some(error) = recorded.iter().find(|error| match error.kind() {
        SyntaxError::DeclNotAllowed => !early.sloppy_if_functions.contains(&error.span().lo),
        SyntaxError::InvalidNewTarget => place == TextPlace::Global,
        _ => true,
    }) {
        return Err(message(error.kind()));
    }
    let mut module = crate::program_to_module(ast::Program::Script(script));
    normalized.remap_module_spans(&mut module, source_file.start_pos);
    Ok(module
        .body
        .into_iter()
        .filter_map(|item| match item {
            ast::ModuleItem::Stmt(stmt) => Some(stmt),
            ast::ModuleItem::ModuleDecl(_) => None,
        })
        .collect())
}

/// SWC's message, or V8's where a program is likely to compare it.
fn message(kind: &SyntaxError) -> String {
    use SyntaxError as E;
    match kind {
        E::WithInStrict => "Strict mode code may not include a with statement",
        E::ReturnNotAllowed => "Illegal return statement",
        E::DuplicateConstructor => "A class may only have one constructor",
        E::ConstructorAccessor => "Class constructor may not be an accessor",
        E::InvalidSuper | E::InvalidSuperCall => "'super' keyword unexpected here",
        E::InvalidNewTarget => "new.target expression is not allowed here",
        E::AssignProperty => "Invalid shorthand property initializer",
        E::NotSimpleAssign | E::InvalidAssignTarget => "Invalid left-hand side in assignment",
        other => return other.msg().into_owned(),
    }
    .to_string()
}

/// A Directive Prologue that holds `"use strict"`, spelled without an escape.
pub fn has_use_strict(stmts: &[ast::Stmt]) -> bool {
    stmts
        .iter()
        .map_while(|stmt| match stmt {
            ast::Stmt::Expr(expr) => match expr.expr.as_ref() {
                ast::Expr::Lit(ast::Lit::Str(text)) => Some(text),
                _ => None,
            },
            _ => None,
        })
        .any(|text| {
            matches!(
                text.raw.as_deref(),
                Some("'use strict'") | Some("\"use strict\"")
            )
        })
}

/// The names a binding pattern declares, in source order.
pub fn pattern_names<'a, Name: From<&'a str>>(pat: &'a ast::Pat, out: &mut Vec<Name>) {
    match pat {
        ast::Pat::Ident(name) => out.push(Name::from(&name.id.sym)),
        ast::Pat::Assign(assign) => pattern_names(&assign.left, out),
        ast::Pat::Rest(rest) => pattern_names(&rest.arg, out),
        ast::Pat::Array(array) => {
            for element in array.elems.iter().flatten() {
                pattern_names(element, out);
            }
        }
        ast::Pat::Object(object) => {
            for prop in &object.props {
                match prop {
                    ast::ObjectPatProp::KeyValue(kv) => pattern_names(&kv.value, out),
                    ast::ObjectPatProp::Assign(a) => out.push(Name::from(&a.key.id.sym)),
                    ast::ObjectPatProp::Rest(rest) => pattern_names(&rest.arg, out),
                }
            }
        }
        _ => {}
    }
}

fn declaration_names<'a, Name: From<&'a str>>(decl: &'a ast::VarDecl, out: &mut Vec<Name>) {
    for declarator in &decl.decls {
        pattern_names(&declarator.name, out);
    }
}

/// A name that is in its scope from the start, uninitialized.
#[derive(Clone, Copy)]
pub struct LexicalName<'a> {
    pub name: &'a str,
    /// Declared with `const`: an assignment throws.
    pub constant: bool,
}

impl<'a> From<&'a str> for LexicalName<'a> {
    fn from(name: &'a str) -> Self {
        LexicalName {
            name,
            constant: false,
        }
    }
}

/// The names of a `let` or `const` declaration, none of a `var`.
pub fn let_names<'a>(decl: &'a ast::VarDecl, out: &mut Vec<LexicalName<'a>>) {
    if decl.kind == ast::VarDeclKind::Var {
        return;
    }
    let first = out.len();
    declaration_names(decl, out);
    for name in &mut out[first..] {
        name.constant = decl.kind == ast::VarDeclKind::Const;
    }
}

/// The names a statement list declares with `let`, `const` and `class`.
pub fn lexical_names<'a>(stmts: &'a [ast::Stmt], out: &mut Vec<LexicalName<'a>>) {
    for stmt in stmts {
        match stmt {
            ast::Stmt::Decl(ast::Decl::Var(decl)) => let_names(decl, out),
            ast::Stmt::Decl(ast::Decl::Class(class)) => {
                out.push(LexicalName::from(&*class.ident.sym));
            }
            _ => {}
        }
    }
}

/// The `var` names of a statement list, nested statements included and nested
/// functions excluded.
pub fn var_names(stmts: &[ast::Stmt], out: &mut Vec<String>) {
    for stmt in stmts {
        var_names_of(stmt, out);
    }
}

fn var_names_of(stmt: &ast::Stmt, out: &mut Vec<String>) {
    use ast::Stmt::*;
    let mut declares = |decl: &ast::VarDecl| {
        if decl.kind == ast::VarDeclKind::Var {
            declaration_names(decl, out);
        }
    };
    match stmt {
        Decl(ast::Decl::Var(decl)) => declares(decl),
        Block(block) => var_names(&block.stmts, out),
        If(branch) => {
            var_names_of(&branch.cons, out);
            if let Some(alt) = &branch.alt {
                var_names_of(alt, out);
            }
        }
        For(head) => {
            if let Some(ast::VarDeclOrExpr::VarDecl(decl)) = &head.init {
                declares(decl);
            }
            var_names_of(&head.body, out);
        }
        ForIn(head) => {
            if let ast::ForHead::VarDecl(decl) = &head.left {
                declares(decl);
            }
            var_names_of(&head.body, out);
        }
        ForOf(head) => {
            if let ast::ForHead::VarDecl(decl) = &head.left {
                declares(decl);
            }
            var_names_of(&head.body, out);
        }
        While(head) => var_names_of(&head.body, out),
        DoWhile(head) => var_names_of(&head.body, out),
        With(head) => var_names_of(&head.body, out),
        Labeled(labeled) => var_names_of(&labeled.body, out),
        Switch(switch) => {
            for case in &switch.cases {
                var_names(&case.cons, out);
            }
        }
        Try(attempt) => {
            var_names(&attempt.block.stmts, out);
            if let Some(handler) = &attempt.handler {
                var_names(&handler.body.stmts, out);
            }
            if let Some(finalizer) = &attempt.finalizer {
                var_names(&finalizer.stmts, out);
            }
        }
        _ => {}
    }
}

fn is_restricted(name: &str) -> bool {
    matches!(name, "eval" | "arguments")
}

const RESTRICTED: &str = "Unexpected eval or arguments in strict mode";
const NESTED_FUNCTION: &str =
    "In strict mode code, functions can only be declared at top level or inside a block.";

#[derive(Default)]
struct EarlyErrors {
    /// The first error found.
    error: Option<String>,
    strict: bool,
    direct_eval: bool,
    /// `super()` may stand here.
    super_call: bool,
    /// The private names of the enclosing classes.
    private_names: Vec<HashSet<String>>,
    /// Functions that are the body of a sloppy `if`: Annex B allows them.
    sloppy_if_functions: HashSet<BytePos>,
}

impl EarlyErrors {
    fn report(&mut self, message: impl Into<String>) {
        self.error.get_or_insert_with(|| message.into());
    }

    fn declared_twice(&mut self, name: &str) {
        self.report(format!("Identifier '{name}' has already been declared"));
    }

    fn check_name(&mut self, name: &str) {
        if self.strict && is_restricted(name) {
            self.report(RESTRICTED);
        }
    }

    /// The declarations of one scope: no lexical name twice, none that is also
    /// a `var` of it or one of `outer` (parameters, a loop head, a catch
    /// pattern).
    fn scope(&mut self, stmts: &[ast::Stmt], outer: &[String], function_body: bool) {
        let mut lexical: HashMap<String, bool> = HashMap::new();
        let mut functions = Vec::new();
        for stmt in stmts {
            let ast::Stmt::Decl(decl) = stmt else {
                continue;
            };
            let mut names = Vec::new();
            let mut is_function = false;
            match decl {
                ast::Decl::Var(var) if var.kind != ast::VarDeclKind::Var => {
                    declaration_names(var, &mut names);
                }
                ast::Decl::Using(using) => {
                    for declarator in &using.decls {
                        pattern_names(&declarator.name, &mut names);
                    }
                }
                ast::Decl::Class(class) => names.push(class.ident.sym.to_string()),
                ast::Decl::Fn(function) if function_body => {
                    functions.push(function.ident.sym.to_string());
                }
                ast::Decl::Fn(function) => {
                    is_function = true;
                    names.push(function.ident.sym.to_string());
                }
                _ => {}
            }
            for name in names {
                // Annex B: two functions of one sloppy block may share a name.
                let both_functions = is_function && !self.strict;
                if let Some(earlier) = lexical.insert(name.clone(), is_function)
                    && !(earlier && both_functions)
                {
                    self.declared_twice(&name);
                }
            }
        }
        if lexical.is_empty() {
            return;
        }
        var_names(stmts, &mut functions);
        for name in functions.iter().chain(outer) {
            if lexical.contains_key(name) {
                self.declared_twice(name);
            }
        }
    }

    /// `let` names of a loop head: each once, and none a `var` of the body.
    fn loop_head(&mut self, decl: &ast::VarDecl, body: &ast::Stmt) {
        if decl.kind == ast::VarDeclKind::Var {
            return;
        }
        let mut names: Vec<String> = Vec::new();
        declaration_names(decl, &mut names);
        let mut seen = HashSet::new();
        for name in &names {
            if !seen.insert(name) {
                self.declared_twice(name);
            }
        }
        let mut vars = Vec::new();
        var_names_of(body, &mut vars);
        for name in vars.iter().filter(|name| seen.contains(name)) {
            self.declared_twice(name);
        }
    }

    /// Parameters and body of a function; `unique` for the kinds that refuse
    /// a doubled parameter in sloppy code too.
    fn function<'a>(
        &mut self,
        params: impl Iterator<Item = &'a ast::Pat>,
        body: Option<&[ast::Stmt]>,
        unique: bool,
        super_call: bool,
    ) {
        let body = body.unwrap_or_default();
        let outer = (self.strict, self.super_call);
        self.strict |= has_use_strict(body);
        self.super_call = super_call;
        let mut names = Vec::new();
        let mut simple = true;
        for param in params {
            simple &= matches!(param, ast::Pat::Ident(_));
            pattern_names(param, &mut names);
            param.visit_with(self);
        }
        let mut seen = HashSet::new();
        if (unique || self.strict || !simple) && !names.iter().all(|name| seen.insert(name)) {
            self.report("Duplicate parameter name not allowed in this context");
        }
        self.scope(body, &names, true);
        body.visit_with(self);
        (self.strict, self.super_call) = outer;
    }

    fn method(&mut self, function: &ast::Function) {
        self.function(
            function.params.iter().map(|param| &param.pat),
            function.body.as_ref().map(|body| body.stmts.as_slice()),
            true,
            false,
        );
    }

    fn private_names_of(&mut self, class: &ast::Class) -> HashSet<String> {
        /// Which half of an accessor pair a name is, and on which side.
        type Half = Option<(ast::MethodKind, bool)>;
        let mut names: HashMap<String, Half> = HashMap::new();
        for member in &class.body {
            let (key, half): (_, Half) = match member {
                ast::ClassMember::PrivateProp(field) => (&field.key, None),
                ast::ClassMember::PrivateMethod(method) => (
                    &method.key,
                    (method.kind != ast::MethodKind::Method)
                        .then_some((method.kind, method.is_static)),
                ),
                _ => continue,
            };
            let name = key.name.to_string();
            match (names.remove(&name), half) {
                (None, _) => {
                    names.insert(name, half);
                }
                (Some(Some((kind, side))), Some((other, same)))
                    if kind != other && side == same =>
                {
                    names.insert(name, None);
                }
                _ => {
                    self.declared_twice(&format!("#{name}"));
                    names.insert(name, None);
                }
            }
        }
        names.into_keys().collect()
    }
}

fn is_named(key: &ast::PropName, name: &str) -> bool {
    match key {
        ast::PropName::Ident(ident) => ident.sym == name,
        ast::PropName::Str(text) => text.value.as_str() == Some(name),
        _ => false,
    }
}

fn is_private_member(expr: &ast::Expr) -> bool {
    match expr {
        ast::Expr::Paren(paren) => is_private_member(&paren.expr),
        ast::Expr::Member(member) => matches!(member.prop, ast::MemberProp::PrivateName(_)),
        ast::Expr::OptChain(chain) => match chain.base.as_ref() {
            ast::OptChainBase::Member(member) => {
                matches!(member.prop, ast::MemberProp::PrivateName(_))
            }
            ast::OptChainBase::Call(_) => false,
        },
        _ => false,
    }
}

impl Visit for EarlyErrors {
    fn visit_binding_ident(&mut self, name: &ast::BindingIdent) {
        self.check_name(&name.id.sym);
    }

    fn visit_assign_target_pat(&mut self, target: &ast::AssignTargetPat) {
        let mut names: Vec<String> = Vec::new();
        match target {
            ast::AssignTargetPat::Array(array) => {
                pattern_names(&ast::Pat::Array(array.clone()), &mut names);
            }
            ast::AssignTargetPat::Object(object) => {
                pattern_names(&ast::Pat::Object(object.clone()), &mut names);
            }
            ast::AssignTargetPat::Invalid(_) => {}
        }
        if self.strict && names.iter().any(|name| is_restricted(name)) {
            self.report("Invalid destructuring assignment target");
        }
        target.visit_children_with(self);
    }

    fn visit_update_expr(&mut self, update: &ast::UpdateExpr) {
        if let ast::Expr::Ident(name) = update.arg.as_ref() {
            self.check_name(&name.sym);
        }
        update.visit_children_with(self);
    }

    fn visit_unary_expr(&mut self, unary: &ast::UnaryExpr) {
        if unary.op == ast::UnaryOp::Delete && is_private_member(&unary.arg) {
            self.report("Private fields can not be deleted");
        }
        unary.visit_children_with(self);
    }

    fn visit_block_stmt(&mut self, block: &ast::BlockStmt) {
        self.scope(&block.stmts, &[], false);
        block.visit_children_with(self);
    }

    fn visit_switch_stmt(&mut self, switch: &ast::SwitchStmt) {
        let stmts: Vec<ast::Stmt> = switch
            .cases
            .iter()
            .flat_map(|case| case.cons.iter().cloned())
            .collect();
        self.scope(&stmts, &[], false);
        switch.visit_children_with(self);
    }

    fn visit_for_stmt(&mut self, head: &ast::ForStmt) {
        if let Some(ast::VarDeclOrExpr::VarDecl(decl)) = &head.init {
            self.loop_head(decl, &head.body);
        }
        head.visit_children_with(self);
    }

    fn visit_for_in_stmt(&mut self, head: &ast::ForInStmt) {
        if let ast::ForHead::VarDecl(decl) = &head.left {
            self.loop_head(decl, &head.body);
        }
        head.visit_children_with(self);
    }

    fn visit_for_of_stmt(&mut self, head: &ast::ForOfStmt) {
        if let ast::ForHead::VarDecl(decl) = &head.left {
            self.loop_head(decl, &head.body);
        }
        head.visit_children_with(self);
    }

    fn visit_catch_clause(&mut self, clause: &ast::CatchClause) {
        if let Some(param) = &clause.param {
            let mut names = Vec::new();
            pattern_names(param, &mut names);
            self.scope(&clause.body.stmts, &names, false);
            // `catch (e) { var e }` is allowed, for a plain name only.
            if !matches!(param, ast::Pat::Ident(_)) {
                let mut vars = Vec::new();
                var_names(&clause.body.stmts, &mut vars);
                if let Some(name) = vars.iter().find(|name| names.contains(name)) {
                    self.declared_twice(name);
                }
            }
        }
        clause.visit_children_with(self);
    }

    fn visit_if_stmt(&mut self, branch: &ast::IfStmt) {
        for body in [Some(&branch.cons), branch.alt.as_ref()]
            .into_iter()
            .flatten()
        {
            if matches!(body.as_ref(), ast::Stmt::Decl(ast::Decl::Fn(_))) {
                if self.strict {
                    self.report(NESTED_FUNCTION);
                } else {
                    self.sloppy_if_functions.insert(body.span().lo);
                }
            }
        }
        branch.visit_children_with(self);
    }

    fn visit_fn_decl(&mut self, decl: &ast::FnDecl) {
        self.function_name(&decl.ident, &decl.function);
        decl.function.visit_with(self);
    }

    fn visit_fn_expr(&mut self, expr: &ast::FnExpr) {
        if let Some(name) = &expr.ident {
            self.function_name(name, &expr.function);
        }
        expr.function.visit_with(self);
    }

    fn visit_function(&mut self, function: &ast::Function) {
        self.function(
            function.params.iter().map(|param| &param.pat),
            function.body.as_ref().map(|body| body.stmts.as_slice()),
            false,
            false,
        );
    }

    fn visit_arrow_expr(&mut self, arrow: &ast::ArrowExpr) {
        let super_call = self.super_call;
        match arrow.body.as_ref() {
            ast::ArrowFunctionBody::FunctionBody(body) => {
                self.function(arrow.params.iter(), Some(&body.stmts), true, super_call);
            }
            ast::ArrowFunctionBody::Expr(expr) => {
                self.function(arrow.params.iter(), None, true, super_call);
                expr.visit_with(self);
            }
        }
    }

    fn visit_method_prop(&mut self, method: &ast::MethodProp) {
        method.key.visit_with(self);
        self.method(&method.function);
    }

    fn visit_getter_prop(&mut self, getter: &ast::GetterProp) {
        getter.key.visit_with(self);
        self.method(&getter.function);
    }

    fn visit_setter_prop(&mut self, setter: &ast::SetterProp) {
        setter.key.visit_with(self);
        self.method(&setter.function);
    }

    fn visit_object_lit(&mut self, object: &ast::ObjectLit) {
        let prototypes = object.props.iter().filter(|prop| {
            matches!(prop, ast::PropOrSpread::Prop(prop)
                if matches!(prop.as_ref(), ast::Prop::KeyValue(kv) if is_named(&kv.key, "__proto__")))
        });
        if prototypes.count() > 1 {
            self.report("Duplicate __proto__ fields are not allowed in object literals");
        }
        object.visit_children_with(self);
    }

    fn visit_class_decl(&mut self, decl: &ast::ClassDecl) {
        if is_restricted(&decl.ident.sym) {
            self.report(RESTRICTED);
        }
        decl.class.visit_with(self);
    }

    fn visit_class_expr(&mut self, expr: &ast::ClassExpr) {
        if expr
            .ident
            .as_ref()
            .is_some_and(|name| is_restricted(&name.sym))
        {
            self.report(RESTRICTED);
        }
        expr.class.visit_with(self);
    }

    fn visit_class(&mut self, class: &ast::Class) {
        let outer = (std::mem::replace(&mut self.strict, true), self.super_call);
        let names = self.private_names_of(class);
        self.private_names.push(names);
        class.super_class.visit_with(self);
        for member in &class.body {
            let static_name = match member {
                ast::ClassMember::Method(m) if m.is_static => Some(&m.key),
                ast::ClassMember::ClassProp(p) if p.is_static => Some(&p.key),
                _ => None,
            };
            if static_name.is_some_and(|key| is_named(key, "prototype")) {
                self.report("Classes may not have a static property named 'prototype'");
            }
            match member {
                ast::ClassMember::Constructor(constructor) => self.function(
                    constructor.params.iter().filter_map(|param| match param {
                        ast::ParamOrTsParamProp::Param(param) => Some(&param.pat),
                        ast::ParamOrTsParamProp::TsParamProp(_) => None,
                    }),
                    constructor.body.as_ref().map(|body| body.stmts.as_slice()),
                    true,
                    class.super_class.is_some(),
                ),
                ast::ClassMember::Method(method) => {
                    method.key.visit_with(self);
                    self.method(&method.function);
                }
                ast::ClassMember::PrivateMethod(method) => self.method(&method.function),
                ast::ClassMember::ClassProp(field) => {
                    field.key.visit_with(self);
                    self.super_call = false;
                    field.value.visit_with(self);
                }
                ast::ClassMember::PrivateProp(field) => {
                    self.super_call = false;
                    field.value.visit_with(self);
                }
                ast::ClassMember::StaticBlock(block) => {
                    self.function(std::iter::empty(), Some(&block.body.stmts), true, false);
                }
                other => other.visit_with(self),
            }
            self.super_call = outer.1;
        }
        self.private_names.pop();
        self.strict = outer.0;
    }

    fn visit_callee(&mut self, callee: &ast::Callee) {
        if matches!(callee, ast::Callee::Super(_)) && !self.super_call {
            self.report("'super' keyword unexpected here");
        }
        callee.visit_children_with(self);
    }

    fn visit_private_name(&mut self, name: &ast::PrivateName) {
        let declared = |names: &HashSet<String>| names.contains(name.name.as_ref() as &str);
        if !self.direct_eval && !self.private_names.iter().any(declared) {
            self.report(format!(
                "Private field '#{}' must be declared in an enclosing class",
                name.name
            ));
        }
    }

    fn visit_meta_prop_expr(&mut self, meta: &ast::MetaPropExpr) {
        if meta.kind == ast::MetaPropKind::ImportMeta {
            self.report("Cannot use 'import.meta' outside a module");
        }
    }
}

impl EarlyErrors {
    /// A function's own directive also governs its name.
    fn function_name(&mut self, name: &ast::Ident, function: &ast::Function) {
        let own = function
            .body
            .as_ref()
            .is_some_and(|body| has_use_strict(&body.stmts));
        if (self.strict || own) && is_restricted(&name.sym) {
            self.report(RESTRICTED);
        }
    }
}

#[cfg(test)]
mod tests;
