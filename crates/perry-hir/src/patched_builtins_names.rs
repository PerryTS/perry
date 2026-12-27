//! Which declaration a name of the module refers to.
//!
//! A name is the global of that name exactly when no enclosing scope of the
//! reference binds it. One walk over the module records its scopes, the part
//! of the source each of them covers, and what each binds; a reference is
//! then resolved from its own position outwards ([`Names::resolve`]).
//!
//! Where a name can be bound at run time, inside `with` and where a sloppy
//! direct `eval` may add a `var`, the name may be the global whatever the
//! source declares. The same holds wherever the source does not say.

use std::collections::BTreeMap;

use swc_common::{BytePos, Span};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

use super::code::{is_this_param, is_type_import};
use super::peel;
use crate::fx::{FxHashMap, FxHashSet};
use crate::lower::is_sloppy_commonjs_wrap_import;
use crate::lower::stmt_list_starts_with_use_strict_directive;

/// A declared name of the module: one per name and scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct Binding(u32);

/// A scope, by its place in [`Names::scopes`]. The module is the first.
type ScopeId = u32;
const MODULE: ScopeId = 0;

struct Scope {
    parent: ScopeId,
    /// A name can be bound here at run time.
    open: bool,
    /// The body of a function: the scope around it has the parameters.
    body: bool,
    /// The scope of the exported names, for a block of a namespace.
    members: Option<ScopeId>,
}

impl Scope {
    fn new(parent: ScopeId) -> Self {
        Self {
            parent,
            open: false,
            body: false,
            members: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// `let`, `const`, `class`, a function in a block, an import.
    Lexical,
    /// `var`, a function at the top of a function, a parameter.
    Var,
    /// `import a = B.c`: nothing at run time when `B.c` is a type.
    MayBeType,
}

struct Bound {
    binding: Binding,
    kind: Kind,
}

pub(super) struct Names {
    scopes: Vec<Scope>,
    /// The scope of the source from each position to the next, in order.
    regions: Vec<(BytePos, ScopeId)>,
    /// Each declared name, by its number in `bound`.
    declared: FxHashMap<String, u32>,
    bound: FxHashMap<(u32, ScopeId), Bound>,
    /// The members of each enum, whichever of its declarations has them.
    enum_members: FxHashSet<(Binding, String)>,
}

impl Names {
    /// `source`: `module` is the text of an evaluated source, whose top-level
    /// declarations may be globals.
    pub(super) fn of(module: &ast::Module, source: bool) -> Self {
        let mut walk = Walk {
            names: Names {
                scopes: vec![Scope {
                    open: source,
                    ..Scope::new(MODULE)
                }],
                regions: Vec::new(),
                declared: FxHashMap::default(),
                bound: FxHashMap::default(),
                enum_members: FxHashSet::default(),
            },
            namespaces: FxHashMap::default(),
            exported: false,
            covers: Vec::new(),
            in_blocks: Vec::new(),
            scope: MODULE,
            var_scope: MODULE,
            strict: strictness(module),
            into: None,
        };
        module.visit_with(&mut walk);
        walk.finish()
    }

    /// The scopes around `id`, from the inside.
    fn around(&self, id: &ast::Ident) -> impl Iterator<Item = (ScopeId, &Scope)> {
        let after = self.regions.partition_point(|(lo, _)| *lo <= id.span.lo);
        let inner = after.checked_sub(1).map_or(MODULE, |i| self.regions[i].1);
        std::iter::successors(Some(inner), |at| {
            (*at != MODULE).then(|| self.scopes[*at as usize].parent)
        })
        .map(|at| (at, &self.scopes[at as usize]))
    }

    /// The declaration `id` refers to, and whether it may be the global. An
    /// identifier that is not of the source has no position to ask from.
    pub(super) fn resolve(&self, id: &ast::Ident) -> (Option<Binding>, bool) {
        let Some(&name) = self.declared.get(id.sym.as_ref()) else {
            return (None, true);
        };
        if id.span.is_dummy() {
            return (None, true);
        }
        let mut open = false;
        for (at, scope) in self.around(id) {
            open |= scope.open;
            let member = || self.bound.get(&(name, scope.members?));
            if let Some(b) = self.bound.get(&(name, at)).or_else(member) {
                return (Some(b.binding), open || b.kind == Kind::MayBeType);
            }
        }
        (None, true)
    }

    fn bound(&self, name: &str, scope: ScopeId) -> Option<&Bound> {
        self.bound.get(&(*self.declared.get(name)?, scope))
    }

    /// Is `id` the global whatever runs?
    pub(super) fn is_global(&self, id: &ast::Ident) -> bool {
        !id.span.is_dummy()
            && self.binding(id).is_none()
            && self.around(id).all(|(_, scope)| !scope.open)
    }

    pub(super) fn binding(&self, id: &ast::Ident) -> Option<Binding> {
        self.resolve(id).0
    }

    pub(super) fn may_be_global(&self, id: &ast::Ident) -> bool {
        self.resolve(id).1
    }

    /// Is `name` a name of its own in the initializers of the enum?
    pub(super) fn is_member(&self, of: Binding, name: &str) -> bool {
        !self.enum_members.is_empty() && self.enum_members.contains(&(of, name.to_string()))
    }

    /// What `map` has of the declaration `id` refers to.
    pub(super) fn get<'m, T>(
        &self,
        map: &'m BTreeMap<Binding, T>,
        id: &ast::Ident,
    ) -> Option<&'m T> {
        if map.is_empty() {
            return None;
        }
        map.get(&self.binding(id)?)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Strictness {
    Strict,
    Sloppy,
    /// The path or the package of the file decides, which the scan has not.
    Unknown,
}

fn strictness(module: &ast::Module) -> Strictness {
    let mut strict = false;
    for item in &module.body {
        if let ast::ModuleItem::ModuleDecl(d) = item {
            if matches!(d, ast::ModuleDecl::Import(i) if is_sloppy_commonjs_wrap_import(i)) {
                return Strictness::Sloppy;
            }
            strict = true;
        }
    }
    let directives = module.body.iter().map_while(|item| match item {
        ast::ModuleItem::Stmt(s @ ast::Stmt::Expr(e)) => {
            matches!(&*e.expr, ast::Expr::Lit(ast::Lit::Str(_))).then_some(s)
        }
        _ => None,
    });
    for s in directives {
        strict |= stmt_list_starts_with_use_strict_directive(std::slice::from_ref(s));
    }
    match strict {
        true => Strictness::Strict,
        false => Strictness::Unknown,
    }
}

struct Walk {
    names: Names,
    /// The source each scope covers, outer before inner.
    covers: Vec<(Span, ScopeId)>,
    /// The sloppy functions declared in a block, with the block and the scope
    /// a `var` in it belongs to.
    in_blocks: Vec<(String, ScopeId, ScopeId)>,
    /// The scope of the exported names of each namespace, by the scope the
    /// namespace is declared in and its name: all its blocks see them.
    namespaces: FxHashMap<(ScopeId, String), ScopeId>,
    /// The declaration being visited is exported.
    exported: bool,
    scope: ScopeId,
    var_scope: ScopeId,
    strict: Strictness,
    /// The scope a pattern declares its names in; `None`: it stores to them.
    into: Option<(ScopeId, Kind)>,
}

/// Does the list declare a name in its own block?
fn declares(stmts: &[ast::Stmt]) -> bool {
    stmts.iter().any(|s| {
        let mut s = s;
        while let ast::Stmt::Labeled(l) = s {
            s = &l.body;
        }
        match s {
            ast::Stmt::Decl(ast::Decl::Var(v)) => v.kind != ast::VarDeclKind::Var,
            s => matches!(s, ast::Stmt::Decl(_)),
        }
    })
}

pub(super) fn enum_member_name(m: &ast::TsEnumMember) -> Option<String> {
    match &m.id {
        ast::TsEnumMemberId::Ident(i) => Some(i.sym.to_string()),
        ast::TsEnumMemberId::Str(s) => s.value.as_str().map(str::to_string),
    }
}

/// Does the head of a `for` have a declaration of its own for each turn?
fn head_declares(head: &ast::ForHead) -> bool {
    match head {
        ast::ForHead::VarDecl(v) => v.kind != ast::VarDeclKind::Var,
        ast::ForHead::UsingDecl(_) => true,
        ast::ForHead::Pat(_) => false,
    }
}

impl Walk {
    fn finish(mut self) -> Names {
        // Annex B.3.2 of the specification: a function in a block of sloppy
        // code is a `var` of the function too, unless a declaration between
        // the two is in the way of that `var`. It is none under the name of a
        // parameter, which `variable` sees to.
        for (name, block, function) in std::mem::take(&mut self.in_blocks) {
            let mut at = self.names.scopes[block as usize].parent;
            let mut free = true;
            while at != function && free {
                let bound = self.names.bound(&name, at);
                free = bound.is_none_or(|b| b.kind != Kind::Lexical);
                at = self.names.scopes[at as usize].parent;
            }
            if free {
                self.variable(&name, function);
            }
        }
        // Scopes nest: the one around comes first, and ends last.
        self.covers
            .sort_by_key(|(span, _)| (span.lo, std::cmp::Reverse(span.hi)));
        let mut regions: Vec<(BytePos, ScopeId)> = Vec::with_capacity(self.covers.len() * 2);
        let mut around: Vec<(BytePos, ScopeId)> = Vec::new();
        let end = (Span::new(BytePos(u32::MAX), BytePos(u32::MAX)), MODULE);
        for (span, scope) in self.covers.into_iter().chain([end]) {
            while around.last().is_some_and(|(hi, _)| *hi <= span.lo) {
                let (hi, _) = around.pop().unwrap_or_default();
                regions.push((hi, around.last().map_or(MODULE, |(_, s)| *s)));
            }
            regions.push((span.lo, scope));
            around.push((span.hi, scope));
        }
        self.names.regions = regions;
        self.names
    }

    fn declare(&mut self, name: &str, scope: ScopeId, kind: Kind) {
        let names = &mut self.names;
        let name = match names.declared.get(name) {
            Some(known) => *known,
            None => {
                let new = names.declared.len() as u32;
                names.declared.insert(name.to_string(), new);
                new
            }
        };
        let binding = Binding(names.bound.len() as u32);
        let bound = names.bound.entry((name, scope));
        let bound = bound.or_insert(Bound { binding, kind });
        // A value beside a type of the name.
        if bound.kind == Kind::MayBeType {
            bound.kind = kind;
        }
    }

    /// A `var`. In the body of a function it starts with the value of the
    /// parameter of its name: the two are one declaration here.
    fn variable(&mut self, name: &str, scope: ScopeId) {
        let Scope { parent, body, .. } = self.names.scopes[scope as usize];
        if !body || self.names.bound(name, parent).is_none() {
            self.declare(name, scope, Kind::Var);
        }
    }

    /// Where a declaration at this place binds its name, in `scope` unless it
    /// is exported from a namespace.
    fn place(&mut self, scope: ScopeId) -> ScopeId {
        match std::mem::take(&mut self.exported) {
            true => self.names.scopes[scope as usize].members.unwrap_or(scope),
            false => scope,
        }
    }

    /// The source from `lo` to `hi` is a scope of its own; `var`: also for
    /// `var` declarations.
    fn within(&mut self, lo: BytePos, hi: BytePos, var: bool, visit: impl FnOnce(&mut Self)) {
        let scope = self.names.scopes.len() as ScopeId;
        self.names.scopes.push(Scope::new(self.scope));
        if lo < hi {
            self.covers.push((Span::new(lo, hi), scope));
        }
        let outer = (self.scope, self.var_scope);
        self.scope = scope;
        if var {
            self.var_scope = scope;
        }
        visit(self);
        (self.scope, self.var_scope) = outer;
    }

    /// [`Self::within`] if `own`, else in the scope around.
    fn block(&mut self, own: bool, span: Span, visit: impl FnOnce(&mut Self)) {
        match own {
            true => self.within(span.lo, span.hi, false, visit),
            false => visit(self),
        }
    }

    fn bind(&mut self, pat: &ast::Pat, scope: ScopeId, kind: Kind) {
        let outer = self.into.replace((scope, kind));
        pat.visit_with(self);
        self.into = outer;
    }

    /// A function whose parameters start at `lo`. They have a scope of their
    /// own around the body: a default does not see the names of the body.
    fn function(
        &mut self,
        lo: BytePos,
        params: impl FnOnce(&mut Self),
        body: Option<&ast::FunctionBody>,
    ) {
        let Some(body) = body else { return };
        let outer = self.strict;
        if stmt_list_starts_with_use_strict_directive(&body.stmts) {
            self.strict = Strictness::Strict;
        }
        self.within(lo, body.span.hi, true, |w| {
            params(w);
            w.within(body.span.lo, body.span.hi, true, |w| {
                w.names.scopes[w.scope as usize].body = true;
                body.stmts.visit_with(w);
            });
        });
        self.strict = outer;
    }

    /// `around` is the scope of the function: a decorator runs there.
    fn param(&mut self, p: &ast::Param, around: ScopeId) {
        self.outside(&p.decorators, around);
        if !is_this_param(p) {
            self.bind(&p.pat, self.scope, Kind::Var);
        }
    }

    fn outside(&mut self, decorators: &[ast::Decorator], around: ScopeId) {
        for d in decorators {
            self.covers.push((d.span, around));
            let scope = std::mem::replace(&mut self.scope, around);
            d.visit_with(self);
            self.scope = scope;
        }
    }

    /// One block of a namespace. What it exports is in scope in all of them.
    fn namespace(&mut self, name: &ast::Ident, body: &ast::TsNamespaceBody) {
        let around = self.place(self.scope);
        self.declare(&name.sym, around, Kind::Lexical);
        let scopes = &mut self.names.scopes;
        let members = *self
            .namespaces
            .entry((around, name.sym.to_string()))
            .or_insert_with(|| {
                scopes.push(Scope::new(around));
                scopes.len() as ScopeId - 1
            });
        let span = swc_common::Spanned::span(body);
        self.within(span.lo, span.hi, true, |w| {
            w.names.scopes[w.scope as usize].members = Some(members);
            match body {
                ast::TsNamespaceBody::TsModuleBlock(b) => b.body.visit_with(w),
                // `B { .. }` of `namespace A.B { .. }`, an exported member.
                ast::TsNamespaceBody::TsNamespaceDecl(b) => {
                    w.exported = true;
                    w.namespace(&b.id, &b.body);
                }
            }
        });
    }

    /// A class sees its own name; its decorators do not.
    fn class(&mut self, name: Option<&ast::Ident>, class: &ast::Class) {
        class.decorators.visit_with(self);
        let outer = std::mem::replace(&mut self.strict, Strictness::Strict);
        let code = |w: &mut Self| {
            class.super_class.visit_with(w);
            class.body.visit_with(w);
        };
        match name {
            Some(name) => self.within(name.span.lo, class.span.hi, false, |w| {
                w.declare(&name.sym, w.scope, Kind::Lexical);
                code(w);
            }),
            None => code(self),
        }
        self.strict = outer;
    }
}

impl Visit for Walk {
    only_code!();

    /// Every position is asked for by [`Names::resolve`].
    fn visit_ident(&mut self, id: &ast::Ident) {
        debug_assert!(!id.span.is_dummy(), "`{}` has no position", id.sym);
    }

    fn visit_binding_ident(&mut self, b: &ast::BindingIdent) {
        match self.into {
            Some((scope, Kind::Var)) => self.variable(&b.id.sym, scope),
            Some((scope, kind)) => self.declare(&b.id.sym, scope, kind),
            None => {}
        }
    }

    fn visit_expr(&mut self, e: &ast::Expr) {
        let outer = self.into.take();
        e.visit_children_with(self);
        self.into = outer;
    }

    fn visit_var_decl(&mut self, v: &ast::VarDecl) {
        let (scope, kind) = match v.kind {
            ast::VarDeclKind::Var => (self.var_scope, Kind::Var),
            _ => (self.scope, Kind::Lexical),
        };
        let scope = self.place(scope);
        for d in &v.decls {
            self.bind(&d.name, scope, kind);
            d.init.visit_with(self);
        }
    }

    /// One of a `using` declaration, or a compile-time constant.
    fn visit_var_declarator(&mut self, d: &ast::VarDeclarator) {
        let exported = self.exported;
        let scope = self.place(self.scope);
        self.bind(&d.name, scope, Kind::Lexical);
        d.init.visit_with(self);
        self.exported = exported;
    }

    fn visit_export_decl(&mut self, e: &ast::ExportDecl) {
        self.exported = true;
        e.decl.visit_with(self);
        self.exported = false;
    }

    fn visit_fn_decl(&mut self, f: &ast::FnDecl) {
        if self.scope == self.var_scope {
            let scope = self.place(self.scope);
            self.declare(&f.ident.sym, scope, Kind::Var);
        } else {
            self.declare(&f.ident.sym, self.scope, Kind::Lexical);
            let plain = !f.function.is_async && !f.function.is_generator;
            if plain && self.strict == Strictness::Sloppy {
                self.in_blocks
                    .push((f.ident.sym.to_string(), self.scope, self.var_scope));
            }
        }
        f.function.visit_with(self);
    }

    /// A label is in the way of the `var` of Annex B.
    fn visit_labeled_stmt(&mut self, s: &ast::LabeledStmt) {
        let known = self.in_blocks.len();
        let labels_function = declares(std::slice::from_ref(&s.body));
        s.body.visit_with(self);
        if labels_function {
            // Its own entry is the last but for those of its body, which
            // belong to other scopes.
            let scope = self.scope;
            let own = self.in_blocks[known..]
                .iter()
                .position(|(_, block, _)| *block == scope);
            if let Some(own) = own {
                self.in_blocks.remove(known + own);
            }
        }
    }

    fn visit_fn_expr(&mut self, f: &ast::FnExpr) {
        match &f.ident {
            Some(name) => self.within(name.span.lo, f.function.span.hi, false, |w| {
                w.declare(&name.sym, w.scope, Kind::Var);
                f.function.visit_with(w);
            }),
            None => f.function.visit_with(self),
        }
    }

    fn visit_function(&mut self, f: &ast::Function) {
        f.decorators.visit_with(self);
        let around = self.scope;
        let params = f.params.first().map(|p| p.span.lo);
        let body = f.body.as_ref().map(|b| b.span.lo);
        self.function(
            params.or(body).unwrap_or(f.span.lo),
            |w| f.params.iter().for_each(|p| w.param(p, around)),
            f.body.as_ref(),
        );
    }

    fn visit_constructor(&mut self, c: &ast::Constructor) {
        use ast::ParamOrTsParamProp::{Param, TsParamProp};
        let around = self.scope;
        let params = c.params.first().map(|p| match p {
            Param(p) => p.span.lo,
            TsParamProp(p) => p.span.lo,
        });
        let body = c.body.as_ref().map(|b| b.span.lo);
        self.function(
            params.or(body).unwrap_or(c.span.lo),
            |w| {
                for p in &c.params {
                    match p {
                        Param(p) => w.param(p, around),
                        TsParamProp(p) => {
                            w.outside(&p.decorators, around);
                            let outer = w.into.replace((w.scope, Kind::Var));
                            p.param.visit_with(w);
                            w.into = outer;
                        }
                    }
                }
            },
            c.body.as_ref(),
        );
    }

    fn visit_arrow_expr(&mut self, a: &ast::ArrowExpr) {
        let params = |w: &mut Self| {
            for p in &a.params {
                w.bind(p, w.scope, Kind::Var);
            }
        };
        match &*a.body {
            ast::ArrowFunctionBody::FunctionBody(b) => self.function(a.span.lo, params, Some(b)),
            ast::ArrowFunctionBody::Expr(e) => self.within(a.span.lo, a.span.hi, true, |w| {
                params(w);
                e.visit_with(w);
            }),
        }
    }

    fn visit_class_decl(&mut self, c: &ast::ClassDecl) {
        let scope = self.place(self.scope);
        self.declare(&c.ident.sym, scope, Kind::Lexical);
        self.class(Some(&c.ident), &c.class);
    }

    fn visit_class_expr(&mut self, c: &ast::ClassExpr) {
        self.class(c.ident.as_ref(), &c.class);
    }

    fn visit_static_block(&mut self, b: &ast::StaticBlock) {
        self.within(b.body.span.lo, b.body.span.hi, true, |w| {
            b.body.stmts.visit_with(w);
        });
    }

    fn visit_block_stmt(&mut self, b: &ast::BlockStmt) {
        self.block(declares(&b.stmts), b.span, |w| b.stmts.visit_with(w));
    }

    fn visit_switch_stmt(&mut self, s: &ast::SwitchStmt) {
        s.discriminant.visit_with(self);
        if let (Some(first), Some(last)) = (s.cases.first(), s.cases.last()) {
            let span = Span::new(first.span.lo, last.span.hi);
            let own = s.cases.iter().any(|c| declares(&c.cons));
            self.block(own, span, |w| s.cases.visit_with(w));
        }
    }

    fn visit_for_stmt(&mut self, s: &ast::ForStmt) {
        let own = matches!(&s.init, Some(ast::VarDeclOrExpr::VarDecl(v))
            if v.kind != ast::VarDeclKind::Var);
        self.block(own, s.span, |w| s.visit_children_with(w));
    }

    fn visit_for_in_stmt(&mut self, s: &ast::ForInStmt) {
        self.block(head_declares(&s.left), s.span, |w| s.visit_children_with(w));
    }

    fn visit_for_of_stmt(&mut self, s: &ast::ForOfStmt) {
        self.block(head_declares(&s.left), s.span, |w| s.visit_children_with(w));
    }

    fn visit_catch_clause(&mut self, c: &ast::CatchClause) {
        self.within(c.span.lo, c.span.hi, false, |w| {
            if let Some(param) = &c.param {
                // A plain parameter is not in the way of a `var` of its name.
                let kind = match param {
                    ast::Pat::Ident(_) => Kind::Var,
                    _ => Kind::Lexical,
                };
                w.bind(param, w.scope, kind);
            }
            c.body.visit_with(w);
        });
    }

    fn visit_with_stmt(&mut self, s: &ast::WithStmt) {
        s.obj.visit_with(self);
        let span = swc_common::Spanned::span(&*s.body);
        self.within(span.lo, span.hi, false, |w| {
            w.names.scopes[w.scope as usize].open = true;
            s.body.visit_with(w);
        });
    }

    fn visit_call_expr(&mut self, c: &ast::CallExpr) {
        let direct_eval = matches!(&c.callee, ast::Callee::Expr(e)
            if matches!(peel(e), ast::Expr::Ident(id) if id.sym == "eval"));
        if direct_eval && self.strict != Strictness::Strict {
            let mut at = self.scope;
            loop {
                let scope = &mut self.names.scopes[at as usize];
                scope.open = true;
                if at == self.var_scope || at == MODULE {
                    break;
                }
                at = scope.parent;
            }
        }
        c.visit_children_with(self);
    }

    fn visit_import_decl(&mut self, i: &ast::ImportDecl) {
        for s in i.specifiers.iter().filter(|s| !is_type_import(s)) {
            self.declare(&s.local().sym, MODULE, Kind::Lexical);
        }
    }

    fn visit_ts_import_equals_decl(&mut self, i: &ast::TsImportEqualsDecl) {
        let kind = match i.module_ref {
            ast::TsModuleRef::TsEntityName(_) => Kind::MayBeType,
            ast::TsModuleRef::TsExternalModuleRef(_) => Kind::Lexical,
        };
        self.exported = i.is_export;
        let scope = self.place(self.scope);
        self.declare(&i.id.sym, scope, kind);
    }

    fn visit_export_default_decl(&mut self, d: &ast::ExportDefaultDecl) {
        let (name, kind) = match &d.decl {
            ast::DefaultDecl::Fn(f) if f.function.body.is_some() => (f.ident.as_ref(), Kind::Var),
            ast::DefaultDecl::Class(c) => (c.ident.as_ref(), Kind::Lexical),
            _ => (None, Kind::Var),
        };
        if let Some(name) = name {
            self.declare(&name.sym, self.scope, kind);
        }
        d.visit_children_with(self);
    }

    fn visit_ts_enum_decl(&mut self, e: &ast::TsEnumDecl) {
        let scope = self.place(self.scope);
        self.declare(&e.id.sym, scope, Kind::Lexical);
        if let Some(own) = self.names.bound(&e.id.sym, scope).map(|b| b.binding) {
            let members = e.members.iter().filter_map(enum_member_name);
            self.names.enum_members.extend(members.map(|m| (own, m)));
        }
        e.visit_children_with(self);
    }

    fn visit_ts_module_decl(&mut self, m: &ast::TsModuleDecl) {
        match (&m.id, &m.body) {
            (ast::TsModuleName::Ident(name), Some(body)) => self.namespace(name, body),
            _ => m.body.visit_with(self),
        }
    }

    fn visit_ts_module_block(&mut self, b: &ast::TsModuleBlock) {
        self.within(b.span.lo, b.span.hi, true, |w| b.body.visit_with(w));
    }
}
