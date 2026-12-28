//! #10421: can this module reach the `Function` constructor as a VALUE?
//!
//! The auto-optimized runtime links the `dyn-eval` interpreter only when the
//! compile records a reason to (`eval_classifier::has_deferred_dynamic_code_sites`).
//! Literal `new Function(...)` / `Function(...)` sites record it from their own
//! lowering. A constructor reached any other way never passed through that
//! lowering, so the program compiled, linked a runtime without the interpreter,
//! and threw `dynamic code generation ... is not supported` at the first call —
//! while a `PERRY_NO_AUTO_OPTIMIZE=1` build of the same program worked.
//!
//! This scan names those other ways. It is deliberately over-approximate: a
//! false positive links an interpreter the program never calls (binary size),
//! a false negative breaks the program at runtime.
//!
//! - any value use of the identifier `Function` (`const F = Function`,
//!   `Reflect.construct(Function, …)`, `module.exports = Function`,
//!   `Function.bind(…)`, `class X extends Function`), except the uses that
//!   cannot construct: `Function.prototype` / `.name` / `.length`,
//!   `typeof Function`, `x instanceof Function`, `x === Function`. The literal
//!   `Function(…)`, `Function.call(…)`, `Function.apply(…)` and
//!   `new Function(…)` callees are left to their lowering, which records the
//!   site only when the constant fold did not compile it;
//! - a property named `Function` on anything (`globalThis.Function`,
//!   lodash's `var Function = context.Function`, `{ Function: F } = …`);
//! - `globalThis[key]` / `global[key]` with a key that is not a literal;
//! - `.constructor` read on something that is statically a function (a
//!   function, arrow or class expression, `Object.getPrototypeOf` of one, or a
//!   name declared as one), and any `x.constructor(…)` call — calling a
//!   constructor without `new` only produces a value for a plain function,
//!   whose `constructor` is `Function`.
//!
//! The walk above goes by name. When it finds a reach, a second walk over the
//! module with its bindings resolved (swc `resolver`) decides it, so these are
//! no reach:
//!
//! - the bare name of a member inside its TypeScript enum's initializers
//!   (`Value = Function | Class` in `enum SymbolFlags`): that is the member;
//! - `E.Function` where `E` is the module's own enum: an enum object holds
//!   its members' values (the initializers, walked here) and nothing else;
//!   where `E` is an import binding it is no reach if the driver finds `E`
//!   bound to another module's enum
//!   (`eval_classifier::resolve_enum_member_receivers`);
//! - `x[k]` / `x.constructor` where `x` is a parameter or local that only
//!   shares its name with a function declared elsewhere in the module;
//! - `new C(..).eval(..)` / `c.eval(..)` (`const c = new C(..)`) where `C`
//!   is a sealed class of the module with a prototype method `eval` (or
//!   `Function`): the callee is that program method, neither a direct eval
//!   (the bare global `eval`, ECMA-262 IsDirectEval) nor a value that may be
//!   %eval% (see [`sealed_methods`]; chess `standins/gl_rules.ts` `Cond`);
//! - `globalThis[k]` / `f[k]` where the key is a symbol for the whole run, so
//!   never the string `"constructor"` ([`Scan::symbol_key`]): `Symbol.iterator`
//!   and the other well-known symbols, or a `const` initialized by a direct
//!   `Symbol(..)` / `Symbol.for(..)` call — exactly the reads and calls the
//!   lowering folds to the symbol intrinsics (`WellKnownSymbol`, `SymbolNew`,
//!   `SymbolFor`), so the binding holds what they produce. Where `k` is an
//!   import binding it is no reach if the driver finds it bound to another
//!   module's exported symbol const ([`symbol_exports`],
//!   `eval_classifier::resolve_deferred_import_bindings`). A CommonJS
//!   `const { k } = require(..)` reads a property of a mutable exports object
//!   and stays a reach.
//!
//! By name already: `Function.call.bind(..)`, `Function.apply.call(..)` and
//! the other `Function.{call,apply,bind}.{call,apply,bind}(..)` calls read
//! `Function.prototype.call` (or `apply`, `bind`) and call it on their
//! arguments: the constructor is never their receiver, so only the arguments
//! are scanned (undici `webidl`'s `Function.call.bind(..)`).
//!
//! Also by name: a member access that cannot hand on the value it names is
//! no reach, only its receiver and key are scanned ([`Scan::member_parts`]):
//!
//! - the target of a plain `=` store (`fn[k] = v`, `globalThis[k] = v`,
//!   `this.eval = v`): [[Set]] never yields the old value, and the
//!   assignment's value is its right side. A setter it may run receives the
//!   receiver and the stored value, never the property's old value. Compound
//!   and logical assignments (`+=`, `||=`, `??=`) and updates (`++`) read it
//!   first, and destructuring targets are left as they are;
//! - the operand of `typeof` and either side of `===` / `!==`: neither
//!   converts its operand nor runs program code on it (`==`, `instanceof`
//!   may: ToPrimitive, `Symbol.hasInstance`), and the result is a string or
//!   a boolean.

use std::collections::{HashMap, HashSet};
use swc_common::{GLOBALS, Globals, Mark, SyntaxContext};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitMutWith, VisitWith};

/// Record the module for the auto-optimize `dyn-eval` decision when it can
/// reach the `Function` constructor through a value.
pub(crate) fn pre_scan_function_ctor_reach(ast_module: &ast::Module, path: &str) {
    // Once any module reaches the constructor the answer cannot change.
    // (A module's deferred enum receivers are no such answer.)
    if crate::eval_classifier::function_ctor_reach_found() {
        return;
    }
    let exports = symbol_exports(ast_module, symbol_for_lowers_to_intrinsic());
    if !exports.is_empty() {
        crate::eval_classifier::note_symbol_exports(path, exports);
    }
    match module_reach(ast_module) {
        Reach::No => {}
        Reach::Yes => {
            crate::eval_classifier::note_dynamic_function_reachable();
            return;
        }
        Reach::Deferred(deferred) => crate::eval_classifier::defer_import_bindings(path, deferred),
    }
    // Constant `Function`/`eval` source is compiled as program code
    // (get-intrinsic's `(async function () {}).constructor`), so its value
    // uses count too.
    for source in crate::dynamic_code::constant_source_bodies(ast_module) {
        if let Ok(parsed) = perry_parser::parse_typescript(&source, "<static source>.cjs") {
            if module_reaches_function_ctor_value(&parsed) {
                crate::eval_classifier::note_dynamic_function_reachable();
                return;
            }
        }
    }
}

pub(crate) fn module_reaches_function_ctor_value(ast_module: &ast::Module) -> bool {
    let mut scan = Scan::default();
    ast_module.visit_with(&mut scan);
    scan.reached()
}

#[derive(Debug, PartialEq, Eq)]
enum Reach {
    No,
    Yes,
    /// Only `X.Function` reads on import bindings `X` (a reach unless each is
    /// bound to another module's enum) and `globalThis[k]` / `f[k]` reads with
    /// import bindings `k` (a reach unless each is bound to another module's
    /// symbol export).
    Deferred(crate::eval_classifier::DeferredImports),
}

/// Is `Symbol.for` the builtin on every path? Not when program code may
/// replace it ([`crate::patched_builtins::namespace_member_replaceable`]): the
/// lowering calls the live member then (`try_patched_builtin_call`), and so
/// may the generic arm of the facts lowering's pair. Outside a compile (unit
/// tests) nothing is replaced.
fn symbol_for_lowers_to_intrinsic() -> bool {
    !crate::patched_builtins::namespace_member_replaceable("Symbol", "for")
}

/// A direct call of the global `Symbol` that the lowering folds to a symbol
/// intrinsic: `Symbol(..)` (`SymbolNew`, `try_global_builtins`) or, when
/// `symbol_for` holds, `Symbol.for(..)` / `Symbol['for'](..)` without a
/// spread argument (`SymbolFor`). `is_global_symbol` decides that the callee
/// name is the global `Symbol`, not a binding of the program.
fn is_symbol_call(
    e: &ast::Expr,
    symbol_for: bool,
    is_global_symbol: &dyn Fn(&ast::Ident) -> bool,
) -> bool {
    let ast::Expr::Call(call) = peel(e) else {
        return false;
    };
    let ast::Callee::Expr(callee) = &call.callee else {
        return false;
    };
    match peel(callee) {
        ast::Expr::Ident(id) => id.sym.as_ref() == "Symbol" && is_global_symbol(id),
        ast::Expr::Member(m) => {
            symbol_for
                && member_prop_name(m) == Some("for")
                && call.args.iter().all(|a| a.spread.is_none())
                && matches!(peel(&m.obj), ast::Expr::Ident(id)
                    if id.sym.as_ref() == "Symbol" && is_global_symbol(id))
        }
        _ => false,
    }
}

/// The names under which the module exports a symbol for the whole run: a
/// module-scope `const` initialized by [`is_symbol_call`], exported by
/// `export const k = Symbol(..)` or `export { k }` / `export { k as e }`.
/// At module scope `Symbol` is the global unless the module itself declares
/// or imports that name. A `const` never changes and an import binding of it
/// cannot be assigned, so every importer reads that symbol.
fn symbol_exports(ast_module: &ast::Module, symbol_for: bool) -> Vec<String> {
    let mut declares_symbol = false;
    // Module-scope `const` names: is the initializer a symbol call?
    let mut symbol_consts: HashMap<String, bool> = HashMap::new();
    // (local, exported) names.
    let mut exported: Vec<(String, String)> = Vec::new();
    for item in &ast_module.body {
        let (decl, is_export) = match item {
            ast::ModuleItem::Stmt(ast::Stmt::Decl(decl)) => (decl, false),
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(e)) => (&e.decl, true),
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(i)) => {
                for spec in &i.specifiers {
                    let local = match spec {
                        ast::ImportSpecifier::Named(n) => &n.local,
                        ast::ImportSpecifier::Default(d) => &d.local,
                        ast::ImportSpecifier::Namespace(n) => &n.local,
                    };
                    declares_symbol |= local.sym.as_ref() == "Symbol";
                }
                continue;
            }
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::TsImportEquals(i)) => {
                declares_symbol |= i.id.sym.as_ref() == "Symbol";
                continue;
            }
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDefaultDecl(d)) => {
                let ident = match &d.decl {
                    ast::DefaultDecl::Fn(f) => f.ident.as_ref(),
                    ast::DefaultDecl::Class(c) => c.ident.as_ref(),
                    ast::DefaultDecl::TsInterfaceDecl(_) => None,
                };
                declares_symbol |= ident.is_some_and(|i| i.sym.as_ref() == "Symbol");
                continue;
            }
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportNamed(n)) if n.src.is_none() => {
                for spec in &n.specifiers {
                    let ast::ExportSpecifier::Named(ns) = spec else {
                        continue;
                    };
                    let ast::ModuleExportName::Ident(orig) = &ns.orig else {
                        continue;
                    };
                    let name = match &ns.exported {
                        None => orig.sym.to_string(),
                        Some(ast::ModuleExportName::Ident(e)) => e.sym.to_string(),
                        Some(ast::ModuleExportName::Str(s)) => match s.value.as_str() {
                            Some(v) => v.to_string(),
                            None => continue,
                        },
                    };
                    exported.push((orig.sym.to_string(), name));
                }
                continue;
            }
            _ => continue,
        };
        match decl {
            ast::Decl::Var(v) => {
                for d in &v.decls {
                    let mut ids: Vec<ast::Id> = Vec::new();
                    collect_pat_ids(&d.name, &mut ids);
                    declares_symbol |= ids.iter().any(|id| id.0.as_ref() == "Symbol");
                    for id in &ids {
                        if is_export {
                            exported.push((id.0.to_string(), id.0.to_string()));
                        }
                    }
                    if let (ast::VarDeclKind::Const, ast::Pat::Ident(b), Some(init)) =
                        (v.kind, &d.name, &d.init)
                    {
                        symbol_consts.insert(
                            b.id.sym.to_string(),
                            is_symbol_call(init, symbol_for, &|_| true),
                        );
                    }
                }
            }
            ast::Decl::Fn(f) => declares_symbol |= f.ident.sym.as_ref() == "Symbol",
            ast::Decl::Class(c) => declares_symbol |= c.ident.sym.as_ref() == "Symbol",
            ast::Decl::TsEnum(e) => declares_symbol |= e.id.sym.as_ref() == "Symbol",
            ast::Decl::Using(u) => {
                for d in &u.decls {
                    let mut ids: Vec<ast::Id> = Vec::new();
                    collect_pat_ids(&d.name, &mut ids);
                    declares_symbol |= ids.iter().any(|id| id.0.as_ref() == "Symbol");
                }
            }
            ast::Decl::TsModule(_) | ast::Decl::TsInterface(_) | ast::Decl::TsTypeAlias(_) => {}
        }
    }
    if declares_symbol {
        return Vec::new();
    }
    let mut out: Vec<String> = exported
        .into_iter()
        .filter(|(local, _)| symbol_consts.get(local).copied().unwrap_or(false))
        .map(|(_, name)| name)
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The binding identifiers a pattern declares.
fn collect_pat_ids(pat: &ast::Pat, out: &mut Vec<ast::Id>) {
    match pat {
        ast::Pat::Ident(b) => out.push(b.id.to_id()),
        ast::Pat::Array(a) => a
            .elems
            .iter()
            .flatten()
            .for_each(|p| collect_pat_ids(p, out)),
        ast::Pat::Object(o) => {
            for prop in &o.props {
                match prop {
                    ast::ObjectPatProp::KeyValue(kv) => collect_pat_ids(&kv.value, out),
                    ast::ObjectPatProp::Assign(a) => out.push(a.key.id.to_id()),
                    ast::ObjectPatProp::Rest(r) => collect_pat_ids(&r.arg, out),
                }
            }
        }
        ast::Pat::Rest(r) => collect_pat_ids(&r.arg, out),
        ast::Pat::Assign(a) => collect_pat_ids(&a.left, out),
        ast::Pat::Expr(_) | ast::Pat::Invalid(_) => {}
    }
}

fn module_reach(ast_module: &ast::Module) -> Reach {
    if !module_reaches_function_ctor_value(ast_module) {
        return Reach::No;
    }
    // The walk by name found a reach: decide it with the bindings resolved.
    GLOBALS.set(&Globals::new(), || {
        let mut module = ast_module.clone();
        let unresolved = Mark::new();
        module.visit_mut_with(&mut swc_ecma_transforms_base::resolver(
            unresolved,
            Mark::new(),
            true,
        ));
        let mut scan = Scan {
            resolved: true,
            unresolved: SyntaxContext::empty().apply_mark(unresolved),
            symbol_for: symbol_for_lowers_to_intrinsic(),
            ..Scan::default()
        };
        module.visit_with(&mut scan);
        if scan.reached() {
            return Reach::Yes;
        }
        let mut deferred = crate::eval_classifier::DeferredImports::default();
        for (receiver, key) in &scan.keyed_reads {
            // `with` may turn the key's name into a property of its object.
            if !scan.has_with && scan.symbol_consts.contains(key) {
                continue;
            }
            // `x[k]` on an identifier is a reach when `x` is a function.
            if receiver
                .as_ref()
                .is_some_and(|r| !scan.function_names.contains(r))
            {
                continue;
            }
            if scan.has_with || !scan.import_ids.contains(key) {
                return Reach::Yes;
            }
            let name = key.0.to_string();
            if !deferred.symbol_keys.contains(&name) {
                deferred.symbol_keys.push(name);
            }
        }
        let names = &mut deferred.enum_receivers;
        for (c, name) in &scan.new_receivers {
            if !scan.class_method(c, name) {
                return Reach::Yes;
            }
        }
        for (r, name) in &scan.member_receivers {
            if scan.enum_ids.contains(r) || scan.instance_method(r, name) {
                continue;
            }
            if !scan.import_ids.contains(r) {
                return Reach::Yes;
            }
            let name = r.0.to_string();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        if deferred == crate::eval_classifier::DeferredImports::default() {
            Reach::No
        } else {
            Reach::Deferred(deferred)
        }
    })
}

#[derive(Default)]
struct Scan {
    found: bool,
    /// Bindings are resolved (`module_reach`): an identifier is its binding
    /// (name and syntax context), not its name.
    resolved: bool,
    /// Bindings declared as a function / class, or initialized with a
    /// function, arrow or class expression.
    function_names: HashSet<ast::Id>,
    /// Identifiers whose `.constructor` is read. Resolved against
    /// `function_names` after the walk, since declarations hoist.
    constructor_receivers: Vec<ast::Id>,
    function_aliases: Vec<(ast::Id, ast::Id)>,
    /// Member names of the enclosing TypeScript enums, innermost last.
    enum_members: Vec<HashSet<String>>,
    /// The module's enum bindings.
    enum_ids: HashSet<ast::Id>,
    /// The module's value import bindings (named and default).
    import_ids: HashSet<ast::Id>,
    /// Receivers of `X.Function` / `X.eval` (resolved walk only).
    member_receivers: Vec<(ast::Id, String)>,
    /// `new C(..).Function` / `new C(..).eval` reads: (C, member name)
    /// (resolved walk only, as the fields below).
    new_receivers: Vec<(ast::Id, String)>,
    /// References of each binding: its declaration, reads, writes, exports
    /// (types aside: they do not run).
    refs: HashMap<ast::Id, usize>,
    /// `new C(..)` callees.
    news: HashMap<ast::Id, usize>,
    /// `x.m(..)` calls: (x, m).
    method_calls: Vec<(ast::Id, String)>,
    /// `x = new C(..)` declarators: x -> C.
    instances: HashMap<ast::Id, ast::Id>,
    /// The module's sealed classes ([`sealed_methods`]) and their prototype
    /// method names.
    sealed: HashMap<ast::Id, HashSet<String>>,
    /// `export class C`.
    exported: HashSet<ast::Id>,
    /// The syntax context of an identifier no binding of the module declares
    /// (a global), in the resolved walk.
    unresolved: SyntaxContext,
    /// `Symbol.for(..)` lowers to the `SymbolFor` intrinsic
    /// ([`symbol_for_lowers_to_intrinsic`]).
    symbol_for: bool,
    /// `const` bindings initialized by [`is_symbol_call`] (resolved walk).
    symbol_consts: HashSet<ast::Id>,
    /// `x[k]` reads that reach the constructor unless the key `k` holds a
    /// symbol (resolved walk): (`Some(x)` for an identifier receiver, which
    /// reaches only when `x` is a function; `None` for `globalThis`, `global`
    /// or a function expression), `k`.
    keyed_reads: Vec<(Option<ast::Id>, ast::Id)>,
    /// A `with` statement: names inside may be properties of its object.
    has_with: bool,
}

impl Scan {
    fn reached(&mut self) -> bool {
        // Aliases may precede their declaration or be assigned later. Keep
        // every possible function source; a reassignment only makes this
        // conservative.
        loop {
            let before = self.function_names.len();
            for (binding, source) in &self.function_aliases {
                if self.function_names.contains(source) {
                    self.function_names.insert(binding.clone());
                }
            }
            if self.function_names.len() == before {
                break;
            }
        }
        self.found
            || self
                .constructor_receivers
                .iter()
                .any(|id| self.function_names.contains(id))
    }

    /// `new C(..).name` reads the program method `C.prototype.name`: `C` is
    /// sealed with that method and only `new C(..)` names it (no export, no
    /// `C.prototype`, no reassignment), so nothing replaces the method.
    fn class_method(&self, c: &ast::Id, name: &str) -> bool {
        !self.exported.contains(c)
            && self.refs.get(c).copied().unwrap_or(0) == 1 + self.news.get(c).copied().unwrap_or(0)
            && self.sealed.get(c).is_some_and(|m| m.contains(name))
    }

    /// `x.name` reads the program method of the sealed class `C` when `x` is
    /// declared `x = new C(..)` and every other reference of `x` calls one of
    /// `C`'s methods (`x.m(..)`): the instance is never handed out, so
    /// nothing re-parents it or gives it an own property.
    fn instance_method(&self, x: &ast::Id, name: &str) -> bool {
        let Some(c) = self.instances.get(x) else {
            return false;
        };
        let Some(methods) = self.sealed.get(c) else {
            return false;
        };
        let calls: Vec<&str> = self
            .method_calls
            .iter()
            .filter(|(r, _)| r == x)
            .map(|(_, m)| m.as_str())
            .collect();
        self.class_method(c, name)
            && self.refs.get(x).copied().unwrap_or(0) == 1 + calls.len()
            && calls.iter().all(|m| methods.contains(*m))
    }

    /// A member access that hands on no value (a plain store's target, the
    /// operand of `typeof`, a side of `===` / `!==`; module docs): only its
    /// receiver and computed key run code that may reach the constructor.
    fn member_parts(&mut self, m: &ast::MemberExpr) {
        m.obj.visit_with(self);
        if let ast::MemberProp::Computed(c) = &m.prop {
            c.expr.visit_with(self);
        }
    }

    /// The bare name of a member of an enclosing enum, inside its body.
    fn is_enum_member(&self, name: &str) -> bool {
        self.enum_members.last().is_some_and(|m| m.contains(name))
    }

    /// `Symbol` here is the global, not a binding of the module (resolved
    /// walk; the lowering's `shadows_unqualified_global("Symbol")`).
    fn is_global_symbol(&self, id: &ast::Ident) -> bool {
        self.resolved && id.ctxt == self.unresolved
    }

    /// What a computed key that is not a literal says about `"constructor"`
    /// (resolved walk only; by name every such key may be it).
    fn symbol_key(&self, key: &ast::Expr) -> SymbolKey {
        if !self.resolved {
            return SymbolKey::Unknown;
        }
        match peel(key) {
            // `Symbol.iterator`: the lowering's `WellKnownSymbol` fold
            // (`try_fold_symbol_well_known_member`).
            ast::Expr::Member(m) => match (peel(&m.obj), &m.prop) {
                (ast::Expr::Ident(s), ast::MemberProp::Ident(p))
                    if s.sym.as_ref() == "Symbol"
                        && self.is_global_symbol(s)
                        && perry_abi::well_known_symbol_number(p.sym.as_ref()).is_some() =>
                {
                    SymbolKey::Symbol
                }
                _ => SymbolKey::Unknown,
            },
            ast::Expr::Ident(k) => SymbolKey::Binding(k.to_id()),
            _ => SymbolKey::Unknown,
        }
    }
}

/// [`Scan::symbol_key`].
enum SymbolKey {
    /// A symbol, never `"constructor"`.
    Symbol,
    /// The binding's value: a symbol if it is a symbol const (decided after
    /// the walk, since declarations hoist).
    Binding(ast::Id),
    Unknown,
}

/// `Function.call` / `Function.apply` / `Function.bind`.
fn is_function_method(e: &ast::Expr) -> bool {
    matches!(peel(e), ast::Expr::Member(m)
        if is_ident(&m.obj, "Function")
            && matches!(member_prop_name(m), Some("call" | "apply" | "bind")))
}

fn peel(mut e: &ast::Expr) -> &ast::Expr {
    loop {
        match e {
            ast::Expr::Paren(p) => e = &p.expr,
            ast::Expr::TsAs(x) => e = &x.expr,
            ast::Expr::TsTypeAssertion(x) => e = &x.expr,
            ast::Expr::TsNonNull(x) => e = &x.expr,
            ast::Expr::TsConstAssertion(x) => e = &x.expr,
            ast::Expr::TsSatisfies(x) => e = &x.expr,
            _ => return e,
        }
    }
}

fn is_ident(e: &ast::Expr, name: &str) -> bool {
    matches!(peel(e), ast::Expr::Ident(id) if id.sym.as_ref() == name)
}

/// The static name of a member property: `.name` or `["name"]`.
fn member_prop_name(m: &ast::MemberExpr) -> Option<&str> {
    match &m.prop {
        ast::MemberProp::Ident(id) => Some(id.sym.as_ref()),
        ast::MemberProp::Computed(c) => match peel(&c.expr) {
            ast::Expr::Lit(ast::Lit::Str(s)) => s.value.as_str(),
            _ => None,
        },
        ast::MemberProp::PrivateName(_) => None,
    }
}

/// `recv` when `e` is a plain `recv.constructor` read.
fn constructor_read_receiver(e: &ast::Expr) -> Option<&ast::Expr> {
    match peel(e) {
        ast::Expr::Member(m) if member_prop_name(m) == Some("constructor") => Some(m.obj.as_ref()),
        _ => None,
    }
}

fn is_function_like(e: &ast::Expr) -> bool {
    match peel(e) {
        ast::Expr::Fn(_) | ast::Expr::Arrow(_) | ast::Expr::Class(_) => true,
        // `Function.constructor`, `Function.prototype.constructor`.
        ast::Expr::Ident(id) => id.sym.as_ref() == "Function",
        ast::Expr::Member(m) => match member_prop_name(m) {
            Some("prototype") => is_ident(&m.obj, "Function"),
            Some("__proto__") => is_function_like(&m.obj),
            _ => false,
        },
        // `Object.getPrototypeOf(async function () {})` — the AsyncFunction /
        // GeneratorFunction constructor idiom.
        ast::Expr::Call(call) => {
            let ast::Callee::Expr(callee) = &call.callee else {
                return false;
            };
            let ast::Expr::Member(m) = peel(callee) else {
                return false;
            };
            member_prop_name(m) == Some("getPrototypeOf")
                && (is_ident(&m.obj, "Object") || is_ident(&m.obj, "Reflect"))
                && call.args.first().is_some_and(|a| is_function_like(&a.expr))
        }
        _ => false,
    }
}

impl Visit for Scan {
    fn visit_expr(&mut self, expr: &ast::Expr) {
        if self.found {
            return;
        }
        if let ast::Expr::Ident(id) = expr {
            if self.resolved {
                *self.refs.entry(id.to_id()).or_default() += 1;
            }
            if matches!(id.sym.as_ref(), "Function" | "eval") && !self.is_enum_member(&id.sym) {
                self.found = true;
            }
            return;
        }
        expr.visit_children_with(self);
    }

    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        if let ast::Callee::Expr(callee) = &call.callee {
            let callee = peel(callee);
            let literal_ctor_call = is_ident(callee, "Function")
                || is_ident(callee, "eval")
                || matches!(callee, ast::Expr::Member(m)
                    if is_ident(&m.obj, "Function")
                        && matches!(member_prop_name(m), Some("call" | "apply")));
            // `Function.call.bind(..)` and the like call
            // `Function.prototype.call` (`apply`, `bind`) on the arguments.
            let function_method_call = matches!(callee, ast::Expr::Member(m)
                if is_function_method(&m.obj)
                    && matches!(member_prop_name(m), Some("call" | "apply" | "bind")));
            if literal_ctor_call || function_method_call {
                call.args.visit_with(self);
                return;
            }
            if let ast::Expr::Member(m) = callee {
                if member_prop_name(m) == Some("constructor") && !call.args.is_empty() {
                    self.found = true;
                    return;
                }
                if let (true, ast::Expr::Ident(x), Some(name)) =
                    (self.resolved, peel(&m.obj), member_prop_name(m))
                {
                    self.method_calls.push((x.to_id(), name.to_string()));
                }
            }
        }
        call.visit_children_with(self);
    }

    fn visit_new_expr(&mut self, new_expr: &ast::NewExpr) {
        if let (true, ast::Expr::Ident(c)) = (self.resolved, peel(&new_expr.callee)) {
            *self.news.entry(c.to_id()).or_default() += 1;
        }
        if is_ident(&new_expr.callee, "Function") {
            new_expr.args.visit_with(self);
            return;
        }
        new_expr.visit_children_with(self);
    }

    fn visit_member_expr(&mut self, m: &ast::MemberExpr) {
        match member_prop_name(m) {
            Some(name @ ("Function" | "eval")) => {
                if self.resolved {
                    match peel(&m.obj) {
                        ast::Expr::Ident(id) => {
                            self.member_receivers.push((id.to_id(), name.to_string()));
                            m.obj.visit_with(self);
                            return;
                        }
                        ast::Expr::New(n) => {
                            if let ast::Expr::Ident(c) = peel(&n.callee) {
                                self.new_receivers.push((c.to_id(), name.to_string()));
                                m.obj.visit_with(self);
                                return;
                            }
                        }
                        _ => {}
                    }
                }
                self.found = true;
                return;
            }
            Some("constructor") => {
                if is_function_like(&m.obj) {
                    self.found = true;
                    return;
                }
                if let ast::Expr::Ident(id) = peel(&m.obj) {
                    self.constructor_receivers.push(id.to_id());
                }
            }
            Some("prototype" | "name" | "length") if is_ident(&m.obj, "Function") => return,
            // `x.constructor.name` only inspects the constructor.
            Some("name") => {
                if let Some(receiver) = constructor_read_receiver(&m.obj) {
                    receiver.visit_with(self);
                    return;
                }
            }
            _ => {}
        }
        if let ast::MemberProp::Computed(c) = &m.prop {
            if !matches!(peel(&c.expr), ast::Expr::Lit(_)) {
                // An unknown property of a function may be `constructor`.
                // The interpreter must be installed even when its spelling
                // is computed; the class run-once boundary also consumes this
                // existing deferred-code fact.
                let receiver = if is_ident(&m.obj, "globalThis")
                    || is_ident(&m.obj, "global")
                    || is_function_like(&m.obj)
                {
                    None
                } else if let ast::Expr::Ident(id) = peel(&m.obj) {
                    Some(id.to_id())
                } else {
                    // Not a receiver this rule looks at.
                    m.visit_children_with(self);
                    return;
                };
                match (self.symbol_key(&c.expr), receiver) {
                    (SymbolKey::Symbol, _) => {}
                    (SymbolKey::Binding(key), receiver) => self.keyed_reads.push((receiver, key)),
                    (SymbolKey::Unknown, Some(id)) => self.constructor_receivers.push(id),
                    (SymbolKey::Unknown, None) => {
                        self.found = true;
                        return;
                    }
                }
            }
        }
        m.visit_children_with(self);
    }

    fn visit_unary_expr(&mut self, u: &ast::UnaryExpr) {
        if u.op == ast::UnaryOp::TypeOf {
            if is_ident(&u.arg, "Function") || is_ident(&u.arg, "eval") {
                return;
            }
            // `typeof globalThis[name]`: the value is only typed.
            if let ast::Expr::Member(m) = peel(&u.arg) {
                self.member_parts(m);
                return;
            }
        }
        u.visit_children_with(self);
    }

    fn visit_bin_expr(&mut self, b: &ast::BinExpr) {
        if matches!(
            b.op,
            ast::BinaryOp::InstanceOf
                | ast::BinaryOp::EqEq
                | ast::BinaryOp::NotEq
                | ast::BinaryOp::EqEqEq
                | ast::BinaryOp::NotEqEq
        ) {
            let strict = matches!(b.op, ast::BinaryOp::EqEqEq | ast::BinaryOp::NotEqEq);
            for side in [&b.left, &b.right] {
                if is_ident(side, "Function") {
                    continue;
                }
                // `jsep[prop] === undefined`: strict equality only compares.
                if let (true, ast::Expr::Member(m)) = (strict, peel(side)) {
                    self.member_parts(m);
                    continue;
                }
                // `x.constructor === Y` compares the constructor, it does not
                // hand it on.
                match constructor_read_receiver(side) {
                    Some(receiver) => receiver.visit_with(self),
                    None => side.as_ref().visit_with(self),
                }
            }
            return;
        }
        b.visit_children_with(self);
    }

    fn visit_prop(&mut self, p: &ast::Prop) {
        if let ast::Prop::Shorthand(id) = p {
            if matches!(id.sym.as_ref(), "Function" | "eval") {
                self.found = true;
                return;
            }
        }
        p.visit_children_with(self);
    }

    fn visit_object_pat_prop(&mut self, p: &ast::ObjectPatProp) {
        let key_is_function = match p {
            ast::ObjectPatProp::KeyValue(kv) => match &kv.key {
                ast::PropName::Ident(id) => id.sym.as_ref() == "Function",
                ast::PropName::Str(s) => s.value.as_str() == Some("Function"),
                _ => false,
            },
            ast::ObjectPatProp::Assign(a) => a.key.id.sym.as_ref() == "Function",
            ast::ObjectPatProp::Rest(_) => false,
        };
        if key_is_function {
            self.found = true;
            return;
        }
        p.visit_children_with(self);
    }

    fn visit_ts_enum_decl(&mut self, e: &ast::TsEnumDecl) {
        self.enum_ids.insert(e.id.to_id());
        let members = e
            .members
            .iter()
            .filter_map(|m| match &m.id {
                ast::TsEnumMemberId::Ident(i) => Some(i.sym.to_string()),
                ast::TsEnumMemberId::Str(s) => s.value.as_str().map(str::to_string),
            })
            .collect();
        self.enum_members.push(members);
        e.visit_children_with(self);
        self.enum_members.pop();
    }

    fn visit_import_decl(&mut self, d: &ast::ImportDecl) {
        if d.type_only {
            return;
        }
        for spec in &d.specifiers {
            match spec {
                ast::ImportSpecifier::Named(n) if !n.is_type_only => {
                    self.import_ids.insert(n.local.to_id());
                }
                ast::ImportSpecifier::Default(d) => {
                    self.import_ids.insert(d.local.to_id());
                }
                _ => {}
            }
        }
    }

    fn visit_fn_decl(&mut self, f: &ast::FnDecl) {
        self.function_names.insert(f.ident.to_id());
        f.visit_children_with(self);
    }

    fn visit_class_decl(&mut self, c: &ast::ClassDecl) {
        self.function_names.insert(c.ident.to_id());
        if self.resolved {
            if let Some(methods) = sealed_methods(&c.class) {
                self.sealed.insert(c.ident.to_id(), methods);
            }
        }
        c.visit_children_with(self);
    }

    fn visit_var_decl(&mut self, v: &ast::VarDecl) {
        if self.resolved && v.kind == ast::VarDeclKind::Const {
            let symbols: Vec<ast::Id> = v
                .decls
                .iter()
                .filter_map(|d| match (&d.name, &d.init) {
                    (ast::Pat::Ident(binding), Some(init))
                        if is_symbol_call(init, self.symbol_for, &|id| {
                            self.is_global_symbol(id)
                        }) =>
                    {
                        Some(binding.id.to_id())
                    }
                    _ => None,
                })
                .collect();
            self.symbol_consts.extend(symbols);
        }
        v.visit_children_with(self);
    }

    fn visit_with_stmt(&mut self, w: &ast::WithStmt) {
        self.has_with = true;
        w.visit_children_with(self);
    }

    fn visit_var_declarator(&mut self, d: &ast::VarDeclarator) {
        if let (ast::Pat::Ident(binding), Some(init)) = (&d.name, &d.init) {
            if matches!(
                peel(init),
                ast::Expr::Fn(_) | ast::Expr::Arrow(_) | ast::Expr::Class(_)
            ) {
                self.function_names.insert(binding.id.to_id());
            }
            if let ast::Expr::Ident(source) = peel(init) {
                self.function_aliases
                    .push((binding.id.to_id(), source.to_id()));
            }
            if let (true, ast::Expr::New(n)) = (self.resolved, peel(init)) {
                if let ast::Expr::Ident(c) = peel(&n.callee) {
                    self.instances.insert(binding.id.to_id(), c.to_id());
                }
            }
        }
        d.visit_children_with(self);
    }

    fn visit_ident(&mut self, id: &ast::Ident) {
        if self.resolved {
            *self.refs.entry(id.to_id()).or_default() += 1;
        }
    }

    fn visit_export_decl(&mut self, d: &ast::ExportDecl) {
        if let ast::Decl::Class(c) = &d.decl {
            self.exported.insert(c.ident.to_id());
        }
        d.visit_children_with(self);
    }

    /// Types do not run.
    fn visit_ts_type(&mut self, _: &ast::TsType) {}

    fn visit_assign_expr(&mut self, a: &ast::AssignExpr) {
        // `createDebug[key] = env[key]`: a plain store names no value.
        if let (
            ast::AssignOp::Assign,
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(m)),
        ) = (a.op, &a.left)
        {
            self.member_parts(m);
            a.right.visit_with(self);
            return;
        }
        if let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(binding)) = &a.left {
            match peel(&a.right) {
                ast::Expr::Fn(_) | ast::Expr::Arrow(_) | ast::Expr::Class(_) => {
                    self.function_names.insert(binding.id.to_id());
                }
                ast::Expr::Ident(source) => self
                    .function_aliases
                    .push((binding.id.to_id(), source.to_id())),
                _ => {}
            }
        }
        a.visit_children_with(self);
    }
}

/// A static member key: `k` or `'k'`.
fn static_key(key: &ast::PropName) -> Option<String> {
    match key {
        ast::PropName::Ident(id) => Some(id.sym.to_string()),
        ast::PropName::Str(s) => s.value.as_str().map(str::to_string),
        _ => None,
    }
}

/// The prototype method names of a class whose instances stay its own until
/// the program hands them out:
///
/// - no superclass: `new C` creates the object, with prototype
///   `C.prototype` (a base constructor may return any object), and its
///   constructor returns no value;
/// - no computed member key, no own field named like a method (it would
///   shadow it), no auto-accessor;
/// - its body (constructor, methods, fields, static members) uses `this`
///   only as `this.k` with a static `k` other than `__proto__`,
///   `prototype`, `constructor`, calls only its own methods on it
///   (`this.m(..)`), never assigns `this.m` for a method `m`, and never puts
///   `this.k` in a destructuring target, nested class or `super` reference.
///
/// Then the code that runs on an instance before the program has it is the
/// class body, which neither re-parents it, copies onto it, nor hands it to
/// other code. The scan's other rules catch every read of the intrinsics by
/// name, so a method of the class is a program function.
fn sealed_methods(class: &ast::Class) -> Option<HashSet<String>> {
    if class.super_class.is_some() {
        return None;
    }
    let mut methods = HashSet::new();
    let mut fields = HashSet::new();
    for member in &class.body {
        match member {
            ast::ClassMember::Constructor(c) => {
                for p in &c.params {
                    if let ast::ParamOrTsParamProp::TsParamProp(tp) = p {
                        let id = match &tp.param {
                            ast::TsParamPropParam::Ident(b) => &b.id,
                            ast::TsParamPropParam::Assign(a) => match &*a.left {
                                ast::Pat::Ident(b) => &b.id,
                                _ => return None,
                            },
                        };
                        fields.insert(id.sym.to_string());
                    }
                }
                if let Some(body) = &c.body {
                    let mut r = ReturnsValue(false);
                    body.visit_with(&mut r);
                    if r.0 {
                        return None;
                    }
                }
            }
            ast::ClassMember::Method(m) => {
                let k = static_key(&m.key)?;
                if !m.is_static {
                    methods.insert(k);
                }
            }
            ast::ClassMember::ClassProp(p) => {
                let k = static_key(&p.key)?;
                if !p.is_static {
                    fields.insert(k);
                }
            }
            ast::ClassMember::PrivateMethod(_)
            | ast::ClassMember::PrivateProp(_)
            | ast::ClassMember::StaticBlock(_)
            | ast::ClassMember::TsIndexSignature(_)
            | ast::ClassMember::Empty(_) => {}
            _ => return None,
        }
    }
    if !methods.is_disjoint(&fields) {
        return None;
    }
    let mut walk = ThisUses {
        methods: &methods,
        ok: true,
        stored: HashSet::new(),
        in_target: false,
    };
    for member in &class.body {
        match member {
            ast::ClassMember::Method(m) => m.function.visit_children_with(&mut walk),
            ast::ClassMember::PrivateMethod(m) => m.function.visit_children_with(&mut walk),
            other => other.visit_children_with(&mut walk),
        }
    }
    (walk.ok && walk.stored.is_disjoint(&methods)).then_some(methods)
}

/// A `return <value>` of the function body walked (nested functions,
/// arrows and classes return their own).
struct ReturnsValue(bool);

impl Visit for ReturnsValue {
    fn visit_function(&mut self, _: &ast::Function) {}
    fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {}
    fn visit_class(&mut self, _: &ast::Class) {}
    fn visit_return_stmt(&mut self, r: &ast::ReturnStmt) {
        if r.arg.is_some() {
            self.0 = true;
        }
    }
}

/// The `this` uses of a class body ([`sealed_methods`]). Nested
/// non-arrow functions bind their own `this`.
struct ThisUses<'a> {
    methods: &'a HashSet<String>,
    ok: bool,
    /// `this.k = v` keys.
    stored: HashSet<String>,
    /// Inside a destructuring or for-in/of target.
    in_target: bool,
}

impl ThisUses<'_> {
    /// `this.k`: the static key `k`, unless it reaches the prototype.
    fn this_key<'m>(&mut self, m: &'m ast::MemberExpr) -> Option<&'m str> {
        if !matches!(peel(&m.obj), ast::Expr::This(_)) {
            return None;
        }
        match &m.prop {
            ast::MemberProp::Ident(k)
                if !matches!(k.sym.as_ref(), "__proto__" | "prototype" | "constructor") =>
            {
                Some(k.sym.as_ref())
            }
            ast::MemberProp::PrivateName(_) => Some(""),
            _ => {
                self.ok = false;
                Some("")
            }
        }
    }
}

impl Visit for ThisUses<'_> {
    fn visit_function(&mut self, _: &ast::Function) {}
    fn visit_class(&mut self, _: &ast::Class) {
        self.ok = false;
    }
    fn visit_super_prop_expr(&mut self, _: &ast::SuperPropExpr) {
        self.ok = false;
    }
    fn visit_expr(&mut self, e: &ast::Expr) {
        if let ast::Expr::This(_) = e {
            // A bare `this`: the instance is handed to other code.
            self.ok = false;
            return;
        }
        e.visit_children_with(self);
    }
    fn visit_member_expr(&mut self, m: &ast::MemberExpr) {
        if self.this_key(m).is_some() {
            if self.in_target {
                self.ok = false;
            }
            return;
        }
        m.visit_children_with(self);
    }
    fn visit_call_expr(&mut self, c: &ast::CallExpr) {
        if let ast::Callee::Expr(callee) = &c.callee {
            if let ast::Expr::Member(m) = peel(callee) {
                if let Some(k) = self.this_key(m) {
                    if !self.methods.contains(k) {
                        self.ok = false;
                    }
                    c.args.visit_with(self);
                    return;
                }
            }
        }
        c.visit_children_with(self);
    }
    fn visit_assign_expr(&mut self, a: &ast::AssignExpr) {
        match &a.left {
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(m)) => {
                if let Some(k) = self.this_key(m) {
                    self.stored.insert(k.to_string());
                }
            }
            ast::AssignTarget::Pat(_) => {
                let outer = std::mem::replace(&mut self.in_target, true);
                a.left.visit_with(self);
                self.in_target = outer;
                a.right.visit_with(self);
                return;
            }
            _ => {}
        }
        a.visit_children_with(self);
    }
    fn visit_for_head(&mut self, h: &ast::ForHead) {
        let outer = std::mem::replace(&mut self.in_target, matches!(h, ast::ForHead::Pat(_)));
        h.visit_children_with(self);
        self.in_target = outer;
    }
}

#[cfg(test)]
mod tests {
    use super::module_reaches_function_ctor_value;

    fn reaches(source: &str) -> bool {
        let module = perry_parser::parse_typescript(source, "function-ctor-reach.ts")
            .unwrap_or_else(|e| panic!("fixture must parse: {e}\n{source}"));
        module_reaches_function_ctor_value(&module)
    }

    #[test]
    fn value_uses_of_the_constructor_reach_it() {
        for source in [
            "const F = Function; new F('a', 'return a');",
            "const F: any = Function; F('return 1');",
            "Reflect.construct(Function, ['return 1']);",
            "module.exports = Function;",
            "Function.bind(null, 'a')('return a');",
            "new (globalThis.Function)('return 1');",
            "new globalThis['Function']('return 1');",
            "function lodash(context: any) { var Function = context.Function; }",
            "const { Function: F } = globalThis;",
            "const { Function } = globalThis as any;",
            "const o = { Function };",
            "new (globalThis['Func' + 'tion'])('return 1');",
            "const k = 'Function'; global[k];",
            "class X extends Function {}",
            "(function () {}).constructor('return 1');",
            "const AsyncFunction = Object.getPrototypeOf(async function () {}).constructor;",
            "const G = (function* () {}).constructor;",
            "function f() {} const F = f.constructor;",
            "const g = () => 1; const F = (g as any).constructor;",
            "declare const x: any; x.constructor('return 1');",
            "const F = Function.prototype.constructor;",
            "Function.call.bind(Function);",
            "const k = ['con','structor'].join(''); (() => 0)[k]('return 1');",
            "declare const k: string; function f() {} const alias = f; alias[k];",
            "declare const k: string; const alias = f; function f() {} alias[k];",
            "declare const k: string; let alias; alias = () => 0; alias[k];",
            "(Function as any)?.bind(null);",
        ] {
            assert!(
                reaches(source),
                "must reach the Function constructor: {source}"
            );
        }
    }

    /// The common non-constructing uses must stay free: they are everywhere in
    /// npm code, and each one linking the interpreter would grow the binary.
    #[test]
    fn non_constructing_uses_do_not_reach_it() {
        for source in [
            "console.log('hello');",
            "const s = Function.prototype.toString.call(() => 1);",
            "const bind = Function.prototype.bind;",
            "const n = Function.name + Function.length;",
            "const t = typeof Function;",
            "declare const v: unknown; const ok = v instanceof Function;",
            "declare const c: unknown; const same = c === Function || Function !== c;",
            "class A { clone() { return new (this.constructor as any)(); } }",
            "declare const o: any; const C = o.constructor; const k = o.constructor.name;",
            "const f = () => 1; const same = f.constructor === Function;",
            "function g() {} const n = g.constructor.name;",
            "const n = (async function () {}).constructor.name;",
            "const g = globalThis['process'];",
            "declare const self: any, key: string; self[key];",
            "let x: Function = () => 1;",
            "const f = () => 1; f[0]; f['length'];",
            "declare const values: number[], key: number; values[key];",
            // Literal constructor sites are recorded by their own lowering.
            "new Function('a', 'return a');",
            "Function('return 1');",
            "declare const body: string; Function.apply(null, ['a', body]);",
            "declare const body: string; Function.call(null, 'a', body);",
        ] {
            assert!(
                !reaches(source),
                "must not reach the Function constructor: {source}"
            );
        }
    }

    #[test]
    fn literal_constructor_arguments_are_still_scanned() {
        assert!(reaches("new Function(Function.bind(null), 'return 1');"));
        assert!(reaches("Function('a', (globalThis as any).Function);"));
    }

    /// PRESCAN2: the Storage rungs' false triggers. A plain store's target, a
    /// `typeof` operand and a `===` / `!==` side hand on no value.
    #[test]
    fn stores_typeof_and_strict_compares_hand_on_no_value() {
        for source in [
            // debug src/common.js, protobufjs src/common.js, wrappy, ws.
            "function createDebug() {} declare const env: any; \
             Object.keys(env).forEach(key => { createDebug[key] = env[key]; });",
            "function common(name: string, json: any) { common[name] = json; }",
            "function wrappy(fn: any) { Object.keys(fn).forEach(function (k) { wrapper[k] = fn[k]; }); \
             return wrapper; function wrapper() {} }",
            "declare const k: string; let w; w = function () {}; w[k] = !!k; w[k] = 1;",
            "declare const k: string; globalThis[k] = 1; (global as any)[k] = 2; (() => 0)[k] = 3;",
            "declare const k: string; function f() {} const g = f[k] = 1;",
            // jose deflate.js, otel RequireInTheMiddleSingleton.js.
            "function supported(name: string) { if (typeof globalThis[name] === 'undefined') throw 1; }",
            "const ok = ['it', 'describe'].every(fn => typeof (global as any)[fn] === 'function');",
            // jsonpath-plus index-node-esm.js:1023.
            "class Jsep {} const jsep = (e: any) => e; \
             Object.getOwnPropertyNames(Jsep).filter(p => jsep[p] === undefined);",
            "declare const k: string; function f() {} const d = f[k] !== null, t = typeof f.constructor;",
            // A property named `eval` / `Function` stored, typed or compared.
            "function J(this: any, opts: any) { this.eval = opts.eval === undefined ? 'safe' : 1; }",
            "declare const o: any; o.Function = 1; const t = typeof o.eval, s = o.Function === o.eval;",
        ] {
            assert!(!reaches(source), "by name, must not reach: {source}");
            assert_eq!(reach(source), super::Reach::No, "{source}");
        }
        for source in [
            // The value is read and handed on: `common.get('constructor')`.
            "function common() {} common.get = function (file: string) { return common[file] || null; };",
            // jsonpath-plus :1024: the store is free, the read `Jsep[m]` is not.
            "class Jsep {} const jsep = (e: any) => e; \
             Object.getOwnPropertyNames(Jsep).forEach(m => { jsep[m] = Jsep[m]; });",
            // jsonpath-plus :1535: `opts` may be the global object.
            "function J(this: any, opts: any) { this.eval = opts.eval; }",
            // Compound, logical and update stores read first.
            "declare const k: string; function f() {} const v = (f[k] ||= 1);",
            "declare const k: string; function f() {} const v = (f[k] ??= 1);",
            "declare const k: string; function f() {} f[k] += 'x';",
            "declare const k: string; function f() {} f[k]++;",
            // A destructuring target is not exempted.
            "declare const k: string; function f() {} [f[k]] = [1];",
            // The key or the receiver of a store still runs.
            "declare const k: string; const o: any = {}; o[(() => 0)[k]] = 1;",
            "declare const k: string; (Function as any)[k] = 1;",
            "declare const k: string; function f() {} const o: any = {}; o.x = f[k];",
            // Loose equality and instanceof may run program code on the value.
            "declare const k: string; function f() {} const e = f[k] == 'x';",
            "declare const k: string, C: any; function f() {} const e = f[k] instanceof C;",
            // `typeof` of a call of the read is a call.
            "declare const k: string; function f() {} const t = typeof f[k]('return 1');",
            "declare const name: string; const C = globalThis[name]; new C('return 1');",
        ] {
            assert!(reaches(source), "by name, must reach: {source}");
            assert_eq!(reach(source), super::Reach::Yes, "{source}");
        }
    }

    fn reach(source: &str) -> super::Reach {
        let module = perry_parser::parse_typescript(source, "function-ctor-reach.ts")
            .unwrap_or_else(|e| panic!("fixture must parse: {e}\n{source}"));
        super::module_reach(&module)
    }

    /// The resolved walk decides every reach the walk by name finds: the
    /// positives above stay reaches.
    #[test]
    fn resolved_walk_keeps_every_value_use() {
        for source in [
            "const F = Function; new F('a', 'return a');",
            "function lodash(context: any) { var Function = context.Function; }",
            "const { Function: F } = globalThis;",
            "new (globalThis.Function)('return 1');",
            "const k = 'Function'; global[k];",
            "declare const x: any; x.constructor('return 1');",
            "function f() {} const F = f.constructor;",
            "declare const k: string; function f() {} const alias = f; alias[k];",
            "declare const root: any; const F = root.Function;",
        ] {
            assert_eq!(reach(source), super::Reach::Yes, "{source}");
        }
    }

    /// tssrc (TypeScript's own sources): `SymbolFlags.Function`, the
    /// `Value = Function | Class` initializer inside `enum SymbolFlags`, and
    /// core.ts's `map[key]` on a parameter named like `function map`.
    #[test]
    fn enum_members_and_shadowing_names_are_no_reach() {
        for source in [
            "enum F { Function = 1, Class = 2, Value = Function | Class }",
            "enum F { Function = 'f' } const x = F.Function;",
            "const enum K { Function } const x = K.Function, y = K['Function'];",
            "export function map() {} function get(map: any, key: string) { return map[key]; }",
            "function map() {} function g(map: any) { return map.constructor; }",
        ] {
            assert_eq!(reach(source), super::Reach::No, "{source}");
        }
        // `function g(map)`'s receiver is the parameter, `map` here the function.
        assert_eq!(
            reach("function map() {} declare const k: string; map[k];"),
            super::Reach::Yes
        );
    }

    /// An import binding's `X.Function` is the driver's question (is `X`
    /// another module's enum?); anything that may be the global object or
    /// a context holding the constructor stays a reach.
    #[test]
    fn import_receivers_are_deferred_and_shadows_are_not() {
        assert_eq!(
            reach(
                "import { SymbolFlags, X } from './types'; SymbolFlags.Function; X.Function; SymbolFlags.Function;"
            ),
            super::Reach::Deferred(crate::eval_classifier::DeferredImports {
                enum_receivers: vec!["SymbolFlags".into(), "X".into()],
                symbol_keys: Vec::new(),
            })
        );
        for source in [
            // A parameter shadows the import / the enum.
            "import { E } from './e'; function f(E: any) { return E.Function; }",
            "enum E { Function } function f(E: any) { return E.Function; }",
            // A namespace import's member is no enum binding of this module.
            "import * as ts from './ts'; ts.SymbolFlags.Function;",
            "import * as ns from './ns'; ns.Function;",
            // A member that is not the enum's: `Function` is the global here.
            "enum E { A = [Function].length }",
            "enum E { Function = 1 } const g: any = globalThis; g.Function;",
            "import { E } from './e'; E.Function; declare const o: any; o.Function;",
        ] {
            assert_eq!(reach(source), super::Reach::Yes, "{source}");
        }
    }
    /// chess `standins/gl_rules.ts`: `new Cond(..).eval(dv)` and
    /// `cond.eval(rest)` call the program class's method: no eval, direct or
    /// indirect, so no reach.
    #[test]
    fn a_sealed_program_class_method_named_eval_is_no_reach() {
        for source in [
            "class Cond { private toks: string[] = []; private pos = 0; private d: number; \
             constructor(d: number) { this.d = d; } \
             eval(s: string): number { this.toks = []; this.pos = 0; return this.value(s) + this.d; } \
             private value(s: string): number { return s.length > 1 ? new Cond(this.d).eval(s.slice(1)) : this.pos; } } \
             function pre(d: number) { const cond = new Cond(d); return cond.eval('a') + cond.eval('b'); }",
            "class P { Function(): number { return 1; } } new P().Function();",
        ] {
            assert_eq!(reach(source), super::Reach::No, "{source}");
        }
        for source in [
            // The instance handed out, re-parented, or the method read as a value.
            "class C { eval() {} } const c = new C(); Object.setPrototypeOf(c, globalThis); c.eval('1');",
            "class C { eval() {} } const c = new C(); const f = c.eval; f('1');",
            "class C { eval() {} } let c = new C(); c = globalThis as any; c.eval('1');",
            "class C { eval() {} run() { Object.setPrototypeOf(this, globalThis); } } const c = new C(); c.run(); c.eval('1');",
            "class C { eval() {} other() { (this as any).__proto__ = globalThis; } } new C().eval('1');",
            "class C { constructor() { Object.setPrototypeOf(this, globalThis); } eval() {} } new C().eval('1');",
            "class C { constructor() { return globalThis; } eval() {} } new C().eval('1');",
            "class C { eval() {} f: any = 0; run() { this.f(); } } const c = new C(); c.run(); c.eval('1');",
            "class C { eval() {} run() { this.eval = (globalThis as any).x; } } new C().eval('1');",
            // No such method: the chain goes on (Object.prototype, a base).
            "class C { run() {} } new C().eval('1');",
            "class B {} class C extends B { eval() {} } new C().eval('1');",
            // The class handed out: its prototype may get any method.
            "class C { eval() {} } Object.defineProperties(C.prototype, Object.getOwnPropertyDescriptors(globalThis)); new C().eval('1');",
            "export class C { eval() {} } new C().eval('1');",
            "class C { eval() {} } export { C }; new C().eval('1');",
            // A receiver that is no instance at all.
            "declare const o: any; o.eval('1');",
        ] {
            assert_eq!(reach(source), super::Reach::Yes, "{source}");
        }
    }

    /// undici `fetch/global.js` (`globalThis[globalOrigin]`,
    /// `const globalOrigin = Symbol.for(..)`), `retry-handler.js`
    /// (`RetryHandler[kSym]`), `webidl` (`Function.call.bind(
    /// Function.prototype[Symbol.hasInstance])`) and supabase-js
    /// `tracingRegistry.mjs`: a symbol key is never `"constructor"`.
    #[test]
    fn symbol_keys_are_no_reach() {
        for source in [
            "const k = Symbol.for('undici.globalOrigin.1'); export function get() { return (globalThis as any)[k]; }",
            "export function get() { return (globalThis as any)[k]; } const k = Symbol.for('hoisted');",
            "const k = Symbol('a'); (global as any)[k] = 1;",
            "const k = Symbol['for']('a'); (globalThis as any)[k];",
            "const k = Symbol('retry'); class R { static [k]() { return 1; } } export const r = (R as any)[k];",
            "const k = Symbol(); function f() {} (f as any)[k];",
            "const k = Symbol(); ((() => 0) as any)[k];",
            "const F = Function.prototype[Symbol.hasInstance];",
            "(globalThis as any)[Symbol.iterator];",
            "const FunctionPrototypeSymbolHasInstance = Function.call.bind(Function.prototype[Symbol.hasInstance]);",
            "function f(Symbol: any) {} const k = Symbol(); (globalThis as any)[k];",
        ] {
            assert_eq!(reach(source), super::Reach::No, "{source}");
        }
    }

    /// SYMGLOB1: the program's own `Symbol.for`-keyed global stores (undici
    /// `global.js`) do not make `Symbol.for` replaceable, so its keys stay
    /// symbols and no interpreter is linked; another any-key global store
    /// still does.
    #[test]
    fn symbol_for_keyed_global_stores_keep_symbol_for_keys() {
        let reach_installed = |source: &str| {
            let module = perry_parser::parse_typescript(source, "function-ctor-reach.ts")
                .unwrap_or_else(|e| panic!("fixture must parse: {e}\n{source}"));
            let mut set = crate::patched_builtins::PatchedBuiltins::new();
            crate::patched_builtins::scan_module(&module, &mut set);
            crate::patched_builtins::set_patched_builtins(std::sync::Arc::new(set));
            let r = super::module_reach(&module);
            crate::patched_builtins::clear_patched_builtins();
            r
        };
        let base = "const k = Symbol.for('undici.globalDispatcher.1'); \
             Object.defineProperty(globalThis, k, { value: 1, configurable: true }); \
             export function get() { return (globalThis as any)[k]; }";
        assert_eq!(reach_installed(base), super::Reach::No, "{base}");
        let other = format!("{base} declare const s: string; (globalThis as any)[s] = 1;");
        assert_eq!(reach_installed(&other), super::Reach::Yes, "{other}");
    }

    /// Keys that may be `"constructor"` stay a reach: not a `const`, not a
    /// direct call of the global `Symbol`, or a value the module cannot see.
    #[test]
    fn keys_that_may_be_constructor_stay_a_reach() {
        for source in [
            "let k = Symbol(); (globalThis as any)[k];",
            "var k = Symbol(); (globalThis as any)[k];",
            "const k = 'constructor'; ((() => 0) as any)[k];",
            "declare function mk(): any; const k = mk(); (globalThis as any)[k];",
            "const Symbol = (s: string) => s; const k = Symbol('constructor'); ((() => 0) as any)[k];",
            "function g(Symbol: any) { const k = Symbol('constructor'); return (globalThis as any)[k]; }",
            "((() => 0) as any)['con' + 'structor'];",
            "export function g(k: any) { return (globalThis as any)[k]; }",
            "declare const a: string[]; const k = Symbol.for(...a); (globalThis as any)[k];",
            "(globalThis as any)[(Symbol as any).foo];",
            "const k = Symbol(); function f() {} function g(k: any) { return (f as any)[k]; }",
            "declare const require: any; const { k } = require('./symbols'); class R {} (R as any)[k];",
            "const k = (Symbol as any)?.('a'); (globalThis as any)[k];",
            // `Function.prototype.call`'s own constructor is `Function`.
            "const F = Function.call.constructor;",
            "const F = (Function.call.bind as any).constructor;",
            "Function.call.call(Function, null, 'return 1');",
            "Function.apply.bind(Function, null);",
        ] {
            assert_eq!(reach(source), super::Reach::Yes, "{source}");
        }
    }

    /// `Function.call.bind(..)` reads `Function.prototype.call`: no reach by
    /// name already.
    #[test]
    fn function_method_receivers_are_no_reach() {
        for source in [
            "declare const f: any; const call = Function.call.bind(f);",
            "declare const f: any; Function.apply.call(f, null, []);",
            "declare const f: any; Function.bind.apply(f, [null]);",
        ] {
            assert!(!reaches(source), "{source}");
        }
    }

    /// An imported key is the driver's question: is it bound to another
    /// module's symbol export?
    #[test]
    fn imported_keys_are_deferred() {
        assert_eq!(
            reach(
                "import { kRetry } from './symbols'; class R { static [kRetry]() {} } export const r = (R as any)[kRetry]; (globalThis as any)[kRetry];"
            ),
            super::Reach::Deferred(crate::eval_classifier::DeferredImports {
                enum_receivers: Vec::new(),
                symbol_keys: vec!["kRetry".into()],
            })
        );
        // Not a function: no question.
        assert_eq!(
            reach("import { k } from './symbols'; declare const o: any; o[k]; Function.prototype;"),
            super::Reach::No
        );
    }

    fn exports(source: &str) -> Vec<String> {
        let module = perry_parser::parse_typescript(source, "symbols.ts")
            .unwrap_or_else(|e| panic!("fixture must parse: {e}\n{source}"));
        super::symbol_exports(&module, true)
    }

    #[test]
    fn symbol_exports_are_module_scope_symbol_consts() {
        assert_eq!(
            exports(
                "export const k = Symbol('a'); const j = Symbol.for('b'); export { j as jj }; \
                 export let l = Symbol(); const s = 'x'; export { s }; declare function mk(): any; \
                 export const m = mk(); export var v = Symbol();"
            ),
            vec!["jj".to_string(), "k".to_string()]
        );
        for source in [
            "import { Symbol } from './polyfill'; export const k = Symbol('a');",
            "function Symbol(s: string) { return s; } export const k = Symbol('a');",
            "const Symbol = (s: string) => s; export const k = Symbol('a');",
            "export const k = (Symbol as any)?.('a');",
        ] {
            assert!(exports(source).is_empty(), "{source}");
        }
        // `Symbol.for` replaced by the program: the call is the dynamic one.
        let module =
            perry_parser::parse_typescript("export const k = Symbol.for('a');", "s.ts").unwrap();
        assert!(super::symbol_exports(&module, false).is_empty());
    }
}
