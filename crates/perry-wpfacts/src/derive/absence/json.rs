use super::*;

/// [`Verdict::OwnDataOrAbsent`] for a `JSON.parse` object `t` (the
/// `json` site template, `builtins::json_value`) and key `a`: ParseJSON
/// (ECMA-262 25.5.1) evaluates the text as an ObjectLiteral, so the
/// object is ordinary, its [[Prototype]] `%Object.prototype%`
/// (OrdinaryObjectCreate) and every own key a data property
/// (CreateDataPropertyOrThrow, 13.2.5.5; JSON text is not subject to
/// Annex B.3.1, so `__proto__` too); the program's later stores and
/// definitions are [`own_data_or_absent_tok`]'s conditions.
pub(in crate::derive) fn json_own_or_absent(m: &Model, t: Tok, key: &str, a: Atom) -> bool {
    let TokKind::Obj(tm, _) = m.toks[t as usize] else {
        return false;
    };
    matches!(
        m.tmpls[tm as usize].kind,
        TmplKind::BObj { what: "json", .. }
    ) && !m.is_marker(t)
        && own_data_or_absent_tok(m, t, key, a)
}

/// JSON-RELINK-CLOSED (ECMA-262 10.1.2 OrdinarySetPrototypeOf, 10.1.8.1
/// OrdinaryGet, 25.5.1 JSON.parse, B.2.2.1.2 the `__proto__` setter): the
/// chain of `JSON.parse` object `t` after `__proto__` stores
/// (`json_relink`, modeled by `given_prototype`) holds only `JSON.parse`
/// objects under the same conditions (their own data is data; relinked
/// ones are walked), arrays on which the key is absent (`array_absent`) or
/// whose own keys are data and whose `%Array.prototype%` lacks the key
/// (`json_chain_array`),
/// `%Object.prototype%` and null; the end lacks the key. A named read then
/// gives a data value of a chain object or `undefined`. `Ok(true)`: null
/// may end the chain (the null-ended arm).
pub(in crate::derive) fn json_relink_closed(
    m: &Model,
    t: Tok,
    key: &str,
    a: Atom,
) -> Result<bool, String> {
    let op = m.tok_index.get(&TokKind::ObjectProto).copied();
    let mut seen: FxHashSet<Tok> = FxHashSet::default();
    let mut todo = vec![t];
    let mut null = false;
    seen.insert(t);
    while let Some(h) = todo.pop() {
        let Some(protos) = m.proto_node.get(&h).map(|&pn| &m.nodes[pn as usize]) else {
            return Err("relink: no prototype set".into());
        };
        if protos.dropped() || protos.prim & !crate::model::prim::NULL != 0 {
            return Err("relink: the prototype set is not whole".into());
        }
        null |= protos.prim & crate::model::prim::NULL != 0;
        for p in protos.pts.to_sorted() {
            if Some(p) == op || !seen.insert(p) {
                continue;
            }
            if p == TOP {
                return Err("relink: ⊤ may be the prototype".into());
            }
            if json_own_or_absent_obj(m, p) {
                if m.super_relink.contains(&p) {
                    if !m.json_relink.contains(&p) {
                        return Err("relink: a chain object is relinked otherwise".into());
                    }
                    todo.push(p);
                } else if !m.proto_node.get(&p).is_none_or(|&pn| {
                    m.nodes[pn as usize]
                        .pts
                        .to_sorted()
                        .iter()
                        .all(|&q| Some(q) == op)
                        && m.nodes[pn as usize].prim == 0
                }) {
                    return Err("relink: a chain object's prototype is not Object.prototype".into());
                }
                continue;
            }
            if array_absent(m, p, key, a) || json_chain_array(m, p, key, a) {
                continue;
            }
            return Err(format!(
                "relink: prototype {} may hold the key",
                m.tok_name(p)
            ));
        }
    }
    if !(crate::builtins::object_proto_lacks(key) && builtin_protos_unwritten(m, None, a).is_ok())
        || m.is_private_atom(a)
    {
        return Err("relink: the chain's end may hold the key".into());
    }
    Ok(null)
}

/// An Array exotic object `p` on a relinked `JSON.parse` object's chain
/// whose own keys the program may store (the `t[k] = v` that relinks may
/// write onto `p` too): the read under `key` ends on `p` with a data value
/// or continues at `%Array.prototype%`. Its own keys are data: its indices
/// and `length` (ECMA-262 10.4.2), a named key a store adds
/// (`array_named_property_set`, perry-runtime array/indexing_keyed.rs
/// `js_array_set_string_key`), no accessor (token or template), no hard
/// operation, no escape. A store under `__proto__` onto an Array adds an
/// own named data key in the runtime (the same funnel; `[[Prototype]]`
/// stays `%Array.prototype%`, which `arr.__proto__` reads:
/// get_field_by_name_tail.rs `array_proto_slot`), and a relink by
/// `Object.setPrototypeOf` is hard. `length` is `p`'s own data. Any other
/// key: `%Array.prototype%`'s chain lacks it and nothing writes it there
/// (`family_absent` for the Array family; its own `__proto__`, index and
/// private keys refuse).
pub(in crate::derive) fn json_chain_array(m: &Model, p: Tok, key: &str, a: Atom) -> bool {
    let TokKind::Obj(tm, _) = m.toks[p as usize] else {
        return false;
    };
    matches!(m.tmpls[tm as usize].kind, TmplKind::Arr { .. })
        && exact_array(m, p)
        && m.accessor_keys.get(&p).is_none_or(|k| k.is_empty())
        && m.tmpls[tm as usize].accessor_keys.is_empty()
        && !m.hard.contains_key(&p)
        && m.birth_proto_kept(p)
        && !m.is_escaped(p)
        && !m.is_private_atom(a)
        && (key == "length" || family_absent(m, crate::builtins::NativeFamily::Array, key, a))
}

/// A `JSON.parse` object whose own keys are data and which unknown code
/// does not reach (the token conditions of `own_data_or_absent_why`
/// before the chain).
fn json_own_or_absent_obj(m: &Model, t: Tok) -> bool {
    let TokKind::Obj(tm, _) = m.toks[t as usize] else {
        return false;
    };
    matches!(
        m.tmpls[tm as usize].kind,
        TmplKind::BObj { what: "json", .. }
    ) && !m.is_marker(t)
        && !m.is_escaped(t)
        && !m.hard.contains_key(&t)
        && m.accessor_keys.get(&t).is_none_or(|k| k.is_empty())
        && m.tmpls[tm as usize].accessor_keys.is_empty()
}
