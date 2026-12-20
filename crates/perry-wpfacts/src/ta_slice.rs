//! R-TA-SLICE-OWNER: the result of `%TypedArray%.prototype.slice` or `with`
//! is an OWNER of its receivers' element kind (`ta_elements`).
//!
//! `with` (23.2.3.36) makes its result with TypedArrayCreateSameType: a new
//! typed array of the receiver's own [[TypedArrayName]], no species.
//! `slice` (23.2.3.27 step 10) uses TypedArraySpeciesCreate; it qualifies
//! only when SpeciesConstructor(O, default) (7.3.22) gives the intrinsic of
//! O's own kind for every receiver:
//! - S1: no write (store, define, delete, accessor, unknown or computed
//!   key that may name it, unmodeled code, ⊤) of `constructor` reached a
//!   typed-array prototype (`native_written` over each kind's
//!   `native_chain`), and no receiver template has an own `constructor`
//!   (a named or computed-key store; a define or `setPrototypeOf` on a
//!   receiver escapes it, which refuses it too);
//! - S2: no such write of `@@species` reached a typed-array constructor or
//!   `%TypedArray%`, and none of them nor the prototypes carries a
//!   reflective mark (`setPrototypeOf`, `defineProperty`, `__proto__`);
//! - S3: the `constructor` and `@@species` loads `species()` builds hold
//!   only intrinsic typed-array constructors (no ⊤, marker, Proxy, program
//!   class or function: a subclass instance's constructor is its class).
//!
//! S1 and S2 are needed beside S3: the model's `constructor` read gives
//! every typed-array constructor, so the nodes alone cannot tell
//! `Uint8Array.prototype.constructor = Float64Array` from the intrinsic.
//! With S1-S3 TypedArrayCreateFromConstructor (23.2.4.2) runs
//! AllocateTypedArray(kind, count): a fresh, non-shared, fixed-length buffer
//! nothing else holds, also when the receiver is a length-tracking view of a
//! resizable buffer: the owner contract of `ta_elements`. A Buffer's
//! `slice` is Node's view (`Buffer.prototype.slice`), never modeled here.
//!
//! `PERRY_FACTS_TA_SLICE_OWNER=0` turns the rule off. The negative control
//! `PERRY_FACTS_SABOTAGE=sliceowner` skips S1-S3 and the receiver checks and
//! drops the species construct (its result tokens). The dump prints
//! `# ta_slice tm= kind=` or `refused=<why>`.
use crate::model::{Atom, BuiltinNs, Model, NodeId, TmplId, Tok, TokKind, TOP};
use std::collections::HashMap;

/// The typed-array kinds by constructor name.
const KINDS: &[&str] = &[
    "Int8Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "Int16Array",
    "Uint16Array",
    "Int32Array",
    "Uint32Array",
    "Float16Array",
    "Float32Array",
    "Float64Array",
    "BigInt64Array",
    "BigUint64Array",
];

/// One `slice` / `with` site's result template.
#[derive(Clone, Debug, Default)]
pub struct TaSlice {
    /// The receiver tokens.
    pub recvs: Vec<Tok>,
    /// The `constructor` and `@@species` load nodes of each `slice` call.
    pub species: Vec<NodeId>,
}

/// The intrinsics S1/S2 ask about, interned once per solve.
#[derive(Clone, Debug, Default)]
pub struct SliceGuards {
    /// (token, key): typed-array prototypes under `constructor`, the
    /// constructors and `%TypedArray%` under `@@species`.
    pub keys: Vec<(Tok, Atom)>,
}

pub fn enabled() -> bool {
    !matches!(
        std::env::var("PERRY_FACTS_TA_SLICE_OWNER").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

fn guards(m: &mut Model) {
    if !m.ta_slice_guards.keys.is_empty() {
        return;
    }
    let ca = m.atom("constructor");
    let sa = m.atom("@@__perry_wk_species");
    let mut keys = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for k in KINDS {
        for n in crate::builtins::native_chain(k) {
            if !names.contains(&n) {
                names.push(n);
            }
        }
        keys.push((m.tok(TokKind::Builtin(BuiltinNs::TypedArrayKind(k))), sa));
    }
    for n in crate::builtins::native_chain("TypedArray") {
        if !names.contains(&n) {
            names.push(n);
        }
    }
    for n in names {
        let np = m.tok(TokKind::native_proto(&n));
        keys.push((np, ca));
    }
    keys.push((m.tok(TokKind::Builtin(BuiltinNs::TypedArray)), sa));
    m.ta_slice_guards.keys = keys;
}

/// The intrinsic constructor `name` (`construct_named`, a typed-array kind)
/// was constructed onto site template `tm`: its element kind. Two kinds on
/// one template (a construct whose callee may be either) leave it without
/// one (`TA_SITE_KIND_MIXED`).
pub(crate) fn site_kind(m: &mut Model, tm: TmplId, name: &str) {
    let k = perry_hir::ir::typed_array_kind_for_name(name).unwrap_or(TA_SITE_KIND_MIXED);
    site_kind_of(m, tm, k);
}

/// [`site_kind`] by kind: the program's `new K(..)` / `Uint8Array.from`
/// birth template (`Gen::typed_array_new`), whatever its argument.
pub(crate) fn site_kind_of(m: &mut Model, tm: TmplId, k: u8) {
    let e = m.ta_site_kind.entry(tm).or_insert(k);
    if *e != k {
        *e = TA_SITE_KIND_MIXED;
    }
}

/// `Model::ta_site_kind` of a template constructed with two kinds.
pub(crate) const TA_SITE_KIND_MIXED: u8 = u8::MAX;

/// `slice` / `with` on receiver `t` at `call` made `out` (the site's
/// `fresh` result); `species`: the `constructor` / `@@species` nodes of a
/// `slice`.
pub(crate) fn record(m: &mut Model, out: Tok, t: Tok, species: Option<(NodeId, NodeId)>) {
    if m.ta_slice_off {
        return;
    }
    let TokKind::Obj(tm, _) = m.toks[out as usize] else {
        return;
    };
    guards(m);
    let e = m.ta_slices.entry(tm).or_default();
    if !e.recvs.contains(&t) {
        e.recvs.push(t);
    }
    if let Some((c, s)) = species {
        for n in [c, s] {
            if !e.species.contains(&n) {
                e.species.push(n);
            }
        }
    }
}

/// `subarray` made view `out` (23.2.3.30 step 19, TypedArraySpeciesCreate);
/// `sp`: the `constructor` / `@@species` nodes of the call.
pub(crate) fn note_view_species(m: &mut Model, out: Tok, sp: (NodeId, NodeId)) {
    let TokKind::Obj(tm, _) = m.toks[out as usize] else {
        return;
    };
    guards(m);
    let e = m.ta_view_species.entry(tm).or_default();
    for n in [sp.0, sp.1] {
        if !e.contains(&n) {
            e.push(n);
        }
    }
}

/// Post-solve: the `subarray` view templates that keep their receivers'
/// kind: SpeciesConstructor(O, default) (7.3.22) gives the intrinsic of O's
/// own kind for every receiver, by S1-S3 as for a `slice`.
pub(crate) fn kept_views(m: &Model) -> std::collections::HashSet<TmplId> {
    if m.ta_views.is_empty() {
        return Default::default();
    }
    let sabotage = m.ta_proto_sabotage;
    let global = sabotage || species_default(m).is_ok();
    m.ta_views
        .iter()
        .filter(|(tm, (keeps, srcs))| {
            *keeps
                && global
                && (sabotage
                    || m.ta_view_species
                        .get(tm)
                        .is_some_and(|ns| ns.iter().all(|&n| intrinsic_ctors(m, n)))
                        && srcs.iter().all(|&t| {
                            matches!(m.toks[t as usize], TokKind::Obj(rtm, _)
                                if !m.is_escaped(t) && !own_constructor(m, rtm))
                        }))
        })
        .map(|(&tm, _)| tm)
        .collect()
}

/// Post-solve: S1/S2 over the intrinsics (one answer for the program).
fn species_default(m: &Model) -> Result<(), &'static str> {
    for &(t, a) in &m.ta_slice_guards.keys {
        if crate::builtins::native_written(m, t, a) {
            return Err(if m.atoms[a as usize] == "constructor" {
                "species:S1"
            } else {
                "species:S2"
            });
        }
        if m.hard.contains_key(&t) {
            return Err("species:S2-reflective");
        }
    }
    Ok(())
}

/// S3 on one load node: intrinsic typed-array constructors only.
fn intrinsic_ctors(m: &Model, n: NodeId) -> bool {
    let node = &m.nodes[n as usize];
    !node.pts.contains_tok(TOP)
        && node.pts.to_sorted().into_iter().all(|t| {
            !m.is_marker(t)
                && matches!(
                    m.toks[t as usize],
                    TokKind::Builtin(BuiltinNs::TypedArrayKind(_))
                )
        })
}

/// A receiver template's own `constructor`: a named store or a
/// computed-key store that may name it.
fn own_constructor(m: &Model, rtm: TmplId) -> bool {
    let Some(&ca) = m.atom_index.get("constructor") else {
        return false;
    };
    m.writers.contains_key(&(rtm, ca))
        || m.any_writers.get(&rtm).is_some_and(|w| {
            !w.ctor.is_empty() || w.post.iter().any(|&(_, k)| m.key_may_name(k, ca))
        })
}

/// The kinds of the slice templates whose result is an owner, and one dump
/// line per slice template. `kind_of(tm)`: the element kind of a receiver
/// template (a typed-array birth of a known kind, `Model::ta_elem` or
/// `Model::ta_site_kind`, a slice
/// owner known so far, or a view). The receiver need not be an owner: the
/// result is a fresh copy, only its kind comes from the receiver.
pub(crate) fn kinds(
    m: &Model,
    kind_of: &dyn Fn(&HashMap<TmplId, u8>, TmplId) -> Option<u8>,
    mut probe: Option<&mut Vec<String>>,
) -> HashMap<TmplId, u8> {
    let mut out: HashMap<TmplId, u8> = HashMap::new();
    if m.ta_slices.is_empty() {
        return out;
    }
    let sabotage = m.ta_slice_sabotage;
    let global = if sabotage { Ok(()) } else { species_default(m) };
    let mut why: HashMap<TmplId, &'static str> = HashMap::new();
    let mut order: Vec<TmplId> = m.ta_slices.keys().copied().collect();
    order.sort_unstable();
    let diag = std::env::var("PERRY_TA_SLICE_DIAG").as_deref() == Ok("1");
    // What a site's own receivers decide: S3, and each receiver token
    // (not ⊤, a marker, escaped, or with an own `constructor`).
    for &tm in &order {
        let s = &m.ta_slices[&tm];
        let local = (|| -> Result<(), &'static str> {
            if !sabotage {
                global?;
                if !s.species.iter().all(|&n| intrinsic_ctors(m, n)) {
                    return Err("species:S3");
                }
            }
            for &t in &s.recvs {
                if t == TOP || m.is_marker(t) {
                    return Err("recv:top");
                }
                let TokKind::Obj(rtm, _) = m.toks[t as usize] else {
                    return Err("recv:not-object");
                };
                if !sabotage && m.is_escaped(t) {
                    return Err("recv:escaped");
                }
                if !sabotage && own_constructor(m, rtm) {
                    return Err("recv:own-constructor");
                }
            }
            Ok(())
        })();
        if let Err(w) = local {
            why.insert(tm, w);
        }
    }
    // The kinds: the greatest fixpoint over slices of slices (a result
    // fed back as a receiver of the same or another slice site, as
    // `d = d.slice()` in a loop): a receiver that is a slice result counts
    // with the kind its own receivers give. Every run's first such value
    // came from a receiver that is no slice result, so a cycle's kind is
    // what its other receivers give; a cycle with no other receiver has
    // none. Each round refuses more or settles; candidates never change
    // except into a refusal.
    let rounds = 2 * order.len() + 2;
    for _ in 0..rounds {
        let mut changed = false;
        for &tm in &order {
            if why.contains_key(&tm) {
                continue;
            }
            let s = &m.ta_slices[&tm];
            let mut kind: Option<u8> = None;
            let mut verdict: Result<(), &'static str> = Ok(());
            for &t in &s.recvs {
                let TokKind::Obj(rtm, _) = m.toks[t as usize] else {
                    continue;
                };
                if rtm == tm {
                    continue;
                }
                let k = if m.ta_slices.contains_key(&rtm) {
                    if why.contains_key(&rtm) {
                        verdict = Err("recv:slice-refused");
                        break;
                    }
                    match out.get(&rtm) {
                        Some(&k) => k,
                        None => continue,
                    }
                } else {
                    match kind_of(&out, rtm) {
                        Some(k) => k,
                        None => {
                            if diag {
                                eprintln!(
                                    "[ta_slice] tm={tm} recv tm={rtm} ({}) kind={:?}",
                                    m.tmpls[rtm as usize].display, m.tmpls[rtm as usize].kind
                                );
                            }
                            verdict = Err("recv:kind");
                            break;
                        }
                    }
                };
                if matches!(k, 9 | 10) {
                    verdict = Err("recv:bigint");
                    break;
                }
                match kind {
                    None => kind = Some(k),
                    Some(j) if j == k => {}
                    Some(_) => {
                        verdict = Err("recv:mixed-kinds");
                        break;
                    }
                }
            }
            match (verdict, kind, out.get(&tm).copied()) {
                (Err(w), _, _) => {
                    why.insert(tm, w);
                    out.remove(&tm);
                    changed = true;
                }
                (Ok(()), Some(k), Some(j)) if k != j => {
                    why.insert(tm, "recv:mixed-kinds");
                    out.remove(&tm);
                    changed = true;
                }
                (Ok(()), Some(k), None) => {
                    out.insert(tm, k);
                    changed = true;
                }
                _ => {}
            }
        }
        if !changed {
            break;
        }
    }
    // A slice whose receivers are only slice results that never settled.
    for &tm in &order {
        if !out.contains_key(&tm) && !why.contains_key(&tm) {
            why.insert(tm, "recv:cycle");
        }
    }
    // A candidate a receiver view's kind read before a refusal: re-check
    // every settled site against the final kinds until none drops.
    loop {
        let mut dropped = false;
        let fin = out.clone();
        for &tm in &order {
            let Some(&k) = fin.get(&tm) else {
                continue;
            };
            let s = &m.ta_slices[&tm];
            let ok = s.recvs.iter().all(|&t| match m.toks[t as usize] {
                TokKind::Obj(rtm, _) if rtm == tm => true,
                TokKind::Obj(rtm, _) if m.ta_slices.contains_key(&rtm) => fin.get(&rtm) == Some(&k),
                TokKind::Obj(rtm, _) => kind_of(&fin, rtm) == Some(k),
                _ => false,
            });
            if !ok {
                out.remove(&tm);
                why.insert(tm, "recv:mixed-kinds");
                dropped = true;
            }
        }
        if !dropped {
            break;
        }
    }
    if let Some(p) = probe.as_deref_mut() {
        for &tm in &order {
            let at = &m.tmpls[tm as usize].display;
            p.push(match out.get(&tm) {
                Some(k) => format!("# ta_slice tm={tm} ({at}) kind={k}"),
                None => format!(
                    "# ta_slice tm={tm} ({at}) refused={}",
                    why.get(&tm).copied().unwrap_or("?")
                ),
            });
        }
    }
    out
}
