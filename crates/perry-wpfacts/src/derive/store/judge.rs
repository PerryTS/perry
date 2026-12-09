use super::*;

/// ACCSITE1 P1/P2: the verdict of a named store site `o.k = v` (ECMA-262
/// 13.15.2 PutValue, 10.1.9.2 OrdinarySet). Per receiver (a program class
/// instance, prefix-stable): an own definite writable data field at a slot
/// (step 2: the own data descriptor is written); else the one accessor the
/// chain ends at (`accessor_one`: the setter is called; no setter: strict
/// code throws); else a key absent from receiver and chain (`absent_key`):
/// the store adds an own key. One kind over all receivers.
#[allow(clippy::too_many_arguments)]
pub(in crate::derive) fn judge_store(
    m: &Model,
    by_id: &FxHashMap<TmplId, &TemplateFacts>,
    s: &crate::r#gen::ReadSite,
    key: &str,
    toks: &[Tok],
    prim: u16,
    strict: bool,
) -> (Vec<String>, bool, Verdict, bool, FxHashMap<FnIdx, String>) {
    let mut receivers: Vec<String> = Vec::new();
    let mut top = false;
    let mut fixed_shape = true;
    let mut why: Option<String> = None;
    let mut slots: Vec<u32> = Vec::new();
    let mut acc: Vec<Tok> = Vec::new();
    let (mut throws, mut adds) = (0usize, 0usize);
    // PROXY3: receivers that are modeled Proxy objects.
    let mut traps = 0usize;
    // R9STORE4 rule A: receivers where the store adds or overwrites an own
    // data property with no user code (`instance_sets`).
    let mut sets = 0usize;
    let private = m.is_private_atom(s.key);
    // HOSTSURF §2.3: a provider setter on host receivers.
    if let Some((v, receivers)) =
        crate::host::verdict::site(m, s.key, crate::host::verdict::Op::Store, toks, prim)
    {
        return (receivers, false, v, true, FxHashMap::default());
    }
    // R9BIRTH4: one known object (a class's prototype or constructor) as
    // the whole receiver set.
    if let ([t], 0) = (toks, prim) {
        if matches!(
            m.toks[*t as usize],
            TokKind::Proto(_) | TokKind::ClassObj(_)
        ) {
            let verdict = match known_object_store(m, *t, key, s.key) {
                Ok(()) => Verdict::KnownObjectStore,
                Err(w) => Verdict::No(format!("store: {w}")),
            };
            return (
                vec![m.tok_name(*t)],
                false,
                verdict,
                true,
                FxHashMap::default(),
            );
        }
    }
    for &t in toks {
        match &m.toks[t as usize] {
            TokKind::Top => {
                top = true;
                why.get_or_insert("store: receiver from unmodeled code (TOP)".into());
            }
            TokKind::Obj(..) if m.closed_marker(t) => {}
            TokKind::Obj(tm, _) if !m.is_marker(t) && by_id.contains_key(tm) => {
                let tf = by_id[tm];
                receivers.push(tf.display.clone());
                if m.tmpls[*tm as usize].per_evaluation && private {
                    why.get_or_insert("store: per class evaluation".into());
                    continue;
                }
                if !tf.prefix_stable {
                    // STORESTAB1 rule STORE-DEL: a layout that only
                    // value-free marks (deletes, named data definitions)
                    // took out of prefix stability claims no slot, but its
                    // [[Set]] of a key no definition made runs no user code
                    // (`value_free_sets`): rule A's arm, no slot.
                    if value_free_layout(m, *tm, tf)
                        && matches!(accessor_one(m, t, s.key, true), Ok(AccOne::Absent))
                        && value_free_sets(m, *tm, t, key, s.key)
                    {
                        sets += 1;
                        continue;
                    }
                    why.get_or_insert("store: receiver layout is not prefix-stable".into());
                    continue;
                }
                if !tf.fixed_layout {
                    fixed_shape = false;
                }
                let row = tf.fields.iter().find(|f| f.is(key, private));
                match row {
                    // A key a data descriptor defines (at birth, BD-A, or
                    // later, D2) may be non-writable: 10.1.9.2 step 2.a.
                    Some(f)
                        if f.data_field
                            && (m.birth_defined(*tm, s.key)
                                || m.defined_keys
                                    .get(tm)
                                    .is_some_and(|ks| ks.contains(&s.key))) =>
                    {
                        why.get_or_insert("store: a defined key (its attributes decide)".into());
                    }
                    Some(f) if f.data_field && f.definite && f.slot.is_some() => {
                        slots.push(f.slot.unwrap_or_default())
                    }
                    _ => match accessor_one(m, t, s.key, true) {
                        // R9STORE6: the setter is the FIRST holder for every
                        // instance only if none owns the key as data: a class
                        // field (DefineField, 7.3.33: a birth key), a birth
                        // descriptor or a later data definition (rule D2,
                        // `defined_keys`) makes an own property that 10.1.9.2
                        // step 1 finds first. `accessor_one`'s precondition.
                        Ok(AccOne::Fn(_)) if may_own_data_key(m, *tm, s.key) => {
                            why.get_or_insert("store: an instance may own the key".into());
                        }
                        Ok(AccOne::Fn(x)) => acc.push(x),
                        Ok(AccOne::GetterOnly) if strict => throws += 1,
                        Ok(AccOne::GetterOnly) => {
                            why.get_or_insert("store: getter-only accessor in sloppy code".into());
                        }
                        Ok(AccOne::Absent) if row.is_none() && absent_key(m, t, key, s.key) => {
                            adds += 1
                        }
                        Ok(AccOne::Absent) if instance_sets(m, t, key, s.key) => sets += 1,
                        Ok(AccOne::Absent) => {
                            why.get_or_insert("store: key not a definite birth field".into());
                        }
                        // R9STORE6 item 2: the first holder is a writable data
                        // property of a program prototype (a class method).
                        Err(_) if proto_data_sets(m, t, key, s.key) => sets += 1,
                        Err(w) => {
                            why.get_or_insert(format!("store: {w}"));
                        }
                    },
                }
            }
            // R9STORE6 item 3: `arr.length = n` onto an Array.
            _ if key == "length"
                && matches!(
                    s.access,
                    Access::Set {
                        uint_value: true,
                        ..
                    }
                )
                && array_length_sets(m, t, s.key) =>
            {
                receivers.push(m.tok_name(t));
                sets += 1;
            }
            // PROXY3: a modeled Proxy object: its `set` trap or the forward
            // (10.5.9; `Verdict::ProxyTrap`).
            TokKind::Proxy(_) => {
                receivers.push(m.tok_name(t));
                traps += 1;
            }
            // BIRTH1 rule GS: a program-owned key of the global object.
            _ if global_user_sets(m, t, key, s.key) => {
                receivers.push(m.tok_name(t));
                sets += 1;
            }
            // R9STORE5 (i): a builtin function value or an Array.
            _ if builtin_store_sets(m, t, key, s.key) => {
                receivers.push(m.tok_name(t));
                sets += 1;
            }
            _ => {
                receivers.push(m.tok_name(t));
                why.get_or_insert("store: receiver is not a program class instance".into());
            }
        }
    }
    let mut seen_r: FxHashSet<String> = FxHashSet::default();
    receivers.retain(|r| seen_r.insert(r.clone()));
    // R9STORE3 rule N: `undefined` / `null` beside object receivers. PutValue
    // (ECMA-262 6.2.5.6 step 3.a) takes ToObject of the base first: a nullish
    // base throws the TypeError (7.1.18) before any [[Set]], after the value
    // was evaluated (13.15.2); the objects store as their own verdict says.
    // So the store is the object arm's verdict plus its TypeError arm, the
    // read side's `nullish_arms` form; proven only when the object arm is a
    // proven slot store (codegen: the receiver test sends a nullish value to
    // the complete [[Set]], CLS D3). Any other primitive is not this rule.
    // R9STORE5 (ii): a Number, String, Boolean, BigInt or Symbol base in
    // strict code: [[Set]] on its wrapper with the primitive as Receiver
    // (6.2.5.6 step 3.a-c) returns false at 10.1.9.2 step 2.b (a data
    // property) or at step 3 (an accessor without a setter); PutValue throws
    // the TypeError (step 3.e). Only a setter runs code: the one builtin
    // setter on these chains is `Object.prototype.__proto__` (B.2.2.1.2),
    // refused with any program write onto a builtin prototype under the key
    // (`builtin_chain_plain`). A TypeError arm as rule N's.
    let prim_obj = prim & !(crate::model::prim::NULL | crate::model::prim::UNDEF);
    let prim_throws = prim_obj == 0 || (strict && builtin_chain_plain(m, key, s.key));
    let nullish_beside = prim != 0 && prim_throws && !toks.iter().all(|&t| m.closed_marker(t));
    // R9STORE4 rule T: only `undefined` / `null` reach the base (no object,
    // every token a closed marker): PutValue's ToObject (6.2.5.6 step 3.a,
    // 7.1.18) throws the TypeError after the value was evaluated (13.15.2),
    // on every run: `Verdict::Throws` (the caller demotes it when a source
    // left a value out). The emitted store stays the generic one.
    let only_nullish = prim != 0 && prim_throws && toks.iter().all(|&t| m.closed_marker(t));
    if prim != 0 && !nullish_beside && !only_nullish {
        why.get_or_insert("store: primitive receiver".into());
    }
    let mut targets = FxHashMap::default();
    let kinds = [
        !slots.is_empty(),
        !acc.is_empty(),
        throws > 0,
        adds > 0,
        sets > 0,
    ]
    .iter()
    .filter(|&&b| b)
    .count();
    let one_setter = {
        let mut a = acc.clone();
        a.sort_unstable();
        a.dedup();
        a.len() == 1
    };
    let verdict = match why {
        Some(w) => Verdict::No(w),
        // PROXY9 (owner 2026-11-17): beside `undefined` / `null` only, still
        // the trap verdict: PutValue's ToObject throws the TypeError there
        // (6.2.5.6 step 3.a, 7.1.18), the always-throws arm of rule T.
        None if traps > 0
            && traps == toks.len()
            && prim & !(crate::model::prim::NULL | crate::model::prim::UNDEF) == 0 =>
        {
            Verdict::ProxyTrap
        }
        None if traps > 0 => Verdict::No("store: Proxy beside other receivers".into()),
        None if only_nullish => {
            receivers.extend(prim_throw_arms(prim));
            Verdict::Throws
        }
        None if sets > 0 && acc.is_empty() && throws == 0 => Verdict::KnownObjectStore,
        None if kinds == 0 => Verdict::Dead,
        // R9STORE6 item 1 (CWN decision 2026-11-16: a per-kind store verdict
        // counts as proven): receivers whose chain ends at ONE known setter
        // (`accessor_one`: 10.1.9.2 step 3 / 7, Call(setter, Receiver, << V >>))
        // beside receivers whose store adds or sets an own data property
        // (rules A / R9STORE5, step 2.c-e). Every arm exact; no slot claim and
        // no setter claim (`targets` stays empty): codegen keeps the generic
        // store, which performs each arm's [[Set]].
        None if one_setter && throws == 0 && slots.is_empty() && (sets > 0 || adds > 0) => {
            Verdict::KnownObjectStore
        }
        None if kinds > 1 => Verdict::No("store: receivers mix store kinds".into()),
        None if !slots.is_empty() => {
            if slots.iter().all(|&x| x == slots[0]) {
                if super::super::site::judge::one_object_receiver(&receivers) {
                    Verdict::T0Mono
                } else {
                    Verdict::T0Set
                }
            } else {
                Verdict::No("store: slots differ across the receiver set".into())
            }
        }
        None if !acc.is_empty() => accessor_verdict(m, &mut acc, 0, &mut targets, true),
        None if throws > 0 => Verdict::Throws,
        None => Verdict::AddsKey,
    };
    let verdict = match verdict {
        // A slot store's receiver test sends only a nullish base to the
        // complete [[Set]] (rule N); another primitive arm composes with the
        // generic store a KnownObjectStore keeps. COVER3: a store proven to
        // call one setter takes the same receiver test (`undefined` / `null`
        // only): the nullish base goes to the complete [[Set]], whose
        // ToObject throws the TypeError after the value was evaluated
        // (6.2.5.6 step 3.a, 13.15.2); an object calls the setter.
        v @ (Verdict::T0Mono
        | Verdict::T0Set
        | Verdict::KnownObjectStore
        | Verdict::ProxyTrap
        | Verdict::AccessorSet)
            if nullish_beside && (prim_obj == 0 || matches!(v, Verdict::KnownObjectStore)) =>
        {
            receivers.extend(prim_throw_arms(prim));
            v
        }
        Verdict::No(w) => Verdict::No(w),
        _ if nullish_beside => Verdict::No("store: primitive receiver".into()),
        v => v,
    };
    // R9STORE1: a store the rules above leave undecided (an add, or a key
    // that is no definite birth field) onto ONE object literal allocation,
    // whose effect `literal_store` decides exactly. A slot store stays one.
    let verdict = match (verdict, toks, prim) {
        (Verdict::AddsKey | Verdict::No(_), [t], 0) if literal_store(m, *t, key, s.key).is_ok() => {
            Verdict::KnownObjectStore
        }
        (v, _, _) => v,
    };
    (receivers, top, verdict, fixed_shape, targets)
}

/// The TypeError arms of a store's primitive receivers, by kind.
fn prim_throw_arms(prim: u16) -> Vec<String> {
    use crate::model::prim::*;
    [
        (NUM, "number"),
        (STR, "string"),
        (TRUE | FALSE, "boolean"),
        (BIGINT, "bigint"),
        (SYMBOL, "symbol"),
        (UNDEF, "undefined"),
        (NULL, "null"),
    ]
    .iter()
    .filter(|(b, _)| prim & b != 0)
    .map(|(_, n)| format!("primitive:{n} (TypeError)"))
    .collect()
}
