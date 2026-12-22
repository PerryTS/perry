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
    // Rule R-FAM: under a key with no finite name set the function members
    // are one summary value (`Native::Family`), not one token each. A
    // finite name set keeps every member exact.
    let summary = match key {
        Key::Any(shape) if !m.rfam_off && m.finite_key_names(key).is_none() => Some(shape),
        _ => None,
    };
    let mut object_method = false;
    let mut summarized: Vec<Native> = Vec::new();
    for name in members::chain_names(fam).into_iter().flatten() {
        match chain_any_name(m, fam, what, key, name) {
            ChainName::Skip => continue,
            ChainName::ObjectMethod => {
                object_method = true;
                continue;
            }
            ChainName::Member => {}
        }
        if let Some(n) = summary.and_then(|_| summarized_native(m, fam, what, name)) {
            summarized.push(n);
            continue;
        }
        let a = m.atom(name);
        loads::family_member(m, None, fam, what, a, n);
    }
    if !summarized.is_empty() {
        if m.explain {
            *m.bf_mints.entry("family summary (R-FAM)").or_insert(0) += 1;
        }
        let f = family_summary(m, summarized);
        m.add_tok(n, f);
    }
    if object_method {
        let f = m.tok(TokKind::Builtin(BuiltinNs::ObjectProtoMethod));
        m.add_tok(n, f);
    }
    n
}

/// How `chain_any_node` takes chain name `name` under computed key `key`.
enum ChainName {
    /// Not read: a prototype link, a name the key cannot spell, or a realm
    /// accessor (its getter runs per receiver, `chain_accessors`).
    Skip,
    /// `Object.prototype`'s method the family does not shadow: one
    /// `BuiltinNs::ObjectProtoMethod` value for all of them.
    ObjectMethod,
    /// The family's member, as its named read finds it.
    Member,
}

fn chain_any_name(
    m: &Model,
    fam: Family,
    what: Option<&'static str>,
    key: Key,
    name: &str,
) -> ChainName {
    if Model::proto_link(name) || !m.key_may_name_str(key, name) {
        return ChainName::Skip;
    }
    if members::own(fam, name).is_none()
        && matches!(members::member(Family::Object, name), Some(Mem::Fn))
    {
        return ChainName::ObjectMethod;
    }
    if matches!(members::member(fam, name), Some(Mem::Fn)) && realm_accessor(m, fam, what, name) {
        return ChainName::Skip;
    }
    ChainName::Member
}

/// Rule R-FAM: the native function `loads::family_member` reads under
/// `name` on family `fam`'s chain (of a value of kind `what`) when that
/// read is exactly one `BuiltinFn` value of the realm (its `Mem::Fn` arm
/// with a described native); `None` for every other member (data, a
/// constructor, an accessor's result, a wrapper's or an undescribed
/// member, an `Object.prototype` summary token), which stays exact.
fn summarized_native(
    m: &Model,
    fam: Family,
    what: Option<&'static str>,
    name: &str,
) -> Option<Native> {
    let fam = match (fam, what.map(members::box_chain)) {
        (Family::Box, Some(members::BoxChain::Object)) => Family::Object,
        _ => fam,
    };
    if !matches!(members::member(fam, name), Some(Mem::Fn)) || realm_accessor(m, fam, what, name) {
        return None;
    }
    if fam == Family::Collection
        && loads::realm_chain_start(what).is_some_and(|start| {
            matches!(
                members::realm_chain_find(start, name),
                members::RealmFind::Absent
            )
        })
    {
        return None;
    }
    let n = member_native(m, fam, what, name)?;
    match canonical_native(TokKind::BuiltinFn(n), !m.unit_mode) {
        TokKind::BuiltinFn(Native::Member { .. }) => Some(n),
        _ => None,
    }
}

/// Rule R-FAM: the summary value of member set `set`: one value per
/// distinct set (`Model::family_sets`), whatever key shape or chain read
/// it came from: two reads that may yield the same members yield the same
/// abstract value.
pub(in crate::builtins) fn family_summary(m: &mut Model, mut set: Vec<Native>) -> Tok {
    set.sort_by_key(|n| match n {
        Native::Member { identity, .. } => *identity,
        _ => "",
    });
    set.dedup();
    let i = match m.family_set_ids.get(&set) {
        Some(&i) => i,
        None => {
            let i = m.family_sets.len() as u32;
            for n in &set {
                if let Native::Member { identity, .. } = n {
                    m.family_by_member.entry(*identity).or_default().push(i);
                }
            }
            m.family_sets.push(set.clone());
            m.family_set_ids.insert(set, i);
            i
        }
    };
    m.tok(TokKind::BuiltinFn(Native::Family(i)))
}

/// The natives summary token `t` (`Native::Family`) denotes; empty for any
/// other token.
pub(crate) fn summary_natives(m: &Model, t: Tok) -> &[Native] {
    match m.toks[t as usize] {
        TokKind::BuiltinFn(Native::Family(i)) => &m.family_sets[i as usize],
        _ => &[],
    }
}

/// Is realm native `identity` one of those summary token `t` denotes?
pub(crate) fn summary_has(m: &Model, t: Tok, identity: &str) -> bool {
    summary_natives(m, t)
        .iter()
        .any(|n| matches!(n, Native::Member { identity: i, .. } if *i == identity))
}

/// The member values of summary token `t`, minted: only where a call, a
/// construct, an escape or a property read of the summary runs each
/// member's model. They join no value set.
pub(crate) fn family_member_toks(m: &mut Model, t: Tok) -> Vec<Tok> {
    // BOUND1 R-WORK: one unit per member the caller then runs a model for.
    let natives = summary_natives(m, t).to_vec();
    m.charge_step(natives.len() as u64);
    natives
        .into_iter()
        .map(|n| m.tok(TokKind::BuiltinFn(n)))
        .collect()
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
