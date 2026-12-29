//! The host-only forms of a declaration, as `builtins::effects::run_native`
//! runs them (HOSTSURF §1.4; FMAIN decisions b-e):
//! - `pool(p)`: one node per provider pool holding what the declarations
//!   store into it and the births that name it, nothing else (decision d);
//! - `native(<birth>)`: the birth's tokens, one per interface;
//! - `is(slot, I)` and `stores(.., interface: I)`: the slot's platform
//!   objects implementing `I` (the WebIDL brand check, `branded`);
//! - `fresh_by_tag(arg, rel)`: a constant tag in the relation's map gives
//!   that interface's object, any other tag one object per interface of
//!   map ∪ default (decision e);
//! - `global`: the realm's global object (R0, decision b);
//! - an interface object's [[Construct]] (`new I(..)`, `super(..)`) is
//!   `host::construct`'s.
use crate::model::{BuiltinNs, CallId, Cons, Model, NodeId, Tok, TokKind};

fn table() -> &'static super::HostTable {
    super::current().expect("a host-surface form runs under the compile's host table")
}

/// The node of provider pool `name`.
pub(crate) fn pool(m: &mut Model, name: &'static str) -> NodeId {
    if let Some(&(_, n)) = m.host_pools.iter().find(|(p, _)| *p == name) {
        return n;
    }
    let n = m.node_l("host-pool");
    m.host_pools.push((name, n));
    // The runtime realm's own pool (`node:<module>:<what>`) has no births.
    if perry_hir::realm_manifest::runtime_pool(name) {
        crate::builtins::realm_reaches_pools(m);
        return n;
    }
    for b in table().births.iter().filter(|b| b.pools.contains(&name)) {
        for t in birth(m, b.name) {
            m.add_tok(n, t);
        }
    }
    n
}

/// Is `name` a birth of a loaded provider?
pub(crate) fn is_birth(name: &str) -> bool {
    super::current().is_some_and(|h| h.birth(name).is_some())
}

/// The tokens of birth `name`: one per interface it stands for, each an
/// object whose [[Prototype]] is that interface's prototype (born once per
/// model, before any program code runs).
pub(crate) fn birth(m: &mut Model, name: &str) -> Vec<Tok> {
    if let Some((_, ts)) = m.host_births.iter().find(|(b, _)| *b == name) {
        return ts.clone();
    }
    let b = table().birth(name).expect("a validated birth");
    let ts: Vec<Tok> = b
        .protos
        .iter()
        .map(|p| crate::builtins::anon_tmpl(m, host_proto(p)))
        .collect();
    m.host_births.push((b.name, ts.clone()));
    ts
}

/// The host table's own spelling of prototype `p` (a `&'static` name the
/// realm view resolves).
pub(crate) fn host_proto(p: &str) -> &'static str {
    crate::builtins::members::realm_entry(p)
        .expect("a validated host prototype")
        .name
}

/// A node holding the birth's tokens (`native(<birth>)`).
pub(crate) fn birth_node(m: &mut Model, name: &str) -> NodeId {
    let n = m.node_l("host-birth");
    for t in birth(m, name) {
        m.add_tok(n, t);
    }
    n
}

/// `is(slot, I)` and `stores(src -> dst, interface: I)`: the values of
/// `src` an argument of WebIDL interface type `I` accepts (the conversion
/// to an interface type: a platform object implementing `I`, else a
/// TypeError, §1.4.2). `Cons::Brand` keeps the host-born objects that
/// `branded` admits, ⊤ and markers, and the program class instances a
/// `super()` into an interface's [[Construct]] made platform objects
/// (`construct::brand_slot`); a primitive, any other program object, a
/// Proxy, a function never flows.
pub(crate) fn is(m: &mut Model, src: NodeId, interface: &str) -> NodeId {
    let dst = m.node_l("host-is");
    let proto = m.atom(&format!("{interface}.prototype"));
    m.cons(src, Cons::Brand { proto, dst });
    dst
}

/// Is host-born `t` a platform object implementing the interface whose
/// prototype is `proto` (`<provider>:I.prototype`)? A provider makes one:
/// a birth, a `fresh(..)` / `fresh_by_tag(..)` result, a `new I(..)`
/// result (`construct`) or a host singleton, each a `BObj` whose `what` is
/// its host declaration. (A program subclass instance `super()` made one
/// is `construct::brand_slot`'s.) It implements `I` when
/// the declared chain from `what` reaches `I.prototype`: `I` itself or an
/// interface inheriting from it (the manifest's `parent` links, which are
/// the interfaces' inheritance).
pub(crate) fn branded(m: &Model, t: Tok, proto: &str) -> bool {
    let Some(h) = super::current() else {
        return false;
    };
    let TokKind::Obj(tm, _) = m.toks[t as usize] else {
        return false;
    };
    let crate::model::TmplKind::BObj { what, .. } = m.tmpls[tm as usize].kind else {
        return false;
    };
    let mut at = h.entry(what);
    while let Some(e) = at {
        if e.name == proto {
            return true;
        }
        at = e.proto.and_then(|p| h.entry(p));
    }
    false
}

/// The prototypes `fresh_by_tag(arg, rel)` makes an object of at `call`.
pub(crate) fn tag_protos(m: &Model, call: CallId, arg: u8, relation: &str) -> Vec<&'static str> {
    let r = table().relation(relation).expect("a validated relation");
    let tag = (arg == 0)
        .then(|| m.call_lit.get(&call))
        .flatten()
        .map(|a| m.atoms[*a as usize].as_str());
    if let Some(p) = tag.and_then(|t| r.map.iter().find(|(k, _)| *k == t)) {
        return vec![host_proto(p.1)];
    }
    let mut all: Vec<&'static str> = r.map.iter().map(|(_, p)| host_proto(p)).collect();
    all.push(host_proto(r.default));
    all.sort();
    all.dedup();
    all
}

/// A node holding the global object (`global`).
pub(crate) fn global_node(m: &mut Model) -> NodeId {
    let t = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
    let n = m.node_l("host-global");
    m.add_tok(n, t);
    n
}

/// `dst` ⊇ [[Get]] of `n` on the global object when a provider declares
/// `n` there (`HostTable::global_key`; a `replaces` key included): what
/// the program stored under it, and the provider's own member: its data
/// value, its method, or its getter's declared result. An `open` getter is
/// unknown code (§2.5): its result is a ⊤ seed that names the member.
/// `false`: no provider declares `n`.
pub(crate) fn global_load(m: &mut Model, n: &str, dst: NodeId) -> bool {
    use perry_hir::realm_manifest::RealmOwnValue as V;
    let Some(h) = super::current().filter(|h| h.global_key(n)) else {
        return false;
    };
    let g = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
    let a = m.atom(n);
    let f = crate::builtins::global_field(m, g, a);
    m.edge(f, dst);
    let e = h
        .entry("%Global%")
        .expect("a provider global extends %Global%");
    let Some(o) = e.own.iter().find(|o| o.key == n && !o.symbol) else {
        return true;
    };
    match o.value {
        V::Undefined => m.add_prim(dst, crate::model::prim::UNDEF),
        V::Null => m.add_prim(dst, crate::model::prim::NULL),
        V::Boolean => m.add_prim(dst, crate::model::prim::BOOL),
        V::Number => m.add_prim(dst, crate::model::prim::NUM),
        V::String => m.add_prim(dst, crate::model::prim::STR),
        V::Symbol => m.add_prim(dst, crate::model::prim::SYMBOL),
        V::Reference(r) => {
            reference_value(m, r, dst);
        }
        V::Accessor { get: Some(get), .. } => {
            let d = crate::builtins::members::realm_entry(get).expect("a validated getter");
            if crate::builtins::interpretable(d.effects) {
                crate::builtins::getter_load(m, d, g, a, dst);
            } else {
                unknown(m, dst, d.name);
            }
        }
        V::Accessor { get: None, .. } => m.add_prim(dst, crate::model::prim::UNDEF),
        V::Primitive => m.add_prim(dst, crate::model::prim::ALL),
        V::Function | V::Any | V::Other => unknown(m, dst, e.name),
    }
    true
}

/// `dst` ⊇ the value a provider's data property `Reference(r)` holds: the
/// host function `r` (a method's entry), or the host object `r`. `false`:
/// `r` is perry's own declaration (its readers model it).
pub(crate) fn reference_value(m: &mut Model, r: &str, dst: NodeId) -> bool {
    let Some(d) = super::current().and_then(|h| h.entry(r)) else {
        return false;
    };
    let t = match d.kind {
        perry_hir::realm_manifest::RealmKind::Method => {
            m.tok(TokKind::BuiltinFn(crate::model::Native::Member {
                identity: d.name,
                holder: None,
            }))
        }
        _ => object_tok(m, d.name),
    };
    m.add_tok(dst, t);
    true
}

/// The declared setter a [[Set]] of `name` on host object `t` meets on
/// its declared chain (`realm_born_setter`), when it declares effects the
/// interpreter runs. `None`: `t` is no host object, or the chain has no
/// such setter (a data member, a getter-only or undeclared accessor:
/// their own paths).
pub(crate) fn chain_setter(
    m: &Model,
    t: Tok,
    name: &str,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    let h = super::current()?;
    let TokKind::Obj(tm, _) = m.toks[t as usize] else {
        return None;
    };
    let crate::model::TmplKind::BObj { what, .. } = m.tmpls[tm as usize].kind else {
        return None;
    };
    match crate::builtins::realm_born_setter(h.entry(what)?, name)? {
        crate::builtins::RealmSetter::Declared(e) => Some(e),
        _ => None,
    }
}

/// A provider declares (or replaces) global `n`.
pub(crate) fn provider_global(n: &str) -> bool {
    super::current().is_some_and(|h| h.global_key(n))
}

/// `n` on the global sentinel is `console.<n>` (the console lowering's
/// names) and a provider declares (replaces) `console`: the call is a
/// member call on the provider's console (`console_call`), neither perry's
/// Console model nor a bare global `n`.
pub(crate) fn console_sentinel(n: &str) -> bool {
    provider_global("console") && perry_hir::method_call::console_method_name(n)
}

/// `console.<n>(...)` (lowered as a call of `n` on the global sentinel)
/// when a provider declares `console`: a call of member `n` of the values
/// global `console` holds (`global_load`), with that value as `this`.
pub(crate) fn console_call(m: &mut Model, n: &str, call: CallId) -> bool {
    if !console_sentinel(n) {
        return false;
    }
    let v = m.node_l("host-console");
    global_load(m, "console", v);
    let key = crate::model::Key::Named(m.atom(n));
    m.cons(v, Cons::MCall { key, call });
    true
}

/// `call` of global `n` (`setTimeout(f, t, ...a)`, `globalThis.n(...)`)
/// when a provider declares `n`: a call of each value the global holds
/// under it (`global_load`), with the global object as `this`. Perry's own
/// by-name model of `n` does not run: the provider's member replaced it.
pub(crate) fn global_call(m: &mut Model, n: &str, call: CallId) -> bool {
    if !provider_global(n) {
        return false;
    }
    let v = m.node_l("host-global-callee");
    global_load(m, n, v);
    let g = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
    m.cons(v, Cons::CallThis { call, this: g });
    true
}

/// The value of an `open` member: unknown code made it (§2.5, decision
/// d). `PERRY_FACTS_STOP_ON_TOP` names the member.
pub(crate) fn unknown(m: &mut Model, dst: NodeId, member: &'static str) {
    m.add_top(dst, |_| {
        format!("host member {member} is open (unknown code)")
    });
    m.add_prim(dst, crate::model::prim::ALL);
}

/// The [[Prototype]] of host singleton `what` (one object `object_tok`
/// made, an interface object or a namespace such as `console`, whose
/// declaration is `what` itself): the parent its declaration names,
/// `Some(None)` for null. `None`: `what` is no host singleton (a host
/// instance's `what` is its prototype's declaration, `birth`).
pub(crate) fn singleton_parent(m: &Model, what: &str) -> Option<Option<&'static str>> {
    let h = super::current()?;
    if h.birth(what).is_some() || !m.host_births.iter().any(|(b, _)| *b == what) {
        return None;
    }
    Some(h.entry(what)?.proto)
}

/// The token of host object `name`: a prototype `X.prototype` is
/// `NativeProto(X)` (`loads::realm_proto_tok`'s spelling); any other host
/// object (an interface object, a namespace such as `console`) is one
/// object born once per model whose declaration is `name`'s.
pub(crate) fn object_tok(m: &mut Model, name: &'static str) -> Tok {
    if name.ends_with(".prototype") {
        return crate::builtins::realm_proto_tok(m, name);
    }
    if let Some((_, ts)) = m.host_births.iter().find(|(b, _)| *b == name) {
        return ts[0];
    }
    let t = crate::builtins::anon_tmpl(m, name);
    m.host_births.push((name, vec![t]));
    t
}
