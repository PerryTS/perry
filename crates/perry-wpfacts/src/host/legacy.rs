//! HOSTINDEX: legacy platform objects (WebIDL §3.9) in the solve. A host
//! instance whose interface (or an inherited one) declares indexed or
//! named properties on its `I.instance` (`host_surface::HostIndexed`,
//! `HostNamed`) is an exotic object:
//!
//! - [[Get]] (OrdinaryGet over §3.9.1 LegacyPlatformObjectGetOwnProperty):
//!   an array index reads the indexed getter's value when the index is
//!   supported, else (out of range) it is absent and the lookup goes on to
//!   the prototype chain: the read is the union of the getter's value and
//!   the ordinary chain read `load_from` makes beside it. Where the
//!   interface supports no indexed properties an array index is a name. A
//!   name reads the named getter's value when it is a supported name that
//!   the named property visibility algorithm (§3.9.1) shows: always under
//!   [LegacyOverrideBuiltIns], else only when no object of the prototype
//!   chain has the key. A name the declared chain defines is filed
//!   (`Model::host_named_hidden`) and read once a delete or redefinition
//!   may have taken it off the chain (`replay_hidden`). An unknown key may
//!   be either.
//! - [[Set]] (§3.9.3) on the instance itself: an array index runs the
//!   indexed setter, a String key the named setter; without one an index
//!   writes nothing (§3.9.2 [[DefineOwnProperty]] refuses it). Neither
//!   makes an own property.
//! - [[Delete]] (§3.9.5): a supported name runs the named deleter.
//! - [[OwnPropertyKeys]] (§3.9.6): the supported indices, then the
//!   supported names; EnumerableOwnProperties (`instance_own::own_values`)
//!   reads the indexed values and, unless
//!   [LegacyUnenumerableNamedProperties], the named values.
//!
//! The getters, setters and deleter are host declarations of the host
//! table (`I.instance.<indexed>.<get>`, ...) run by the realm interpreter
//! with the instance as `this`, as an accessor's are. Which indices and
//! names are supported is the provider's run-time state: the model is the
//! union over both answers.
use crate::model::{Atom, Key, Model, NodeId, Tok, TokKind};
use perry_hir::realm_manifest::host_surface::{HostExoticOp, HostObject};
use perry_hir::realm_manifest::{RealmEffect, RealmEntry, RealmKind};

/// The indexed and named properties one `I.instance` declares, by its
/// entries' names.
pub(crate) struct Legacy {
    /// `I.prototype`: the host table's key (`HostTable::legacy`).
    pub proto: &'static str,
    pub indexed: Option<Exotic>,
    pub named: Option<Named>,
}

pub(crate) struct Exotic {
    pub get: &'static str,
    pub set: Option<&'static str>,
}

pub(crate) struct Named {
    pub props: Exotic,
    pub delete: Option<&'static str>,
    pub unenumerable: bool,
    pub override_builtins: bool,
}

impl Legacy {
    /// The declarations of `o` (validated: an `I.instance` whose parent is
    /// `I.prototype`), adding the entries their functions are.
    pub(super) fn build(o: &HostObject, out: &mut Vec<RealmEntry>) -> Option<Legacy> {
        if o.indexed.is_none() && o.named.is_none() {
            return None;
        }
        let entry =
            |what: &str, kind: RealmKind, effects: Vec<RealmEffect>, out: &mut Vec<RealmEntry>| {
                let name = super::table::leak(format!("{}.{what}", o.name));
                out.push(RealmEntry {
                    name,
                    kind,
                    births: &[],
                    module: None,
                    facts: "",
                    effects: Box::leak(effects.into_boxed_slice()),
                    own: &[],
                    proto: Some("Function.prototype"),
                    value: None,
                });
                name
            };
        let op =
            |what: &str, f: &Option<HostExoticOp>, kind: RealmKind, out: &mut Vec<RealmEntry>| {
                f.as_ref()
                    .map(|f| entry(what, kind, f.effects.clone(), out))
            };
        let indexed = o.indexed.as_ref().map(|ix| Exotic {
            get: entry(
                "<indexed>.<get>",
                RealmKind::Getter,
                vec![RealmEffect::Returns(ix.get.clone())],
                out,
            ),
            set: op("<indexed>.<set>", &ix.set, RealmKind::Setter, out),
        });
        let named = o.named.as_ref().map(|n| Named {
            props: Exotic {
                get: entry(
                    "<named>.<get>",
                    RealmKind::Getter,
                    vec![RealmEffect::Returns(n.get.clone())],
                    out,
                ),
                set: op("<named>.<set>", &n.set, RealmKind::Setter, out),
            },
            delete: op("<named>.<delete>", &n.delete, RealmKind::Method, out),
            unenumerable: n.legacy_unenumerable_named_properties,
            override_builtins: n.legacy_override_builtins,
        });
        Some(Legacy {
            proto: super::table::leak(o.parent.clone().expect("validated: I.prototype")),
            indexed,
            named,
        })
    }
}

/// What host instance `t` declares: its nearest interface's indexed and
/// named properties along its declared chain, and its prototype's entry.
struct Props {
    proto: &'static RealmEntry,
    indexed: Option<&'static Exotic>,
    named: Option<&'static Named>,
}

fn props(m: &Model, t: Tok) -> Option<Props> {
    let h = super::current()?;
    if h.legacy.is_empty() {
        return None;
    }
    let proto = super::instance_own::instance_proto(m, t)?;
    let (mut indexed, mut named) = (None, None);
    let mut at = Some(proto);
    // A declared chain is short; a cycle is no chain (validated).
    for _ in 0..64 {
        let Some(p) = at else { break };
        if let Some(l) = h.legacy(p.name) {
            indexed = indexed.or(l.indexed.as_ref());
            named = named.or(l.named.as_ref());
        }
        at = p.proto.and_then(|q| h.entry(q));
    }
    (indexed.is_some() || named.is_some()).then_some(Props {
        proto,
        indexed,
        named,
    })
}

/// A property key as §3.9 sorts it.
#[derive(Clone, Copy)]
enum K {
    /// An array index (a canonical numeric String below 2^32 - 1).
    Index,
    /// A String that is no array index.
    Name(Atom),
    /// Unknown: an index or any String (a computed key, the element key, a
    /// Number's digits, which may spell `1.5`).
    Unknown,
}

fn kind(m: &Model, key: Key) -> Option<K> {
    match key {
        Key::Any(_) => Some(K::Unknown),
        Key::Named(_) if m.is_elem_key(key) || m.is_digits_key(key) => Some(K::Unknown),
        Key::Named(a) => {
            // A constant index store names its index slot (`Cons::StoreIndexed`).
            if m.is_internal_atom(a) {
                return m
                    .index_slot_atom(a)
                    .filter(|&i| i < u32::MAX)
                    .map(|_| K::Index);
            }
            let s = m.atoms[a as usize].as_str();
            // A Symbol is neither (§3.9.1 step 1 and 2 take Strings only).
            if s.starts_with("@@") {
                return None;
            }
            Some(if array_index(s) { K::Index } else { K::Name(a) })
        }
    }
}

/// ECMA-262 6.1.7: an array index is a canonical numeric String of an
/// integer in [0, 2^32 - 2].
fn array_index(s: &str) -> bool {
    let canonical =
        s == "0" || (!s.starts_with('0') && !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()));
    canonical && s.len() <= 10 && s.parse::<u64>().is_ok_and(|n| n < u32::MAX as u64)
}

fn getter(m: &mut Model, name: &'static str, which: &str, t: Tok, dst: NodeId) {
    let Some(e) = super::current().and_then(|h| h.entry(name)) else {
        return;
    };
    let a = m.atom(which);
    crate::builtins::getter_load(m, e, t, a, dst);
}

/// dst ⊇ what [[GetOwnProperty]] of `key` on host instance `t` finds among
/// its indexed and named properties (`load_from`, beside the ordinary
/// lookup).
pub(crate) fn load(m: &mut Model, t: Tok, key: Key, dst: NodeId) {
    let Some(k) = kind(m, key) else { return };
    load_kind(m, t, k, key, dst);
}

/// dst ⊇ what a read of host instance `t` under a Number key finds among
/// its indexed and named properties (`Cons::IdxKey`'s element read): the
/// literal `index`, an array index, or any Number (whose ToString may be
/// a name, such as `1.5`).
pub(crate) fn load_number(m: &mut Model, t: Tok, index: Option<u32>, dst: NodeId) {
    match index.filter(|&i| i < u32::MAX) {
        Some(i) => {
            let a = m.atom(&i.to_string());
            load_kind(m, t, K::Index, Key::Named(a), dst);
        }
        None => {
            let key = m.elem_key();
            load_kind(m, t, K::Unknown, key, dst);
        }
    }
}

fn load_kind(m: &mut Model, t: Tok, k: K, key: Key, dst: NodeId) {
    let Some(p) = props(m, t) else { return };
    match k {
        K::Index => match (p.indexed, p.named) {
            (Some(ix), _) => getter(m, ix.get, "<indexed>", t, dst),
            (None, Some(n)) => named_load(m, &p, n, t, key, dst),
            (None, None) => {}
        },
        K::Name(_) => {
            if let Some(n) = p.named {
                named_load(m, &p, n, t, key, dst);
            }
        }
        K::Unknown => {
            if let Some(ix) = p.indexed {
                getter(m, ix.get, "<indexed>", t, dst);
            }
            if let Some(n) = p.named {
                getter(m, n.props.get, "<named>", t, dst);
            }
        }
    }
}

/// The named property visibility algorithm (§3.9.1): a name the declared
/// prototype chain defines is hidden unless [LegacyOverrideBuiltIns]; it is
/// filed until the chain may have lost it.
fn named_load(m: &mut Model, p: &Props, n: &'static Named, t: Tok, key: Key, dst: NodeId) {
    if let Key::Named(a) = key {
        if !n.override_builtins && chain_defines(m, p.proto, a) {
            if !m.host_named_hidden.contains(&(t, a, dst)) {
                m.host_named_hidden.push((t, a, dst));
            }
            return;
        }
    }
    getter(m, n.props.get, "<named>", t, dst);
}

/// The declared chain from `proto` has own key `a`, and no delete or
/// redefinition may have reached it: no host prototype of it nor
/// `Object.prototype` is HARD, and no delete through ⊤ names `a`.
fn chain_defines(m: &Model, proto: &'static RealmEntry, a: Atom) -> bool {
    if m.top_reshaped_any || m.top_reshaped_keys.contains(&a) {
        return false;
    }
    let name = m.atoms[a as usize].as_str();
    let mut at = Some(proto);
    for _ in 0..64 {
        let Some(e) = at else { return false };
        let tok = match e.name {
            "Object.prototype" => m.tok_index.get(&TokKind::ObjectProto).copied(),
            n => n
                .strip_suffix(".prototype")
                .and_then(|b| m.tok_index.get(&TokKind::native_proto(b)).copied()),
        };
        if tok.is_some_and(|t| m.hard.contains_key(&t)) {
            return false;
        }
        if e.own.iter().any(|o| !o.symbol && o.key == name) {
            return true;
        }
        at = e.proto.and_then(crate::builtins::members::realm_entry);
    }
    false
}

/// The named reads `named_load` filed whose name the chain may have lost
/// since (a delete or definition on one of its prototypes, a delete through
/// ⊤): each reads the named getter now.
pub(crate) fn replay_hidden(m: &mut Model) {
    if m.host_named_hidden.is_empty() {
        return;
    }
    let filed = std::mem::take(&mut m.host_named_hidden);
    let mut keep = Vec::with_capacity(filed.len());
    for (t, a, dst) in filed {
        let Some(p) = props(m, t) else { continue };
        let Some(n) = p.named else { continue };
        if chain_defines(m, p.proto, a) {
            keep.push((t, a, dst));
        } else {
            getter(m, n.props.get, "<named>", t, dst);
        }
    }
    // A getter run may have filed more meanwhile.
    keep.append(&mut m.host_named_hidden);
    m.host_named_hidden = keep;
}

/// A [[Set]] of `key` on host instance `t`, `t` the receiver (§3.9.3): runs
/// the indexed or named setter the key may reach with `src`. True when the
/// store is that alone (no own property, no chain setter: the key is
/// surely an index or a name the setters take, or an index without a
/// setter, which writes nothing); false when the ordinary [[Set]] runs
/// beside it.
pub(crate) fn store(m: &mut Model, t: Tok, key: Key, src: NodeId) -> bool {
    let Some(p) = props(m, t) else { return false };
    let Some(k) = kind(m, key) else { return false };
    let named_set = p.named.and_then(|n| n.props.set);
    let indexed_set = p.indexed.and_then(|ix| ix.set);
    match k {
        K::Index => match (p.indexed, indexed_set, named_set) {
            (Some(_), Some(s), _) => setter(m, s, "<indexed>", t, src),
            // §3.9.3 step 1.2: an index is a String too.
            (_, None, Some(s)) => setter(m, s, "<named>", t, src),
            // §3.9.2 step 1.1: an index of an object that supports indexed
            // properties is never defined.
            (Some(_), None, None) => {}
            (None, _, _) => return false,
        },
        K::Name(_) => match named_set {
            Some(s) => setter(m, s, "<named>", t, src),
            None => return false,
        },
        K::Unknown => {
            for (s, which) in [(indexed_set, "<indexed>"), (named_set, "<named>")] {
                if let Some(s) = s {
                    setter(m, s, which, t, src);
                }
            }
            return false;
        }
    }
    true
}

fn setter(m: &mut Model, name: &'static str, which: &str, t: Tok, src: NodeId) {
    let Some(e) = super::current().and_then(|h| h.entry(name)) else {
        return;
    };
    let a = m.atom(which);
    crate::builtins::setter_run(m, e, t, a, src);
}

/// A [[Delete]] of `key` (`None`: a computed key) on host instance `t`
/// (§3.9.5): a name that may be supported runs the named deleter.
pub(crate) fn delete(m: &mut Model, t: Tok, key: Option<Atom>) {
    let Some(p) = props(m, t) else { return };
    let Some(n) = p.named else { return };
    let Some(d) = n.delete else { return };
    let k = match key {
        Some(a) => kind(m, Key::Named(a)),
        None => Some(K::Unknown),
    };
    let name = match k {
        Some(K::Name(_) | K::Unknown) => true,
        // §3.9.5 step 1: an index of an object that supports indexed
        // properties is never a name.
        Some(K::Index) => p.indexed.is_none(),
        None => false,
    };
    if name {
        let sink = m.node_l("host-named-delete");
        getter(m, d, "<named-delete>", t, sink);
    }
}

/// dst ⊇ the values of host instance `t`'s enumerable indexed and named
/// properties (§3.9.6, EnumerableOwnProperties).
pub(crate) fn own_values(m: &mut Model, t: Tok, dst: NodeId) {
    let Some(p) = props(m, t) else { return };
    if let Some(ix) = p.indexed {
        getter(m, ix.get, "<indexed>", t, dst);
    }
    if let Some(n) = p.named.filter(|n| !n.unenumerable) {
        getter(m, n.props.get, "<named>", t, dst);
    }
}

/// A host verdict over receiver `t` under key `a` would be wrong: the read
/// may find an indexed or named property instead of the chain's member
/// ([LegacyOverrideBuiltIns], an index), or the store runs a setter.
pub(crate) fn verdict_blocked(m: &Model, t: Tok, a: Atom, store: bool) -> bool {
    let Some(p) = props(m, t) else { return false };
    match kind(m, Key::Named(a)) {
        Some(K::Index | K::Unknown) => true,
        Some(K::Name(_)) => p
            .named
            .is_some_and(|n| n.override_builtins || (store && n.props.set.is_some())),
        None => false,
    }
}
