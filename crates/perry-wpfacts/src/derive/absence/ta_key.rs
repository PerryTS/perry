//! R-TA-KEY-MISS: a typed-array read whose key may be `undefined` misses.
use super::*;
use crate::builtins::NativeFamily;

/// Rule R-TA-KEY-MISS, one (receiver, key) copy of an element read.
///
/// ECMA-262 13.3.3 / 7.1.19 ToPropertyKey: the key `undefined` is the String
/// "undefined", a Number `n` is Number::toString(n). 10.4.5.4 [[Get]] of an
/// integer-indexed exotic object: a CanonicalNumericIndexString (7.1.21:
/// every Number's string) is TypedArrayGetElement (10.4.5.15), an element or
/// `undefined`, and looks no property up; "undefined" is none, so the read
/// is OrdinaryGet (10.1.8.1): the receiver's own property "undefined", then
/// each object of its prototype chain, getters and Proxy traps run.
///
/// `Ok(true)`: the key is a Number, a BigInt or `undefined` at this copy, it
/// may be `undefined`, and no receiver value nor any object on a receiver's
/// chain can hold a property named "undefined" (data or accessor) at any
/// time of the run: the read under that key gives `undefined` and runs no
/// code. Nothing is claimed for a BigInt key: its digits may spell no
/// canonical numeric string (10n ** 21n), and such a read walks the chain.
/// The solve cannot leave BigInts out where a key comes from a view
/// (`subarray`): a view's element kind is proven after it (`ta_elements`),
/// and `Model::typed_array_elem_prim` holds both until then. The consumer
/// proves the key an integer element or a miss from that kind itself.
/// `Ok(false)`: the key holds no `undefined` (no claim is needed).
/// `Err`: the condition that refuses. Flow-insensitive: a property
/// installed after the read's first execution refuses as one before it.
///
/// Every part is an existing proof:
/// - own: [`native_own_free`] (no recorded own store whose key may name it,
///   no relink, no escape, no hard mark but B1, no accessor on the token),
///   and nothing under the token's any-key node: a copy of keys the model
///   does not name (`Object.assign` from an unknown source) is recorded
///   there alone;
/// - the chain is kind prototype, `%TypedArray%.prototype`,
///   `Object.prototype`: no holder relinked (`super_relink`, ⊤ is every
///   holder) or given a prototype (`native_given`), no virtual or foreign
///   prototype;
/// - no holder declares the name (`typed_array_chain_absent`);
/// - no holder is written under it ([`builtin_protos_unwritten_for`],
///   [`object_proto_unwritten`]), and no recorded native write or accessor
///   on a holder may name it, data or accessor, getter or setter.
///
/// A dropped node (key or receiver) is not recorded in full and refuses.
pub(crate) fn ta_key_miss(m: &Model, recv: NodeId, idx: NodeId) -> Result<bool, &'static str> {
    let k = &m.nodes[idx as usize];
    if k.dropped() {
        return Err("key:dropped");
    }
    if !k.pts.is_empty() || k.prim & !(prim::NUM | prim::BIGINT | prim::UNDEF) != 0 {
        return Err("key:not-number-or-undefined");
    }
    let r = &m.nodes[recv as usize];
    if r.dropped() {
        return Err("receiver:dropped");
    }
    if k.prim & prim::UNDEF == 0 {
        return Ok(false);
    }
    if r.prim & !(prim::NULL | prim::UNDEF) != 0 {
        return Err("receiver:primitive");
    }
    if r.pts.contains_tok(TOP) {
        return Err("receiver:top");
    }
    // The solve's rule K8 (`Cons::IdxKey`) interns the name when a receiver
    // object meets a key that holds `undefined`: without the atom this read
    // was not solved for such a pair, and nothing is claimed.
    let Some(&a) = m.atom_index.get("undefined") else {
        return Err("key:name-unknown");
    };
    let toks = r.pts.to_sorted();
    typed_chain_kept(m, &toks, a)?;
    // The values of a copy of keys the model does not name (`Object.assign`
    // from a source with computed or unknown keys, `Model::spread_into`) sit
    // on the token's any-key nodes (`Model::any_key_node`), as the named
    // key's own field would.
    let holds = |n: Option<&NodeId>| {
        n.is_some_and(|&n| {
            let nd = &m.nodes[n as usize];
            nd.dropped() || !nd.pts.is_empty() || nd.prim != 0
        })
    };
    if toks
        .iter()
        .any(|t| holds(m.fields.get(&(*t, a))) || holds(m.named_any.get(t)))
    {
        return Err("own:unnamed-key-write");
    }
    if toks
        .iter()
        .any(|&t| !crate::builtins::typed_array_chain_absent(m, t, "undefined"))
    {
        return Err("chain:declares-the-name");
    }
    if !object_proto_unwritten(m, a) {
        return Err("chain:written");
    }
    Ok(true)
}

/// The conditions of R-TA-KEY-MISS and R-TA-MEMBER (a method call on typed
/// arrays, [`native_member`]) that are about the program, for receivers
/// `toks` and key `a`: every receiver is a typed array the realm made, holds
/// no own property that may be named `a`, and has the chain it was born with
/// (kind prototype, `%TypedArray%.prototype`, `Object.prototype`), no object
/// of which was relinked or written under a key that may be `a`. What the
/// realm itself puts under `a` is the caller's question. `Err`: the
/// condition that refuses.
pub(in crate::derive) fn typed_chain_kept(
    m: &Model,
    toks: &[Tok],
    a: Atom,
) -> Result<(), &'static str> {
    let mut protos: Vec<&'static str> = Vec::new();
    for &t in toks {
        let TokKind::Obj(tm, _) = m.toks[t as usize] else {
            return Err("receiver:not-typed-array");
        };
        let typed = matches!(
            m.tmpls[tm as usize].kind,
            TmplKind::BObj {
                what: "TypedArray",
                ..
            }
        );
        if !typed || !m.typed_array_elements(t) {
            return Err("receiver:not-typed-array");
        }
        if !native_own_free(m, NativeFamily::TypedArray, t, a) {
            return Err("own:may-hold-the-name");
        }
        for p in crate::ta_protos::typed_array_protos(m, t) {
            if !protos.contains(&p) {
                protos.push(p);
            }
        }
    }
    // `native_proto_alias` mirrors writes through described prototypes on
    // ObjectProto: that shared holder counts too.
    let holder = |h: Tok| {
        h == TOP
            || toks.contains(&h)
            || match &m.toks[h as usize] {
                TokKind::ObjectProto => true,
                TokKind::NativeProto(n, _) => n == "%TypedArray%" || protos.contains(&n.as_str()),
                _ => false,
            }
    };
    let relinked =
        |h: Tok| holder(h) && !m.ta_member_off(if toks.contains(&h) { "5" } else { "5a" });
    if m.super_relink.iter().copied().any(relinked)
        || m.native_given.iter().any(|&(h, _)| relinked(h))
    {
        return Err("chain:relinked");
    }
    if !m.ta_member_off("4")
        && builtin_protos_unwritten_for(m, Some(NativeFamily::TypedArray), toks, a).is_err()
    {
        return Err("chain:written");
    }
    // A recorded key that may spell the name: the name itself, every key,
    // a computed-key mark (a prefix or entry shape is not asked: refused).
    let names = |ka: Atom| {
        ka == a || m.atoms[ka as usize].as_str() == crate::STAR_KEY || m.atom_is_mark(ka)
    };
    if m.ta_member_off("4a") {
        return Ok(());
    }
    let asked = |h: Tok| holder(h) && !(toks.contains(&h) && m.ta_member_off("3"));
    if m.native_writes
        .iter()
        .any(|(&(h, ka), _)| asked(h) && ka.is_none_or(names))
    {
        return Err("chain:native-write");
    }
    if m.accessors
        .iter()
        .any(|(&(h, ka), _)| asked(h) && names(ka))
    {
        return Err("chain:accessor");
    }
    Ok(())
}
