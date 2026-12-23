//! Class members that name a `let` or `const` declared after the class.
//!
//! A class captures the bindings around it by value (`class_captures`): each
//! member starts from what the class environment holds then. That is right once
//! the declaration has run. A member that starts earlier copies a value that
//! does not exist yet, keeps it in every closure it makes, and misses the
//! dead-zone error:
//!
//! ```js
//! class K { m = () => s }  const k = new K();  const s = 1;  k.m() // 1
//! ```
//!
//! Closures share such a binding through its cell, so the class is given one to
//! ask. The statement list starts with
//!
//! ```js
//! const F = { v0: undefined, g0: () => s };
//! ```
//!
//! its declaration is followed by `F.v0 = s`, and the class members read
//! `F.v0 ?? F.g0()`: the value once it exists, and before that (or for
//! `undefined` and `null`) the closure, which throws in the dead zone. A
//! binding that is assigned anywhere gets an accessor pair instead.
//!
//! Only a binding a member can reach early pays for this. [`List::reached_early`] follows the
//! names the class can be reached by from its definition to the declaration; a
//! class that is only defined there, the usual shape of a module, is untouched.
//! A `switch` shares its scope between cases and is not covered.

use std::collections::{HashMap, HashSet};

use swc_common::{Globals, Mark, Span, Spanned, SyntaxContext, DUMMY_SP, GLOBALS};
use swc_ecma_ast as ast;
use swc_ecma_visit::{
    noop_visit_mut_type, noop_visit_type, Visit, VisitMut, VisitMutWith, VisitWith,
};

/// The rewritten module, or `None` when no class needs it.
pub(super) fn rewrite(module: &ast::Module) -> Option<ast::Module> {
    // By name first: nearly every module stops here, without a clone.
    let mut gate = Gate { found: false };
    module.visit_with(&mut gate);
    if !gate.found {
        return None;
    }
    GLOBALS.set(&Globals::new(), || {
        let mut module = resolved(module);
        let mut lists = Lists {
            changed: false,
            count: 0,
        };
        module.visit_mut_with(&mut lists);
        if !lists.changed {
            return None;
        }
        // Lowering resolves names itself.
        module.visit_mut_with(&mut ClearContexts);
        Some(module)
    })
}

/// A clone whose identifiers carry the scope that binds them.
fn resolved(module: &ast::Module) -> ast::Module {
    let mut module = module.clone();
    module.visit_mut_with(&mut swc_ecma_transforms_base::resolver(
        Mark::new(),
        Mark::new(),
        true,
    ));
    module
}

/// One `let` or `const` to share.
struct Target {
    id: ast::Id,
    /// The statement that declares it.
    index: usize,
    /// Assigned nowhere, so the value can be kept beside the closure.
    cached: bool,
}

struct Gate {
    found: bool,
}

impl Gate {
    fn list(&mut self, stmts: &[ast::Stmt]) {
        self.found = self.found || !targets(stmts).is_empty();
        if !self.found {
            stmts.visit_children_with(self);
        }
    }
}

impl Visit for Gate {
    noop_visit_type!();
    fn visit_function_body(&mut self, body: &ast::FunctionBody) {
        self.list(&body.stmts);
    }
    fn visit_block_stmt(&mut self, block: &ast::BlockStmt) {
        self.list(&block.stmts);
    }
}

struct Lists {
    changed: bool,
    count: usize,
}

impl Lists {
    fn list(&mut self, stmts: &mut Vec<ast::Stmt>) {
        let targets = targets(stmts);
        if !targets.is_empty() {
            self.changed = true;
            let name = format!("__perry_forward_{}", self.count);
            self.count += 1;
            share(stmts, &targets, &name);
        }
        stmts.visit_mut_children_with(self);
    }
}

impl VisitMut for Lists {
    noop_visit_mut_type!();
    fn visit_mut_function_body(&mut self, body: &mut ast::FunctionBody) {
        self.list(&mut body.stmts);
    }
    fn visit_mut_block_stmt(&mut self, block: &mut ast::BlockStmt) {
        self.list(&mut block.stmts);
    }
}

struct ClearContexts;

impl VisitMut for ClearContexts {
    fn visit_mut_syntax_context(&mut self, context: &mut SyntaxContext) {
        *context = SyntaxContext::empty();
    }
}

// ---- which bindings ---------------------------------------------------------

/// The lexical bindings of `stmts` that a class member can name before their
/// declaration has run.
fn targets(stmts: &[ast::Stmt]) -> Vec<Target> {
    let mut declared: Vec<(ast::Id, usize)> = Vec::new();
    for (index, stmt) in stmts.iter().enumerate() {
        if let ast::Stmt::Decl(ast::Decl::Var(decl)) = stmt {
            if decl.kind != ast::VarDeclKind::Var && !decl.declare {
                for declarator in &decl.decls {
                    pattern_ids(&declarator.name, &mut |id| declared.push((id, index)));
                }
            }
        }
    }
    if declared.is_empty() || !stmts.iter().any(contains_class) {
        return Vec::new();
    }
    let list = List::of(stmts);
    if list.facts.iter().any(|f| f.opaque) {
        return Vec::new();
    }
    declared
        .into_iter()
        .filter(|(id, index)| list.reached_early(id, *index))
        .map(|(id, index)| Target {
            cached: !list.facts.iter().any(|f| f.assigned.contains(&id)),
            id,
            index,
        })
        .collect()
}

fn is_function(stmt: &ast::Stmt) -> bool {
    matches!(stmt, ast::Stmt::Decl(ast::Decl::Fn(_)))
}

struct List {
    facts: Vec<Facts>,
    /// The function declarations, which exist from the start.
    hoisted: Vec<bool>,
    /// The statements that name an identifier, and those whose class members
    /// do.
    mentions: HashMap<ast::Id, Vec<usize>>,
    member_mentions: HashMap<ast::Id, Vec<usize>>,
}

/// The names a class, an instance or a maker of one is held by, and the
/// statements that name one of them.
struct Holders<'a> {
    list: &'a List,
    names: HashSet<&'a ast::Id>,
    held: Vec<bool>,
}

impl<'a> Holders<'a> {
    fn add(&mut self, names: impl IntoIterator<Item = &'a ast::Id>) {
        let mut work: Vec<&ast::Id> = names.into_iter().collect();
        while let Some(name) = work.pop() {
            if !self.names.insert(name) {
                continue;
            }
            for &k in self.list.mentions.get(name).into_iter().flatten() {
                if !std::mem::replace(&mut self.held[k], true) && self.list.hoisted[k] {
                    work.extend(&self.list.facts[k].declares);
                }
            }
        }
    }
}

impl List {
    fn of(stmts: &[ast::Stmt]) -> Self {
        let accessors = stmts.iter().any(contains_accessor);
        let facts: Vec<Facts> = stmts.iter().map(|s| Facts::of(s, accessors)).collect();
        let index = |ids: fn(&Facts) -> &HashSet<ast::Id>| {
            let mut by_name: HashMap<ast::Id, Vec<usize>> = HashMap::new();
            for (k, f) in facts.iter().enumerate() {
                for id in ids(f) {
                    by_name.entry(id.clone()).or_default().push(k);
                }
            }
            by_name
        };
        List {
            mentions: index(|f| &f.idents),
            member_mentions: index(|f| &f.member_refs),
            hoisted: stmts.iter().map(is_function).collect(),
            facts,
        }
    }

    /// Can a class member that names `id` run before statement `index` ends?
    fn reached_early(&self, id: &ast::Id, index: usize) -> bool {
        let Some(classes) = self.member_mentions.get(id) else {
            return false;
        };
        if !classes.iter().any(|&k| k <= index || self.hoisted[k]) {
            return false;
        }
        let mut holders = Holders {
            list: self,
            names: HashSet::new(),
            held: vec![false; self.facts.len()],
        };
        for &k in classes.iter().filter(|&&k| self.hoisted[k]) {
            holders.add(&self.facts[k].declares);
        }
        // Something outside the list may hold it, so any call may run a member.
        let mut escaped = false;
        for (k, f) in self.facts.iter().enumerate().take(index + 1) {
            if self.hoisted[k] {
                continue;
            }
            let names = f.member_refs.contains(id);
            let held = holders.held[k];
            if names && (f.static_refs.contains(id) || f.runs) {
                return true;
            }
            if names && f.static_runs {
                // The class exists while its static initializers run. A call
                // there that cannot reach it (`static cache = new Map()`)
                // cannot run a member.
                holders.add(f.declares.iter().chain(&f.class_names));
                if f.static_this || f.static_idents.iter().any(|i| holders.names.contains(i)) {
                    return true;
                }
            }
            if (held || escaped) && (f.runs || f.heritage_runs || f.static_runs) {
                return true;
            }
            if f.accessed.iter().any(|i| holders.names.contains(i)) {
                return true;
            }
            if held || names {
                escaped |= f.declares.is_empty();
                holders.add(f.declares.iter().chain(&f.assigned));
            }
        }
        false
    }
}

/// What the rule needs to know about one statement.
#[derive(Default)]
struct Facts {
    /// Every identifier, nested code included.
    idents: HashSet<ast::Id>,
    /// Those that class members name: code that runs on a later call, and
    /// static initializers.
    member_refs: HashSet<ast::Id>,
    /// Those that static initializers name directly.
    static_refs: HashSet<ast::Id>,
    /// Everything static initializers name, nested code included.
    static_idents: HashSet<ast::Id>,
    static_this: bool,
    static_runs: bool,
    declares: HashSet<ast::Id>,
    /// The inner names of the classes it defines.
    class_names: HashSet<ast::Id>,
    assigned: HashSet<ast::Id>,
    /// Calls, constructs, iterates or suspends when the statement runs.
    runs: bool,
    /// The names whose properties it reads or stores, when the list has an
    /// accessor for that to run.
    accessed: HashSet<ast::Id>,
    /// Like `runs`, in the `extends` clause or a computed key of a class, which
    /// is evaluated before the class exists.
    heritage_runs: bool,
    /// A direct `eval` or a JSX name: the members cannot be rewritten.
    opaque: bool,
}

impl Facts {
    fn of(stmt: &ast::Stmt, accessors: bool) -> Self {
        let mut scan = FactScan {
            facts: Facts::default(),
            accessors,
            deferred: false,
            member: false,
            statics: false,
            in_static: false,
            heritage: false,
            target: false,
        };
        match stmt {
            ast::Stmt::Decl(ast::Decl::Class(decl)) => {
                scan.facts.declares.insert(decl.ident.to_id());
            }
            ast::Stmt::Decl(ast::Decl::Fn(decl)) => {
                scan.facts.declares.insert(decl.ident.to_id());
            }
            ast::Stmt::Decl(ast::Decl::Var(decl)) => {
                for declarator in &decl.decls {
                    pattern_ids(&declarator.name, &mut |id| {
                        scan.facts.declares.insert(id);
                    });
                }
            }
            _ => {}
        }
        stmt.visit_with(&mut scan);
        scan.facts
    }
}

struct FactScan {
    facts: Facts,
    accessors: bool,
    /// Inside a function that a later call runs.
    deferred: bool,
    member: bool,
    /// In a static initializer, outside any function of it.
    statics: bool,
    /// Anywhere in one.
    in_static: bool,
    heritage: bool,
    /// Inside an assignment target.
    target: bool,
}

impl FactScan {
    fn runs(&mut self) {
        if self.deferred {
        } else if self.statics {
            self.facts.static_runs = true;
        } else if self.heritage {
            self.facts.heritage_runs = true;
        } else {
            self.facts.runs = true;
        }
    }

    /// A property of `object` is read or stored.
    fn access(&mut self, object: &ast::Expr) {
        if !self.accessors || self.deferred {
        } else if self.statics {
            self.facts.static_runs = true;
        } else if let Some(ident) = plain_ident(object) {
            self.facts.accessed.insert(ident.to_id());
        }
    }

    /// `visit` with the flags of a function body, or of a class member.
    fn body(&mut self, member: bool, visit: impl FnOnce(&mut Self)) {
        let outer = (
            self.deferred,
            self.member,
            self.statics,
            self.heritage,
            self.target,
        );
        self.deferred = true;
        self.member |= member;
        self.statics = false;
        self.heritage = false;
        self.target = false;
        visit(self);
        (
            self.deferred,
            self.member,
            self.statics,
            self.heritage,
            self.target,
        ) = outer;
    }

    fn static_code(&mut self, visit: impl FnOnce(&mut Self)) {
        let outer = (self.member, self.statics, self.in_static, self.heritage);
        self.member = true;
        self.statics = !self.deferred;
        self.in_static = true;
        self.heritage = false;
        visit(self);
        (self.member, self.statics, self.in_static, self.heritage) = outer;
    }

    fn definition(&mut self, visit: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.heritage, true);
        visit(self);
        self.heritage = outer;
    }

    fn targets(&mut self, target: bool, visit: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.target, target);
        visit(self);
        self.target = outer;
    }
}

impl Visit for FactScan {
    noop_visit_type!();

    fn visit_ident(&mut self, ident: &ast::Ident) {
        let id = ident.to_id();
        if self.member {
            self.facts.member_refs.insert(id.clone());
        }
        if self.statics {
            self.facts.static_refs.insert(id.clone());
        }
        if self.in_static {
            self.facts.static_idents.insert(id.clone());
        }
        if self.target {
            self.facts.assigned.insert(id.clone());
        }
        self.facts.idents.insert(id);
    }
    fn visit_this_expr(&mut self, _: &ast::ThisExpr) {
        self.facts.static_this |= self.in_static;
    }
    fn visit_class_expr(&mut self, class: &ast::ClassExpr) {
        if let Some(name) = &class.ident {
            self.facts.class_names.insert(name.to_id());
        }
        class.class.visit_with(self);
    }

    fn visit_expr(&mut self, expr: &ast::Expr) {
        self.targets(false, |s| expr.visit_children_with(s));
    }
    fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
        self.targets(true, |s| assign.left.visit_with(s));
        assign.right.visit_with(self);
    }
    fn visit_update_expr(&mut self, update: &ast::UpdateExpr) {
        if let Some(ident) = plain_ident(&update.arg) {
            self.facts.assigned.insert(ident.to_id());
        }
        update.visit_children_with(self);
    }
    fn visit_for_head(&mut self, head: &ast::ForHead) {
        let target = matches!(head, ast::ForHead::Pat(_));
        self.targets(target, |s| head.visit_children_with(s));
    }

    fn visit_member_expr(&mut self, member: &ast::MemberExpr) {
        self.access(&member.obj);
        member.visit_children_with(self);
    }
    fn visit_var_declarator(&mut self, declarator: &ast::VarDeclarator) {
        if let (ast::Pat::Object(_), Some(init)) = (&declarator.name, &declarator.init) {
            self.access(init);
        }
        declarator.visit_children_with(self);
    }
    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        if let ast::Callee::Expr(callee) = &call.callee {
            self.facts.opaque |= matches!(&**callee, ast::Expr::Ident(i) if i.sym == *"eval");
        }
        self.runs();
        call.visit_children_with(self);
    }
    fn visit_opt_call(&mut self, call: &ast::OptCall) {
        self.runs();
        call.visit_children_with(self);
    }
    fn visit_new_expr(&mut self, new: &ast::NewExpr) {
        self.runs();
        new.visit_children_with(self);
    }
    fn visit_tagged_tpl(&mut self, tpl: &ast::TaggedTpl) {
        self.runs();
        tpl.visit_children_with(self);
    }
    fn visit_for_of_stmt(&mut self, stmt: &ast::ForOfStmt) {
        self.runs();
        stmt.visit_children_with(self);
    }
    fn visit_spread_element(&mut self, spread: &ast::SpreadElement) {
        self.runs();
        spread.visit_children_with(self);
    }
    fn visit_await_expr(&mut self, expr: &ast::AwaitExpr) {
        self.runs();
        expr.visit_children_with(self);
    }
    fn visit_yield_expr(&mut self, expr: &ast::YieldExpr) {
        self.runs();
        expr.visit_children_with(self);
    }
    fn visit_jsx_element_name(&mut self, name: &ast::JSXElementName) {
        self.facts.opaque |= self.member;
        name.visit_children_with(self);
    }

    fn visit_function(&mut self, function: &ast::Function) {
        self.body(false, |s| function.visit_children_with(s));
    }
    fn visit_arrow_expr(&mut self, arrow: &ast::ArrowExpr) {
        self.body(false, |s| arrow.visit_children_with(s));
    }
    fn visit_class(&mut self, class: &ast::Class) {
        if !class.decorators.is_empty() {
            self.runs();
        }
        class.decorators.visit_with(self);
        self.definition(|s| class.super_class.visit_with(s));
        for member in &class.body {
            if member_decorated(member) {
                self.runs();
            }
            match member {
                ast::ClassMember::Constructor(ctor) => self.body(true, |s| {
                    ctor.params.visit_with(s);
                    ctor.body.visit_with(s);
                }),
                ast::ClassMember::Method(method) => {
                    self.definition(|s| method.key.visit_with(s));
                    self.body(true, |s| method.function.visit_children_with(s));
                }
                ast::ClassMember::PrivateMethod(method) => {
                    self.body(true, |s| method.function.visit_children_with(s));
                }
                ast::ClassMember::ClassProp(prop) => {
                    self.definition(|s| prop.key.visit_with(s));
                    if prop.is_static {
                        self.static_code(|s| prop.value.visit_with(s));
                    } else {
                        self.body(true, |s| prop.value.visit_with(s));
                    }
                }
                ast::ClassMember::PrivateProp(prop) if prop.is_static => {
                    self.static_code(|s| prop.value.visit_with(s));
                }
                ast::ClassMember::PrivateProp(prop) => {
                    self.body(true, |s| prop.value.visit_with(s));
                }
                ast::ClassMember::AutoAccessor(prop) => {
                    self.body(true, |s| prop.value.visit_with(s));
                }
                ast::ClassMember::StaticBlock(block) => {
                    self.static_code(|s| block.body.visit_with(s));
                }
                _ => {}
            }
        }
    }
}

fn member_decorated(member: &ast::ClassMember) -> bool {
    match member {
        ast::ClassMember::Method(m) => !m.function.decorators.is_empty(),
        ast::ClassMember::PrivateMethod(m) => !m.function.decorators.is_empty(),
        ast::ClassMember::ClassProp(p) => !p.decorators.is_empty(),
        ast::ClassMember::PrivateProp(p) => !p.decorators.is_empty(),
        ast::ClassMember::AutoAccessor(p) => !p.decorators.is_empty(),
        _ => false,
    }
}

fn contains_accessor(stmt: &ast::Stmt) -> bool {
    struct Find(bool);
    impl Visit for Find {
        noop_visit_type!();
        fn visit_method_kind(&mut self, kind: &ast::MethodKind) {
            self.0 |= *kind != ast::MethodKind::Method;
        }
        fn visit_getter_prop(&mut self, _: &ast::GetterProp) {
            self.0 = true;
        }
        fn visit_setter_prop(&mut self, _: &ast::SetterProp) {
            self.0 = true;
        }
    }
    let mut find = Find(false);
    stmt.visit_with(&mut find);
    find.0
}

fn contains_class(stmt: &ast::Stmt) -> bool {
    struct Find(bool);
    impl Visit for Find {
        noop_visit_type!();
        fn visit_class(&mut self, _: &ast::Class) {
            self.0 = true;
        }
        fn visit_stmt(&mut self, stmt: &ast::Stmt) {
            if !self.0 {
                stmt.visit_children_with(self);
            }
        }
    }
    let mut find = Find(false);
    stmt.visit_with(&mut find);
    find.0
}

fn pattern_ids(pat: &ast::Pat, found: &mut dyn FnMut(ast::Id)) {
    match pat {
        ast::Pat::Ident(ident) => found(ident.id.to_id()),
        ast::Pat::Array(array) => {
            for element in array.elems.iter().flatten() {
                pattern_ids(element, found);
            }
        }
        ast::Pat::Object(object) => {
            for prop in &object.props {
                match prop {
                    ast::ObjectPatProp::KeyValue(prop) => pattern_ids(&prop.value, found),
                    ast::ObjectPatProp::Assign(prop) => found(prop.key.id.to_id()),
                    ast::ObjectPatProp::Rest(rest) => pattern_ids(&rest.arg, found),
                }
            }
        }
        ast::Pat::Assign(assign) => pattern_ids(&assign.left, found),
        ast::Pat::Rest(rest) => pattern_ids(&rest.arg, found),
        ast::Pat::Invalid(_) | ast::Pat::Expr(_) => {}
    }
}

/// `x` behind parentheses and casts, which an assignment sees through.
fn plain_ident(expr: &ast::Expr) -> Option<&ast::Ident> {
    match expr {
        ast::Expr::Ident(ident) => Some(ident),
        ast::Expr::Paren(e) => plain_ident(&e.expr),
        ast::Expr::TsAs(e) => plain_ident(&e.expr),
        ast::Expr::TsNonNull(e) => plain_ident(&e.expr),
        ast::Expr::TsSatisfies(e) => plain_ident(&e.expr),
        ast::Expr::TsTypeAssertion(e) => plain_ident(&e.expr),
        _ => None,
    }
}

// ---- the rewrite ------------------------------------------------------------

fn share(stmts: &mut Vec<ast::Stmt>, targets: &[Target], name: &str) {
    // The declared name's offset is the key lowering keeps a binding under, so
    // it must be one no other binding of the list has.
    let at = Span::new(stmts[0].span().lo, stmts[0].span().lo);
    let object = ast::Ident::new(name.into(), at, SyntaxContext::empty());
    let mut members = Members {
        object: &object,
        targets,
        member: false,
    };
    let last = targets.iter().map(|t| t.index).max().unwrap_or(0);
    for (k, stmt) in stmts.iter_mut().enumerate() {
        if k <= last || is_function(stmt) {
            stmt.visit_mut_with(&mut members);
        }
    }
    let props = targets
        .iter()
        .enumerate()
        .flat_map(|(n, target)| object_props(n, target))
        .map(|prop| ast::PropOrSpread::Prop(Box::new(prop)))
        .collect();
    let holder = ast::Stmt::Decl(ast::Decl::Var(Box::new(ast::VarDecl {
        span: at,
        ctxt: SyntaxContext::empty(),
        kind: ast::VarDeclKind::Const,
        declare: false,
        decls: vec![ast::VarDeclarator {
            span: at,
            name: ast::Pat::Ident(object.clone().into()),
            init: Some(Box::new(ast::Expr::Object(ast::ObjectLit {
                span: at,
                props,
            }))),
            definite: false,
        }],
    })));
    let directives = stmts.iter().take_while(|s| is_directive(s)).count();
    let mut out = Vec::with_capacity(stmts.len() + targets.len() + 1);
    for (k, stmt) in std::mem::take(stmts).into_iter().enumerate() {
        if k == directives {
            out.push(holder.clone());
        }
        out.push(stmt);
        for (n, target) in targets.iter().enumerate() {
            if target.cached && target.index == k {
                out.push(keep_value(&object, n, target));
            }
        }
    }
    *stmts = out;
}

fn is_directive(stmt: &ast::Stmt) -> bool {
    matches!(stmt, ast::Stmt::Expr(e) if matches!(&*e.expr, ast::Expr::Lit(ast::Lit::Str(_))))
}

fn key(prefix: &str, n: usize) -> ast::IdentName {
    ast::IdentName::new(format!("{prefix}{n}").into(), DUMMY_SP)
}

fn ident(id: &ast::Id) -> Box<ast::Expr> {
    Box::new(ast::Expr::Ident(ast::Ident::new(
        id.0.clone(),
        DUMMY_SP,
        id.1,
    )))
}

fn function(params: Vec<ast::Pat>, stmt: ast::Stmt) -> Box<ast::Function> {
    let param = |pat| ast::Param {
        span: DUMMY_SP,
        decorators: Vec::new(),
        pat,
    };
    Box::new(ast::Function {
        params: params.into_iter().map(param).collect(),
        body: Some(ast::FunctionBody {
            span: DUMMY_SP,
            stmts: vec![stmt],
        }),
        ..Default::default()
    })
}

fn assign(left: ast::SimpleAssignTarget, right: Box<ast::Expr>) -> ast::Stmt {
    ast::Stmt::Expr(ast::ExprStmt {
        span: DUMMY_SP,
        expr: Box::new(ast::Expr::Assign(ast::AssignExpr {
            span: DUMMY_SP,
            op: ast::AssignOp::Assign,
            left: ast::AssignTarget::Simple(left),
            right,
        })),
    })
}

/// `v: undefined, g: () => s`, or `get v() { return s }, set v(x) { s = x }`.
fn object_props(n: usize, target: &Target) -> Vec<ast::Prop> {
    if target.cached {
        let undefined = ast::Expr::Unary(ast::UnaryExpr {
            span: DUMMY_SP,
            op: ast::UnaryOp::Void,
            arg: Box::new(ast::Expr::Lit(ast::Lit::Num(0.0.into()))),
        });
        // Typed `any`: the value kept here later has the binding's type.
        let empty = ast::Expr::TsAs(ast::TsAsExpr {
            span: DUMMY_SP,
            expr: Box::new(undefined),
            type_ann: Box::new(ast::TsType::TsKeywordType(ast::TsKeywordType {
                span: DUMMY_SP,
                kind: ast::TsKeywordTypeKind::TsAnyKeyword,
            })),
        });
        let read = ast::Expr::Arrow(ast::ArrowExpr {
            body: Box::new(ast::ArrowFunctionBody::Expr(ident(&target.id))),
            ..Default::default()
        });
        return vec![
            ast::Prop::KeyValue(ast::KeyValueProp {
                key: ast::PropName::Ident(key("v", n)),
                value: Box::new(empty),
            }),
            ast::Prop::KeyValue(ast::KeyValueProp {
                key: ast::PropName::Ident(key("g", n)),
                value: Box::new(read),
            }),
        ];
    }
    let value = ast::Ident::new("__perry_value".into(), DUMMY_SP, SyntaxContext::empty());
    let store = assign(
        ast::SimpleAssignTarget::Ident(
            ast::Ident::new(target.id.0.clone(), DUMMY_SP, target.id.1).into(),
        ),
        Box::new(ast::Expr::Ident(value.clone())),
    );
    vec![
        ast::Prop::Getter(ast::GetterProp {
            span: DUMMY_SP,
            key: ast::PropName::Ident(key("v", n)),
            function: function(
                Vec::new(),
                ast::Stmt::Return(ast::ReturnStmt {
                    span: DUMMY_SP,
                    arg: Some(ident(&target.id)),
                }),
            ),
        }),
        ast::Prop::Setter(ast::SetterProp {
            span: DUMMY_SP,
            key: ast::PropName::Ident(key("v", n)),
            function: function(vec![ast::Pat::Ident(value.into())], store),
        }),
    ]
}

fn keep_value(object: &ast::Ident, n: usize, target: &Target) -> ast::Stmt {
    assign(
        ast::SimpleAssignTarget::Member(field(object, "v", n, DUMMY_SP)),
        ident(&target.id),
    )
}

fn field(object: &ast::Ident, prefix: &str, n: usize, span: Span) -> ast::MemberExpr {
    ast::MemberExpr {
        span,
        obj: Box::new(ast::Expr::Ident(ast::Ident::new(
            object.sym.clone(),
            span,
            SyntaxContext::empty(),
        ))),
        prop: ast::MemberProp::Ident(key(prefix, n)),
    }
}

/// Replaces the targets inside class members.
struct Members<'a> {
    object: &'a ast::Ident,
    targets: &'a [Target],
    member: bool,
}

impl Members<'_> {
    fn target(&self, ident: &ast::Ident) -> Option<(usize, &Target)> {
        if !self.member {
            return None;
        }
        let id = ident.to_id();
        self.targets.iter().enumerate().find(|(_, t)| t.id == id)
    }

    /// The expression that reads what `ident` names.
    fn read(&self, ident: &ast::Ident) -> Option<ast::Expr> {
        let (n, target) = self.target(ident)?;
        let span = ident.span;
        let value = Box::new(ast::Expr::Member(field(self.object, "v", n, span)));
        if !target.cached {
            return Some(*value);
        }
        let ask = ast::Expr::Call(ast::CallExpr {
            span,
            callee: ast::Callee::Expr(Box::new(ast::Expr::Member(field(
                self.object,
                "g",
                n,
                span,
            )))),
            ..Default::default()
        });
        Some(ast::Expr::Paren(ast::ParenExpr {
            span,
            expr: Box::new(ast::Expr::Bin(ast::BinExpr {
                span,
                op: ast::BinaryOp::NullishCoalescing,
                left: value,
                right: Box::new(ask),
            })),
        }))
    }

    /// A callee: `s(x)` has no receiver, and `F.v0(x)` would have one.
    fn callee(&mut self, callee: &mut Box<ast::Expr>) {
        let read = match plain_ident(callee) {
            Some(ident) => self.read(ident),
            None => None,
        };
        match read {
            Some(read @ ast::Expr::Member(_)) => {
                let span = callee.span();
                let zero = Box::new(ast::Expr::Lit(ast::Lit::Num(0.0.into())));
                **callee = ast::Expr::Paren(ast::ParenExpr {
                    span,
                    expr: Box::new(ast::Expr::Seq(ast::SeqExpr {
                        span,
                        exprs: vec![zero, Box::new(read)],
                    })),
                });
            }
            Some(read) => **callee = read,
            None => callee.visit_mut_with(self),
        }
    }

    fn as_member(&mut self, visit: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.member, true);
        visit(self);
        self.member = outer;
    }

    fn member_target(&self, ident: &ast::Ident) -> Option<ast::MemberExpr> {
        let (n, _) = self.target(ident)?;
        Some(field(self.object, "v", n, ident.span))
    }
}

/// `{ s: <function> }.s`, which names an anonymous function `s` as the
/// assignment `s = <function>` does and `F.v0 = <function>` does not.
fn named(name: &ast::Ident, value: Box<ast::Expr>) -> Box<ast::Expr> {
    let anonymous = match &*value {
        ast::Expr::Arrow(_) => true,
        ast::Expr::Fn(f) => f.ident.is_none(),
        ast::Expr::Class(c) => c.ident.is_none(),
        _ => false,
    };
    if !anonymous {
        return value;
    }
    let key = ast::IdentName::new(name.sym.clone(), name.span);
    Box::new(ast::Expr::Member(ast::MemberExpr {
        span: name.span,
        obj: Box::new(ast::Expr::Object(ast::ObjectLit {
            span: name.span,
            props: vec![ast::PropOrSpread::Prop(Box::new(ast::Prop::KeyValue(
                ast::KeyValueProp {
                    key: ast::PropName::Ident(key.clone()),
                    value,
                },
            )))],
        })),
        prop: ast::MemberProp::Ident(key),
    }))
}

impl VisitMut for Members<'_> {
    noop_visit_mut_type!();

    fn visit_mut_expr(&mut self, expr: &mut ast::Expr) {
        match expr {
            ast::Expr::Ident(ident) => {
                if let Some(read) = self.read(ident) {
                    *expr = read;
                }
            }
            ast::Expr::Update(update) => {
                let target = plain_ident(&update.arg).and_then(|i| self.member_target(i));
                match target {
                    Some(target) => update.arg = Box::new(ast::Expr::Member(target)),
                    None => update.visit_mut_children_with(self),
                }
            }
            _ => expr.visit_mut_children_with(self),
        }
    }

    fn visit_mut_call_expr(&mut self, call: &mut ast::CallExpr) {
        if let ast::Callee::Expr(callee) = &mut call.callee {
            self.callee(callee);
        }
        call.args.visit_mut_with(self);
    }
    fn visit_mut_opt_call(&mut self, call: &mut ast::OptCall) {
        self.callee(&mut call.callee);
        call.args.visit_mut_with(self);
    }
    fn visit_mut_tagged_tpl(&mut self, tpl: &mut ast::TaggedTpl) {
        self.callee(&mut tpl.tag);
        tpl.tpl.visit_mut_with(self);
    }

    fn visit_mut_assign_expr(&mut self, assign: &mut ast::AssignExpr) {
        assign.right.visit_mut_with(self);
        if let ast::AssignTarget::Simple(simple) = &mut assign.left {
            let name = match simple {
                ast::SimpleAssignTarget::Ident(binding) => Some(binding.id.clone()),
                ast::SimpleAssignTarget::Paren(e) => plain_ident(&e.expr).cloned(),
                ast::SimpleAssignTarget::TsAs(e) => plain_ident(&e.expr).cloned(),
                ast::SimpleAssignTarget::TsNonNull(e) => plain_ident(&e.expr).cloned(),
                ast::SimpleAssignTarget::TsSatisfies(e) => plain_ident(&e.expr).cloned(),
                ast::SimpleAssignTarget::TsTypeAssertion(e) => plain_ident(&e.expr).cloned(),
                _ => None,
            };
            if let Some(name) = name {
                if let Some(member) = self.member_target(&name) {
                    *simple = ast::SimpleAssignTarget::Member(member);
                    let value = std::mem::take(&mut assign.right);
                    assign.right = named(&name, value);
                    return;
                }
            }
        }
        assign.left.visit_mut_with(self);
    }

    /// A leaf of an assignment pattern; the names a declaration binds are
    /// never a target.
    fn visit_mut_pat(&mut self, pat: &mut ast::Pat) {
        if let ast::Pat::Ident(binding) = pat {
            if let Some(member) = self.member_target(&binding.id) {
                *pat = ast::Pat::Expr(Box::new(ast::Expr::Member(member)));
            }
            return;
        }
        pat.visit_mut_children_with(self);
    }

    fn visit_mut_object_pat_prop(&mut self, prop: &mut ast::ObjectPatProp) {
        prop.visit_mut_children_with(self);
        let ast::ObjectPatProp::Assign(assign) = prop else {
            return;
        };
        let Some(member) = self.member_target(&assign.key.id) else {
            return;
        };
        let name = assign.key.id.clone();
        let leaf = ast::Pat::Expr(Box::new(ast::Expr::Member(member)));
        let value = match assign.value.take() {
            Some(default) => ast::Pat::Assign(ast::AssignPat {
                span: assign.span,
                left: Box::new(leaf),
                right: named(&name, default),
            }),
            None => leaf,
        };
        *prop = ast::ObjectPatProp::KeyValue(ast::KeyValuePatProp {
            key: ast::PropName::Ident(ast::IdentName::new(name.sym, name.span)),
            value: Box::new(value),
        });
    }

    fn visit_mut_prop(&mut self, prop: &mut ast::Prop) {
        if let ast::Prop::Shorthand(name) = prop {
            if let Some(value) = self.read(name) {
                *prop = ast::Prop::KeyValue(ast::KeyValueProp {
                    key: ast::PropName::Ident(ast::IdentName::new(name.sym.clone(), name.span)),
                    value: Box::new(value),
                });
            }
            return;
        }
        prop.visit_mut_children_with(self);
    }

    fn visit_mut_class(&mut self, class: &mut ast::Class) {
        class.decorators.visit_mut_with(self);
        class.super_class.visit_mut_with(self);
        for member in &mut class.body {
            match member {
                ast::ClassMember::Constructor(ctor) => self.as_member(|s| {
                    ctor.params.visit_mut_with(s);
                    ctor.body.visit_mut_with(s);
                }),
                ast::ClassMember::Method(method) => {
                    method.key.visit_mut_with(self);
                    method.function.decorators.visit_mut_with(self);
                    self.as_member(|s| {
                        method.function.params.visit_mut_with(s);
                        method.function.body.visit_mut_with(s);
                    });
                }
                ast::ClassMember::PrivateMethod(method) => {
                    method.function.decorators.visit_mut_with(self);
                    self.as_member(|s| {
                        method.function.params.visit_mut_with(s);
                        method.function.body.visit_mut_with(s);
                    });
                }
                ast::ClassMember::ClassProp(prop) => {
                    prop.key.visit_mut_with(self);
                    prop.decorators.visit_mut_with(self);
                    self.as_member(|s| prop.value.visit_mut_with(s));
                }
                ast::ClassMember::PrivateProp(prop) => {
                    prop.decorators.visit_mut_with(self);
                    self.as_member(|s| prop.value.visit_mut_with(s));
                }
                ast::ClassMember::AutoAccessor(prop) => {
                    prop.decorators.visit_mut_with(self);
                    self.as_member(|s| prop.value.visit_mut_with(s));
                }
                ast::ClassMember::StaticBlock(block) => {
                    self.as_member(|s| block.body.visit_mut_with(s));
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
#[path = "class_forward_capture_tests.rs"]
mod tests;
