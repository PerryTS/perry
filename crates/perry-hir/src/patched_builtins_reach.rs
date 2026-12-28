//! Which builtin functions no store of the program can reach, so that
//! `typeof` of one is the constant `"function"`.
//!
//! The main scan records the stores whose target it can name. A store
//! through a value it cannot follow lands on the global object only if the
//! program hands the global object on as a value (`f(globalThis)`,
//! `const g = c ? o : globalThis`), and on a constructor's statics only if it
//! hands that constructor on: by its name ([`super::NS_ESCAPED`]) or read off
//! an instance (`(0).constructor`). This scan records both. By name and not
//! by scope: a wrong match costs a read, never a wrong answer. The ways to a
//! constructor that no scan sees are closed on the other side (`stores`).

use std::collections::BTreeSet;

use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

use super::{
    GLOBAL_OBJECT_NAMES, PatchedBuiltins, global_any_key_store, global_function_patched,
    is_builtin_namespace, is_global_function, namespace_member_replaceable, peel,
    prototype_method_patched, static_member_name, stores, with_set,
};

/// Pseudo-namespace of a holder of builtin functions that the program hands
/// on as a value: [`GLOBAL`] or [`CONSTRUCTOR`].
pub(super) const HANDED_ON: &str = "$handedOn";
/// The global object, or a member of it under a key that is not static.
const GLOBAL: &str = "globalThis";
/// The `constructor` of some value.
const CONSTRUCTOR: &str = "constructor";

/// Record what `module` hands on. `source`: it is the body of a constant
/// `Function`/`eval` source, whose top-level `this` is the global object.
pub(super) fn scan(module: &ast::Module, source: bool, out: &mut PatchedBuiltins) {
    let mut scan = ReachScan {
        this_is_global: source,
        source,
        strict: false,
        out: BTreeSet::new(),
    };
    module.visit_with(&mut scan);
    for what in scan.out {
        out.insert((HANDED_ON.to_string(), what.to_string()));
    }
}

struct ReachScan {
    /// `this` may be the global object here: inside a function that is not
    /// class code (10.2.1.2 OrdinaryCallBindThis, sloppy code).
    this_is_global: bool,
    /// The body of a constant `Function`/`eval` source.
    source: bool,
    /// Class code, always strict.
    strict: bool,
    out: BTreeSet<&'static str>,
}

/// A name the folds below answer for.
fn builtin_name(name: &str) -> bool {
    is_builtin_namespace(name) || is_global_function(name)
}

/// The member `e` names, plain or at the end of an optional chain.
pub fn member_of(e: &ast::Expr) -> Option<&ast::MemberExpr> {
    match peel(e) {
        ast::Expr::Member(m) => Some(m),
        ast::Expr::OptChain(c) => match &*c.base {
            ast::OptChainBase::Member(m) => Some(m),
            ast::OptChainBase::Call(_) => None,
        },
        _ => None,
    }
}

impl ReachScan {
    /// `globalThis` by one of its names, which the main scan follows.
    fn global_name(e: &ast::Expr) -> bool {
        matches!(peel(e), ast::Expr::Ident(id) if GLOBAL_OBJECT_NAMES.contains(&id.sym.as_ref()))
    }

    fn global(&self, e: &ast::Expr) -> bool {
        Self::global_name(e)
            || self.this_is_global && matches!(peel(e), ast::Expr::This(_))
            || member_of(e).is_some_and(|m| {
                self.global(&m.obj)
                    && static_member_name(&m.prop)
                        .is_some_and(|k| GLOBAL_OBJECT_NAMES.contains(&k.as_str()))
            })
    }

    /// What `e`, used as a value, hands on.
    fn holder(&self, e: &ast::Expr) -> Option<&'static str> {
        if self.global(e) {
            return Some(GLOBAL);
        }
        let m = member_of(e)?;
        let key = static_member_name(&m.prop)?;
        if key == "constructor" {
            return Some(CONSTRUCTOR);
        }
        (is_builtin_namespace(&key) && self.global(&m.obj)).then_some(GLOBAL)
    }

    /// `e` where its value is only read from.
    fn read_only(&mut self, e: &ast::Expr) {
        match self.holder(e) {
            Some(_) => match member_of(e) {
                Some(m) => m.visit_with(self),
                None => {}
            },
            None => e.visit_with(self),
        }
    }

    /// `e` as a callee: a function the program put on the global object gets
    /// it as `this`.
    fn callee(&mut self, e: &ast::Expr) {
        if let Some(m) = member_of(e) {
            let builtin = static_member_name(&m.prop).is_some_and(|k| {
                is_global_function(&k) || crate::analysis::is_builtin_global_value_name(&k)
            });
            if self.global(&m.obj) && !builtin {
                self.out.insert(GLOBAL);
            }
        }
        self.read_only(e);
    }

    /// `e` as the target of a store or a `delete`. The main scan records
    /// `Math.k = v`, `globalThis.k = v` and `globalThis.Math.k = v`.
    fn target(&mut self, e: &ast::Expr) {
        if member_of(e).and_then(|m| self.holder(&m.obj)) == Some(CONSTRUCTOR) {
            self.out.insert(CONSTRUCTOR);
        }
    }

    /// `e` as the target of a store that the main scan does not record
    /// (`Math.min++`, `for (Math.min of xs)`).
    fn unrecorded_target(&mut self, e: &ast::Expr) {
        self.target(e);
        let names =
            |e: &ast::Expr| matches!(peel(e), ast::Expr::Ident(id) if builtin_name(&id.sym));
        if names(e)
            || member_of(e).is_some_and(|m| names(&m.obj) || self.holder(&m.obj) == Some(GLOBAL))
        {
            self.out.insert(GLOBAL);
        }
    }

    /// A binding of `name` at the top of an evaluated source may be a global.
    fn declares(&mut self, name: &str) {
        if self.source && builtin_name(name) {
            self.out.insert(GLOBAL);
        }
    }
}

impl Visit for ReachScan {
    only_code!();
    aliases_are_vars!();
    fn visit_expr(&mut self, e: &ast::Expr) {
        if let Some(what) = self.holder(e) {
            self.out.insert(what);
        }
        e.visit_children_with(self);
    }

    fn visit_member_expr(&mut self, m: &ast::MemberExpr) {
        if self.global(&m.obj) {
            match static_member_name(&m.prop) {
                // Through `this` or `globalThis.self` the main scan sees no
                // store.
                Some(k) if !Self::global_name(&m.obj) => {
                    if is_builtin_namespace(&k)
                        || is_global_function(&k)
                        || GLOBAL_OBJECT_NAMES.contains(&k.as_str())
                    {
                        self.out.insert(GLOBAL);
                    }
                }
                Some(_) => {}
                None => {
                    self.out.insert(GLOBAL);
                }
            }
        }
        self.read_only(&m.obj);
        m.prop.visit_with(self);
    }

    fn visit_callee(&mut self, c: &ast::Callee) {
        match c {
            ast::Callee::Expr(e) => self.callee(e),
            _ => c.visit_children_with(self),
        }
    }

    fn visit_opt_call(&mut self, c: &ast::OptCall) {
        self.callee(&c.callee);
        c.args.visit_with(self);
    }

    fn visit_tagged_tpl(&mut self, t: &ast::TaggedTpl) {
        self.callee(&t.tag);
        t.tpl.visit_with(self);
    }

    fn visit_new_expr(&mut self, n: &ast::NewExpr) {
        self.read_only(&n.callee);
        n.args.visit_with(self);
    }

    fn visit_unary_expr(&mut self, u: &ast::UnaryExpr) {
        match u.op {
            ast::UnaryOp::TypeOf => self.read_only(&u.arg),
            ast::UnaryOp::Delete => {
                self.target(&u.arg);
                u.visit_children_with(self);
            }
            _ => u.visit_children_with(self),
        }
    }

    fn visit_bin_expr(&mut self, b: &ast::BinExpr) {
        match b.op {
            ast::BinaryOp::InstanceOf | ast::BinaryOp::In => {
                b.left.visit_with(self);
                self.read_only(&b.right);
            }
            ast::BinaryOp::EqEqEq | ast::BinaryOp::NotEqEq => {
                self.read_only(&b.left);
                self.read_only(&b.right);
            }
            _ => b.visit_children_with(self),
        }
    }

    fn visit_simple_assign_target(&mut self, t: &ast::SimpleAssignTarget) {
        match t {
            ast::SimpleAssignTarget::Member(m) if self.holder(&m.obj) == Some(CONSTRUCTOR) => {
                self.out.insert(CONSTRUCTOR);
            }
            ast::SimpleAssignTarget::Paren(x) => self.target(&x.expr),
            ast::SimpleAssignTarget::TsAs(x) => self.target(&x.expr),
            ast::SimpleAssignTarget::TsNonNull(x) => self.target(&x.expr),
            ast::SimpleAssignTarget::TsTypeAssertion(x) => self.target(&x.expr),
            ast::SimpleAssignTarget::TsSatisfies(x) => self.target(&x.expr),
            _ => {}
        }
        t.visit_children_with(self);
    }

    fn visit_update_expr(&mut self, u: &ast::UpdateExpr) {
        self.unrecorded_target(&u.arg);
        u.visit_children_with(self);
    }

    fn visit_for_head(&mut self, h: &ast::ForHead) {
        if let ast::ForHead::Pat(p) = h {
            match &**p {
                ast::Pat::Expr(e) => self.unrecorded_target(e),
                ast::Pat::Ident(id) if builtin_name(&id.id.sym) => {
                    self.out.insert(GLOBAL);
                }
                // A destructuring head: any store it holds is unrecorded.
                ast::Pat::Array(_) | ast::Pat::Object(_) => {
                    self.out.insert(GLOBAL);
                }
                _ => {}
            }
        }
        h.visit_children_with(self);
    }

    fn visit_binding_ident(&mut self, b: &ast::BindingIdent) {
        self.declares(&b.id.sym);
    }

    fn visit_fn_decl(&mut self, f: &ast::FnDecl) {
        self.declares(&f.ident.sym);
        f.visit_children_with(self);
    }

    fn visit_pat(&mut self, p: &ast::Pat) {
        if let ast::Pat::Expr(e) = p {
            self.target(e);
        }
        p.visit_children_with(self);
    }

    fn visit_object_pat_prop(&mut self, p: &ast::ObjectPatProp) {
        let key = match p {
            ast::ObjectPatProp::KeyValue(kv) => super::prop_name_key(&kv.key),
            ast::ObjectPatProp::Assign(a) => Some(a.key.id.sym.to_string()),
            ast::ObjectPatProp::Rest(_) => None,
        };
        if key.as_deref() == Some("constructor") {
            self.out.insert(CONSTRUCTOR);
        }
        p.visit_children_with(self);
    }

    fn visit_prop(&mut self, p: &ast::Prop) {
        if let ast::Prop::Shorthand(id) = p {
            if GLOBAL_OBJECT_NAMES.contains(&id.sym.as_ref()) {
                self.out.insert(GLOBAL);
            }
        }
        p.visit_children_with(self);
    }

    fn visit_function(&mut self, f: &ast::Function) {
        let outer = std::mem::replace(&mut self.this_is_global, !self.strict);
        f.visit_children_with(self);
        self.this_is_global = outer;
    }

    fn visit_getter_prop(&mut self, g: &ast::GetterProp) {
        let outer = std::mem::replace(&mut self.this_is_global, !self.strict);
        g.visit_children_with(self);
        self.this_is_global = outer;
    }

    fn visit_setter_prop(&mut self, s: &ast::SetterProp) {
        let outer = std::mem::replace(&mut self.this_is_global, !self.strict);
        s.visit_children_with(self);
        self.this_is_global = outer;
    }

    fn visit_class(&mut self, c: &ast::Class) {
        c.super_class.visit_with(self);
        let this = std::mem::replace(&mut self.this_is_global, false);
        let strict = std::mem::replace(&mut self.strict, true);
        c.decorators.visit_with(self);
        c.body.visit_with(self);
        self.this_is_global = this;
        self.strict = strict;
    }
}

/// May code the scans cannot name write into the global object: it is handed
/// on, stored into under a key known only at run time, or interpreted code
/// runs?
fn global_open(s: &PatchedBuiltins) -> bool {
    s.contains(&(HANDED_ON.to_string(), GLOBAL.to_string()))
        || global_any_key_store(s)
        || s.dynamic_code_reach.rebinds_global_functions()
}

/// Does the global `name` hold its builtin function on every path? Not
/// answered for `gc`, which a host has or has not (Node: `--expose-gc`).
pub(crate) fn global_function_fixed(name: &str) -> bool {
    is_global_function(name)
        && name != "gc"
        && !global_function_patched(name)
        && !with_set(global_open).unwrap_or(false)
}

/// Is `ns.member` a builtin function that holds on every path? Any store onto
/// `ns` ends that: a function the program puts there gets `ns` as `this`. A
/// constructor is also reached without its name, so there every store of the
/// program that may name `member` ends it (`stores`).
pub(crate) fn namespace_function_fixed(ns: &str, member: &str) -> bool {
    is_builtin_namespace(ns)
        && crate::analysis::is_builtin_static_function_member(ns, member)
        && holder_fixed(ns, member)
        && !(is_constructor(ns) && with_set(|s| stores::may_store(s, member)).unwrap_or(false))
}

/// Is `Array.prototype.member` a builtin function that holds on every path?
/// The other prototypes have no declaration of their functions here. A store
/// that reaches the prototype without its name (`x.__proto__`,
/// `Object.getPrototypeOf([])`) throws: the runtime keeps its members.
pub(crate) fn array_prototype_function_fixed(member: &str) -> bool {
    crate::lower::is_known_array_prototype_method(member)
        && !prototype_method_patched(member)
        && holder_fixed("Array", "prototype")
}

pub(super) fn is_constructor(ns: &str) -> bool {
    crate::analysis::builtin_constructor_length(ns).is_some()
}

fn holder_fixed(ns: &str, member: &str) -> bool {
    !namespace_member_replaceable(ns, member)
        && !with_set(|s| {
            global_open(s)
                || s.iter().any(|(owner, _)| owner == ns)
                || is_constructor(ns)
                    && s.contains(&(HANDED_ON.to_string(), CONSTRUCTOR.to_string()))
        })
        .unwrap_or(false)
}
