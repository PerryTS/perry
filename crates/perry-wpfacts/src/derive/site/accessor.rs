use super::*;

/// An instance of template `tm` may own `a` as a data property: a class
/// field (DefineField, 7.3.33: a birth key), a birth descriptor, or a later
/// data definition (rule D2, `defined_keys`). OrdinaryGet (ECMA-262 10.1.8.1
/// step 1) and OrdinarySet (10.1.9.2 step 1) find that own property first, so
/// an inherited accessor of `a` never runs for it: `accessor_one`'s
/// precondition, checked by every caller that takes its accessor arm.
pub(in crate::derive) fn may_own_data_key(m: &Model, tm: TmplId, a: Atom) -> bool {
    m.tmpls[tm as usize].birth_keys.contains(&a)
        || m.birth_defined(tm, a)
        || m.defined_keys.get(&tm).is_some_and(|ks| ks.contains(&a))
}

/// ACCSITE1: where a named lookup of `a` from receiver `t` ends.
pub(in crate::derive) enum AccOne {
    /// The one accessor function (getter for a read, setter for a store).
    Fn(Tok),
    /// A store whose accessor has a getter and no setter: [[Set]] returns
    /// false (10.1.9.2 step 7), PutValue throws in strict code.
    GetterOnly,
    /// No holder on the chain.
    Absent,
}

/// Holder `p` has its getter (its setter if `setter`) of `a` whenever a walk
/// can pass `p`: a class body or an object literal defined it with the object
/// (`Model::born_accessors`), or the private window of a constructor function
/// did (`Model::filled_accessors`). One a later `Object.defineProperty` installs is
/// absent until that call has run: a read before it goes on up the chain
/// (10.1.8.1 step 2) and a store makes an own data property (10.1.9.2 step 2).
/// Negative control (`PERRY_FACTS_SABOTAGE=accborn`): every one counts.
fn accessor_present(m: &Model, p: Tok, a: Atom, setter: bool) -> bool {
    if crate::provenance::env("PERRY_FACTS_SABOTAGE").as_deref() == Some("accborn") {
        return true;
    }
    m.born_accessors.contains(&(p, a, setter))
        || matches!(m.toks[p as usize], TokKind::Proto(tm)
            if m.filled_accessors.contains(&(tm, a, setter)))
}

/// ACCSITE1 P2: the OrdinaryGet / OrdinarySet walk (ECMA-262 10.1.8.1,
/// 10.1.9.2) of named key `a` from receiver `t`, when it ends at one
/// accessor property. `t` must not own the key in any form (no field node
/// with values, no computed store, no own accessor); each prototype on the
/// way neither holds the key as data nor may gain it (computed store,
/// writer escape, hard operation), and the chain cannot end at `null` before the
/// holder. Every holder found names the same getter and setter lists, and
/// has the half the walk ends at before the walk can run
/// (`accessor_present`).
pub(in crate::derive) fn accessor_one(
    m: &Model,
    t: Tok,
    a: Atom,
    set: bool,
) -> Result<AccOne, String> {
    let has = |n: NodeId| {
        let nd = &m.nodes[n as usize];
        !nd.pts.is_empty() || nd.prim != 0
    };
    let holds = |h: Tok| m.fields.get(&(h, a)).is_some_and(|&n| has(n));
    let computed = |h: Tok| m.field_any.get(&h).is_some_and(|&n| has(n));
    // The receiver is a prefix-stable instance (the callers' rule: no hard
    // operation, no escape), so no [[DefineOwnProperty]] gives it the key;
    // a [[Set]] of the key (a named or a computed store) finds the accessor
    // on the chain and never creates an own property (10.1.9.2 step 3). The
    // field node the solve also writes is that arm's over-approximation
    // (ACCSITE1 D3), not an own property. An own accessor defines it.
    if m.accessors.contains_key(&(t, a)) {
        return Err("the receiver may own the key".into());
    }
    let mut found: Option<&(Vec<Tok>, Vec<Tok>)> = None;
    let mut ended = false;
    let mut seen: FxHashSet<Tok> = FxHashSet::default();
    let mut todo = vec![t];
    // A prototype gains the key by a computed store, a hard operation or
    // code that may write it under any key (`writer_escape_why`, as the
    // template's chain check reads it): code handed it by a builtin contract
    // writes only what the contract states, which the solve models (Phase B,
    // owner 2026-11-23). `Object.prototype` escapes along the chain of every
    // handed value, and unknown code never writes a member of an intrinsic
    // it reaches along a handed value's chain (owner premise 2026-11-19,
    // the closed world): only the program's writes (`computed`, `holds`,
    // its accessors) and a hard operation give it the key. Code beside the
    // program (`foreign_code`) may write it.
    let objproto = m.tok_index.get(&TokKind::ObjectProto).copied();
    let may_gain = |p: Tok| {
        computed(p)
            || m.hard.contains_key(&p)
            || ((Some(p) != objproto || m.foreign_code()) && m.writer_escape_why(p).is_some())
    };
    while let Some(h) = todo.pop() {
        let protos: Vec<Tok> = match m.proto_node.get(&h) {
            Some(&pn) if m.nodes[pn as usize].prim != 0 => {
                return Err("the chain may end at a null prototype".into());
            }
            Some(&pn) => m.nodes[pn as usize].pts.to_sorted(),
            None => Vec::new(),
        };
        if protos.is_empty() {
            ended = true;
            continue;
        }
        for p in protos {
            if !seen.insert(p) {
                continue;
            }
            if p == TOP {
                return Err("a prototype from unmodeled code".into());
            }
            if may_gain(p) {
                return Err("a prototype on the chain may gain the key".into());
            }
            match m.accessors.get(&(p, a)) {
                Some(acc) => {
                    if holds(p) {
                        return Err("data and accessor definitions of the key".into());
                    }
                    // A store that finds no setter ends at the getter's half.
                    if !accessor_present(m, p, a, set && !acc.1.is_empty()) {
                        return Err("the accessor may not be defined yet".into());
                    }
                    match found {
                        None => found = Some(acc),
                        Some(f) if f == acc => {}
                        Some(_) => return Err("different accessors on the chains".into()),
                    }
                }
                None if holds(p) => return Err("a data property on the chain".into()),
                None => todo.push(p),
            }
        }
    }
    let Some((g, s)) = found else {
        return Ok(AccOne::Absent);
    };
    if ended {
        return Err("a chain may end before the accessor".into());
    }
    let list = if set { s } else { g };
    match list.as_slice() {
        [x] if m.tok_fn(*x) != NO_FN => Ok(AccOne::Fn(*x)),
        [] if set && !g.is_empty() => Ok(AccOne::GetterOnly),
        _ => Err("not exactly one accessor function".into()),
    }
}

/// The accessor verdict over the receivers' accessor functions `acc`;
/// `others`: receivers that resolved the key otherwise.
pub(in crate::derive) fn accessor_verdict(
    m: &Model,
    acc: &mut Vec<Tok>,
    others: usize,
    targets: &mut FxHashMap<FnIdx, String>,
    set: bool,
) -> Verdict {
    acc.sort_unstable();
    acc.dedup();
    // STATIC1: a read whose receivers resolve the key to a getter for some
    // and to own data or an absent key for others is decided per receiver
    // (OrdinaryGet, ECMA-262 10.1.8.1): each getter arm calls the one
    // accessor function its chain holds (`accessor_one`), each other arm
    // is decided by its own rule (`others`). The site is `PerKind`: no
    // claim, the emitted read stays the generic [[Get]] (`AccessorGet`'s
    // direct call needs one getter for every receiver), so no check is
    // added.
    if others > 0 && !set {
        return Verdict::PerKind;
    }
    if others > 0 {
        return Verdict::No("receivers mix an accessor with data or absent keys".into());
    }
    if acc.len() != 1 {
        return Verdict::No("receivers resolve the key to different accessors".into());
    }
    let f = m.tok_fn(acc[0]);
    targets.insert(f, body_name(m, f));
    if set {
        Verdict::AccessorSet
    } else {
        Verdict::AccessorGet
    }
}
