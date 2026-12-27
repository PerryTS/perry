use super::*;

pub(in crate::derive) fn own_length(m: &Model, toks: &[Tok], prim: u16) -> Option<Vec<String>> {
    let (prim, arms) = nullish_arms(m, toks, prim).unwrap_or((prim, Vec::new()));
    if prim != 0 && prim != crate::model::prim::STR {
        return None;
    }
    let mut receivers = arms;
    for &t in toks {
        if m.closed_marker(t) {
            continue;
        }
        if !exact_array(m, t) {
            return None;
        }
        receivers.push(m.tmpls[m.tmpl_of(t)? as usize].display.clone());
    }
    if prim != 0 {
        receivers.push("primitive:string".into());
    }
    receivers.sort();
    receivers.dedup();
    receivers
        .iter()
        .any(|r| !r.ends_with("(TypeError)"))
        .then_some(receivers)
}

/// R9BIRTH7: a `length` read whose receivers are each an Array exotic
/// object or a String ([`own_length`]'s: an own, non-configurable data
/// property, 10.4.2, 10.4.3) or a typed array, at least one of them a
/// typed array: an integer-indexed exotic object's [[GetOwnProperty]] of a
/// non-numeric key is ordinary (10.4.5.1), so it owns `length` only when
/// the program defines it (its writes: [`native_own_free`]; a store does
/// not create it, the chain's accessor has no setter, 10.1.9.2); its
/// [[Get]] then reaches `get %TypedArray%.prototype.length` (23.2.3.21)
/// unless a builtin prototype is written ([`builtin_protos_unwritten`]).
/// Each receiver's read is its builtin's: a NativeMember over two
/// families, as OwnLength is over Arrays and Strings.
/// R-NULLISH-FAMILY: `null`/`undefined` beside typed arrays only (no Array,
/// no String) are TypeError arms (7.3.2 GetV, 7.1.18 ToObject).
pub(in crate::derive) fn indexed_length(
    m: &Model,
    s: &crate::r#gen::ReadSite,
    toks: &[Tok],
    prim: u16,
) -> Option<Vec<String>> {
    use crate::builtins::NativeFamily;
    let (prim, mut receivers) = nullish_arms(m, toks, prim).unwrap_or((prim, Vec::new()));
    // R-NULLISH-FAMILY: nullish beside typed arrays only (no Array, no
    // String): the TypeError arm of each nullish value.
    let nn_obj = prim & (crate::model::prim::NULL | crate::model::prim::UNDEF);
    if nn_obj != 0 {
        if prim & !nn_obj != 0
            || toks
                .iter()
                .any(|&t| !m.closed_marker(t) && exact_array(m, t))
        {
            return None;
        }
        receivers.extend(typeerror_arms(nn_obj));
    }
    let prim = prim & !nn_obj;
    if prim != 0 && prim != crate::model::prim::STR {
        if why_indexed() {
            eprintln!(
                "WHY_INDEXED length @{} prims {}",
                s.byte_offset,
                crate::model::prim::name(prim)
            );
        }
        return None;
    }
    // Diagnostic (off: one flag read): a receiver refused before the typed
    // array check, with its template kind and ArraySpeciesCreate species.
    let refused = |t: Tok| {
        if why_indexed() {
            let (kind, species) = match m.toks[t as usize] {
                TokKind::Obj(tm, _) => {
                    let tpl = &m.tmpls[tm as usize];
                    let sp = tpl.species.map(|c| {
                        m.nodes[c as usize]
                            .pts
                            .to_sorted()
                            .into_iter()
                            .map(|v| m.tok_name(v))
                            .collect::<Vec<_>>()
                    });
                    (
                        format!("{:?}", tpl.kind)
                            .chars()
                            .take(60)
                            .collect::<String>(),
                        sp,
                    )
                }
                _ => ("not an object".to_string(), None),
            };
            eprintln!(
                "WHY_INDEXED length @{} refused {} marker={} kind={kind} species={species:?}",
                s.byte_offset,
                m.tok_name(t),
                m.is_marker(t)
            );
        }
    };
    let mut typed = false;
    for &t in toks {
        if m.closed_marker(t) {
            continue;
        }
        if !exact_array(m, t) {
            let TokKind::Obj(tm, _) = m.toks[t as usize] else {
                refused(t);
                return None;
            };
            let is_typed = matches!(
                m.tmpls[tm as usize].kind,
                TmplKind::BObj {
                    what: "TypedArray",
                    ..
                }
            );
            if !is_typed
                || m.is_marker(t)
                || !native_own_free(m, NativeFamily::TypedArray, t, s.key)
            {
                if !is_typed {
                    refused(t);
                }
                if is_typed && why_indexed() {
                    let a = s.key;
                    eprintln!(
                        "WHY_INDEXED {} marker={} escaped={:?} hard={:?} writers={} relink={} acc={}",
                        m.tok_name(t),
                        m.is_marker(t),
                        m.escaped.get(&t).map(|r| m.reasons[*r as usize].clone()),
                        m.hard.get(&t).map(|(k, r)| format!(
                            "{} {}",
                            k.code(),
                            m.reasons[*r as usize]
                        )),
                        m.writers
                            .get(&(tm, a))
                            .is_some_and(|w| !w.ctor.is_empty() || !w.post.is_empty()),
                        m.super_relink.contains(&t),
                        m.accessor_keys.get(&t).is_some_and(|k| !k.is_empty()),
                    );
                }
                return None;
            }
            typed = true;
        }
        receivers.push(m.tmpls[m.tmpl_of(t)? as usize].display.clone());
    }
    if !typed
        || !crate::builtins::native_described(m, NativeFamily::TypedArray, "length", false)
        || builtin_protos_unwritten_for(m, Some(NativeFamily::TypedArray), toks, s.key).is_err()
    {
        if typed && why_indexed() {
            eprintln!(
                "WHY_INDEXED protos {:?}",
                builtin_protos_unwritten_for(m, Some(NativeFamily::TypedArray), toks, s.key)
            );
        }
        return None;
    }
    if prim != 0 {
        receivers.push("primitive:string".into());
    }
    receivers.sort();
    receivers.dedup();
    Some(receivers)
}

/// `PERRY_FACTS_WHY_INDEXED=1`: one stderr line per typed-array receiver
/// [`indexed_length`] refuses, naming the failing condition.
pub(crate) fn why_indexed() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PERRY_FACTS_WHY_INDEXED").is_some())
}

/// R9BIRTH7: `arguments.length` on an arguments object `t` (10.4.4.6,
/// 10.4.4.7: CreateMappedArgumentsObject / CreateUnmappedArgumentsObject
/// define `length` as an own data property, writable and configurable).
/// It stays an own data property unless the program deletes or redefines
/// it: no hard operation on `t` (delete, defineProperty, a prototype or
/// extensibility change), no accessor on it or its template, no data
/// descriptor definition of the key, and `t` never reaches unknown code
/// (no escape). A store keeps it data (10.1.9.2 OrdinarySetWithOwnDescriptor:
/// the existing writable data property takes the value). The value is
/// whatever was last stored (the solve's field) or the argument count.
pub(in crate::derive) fn args_own_length(m: &Model, t: Tok, a: Atom) -> bool {
    let TokKind::Obj(tm, _) = m.toks[t as usize] else {
        return false;
    };
    let tpl = &m.tmpls[tm as usize];
    matches!(tpl.kind, TmplKind::Args { .. })
        && !m.is_marker(t)
        && !m.is_escaped(t)
        && !m.hard.contains_key(&t)
        && m.accessor_keys.get(&t).is_none_or(|k| k.is_empty())
        && tpl.accessor_keys.is_empty()
        && !m.defined_keys.get(&tm).is_some_and(|ks| ks.contains(&a))
}

/// Is every value of token `t` an Array exotic object (ECMA-262 10.4.2)?
/// An array site of this unit (a literal, a rest parameter, an ArrayCreate
/// result), an own-keys result (`keys`, `arraybox`), or another unit's
/// array its owner publishes as an Array (`ValueContract::arrays`,
/// `arrayboxes`; one it publishes as made, `made_arrays`, has ⊤ for its
/// constructor). Not the
/// `arguments` object (`TmplKind::Args`), not a container of primitives,
/// not a marker. An array made with ArraySpeciesCreate (10.4.2.3) is one
/// only while the constructor the algorithm takes (`Template::species`: the
/// receivers' `constructor` and its `@@species`, as the solve looked them
/// up) is `%Array%` or no object: `undefined` (or a `null` species) is an
/// ArrayCreate, any other primitive throws before an array is made.
pub(crate) fn exact_array(m: &Model, t: Tok) -> bool {
    if m.is_marker(t) {
        return false;
    }
    let TokKind::Obj(tm, _) = m.toks[t as usize] else {
        return false;
    };
    let tpl = &m.tmpls[tm as usize];
    match tpl.kind {
        TmplKind::Arr { .. } => {}
        TmplKind::BObj {
            what: "keys" | "arraybox",
            ..
        } => return true,
        _ => return false,
    }
    let Some(c) = tpl.species else {
        return true;
    };
    let nd = &m.nodes[c as usize];
    let array = m
        .tok_index
        .get(&TokKind::Builtin(crate::model::BuiltinNs::Array))
        .copied();
    nd.pts.to_sorted().into_iter().all(|v| Some(v) == array)
}
