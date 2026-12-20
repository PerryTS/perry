//! The holders of a typed array's chain under their own identities, and what
//! a relink of a builtin prototype takes away from the lookups past it.

use super::{locked_chain, writes::miss_on_holders};
use crate::builtins::*;
use crate::model::prim;
use crate::ta_protos::typed_array_protos;

fn is_typed_array(m: &Model, t: Tok) -> bool {
    matches!(m.toks[t as usize], TokKind::Obj(tm, _)
        if matches!(m.tmpls[tm as usize].kind, TmplKind::BObj { what: "TypedArray", .. }))
}

/// The holders a lookup on a typed array passes before `Object.prototype`
/// (`native_chain` of its kind): the concrete prototypes its receivers `ts`
/// may be born with (every kind's when there is none), then
/// `%TypedArray%.prototype` (ECMA-262 23.2.7).
pub(crate) fn typed_array_holders(m: &Model, ts: &[Tok]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if m.ta_proto_sabotage {
        return native_chain("TypedArray");
    }
    if ts.is_empty() {
        out.extend(TYPED_ARRAYS.iter().map(|n| n.to_string()));
    }
    for &t in ts.iter().filter(|&&t| is_typed_array(m, t)) {
        for n in typed_array_protos(m, t) {
            if !out.iter().any(|o| o == n) {
                out.push(n.to_string());
            }
        }
    }
    out.extend(native_chain("TypedArray"));
    out
}

/// The holders before `Object.prototype` a lookup on receiver `t` (of
/// builtin kind `holder`) passes.
pub(super) fn holders(m: &Model, t: Option<Tok>, holder: &str) -> Vec<String> {
    match (holder, t) {
        ("TypedArray", Some(t)) => typed_array_holders(m, &[t]),
        ("TypedArray", None) => typed_array_holders(m, &[]),
        _ => native_chain(holder),
    }
}

/// [`intrinsic_miss_on`] for a key `%TypedArray%.prototype` or a kind's own
/// prototype defines: the lookup ends there, so `Object.prototype` is not
/// asked. `false`: the caller gives the opaque answer.
pub(crate) fn typed_chain_miss(m: &mut Model, t: Tok, a: Atom, miss: NativeMiss) -> bool {
    let names = typed_array_holders(m, &[t]);
    miss_on_holders(m, &names, a, &miss)
}

/// Rule C1 (`Model::ta_length_getter`) names the getter the birth chain
/// holds. A prototype the program gave `K.prototype` or
/// `%TypedArray%.prototype` may hold another `length`, or none (10.1.8.1):
/// the read takes what a write of those holders stored too.
pub(crate) fn typed_length_written(m: &mut Model, t: Tok, a: Atom, dst: NodeId) {
    if !typed_chain_miss(m, t, a, NativeMiss::Load(dst)) {
        opaque_member(m, dst);
    }
}

/// R-RELINK-LOST: builtin prototype `t` was given a prototype of `given`
/// (ECMA-262 10.1.2), whose chain the solve knows (`seen`: its objects). A
/// lookup that passes `t` no longer reaches the prototypes `t` was born
/// before: each key they define is what a [[Get]] on the given prototype
/// finds (10.1.8.1). Those keys, without the ones the given chain holds
/// (`keys`, written by the caller) and the ones `t` itself defines. The keys
/// of `Object.prototype` are lost only when the given chain may end in
/// `null` before it.
pub(in crate::builtins) fn lost_keys(
    m: &mut Model,
    t: Tok,
    given: NodeId,
    seen: &[Tok],
    keys: &[Atom],
) -> Vec<Atom> {
    if m.ta_proto_sabotage {
        return Vec::new();
    }
    let TokKind::NativeProto(name, _) = &m.toks[t as usize] else {
        return Vec::new();
    };
    let Some(own) = locked_chain::native_chain_start(name) else {
        return Vec::new();
    };
    let mut ends = m.nodes[given as usize].prim & prim::NULL != 0;
    for &u in seen {
        if !matches!(m.toks[u as usize], TokKind::ObjectProto) {
            let pn = m.proto_node(u);
            ends |= m.nodes[pn as usize].prim & prim::NULL != 0;
        }
    }
    let mut names: Vec<String> = Vec::new();
    let mut at = own.proto.and_then(members::realm_entry);
    while let Some(e) = at {
        if e.name == "Object.prototype" && !ends {
            break;
        }
        for o in e.own.iter() {
            let key = match o.key.strip_prefix("@@") {
                Some(wk) if o.symbol => format!("{WK_PREFIX}{wk}"),
                _ => o.key.to_string(),
            };
            if !own.own.iter().any(|p| members::realm_key_is(p, &key)) && !names.contains(&key) {
                names.push(key);
            }
        }
        at = e.proto.and_then(members::realm_entry);
    }
    names
        .iter()
        .map(|n| m.atom(n))
        .filter(|a| !keys.contains(a))
        .collect()
}
