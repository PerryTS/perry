use super::*;

/// [[Get]] of named key `a` (`key`) on array token `t` gives `undefined`.
/// `t` is an Array exotic object (`exact_array`, a `TmplKind::Arr` birth)
/// whose [[Prototype]] is `%Array.prototype%`: its own keys are its indices
/// and `length` (ECMA-262 10.4.2), any other own key one the program
/// stores (`fields`; under an unknown key `named_any`, whose values its
/// named keys read, apart from its elements in `field_any`; another
/// unit's named stores, `cell_arrs`; an accessor); no `__proto__`
/// relink, no other prototype from its new target (`birth_proto_kept`), no
/// hard operation and no escape gives unknown code the array. The key is
/// no index, not `length` and no private name; [[Get]] is OrdinaryGet
/// (10.1.8.1) and walks `%Array.prototype%` and `%Object.prototype%`,
/// whose descriptions lack it, and no write reaches either under it
/// ([`builtin_protos_unwritten`] for the Array family: `%Array.prototype%`
/// takes named adds, perry-abi lock.rs `add_locked`, so neither interpreted
/// code nor a held realm may run).
pub(in crate::derive) fn array_absent(m: &Model, t: Tok, key: &str, a: Atom) -> bool {
    let holds_nothing = |n: Option<&NodeId>| {
        n.is_none_or(|&n| {
            let nd = &m.nodes[n as usize];
            !nd.dropped() && nd.pts.is_empty() && nd.prim == 0
        })
    };
    let TokKind::Obj(tm, _) = m.toks[t as usize] else {
        return false;
    };
    matches!(m.tmpls[tm as usize].kind, TmplKind::Arr { .. })
        && exact_array(m, t)
        && key != "length"
        && holds_nothing(m.fields.get(&(t, a)))
        && holds_nothing(if m.elems_apart(t) {
            m.named_any.get(&t)
        } else {
            m.field_any.get(&t)
        })
        && holds_nothing(m.cell_arrs.get(&t))
        && m.accessor_keys.get(&t).is_none_or(|k| k.is_empty())
        && m.tmpls[tm as usize].accessor_keys.is_empty()
        && !m.super_relink.contains(&t)
        && m.birth_proto_kept(t)
        && !m.hard.contains_key(&t)
        && !m.is_escaped(t)
        && family_absent(m, crate::builtins::NativeFamily::Array, key, a)
}

/// Key `a` (`key`) is absent on every value of family `fam` (an Array
/// exotic object `array_absent` admits, a String, Number or Boolean
/// primitive): no own key of such a value (an array's indices and
/// `length`, a String wrapper's indices and `length`, 10.4.2, 10.4.3; a
/// Number or Boolean wrapper owns none, 21.1.3, 20.3.3, so `length` is
/// absent on them), the family's intrinsic chain to
/// `%Object.prototype%` lacks it, and nothing writes it there (the
/// program, a store through ⊤, interpreted code, unknown code holding the
/// realm: `builtin_protos_unwritten`). OrdinaryGet (10.1.8.1), for a
/// primitive on GetV's ToObject wrapper (7.3.2), gives `undefined`.
pub(in crate::derive) fn family_absent(
    m: &Model,
    fam: crate::builtins::NativeFamily,
    key: &str,
    a: Atom,
) -> bool {
    family_absent_why(m, fam, key, a).is_ok()
}

/// [`family_absent`]'s conditions in order; `Err` names the first that
/// fails (the reason text of a refused site).
pub(in crate::derive) fn family_absent_why(
    m: &Model,
    fam: crate::builtins::NativeFamily,
    key: &str,
    a: Atom,
) -> Result<(), String> {
    use crate::builtins::NativeFamily as F;
    if (key == "length" && !matches!(fam, F::Num | F::Bool | F::BigInt))
        || key == "__proto__"
        || key.starts_with(|c: char| c.is_ascii_digit() || c == '-')
        || matches!(key, "Infinity" | "NaN")
        || m.is_private_atom(a)
    {
        return Err("the family may hold the key".into());
    }
    if m.optimistic_json_key {
        return Err("optimistic JSON-key rule on".into());
    }
    if !crate::builtins::family_chain_lacks(fam, key) {
        return Err("the family's chain holds the key".into());
    }
    if !object_proto_unwritten(m, a) {
        return Err("Object.prototype may be written under the key".into());
    }
    builtin_protos_unwritten(m, Some(fam), a)
}

/// Shape A: a named read whose receiver set holds only primitives (no
/// token but closed markers), each of the String, Number and Boolean
/// families with `family_absent`, `undefined`/`null` beside them naming
/// their TypeError arm (`nullish_arms`: the read's own dispatch on the
/// value's kind throws for them, 6.2.5.5, 7.1.18). The receivers.
pub(in crate::derive) fn prim_absent(
    m: &Model,
    key: &str,
    a: Atom,
    toks: &[Tok],
    prim: u16,
) -> Option<Vec<String>> {
    use crate::builtins::NativeFamily as F;
    use crate::model::prim::{BIGINT, BOOL, NUM, STR};
    if !toks.iter().all(|&t| m.closed_marker(t)) {
        return None;
    }
    let (rest, mut receivers) = nullish_arms(m, toks, prim).unwrap_or((prim, Vec::new()));
    if rest == 0 || rest & !(STR | NUM | BOOL | BIGINT) != 0 {
        return None;
    }
    for (bit, fam, name) in [
        (STR, F::Str, "primitive:string"),
        (NUM, F::Num, "primitive:number"),
        (BOOL, F::Bool, "primitive:boolean"),
        (BIGINT, F::BigInt, "primitive:bigint"),
    ] {
        if rest & bit == 0 {
            continue;
        }
        if !family_absent(m, fam, key, a) {
            return None;
        }
        receivers.push(name.to_string());
    }
    receivers.sort();
    Some(receivers)
}

/// Obligation 3 of [`native_member`]: no object `t` denotes holds key `a`
/// as an own property. A primitive String holds no named key but `length`.
/// An Array: the solve's own value of the key on `t` holds nothing (its
/// field, else its named non-index keys' values `named_any`, else, per
/// unit, its shared cell's named keys): a named store, a store under a key
/// that may be no index, unknown code's writes (an escape, a hard
/// operation: ⊤ and every primitive), another unit's named store (the
/// cell's `#named` contract, DECISIONS 94) all put a value there. A
/// collection's entries and a Buffer's bytes are internal data. Only an
/// applied property store on this receiver can shadow the member: an
/// own definition, or [[Set]] where the inherited descriptor allows it.
///
/// An object of any of these families must also still inherit from the
/// prototype it was born with (`Model::birth_proto_kept`): another one may
/// hold the key, or not lead to the family's prototype at all.
pub(in crate::derive) fn native_own_free(
    m: &Model,
    fam: crate::builtins::NativeFamily,
    t: Tok,
    a: Atom,
) -> bool {
    use crate::builtins::NativeFamily;
    let empty = |n: Option<&NodeId>| {
        n.is_none_or(|&n| {
            let nd = &m.nodes[n as usize];
            !nd.dropped() && nd.pts.is_empty() && nd.prim == 0
        })
    };
    let primitive = matches!(
        fam,
        NativeFamily::Str | NativeFamily::Num | NativeFamily::Bool | NativeFamily::BigInt
    );
    if !primitive && !m.birth_proto_kept(t) {
        return false;
    }
    match fam {
        // A primitive owns no property ToObject's wrapper would not get
        // from its prototype (a Number wrapper owns no string key).
        // A declared fresh object (`NativeFamily::Declared`): what the solve
        // stored on it holds nothing under the key: its field, its any-key
        // values, each shaped store whose shape admits the key (a Web
        // Storage item: any String but Storage.prototype's own names); no
        // accessor, no relink, no escape, no hard operation.
        NativeFamily::Declared(_) => {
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
                && m.accessor_keys
                    .get(&t)
                    .is_none_or(|k| !m.accessor_key_in(k, a))
        }
        NativeFamily::Str | NativeFamily::Num | NativeFamily::Bool | NativeFamily::BigInt => true,
        // `__proto__` (or a computed key that may be it) stored into it.
        NativeFamily::Array if m.super_relink.contains(&t) => false,
        // An own accessor (`Object.defineProperty`, `__defineGetter__`) puts
        // no value into the key's field: the key alone shadows the member.
        // `STAR_KEY`: an accessor under a computed key, which may be it.
        NativeFamily::Array
            if m.accessor_keys.get(&t).is_some_and(|keys| {
                m.accessor_key_in(keys, a)
                    || keys.iter().any(|&k| m.atoms[k as usize] == crate::STAR_KEY)
            }) =>
        {
            false
        }
        NativeFamily::Array => match m.fields.get(&(t, a)) {
            Some(n) => empty(Some(n)),
            None => empty(m.named_any.get(&t)) && empty(m.cell_arrs.get(&t)),
        },
        NativeFamily::Collection(_)
        | NativeFamily::RegExp
        | NativeFamily::Buffer
        | NativeFamily::Promise
        | NativeFamily::TypedArray
        | NativeFamily::DataView => {
            let TokKind::Obj(tm, ctx) = m.toks[t as usize] else {
                return false;
            };
            let writes = m.builtin_property_writes.get(&tm);
            let owns_key = writes.is_some_and(|ws| {
                ws.iter().any(|&(writer_ctx, key, site)| {
                    // A template-wide token also denotes every birth context.
                    (ctx == NO_CTX || writer_ctx == NO_CTX || writer_ctx == ctx)
                        && match key {
                            Key::Named(k) => k == a,
                            Key::Any(_) => m.any_store_may_name(tm, site, key, a),
                        }
                        && (m.own_define_site(site) || !fam.refuses_own_set(&m.atoms[a as usize]))
                })
            });
            !owns_key
                && !m.super_relink.contains(&t)
                && !m.is_escaped(t)
                && m.hard.get(&t).is_none_or(|&(k, _)| {
                    // R9BIRTH8: B1 (a `.buffer` read, a view over a shared
                    // buffer) lets other holders write the view's bytes
                    // only: an integer-indexed exotic object's buffer
                    // backs its canonical numeric keys (10.4.5.2-5,
                    // 10.4.5.15/16), never an ordinary key, so no own
                    // named key appears (`mark_hard_as`: a later mark of
                    // another kind replaces B1). A DataView's bytes are its
                    // buffer's too and back no property at all (25.3.4).
                    k == crate::model::Hard::B1Exposed
                        && matches!(fam, NativeFamily::TypedArray | NativeFamily::DataView)
                })
                && m.accessor_keys.get(&t).is_none_or(|k| k.is_empty())
        }
    }
}
