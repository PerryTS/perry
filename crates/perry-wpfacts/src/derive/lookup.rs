use super::*;

/// The read rule's lookup of `key` on receiver token `t` (layout `tf`): one
/// definite data birth field of the layout, or else, per holder, the first
/// prototype on the stable chain that holds the key (F5). The nodes whose
/// values the read gives; a holder that does not have the key and ends its
/// chain makes the read `undefined`, which no call admits.
pub(crate) fn lookup(
    m: &Model,
    tf: &TemplateFacts,
    t: Tok,
    key: &str,
    a: Atom,
) -> Result<Vec<NodeId>, String> {
    lookup_holders(m, tf, t, key, a).map(|hs| hs.into_iter().map(|(_, n)| n).collect())
}

/// Rule U (ONCHANGE1): instance token `t` of template `tm` is a birth site
/// (`Obj(tm, ctx)`, not the template-wide token) that no named store of key
/// `a` reaches, and no store reaches the template-wide token either. Its
/// objects never get an own property `a` (ECMA-262 10.1.9: [[Set]] and
/// [[DefineOwnProperty]] are the only adds; an any-key store is refused by
/// the `computed` test of the walk): a read of `a` on them is the chain's.
fn unwritten_here(m: &Model, tm: TmplId, t: Tok, a: Atom) -> bool {
    if !matches!(m.toks[t as usize], TokKind::Obj(x, c) if x == tm && c != crate::model::NO_CTX) {
        return false;
    }
    m.tok_writers.get(&(tm, a)).is_none_or(|ws| {
        !ws.contains(&t)
            && !ws.iter().any(
                |&w| matches!(m.toks[w as usize], TokKind::Obj(_, c) if c == crate::model::NO_CTX),
            )
    })
}

/// The F5 chain walk of [`lookup`], each value node with the object that
/// holds the key (`t` itself for a definite own data field).
pub(super) fn lookup_holders(
    m: &Model,
    tf: &TemplateFacts,
    t: Tok,
    key: &str,
    a: Atom,
) -> Result<Vec<(Tok, NodeId)>, String> {
    let computed = |h: Tok| {
        m.field_any
            .get(&h)
            .is_some_and(|&n| !m.nodes[n as usize].pts.is_empty())
    };
    let holds = |h: Tok| {
        m.fields.get(&(h, a)).copied().filter(|&n| {
            let nd = &m.nodes[n as usize];
            !nd.pts.is_empty() || nd.prim != 0
        })
    };
    if computed(t) {
        return Err("a computed key may hold it".into());
    }
    // Diagnostic (off: one env read): `PERRY_FACTS_WHY_LOOKUP=<key>` prints
    // the lookup clause inputs for that key.
    static WHY_LOOKUP: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    if WHY_LOOKUP
        .get_or_init(|| std::env::var("PERRY_FACTS_WHY_LOOKUP").ok())
        .as_deref()
        == Some(key)
    {
        let row = tf.fields.iter().find(|f| f.is(key, m.is_private_atom(a)));
        let h = m.fields.get(&(t, a)).copied();
        eprintln!(
            "WHY_LOOKUP {} .{key} t={t} row={:?} birth={} field={:?} prim={:#x} pts={}",
            tf.display,
            row.map(|f| (
                f.definite,
                f.data_field,
                f.slot,
                f.writers_ctor,
                f.writers_post
            )),
            tf.birth_keys.iter().any(|k| k == key),
            h,
            h.map_or(0, |n| m.nodes[n as usize].prim),
            h.map_or(0, |n| m.nodes[n as usize].pts.len()),
        );
        eprintln!(
            "WHY_LOOKUP settled={:?}",
            m.settled_proto
                .iter()
                .filter(|((_, x), _)| *x == a)
                .collect::<Vec<_>>()
        );
    }
    // A key the layout never writes (a read names it) is the chain's.
    match tf.fields.iter().find(|f| f.is(key, m.is_private_atom(a))) {
        Some(f) if f.definite && f.data_field && f.slot.is_some() => {
            return Ok(holds(t).into_iter().map(|n| (t, n)).collect());
        }
        Some(f) if !f.data_field => return Err("accessor key (E25)".into()),
        // Rule A (ONCHANGE3, `born_with.rs`): every object of this birth
        // site holds an own data property `a` before it can be observed:
        // OrdinaryGet (10.1.8.1) finds it first; its values are the stores
        // of `a` that reach the token.
        _ if m.born_with.contains(&(t, a)) && holds(t).is_some() => {
            return Ok(holds(t).into_iter().map(|n| (t, n)).collect());
        }
        // Rule U (ONCHANGE1): post-birth stores of the key reach other birth
        // sites only: this one holds no own property of it (`unwritten_here`),
        // so OrdinaryGet (10.1.8.1) climbs the chain below.
        Some(f)
            if (f.writers_ctor + f.writers_post > 0 || tf.birth_keys.contains(&f.key))
                && !(f.writers_ctor == 0
                    && !tf.birth_keys.contains(&f.key)
                    && unwritten_here(m, tf.id, t, a)) =>
        {
            return Err("key not a definite birth field".into());
        }
        _ if holds(t).is_some() => return Err("key not a definite birth field".into()),
        _ => {}
    }
    let mut out = Vec::new();
    let mut seen: FxHashSet<Tok> = FxHashSet::default();
    let mut todo = vec![t];
    // SYNTH1: a class's template-wide token (`Obj(C, NO_CTX)`, a mark the
    // field-init walk makes, `gen/walk.rs`) that no lookup of the solve
    // took as a receiver has no prototype node: it is no object of its own.
    // As the entry guard's receiver (`class_tok`, design §11.4) it stands
    // for every instance of exactly C, and OrdinaryGet (10.1.8.1) climbs
    // from each of them: the walk starts at C's instance tokens. One that
    // may own the key (a computed or named own property, a hard operation
    // on it) or whose prototype the solve never made is refused.
    if let TokKind::Obj(tm, NO_CTX) = m.toks[t as usize] {
        let insts = m.site_toks.get(&tm).map_or(&[][..], |v| v.as_slice());
        if !m.proto_node.contains_key(&t)
            && matches!(m.tmpls[tm as usize].kind, TmplKind::Class { .. })
            && !insts.is_empty()
        {
            todo.clear();
            for &u in insts {
                if computed(u) {
                    return Err("a computed key may hold it".into());
                }
                if holds(u).is_some() {
                    return Err("key not a definite birth field".into());
                }
                if let Some((k, r)) = m.hard.get(&u) {
                    return Err(format!("hard: {} {}", k.code(), m.reasons[*r as usize]));
                }
                if !m.proto_node.contains_key(&u) {
                    return Err("method not found on the chain".into());
                }
                todo.push(u);
            }
        }
    }
    while let Some(h) = todo.pop() {
        // A prototype set that may hold `null` (`x.__proto__ = null`,
        // `Object.setPrototypeOf(x, null)`, `Object.create(null)`: 10.1.2.1)
        // may end the chain at `h`, which lacks the key: the read may be
        // `undefined` (10.1.8.1) and the call may throw (13.3.6).
        if m.proto_node
            .get(&h)
            .is_some_and(|&pn| m.nodes[pn as usize].prim != 0)
        {
            return Err("the chain may end at a null prototype".into());
        }
        let protos: Vec<Tok> = m
            .proto_node
            .get(&h)
            .map(|&pn| m.nodes[pn as usize].pts.to_sorted())
            .unwrap_or_default();
        if protos.is_empty() {
            return Err("method not found on the chain".into());
        }
        for p in protos {
            if !seen.insert(p) {
                continue;
            }
            // Rule R-PROTO-FILLED: no object is born with it.
            if matches!(m.toks[p as usize], TokKind::Proto(tm) if m.dead_protos.contains(&tm)) {
                continue;
            }
            if computed(p) {
                return Err("a computed key may hold it".into());
            }
            match holds(p) {
                Some(n)
                    if present_from_start(m, p, a) || super::known_read::sabotage("present") =>
                {
                    out.push((p, n))
                }
                Some(_) => {
                    if WHY_LOOKUP.get().is_some_and(|w| w.as_deref() == Some(key)) {
                        eprintln!(
                            "WHY_LOOKUP R9BIRTH6 holder {:?} not present from the start: hard={} esc={} top={} own={} gf={}",
                            m.toks[p as usize],
                            m.hard.contains_key(&p),
                            m.is_escaped(p),
                            m.global_in_top,
                            m.global_written_own,
                            m.global_fields.iter().any(|(k, _)| *k == a)
                        );
                    }
                    return Err("the key may be read before its store has run (R9BIRTH6)".into());
                }
                None => todo.push(p),
            }
        }
    }
    if out.is_empty() {
        return Err("method not found on the chain".into());
    }
    Ok(out)
}

/// R9READ5: a settled window (`gen::settled`) ran no code: its globals are
/// the realm's own data properties, and each store an inert construction
/// made (`this.k = v`, `Y.prototype.k = v`) is an OrdinarySet (10.1.9.2)
/// along the chain of a fresh `Y` (`Y.prototype`, then `Object.prototype`:
/// Y has no heritage, 10.1.13) that runs code only through an accessor
/// under `k` and fails only on a non-writable `k`: on `Y.prototype` no
/// HARD operation (defineProperty, freeze, delete), no unknown code
/// (escape), no [[Prototype]] write (`super_relink`) and no accessor under
/// a stored key (`accessor_keys`; the class body's own `gen` refused); on
/// `Object.prototype` no write under a stored key but plain stores
/// (`native_nonplain_written`: a plain store makes writable data).
/// CLOSED-WORLD PREMISE (owner 2026-11-14): every accessor definition is in
/// the program.
pub(super) fn window_own(m: &Model, w: &SettledWin) -> bool {
    let op = m.tok_index.get(&TokKind::ObjectProto).copied();
    window_globals_own(m, &w.globals)
        && w.classes.iter().all(|&tm| {
            m.tok_index.get(&TokKind::Proto(tm)).is_some_and(|&p| {
                !m.hard.contains_key(&p)
                    && !m.is_escaped(p)
                    && !m.super_relink.contains(&p)
                    && !m
                        .accessor_keys
                        .get(&p)
                        .is_some_and(|ks| w.keys.iter().any(|&k| m.accessor_key_in(ks, k)))
            })
        })
        && (w.keys.is_empty()
            || op.is_some_and(|op| {
                w.keys
                    .iter()
                    .all(|&k| !crate::builtins::native_nonplain_written(m, op, k))
            }))
}

/// A top-level store `o.a = v` (`gen::settled`) makes `a` an own data property
/// of `o`, the prototype object or the class object (`on_fn`) of a program
/// class: OrdinarySet (ECMA-262 10.1.9.2) climbs from `o` to the first object
/// that owns `a`. An accessor there runs its setter, or none, and a
/// non-writable data property refuses the store (step 2.a): either way `o`
/// gains nothing. So no object above `o` may own `a` like that: the realm's
/// prototypes take only plain stores under `a` (`native_nonplain_written`)
/// and, when one may be frozen (`Model::objproto_frozen`), own no `a` at all;
/// a program prototype takes no HARD operation, no accessor under `a` and no
/// code that may write it. Negative control (`PERRY_FACTS_SABOTAGE=setcreates`):
/// every store makes its key.
pub(super) fn store_creates(m: &Model, o: Tok, a: Atom, on_fn: bool) -> bool {
    if crate::provenance::env("PERRY_FACTS_SABOTAGE").as_deref() == Some("setcreates") {
        return true;
    }
    use crate::builtins::{
        function_chain_lacks, native_nonplain_written, native_written, object_proto_lacks,
    };
    let at = |k: TokKind| m.tok_index.get(&k).copied();
    let fn_proto = on_fn
        .then(|| at(TokKind::native_proto("Function")))
        .flatten();
    let realm = || at(TokKind::ObjectProto).into_iter().chain(fn_proto);
    if realm().any(|h| native_nonplain_written(m, h, a)) {
        return false;
    }
    let name = &m.atoms[a as usize];
    let frozen = m.objproto_frozen.is_some() || fn_proto.is_some_and(|h| m.hard.contains_key(&h));
    let lacks = match on_fn {
        true => function_chain_lacks(name),
        false => object_proto_lacks(name),
    };
    if frozen && (!lacks || realm().any(|h| native_written(m, h, a))) {
        return false;
    }
    let mut seen: FxHashSet<Tok> = FxHashSet::default();
    let mut todo = vec![o];
    while let Some(h) = todo.pop() {
        let Some(&pn) = m.proto_node.get(&h) else {
            // No chain was made: `h` has no parent, or it is not known here.
            if m.tmpl_of(h).is_some_and(|tm| {
                let t = &m.tmpls[tm as usize];
                t.parent.is_some() || t.native_parent.is_some() || t.parent_value.is_some()
            }) {
                return false;
            }
            continue;
        };
        for p in m.nodes[pn as usize].pts.to_sorted() {
            if !seen.insert(p) || matches!(m.toks[p as usize], TokKind::ObjectProto) {
                continue;
            }
            if fn_proto == Some(p) {
                continue;
            }
            if p == TOP
                || m.hard.contains_key(&p)
                || native_nonplain_written(m, p, a)
                || m.accessor_keys
                    .get(&p)
                    .is_some_and(|ks| m.accessor_key_in(ks, a))
                || m.writer_escape_why(p).is_some()
            {
                return false;
            }
            todo.push(p);
        }
    }
    true
}

/// The globals a settled window read (`gen::settled`) are the realm's own
/// data properties: no ⊤ global, no program write of a global, no named
/// delete of one of the names (DEL-KEY, `Model::delete_global_key`), and
/// no program value under any of the names.
pub(super) fn window_globals_own(m: &Model, gs: &[Atom]) -> bool {
    gs.is_empty()
        || (!m.global_in_top
            && !m.global_written_own
            && !m.native_writes.iter().any(|(&(t, k), w)| {
                w.absent
                    && k.is_some_and(|k| gs.contains(&k))
                    && crate::builtins::global_object(m, t)
            })
            && gs.iter().all(|g| {
                m.global_fields
                    .iter()
                    .filter(|(k, _)| k == g)
                    .all(|&(_, n)| {
                        let nd = &m.nodes[n as usize];
                        nd.pts.to_sorted().into_iter().all(|t| {
                            t != TOP
                                && m.tmpl_of(t).is_none()
                                && !matches!(m.toks[t as usize], TokKind::Func(..))
                        })
                    })
            }))
}

/// R9BIRTH6: holder `p`'s own key `a` exists at every read or call that
/// can reach `p` on a chain: a class-body member is defined while the class
/// is created (15.7.14), before anything can reach the prototype; a key a
/// store adds is present only after that store ran, so it must be a
/// settled store (`gen::settled`: it completes before any code can reach
/// the prototype) that makes the key (`store_creates`), on a prototype no `delete` / `defineProperty` (HARD) or
/// unknown code (escape) changes, and every global it read on the way must
/// be the realm's own data property: unknown code cannot reach the global
/// object and every value the solve sees under that global name is no
/// program value (a program getter or store would put its own there). A literal object holds its birth keys from
/// its evaluation on. Else the read may find no `a` there: `undefined`, or
/// a TypeError for a call (13.3.6.2): never one holder's value.
pub(super) fn present_from_start(m: &Model, p: Tok, a: Atom) -> bool {
    match m.toks[p as usize] {
        TokKind::Proto(tm) => {
            let tpl = &m.tmpls[tm as usize];
            if tpl.proto_members.contains(&a) {
                return true;
            }
            // Rule 3 (RAYBOX3, `gen::proto_first`): a static block opening
            // the class body stored the key; static elements run in
            // ClassDefinitionEvaluation (15.7.14) before the outer binding is
            // initialized, so before any read can reach the prototype. Only
            // such stores write it; no HARD operation or unknown code removes it.
            if m.proto_first_keys.contains(&(tm, a))
                && !m.reshaped_any
                && !m.reshaped_keys.contains(&a)
                && only_proto_first_writers(m, tm, a)
                && !m.hard.contains_key(&p)
                && !m.is_escaped(p)
                && store_creates(m, p, a, false)
            {
                return true;
            }
            // Rule R-PROTO-FILLED: the private window of the constructor
            // function made it.
            if m.filled_keys.contains(&(tm, a))
                && !m.hard.contains_key(&p)
                && !m.is_escaped(p)
                && !m.super_relink.contains(&p)
                && !(m.accessor_keys.get(&p)).is_some_and(|ks| m.accessor_key_in(ks, a))
            {
                return true;
            }
            let Some(gs) = m.settled_proto.get(&(tm, a)) else {
                return false;
            };
            !m.hard.contains_key(&p)
                && !m.is_escaped(p)
                && window_own(m, gs)
                && store_creates(m, p, a, false)
        }
        TokKind::Obj(tm, _) => {
            let tpl = &m.tmpls[tm as usize];
            matches!(
                tpl.kind,
                TmplKind::Class {
                    literal_shape: true,
                    ..
                } | TmplKind::Lit { .. }
            ) && tpl.birth_keys.contains(&a)
        }
        _ => false,
    }
}
