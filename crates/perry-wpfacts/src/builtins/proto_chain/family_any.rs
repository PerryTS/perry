//! Unknown reads on a builtin chain: the values a computed or written key
//! of a family's chain may hold.

use crate::builtins::*;

/// `dst` ⊇ what computed key `key` reads on family `fam`'s intrinsic chain
/// (of a value of kind `what`): the member under every name of the chain
/// the key may spell, as its named read finds it (`loads::family_member`:
/// the exact natives, `constructor`, data kinds), the methods of
/// `Object.prototype` the family does not shadow
/// (`BuiltinNs::ObjectProtoMethod`), and what a store into ⊤ wrote. Not
/// `__proto__`: the prototype would be `ObjectProto`, which stands for
/// every builtin prototype, as a value (an open gap, as before). Where
/// the chain of `of` (a primitive's: `None`) is final under any key
/// (`locked_chain_read` of `STAR_KEY`, DEC 250), only `constructor`, which
/// the lock exempts, may have been written there. A family with no member
/// table (Box, Wrapper, Opaque) reads an undescribed builtin function.
pub(crate) fn family_any(
    m: &mut Model,
    of: Option<Tok>,
    fam: Family,
    what: Option<&'static str>,
    key: Key,
    dst: NodeId,
) {
    match members::chain_names(fam) {
        Some(_) => {
            let n = chain_any_node(m, fam, what, key);
            m.edge(n, dst);
            // An accessor's getter runs on the value read (`of`), as its
            // named read does: its result depends on the receiver, so it
            // is no part of the shared chain node.
            for a in chain_accessors(m, fam, what, key) {
                loads::family_member(m, of, fam, what, a, dst);
            }
        }
        None => {
            family_ctor(m, fam, dst);
            let bf = builtin_fn(m, "computed key on a described chain");
            m.add_tok(dst, bf);
            m.add_prim(dst, prim::ALL);
            let f = m.tok(TokKind::Builtin(BuiltinNs::ObjectProtoMethod));
            m.add_tok(dst, f);
        }
    }
    m.add_prim(dst, prim::UNDEF);
    if let Some(names) = m.finite_key_names(key) {
        for name in names {
            let a = m.atom(&name);
            if !intrinsic_unwritten(m, fam, what, a, NativeMiss::Load(dst)) {
                opaque_member(m, dst);
            }
        }
        return;
    }
    let star = m.atom(crate::STAR_KEY);
    let locked = match of {
        Some(of) => locked_chain_read(m, of, star),
        None => members::locked_read(fam, what, crate::STAR_KEY),
    };
    if !locked {
        any_written(m, dst);
    }
    if !m.key_may_name_str(key, "constructor") {
        return;
    }
    let ctor = m.atom("constructor");
    if !intrinsic_unwritten(m, fam, what, ctor, NativeMiss::Load(dst)) {
        opaque_member(m, dst);
    }
}

/// A computed read of a builtin prototype may find any key a store into ⊤
/// wrote, now or later in the solve (`native_written` of `STAR_KEY`).
/// The node of family `fam`'s intrinsic chain (of a value of kind `what`)
/// under computed key `key`: the member under every name of the chain the
/// key may spell, as its named read finds it (`loads::family_member`), and
/// the methods of `Object.prototype` the family does not shadow. It depends
/// on the chain and the key only, never on the value read: one node, filled
/// once, every read of every such value an edge from it.
fn chain_any_node(m: &mut Model, fam: Family, what: Option<&'static str>, key: Key) -> NodeId {
    if let Some(&n) = m.chain_any_nodes.get(&(fam, what, key)) {
        return n;
    }
    let n = m.node_l("builtin-chain-any");
    m.chain_any_nodes.insert((fam, what, key), n);
    let mut object_method = false;
    for name in members::chain_names(fam).into_iter().flatten() {
        if Model::proto_link(name) || !m.key_may_name_str(key, name) {
            continue;
        }
        if members::own(fam, name).is_none()
            && matches!(members::member(Family::Object, name), Some(Mem::Fn))
        {
            object_method = true;
            continue;
        }
        if matches!(members::member(fam, name), Some(Mem::Fn)) && realm_accessor(m, fam, what, name)
        {
            continue;
        }
        let a = m.atom(name);
        loads::family_member(m, None, fam, what, a, n);
    }
    if object_method {
        let f = m.tok(TokKind::Builtin(BuiltinNs::ObjectProtoMethod));
        m.add_tok(n, f);
    }
    n
}

/// The accessors of family `fam`'s intrinsic chain (of a value of kind
/// `what`) whose names computed key `key` may spell: their getters run per
/// receiver (`family_any`), never in the shared `chain_any_node`.
fn chain_accessors(m: &mut Model, fam: Family, what: Option<&'static str>, key: Key) -> Vec<Atom> {
    let mut out = vec![];
    for name in members::chain_names(fam).into_iter().flatten() {
        if Model::proto_link(name) || !m.key_may_name_str(key, name) {
            continue;
        }
        if members::own(fam, name).is_none()
            && matches!(members::member(Family::Object, name), Some(Mem::Fn))
        {
            continue;
        }
        if matches!(members::member(fam, name), Some(Mem::Fn)) && realm_accessor(m, fam, what, name)
        {
            out.push(m.atom(name));
        }
    }
    out
}

/// The OPTIMISTIC JSON-key read (`Model::json_key_optimistic`) of the
/// intrinsic chain of `t`: no member, no `constructor`; only what a store
/// into ⊤ may have written there (`family_any`'s unlocked case).
pub(crate) fn chain_written_only(m: &mut Model, t: Tok, dst: NodeId) {
    let star = m.atom(crate::STAR_KEY);
    if !locked_chain_read(m, t, star) {
        any_written(m, dst);
    }
}

pub(in crate::builtins) fn any_written(m: &mut Model, dst: NodeId) {
    let star = m.atom(crate::STAR_KEY);
    if !intrinsic_miss(m, star, NativeMiss::Load(dst)) {
        opaque_member(m, dst);
    }
}
