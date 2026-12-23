use super::*;

/// The reason of a receiver token without layout facts that no
/// template-free rule admits: for a `JSON.parse` object the first failing
/// condition of [`own_data_or_absent_tok`].
/// R9READ6: receiver `t`, an Array exotic object (`exact_array`) or a typed
/// array, decided by its family alone, as `native_member` decides a
/// one-family set: `Some(true)` when it reads its family's intrinsic member
/// (described, no own key under `a`: `native_own_free`, no builtin
/// prototype written: `builtin_protos_unwritten`); `Some(false)` for a call
/// on an Array whose chain lacks the key (`array_absent`): GetV gives
/// `undefined` and Call throws a TypeError (7.3.14). `None`: undecided.
/// One receiver of a mixed read or call (`judge`) decided by its native
/// family: `Some(true)` when the single-kind proof of that receiver alone
/// holds (the same functions: `own_length` / `indexed_length` for a
/// `length` read, `native_member`), so a per-kind verdict never accepts a
/// receiver its own kind's rule refuses; `Some(false)` for a call on an
/// Array whose chain lacks the key (`array_absent`: Call of `undefined`
/// throws, 7.3.14).
pub(in crate::derive) fn native_arm(
    m: &Model,
    s: &crate::r#gen::ReadSite,
    t: Tok,
    key: &str,
) -> Option<bool> {
    let one = [t];
    let call = s.is_call;
    let own = !call
        && key == "length"
        && (own_length(m, &one, 0).is_some() || indexed_length(m, s, &one, 0).is_some());
    let member = native_member(m, s, &one, 0);
    if why_indexed() {
        eprintln!(
            "WHY_NARM {} .{key} call={call} own_length={own} native_member={:?}",
            m.tok_name(t),
            member.as_ref().map(|_| ())
        );
    }
    if own || member.is_ok() {
        return Some(true);
    }
    if call && exact_array(m, t) && array_absent(m, t, key, s.key) {
        return Some(false);
    }
    None
}

pub(in crate::derive) fn not_unit_why(m: &Model, t: Tok, key: &str, a: Atom, call: bool) -> String {
    let base = "receiver is not a fact unit";
    let TokKind::Obj(tm, _) = m.toks[t as usize] else {
        return base.into();
    };
    match &m.tmpls[tm as usize].kind {
        TmplKind::BObj { what: "json", .. } if call => format!("{base} (json: a call)"),
        TmplKind::BObj { what: "json", .. } if m.is_marker(t) => format!("{base} (json: marker)"),
        TmplKind::BObj { what: "json", .. } => match own_data_or_absent_why(m, t, key, a) {
            Err(why) => format!("{base} (json: {why})"),
            Ok(()) => format!("{base} (json)"),
        },
        TmplKind::BObj { what, .. } => format!("{base} (builtin {what})"),
        _ => base.into(),
    }
}

/// The primitives beside the objects of a read or call (`judge`):
/// `undefined`/`null` name the operation's TypeError arm (6.2.5.5,
/// 7.1.18); each String, Number or Boolean is `family_absent` (GetV reads
/// `undefined`: 7.3.2, 10.1.8.1): for a read that is an absent outcome,
/// for a call it is the TypeError arm (Call of `undefined`, 7.3.14; the
/// runtime's primitive dispatch, `native_call_method_tower`, throws
/// `js_throw_type_error_not_a_function` when the family's prototype has no
/// callable under the key). A BigInt or a Symbol is not covered (no
/// family here). The receivers, and whether an absent outcome is among
/// them.
pub(in crate::derive) fn beside_prims(
    m: &Model,
    key: &str,
    a: Atom,
    prim: u16,
    call: bool,
) -> Result<(Vec<String>, bool), String> {
    use crate::builtins::NativeFamily as F;
    use crate::model::prim::{BIGINT, BOOL, NULL, NUM, STR, UNDEF};
    if prim & !(STR | NUM | BOOL | BIGINT | NULL | UNDEF) != 0 {
        return Err("a primitive of no String/Number/Boolean/BigInt family".into());
    }
    let mut r = Vec::new();
    if prim & UNDEF != 0 {
        r.push("primitive:undefined (TypeError)".to_string());
    }
    if prim & NULL != 0 {
        r.push("primitive:null (TypeError)".to_string());
    }
    for (bit, fam, name) in [
        (STR, F::Str, "primitive:string"),
        (NUM, F::Num, "primitive:number"),
        (BOOL, F::Bool, "primitive:boolean"),
        (BIGINT, F::BigInt, "primitive:bigint"),
    ] {
        if prim & bit != 0 {
            if let Err(w) = family_absent_why(m, fam, key, a) {
                return Err(w);
            }
            r.push(if call {
                format!("{name} (TypeError)")
            } else {
                name.to_string()
            });
        }
    }
    let absent = !call && prim & (STR | NUM | BOOL | BIGINT) != 0;
    Ok((r, absent))
}

/// [`Verdict::OwnDataOrAbsent`] for receiver `t` (layout `tf`) and key `a`:
/// what [[Get]] finds is `t`'s own data property or nothing. `t`'s own
/// keys hold only data (no accessor on the token or its template), its
/// [[Prototype]] is never written (`super_relink`: a `__proto__` store or
/// a computed store whose key may be `__proto__` runs the
/// `Object.prototype.__proto__` setter, B.2.2.1.2), unknown code never
/// has it (no escape, no hard operation), and the chain lacks the key. The
/// optimistic JSON-key rule keeps tokens out of `super_relink` by
/// assumption: with it on, no claim.
pub(in crate::derive) fn own_data_or_absent(
    m: &Model,
    tf: &TemplateFacts,
    t: Tok,
    key: &str,
    a: Atom,
) -> bool {
    tf.prefix_stable && own_data_or_absent_tok(m, t, key, a)
}

/// The token conditions of [`own_data_or_absent`] (no layout needed).
pub(in crate::derive) fn own_data_or_absent_tok(m: &Model, t: Tok, key: &str, a: Atom) -> bool {
    own_data_or_absent_why(m, t, key, a).is_ok()
}

/// [`own_data_or_absent_tok`]'s conditions in order; `Err` names the
/// first that fails (the reason text of a refused site).
fn own_data_or_absent_why(m: &Model, t: Tok, key: &str, a: Atom) -> Result<(), String> {
    if m.optimistic_json_key {
        return Err("optimistic JSON-key rule on".into());
    }
    let relinked = m.super_relink.contains(&t);
    if relinked && !m.json_relink.contains(&t) {
        return Err("__proto__ relink".into());
    }
    // OWNABS1: a HARD mark that stores no value keeps the claim. A delete
    // (13.5.1.2, OrdinaryDelete 10.1.10) removes one own key or none: no
    // value, no accessor, no [[Prototype]] write; a named data definition
    // (rule D1, 10.1.6.3) gives its one key the descriptor's value as data
    // (a key it creates stays refused below: `defined_keys`). After any
    // number of them each key is own data or absent. Every other mark
    // (an accessor or computed definition, an escape to unknown code)
    // seeds the object and leaves `hard_unseeded` (`mark_hard_as`). An
    // exposed typed array (rule B1E) is unseeded too, but it has no
    // layout facts and is no `JSON.parse` object: it never reaches here.
    // Unknown code must not have the object either (its writes are no
    // program store): an escape refuses.
    if let Some((k, r)) = m.hard.get(&t) {
        let why = format!("hard: {} {}", k.code(), m.reasons[*r as usize]);
        if !m.hard_unseeded.contains(&t) {
            return Err(why);
        }
        if let Some(e) = m.writer_escape_why(t) {
            return Err(format!("{why} (escape: {e})"));
        }
    }
    if let Some(k) = m.accessor_keys.get(&t).filter(|k| !k.is_empty()) {
        return Err(format!("accessor keys on the token ({})", k.len()));
    }
    if m.tmpl_of(t)
        .and_then(|tm| m.defined_keys.get(&tm))
        .is_some_and(|ks| ks.contains(&a))
    {
        return Err("the key was defined by a data descriptor (its attributes)".into());
    }
    // SITEB7: an accessor of the template (a class getter or setter, one
    // defined on the object at its birth) under another key is not met by
    // OrdinaryGet of `a` (ECMA-262 10.1.8.1 reads the property `a` only);
    // one under `a`, or under a key not known (`STAR_KEY`), may be it.
    let star = m.atom_index.get(crate::STAR_KEY).copied();
    match m.tmpl_of(t) {
        None => return Err("no template".into()),
        Some(tm)
            if m.tmpls[tm as usize]
                .accessor_keys
                .iter()
                .any(|&k| k == a || Some(k) == star)
                || m.accessor_key_in(&m.tmpls[tm as usize].accessor_keys, a) =>
        {
            return Err("the template has an accessor under the key".into());
        }
        Some(_) => {}
    }
    if relinked {
        json_relink_closed(m, t, key, a)?;
    } else if !chain_absent(m, t, key, a, false) {
        return Err("the chain has the key".into());
    }
    if !object_proto_unwritten(m, a) {
        return Err("a write of the key on Object.prototype".into());
    }
    Ok(())
}
