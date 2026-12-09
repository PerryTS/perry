//! HOSTCTOR: an interface object's [[Construct]] (`HostConstruct`, WebIDL
//! §3.7.1; HTML [HTMLConstructor]). The platform object is made by `I`'s
//! constructor steps with the prototype `new.target.prototype`:
//! - `new I(..)`: a fresh platform object of `I.prototype` born at the call
//!   (a `BObj` of the host prototype, as a `fresh(I.prototype)` result);
//! - `super(..)` in `class X extends I`: the instance under construction,
//!   the token `new` of the actual new.target made (prototype X.prototype
//!   or a subclass's). It is a platform object of `I` from then on: its
//!   internal slot `[[Implements P]]` holds it, for every prototype `P` on
//!   `I.prototype`'s declared chain, and the brand check
//!   (`host::effects::branded_slot`) reads that slot.
//!
//! The declared effects run with `this` and `result` the object made. The
//! illegal constructor (`returns(never)`) makes nothing. An interface
//! object without a construct keeps its old path (no entry here).
use super::table::CONSTRUCT;
use crate::model::{Atom, CallId, Model, TmplKind, Tok, TokKind};
use perry_hir::realm_manifest::{RealmEffect, RealmEntry, RealmOperand};

/// The [[Construct]] entry of host interface object `t`, when its manifest
/// declares one.
pub(crate) fn entry(m: &Model, t: Tok) -> Option<&'static RealmEntry> {
    let h = super::current()?;
    let TokKind::Obj(tm, _) = m.toks[t as usize] else {
        return None;
    };
    let TmplKind::BObj { what, .. } = m.tmpls[tm as usize].kind else {
        return None;
    };
    if m.is_marker(t) {
        return None;
    }
    h.entry(&format!("{what}.{CONSTRUCT}"))
}

/// The construct entry of the value the provider declares for global `n`
/// (`new I(..)` by name), when it is an interface object that declares one.
pub(crate) fn global_entry(n: &str) -> Option<&'static RealmEntry> {
    use perry_hir::realm_manifest::RealmOwnValue as V;
    let h = super::current().filter(|h| h.global_key(n))?;
    let g = h.entry("%Global%")?;
    let o = g.own.iter().find(|o| o.key == n && !o.symbol)?;
    let V::Reference(r) = o.value else {
        return None;
    };
    h.entry(&format!("{}.{CONSTRUCT}", super::table::realm_name(r)))
}

/// An `open` construct (HOSTSURF §2.5, `new Blob(parts)`): its steps are
/// unknown code, which `run_host_construct` never interprets. `new I(..)`
/// of it is the unknown constructor's (`Model::construct` of ⊤, as a call
/// of an `open` member is the unknown callee's), and `super(..)` into it
/// is a super call of an unknown parent.
pub(crate) fn open(e: &RealmEntry) -> bool {
    crate::builtins::declares_open(e.effects)
}

/// The illegal constructor (no constructor operation): it throws.
fn illegal(e: &RealmEntry) -> bool {
    matches!(e.effects, [RealmEffect::Returns(RealmOperand::Never)])
}

/// `I.prototype` of construct entry `e` (`I.<construct>`).
fn interface_proto(e: &RealmEntry) -> &'static str {
    let i = e
        .name
        .strip_suffix(CONSTRUCT)
        .and_then(|n| n.strip_suffix('.'))
        .expect("a construct entry is named `I.<construct>`");
    super::effects::host_proto(&format!("{i}.prototype"))
}

/// `new I(..)` at `call`: a fresh platform object of `I.prototype`, the
/// construct's effects on it, the call's result.
pub(crate) fn construct(m: &mut Model, e: &'static RealmEntry, call: CallId) {
    if illegal(e) {
        return;
    }
    let inst = crate::builtins::host_construct_birth(m, call, interface_proto(e));
    crate::builtins::run_host_construct(m, e, call, inst);
}

/// `super(..)` at `call` into `I`'s construct, `inst` the instance under
/// construction (prototype new.target.prototype): the construct's effects
/// on it, and its brand.
pub(crate) fn super_construct(m: &mut Model, e: &'static RealmEntry, call: CallId, inst: Tok) {
    if illegal(e) {
        return;
    }
    crate::builtins::run_host_construct(m, e, call, inst);
    let h = super::current().expect("a construct entry is a host entry");
    let mut at = h.entry(interface_proto(e));
    while let Some(p) = at {
        let a = implements(m, p.name);
        let n = m.field(inst, a);
        m.add_tok(n, inst);
        at = p.proto.and_then(|q| h.entry(q));
    }
}

/// The internal slot that holds a program class instance once `super()`
/// into a construct of an interface whose prototype chain reaches `proto`
/// made it a platform object.
pub(crate) fn implements(m: &mut Model, proto: &str) -> Atom {
    crate::builtins::internal_atom(m, &format!("Implements {proto}"))
}

/// The brand check of a program class instance `t` against interface
/// prototype `proto`: the node of its `[[Implements proto]]` slot (it holds
/// `t` once `super()` made it a platform object implementing that
/// interface; a later `super()` reaches it through the same node). `None`:
/// `t` is no class instance (a literal, a function, any other object):
/// no `super()` makes one a platform object; or no manifest declares a
/// construct.
pub(crate) fn brand_slot(m: &mut Model, t: Tok, proto: &str) -> Option<crate::model::NodeId> {
    if !super::current().is_some_and(|h| h.constructs) {
        return None;
    }
    let TokKind::Obj(tm, _) = m.toks[t as usize] else {
        return None;
    };
    if !matches!(
        m.tmpls[tm as usize].kind,
        TmplKind::Class {
            literal_shape: false,
            ..
        }
    ) || m.is_marker(t)
    {
        return None;
    }
    let a = implements(m, proto);
    Some(m.field_r(t, a))
}
