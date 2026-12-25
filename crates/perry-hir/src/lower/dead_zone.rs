//! Direct references to a block's `let`/`const`/`class`/`using` binding from
//! the text before its declaration (#17143).
//!
//! Control enters a block at its top and only moves forward through its
//! statement list, so a reference that is not inside a nested function and
//! stands before the declaration runs in the dead zone every time it runs, in
//! every iteration of an enclosing loop. It needs no cell and no check: it
//! lowers to the ReferenceError throw. A reference inside a nested function
//! can run after the declaration; `pre_register_forward_captured_lets` gives
//! that binding a cell.
//!
//! [`enter`] scans the list for such references and gives each binding they
//! name a placeholder local, so every name lookup sees the nearest binding
//! instead of an outer local, a function, a class or a global. Lowering the
//! declaration ends the placeholder ([`LoweringContext::end_dead_binding`]),
//! and [`leave`] replaces what was lowered against it with the throw. A list
//! without such a reference lowers as if this module did not exist.
//!
//! Placeholders are hidden while a function-like scope is lowered
//! (`enter_scope`), and while a deferred class member is. The exception is a
//! `for..in` or `for..of` head's: the scope its source is evaluated in is
//! never initialized, so a closure made there throws whenever it is called.

use std::collections::{HashMap, HashSet};

use swc_ecma_ast as ast;
use swc_ecma_visit::{noop_visit_type, Visit, VisitWith};

use super::module_tdz::DeadAccesses;
use super::LoweringContext;
use crate::ir::{Stmt, SwitchCase};
use crate::lower_decl::{collect_lexical_decl_names, direct_lexical_idents, hidden_name};
use crate::types::{LocalId, Type};

/// A binding whose declaration is not lowered yet, and its placeholder local.
#[derive(Debug, Clone)]
pub(crate) struct DeadBinding {
    id: LocalId,
    name: String,
    /// The declared identifier's offset.
    span_lo: u32,
    /// No declaration ever initializes this binding, so a nested function
    /// reads the placeholder too.
    never_initialized: bool,
}

/// One element of a statement list that shares a lexical scope.
#[derive(Clone, Copy)]
pub(crate) enum Item<'a> {
    Stmt(&'a ast::Stmt),
    /// A `switch` case's test.
    Test(&'a ast::Expr),
}

/// The placeholders one statement list registered.
pub(crate) struct DeadZone {
    names: HashMap<LocalId, String>,
    /// `pending_classes` length at entry: a class definition keeps its
    /// heritage and computed keys there.
    classes_from: usize,
}

pub(crate) fn enter<'a>(
    ctx: &mut LoweringContext,
    items: impl Iterator<Item = Item<'a>> + Clone,
) -> Option<DeadZone> {
    let mut declared: Vec<(String, u32)> = Vec::new();
    for item in items.clone() {
        if let Item::Stmt(stmt) = item {
            direct_lexical_idents(stmt, &mut declared);
        }
    }
    if declared.is_empty() {
        return None;
    }
    let mut scan = EarlyRefs {
        undeclared: declared.iter().map(|(name, _)| name.clone()).collect(),
        shadowed: Vec::new(),
        targets: false,
        functions: false,
        found: HashSet::new(),
    };
    for item in items {
        if scan.undeclared.is_empty() {
            break;
        }
        match item {
            Item::Stmt(ast::Stmt::Decl(ast::Decl::Var(decl)))
                if decl.kind != ast::VarDeclKind::Var =>
            {
                scan.declarators(&decl.decls)
            }
            Item::Stmt(ast::Stmt::Decl(ast::Decl::Using(decl))) => scan.declarators(&decl.decls),
            Item::Stmt(ast::Stmt::Decl(ast::Decl::Class(decl))) => {
                scan.undeclared.remove(decl.ident.sym.as_str());
                decl.class.visit_with(&mut scan);
            }
            Item::Stmt(stmt) => stmt.visit_with(&mut scan),
            Item::Test(test) => test.visit_with(&mut scan),
        }
    }
    register(ctx, declared, &scan.found, false)
}

/// The tests and statements of a `switch`, in text order.
pub(crate) fn case_items(cases: &[ast::SwitchCase]) -> impl Iterator<Item = Item<'_>> + Clone {
    cases.iter().flat_map(|case| {
        let test = case.test.iter().map(|test| Item::Test(test));
        test.chain(case.cons.iter().map(Item::Stmt))
    })
}

/// The same for a loop head: every name a `for (const x of xs)` or a
/// `for (const k in o)` head declares is in its dead zone in `xs` or `o`, and
/// `for (let i = n, n = 1; ..)` reads `n` in its own.
pub(crate) fn enter_loop_head(ctx: &mut LoweringContext, stmt: &ast::Stmt) -> Option<DeadZone> {
    let (decl, source) = match stmt {
        ast::Stmt::For(head) => match &head.init {
            Some(ast::VarDeclOrExpr::VarDecl(decl)) => (decl, None),
            _ => return None,
        },
        ast::Stmt::ForIn(ast::ForInStmt { left, right, .. })
        | ast::Stmt::ForOf(ast::ForOfStmt { left, right, .. }) => match left {
            ast::ForHead::VarDecl(decl) => (decl, Some(right)),
            _ => return None,
        },
        _ => return None,
    };
    if decl.kind == ast::VarDeclKind::Var {
        return None;
    }
    let mut declared: Vec<(String, u32)> = Vec::new();
    for declarator in &decl.decls {
        crate::lower_decl::collect_pat_forward_idents(&declarator.name, &mut declared);
    }
    let mut scan = EarlyRefs {
        undeclared: declared.iter().map(|(name, _)| name.clone()).collect(),
        shadowed: Vec::new(),
        targets: false,
        functions: source.is_some(),
        found: HashSet::new(),
    };
    match source {
        Some(source) => source.visit_with(&mut scan),
        None => scan.declarators(&decl.decls),
    }
    register(ctx, declared, &scan.found, source.is_some())
}

fn register(
    ctx: &mut LoweringContext,
    declared: Vec<(String, u32)>,
    found: &HashSet<String>,
    never_initialized: bool,
) -> Option<DeadZone> {
    if found.is_empty() {
        return None;
    }
    let mut names = HashMap::new();
    for (name, span_lo) in declared {
        if !found.contains(&name) {
            continue;
        }
        let id = ctx.fresh_local();
        ctx.locals.push((name.clone(), id, Type::Any));
        names.insert(id, name.clone());
        ctx.dead_bindings.push(DeadBinding {
            id,
            name,
            span_lo,
            never_initialized,
        });
    }
    Some(DeadZone {
        names,
        classes_from: ctx.pending_classes.len(),
    })
}

/// Ends the list's placeholders and turns every access to one in `lowered`
/// into the throw.
pub(crate) fn leave(ctx: &mut LoweringContext, zone: Option<DeadZone>, lowered: &mut [Stmt]) {
    if let Some(accesses) = close(ctx, zone) {
        accesses.throw_in_stmts(lowered);
    }
}

/// [`leave`] for the cases of a `switch`, which share one scope.
pub(crate) fn leave_switch(
    ctx: &mut LoweringContext,
    zone: Option<DeadZone>,
    cases: &mut [SwitchCase],
) {
    if let Some(accesses) = close(ctx, zone) {
        for case in cases {
            if let Some(test) = &mut case.test {
                accesses.throw_in_expr(test);
            }
            accesses.throw_in_stmts(&mut case.body);
        }
    }
}

fn close(ctx: &mut LoweringContext, zone: Option<DeadZone>) -> Option<DeadAccesses> {
    let zone = zone?;
    ctx.dead_bindings
        .retain(|dead| !zone.names.contains_key(&dead.id));
    for id in zone.names.keys() {
        if let Some(index) = ctx.locals.iter().rposition(|entry| entry.1 == *id) {
            ctx.locals.remove(index);
        }
    }
    let accesses = DeadAccesses::new(zone.names);
    let from = zone.classes_from.min(ctx.pending_classes.len());
    for class in &mut ctx.pending_classes[from..] {
        accesses.throw_in_class(class);
    }
    Some(accesses)
}

/// A class statement's name leaves name resolution before the class is
/// lowered, so the class body sees its own inner binding.
pub(crate) fn before_statement(ctx: &mut LoweringContext, stmt: &ast::Stmt) {
    if let ast::Stmt::Decl(ast::Decl::Class(decl)) = stmt {
        ctx.end_dead_binding(decl.ident.span.lo.0);
    }
}

/// A lexical declaration that binds no local (a `require` of a native module)
/// still ends its dead zone.
pub(crate) fn after_statement(ctx: &mut LoweringContext, stmt: &ast::Stmt) {
    if ctx.dead_bindings.is_empty() || !matches!(stmt, ast::Stmt::Decl(_)) {
        return;
    }
    let mut declared = Vec::new();
    direct_lexical_idents(stmt, &mut declared);
    for (_, span_lo) in declared {
        ctx.end_dead_binding(span_lo);
    }
}

/// The placeholder `expr` reads before it does anything else. The whole
/// expression throws there, so none of its by-name special cases apply. An
/// enclosing `with` object can bind the name instead, so inside one the
/// ordinary lowering asks it first.
pub(crate) fn first_read(ctx: &LoweringContext, expr: &ast::Expr) -> Option<LocalId> {
    if ctx.dead_bindings.is_empty() {
        return None;
    }
    let name = first_ident(expr)?.sym.as_str();
    ctx.dead_binding_named(name)
        .filter(|_| ctx.active_with_envs_for_ident(name).is_empty())
}

/// The identifier `expr` reads before it does anything else: `y`, and that of
/// `y.p`, `y(..)`, `new y(..)` and longer chains on it.
pub(crate) fn first_ident(expr: &ast::Expr) -> Option<&ast::Ident> {
    let mut expr = expr;
    loop {
        expr = match expr {
            ast::Expr::Ident(ident) => return Some(ident),
            ast::Expr::Paren(e) => &e.expr,
            ast::Expr::TsAs(e) => &e.expr,
            ast::Expr::TsNonNull(e) => &e.expr,
            ast::Expr::TsSatisfies(e) => &e.expr,
            ast::Expr::TsTypeAssertion(e) => &e.expr,
            ast::Expr::TsConstAssertion(e) => &e.expr,
            ast::Expr::Member(e) => &e.obj,
            ast::Expr::New(e) => &e.callee,
            ast::Expr::TaggedTpl(e) => &e.tag,
            ast::Expr::Call(ast::CallExpr {
                callee: ast::Callee::Expr(callee),
                ..
            }) => callee,
            ast::Expr::OptChain(chain) => match &*chain.base {
                ast::OptChainBase::Member(e) => &e.obj,
                ast::OptChainBase::Call(e) => &e.callee,
            },
            _ => return None,
        }
    }
}

impl LoweringContext {
    /// Is `name` a binding in its dead zone here?
    pub(crate) fn dead_binding_named(&self, name: &str) -> Option<LocalId> {
        let id = self.lookup_local(name)?;
        (self.dead_bindings.iter().any(|dead| dead.id == id)
            && self.resolve_class_inner_binding(name).is_none()
            && self.resolve_class_self_binding(name).is_none())
        .then_some(id)
    }

    /// The declaration of the identifier at `span_lo` is lowered: later
    /// references see the binding it made.
    pub(crate) fn end_dead_binding(&mut self, span_lo: u32) {
        if let Some(index) = self
            .dead_bindings
            .iter()
            .position(|dead| dead.span_lo == span_lo)
        {
            let dead = self.dead_bindings.remove(index);
            self.rename_binding(dead.id, &dead.name, hidden_name(&dead.name));
        }
    }

    /// Does a closure made before the declaration hold this placeholder's
    /// binding in a cell?
    pub(crate) fn dead_binding_has_cell(&self, id: LocalId) -> bool {
        self.dead_bindings
            .iter()
            .any(|dead| dead.id == id && self.lexical_forward_decls.contains_key(&dead.span_lo))
    }

    /// The local a forward-captured declaration at `span_lo` initializes.
    pub(crate) fn take_forward_decl(&mut self, span_lo: u32) -> Option<LocalId> {
        self.end_dead_binding(span_lo);
        self.lexical_forward_decls.remove(&span_lo)
    }

    /// Takes every placeholder out of name resolution, for code that does not
    /// run where it stands.
    pub(crate) fn hide_dead_bindings(&mut self) -> Vec<DeadBinding> {
        let hidden = std::mem::take(&mut self.dead_bindings);
        for dead in &hidden {
            self.rename_binding(dead.id, &dead.name, hidden_name(&dead.name));
        }
        hidden
    }

    /// [`Self::hide_dead_bindings`] at the entry of a nested function.
    pub(crate) fn hide_dead_bindings_in_function(&mut self) -> Vec<DeadBinding> {
        let (kept, hidden) = std::mem::take(&mut self.dead_bindings)
            .into_iter()
            .partition(|dead| dead.never_initialized);
        self.dead_bindings = hidden;
        let hidden = self.hide_dead_bindings();
        self.dead_bindings = kept;
        hidden
    }

    pub(crate) fn restore_dead_bindings(&mut self, hidden: Vec<DeadBinding>) {
        for dead in &hidden {
            self.rename_binding(dead.id, &hidden_name(&dead.name), dead.name.clone());
        }
        self.dead_bindings.extend(hidden);
    }

    pub(crate) fn rename_binding(&mut self, id: LocalId, from: &str, to: String) {
        let position = self
            .locals
            .iter_named(from)
            .find(|(_, entry)| entry.1 == id)
            .map(|(position, _)| position);
        if let Some(position) = position {
            self.locals.rename_at(position, to);
        }
    }
}

/// Collects the names of `undeclared` that are referenced outside any nested
/// function, or also inside one when `functions` is set. Over-approximating
/// costs one unused placeholder.
struct EarlyRefs {
    undeclared: HashSet<String>,
    /// The names each enclosing nested scope declares, innermost last.
    shadowed: Vec<HashSet<String>>,
    /// Inside an assignment pattern, whose leaves are references; a binding
    /// pattern's leaves are declarations.
    targets: bool,
    functions: bool,
    found: HashSet<String>,
}

impl EarlyRefs {
    /// Declarators of the scanned list itself, each leaf declared after the
    /// defaults and computed keys evaluated before it.
    fn declarators(&mut self, decls: &[ast::VarDeclarator]) {
        for decl in decls {
            decl.init.visit_with(self);
            self.declare(&decl.name);
        }
    }

    fn declare(&mut self, pat: &ast::Pat) {
        match pat {
            ast::Pat::Ident(ident) => {
                self.undeclared.remove(ident.id.sym.as_str());
            }
            ast::Pat::Array(array) => {
                for element in array.elems.iter().flatten() {
                    self.declare(element);
                }
            }
            ast::Pat::Object(object) => {
                for prop in &object.props {
                    match prop {
                        ast::ObjectPatProp::KeyValue(prop) => {
                            prop.key.visit_with(self);
                            self.declare(&prop.value);
                        }
                        ast::ObjectPatProp::Assign(prop) => {
                            prop.value.visit_with(self);
                            self.undeclared.remove(prop.key.sym.as_str());
                        }
                        ast::ObjectPatProp::Rest(rest) => self.declare(&rest.arg),
                    }
                }
            }
            ast::Pat::Assign(assign) => {
                assign.right.visit_with(self);
                self.declare(&assign.left);
            }
            ast::Pat::Rest(rest) => self.declare(&rest.arg),
            _ => {}
        }
    }

    fn scoped(&mut self, names: HashSet<String>, visit: impl FnOnce(&mut Self)) {
        self.shadowed.push(names);
        visit(self);
        self.shadowed.pop();
    }

    fn with_targets(&mut self, targets: bool, visit: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.targets, targets);
        visit(self);
        self.targets = outer;
    }
}

fn head_names(decl: &ast::VarDecl) -> HashSet<String> {
    let mut idents = Vec::new();
    if decl.kind != ast::VarDeclKind::Var {
        for declarator in &decl.decls {
            crate::lower_decl::collect_pat_forward_idents(&declarator.name, &mut idents);
        }
    }
    idents.into_iter().map(|(name, _)| name).collect()
}

fn for_head_names(head: &ast::ForHead) -> HashSet<String> {
    match head {
        ast::ForHead::VarDecl(decl) => head_names(decl),
        _ => HashSet::new(),
    }
}

impl Visit for EarlyRefs {
    noop_visit_type!();

    fn visit_ident(&mut self, ident: &ast::Ident) {
        let name = ident.sym.as_str();
        if self.undeclared.contains(name) && !self.shadowed.iter().any(|s| s.contains(name)) {
            self.found.insert(name.to_string());
        }
    }

    fn visit_binding_ident(&mut self, ident: &ast::BindingIdent) {
        if self.targets {
            self.visit_ident(&ident.id);
        }
    }

    fn visit_expr(&mut self, expr: &ast::Expr) {
        self.with_targets(false, |s| expr.visit_children_with(s));
    }

    fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
        self.with_targets(true, |s| assign.left.visit_with(s));
        assign.right.visit_with(self);
    }

    fn visit_for_head(&mut self, head: &ast::ForHead) {
        let targets = matches!(head, ast::ForHead::Pat(_));
        self.with_targets(targets, |s| head.visit_children_with(s));
    }

    fn visit_block_stmt(&mut self, block: &ast::BlockStmt) {
        let mut names = HashSet::new();
        collect_lexical_decl_names(&block.stmts, &mut names);
        self.scoped(names, |s| block.visit_children_with(s));
    }

    fn visit_switch_stmt(&mut self, switch: &ast::SwitchStmt) {
        switch.discriminant.visit_with(self);
        let mut names = HashSet::new();
        for case in &switch.cases {
            collect_lexical_decl_names(&case.cons, &mut names);
        }
        self.scoped(names, |s| switch.cases.visit_with(s));
    }

    fn visit_for_stmt(&mut self, stmt: &ast::ForStmt) {
        let names = match &stmt.init {
            Some(ast::VarDeclOrExpr::VarDecl(decl)) => head_names(decl),
            _ => HashSet::new(),
        };
        self.scoped(names, |s| stmt.visit_children_with(s));
    }

    fn visit_for_in_stmt(&mut self, stmt: &ast::ForInStmt) {
        self.scoped(for_head_names(&stmt.left), |s| stmt.visit_children_with(s));
    }

    fn visit_for_of_stmt(&mut self, stmt: &ast::ForOfStmt) {
        self.scoped(for_head_names(&stmt.left), |s| stmt.visit_children_with(s));
    }

    fn visit_catch_clause(&mut self, clause: &ast::CatchClause) {
        let mut idents = Vec::new();
        if let Some(param) = &clause.param {
            crate::lower_decl::collect_pat_forward_idents(param, &mut idents);
        }
        let names = idents.into_iter().map(|(name, _)| name).collect();
        self.scoped(names, |s| clause.visit_children_with(s));
    }

    fn visit_labeled_stmt(&mut self, stmt: &ast::LabeledStmt) {
        stmt.body.visit_with(self);
    }
    fn visit_break_stmt(&mut self, _: &ast::BreakStmt) {}
    fn visit_continue_stmt(&mut self, _: &ast::ContinueStmt) {}

    // Nested functions, and the class members that run later. A class's
    // heritage, decorators, computed keys and static fields run in place.
    fn visit_fn_decl(&mut self, decl: &ast::FnDecl) {
        decl.function.visit_with(self);
    }
    fn visit_fn_expr(&mut self, expr: &ast::FnExpr) {
        expr.function.visit_with(self);
    }
    fn visit_function(&mut self, function: &ast::Function) {
        if self.functions {
            self.with_targets(false, |s| function.visit_children_with(s));
        }
    }
    fn visit_arrow_expr(&mut self, arrow: &ast::ArrowExpr) {
        if self.functions {
            self.with_targets(false, |s| arrow.visit_children_with(s));
        }
    }
    fn visit_class_method(&mut self, method: &ast::ClassMethod) {
        method.key.visit_with(self);
        method.function.decorators.visit_with(self);
    }
    fn visit_private_method(&mut self, method: &ast::PrivateMethod) {
        method.function.decorators.visit_with(self);
    }
    fn visit_constructor(&mut self, _: &ast::Constructor) {}
    fn visit_static_block(&mut self, _: &ast::StaticBlock) {}
    fn visit_class_prop(&mut self, prop: &ast::ClassProp) {
        prop.decorators.visit_with(self);
        prop.key.visit_with(self);
        if prop.is_static {
            prop.value.visit_with(self);
        }
    }
    fn visit_private_prop(&mut self, prop: &ast::PrivateProp) {
        prop.decorators.visit_with(self);
        if prop.is_static {
            prop.value.visit_with(self);
        }
    }
    fn visit_class_decl(&mut self, decl: &ast::ClassDecl) {
        decl.class.visit_with(self);
    }
    fn visit_class_expr(&mut self, expr: &ast::ClassExpr) {
        let names = expr.ident.iter().map(|i| i.sym.to_string()).collect();
        self.scoped(names, |s| expr.class.visit_with(s));
    }
}

#[cfg(test)]
#[path = "dead_zone_tests.rs"]
mod tests;
