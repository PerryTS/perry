//! Which builtin statics a store of the program may reach through a value
//! nobody can follow.
//!
//! A builtin constructor needs no name to be reached: `x.constructor`,
//! `x[k]`, `Reflect.get(x, k)`, a computed destructuring, a descriptor's
//! `value`, and from there any array, map or call. So this scan reads the
//! other side, the STORE: every store, definition and `delete` of the
//! program counts by the key it names, whatever its receiver is, unless the
//! receiver is certainly an object the program made ([`Bindings::fresh`]).
//! A key known only at run time names every member. `Math`, `JSON` and the
//! other plain namespaces are on no prototype chain and no `constructor`
//! property leads to them: for those the record of what is handed on
//! (`reach`) is enough.

use std::collections::{BTreeSet, HashMap};

use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

use super::names::Names;
use super::reach::{is_constructor, member_of};
use super::{
    ANY_MEMBER, BUILTIN_NAMESPACES, PatchedBuiltins, peel, prop_name_key, static_member_name,
    str_arg,
};

/// Pseudo-namespace of a member that a store may write on a builtin
/// constructor, keyed `(STORED, member)`.
pub(super) const STORED: &str = "$stored";
/// Key of a store under a `Symbol(..)` value: no member, while `Symbol` is
/// the builtin.
const SYMBOL_KEY: &str = "$symbol";

/// The builtin functions that write a member of an argument (or of `this`)
/// under a key that is another argument. `Reflect.set` is told apart from
/// `Map.prototype.set` by its receiver.
const WRITERS: &[&str] = &[
    "defineProperty",
    "defineProperties",
    "assign",
    "deleteProperty",
    "__defineGetter__",
    "__defineSetter__",
];

/// The builtin functions that hand out a member of their first argument, so
/// also one of the [`WRITERS`], under a key that is another argument.
/// `Reflect.get` is told apart from `Map.prototype.get` by its receiver.
const READERS: &[&str] = &["getOwnPropertyDescriptor", "getOwnPropertyDescriptors"];

/// Is `key` the name of a function that may end in a store once its value is
/// handed on?
fn names_writer(key: &str) -> bool {
    WRITERS.contains(&key) || READERS.contains(&key)
}

/// May a store of the program write `member` of a builtin constructor?
pub(super) fn may_store(s: &PatchedBuiltins, member: &str) -> bool {
    let has = |ns: &str, m: &str| s.contains(&(ns.to_string(), m.to_string()));
    has(STORED, member)
        || has(STORED, ANY_MEMBER)
        // `const R = Reflect; R.set(o, k, v)`.
        || super::namespace_escaped(s, "Reflect")
        || has(STORED, SYMBOL_KEY)
            && (super::namespace_escaped(s, "Symbol") || s.iter().any(|(ns, _)| ns == "Symbol"))
}

/// Is `member` a name [`may_store`] is asked for?
fn asked(member: &str) -> bool {
    BUILTIN_NAMESPACES.iter().any(|ns| {
        is_constructor(ns) && crate::analysis::is_builtin_static_function_member(ns, member)
    })
}

/// Record the stores of `module`.
pub(super) fn scan(module: &ast::Module, names: &Names, out: &mut PatchedBuiltins) {
    let mut bindings = Bindings {
        names,
        writes: HashMap::new(),
        has: HashMap::new(),
        symbols: false,
        opaque: false,
    };
    module.visit_with(&mut bindings);
    bindings.solve();
    let mut scan = StoreScan {
        bindings: &bindings,
        this_is_fresh: false,
        out: BTreeSet::new(),
    };
    module.visit_with(&mut scan);
    for member in scan.out {
        out.insert((STORED.to_string(), member));
    }
}

/// Something that holds for every value an expression can have.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Prop {
    /// A primitive, or an object that a literal, function or class of the
    /// program made: no builtin constructor.
    Fresh,
    /// A Number or BigInt.
    Number,
    /// As a property key no name [`asked`] for: a number, a symbol, a literal
    /// with another text.
    Inert,
}

/// What must hold of which names for an expression to have a [`Prop`];
/// `None`: it has not.
type Needs = Option<Vec<(Prop, String)>>;

fn yes(b: bool) -> Needs {
    b.then(Vec::new)
}

fn both(a: Needs, b: Needs) -> Needs {
    let mut a = a?;
    a.extend(b?);
    Some(a)
}

/// `Symbol(..)` or `Symbol.for(..)`.
fn is_symbol_call(e: &ast::Expr) -> bool {
    let ast::Expr::Call(call) = peel(e) else {
        return false;
    };
    let ast::Callee::Expr(callee) = &call.callee else {
        return false;
    };
    let symbol = |e: &ast::Expr| matches!(peel(e), ast::Expr::Ident(id) if id.sym == "Symbol");
    match peel(callee) {
        ast::Expr::Member(m) => {
            symbol(&m.obj) && static_member_name(&m.prop).as_deref() == Some("for")
        }
        c => symbol(c),
    }
}

impl Prop {
    fn needs(self, names: &Names, e: &ast::Expr) -> Needs {
        use ast::{BinaryOp::*, Expr, Lit, UnaryOp};
        match (self, peel(e)) {
            // The global of a name the module declares elsewhere.
            (_, Expr::Ident(id)) if names.may_be_global(id) => None,
            (_, Expr::Ident(id)) => Some(vec![(self, id.sym.to_string())]),
            (_, Expr::Cond(c)) => both(self.needs(names, &c.cons), self.needs(names, &c.alt)),
            (_, Expr::Bin(b)) if matches!(b.op, LogicalOr | LogicalAnd | NullishCoalescing) => {
                both(self.needs(names, &b.left), self.needs(names, &b.right))
            }
            (_, Expr::Assign(a)) if a.op == ast::AssignOp::Assign => self.needs(names, &a.right),
            (
                Prop::Fresh,
                Expr::Lit(_) | Expr::Object(_) | Expr::Array(_) | Expr::Fn(_) | Expr::Arrow(_),
            ) => yes(true),
            // A decorator may put another value in its place.
            (Prop::Fresh, Expr::Class(c)) => yes(c.class.decorators.is_empty()),
            (Prop::Fresh, _) => None,
            (_, Expr::Lit(Lit::Num(_) | Lit::BigInt(_)) | Expr::Update(_)) => yes(true),
            (_, Expr::Unary(u)) => yes(matches!(
                u.op,
                UnaryOp::Minus | UnaryOp::Plus | UnaryOp::Tilde
            )),
            (_, Expr::Bin(b)) => match b.op {
                Add => both(
                    Prop::Number.needs(names, &b.left),
                    Prop::Number.needs(names, &b.right),
                ),
                Sub | Mul | Div | Mod | Exp | LShift | RShift | ZeroFillRShift | BitAnd | BitOr
                | BitXor => yes(true),
                _ => None,
            },
            (Prop::Inert, Expr::Lit(Lit::Str(s))) => {
                yes(s.value.as_str().is_some_and(|k| !asked(k)))
            }
            (Prop::Inert, e) => yes(is_symbol_call(e)),
            _ => None,
        }
    }
}

/// The names the module declares, by name and not by scope: a name has a [`Prop`] only
/// if every binding and every assignment of that name gives it.
struct Bindings<'a> {
    names: &'a Names,
    /// For each name what each write of it needs, by `Prop`.
    writes: HashMap<String, [Vec<Needs>; 3]>,
    has: HashMap<String, [bool; 3]>,
    /// The module calls `Symbol(..)` or `Symbol.for(..)`.
    symbols: bool,
    /// `eval` or `with`: a name may be written or resolved out of sight.
    opaque: bool,
}

impl Bindings<'_> {
    fn write(&mut self, name: &str, needs: [Needs; 3]) {
        let w = self.writes.entry(name.to_string()).or_default();
        for (w, n) in w.iter_mut().zip(needs) {
            w.push(n);
        }
    }

    fn unknown(&mut self, name: &str) {
        self.write(name, [None, None, None]);
    }

    fn value(&mut self, name: &str, e: &ast::Expr) {
        let needs = [Prop::Fresh, Prop::Number, Prop::Inert].map(|p| p.needs(self.names, e));
        self.write(name, needs);
    }

    /// The greatest solution: take away what a write does not give.
    fn solve(&mut self) {
        // `Symbol` is not the builtin everywhere.
        self.opaque |= self.writes.contains_key("Symbol");
        self.has = self
            .writes
            .keys()
            .map(|n| (n.clone(), [!self.opaque; 3]))
            .collect();
        loop {
            let mut lost = Vec::new();
            for (name, writes) in &self.writes {
                for p in 0..3 {
                    if self.has[name][p] && !writes[p].iter().all(|n| self.met(n)) {
                        lost.push((name.clone(), p));
                    }
                }
            }
            if lost.is_empty() {
                return;
            }
            for (name, p) in lost {
                self.has.get_mut(&name).unwrap()[p] = false;
            }
        }
    }

    fn met(&self, needs: &Needs) -> bool {
        // A name the module does not bind is a global: unknown.
        needs.as_ref().is_some_and(|names| {
            names
                .iter()
                .all(|(p, n)| self.has.get(n).is_some_and(|has| has[*p as usize]))
        })
    }

    fn is(&self, p: Prop, e: &ast::Expr) -> bool {
        self.met(&p.needs(self.names, e))
    }
}

/// The expression a simple assignment target wraps, if it is no plain name
/// or member.
pub(super) fn wrapped_target(t: &ast::SimpleAssignTarget) -> Option<&ast::Expr> {
    Some(match t {
        ast::SimpleAssignTarget::Paren(x) => &x.expr,
        ast::SimpleAssignTarget::TsAs(x) => &x.expr,
        ast::SimpleAssignTarget::TsNonNull(x) => &x.expr,
        ast::SimpleAssignTarget::TsTypeAssertion(x) => &x.expr,
        ast::SimpleAssignTarget::TsSatisfies(x) => &x.expr,
        _ => return None,
    })
}

impl Visit for Bindings<'_> {
    only_code!();

    /// Any binding that is not one of the forms below: a parameter, a
    /// destructured name, the name of a `for`-`in`/`of` or `catch`.
    fn visit_binding_ident(&mut self, b: &ast::BindingIdent) {
        self.unknown(&b.id.sym);
    }

    fn visit_var_decl(&mut self, v: &ast::VarDecl) {
        for d in &v.decls {
            match (&d.name, &d.init) {
                (ast::Pat::Ident(b), Some(init)) => {
                    self.value(&b.id.sym, init);
                    init.visit_with(self);
                }
                // `undefined` until an assignment.
                (ast::Pat::Ident(b), None) if !v.declare => {
                    self.write(&b.id.sym, [yes(true), yes(true), yes(true)]);
                }
                _ => d.visit_children_with(self),
            }
        }
    }

    fn visit_for_head(&mut self, h: &ast::ForHead) {
        match h {
            ast::ForHead::VarDecl(v) => v.decls.iter().for_each(|d| d.name.visit_with(self)),
            ast::ForHead::UsingDecl(v) => v.decls.iter().for_each(|d| d.name.visit_with(self)),
            ast::ForHead::Pat(p) => p.visit_with(self),
        }
    }

    fn visit_pat(&mut self, p: &ast::Pat) {
        if let ast::Pat::Expr(e) = p {
            if let ast::Expr::Ident(id) = peel(e) {
                self.unknown(&id.sym);
            }
        }
        p.visit_children_with(self);
    }

    fn visit_assign_expr(&mut self, a: &ast::AssignExpr) {
        use ast::AssignOp::*;
        let name = match &a.left {
            ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(b)) => Some(&b.id),
            ast::AssignTarget::Simple(t) => match wrapped_target(t).map(peel) {
                Some(ast::Expr::Ident(id)) => Some(id),
                _ => None,
            },
            ast::AssignTarget::Pat(_) => None,
        };
        let Some(name) = name else {
            return a.visit_children_with(self);
        };
        match a.op {
            Assign | AndAssign | OrAssign | NullishAssign => self.value(&name.sym, &a.right),
            AddAssign => {
                let sum = both(
                    Prop::Number.needs(self.names, &a.right),
                    Some(vec![(Prop::Number, name.sym.to_string())]),
                );
                self.write(&name.sym, [yes(true), sum.clone(), sum]);
            }
            // A number, like `n++`.
            _ => self.write(&name.sym, [yes(true), yes(true), yes(true)]),
        }
        a.right.visit_with(self);
    }

    fn visit_fn_decl(&mut self, f: &ast::FnDecl) {
        self.write(&f.ident.sym, [yes(!f.declare), None, None]);
        f.function.visit_with(self);
    }

    fn visit_fn_expr(&mut self, f: &ast::FnExpr) {
        if let Some(id) = &f.ident {
            self.write(&id.sym, [yes(true), None, None]);
        }
        f.function.visit_with(self);
    }

    fn visit_class_decl(&mut self, c: &ast::ClassDecl) {
        // A decorator may put another value in its place.
        let made = !c.declare && c.class.decorators.is_empty();
        self.write(&c.ident.sym, [yes(made), None, None]);
        c.class.visit_with(self);
    }

    fn visit_class_expr(&mut self, c: &ast::ClassExpr) {
        if let Some(id) = &c.ident {
            self.write(&id.sym, [yes(true), None, None]);
        }
        c.class.visit_with(self);
    }

    fn visit_import_specifier(&mut self, i: &ast::ImportSpecifier) {
        self.unknown(&i.local().sym);
    }

    fn visit_ts_import_equals_decl(&mut self, i: &ast::TsImportEqualsDecl) {
        self.unknown(&i.id.sym);
    }

    fn visit_ts_enum_decl(&mut self, e: &ast::TsEnumDecl) {
        self.unknown(&e.id.sym);
        e.visit_children_with(self);
    }

    fn visit_ts_module_decl(&mut self, m: &ast::TsModuleDecl) {
        if let ast::TsModuleName::Ident(id) = &m.id {
            self.unknown(&id.sym);
        }
        m.visit_children_with(self);
    }

    fn visit_ident(&mut self, id: &ast::Ident) {
        self.opaque |= id.sym == "eval";
    }

    fn visit_with_stmt(&mut self, w: &ast::WithStmt) {
        self.opaque = true;
        w.visit_children_with(self);
    }

    fn visit_call_expr(&mut self, c: &ast::CallExpr) {
        self.symbols |= matches!(&c.callee, ast::Callee::Expr(e)
            if matches!(peel(e), ast::Expr::Ident(id) if id.sym == "Symbol")
                || matches!(peel(e), ast::Expr::Member(m)
                    if matches!(peel(&m.obj), ast::Expr::Ident(id) if id.sym == "Symbol")));
        c.visit_children_with(self);
    }
}

struct StoreScan<'a> {
    bindings: &'a Bindings<'a>,
    /// `this` is the object a base class makes, or a class itself.
    this_is_fresh: bool,
    out: BTreeSet<String>,
}

fn global_name(e: &ast::Expr, name: &str) -> bool {
    match peel(e) {
        ast::Expr::Ident(id) => id.sym == name,
        ast::Expr::Member(m) => {
            super::is_global_object(&m.obj) && static_member_name(&m.prop).as_deref() == Some(name)
        }
        _ => false,
    }
}

impl StoreScan<'_> {
    fn fresh(&self, e: &ast::Expr) -> bool {
        self.this_is_fresh && matches!(peel(e), ast::Expr::This(_))
            || self.bindings.is(Prop::Fresh, e)
    }

    fn any(&mut self) {
        self.out.insert(ANY_MEMBER.to_string());
    }

    fn name(&mut self, key: &str) {
        if asked(key) {
            self.out.insert(key.to_string());
        }
    }

    /// A store under the key `key`.
    fn key(&mut self, key: &ast::Expr) {
        if let Some(k) = str_arg(key) {
            self.name(&k);
        } else if !self.bindings.opaque && is_well_known_symbol(key)
            || self.bindings.is(Prop::Inert, key)
        {
            if self.bindings.symbols {
                self.out.insert(SYMBOL_KEY.to_string());
            }
        } else {
            self.any();
        }
    }

    /// `e` as the target of a store or a `delete`: record it and visit what
    /// it evaluates.
    fn target(&mut self, e: &ast::Expr) {
        match peel(e) {
            ast::Expr::Member(m) => self.member_target(m),
            ast::Expr::OptChain(c) => match &*c.base {
                ast::OptChainBase::Member(m) => self.member_target(m),
                ast::OptChainBase::Call(_) => c.visit_with(self),
            },
            ast::Expr::SuperProp(p) => self.super_target(p),
            // A name stands for a member inside `with` only (`visit_with_stmt`).
            ast::Expr::Ident(_) => {}
            e => e.visit_with(self),
        }
    }

    fn member_target(&mut self, m: &ast::MemberExpr) {
        if !self.fresh(&m.obj) {
            match &m.prop {
                ast::MemberProp::Ident(p) => self.name(&p.sym),
                ast::MemberProp::Computed(c) => self.key(&c.expr),
                ast::MemberProp::PrivateName(_) => {}
            }
        }
        self.read_from(m);
    }

    /// `super.k = v` writes on `this`.
    fn super_target(&mut self, p: &ast::SuperPropExpr) {
        match &p.prop {
            ast::SuperProp::Ident(k) => self.name(&k.sym),
            ast::SuperProp::Computed(c) => {
                self.key(&c.expr);
                c.expr.visit_with(self);
            }
        }
    }

    /// Every own property of `source` is written.
    fn source(&mut self, source: &ast::ExprOrSpread) {
        let ast::Expr::Object(o) = peel(&source.expr) else {
            return self.any();
        };
        if source.spread.is_some() {
            return self.any();
        }
        for p in &o.props {
            let ast::PropOrSpread::Prop(p) = p else {
                return self.any();
            };
            let key = match &**p {
                ast::Prop::Shorthand(id) => {
                    self.name(&id.sym);
                    continue;
                }
                ast::Prop::KeyValue(p) => &p.key,
                ast::Prop::Method(p) => &p.key,
                ast::Prop::Getter(p) => &p.key,
                ast::Prop::Setter(p) => &p.key,
                ast::Prop::Assign(_) => return self.any(),
            };
            match key {
                ast::PropName::Computed(c) => self.key(&c.expr),
                key => {
                    if let Some(k) = prop_name_key(key) {
                        self.name(&k);
                    }
                }
            }
        }
    }

    /// A call `obj.writer(args)` of one of the [`WRITERS`] or `Reflect.set`.
    fn writer_call(&mut self, obj: &ast::Expr, writer: &str, args: &[ast::ExprOrSpread]) {
        if args.iter().take(4).any(|a| a.spread.is_some()) {
            return self.any();
        }
        let arg = |i: usize| args.get(i).map(|a| &*a.expr);
        let of_this = writer.starts_with("__");
        // The fourth argument of `Reflect.set` is the object written.
        let targets = [if of_this { Some(obj) } else { arg(0) }, arg(3)];
        if targets.into_iter().flatten().all(|t| self.fresh(t)) {
            return;
        }
        match writer {
            "assign" | "defineProperties" => args.iter().skip(1).for_each(|a| self.source(a)),
            _ => {
                if let Some(key) = arg(if of_this { 0 } else { 1 }) {
                    self.key(key);
                }
            }
        }
    }

    /// May `key` be the name of one of the [`WRITERS`] or [`READERS`]? A name
    /// [`asked`] for is none, so a literal is decided by its text.
    fn may_name_writer(&self, key: &ast::Expr) -> bool {
        match str_arg(key) {
            Some(k) => names_writer(&k),
            None => !self.bindings.is(Prop::Inert, key),
        }
    }

    /// May the value of `m` be one of the [`WRITERS`], under a key only known at
    /// run time: `o[k]`, unless the program made `o`?
    fn fetches(&self, m: &ast::MemberExpr) -> bool {
        static_member_name(&m.prop).is_none()
            && matches!(&m.prop, ast::MemberProp::Computed(k) if self.may_name_writer(&k.expr))
            && !self.fresh(&m.obj)
    }

    /// The same for a call that reads the member of its first argument:
    /// `Object.getOwnPropertyDescriptor(o, k)`, `Reflect.get(o, k)`.
    fn call_fetches(&self, m: &ast::MemberExpr, args: &[ast::ExprOrSpread]) -> bool {
        if !Self::is_reader(m) {
            return false;
        }
        let all = static_member_name(&m.prop).as_deref() == Some("getOwnPropertyDescriptors");
        match args {
            [o, ..] if o.spread.is_none() && self.fresh(&o.expr) => false,
            [o, k, ..] if !all && o.spread.is_none() && k.spread.is_none() => {
                self.may_name_writer(&k.expr)
            }
            args => !args.is_empty(),
        }
    }

    /// A member that is called at once, or whose value goes nowhere: what is
    /// written is decided by the call (`visit_call_expr`).
    fn not_fetched(&mut self, m: &ast::MemberExpr) {
        let plain = static_member_name(&m.prop).is_none()
            && !global_name(&m.obj, "Object")
            && !global_name(&m.obj, "Reflect");
        if plain {
            self.read_from(m);
        } else {
            m.visit_with(self);
        }
    }

    /// Visit what `m` evaluates. `o[k].p` does not hand `o[k]` on, unless `p`
    /// calls or binds it.
    fn read_from(&mut self, m: &ast::MemberExpr) {
        match member_of(&m.obj) {
            Some(o)
                if static_member_name(&m.prop)
                    .is_some_and(|p| !["call", "apply", "bind"].contains(&p.as_str())) =>
            {
                self.not_fetched(o)
            }
            _ => m.obj.visit_with(self),
        }
        m.prop.visit_with(self);
    }

    fn is_writer(m: &ast::MemberExpr) -> bool {
        match static_member_name(&m.prop) {
            Some(k) => {
                WRITERS.contains(&k.as_str()) || k == "set" && global_name(&m.obj, "Reflect")
            }
            None => false,
        }
    }

    fn is_reader(m: &ast::MemberExpr) -> bool {
        static_member_name(&m.prop).is_some_and(|k| {
            READERS.contains(&k.as_str()) || k == "get" && global_name(&m.obj, "Reflect")
        })
    }

    /// `const { [k]: f } = source`. A computed key of the pattern itself fetches
    /// no writer from an object the program made, like `o[k]` ([`Self::fetches`]).
    fn pattern_of(&mut self, pattern: &ast::ObjectPat, source: &ast::Expr) {
        let fresh = self.fresh(source);
        for p in &pattern.props {
            match p {
                ast::ObjectPatProp::KeyValue(kv)
                    if fresh && matches!(kv.key, ast::PropName::Computed(_)) =>
                {
                    kv.visit_children_with(self)
                }
                p => p.visit_with(self),
            }
        }
    }

    /// `e` where its value goes nowhere: `typeof e`, `e === x`.
    fn looked_at(&mut self, e: &ast::Expr) {
        match member_of(e) {
            Some(m) if Self::is_writer(m) || Self::is_reader(m) => m.obj.visit_with(self),
            Some(m) => self.not_fetched(m),
            None => e.visit_with(self),
        }
    }

    /// Visit `node`, where `this` is `fresh`.
    fn within(&mut self, fresh: bool, node: &impl VisitWith<Self>) {
        let outer = std::mem::replace(&mut self.this_is_fresh, fresh);
        node.visit_with(self);
        self.this_is_fresh = outer;
    }
}

/// `Symbol.iterator` and the like: constants of the builtin `Symbol`.
fn is_well_known_symbol(e: &ast::Expr) -> bool {
    matches!(peel(e), ast::Expr::Member(m)
        if matches!(peel(&m.obj), ast::Expr::Ident(id) if id.sym == "Symbol")
            && static_member_name(&m.prop)
                .is_some_and(|k| perry_abi::well_known_symbol_number(&k).is_some()))
}

impl Visit for StoreScan<'_> {
    only_code!();
    aliases_are_vars!();

    fn visit_assign_expr(&mut self, a: &ast::AssignExpr) {
        match &a.left {
            ast::AssignTarget::Simple(t) => match t {
                ast::SimpleAssignTarget::Member(m) => self.member_target(m),
                ast::SimpleAssignTarget::SuperProp(p) => self.super_target(p),
                t => match wrapped_target(t) {
                    Some(e) => self.target(e),
                    None => t.visit_children_with(self),
                },
            },
            ast::AssignTarget::Pat(ast::AssignTargetPat::Object(p)) => self.pattern_of(p, &a.right),
            ast::AssignTarget::Pat(p) => p.visit_children_with(self),
        }
        a.right.visit_with(self);
    }

    fn visit_var_declarator(&mut self, d: &ast::VarDeclarator) {
        match (&d.name, &d.init) {
            (ast::Pat::Object(p), Some(init)) => {
                self.pattern_of(p, init);
                init.visit_with(self);
            }
            _ => d.visit_children_with(self),
        }
    }

    /// An element of a destructuring assignment, or a `for` head.
    fn visit_pat(&mut self, p: &ast::Pat) {
        match p {
            ast::Pat::Expr(e) => self.target(e),
            _ => p.visit_children_with(self),
        }
    }

    fn visit_update_expr(&mut self, u: &ast::UpdateExpr) {
        self.target(&u.arg);
    }

    fn visit_unary_expr(&mut self, u: &ast::UnaryExpr) {
        match u.op {
            ast::UnaryOp::Delete => self.target(&u.arg),
            ast::UnaryOp::TypeOf => self.looked_at(&u.arg),
            _ => u.visit_children_with(self),
        }
    }

    fn visit_bin_expr(&mut self, b: &ast::BinExpr) {
        match b.op {
            ast::BinaryOp::EqEqEq | ast::BinaryOp::NotEqEq => {
                self.looked_at(&b.left);
                self.looked_at(&b.right);
            }
            _ => b.visit_children_with(self),
        }
    }

    /// A writer, or a function that hands one out, that is read as a value may
    /// be called anywhere, also one read under a run-time key (`const f = O[k]`).
    fn visit_member_expr(&mut self, m: &ast::MemberExpr) {
        let unknown = static_member_name(&m.prop).is_none()
            && (global_name(&m.obj, "Object") || global_name(&m.obj, "Reflect"))
            && !matches!(&m.prop, ast::MemberProp::Computed(c) if self.bindings.is(Prop::Inert, &c.expr));
        if Self::is_writer(m) || Self::is_reader(m) || unknown || self.fetches(m) {
            self.any();
        }
        self.read_from(m);
    }

    fn visit_object_pat_prop(&mut self, p: &ast::ObjectPatProp) {
        let key = match p {
            ast::ObjectPatProp::KeyValue(kv) => prop_name_key(&kv.key),
            ast::ObjectPatProp::Assign(a) => Some(a.key.id.sym.to_string()),
            ast::ObjectPatProp::Rest(_) => None,
        };
        // `const { [k]: f } = o`.
        let computed = matches!(p, ast::ObjectPatProp::KeyValue(kv)
            if matches!(&kv.key, ast::PropName::Computed(c) if self.may_name_writer(&c.expr)));
        if computed || key.is_some_and(|k| names_writer(&k)) {
            self.any();
        }
        p.visit_children_with(self);
    }

    fn visit_call_expr(&mut self, c: &ast::CallExpr) {
        let member = match &c.callee {
            ast::Callee::Expr(e) => match peel(e) {
                ast::Expr::Member(m) => Some(m),
                _ => None,
            },
            _ => None,
        };
        let Some(m) = member else {
            return c.visit_children_with(self);
        };
        if self.call_fetches(m, &c.args) {
            self.any();
        }
        match static_member_name(&m.prop) {
            Some(writer) if Self::is_writer(m) => {
                self.writer_call(&m.obj, &writer, &c.args);
                self.read_from(m);
            }
            Some(_) if Self::is_reader(m) => self.read_from(m),
            // `O[k](o, "p", v)` may be `Object.defineProperty`, which needs
            // two arguments to write.
            None if (c.args.len() > 1 || c.args.iter().any(|a| a.spread.is_some()))
                && !self.fresh(&m.obj)
                && matches!(&m.prop, ast::MemberProp::Computed(k)
                    if !self.bindings.is(Prop::Inert, &k.expr)) =>
            {
                self.any();
                m.visit_with(self);
            }
            _ => self.not_fetched(m),
        }
        c.args.visit_with(self);
    }

    fn visit_with_stmt(&mut self, w: &ast::WithStmt) {
        self.any();
        w.visit_children_with(self);
    }

    fn visit_function(&mut self, f: &ast::Function) {
        let outer = std::mem::replace(&mut self.this_is_fresh, false);
        f.visit_children_with(self);
        self.this_is_fresh = outer;
    }

    fn visit_class(&mut self, c: &ast::Class) {
        c.super_class.visit_with(self);
        c.decorators.visit_with(self);
        // A base class makes the object; `super()` may return any other.
        let base = c.super_class.is_none();
        for member in &c.body {
            match member {
                ast::ClassMember::Constructor(k) => {
                    self.within(base, &k.params);
                    self.within(base, &k.body);
                }
                ast::ClassMember::ClassProp(p) => {
                    self.within(false, &p.key);
                    self.within(false, &p.decorators);
                    self.within(base || p.is_static, &p.value);
                }
                ast::ClassMember::PrivateProp(p) => {
                    self.within(false, &p.decorators);
                    self.within(base || p.is_static, &p.value);
                }
                ast::ClassMember::StaticBlock(b) => self.within(true, &b.body),
                member => self.within(false, member),
            }
        }
    }
}
