//! Which module bindings and nested class declarations are assigned.
//!
//! A top-level `function f` stays a bare `FuncRef` (direct calls) only while
//! nothing can store into its binding. Any store does: a plain or compound
//! assignment, `++`/`--`, a destructuring target, or a `for (f of ...)` /
//! `for (f in ...)` head, in module code or in any nested function, arrow,
//! class member or block. Such a binding is a mutable module local seeded
//! with the function (see `lower_module_fn.rs`).
//!
//! An assignment counts for the module binding unless an enclosing scope
//! declares the same name (parameters, `var` anywhere in the function body,
//! `let`/`const`/`class`/`function` directly in a block, a catch parameter,
//! a `for` head declaration, the name of a function or class expression, a
//! namespace's own declarations). Every other case counts, so the answer can
//! only over-approximate. A direct eval of a text known only at run time can
//! store into every binding it sees.

use std::collections::HashSet;
use swc_common::Spanned;
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

use crate::lower_decl::{collect_var_binding_names_from_pat, collect_var_binding_names_from_stmt};
use crate::patched_builtins::code::is_erased_namespace;

#[derive(Debug, Default)]
pub(crate) struct AssignedBindings {
    pub(crate) module: HashSet<String>,
    pub(crate) nested_classes: HashSet<u32>,
    /// Class expressions (by span start) whose value initializes a binding
    /// that holds another value at some point: it is written elsewhere too, or
    /// this write is a logical assignment. The binding is then an ordinary
    /// variable, and its name says nothing about the class it holds.
    pub(crate) rebound_class_exprs: HashSet<u32>,
    /// The binding each class expression (by span start) initializes: the name
    /// NamedEvaluation gives an anonymous one.
    pub(crate) class_expr_names: std::collections::HashMap<u32, String>,
    /// Declarations (by span start) of the bindings that can hold values of
    /// more than one origin. What one of their values is says nothing about
    /// what a read gives.
    pub(crate) mixed_at: HashSet<u32>,
    /// The same for names that no declaration binds.
    pub(crate) mixed_globals: HashSet<String>,
}

pub(super) fn collect_assigned_bindings(module: &ast::Module) -> AssignedBindings {
    let mut scan = Scan {
        module_decls: module_declarations(module),
        ..Scan::default()
    };
    module.visit_with(&mut scan);
    let Scan {
        mut out,
        writes,
        class_values,
        eval_scopes,
        values,
        ..
    } = scan;
    for ((scope, name), values) in values {
        if !values.mixed && !eval_scopes.contains(&scope) {
            continue;
        }
        if values.at.is_empty() {
            out.mixed_globals.insert(name);
        }
        out.mixed_at.extend(values.at);
    }
    out.class_expr_names = class_values
        .iter()
        .map(|(span, (_, name))| (*span, name.clone()))
        .collect();
    out.rebound_class_exprs = class_values
        .into_iter()
        .filter(|(_, binding)| {
            eval_scopes.contains(&binding.0) || writes.get(binding).is_some_and(|&count| count > 1)
        })
        .map(|(span, _)| span)
        .collect();
    out
}

/// The names of the module's own function and class declarations.
fn module_declarations(module: &ast::Module) -> HashSet<String> {
    let mut out = HashSet::new();
    for item in &module.body {
        let ident = match item {
            ast::ModuleItem::Stmt(ast::Stmt::Decl(decl))
            | ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(ast::ExportDecl {
                decl,
                ..
            })) => match decl {
                ast::Decl::Fn(f) => Some(&f.ident),
                ast::Decl::Class(c) => Some(&c.ident),
                _ => None,
            },
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDefaultDecl(export)) => {
                match &export.decl {
                    ast::DefaultDecl::Fn(f) => f.ident.as_ref(),
                    ast::DefaultDecl::Class(c) => c.ident.as_ref(),
                    ast::DefaultDecl::TsInterfaceDecl(_) => None,
                }
            }
            _ => None,
        };
        out.extend(ident.map(|ident| ident.sym.to_string()));
    }
    out
}

impl AssignedBindings {
    /// Whether `value` is a class expression whose binding holds other values too.
    pub(crate) fn is_rebound_class(&self, value: &ast::Expr) -> bool {
        class_value(value).is_some_and(|class| self.rebound_class_exprs.contains(&class))
    }
}

/// A binding by its scope (0 for the module) and name.
type Binding = (u32, String);

/// The class expression an initializer or assigned value is.
fn class_value(mut expr: &ast::Expr) -> Option<u32> {
    loop {
        expr = match expr {
            ast::Expr::Paren(e) => &e.expr,
            ast::Expr::TsAs(e) => &e.expr,
            ast::Expr::TsNonNull(e) => &e.expr,
            ast::Expr::TsSatisfies(e) => &e.expr,
            ast::Expr::TsTypeAssertion(e) => &e.expr,
            ast::Expr::Class(class) => return Some(class.class.span.lo.0),
            _ => return None,
        }
    }
}

/// What a binding holds, as far as the text of its values tells.
#[derive(Default)]
struct Values {
    origin: Option<Origin>,
    mixed: bool,
    /// Where the binding is declared; a `var` can have several declarators.
    at: Vec<u32>,
}

#[derive(PartialEq)]
enum Origin {
    /// A call or construction, by its spelling. The same one gives the same class.
    Made(String),
    Unknown,
}

/// An initializer that leaves a binding without a value to call methods on.
pub(crate) fn is_nullish(expr: &ast::Expr) -> bool {
    match expr {
        ast::Expr::Lit(ast::Lit::Null(_)) => true,
        ast::Expr::Ident(ident) => ident.sym == *"undefined",
        ast::Expr::Unary(unary) => unary.op == ast::UnaryOp::Void,
        _ => without_wrappers(expr).is_some_and(is_nullish),
    }
}

/// The expression inside one pair of parentheses or one TypeScript assertion.
pub(crate) fn without_wrappers(expr: &ast::Expr) -> Option<&ast::Expr> {
    Some(match expr {
        ast::Expr::Paren(e) => &e.expr,
        ast::Expr::TsAs(e) => &e.expr,
        ast::Expr::TsNonNull(e) => &e.expr,
        ast::Expr::TsSatisfies(e) => &e.expr,
        ast::Expr::TsTypeAssertion(e) => &e.expr,
        ast::Expr::TsConstAssertion(e) => &e.expr,
        _ => return None,
    })
}

/// The identifiers a pattern declares, with their positions.
#[derive(Default)]
struct PatIdents(Vec<(String, u32)>);

impl Visit for PatIdents {
    fn visit_expr(&mut self, _: &ast::Expr) {}

    fn visit_binding_ident(&mut self, ident: &ast::BindingIdent) {
        self.0.push((ident.id.sym.to_string(), ident.id.span.lo.0));
    }
}

#[derive(Default)]
struct Scan {
    scopes: Vec<Scope>,
    last_scope: u32,
    /// How often each binding gets a value: initializers, parameters and
    /// assignments. A write that keeps or depends on the old value counts twice.
    writes: std::collections::HashMap<Binding, u32>,
    class_values: Vec<(u32, Binding)>,
    /// Inside a function or a class body, which run at another time.
    deferred: u32,
    /// Bindings that module code constructs above their first value.
    constructed_early: HashSet<Binding>,
    module_decls: HashSet<String>,
    /// The scopes that a direct eval of an unknown text can write.
    eval_scopes: HashSet<u32>,
    values: std::collections::HashMap<Binding, Values>,
    out: AssignedBindings,
}

#[derive(Default)]
struct Scope {
    id: u32,
    names: HashSet<String>,
    // The declaration span distinguishes siblings before lowering renames them.
    classes: std::collections::HashMap<String, u32>,
}

fn pat_names(pat: &ast::Pat, out: &mut HashSet<String>) {
    let mut names = Vec::new();
    collect_var_binding_names_from_pat(pat, &mut names);
    out.extend(names);
}

fn var_names(stmts: &[ast::Stmt], out: &mut HashSet<String>) {
    let mut names = Vec::new();
    for stmt in stmts {
        collect_var_binding_names_from_stmt(stmt, &mut names);
    }
    out.extend(names);
}

fn decl_names(decl: &ast::Decl, lexical_only: bool, out: &mut HashSet<String>) {
    match decl {
        ast::Decl::Var(var) => {
            if !lexical_only || var.kind != ast::VarDeclKind::Var {
                for d in &var.decls {
                    pat_names(&d.name, out);
                }
            }
        }
        ast::Decl::Using(using) => {
            for d in &using.decls {
                pat_names(&d.name, out);
            }
        }
        ast::Decl::Fn(f) => {
            out.insert(f.ident.sym.to_string());
        }
        ast::Decl::Class(c) => {
            out.insert(c.ident.sym.to_string());
        }
        ast::Decl::TsEnum(e) => {
            out.insert(e.id.sym.to_string());
        }
        ast::Decl::TsModule(m) if is_erased_namespace(m) => {}
        ast::Decl::TsModule(m) => {
            if let ast::TsModuleName::Ident(id) = &m.id {
                out.insert(id.sym.to_string());
            }
        }
        ast::Decl::TsInterface(_) | ast::Decl::TsTypeAlias(_) => {}
    }
}

impl Scope {
    fn add_lexicals(&mut self, stmts: &[ast::Stmt]) {
        for stmt in stmts {
            if let ast::Stmt::Decl(decl) = stmt {
                if let ast::Decl::Class(c) = decl {
                    self.classes
                        .insert(c.ident.sym.to_string(), c.ident.span.lo.0);
                } else {
                    decl_names(decl, true, &mut self.names);
                }
            }
        }
    }
}

/// Parameters plus every `var` of a function-like body.
fn function_names<'a>(
    params: impl IntoIterator<Item = &'a ast::Pat>,
    body: Option<&[ast::Stmt]>,
) -> HashSet<String> {
    let mut out = HashSet::new();
    for pat in params {
        pat_names(pat, &mut out);
    }
    if let Some(body) = body {
        var_names(body, &mut out);
    }
    out
}

impl Scan {
    fn scoped(&mut self, names: HashSet<String>, f: impl FnOnce(&mut Self)) {
        self.in_scope(
            Scope {
                names,
                ..Scope::default()
            },
            f,
        );
    }

    fn in_scope(&mut self, mut scope: Scope, f: impl FnOnce(&mut Self)) {
        if scope.names.is_empty() && scope.classes.is_empty() {
            return f(self);
        }
        self.last_scope += 1;
        scope.id = self.last_scope;
        self.scopes.push(scope);
        f(self);
        self.scopes.pop();
    }

    fn binding(&self, name: &str) -> Binding {
        let scope = self.scopes.iter().rev().find(|s| s.names.contains(name));
        (scope.map_or(0, |s| s.id), name.to_string())
    }

    fn count_write(&mut self, name: &str, count: u32) {
        *self.writes.entry(self.binding(name)).or_default() += count;
    }

    /// Each name of a pattern gets a value (a parameter, a declarator).
    fn count_pat(&mut self, pat: &ast::Pat) {
        let mut names = HashSet::new();
        pat_names(pat, &mut names);
        for name in names {
            self.count_write(&name, 1);
        }
    }

    fn record_class_value(&mut self, name: &str, value: &ast::Expr) {
        if let Some(span) = class_value(value) {
            self.class_values.push((span, self.binding(name)));
        }
    }

    /// The spelling of a callee: `net.connect`, its root as a binding. Unlike
    /// [`Self::binding`], a class of an inner block is a root of its own.
    fn callee_path(&self, callee: &ast::Expr) -> Option<String> {
        match callee {
            ast::Expr::Ident(ident) => {
                let name = ident.sym.as_str();
                let scope = self
                    .scopes
                    .iter()
                    .rfind(|s| s.names.contains(name) || s.classes.contains_key(name))
                    .map_or(0, |s| s.id);
                Some(format!("{name}#{scope}"))
            }
            ast::Expr::Member(member) => {
                let prop = member.prop.as_ident()?;
                Some(format!("{}.{}", self.callee_path(&member.obj)?, prop.sym))
            }
            _ => without_wrappers(callee).and_then(|inner| self.callee_path(inner)),
        }
    }

    fn origin(&self, value: &ast::Expr) -> Origin {
        let made = match value {
            ast::Expr::New(new) => self.callee_path(&new.callee).map(|p| format!("new {p}")),
            ast::Expr::Call(call) => match &call.callee {
                ast::Callee::Expr(callee) => self.callee_path(callee),
                _ => None,
            },
            ast::Expr::Await(wait) => match self.origin(&wait.arg) {
                Origin::Made(path) => Some(format!("await {path}")),
                Origin::Unknown => None,
            },
            _ => match without_wrappers(value) {
                Some(inner) => return self.origin(inner),
                None => None,
            },
        };
        made.map_or(Origin::Unknown, Origin::Made)
    }

    /// `name` gets `value`, or one that the text does not show.
    fn add_value(&mut self, name: &str, value: Option<&ast::Expr>) {
        if value.is_some_and(is_nullish) {
            return;
        }
        let origin = value.map_or(Origin::Unknown, |value| self.origin(value));
        let values = self.values.entry(self.binding(name)).or_default();
        match &values.origin {
            None => values.origin = Some(origin),
            Some(first) => values.mixed |= *first != origin || origin == Origin::Unknown,
        }
    }

    /// Notes where `pat` declares its names, and returns them.
    fn declare(&mut self, pat: &ast::Pat) -> Vec<String> {
        let mut idents = PatIdents::default();
        pat.visit_with(&mut idents);
        idents
            .0
            .into_iter()
            .map(|(name, at)| {
                let values = self.values.entry(self.binding(&name)).or_default();
                values.at.push(at);
                name
            })
            .collect()
    }

    /// Declares the names of `pat`, each with a value the text does not show.
    /// `at` is where the parameter starts, which is before its decorators.
    fn declare_unknown(&mut self, pat: &ast::Pat, at: u32) {
        for name in self.declare(pat) {
            self.add_value(&name, None);
            if let Some(values) = self.values.get_mut(&self.binding(&name)) {
                values.at.push(at);
            }
        }
    }

    fn record(&mut self, name: &str) {
        self.add_value(name, None);
        self.record_write(name);
    }

    fn record_write(&mut self, name: &str) {
        self.count_write(name, 2);
        for scope in self.scopes.iter().rev() {
            if scope.names.contains(name) {
                return;
            }
            if let Some(&span) = scope.classes.get(name) {
                self.out.nested_classes.insert(span);
                return;
            }
        }
        self.out.module.insert(name.to_string());
    }

    fn record_unknown_eval(&mut self) {
        self.eval_scopes.insert(0);
        self.eval_scopes.extend(self.scopes.iter().map(|s| s.id));
        let mut declared: HashSet<&String> = HashSet::new();
        for scope in self.scopes.iter().rev() {
            for (name, span) in &scope.classes {
                if !declared.contains(name) && !scope.names.contains(name) {
                    self.out.nested_classes.insert(*span);
                }
            }
            declared.extend(scope.classes.keys().chain(&scope.names));
        }
        let visible = self.module_decls.iter().filter(|n| !declared.contains(n));
        self.out.module.extend(visible.cloned());
    }

    fn record_pat(&mut self, pat: &ast::Pat) {
        match pat {
            ast::Pat::Ident(ident) => self.record(&ident.id.sym),
            ast::Pat::Array(array) => {
                for elem in array.elems.iter().flatten() {
                    self.record_pat(elem);
                }
            }
            ast::Pat::Object(object) => self.record_object_pat(object),
            ast::Pat::Assign(assign) => self.record_pat(&assign.left),
            ast::Pat::Rest(rest) => self.record_pat(&rest.arg),
            ast::Pat::Expr(expr) => self.record_expr(expr),
            ast::Pat::Invalid(_) => {}
        }
    }

    fn record_object_pat(&mut self, object: &ast::ObjectPat) {
        for prop in &object.props {
            match prop {
                ast::ObjectPatProp::KeyValue(kv) => self.record_pat(&kv.value),
                ast::ObjectPatProp::Assign(assign) => self.record(&assign.key.sym),
                ast::ObjectPatProp::Rest(rest) => self.record_pat(&rest.arg),
            }
        }
    }

    /// An expression in store position: an identifier, possibly wrapped in
    /// parentheses or TypeScript assertions. Member targets store elsewhere.
    fn record_expr(&mut self, expr: &ast::Expr) {
        match expr {
            ast::Expr::Ident(ident) => self.record(&ident.sym),
            ast::Expr::Paren(e) => self.record_expr(&e.expr),
            ast::Expr::TsAs(e) => self.record_expr(&e.expr),
            ast::Expr::TsNonNull(e) => self.record_expr(&e.expr),
            ast::Expr::TsSatisfies(e) => self.record_expr(&e.expr),
            ast::Expr::TsTypeAssertion(e) => self.record_expr(&e.expr),
            ast::Expr::TsInstantiation(e) => self.record_expr(&e.expr),
            _ => {}
        }
    }

    fn record_simple(&mut self, target: &ast::SimpleAssignTarget) {
        match target {
            ast::SimpleAssignTarget::Ident(ident) => self.record(&ident.id.sym),
            ast::SimpleAssignTarget::Paren(e) => self.record_expr(&e.expr),
            ast::SimpleAssignTarget::TsAs(e) => self.record_expr(&e.expr),
            ast::SimpleAssignTarget::TsNonNull(e) => self.record_expr(&e.expr),
            ast::SimpleAssignTarget::TsSatisfies(e) => self.record_expr(&e.expr),
            ast::SimpleAssignTarget::TsTypeAssertion(e) => self.record_expr(&e.expr),
            ast::SimpleAssignTarget::TsInstantiation(e) => self.record_expr(&e.expr),
            ast::SimpleAssignTarget::Member(_)
            | ast::SimpleAssignTarget::SuperProp(_)
            | ast::SimpleAssignTarget::OptChain(_)
            | ast::SimpleAssignTarget::Invalid(_) => {}
        }
    }

    fn record_for_head(&mut self, head: &ast::ForHead) {
        if let ast::ForHead::Pat(pat) = head {
            self.record_pat(pat);
        }
    }

    /// The names a loop head declares get a value for each pass.
    fn add_head_values(&mut self, head: &ast::ForHead) {
        let pats: Vec<&ast::Pat> = match head {
            ast::ForHead::VarDecl(var) => var.decls.iter().map(|d| &d.name).collect(),
            ast::ForHead::UsingDecl(using) => using.decls.iter().map(|d| &d.name).collect(),
            ast::ForHead::Pat(_) => return,
        };
        for pat in pats {
            for name in self.declare(pat) {
                self.add_value(&name, None);
            }
        }
    }

    fn for_head_names(head: &ast::ForHead) -> HashSet<String> {
        let mut out = HashSet::new();
        match head {
            ast::ForHead::VarDecl(var) if var.kind != ast::VarDeclKind::Var => {
                for d in &var.decls {
                    pat_names(&d.name, &mut out);
                }
            }
            ast::ForHead::UsingDecl(using) => {
                for d in &using.decls {
                    pat_names(&d.name, &mut out);
                }
            }
            _ => {}
        }
        out
    }
}

impl Visit for Scan {
    fn visit_ts_type(&mut self, _: &ast::TsType) {}

    fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
        match &assign.left {
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(ident))
                if assign.op == ast::AssignOp::Assign
                    && matches!(
                        assign.right.as_ref(),
                        ast::Expr::Ident(rhs) if rhs.sym == ident.id.sym
                    ) => {}
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(ident)) => {
                let keeps_class = matches!(
                    assign.op,
                    ast::AssignOp::Assign
                        | ast::AssignOp::AndAssign
                        | ast::AssignOp::OrAssign
                        | ast::AssignOp::NullishAssign
                );
                self.add_value(&ident.id.sym, keeps_class.then_some(&*assign.right));
                self.record_write(&ident.id.sym);
                self.record_class_value(&ident.id.sym, &assign.right);
                if assign.op == ast::AssignOp::Assign
                    && let Some(count) = self.writes.get_mut(&self.binding(&ident.id.sym))
                {
                    *count -= 1;
                }
            }
            ast::AssignTarget::Simple(simple) => self.record_simple(simple),
            ast::AssignTarget::Pat(ast::AssignTargetPat::Array(array)) => {
                for elem in array.elems.iter().flatten() {
                    self.record_pat(elem);
                }
            }
            ast::AssignTarget::Pat(ast::AssignTargetPat::Object(object)) => {
                self.record_object_pat(object)
            }
            ast::AssignTarget::Pat(ast::AssignTargetPat::Invalid(_)) => {}
        }
        assign.visit_children_with(self);
    }

    fn visit_update_expr(&mut self, update: &ast::UpdateExpr) {
        self.record_expr(&update.arg);
        update.visit_children_with(self);
    }

    fn visit_var_decl(&mut self, var: &ast::VarDecl) {
        // A `var` holds `undefined` until its first value; a lexical binding
        // throws instead.
        if var.kind == ast::VarDeclKind::Var {
            let mut names = HashSet::new();
            var.decls
                .iter()
                .for_each(|d| pat_names(&d.name, &mut names));
            for name in names {
                if self.constructed_early.contains(&self.binding(&name)) {
                    self.count_write(&name, 1);
                }
            }
        }
        var.visit_children_with(self);
    }

    fn visit_var_declarator(&mut self, decl: &ast::VarDeclarator) {
        let names = self.declare(&decl.name);
        if let Some(init) = &decl.init {
            let value = decl.name.is_ident().then_some(&**init);
            for name in &names {
                self.add_value(name, value);
            }
            self.count_pat(&decl.name);
            if let ast::Pat::Ident(ident) = &decl.name {
                self.record_class_value(&ident.id.sym, init);
            }
        }
        decl.visit_children_with(self);
    }

    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        let text = super::dynamic_eval::constant_eval_text(call);
        // An eval or an escape in the text can name a variable it does not spell.
        let spells_all = |text: &String| !text.contains("eval") && !text.contains('\\');
        if super::dynamic_eval::evaluates_unknown_text(call)
            || text.as_ref().is_some_and(|text| !spells_all(text))
        {
            self.record_unknown_eval();
        } else if let Some(text) = text {
            // The text can store into every variable it names.
            for name in text.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$') {
                self.values.entry(self.binding(name)).or_default().mixed = true;
            }
        }
        call.visit_children_with(self);
    }

    fn visit_new_expr(&mut self, new: &ast::NewExpr) {
        if let ast::Expr::Ident(ident) = new.callee.as_ref()
            && self.deferred == 0
            && !self.writes.contains_key(&self.binding(&ident.sym))
        {
            self.constructed_early.insert(self.binding(&ident.sym));
        }
        new.visit_children_with(self);
    }

    fn visit_class(&mut self, class: &ast::Class) {
        self.deferred += 1;
        class.visit_children_with(self);
        self.deferred -= 1;
    }

    fn visit_fn_decl(&mut self, function: &ast::FnDecl) {
        self.count_write(&function.ident.sym, 1);
        let ident = ast::Pat::Ident(function.ident.clone().into());
        self.declare_unknown(&ident, function.ident.span.lo.0);
        function.visit_children_with(self);
    }

    fn visit_function(&mut self, function: &ast::Function) {
        let names = function_names(
            function.params.iter().map(|p| &p.pat),
            function.body.as_ref().map(|b| b.stmts.as_slice()),
        );
        self.deferred += 1;
        self.scoped(names, |s| {
            for param in &function.params {
                s.count_pat(&param.pat);
                s.declare_unknown(&param.pat, param.span.lo.0);
            }
            function.visit_children_with(s)
        });
        self.deferred -= 1;
    }

    fn visit_arrow_expr(&mut self, arrow: &ast::ArrowExpr) {
        let body = match arrow.body.as_ref() {
            ast::ArrowFunctionBody::FunctionBody(body) => Some(body.stmts.as_slice()),
            _ => None,
        };
        let names = function_names(arrow.params.iter(), body);
        self.deferred += 1;
        self.scoped(names, |s| {
            for param in &arrow.params {
                s.count_pat(param);
                s.declare_unknown(param, param.span().lo.0);
            }
            arrow.visit_children_with(s)
        });
        self.deferred -= 1;
    }

    fn visit_constructor(&mut self, ctor: &ast::Constructor) {
        let mut names = function_names(
            std::iter::empty(),
            ctor.body.as_ref().map(|b| b.stmts.as_slice()),
        );
        for param in &ctor.params {
            match param {
                ast::ParamOrTsParamProp::Param(p) => pat_names(&p.pat, &mut names),
                ast::ParamOrTsParamProp::TsParamProp(prop) => match &prop.param {
                    ast::TsParamPropParam::Ident(ident) => {
                        names.insert(ident.id.sym.to_string());
                    }
                    ast::TsParamPropParam::Assign(assign) => pat_names(&assign.left, &mut names),
                },
            }
        }
        self.scoped(names, |s| {
            for param in &ctor.params {
                match param {
                    ast::ParamOrTsParamProp::Param(param) => {
                        s.count_pat(&param.pat);
                        s.declare_unknown(&param.pat, param.span.lo.0);
                    }
                    ast::ParamOrTsParamProp::TsParamProp(prop) => {
                        let pat = match &prop.param {
                            ast::TsParamPropParam::Ident(ident) => ast::Pat::Ident(ident.clone()),
                            ast::TsParamPropParam::Assign(assign) => (*assign.left).clone(),
                        };
                        s.declare_unknown(&pat, prop.span.lo.0);
                    }
                }
            }
            ctor.visit_children_with(s)
        });
    }

    fn visit_static_block(&mut self, block: &ast::StaticBlock) {
        let names = function_names(std::iter::empty(), Some(block.body.stmts.as_slice()));
        self.scoped(names, |s| block.visit_children_with(s));
    }

    fn visit_fn_expr(&mut self, function: &ast::FnExpr) {
        let names = function.ident.iter().map(|i| i.sym.to_string()).collect();
        self.scoped(names, |s| function.visit_children_with(s));
    }

    fn visit_class_decl(&mut self, class: &ast::ClassDecl) {
        // The class body resolves its own name to the immutable inner binding.
        let names = HashSet::from([class.ident.sym.to_string()]);
        self.scoped(names, |s| class.visit_children_with(s));
    }

    fn visit_class_expr(&mut self, class: &ast::ClassExpr) {
        let names = class.ident.iter().map(|i| i.sym.to_string()).collect();
        self.scoped(names, |s| class.visit_children_with(s));
    }

    fn visit_function_body(&mut self, body: &ast::FunctionBody) {
        let mut scope = Scope::default();
        scope.add_lexicals(&body.stmts);
        self.in_scope(scope, |s| body.visit_children_with(s));
    }

    fn visit_block_stmt(&mut self, block: &ast::BlockStmt) {
        let mut scope = Scope::default();
        scope.add_lexicals(&block.stmts);
        self.in_scope(scope, |s| block.visit_children_with(s));
    }

    fn visit_switch_stmt(&mut self, switch: &ast::SwitchStmt) {
        switch.discriminant.visit_with(self);
        let mut scope = Scope::default();
        for case in &switch.cases {
            scope.add_lexicals(&case.cons);
        }
        self.in_scope(scope, |s| switch.cases.visit_with(s));
    }

    fn visit_catch_clause(&mut self, clause: &ast::CatchClause) {
        let mut names = HashSet::new();
        if let Some(param) = &clause.param {
            pat_names(param, &mut names);
        }
        self.scoped(names, |s| {
            if let Some(param) = &clause.param {
                s.declare_unknown(param, param.span().lo.0);
            }
            clause.visit_children_with(s)
        });
    }

    fn visit_for_stmt(&mut self, stmt: &ast::ForStmt) {
        let mut names = HashSet::new();
        if let Some(ast::VarDeclOrExpr::VarDecl(var)) = &stmt.init
            && var.kind != ast::VarDeclKind::Var
        {
            for d in &var.decls {
                pat_names(&d.name, &mut names);
            }
        }
        self.scoped(names, |s| stmt.visit_children_with(s));
    }

    fn visit_for_in_stmt(&mut self, stmt: &ast::ForInStmt) {
        self.record_for_head(&stmt.left);
        let names = Self::for_head_names(&stmt.left);
        self.scoped(names, |s| {
            s.add_head_values(&stmt.left);
            stmt.visit_children_with(s)
        });
    }

    fn visit_for_of_stmt(&mut self, stmt: &ast::ForOfStmt) {
        self.record_for_head(&stmt.left);
        let names = Self::for_head_names(&stmt.left);
        self.scoped(names, |s| {
            s.add_head_values(&stmt.left);
            stmt.visit_children_with(s)
        });
    }

    fn visit_ts_module_block(&mut self, block: &ast::TsModuleBlock) {
        let mut names = HashSet::new();
        for item in &block.body {
            match item {
                ast::ModuleItem::Stmt(ast::Stmt::Decl(decl)) => decl_names(decl, false, &mut names),
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(export)) => {
                    decl_names(&export.decl, false, &mut names)
                }
                ast::ModuleItem::Stmt(stmt) => {
                    let mut vars = Vec::new();
                    collect_var_binding_names_from_stmt(stmt, &mut vars);
                    names.extend(vars);
                }
                _ => {}
            }
        }
        self.scoped(names, |s| block.visit_children_with(s));
    }
}

#[cfg(test)]
mod tests {
    use super::collect_assigned_bindings;

    fn assigned(src: &str) -> Vec<String> {
        let module = perry_parser::parse_typescript(src, "t.ts").expect("parse");
        let mut names: Vec<String> = collect_assigned_bindings(&module)
            .module
            .into_iter()
            .collect();
        names.sort();
        names
    }

    /// The source lines that declare a binding of values of several origins.
    fn mixed_lines(src: &str) -> Vec<usize> {
        let module = perry_parser::parse_typescript(src, "t.ts").expect("parse");
        let mut lines: Vec<usize> = collect_assigned_bindings(&module)
            .mixed_at
            .into_iter()
            .map(|at| src[..at as usize - 1].matches('\n').count() + 1)
            .collect();
        lines.sort();
        lines.dedup();
        lines
    }

    #[test]
    fn a_binding_with_values_of_several_origins_is_mixed() {
        // Each line is one program, so a name can be used again.
        for src in [
            "let s = new A(); s = new B();",
            "let s = new A(); const f = () => { s = other; };",
            "let s = new A(); [s] = xs;",
            "let s = new A(); for (s of xs) {}",
            "var s = new A(); var s = {};",
            "let s = net.connect(); s = tls.connect();",
            "function f(s) { s = new A(); }",
            "const f = (s) => { s ||= new A(); };",
            "class C { constructor(private s: A) { s = new B(); } }",
            "try {} catch (s) { s = new A(); }",
            "let s = new A(); { class A {} s = new A(); }",
            "let s = new A(); eval(text);",
            "let s = new A(); eval('s = other');",
            "let s = new A(); eval('eval(text)');",
            r"let s = new A(); eval('\\u0073 = other');",
        ] {
            assert_eq!(mixed_lines(src), [1], "{src}");
        }
        for src in [
            "let s; s = new A();",
            "let s = null; s = new A(); s = undefined;",
            "let s = net.connect(1); s = (net.connect(2) as any);",
            "let s = await fetch(a); s = await fetch(b);",
            "{ const s = new A(); } for (const s of xs) {}",
            "const s = new A(); function f(s) {}",
            "let s = new A(); { let s = new B(); }",
            "let s = new A(); eval('t = other');",
        ] {
            assert_eq!(mixed_lines(src), [0usize; 0], "{src}");
        }
    }

    #[test]
    fn only_the_written_class_binding_uses_runtime_heritage() {
        let src = r#"
            function first() {
                class P {}
                const change = () => { (P as any) = class Replacement {}; };
                change();
                class Written extends P {}
            }
            function second() {
                class P { m() { P = null; } }
                function change(P: any) { P = null; }
                class Stable extends P {}
            }
        "#;
        let ast = perry_parser::parse_typescript(src, "t.ts").expect("parse");
        let module = crate::lower::lower_module(&ast, "t", "t.ts").expect("lower");
        let class = |name| module.classes.iter().find(|c| c.name == name).unwrap();
        assert!(class("Written").extends_expr.is_some());
        assert!(class("Written").extends.is_none());
        assert!(class("Stable").extends.is_some());
        assert!(class("Stable").extends_expr.is_none());
    }

    /// The text of every class expression whose binding holds other values too.
    fn rebound(src: &str) -> Vec<String> {
        let module = perry_parser::parse_typescript(src, "t.ts").expect("parse");
        let base = module.span.lo.0;
        let mut found: Vec<String> = collect_assigned_bindings(&module)
            .rebound_class_exprs
            .into_iter()
            .map(|at| src[(at - base) as usize..].chars().take(9).collect())
            .collect();
        found.sort();
        found
    }

    #[test]
    fn a_class_value_is_rebound_only_when_its_binding_gets_another_value() {
        let none: [&str; 0] = [];
        assert_eq!(rebound("let a = class A {}; new a();"), none);
        assert_eq!(rebound("let a; a = class A {}; new a();"), none);
        assert_eq!(
            rebound("let a = class A {}; { let a = 1; a = 2; } function f(a) { a = 3; }"),
            none
        );
        assert_eq!(rebound("let a = class A {}; a = B;"), ["class A {"]);
        assert_eq!(rebound("let a; a ??= class A {};"), ["class A {"]);
        assert_eq!(
            rebound("let a = class A {}; function f() { a = class B {}; }"),
            ["class A {", "class B {"]
        );
        assert_eq!(
            rebound("let a = class A {}; for (a of [B]) {}"),
            ["class A {"]
        );
        assert_eq!(rebound("function f(a) { a = class A {}; }"), ["class A {"]);
    }

    #[test]
    fn a_class_value_has_the_name_of_its_binding() {
        let src = "export let a: any = (class {}) as any; b(class {});";
        let module = perry_parser::parse_typescript(src, "t.ts").expect("parse");
        let names = collect_assigned_bindings(&module).class_expr_names;
        assert_eq!(names.into_values().collect::<Vec<_>>(), ["a"]);
    }

    #[test]
    fn stores_from_any_nesting_count() {
        assert_eq!(assigned("function f(){} function r(){ f = g }"), ["f"]);
        assert_eq!(assigned("function f(){} const r = () => { f = g }"), ["f"]);
        assert_eq!(assigned("function f(){} class C { m(){ f = g } }"), ["f"]);
        assert_eq!(assigned("function f(){} function r(){ f += 'x' }"), ["f"]);
        assert_eq!(assigned("function f(){} function r(){ f++ }"), ["f"]);
        assert_eq!(assigned("function f(){} function r(){ [f] = [g] }"), ["f"]);
        assert_eq!(
            assigned("function f(){} function r(){ ({ f } = o) }"),
            ["f"]
        );
        assert_eq!(
            assigned("function f(){} function r(){ ({ a: [f = 1] } = o) }"),
            ["f"]
        );
        assert_eq!(
            assigned("function f(){} function r(){ for (f of xs); }"),
            ["f"]
        );
        assert_eq!(assigned("f = g; function f(){}"), ["f"]);
        assert_eq!(
            assigned("function f(){} function r(){ (f as any) = g }"),
            ["f"]
        );
        assert_eq!(
            assigned("function f(){} function r(){ { let x; } f = g }"),
            ["f"]
        );
    }

    #[test]
    fn shadowed_stores_do_not_count() {
        assert!(assigned("function f(){} function r(f){ f = g }").is_empty());
        assert!(assigned("function f(){} function r(){ var f; f = g }").is_empty());
        assert!(assigned("function f(){} function r(){ if (x) { var f } f = g }").is_empty());
        assert!(assigned("function f(){} function r(){ let f; f = g }").is_empty());
        assert!(assigned("function f(){} function r(){ f = g; function f(){} }").is_empty());
        assert!(assigned("function f(){} const r = (f) => { f = g }").is_empty());
        assert!(assigned("function f(){} try {} catch (f) { f = g }").is_empty());
        assert!(assigned("function f(){} for (let f of xs) { f = g }").is_empty());
        assert!(assigned("function f(){} function r(){ f = f }").is_empty());
        assert!(assigned("function f(){ return f(); }").is_empty());
    }
}
