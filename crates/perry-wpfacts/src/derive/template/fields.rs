use super::*;

pub(in crate::derive) fn ta_only_sealed(m: &Model, ts: &[Tok], a: Atom) -> bool {
    let ns: Vec<NodeId> = ts
        .iter()
        .filter_map(|&t| m.fields.get(&(t, a)).copied())
        .collect();
    !ns.is_empty()
        && ns.iter().all(|&n| {
            let node = &m.nodes[n as usize];
            node.prim & !prim::UNDEF == 0 && {
                let toks = node.pts.to_sorted();
                !toks.is_empty() && toks.iter().all(|&x| ta_sealed_tok(m, x))
            }
        })
}

fn ta_sealed_tok(m: &Model, x: Tok) -> bool {
    matches!(m.toks[x as usize], TokKind::Obj(tm, _)
        if m.tmpls[tm as usize].kind.typed_storage())
        && !m.hard.contains_key(&x)
        && !m.escaped.contains_key(&x)
}

/// The single recorded element kind of the typed arrays in field `a` of `t`.
pub(in crate::derive) fn ta_one_kind(m: &Model, ts: &[Tok], a: Atom) -> Option<u8> {
    let mut kind = None;
    for &t in ts {
        let Some(&n) = m.fields.get(&(t, a)) else {
            continue;
        };
        for x in m.nodes[n as usize].pts.to_sorted() {
            let TokKind::Obj(tm, _) = m.toks[x as usize] else {
                return None;
            };
            let k = *m.ta_elem.get(&tm)?;
            if kind.is_some_and(|c| c != k) {
                return None;
            }
            kind = Some(k);
        }
    }
    kind
}

pub(in crate::derive) fn field_kind(m: &Model, ts: &[Tok], a: Atom, definite: bool) -> KindFact {
    let mut k = KindFact {
        prims: if definite { 0 } else { prim::UNDEF },
        objs: Vec::new(),
        funcs: 0,
        builtin_objs: 0,
        top: ts.iter().any(|t| m.escaped.contains_key(t)),
    };
    let mut objs = Vec::new();
    let mut seen: FxHashSet<Tok> = FxHashSet::default();
    for &t in ts {
        let Some(&n) = m.fields.get(&(t, a)) else {
            continue;
        };
        let node = &m.nodes[n as usize];
        k.prims |= node.prim;
        for x in node.pts.to_sorted() {
            if !seen.insert(x) {
                continue;
            }
            match &m.toks[x as usize] {
                TokKind::Top => k.top = true,
                // A closed function's parameter marker (decision 13): what
                // its callers pass is beside it; the marker only records
                // the uses for its contract (as for a receiver, `site_facts`).
                TokKind::Obj(..) if m.closed_marker(x) => {}
                // Any other marker stands for another unit's values with
                // nothing beside it (DECISIONS 119): it reads as ⊤.
                TokKind::Obj(..) if m.is_marker(x) => {
                    k.top = true;
                    k.prims |= prim::ALL;
                }
                TokKind::Obj(tm, _) if m.tmpls[*tm as usize].kind.is_fact_unit() => {
                    objs.push(m.tmpls[*tm as usize].display.clone())
                }
                TokKind::Func(_, _) | TokKind::Bound(_) | TokKind::BuiltinFn(_) => k.funcs += 1,
                _ => k.builtin_objs += 1,
            }
        }
    }
    objs.sort();
    objs.dedup();
    k.objs = objs;
    k
}

/// The template-wide half of `private_own_slot` (`TemplateFacts::own_slot_chain`):
/// no native constructor births an instance, and no computed accessor, HARD
/// operation or escape stands on the instances or on their prototype chain
/// (`chain`: `chain_tokens` of `tm`).
pub(in crate::derive) fn own_slot_chain(m: &Model, tm: TmplId, chain: &[Tok]) -> bool {
    let tpl = &m.tmpls[tm as usize];
    if native_root(m, tm).is_some() {
        return false;
    }
    let star = m.atom_index.get(crate::STAR_KEY).copied();
    let computed =
        |t: Tok| star.is_some_and(|a| m.accessor_keys.get(&t).is_some_and(|ks| ks.contains(&a)));
    if star.is_some_and(|a| tpl.accessor_keys.contains(&a))
        || m.tmpl_toks(tm).into_iter().any(computed)
    {
        return false;
    }
    for &p in chain {
        // A literal-shape prototype is a layout, not a runtime object
        // (DEC217(a)). Its fabricated constructor escape cannot let unknown
        // code change a private sibling's own slot. Its real ancestors and
        // every recorded accessor/HARD operation still have to be checked.
        let layout = matches!(m.toks[p as usize], TokKind::Proto(p)
            if matches!(m.tmpls[p as usize].kind,
                TmplKind::Class { literal_shape: true, .. }));
        if p == TOP
            || m.hard.contains_key(&p)
            || computed(p)
            || (!layout && !matches!(m.toks[p as usize], TokKind::ObjectProto) && m.is_escaped(p))
        {
            return false;
        }
    }
    true
}

/// DEC220: an own-slot read depends on its receiver's objects. Another
/// birth sharing their layout may escape or be reconfigured independently.
/// Layout contracts and all chain/accessor obligations remain template-wide.
pub(in crate::derive) fn private_own_slot(
    m: &Model,
    tf: &TemplateFacts,
    t: Tok,
    key: &str,
    a: Atom,
) -> Option<u32> {
    if m.foreign.contains_key(&tf.id)
        || m.is_escaped(t)
        || m.hard.contains_key(&t)
        || layout_exit(m, tf.id, t).is_some()
        || m.objproto_accessor
        || tf.sabotaged
        || !tf.own_slot_chain
    {
        return None;
    }
    tf.fields
        .iter()
        .find(|f| f.is(key, m.is_private_atom(a)) && f.definite && f.data_field)
        .and_then(|f| f.slot)
}
