//! SYMGLOB1: computed keys of a global-object store that are symbols.
//!
//! A store into the global object under a non-literal key may name any
//! namespace (`GLOBAL_ANY_KEY`). Not when the key is a symbol: a symbol key
//! is never a String key (ECMA-262 6.1.7, 7.1.19 ToPropertyKey keeps it), so
//! the store creates or updates only that symbol-keyed property (10.1.9
//! OrdinarySet, 10.1.6 DefineOwnProperty) and replaces no binding a String
//! names. The keys read here as symbols are exactly the forms the lowering
//! folds to the symbol intrinsics while `Symbol` is the unshadowed global:
//!
//! - `Symbol.<well-known>` (`try_fold_symbol_well_known_member`):
//!   [`SymKind::Symbol`];
//! - a `const` initialized by a direct `Symbol(..)` call (`SymbolNew`):
//!   [`SymKind::Symbol`];
//! - a `const` initialized by `Symbol.for(..)` / `Symbol['for'](..)` without
//!   a spread argument (`SymbolFor`): [`SymKind::SymbolFor`], a symbol only
//!   while `Symbol.for` is the builtin (`GLOBAL_SYMBOL_FOR_KEY`).
//!
//! The bindings are resolved (swc `resolver`): the key identifier must be
//! that `const` and `Symbol` the global. A `with` anywhere in the module may
//! turn a name into a property of its object, so it turns this off. The
//! resolver runs only for a module that declares such a `const` by name or
//! passes `Symbol.<name>` as a `defineProperty` / `Reflect.set` key.
//! Anything else (a `let`, an imported key, a computed key in an object
//! literal) stays an any-key store.

use std::collections::HashMap;

use swc_common::{Mark, SyntaxContext};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

use super::{peel, static_member_name};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SymKind {
    /// A symbol on every path.
    Symbol,
    /// `Symbol.for(..)`'s result: a symbol while `Symbol.for` is the builtin.
    SymbolFor,
}

/// The module's symbol keys, in the resolved module.
pub(super) struct SymbolKeys {
    /// The syntax context of a name no binding of the module declares.
    unresolved: SyntaxContext,
    consts: HashMap<ast::Id, SymKind>,
    has_with: bool,
}

impl SymbolKeys {
    /// What the computed key `key` is, if a symbol.
    pub(super) fn kind(&self, key: &ast::Expr) -> Option<SymKind> {
        if self.has_with {
            return None;
        }
        match peel(key) {
            ast::Expr::Ident(id) => self.consts.get(&id.to_id()).copied(),
            ast::Expr::Member(m) => (self.is_global_symbol(&m.obj)
                && matches!(&m.prop, ast::MemberProp::Ident(p)
                    if perry_abi::well_known_symbol_number(p.sym.as_ref()).is_some()))
            .then_some(SymKind::Symbol),
            _ => None,
        }
    }

    fn is_global_symbol(&self, e: &ast::Expr) -> bool {
        matches!(peel(e), ast::Expr::Ident(id)
            if id.sym.as_ref() == "Symbol" && id.ctxt == self.unresolved)
    }

    /// `Symbol(..)` / `Symbol.for(..)` of the global `Symbol`.
    fn call_kind(&self, e: &ast::Expr) -> Option<SymKind> {
        let ast::Expr::Call(call) = peel(e) else {
            return None;
        };
        let ast::Callee::Expr(callee) = &call.callee else {
            return None;
        };
        match peel(callee) {
            c @ ast::Expr::Ident(_) if self.is_global_symbol(c) => Some(SymKind::Symbol),
            ast::Expr::Member(m)
                if self.is_global_symbol(&m.obj)
                    && static_member_name(&m.prop).as_deref() == Some("for")
                    && call.args.iter().all(|a| a.spread.is_none()) =>
            {
                Some(SymKind::SymbolFor)
            }
            _ => None,
        }
    }
}

/// Collects the symbol `const`s and `with` statements of a resolved module.
struct Collect<'a>(&'a mut SymbolKeys);

impl Visit for Collect<'_> {
    only_code!();
    fn visit_var_decl(&mut self, v: &ast::VarDecl) {
        if v.kind == ast::VarDeclKind::Const {
            for d in &v.decls {
                if let (ast::Pat::Ident(b), Some(init)) = (&d.name, &d.init) {
                    if let Some(kind) = self.0.call_kind(init) {
                        self.0.consts.insert(b.id.to_id(), kind);
                    }
                }
            }
        }
        v.visit_children_with(self);
    }
    fn visit_with_stmt(&mut self, w: &ast::WithStmt) {
        self.0.has_with = true;
        w.visit_children_with(self);
    }
}

/// By name: may the module have a symbol key ([`SymbolKeys`])?
struct Hint(bool);

fn named_symbol(e: &ast::Expr) -> bool {
    matches!(peel(e), ast::Expr::Ident(id) if id.sym.as_ref() == "Symbol")
}

impl Visit for Hint {
    only_code!();
    fn visit_var_declarator(&mut self, d: &ast::VarDeclarator) {
        if let Some(ast::Expr::Call(call)) = d.init.as_deref().map(peel) {
            if let ast::Callee::Expr(c) = &call.callee {
                self.0 |= named_symbol(c)
                    || matches!(peel(c), ast::Expr::Member(m) if named_symbol(&m.obj));
            }
        }
        d.visit_children_with(self);
    }
    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        if let (ast::Callee::Expr(c), Some(k)) = (&call.callee, call.args.get(1)) {
            if let ast::Expr::Member(m) = peel(c) {
                if matches!(
                    static_member_name(&m.prop).as_deref(),
                    Some("defineProperty" | "set")
                ) {
                    self.0 |=
                        matches!(peel(&k.expr), ast::Expr::Member(km) if named_symbol(&km.obj));
                }
            }
        }
        call.visit_children_with(self);
    }
}

/// Run `f` on `module`, resolved with its [`SymbolKeys`] when it may have a
/// symbol key, else as it is with none.
pub(super) fn with_symbol_keys(
    module: &ast::Module,
    f: impl FnOnce(&ast::Module, Option<&SymbolKeys>),
) {
    let mut hint = Hint(false);
    module.visit_with(&mut hint);
    if !hint.0 {
        return f(module, None);
    }
    swc_common::GLOBALS.set(&swc_common::Globals::new(), || {
        let mut resolved = module.clone();
        let unresolved = Mark::new();
        swc_ecma_visit::VisitMutWith::visit_mut_with(
            &mut resolved,
            &mut swc_ecma_transforms_base::resolver(unresolved, Mark::new(), true),
        );
        let mut keys = SymbolKeys {
            unresolved: SyntaxContext::empty().apply_mark(unresolved),
            consts: HashMap::new(),
            has_with: false,
        };
        resolved.visit_with(&mut Collect(&mut keys));
        f(&resolved, Some(&keys));
    })
}
