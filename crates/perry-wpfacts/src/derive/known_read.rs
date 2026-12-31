//! R-KNOWN-READ: a named read that gives one known value at every receiver.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

/// What every evaluation of the read gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KnownRead {
    Undefined,
    /// An integer Number, never an observable `-0`: its interval has none,
    /// except a `-0` whose sign no use of the value sees (`zero_sign`), and
    /// there `0` gives the same.
    Number(i64),
}

/// The negative controls: `PERRY_FACTS_SABOTAGE=knownread-<x>` drops one
/// condition each.
pub(super) fn sabotage(x: &str) -> bool {
    crate::provenance::env("PERRY_FACTS_SABOTAGE")
        .is_some_and(|s| s.strip_prefix("knownread-") == Some(x))
}

/// The one value a read of `a` (`key`) gives on every receiver token of
/// `toks`, or `None`. `undefined` and `null` beside the objects throw before
/// the lookup (ECMA-262 7.1.18): codegen tests for them. No other primitive,
/// no unknown value and no left-out source (`dropped`) may flow.
///
/// Each receiver is an instance of a layout no unknown code holds
/// (`prefix_stable`) whose own keys never include `a`. OrdinaryGet (10.1.8.1)
/// then
/// - reaches the end of the chain without it (`instance_absent`): `undefined`.
///   The layout need not be fixed: keys the instance gains are other keys;
/// - or stops at a program prototype that has the key at every read that can
///   reach it (`lookup_holders`), as data. The node of the key there holds
///   every value the program ever stores: one integer Number is the value.
pub(in crate::derive) fn known_read(
    m: &Model,
    by_id: &FxHashMap<TmplId, &TemplateFacts>,
    key: &str,
    a: Atom,
    toks: &[Tok],
    prim: u16,
    dropped: bool,
) -> Option<KnownRead> {
    use crate::model::prim::{NULL, UNDEF};
    if m.unseen_module_runs || m.aborted || m.optimistic_json_key || m.is_private_atom(a) {
        return None;
    }
    if dropped || prim & !(NULL | UNDEF) != 0 && !sabotage("prims") {
        return None;
    }
    let mut one = None;
    for &t in toks {
        let TokKind::Obj(tm, _) = m.toks[t as usize] else {
            return None;
        };
        let tf = by_id.get(&tm).filter(|tf| tf.prefix_stable)?;
        let v = if instance_absent(m, tf, t, key, a) {
            KnownRead::Undefined
        } else {
            KnownRead::Number(inherited_number(m, tf, t, key, a)?)
        };
        if *one.get_or_insert(v) != v && !sabotage("agree") {
            return None;
        }
    }
    one
}

/// The one integer every holder of `a` on `t`'s chain keeps. The holders are
/// prototypes: `t` itself is one only when it owns the key.
fn inherited_number(m: &Model, tf: &TemplateFacts, t: Tok, key: &str, a: Atom) -> Option<i64> {
    let mut one = None;
    for (h, n) in lookup_holders(m, tf, t, key, a).ok()? {
        let accessor = m
            .accessor_keys
            .get(&h)
            .is_some_and(|ks| m.accessor_key_in(ks, a));
        if accessor || !matches!(m.toks[h as usize], TokKind::Proto(_)) {
            return None;
        }
        if m.nodes[n as usize].dropped() {
            return None;
        }
        let (lo, hi) = crate::bindings::number_range(m, n)?;
        // An integer past 2^53 is no exact constant.
        if lo != hi && !sabotage("point") || lo.unsigned_abs() > 1 << 53 {
            return None;
        }
        if *one.get_or_insert(lo) != lo {
            return None;
        }
    }
    one
}

/// The known reads of `module`, by (source offset, key): the value and
/// whether the receiver may be `undefined` or `null`. Every record at the
/// site must agree.
pub fn known_reads_of(
    pf: &crate::ProgramFacts,
    module: usize,
) -> BTreeMap<(u32, String), (KnownRead, bool)> {
    let mut out = BTreeMap::new();
    let mut refused = BTreeSet::new();
    let nullish = crate::model::prim::NULL | crate::model::prim::UNDEF;
    for s in pf.sites.iter().filter(|s| s.module as usize == module) {
        let site = (s.byte_offset, s.key.clone());
        let Some(v) = s.known_read.filter(|_| s.byte_offset != 0) else {
            refused.insert(site);
            continue;
        };
        let nullable = s.receiver_prims & nullish != 0;
        let e = out.entry(site.clone()).or_insert((v, nullable));
        if e.0 != v {
            refused.insert(site);
        }
        e.1 |= nullable;
    }
    out.retain(|site, _| !refused.contains(site));
    out
}
