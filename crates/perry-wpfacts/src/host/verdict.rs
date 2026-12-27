//! Host verdicts (HOSTSURF §2.3): a read, call or store whose receivers are
//! all host objects (plus `null`/`undefined`: the operation's own
//! TypeError, `nullable`), each resolving the key over its chain to the
//! same holder and member, no chain node written under the key by the
//! program (no own store, no any-key store, no accessor, relink, escape or
//! hard operation on it) and nothing stored into ⊤.
use crate::derive::Verdict;
use crate::model::{Atom, BuiltinNs, Key, Model, NodeId, TmplKind, Tok, TokKind, prim};
use perry_hir::realm_manifest::{RealmEntry, RealmKind, RealmOwnValue};

/// What a host site does with the member it resolves.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    Read,
    Call,
    Store,
}

/// The chain start of host token `t` under key `name`: a host instance or
/// singleton (`BObj` of a host declaration), a host prototype
/// (`NativeProto`), or the global object for a provider's global key.
fn start(
    m: &Model,
    h: &'static super::HostTable,
    t: Tok,
    name: &str,
) -> Option<&'static RealmEntry> {
    match &m.toks[t as usize] {
        TokKind::Obj(tm, _) if !m.is_marker(t) => match m.tmpls[*tm as usize].kind {
            TmplKind::BObj { what, .. } => h.entry(what),
            _ => None,
        },
        TokKind::NativeProto(base, None) => h.entry(&format!("{base}.prototype")),
        TokKind::Builtin(BuiltinNs::GlobalThis | BuiltinNs::Other) if h.global_key(name) => {
            h.entry("%Global%")
        }
        _ => None,
    }
}

/// `t` is a host instance: an object a birth or a declaration's result
/// made, whose `BObj` kind is its prototype's declaration (not a host
/// singleton, `host::effects::singleton_parent`).
fn instance(m: &Model, t: Tok) -> bool {
    match &m.toks[t as usize] {
        TokKind::Obj(tm, _) => match m.tmpls[*tm as usize].kind {
            TmplKind::BObj { what, .. } => super::effects::singleton_parent(m, what).is_none(),
            _ => false,
        },
        _ => false,
    }
}

/// Program stores reach nothing of `t` under `a`.
fn own_free(m: &Model, t: Tok, a: Atom) -> bool {
    let empty = |n: Option<&NodeId>| {
        n.is_none_or(|&n| {
            let nd = &m.nodes[n as usize];
            !nd.dropped() && nd.pts.is_empty() && nd.prim == 0
        })
    };
    empty(m.fields.get(&(t, a)))
        && empty(m.field_any.get(&t))
        && empty(m.named_any.get(&t))
        && m.shaped_of.get(&t).is_none_or(|v| {
            v.iter().all(|&(sh, n, store)| {
                !store || !m.key_may_name(Key::Any(sh), a) || empty(Some(&n))
            })
        })
        && !m.super_relink.contains(&t)
        && !m.is_escaped(t)
        && !m.hard.contains_key(&t)
        && m.accessor_keys.get(&t).is_none_or(|k| !k.contains(&a))
}

/// The host verdict of a site with key `a`, receivers `toks` and
/// primitives `prims`, and the receivers' display names. `None`: not a host
/// site (another receiver kind, or the holders differ, or a write reached).
pub(crate) fn site(
    m: &Model,
    a: Atom,
    op: Op,
    toks: &[Tok],
    prims: u16,
) -> Option<(Verdict, Vec<String>)> {
    let h = super::current()?;
    let nullable = prims & (prim::NULL | prim::UNDEF);
    if toks.is_empty() || prims & !nullable != 0 {
        return None;
    }
    let name = m.atoms[a as usize].as_str();
    let mut member: Option<(&'static str, &'static str)> = None;
    let mut value = None;
    let mut receivers = Vec::new();
    for &t in toks {
        let Some(s) = start(m, h, t, name) else {
            return None;
        };
        // The chain from the receiver to the holder: each node unwritten.
        // A host instance (a birth's object) is no declaration of its own:
        // its own fields are `t`'s and its declaration `s` is its
        // prototype's, whose node is that prototype's token, while it keeps
        // the prototype it was born with. A singleton,
        // a host prototype and the global object are their declaration.
        let instance = instance(m, t);
        if instance && !(own_free(m, t, a) && m.birth_proto_kept(t)) {
            return None;
        }
        // HOSTINDEX: an indexed or named property may answer instead.
        if instance && super::legacy::verdict_blocked(m, t, a, op == Op::Store) {
            return None;
        }
        let mut at = s;
        let (own, holder) = loop {
            let node = if std::ptr::eq(at, s) && !instance {
                Some(t)
            } else {
                at.name
                    .strip_suffix(".prototype")
                    .and_then(|b| m.tok_index.get(&TokKind::native_proto(b)).copied())
            };
            if node.is_some_and(|n| !own_free(m, n, a)) {
                return None;
            }
            if let Some(o) = at.own.iter().find(|o| o.key == name) {
                break (o, at);
            }
            at = crate::builtins::members::realm_entry(at.proto?)?;
        };
        match member {
            None => member = Some((holder.name, own.key)),
            Some(mh) if mh == (holder.name, own.key) => {}
            Some(_) => return None,
        }
        value = Some(own.value);
        receivers.push(m.tok_name(t));
    }
    if !crate::derive::protos_unwritten(m, a) {
        return None;
    }
    let reference_kind = |r: &str| crate::builtins::members::realm_entry(r).map(|e| e.kind);
    let v = match (op, value?) {
        (Op::Call, RealmOwnValue::Reference(r)) if reference_kind(r) == Some(RealmKind::Method) => {
            Verdict::HostMember {
                nullable: nullable != 0,
            }
        }
        (Op::Read, RealmOwnValue::Accessor { get: Some(_), .. }) => Verdict::HostGet {
            nullable: nullable != 0,
        },
        (Op::Store, RealmOwnValue::Accessor { set: Some(_), .. }) => Verdict::HostSet {
            nullable: nullable != 0,
        },
        (Op::Read, RealmOwnValue::Accessor { get: None, .. }) | (Op::Store, _) | (Op::Call, _) => {
            return None;
        }
        (Op::Read, _) => Verdict::HostMember {
            nullable: nullable != 0,
        },
    };
    if nullable & prim::UNDEF != 0 {
        receivers.push("primitive:undefined (TypeError)".into());
    }
    if nullable & prim::NULL != 0 {
        receivers.push("primitive:null (TypeError)".into());
    }
    receivers.sort();
    receivers.dedup();
    Some((v, receivers))
}
