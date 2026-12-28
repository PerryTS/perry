//! Which construct-only candidates a run-time property key can reach.
//!
//! An instance of a construct-only function `F` inherits `constructor === F`,
//! so a property read whose key is computed at run time
//! (`(new F())["constr" + "uctor"]`) recovers `F` and can call it without a
//! receiver. Only the candidates whose instances can be the *receiver* of
//! such a read lose the fact; a module that indexes an unrelated array keeps
//! it.
//!
//! The receiver is found with a flow-insensitive, module-local value-flow pass
//! over the resolved AST. An abstract value ([`Vals`]) is the set of
//! candidates whose instance (or its prototype) it may be, the set whose
//! instances it may hold as an array element or object-literal property, and
//! two flags:
//!
//! - `top`: an unknown value -- a parameter, a call result, a global, a
//!   property loaded from the heap. It may be any instance that *escaped*: an
//!   instance handed to a call as an argument, stored into an object or
//!   property, returned, thrown, yielded or exported. A method call's value
//!   is `top` joined with what its receiver is or holds, since the method
//!   may hand the receiver back (`valueOf`).
//! - `any`: may be any instance at all, escaped or not. That is `this` outside
//!   a candidate's own body, which an implicit call (a getter, `valueOf`,
//!   `then`, an iterator installed on `Object.prototype`) can bind to an
//!   instance that was never handed out explicitly.
//!
//! A *sink* is a property read whose key is not a literal: `o[k]` (also
//! `o[k] += 1`, `o[k]++` and `o?.[k]`, but not a plain write `o[k] = v`, which
//! reads nothing), a computed destructuring key `{ [k]: f } = o`, and
//! `Reflect.get(o, k)`. A sink poisons the candidates in its receiver's value;
//! a `top` receiver poisons every escaped candidate and an `any` receiver
//! poisons every candidate. A `with` statement and a `super[k]` read poison
//! every candidate.
//!
//! The pass is iterated to a fixed point; if it does not settle within
//! [`MAX_ROUNDS`], every candidate is poisoned.
//!
//! Like the literal gate in the parent module, this is module-local: an
//! escaped instance handed to another module, or a dynamic read through an
//! aliased `Reflect.get` or an `Object.getOwnPropertyDescriptor` call, is not
//! followed.

use std::collections::{HashMap, HashSet};
use swc_common::SyntaxContext;
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

use super::is_literal_key;

const MAX_ROUNDS: usize = 32;

#[derive(Clone, Default, PartialEq)]
struct Vals {
    /// May be an instance of, or the prototype of an instance of, these.
    cands: HashSet<ast::Id>,
    /// May hold, at any depth, an instance of these as a property value.
    held: HashSet<ast::Id>,
    top: bool,
    any: bool,
}

impl Vals {
    fn top() -> Self {
        Vals {
            top: true,
            ..Vals::default()
        }
    }
    fn join(&mut self, other: Vals) {
        self.cands.extend(other.cands);
        self.held.extend(other.held);
        self.top |= other.top;
        self.any |= other.any;
    }
}

/// The candidates (from `candidates`) a non-literal key can reach in `module`
/// (already run through swc's resolver with `unresolved` as its unresolved
/// context).
pub(super) fn reached_candidates(
    module: &ast::Module,
    candidates: &HashMap<ast::Id, (u32, u32)>,
    unresolved: SyntaxContext,
) -> HashSet<ast::Id> {
    let mut declared = DeclaredLocals::default();
    module.visit_with(&mut declared);
    let mut flow = Flow {
        candidates,
        by_span: candidates.iter().map(|(id, s)| (*s, id.clone())).collect(),
        unresolved,
        declared: declared.0,
        bindings: HashMap::new(),
        escaped: HashSet::new(),
        exported: HashSet::new(),
        this_stack: Vec::new(),
        return_stack: Vec::new(),
        sinks: Vals::default(),
    };
    for _ in 0..MAX_ROUNDS {
        let before = (flow.bindings.clone(), flow.escaped.clone());
        flow.sinks = Vals::default();
        module.visit_with(&mut flow);
        for id in flow.exported.clone() {
            let v = flow.lookup(&id);
            flow.escape(v);
        }
        if before == (flow.bindings.clone(), flow.escaped.clone()) {
            let Vals {
                mut cands,
                top,
                any,
                ..
            } = flow.sinks;
            if any {
                return candidates.keys().cloned().collect();
            }
            if top {
                cands.extend(flow.escaped);
            }
            return cands;
        }
    }
    candidates.keys().cloned().collect()
}

/// Bindings declared by `var` / `let` / `const`, so a read before the
/// declaration is visited is not mistaken for a global.
#[derive(Default)]
struct DeclaredLocals(HashSet<ast::Id>);

impl Visit for DeclaredLocals {
    fn visit_var_declarator(&mut self, d: &ast::VarDeclarator) {
        struct Names<'a>(&'a mut HashSet<ast::Id>);
        impl Visit for Names<'_> {
            fn visit_binding_ident(&mut self, b: &ast::BindingIdent) {
                self.0.insert(b.id.to_id());
            }
        }
        d.name.visit_with(&mut Names(&mut self.0));
        d.init.visit_with(self);
    }
}

struct Flow<'a> {
    candidates: &'a HashMap<ast::Id, (u32, u32)>,
    by_span: HashMap<(u32, u32), ast::Id>,
    unresolved: SyntaxContext,
    declared: HashSet<ast::Id>,
    bindings: HashMap<ast::Id, Vals>,
    /// Candidates an instance of which may have reached unknown code.
    escaped: HashSet<ast::Id>,
    exported: HashSet<ast::Id>,
    /// `Some(F)` inside candidate `F`'s own body, `None` in any other
    /// function or class body whose `this` an arrow would inherit.
    this_stack: Vec<Option<ast::Id>>,
    /// Like `this_stack`, but an arrow function has its own `return`.
    return_stack: Vec<Option<ast::Id>>,
    /// Union of every sink receiver seen in the current round.
    sinks: Vals,
}

impl Flow<'_> {
    fn escape(&mut self, v: Vals) {
        if v.any {
            self.escaped.extend(self.candidates.keys().cloned());
        }
        self.escaped.extend(v.cands);
        self.escaped.extend(v.held);
    }
    fn sink(&mut self, v: &Vals) {
        self.sinks.join(v.clone());
    }
    fn lookup(&self, id: &ast::Id) -> Vals {
        let mut v = self.bindings.get(id).cloned().unwrap_or_default();
        // A global, an import, a parameter, or a function or class
        // declaration: a value this pass does not track.
        if !self.declared.contains(id) {
            v.top = true;
        }
        v
    }
    fn bind(&mut self, id: ast::Id, v: Vals) {
        if id.1 == self.unresolved {
            // An implicit global is a property of the global object.
            self.escape(v);
            return;
        }
        self.bindings.entry(id).or_default().join(v);
    }
    fn with_this<T>(&mut self, this: Option<ast::Id>, f: impl FnOnce(&mut Self) -> T) -> T {
        self.this_stack.push(this.clone());
        self.return_stack.push(this);
        let r = f(self);
        self.this_stack.pop();
        self.return_stack.pop();
        r
    }

    /// Visit `e` in a position the pass does not model: its value escapes.
    fn escape_expr(&mut self, e: &ast::Expr) {
        let v = self.eval(e);
        self.escape(v);
    }

    /// Bind every name in `pat` to `v`, and record a computed destructuring
    /// key as a sink on `v`.
    fn bind_pat(&mut self, pat: &ast::Pat, v: &Vals) {
        match pat {
            ast::Pat::Ident(b) => self.bind(b.id.to_id(), v.clone()),
            ast::Pat::Array(a) => {
                let part = part_of(v);
                for p in a.elems.iter().flatten() {
                    self.bind_pat(p, &part);
                }
            }
            ast::Pat::Rest(r) => self.bind_pat(&r.arg, v),
            ast::Pat::Object(o) => self.bind_object_pat(o, v),
            ast::Pat::Assign(a) => {
                let mut v = v.clone();
                v.join(self.eval(&a.right));
                self.bind_pat(&a.left, &v);
            }
            ast::Pat::Expr(e) => {
                match &**e {
                    ast::Expr::Member(m) => self.store_member(m),
                    other => self.escape_expr(other),
                }
                self.escape(v.clone());
            }
            ast::Pat::Invalid(_) => {}
        }
    }
    fn bind_object_pat(&mut self, o: &ast::ObjectPat, whole: &Vals) {
        let v = &part_of(whole);
        for prop in &o.props {
            match prop {
                ast::ObjectPatProp::KeyValue(kv) => {
                    if let ast::PropName::Computed(c) = &kv.key {
                        if !is_literal_key(&c.expr) {
                            self.sink(whole);
                        }
                        self.eval(&c.expr);
                    }
                    self.bind_pat(&kv.value, v);
                }
                ast::ObjectPatProp::Assign(a) => {
                    let mut v = v.clone();
                    if let Some(d) = &a.value {
                        v.join(self.eval(d));
                    }
                    self.bind(a.key.id.to_id(), v);
                }
                ast::ObjectPatProp::Rest(r) => self.bind_pat(&r.arg, v),
            }
        }
    }

    /// The target of a plain `o.p = v` / `o[k] = v`: a write reads nothing,
    /// so it is no sink. The caller escapes the stored value.
    fn store_member(&mut self, m: &ast::MemberExpr) {
        self.eval(&m.obj);
        if let ast::MemberProp::Computed(c) = &m.prop {
            self.eval(&c.expr);
        }
    }

    /// A member read; records the sink when the key is not a literal.
    ///
    /// The value read is one the receiver holds, or `top`: an instance's own
    /// property holds only values stored into it (escaped when stored), and
    /// its prototype chain only `constructor` (which the literal gate
    /// poisons) and escaped values. A non-literal key or `__proto__` may also
    /// read the receiver's prototype.
    fn read_member(&mut self, m: &ast::MemberExpr) -> Vals {
        let obj = self.eval(&m.obj);
        let mut v = part_of(&obj);
        match &m.prop {
            ast::MemberProp::Ident(p) if &*p.sym == "__proto__" => {}
            ast::MemberProp::Computed(c) => {
                self.eval(&c.expr);
                if !is_literal_key(&c.expr) {
                    self.sink(&obj);
                } else if !literal_key_is(&c.expr, "__proto__") {
                    return part_of(&Vals {
                        cands: HashSet::new(),
                        ..obj
                    });
                }
            }
            _ => {
                return part_of(&Vals {
                    cands: HashSet::new(),
                    ..obj
                });
            }
        }
        v.cands.extend(obj.cands);
        v
    }

    fn eval(&mut self, e: &ast::Expr) -> Vals {
        match e {
            ast::Expr::Paren(p) => self.eval(&p.expr),
            ast::Expr::TsAs(t) => self.eval(&t.expr),
            ast::Expr::TsNonNull(t) => self.eval(&t.expr),
            ast::Expr::TsTypeAssertion(t) => self.eval(&t.expr),
            ast::Expr::TsSatisfies(t) => self.eval(&t.expr),
            ast::Expr::TsConstAssertion(t) => self.eval(&t.expr),
            ast::Expr::TsInstantiation(t) => self.eval(&t.expr),
            ast::Expr::Lit(_) => Vals::default(),
            ast::Expr::Ident(i) => self.lookup(&i.to_id()),
            ast::Expr::This(_) => match self.this_stack.last() {
                Some(Some(f)) => Vals {
                    cands: HashSet::from([f.clone()]),
                    ..Vals::default()
                },
                _ => Vals {
                    any: true,
                    ..Vals::default()
                },
            },
            ast::Expr::New(n) => {
                for a in n.args.iter().flatten() {
                    self.escape_expr(&a.expr);
                }
                match &*n.callee {
                    // A constructor may return another object: `top`.
                    ast::Expr::Ident(i) if self.candidates.contains_key(&i.to_id()) => Vals {
                        cands: HashSet::from([i.to_id()]),
                        top: true,
                        ..Vals::default()
                    },
                    callee => {
                        self.escape_expr(callee);
                        Vals::top()
                    }
                }
            }
            ast::Expr::Call(c) => match &c.callee {
                ast::Callee::Expr(callee) => self.eval_call(callee, &c.args),
                _ => {
                    c.visit_children_with(self);
                    Vals::top()
                }
            },
            ast::Expr::Member(m) => self.read_member(m),
            ast::Expr::OptChain(o) => match &*o.base {
                ast::OptChainBase::Member(m) => self.read_member(m),
                ast::OptChainBase::Call(c) => self.eval_call(&c.callee, &c.args),
            },
            ast::Expr::Seq(s) => {
                let (last, rest) = s.exprs.split_last().expect("non-empty sequence");
                for e in rest {
                    self.eval(e);
                }
                self.eval(last)
            }
            ast::Expr::Cond(c) => {
                self.eval(&c.test);
                let mut v = self.eval(&c.cons);
                v.join(self.eval(&c.alt));
                v
            }
            ast::Expr::Bin(b) => {
                let mut l = self.eval(&b.left);
                let r = self.eval(&b.right);
                match b.op {
                    ast::BinaryOp::LogicalOr
                    | ast::BinaryOp::LogicalAnd
                    | ast::BinaryOp::NullishCoalescing => {
                        l.join(r);
                        l
                    }
                    // `Symbol.hasInstance` receives the left operand.
                    ast::BinaryOp::InstanceOf => {
                        self.escape(l);
                        Vals::default()
                    }
                    _ => Vals::default(),
                }
            }
            ast::Expr::Unary(u) => {
                self.eval(&u.arg);
                Vals::default()
            }
            ast::Expr::Update(u) => {
                self.eval(&u.arg);
                Vals::default()
            }
            ast::Expr::Tpl(t) => {
                for e in &t.exprs {
                    self.eval(e);
                }
                Vals::default()
            }
            ast::Expr::Array(a) => {
                let mut v = Vals::default();
                for el in a.elems.iter().flatten() {
                    let e = self.eval(&el.expr);
                    if el.spread.is_some() {
                        v.join(holding(part_of(&e)));
                    } else {
                        v.join(holding(e));
                    }
                }
                v
            }
            ast::Expr::Object(o) => {
                let mut v = Vals::default();
                for p in &o.props {
                    match p {
                        ast::PropOrSpread::Spread(s) => {
                            let e = self.eval(&s.expr);
                            v.join(holding(part_of(&e)));
                        }
                        ast::PropOrSpread::Prop(p) => match &**p {
                            ast::Prop::Shorthand(i) => v.join(holding(self.lookup(&i.to_id()))),
                            ast::Prop::KeyValue(kv) => {
                                kv.key.visit_with(self);
                                let e = self.eval(&kv.value);
                                // `{ __proto__: p }` (not `["__proto__"]`) makes
                                // `p` the prototype: a read may reach what `p` is.
                                let proto = match &kv.key {
                                    ast::PropName::Ident(i) => &*i.sym == "__proto__",
                                    ast::PropName::Str(s) => s.value.as_str() == Some("__proto__"),
                                    _ => false,
                                };
                                if proto {
                                    v.join(e.clone());
                                }
                                v.join(holding(e));
                            }
                            other => other.visit_with(self),
                        },
                    }
                }
                v
            }
            ast::Expr::Assign(a) => self.eval_assign(a),
            // The home object's prototype is not tracked, so `super[k]` may
            // read any instance.
            ast::Expr::SuperProp(s) => {
                if let ast::SuperProp::Computed(c) = &s.prop {
                    self.eval(&c.expr);
                    if !is_literal_key(&c.expr) {
                        self.sink(&Vals {
                            any: true,
                            ..Vals::default()
                        });
                    }
                }
                Vals::top()
            }
            ast::Expr::Await(a) => {
                let mut v = self.eval(&a.arg);
                v.top = true;
                v
            }
            other => {
                other.visit_children_with(self);
                Vals::top()
            }
        }
    }

    /// A call's value: every argument is evaluated once and escapes. A
    /// method's receiver does not escape; the method may hand it back
    /// (`valueOf` returns it), so the value joins what the receiver is or
    /// holds, and a non-literal key read from it is a sink on the receiver.
    /// `Reflect.get(o, k)` with a non-literal `k` is a sink on `o`.
    fn eval_call(&mut self, callee: &ast::Expr, args: &[ast::ExprOrSpread]) -> Vals {
        let Some(m) = method_of(callee) else {
            self.escape_expr(callee);
            for a in args {
                self.escape_expr(&a.expr);
            }
            return Vals::top();
        };
        let recv = self.eval(&m.obj);
        let mut args = args.iter();
        let is_get = match &m.prop {
            ast::MemberProp::Ident(p) => &*p.sym == "get",
            ast::MemberProp::Computed(c) => {
                self.eval(&c.expr);
                if !is_literal_key(&c.expr) {
                    self.sink(&recv);
                }
                literal_key_is(&c.expr, "get")
            }
            ast::MemberProp::PrivateName(_) => false,
        };
        if is_get
            && matches!(unwrap(&m.obj), ast::Expr::Ident(i) if &*i.sym == "Reflect" && i.ctxt == self.unresolved)
            && let Some(target) = args.next()
        {
            let mut v = self.eval(&target.expr);
            // `Reflect.get(...xs)`: the key may come from the spread too.
            if target.spread.is_some() {
                v = part_of(&v);
                self.sink(&v);
            } else if args
                .as_slice()
                .first()
                .is_some_and(|k| !is_literal_key(&k.expr))
            {
                self.sink(&v);
            }
            self.escape(v);
        }
        for a in args {
            self.escape_expr(&a.expr);
        }
        part_of(&recv)
    }

    fn eval_assign(&mut self, a: &ast::AssignExpr) -> Vals {
        use ast::AssignOp::*;
        let v = self.eval(&a.right);
        let reads = a.op != Assign;
        let flows = matches!(a.op, Assign | AndAssign | OrAssign | NullishAssign);
        let stored = if flows { v.clone() } else { Vals::default() };
        // The target's value before the assignment.
        let mut old = Vals::default();
        match &a.left {
            ast::AssignTarget::Simple(s) => match simple_target(s) {
                Some(SimpleTarget::Ident(id)) => {
                    if reads {
                        old = self.lookup(&id);
                    }
                    self.bind(id, stored);
                }
                Some(SimpleTarget::Member(m)) => {
                    if reads {
                        old = self.read_member(m);
                    } else {
                        self.store_member(m);
                    }
                    self.escape(stored);
                }
                None => {
                    s.visit_children_with(self);
                    self.escape(stored);
                }
            },
            ast::AssignTarget::Pat(ast::AssignTargetPat::Array(p)) => {
                self.bind_pat(&ast::Pat::Array(p.clone()), &stored);
            }
            ast::AssignTarget::Pat(ast::AssignTargetPat::Object(p)) => {
                self.bind_object_pat(p, &stored);
            }
            ast::AssignTarget::Pat(ast::AssignTargetPat::Invalid(_)) => {}
        }
        match a.op {
            Assign => v,
            // `x ||= v` yields either the old value or `v`.
            AndAssign | OrAssign | NullishAssign => {
                let mut v = v;
                v.join(old);
                v.top = true;
                v
            }
            _ => Vals::default(),
        }
    }
}

impl Visit for Flow<'_> {
    fn visit_expr(&mut self, e: &ast::Expr) {
        self.escape_expr(e);
    }
    fn visit_expr_stmt(&mut self, s: &ast::ExprStmt) {
        self.eval(&s.expr);
    }
    fn visit_var_declarator(&mut self, d: &ast::VarDeclarator) {
        let v = match &d.init {
            Some(init) => self.eval(init),
            None => Vals::default(),
        };
        self.bind_pat(&d.name, &v);
    }
    // A pattern reached any other way (a parameter, a `catch` binding) binds
    // values this pass does not see.
    fn visit_pat(&mut self, p: &ast::Pat) {
        self.bind_pat(p, &Vals::top());
    }
    fn visit_for_of_stmt(&mut self, s: &ast::ForOfStmt) {
        self.escape_expr(&s.right);
        self.bind_for_head(&s.left);
        s.body.visit_with(self);
    }
    fn visit_for_in_stmt(&mut self, s: &ast::ForInStmt) {
        self.escape_expr(&s.right);
        self.bind_for_head(&s.left);
        s.body.visit_with(self);
    }
    fn visit_with_stmt(&mut self, s: &ast::WithStmt) {
        self.sinks.any = true;
        s.visit_children_with(self);
    }
    fn visit_function(&mut self, f: &ast::Function) {
        let this = self.by_span.get(&(f.span.lo.0, f.span.hi.0)).cloned();
        self.with_this(this, |s| f.visit_children_with(s));
    }
    fn visit_arrow_expr(&mut self, a: &ast::ArrowExpr) {
        self.return_stack.push(None);
        a.visit_children_with(self);
        self.return_stack.pop();
    }
    // `return this` in candidate `F` hands back the instance `new F()`
    // already yields; anything else returned escapes.
    fn visit_return_stmt(&mut self, r: &ast::ReturnStmt) {
        if let Some(arg) = &r.arg {
            let mut v = self.eval(arg);
            if let Some(Some(f)) = self.return_stack.last() {
                v.cands.remove(f);
            }
            self.escape(v);
        }
    }
    fn visit_class(&mut self, c: &ast::Class) {
        self.with_this(None, |s| c.visit_children_with(s));
    }
    fn visit_getter_prop(&mut self, p: &ast::GetterProp) {
        self.with_this(None, |s| p.visit_children_with(s));
    }
    fn visit_setter_prop(&mut self, p: &ast::SetterProp) {
        self.with_this(None, |s| p.visit_children_with(s));
    }
    fn visit_export_decl(&mut self, d: &ast::ExportDecl) {
        if let ast::Decl::Var(v) = &d.decl {
            for decl in &v.decls {
                let mut names = DeclaredLocals::default();
                names.visit_var_declarator(decl);
                self.exported.extend(names.0);
            }
        }
        d.visit_children_with(self);
    }
    fn visit_export_named_specifier(&mut self, s: &ast::ExportNamedSpecifier) {
        if let ast::ModuleExportName::Ident(i) = &s.orig {
            self.exported.insert(i.to_id());
        }
    }
}

/// A value read out of `v`: what it holds, or an escaped value. Reading a
/// spread or destructured part keeps `v`'s own candidates too, since the
/// read may reach its prototype.
fn part_of(v: &Vals) -> Vals {
    Vals {
        cands: v.cands.union(&v.held).cloned().collect(),
        held: v.held.clone(),
        top: true,
        any: v.any,
    }
}

/// `e` without the parentheses and TypeScript wrappers that leave its value
/// unchanged.
fn unwrap(mut e: &ast::Expr) -> &ast::Expr {
    loop {
        match e {
            ast::Expr::Paren(p) => e = &p.expr,
            ast::Expr::TsAs(t) => e = &t.expr,
            ast::Expr::TsNonNull(t) => e = &t.expr,
            ast::Expr::TsTypeAssertion(t) => e = &t.expr,
            ast::Expr::TsSatisfies(t) => e = &t.expr,
            ast::Expr::TsConstAssertion(t) => e = &t.expr,
            _ => return e,
        }
    }
}

/// The member a call's callee names, so the call runs on its receiver:
/// `o.m()`, `(o.m)()`, `o?.m()`.
fn method_of(e: &ast::Expr) -> Option<&ast::MemberExpr> {
    match unwrap(e) {
        ast::Expr::Member(m) => Some(m),
        ast::Expr::OptChain(o) => match &*o.base {
            ast::OptChainBase::Member(m) => Some(m),
            ast::OptChainBase::Call(_) => None,
        },
        _ => None,
    }
}

enum SimpleTarget<'a> {
    Ident(ast::Id),
    Member(&'a ast::MemberExpr),
}

/// The binding or member a simple assignment target writes, through
/// wrappers: `(e) = v` and `(e as any) = v` bind `e`.
fn simple_target(s: &ast::SimpleAssignTarget) -> Option<SimpleTarget<'_>> {
    use ast::SimpleAssignTarget as S;
    let e = match s {
        S::Ident(b) => return Some(SimpleTarget::Ident(b.id.to_id())),
        S::Member(m) => return Some(SimpleTarget::Member(m)),
        S::Paren(p) => &p.expr,
        S::TsAs(t) => &t.expr,
        S::TsSatisfies(t) => &t.expr,
        S::TsNonNull(t) => &t.expr,
        S::TsTypeAssertion(t) => &t.expr,
        _ => return None,
    };
    match unwrap(e) {
        ast::Expr::Ident(i) => Some(SimpleTarget::Ident(i.to_id())),
        ast::Expr::Member(m) => Some(SimpleTarget::Member(m)),
        _ => None,
    }
}

/// `e` is a literal key spelling `name`, through the wrappers
/// [`is_literal_key`] looks through.
fn literal_key_is(e: &ast::Expr, name: &str) -> bool {
    match unwrap(e) {
        ast::Expr::Lit(ast::Lit::Str(s)) => s.value.as_str() == Some(name),
        ast::Expr::Tpl(t) => {
            t.exprs.is_empty()
                && t.quasis
                    .iter()
                    .all(|q| q.cooked.as_ref().and_then(|c| c.as_str()) == Some(name))
        }
        _ => false,
    }
}

/// A fresh array or object literal holding `v`. It is no instance itself;
/// what is read out of it is [`part_of`] it, which is `top` already.
fn holding(v: Vals) -> Vals {
    let mut held = v.held;
    held.extend(v.cands);
    Vals {
        cands: HashSet::new(),
        held,
        top: false,
        any: v.any,
    }
}

impl Flow<'_> {
    fn bind_for_head(&mut self, head: &ast::ForHead) {
        match head {
            ast::ForHead::VarDecl(v) => {
                for d in &v.decls {
                    self.bind_pat(&d.name, &Vals::top());
                }
            }
            ast::ForHead::UsingDecl(u) => {
                for d in &u.decls {
                    self.bind_pat(&d.name, &Vals::top());
                }
            }
            ast::ForHead::Pat(p) => self.bind_pat(p, &Vals::top()),
        }
    }
}
