use super::*;

/// Obligation 4 of [`native_member`]: no builtin prototype is written
/// under key `a` or under any key, so the intrinsics' descriptions
/// (`members`) decide what their chains read under `a`. `Err`: the write
/// that may change it.
pub(in crate::derive) fn builtin_protos_unwritten(
    m: &Model,
    fam: Option<crate::builtins::NativeFamily>,
    a: Atom,
) -> Result<(), String> {
    builtin_protos_unwritten_for(m, fam, &[], a)
}

/// [`builtin_protos_unwritten`] for receivers `toks`: typed arrays ask the
/// concrete prototypes of their own kinds (`builtins::typed_array_holders`;
/// every kind's when `toks` is empty).
pub(in crate::derive) fn builtin_protos_unwritten_for(
    m: &Model,
    fam: Option<crate::builtins::NativeFamily>,
    toks: &[Tok],
    a: Atom,
) -> Result<(), String> {
    let objproto = m.tok_index.get(&TokKind::ObjectProto).copied();
    // DEC 250: a final read (the runtime refuses every write that would
    // change it: `members::store_admitted` on each prototype the lookup
    // passes) is written by no store, the program's or one through ⊤.
    // `None`: a plain object's chain, which reaches `Object.prototype` only.
    let locked = match fam {
        Some(fam) => crate::builtins::native_locked(m, fam, a),
        None => crate::builtins::object_chain_locked(m, a),
    };
    // A redefinition is a store too: a defineProperty, an Annex B
    // `__defineGetter__`/`__defineSetter__` or an accessor on a builtin
    // prototype (`reshape`, `objproto_accessor`, a hard `Object.prototype`),
    // on it or through ⊤, of a key whose read is final throws (or returns
    // false) and installs nothing. Only an admitted one may change the read.
    if !locked
        && (m.objproto_accessor
            || m.reshaped_any
            || m.reshaped_keys.contains(&a)
            || objproto.is_some_and(|op| m.hard.contains_key(&op)))
    {
        return Err(
            "native member: a builtin prototype may be redefined (accessor, defineProperty)".into(),
        );
    }
    // INTERP PREMISE (owner 2026-11-29): interpreted code (DEC 150's summary
    // node: `new Function`, direct and indirect eval, any solved call that may
    // be the Function constructor) holds every global but writes no member of
    // a builtin prototype or namespace, ECMAScript intrinsic or host API alike
    // ("if an eval really did that it's a design flaw"). Program code stays
    // exact: its stores are the PSTORE / `native_written_by` checks below.
    // Unknown code that holds the realm writes none either under the closed
    // world (owner 2026-11-14: the runtime's natives); only a code the
    // analysis does not see at all may (per unit, an unseen module): there
    // a builtin prototype's member the runtime lets a store replace may be
    // replaced by a write the solve does not replay (`realm_hold_tok`). Only
    // a final read survives it, as for `Verdict::IntrinsicCall`.
    if fam.is_some() && !locked && m.unseen_builtin_writer() {
        return Err(
            "native member: unknown code holds the realm and may replace the member".into(),
        );
    }
    // PSTORE (owner 2026-11-24): a program store onto a prototype on the family's chain is a
    // member of THAT intrinsic, which every lookup on a value of the family passes
    // (`builtins::intrinsic_miss_on`). A realm prototype taken as a value
    // (`Storage.prototype`, `Response.prototype`: `builtins::realm_proto_of`)
    // is one object of its own, its writes are recorded under its identity
    // alone (`solve::native_proto_alias`), not under `ObjectProto`: ask
    // each prototype of the realm's declared chain (`native_chain`) here.
    if let Some(fam) = fam.filter(|_| !locked) {
        let holders = match fam {
            crate::builtins::NativeFamily::TypedArray => {
                crate::builtins::typed_array_holders(m, toks)
            }
            _ => crate::builtins::native_chain(fam.chain_holder()),
        };
        for name in holders {
            let Some(&np) = m.tok_index.get(&TokKind::native_proto(&name)) else {
                continue;
            };
            let (top, own) = crate::builtins::native_written_by(m, np, a);
            if own {
                return Err(format!(
                    "native member: the program writes the key onto {name}.prototype"
                ));
            }
            if top {
                return Err(format!(
                    "native member: a store into ⊤ may write the key onto {name}.prototype"
                ));
            }
        }
    }
    let (through_top, own) = match objproto {
        _ if locked => (false, false),
        Some(op) => crate::builtins::native_written_by(m, op, a),
        None => (crate::builtins::native_written(m, TOP, a), false),
    };
    if own {
        return Err("native member: the program writes the key onto a builtin prototype".into());
    }
    if through_top {
        return Err(
            "native member: a store into ⊤ may write the key onto a builtin prototype".into(),
        );
    }
    Ok(())
}

/// No store of the program names key `a` on instances of `tf`: its row
/// is one only a read made, or there is none. Never true of an escaped
/// layout: unknown code may store any key, and it does not list every key
/// the program may store through ⊤.
pub(in crate::derive) fn key_unwritten(m: &Model, tf: &TemplateFacts, key: &str, a: Atom) -> bool {
    tf.escape.is_none()
        && tf
            .fields
            .iter()
            .find(|f| f.is(key, m.is_private_atom(a)))
            .is_none_or(|f| f.writers_ctor + f.writers_post == 0 && !tf.birth_keys.contains(&f.key))
}

/// Key `a` is absent on class instance `t` (template `tf`) and its whole
/// chain for the instance's life: no store names it (`key_unwritten`) and
/// the `absent_key` walk holds. [[Get]] gives `undefined` (10.1.8.1); the
/// one proof of a read's absent arm and of a call's TypeError arm (7.3.14).
pub(in crate::derive) fn instance_absent(
    m: &Model,
    tf: &TemplateFacts,
    t: Tok,
    key: &str,
    a: Atom,
) -> bool {
    key_unwritten(m, tf, key, a) && absent_key(m, t, key, a)
}

/// Key `a` (`key`) is absent on receiver `t`, a closed fixed layout without
/// the key as a field, and on its whole prototype chain: nothing is stored
/// on `t` or on a program prototype of the chain under the key (no named
/// value, no computed store, no accessor, no `__proto__` relink, no hard
/// operation, no escape of the prototype), the chain ends in
/// `Object.prototype`, whose intrinsic description lacks the key, and no
/// builtin prototype is written under it ([`builtin_protos_unwritten`]).
/// [[Get]] then walks to the end of the chain: the read gives `undefined`.
/// A private name is never absent (its read throws without the brand).
/// `h` holds nothing under `a` (no field value, no `any`-key value), has no
/// `[[Prototype]]` write and no accessor under `a`.
fn tok_unwritten(m: &Model, h: Tok, a: Atom) -> bool {
    let holds_nothing = |n: Option<&NodeId>| {
        n.is_none_or(|&n| {
            let nd = &m.nodes[n as usize];
            !nd.dropped() && nd.pts.is_empty() && nd.prim == 0
        })
    };
    holds_nothing(m.fields.get(&(h, a)))
        && holds_nothing(m.field_any.get(&h))
        && !m.super_relink.contains(&h)
        && m.accessor_keys
            .get(&h)
            .is_none_or(|k| !m.accessor_key_in(k, a))
}

/// RAYBOX15 (`FieldFacts::absent`): every token of a class template lacks
/// `a` as its own and along its whole chain. A token the solve never asked
/// for its `[[Prototype]]` (no `proto_node`) still has the chain the class
/// seeds at birth (`Model::proto_node`: `Proto(constructor_origin)`, the same
/// for every token of the template; a `[[Prototype]]` write goes through
/// that node), so it is judged on its own keys plus a walked token's chain,
/// which holds the seed and more.
pub(in crate::derive) fn class_absent(m: &Model, kind: &TmplKind, ts: &[Tok], a: Atom) -> bool {
    if !matches!(kind, TmplKind::Class { .. }) {
        return false;
    }
    let key = &m.atoms[a as usize];
    let (walked, seeded): (Vec<Tok>, Vec<Tok>) =
        ts.iter().partition(|t| m.proto_node.contains_key(*t));
    !walked.is_empty()
        && walked.iter().all(|&t| absent_key(m, t, key, a))
        && seeded.iter().all(|&t| tok_unwritten(m, t, a))
}

/// A plain object literal's token whose prototype node the solve never made
/// (`Model::proto_node`): the node would hold only its seed,
/// %Object.prototype% (OrdinaryObjectCreate, ECMA-262 13.2.5.2 / 10.1.12),
/// as edges go only into a node that exists. The shared body's token of a
/// literal whose stores all pass a `live` gate (rule R-DEAD-REGION, DEADARM)
/// is one: no lookup of the solve took it as a receiver.
pub(crate) fn unmade_literal_proto(m: &Model, t: Tok) -> bool {
    !m.proto_node.contains_key(&t)
        && matches!(m.toks[t as usize], TokKind::Obj(tm, _)
            if matches!(m.tmpls[tm as usize].kind, TmplKind::Lit { enum_image: false, .. }))
}

pub(in crate::derive) fn absent_key(m: &Model, t: Tok, key: &str, a: Atom) -> bool {
    chain_absent(m, t, key, a, true)
}

/// The `absent_key` walk: `t`'s prototype chain holds no `a` and ends at
/// `%Object.prototype%`, which lacks it. `own`: `t` itself holds nothing
/// under `a` either.
pub(crate) fn chain_absent(m: &Model, t: Tok, key: &str, a: Atom, own: bool) -> bool {
    chain_to_object_proto(m, t, a, own)
        && crate::builtins::object_proto_lacks(key)
        && builtin_protos_unwritten(m, None, a).is_ok()
}

/// OHOP: a call on program object `t` (template `tf`) under key `a` reads
/// `%Object.prototype%`'s intrinsic method. No store of the program names
/// `a` on `tf`'s instances (`key_unwritten`); `t` and every program
/// prototype on its chain hold nothing under `a` and the chain ends at
/// `%Object.prototype%` (the `absent_key` walk); its intrinsic description
/// holds `a` as a method; nothing is stored under `a` on it
/// (`object_proto_unwritten`) and no builtin prototype is written under it
/// (`builtin_protos_unwritten`); an unseen module that holds the realm may
/// replace it unless the read is final (DEC 250, `object_chain_locked`).
/// OrdinaryGet (10.1.8.1) then climbs to `%Object.prototype%` and reads the
/// realm's method: the call runs that method with `this = t`.
pub(in crate::derive) fn object_proto_member(
    m: &Model,
    tf: &TemplateFacts,
    t: Tok,
    key: &str,
    a: Atom,
) -> bool {
    key_unwritten(m, tf, key, a)
        && chain_to_object_proto(m, t, a, true)
        && crate::builtins::object_proto_method(key)
        && object_proto_unwritten(m, a)
        && builtin_protos_unwritten(m, None, a).is_ok()
        && (crate::builtins::object_chain_locked(m, a) || !m.unseen_builtin_writer())
}

/// The chain walk of [`chain_absent`] and [`object_proto_member`]: every
/// `[[Prototype]]` of `t` and of the program prototypes past it is a
/// program prototype holding nothing under `a` (no field value, no any-key
/// value, no relink, no accessor, no hard operation, no escape) or
/// `%Object.prototype%`, which ends it; no `null` and no ⊤ in any set.
/// `own`: `t` itself holds nothing under `a` either.
fn chain_to_object_proto(m: &Model, t: Tok, a: Atom, own: bool) -> bool {
    let unwritten = |h: Tok| tok_unwritten(m, h, a);
    let Some(&op) = m.tok_index.get(&TokKind::ObjectProto) else {
        return false;
    };
    if m.is_private_atom(a) || (own && !unwritten(t)) {
        return false;
    }
    let mut seen: FxHashSet<Tok> = FxHashSet::default();
    let mut todo = vec![t];
    let mut ends = false;
    while let Some(h) = todo.pop() {
        if unmade_literal_proto(m, h) {
            ends = true;
            continue;
        }
        // A known prototype set: no primitive (`null`) and no ⊤ in it.
        let Some(protos) = m.proto_node.get(&h).map(|&pn| &m.nodes[pn as usize]) else {
            return false;
        };
        if protos.prim != 0 || protos.pts.is_empty() {
            return false;
        }
        for p in protos.pts.to_sorted() {
            if !seen.insert(p) {
                continue;
            }
            if p == op || m.collapsed_end(h, p) {
                ends = true;
                continue;
            }
            let program_proto = matches!(m.toks[p as usize], TokKind::Proto(_))
                && unwritten(p)
                && !m.hard.contains_key(&p)
                && !m.is_escaped(p);
            if !program_proto {
                return false;
            }
            todo.push(p);
        }
    }
    ends
}

/// `%Object.prototype%` holds nothing stored under `a` by the program: no
/// named store of `a`, no computed store onto it.
pub(in crate::derive) fn object_proto_unwritten(m: &Model, a: Atom) -> bool {
    let Some(&op) = m.tok_index.get(&TokKind::ObjectProto) else {
        return false;
    };
    let empty = |n: Option<&NodeId>| {
        n.is_none_or(|&n| {
            let nd = &m.nodes[n as usize];
            !nd.dropped() && nd.pts.is_empty() && nd.prim == 0
        })
    };
    empty(m.fields.get(&(op, a))) && empty(m.field_any.get(&op))
}
