//! `%TypedArray%.from` and `%TypedArray%.of` called with the realm's own
//! concrete typed-array constructor as `this` (`Float32Array.from(..)`).

use crate::builtins::*;

/// The concrete typed-array kind whose realm constructor is the `this` value
/// of `call` (`Float32Array.from(..)`: `from` is %TypedArray%'s, found on
/// the kind constructor's prototype chain). IsConstructor holds and
/// TypedArrayCreateFromConstructor (ECMA-262 23.2.4.2) allocates a fresh
/// typed array of that kind; no program constructor runs. The runtime's
/// `typed_array_from_thunk` takes that path (`typed_array_constructor_this_kind`).
pub(super) fn this_kind(m: &Model, call: CallId) -> Option<&'static str> {
    match (m.cur_this, &m.calls[call as usize].this) {
        (Some(t), _) | (None, &ThisArg::Tok(t)) => match m.toks[t as usize] {
            TokKind::Builtin(BuiltinNs::TypedArrayKind(k)) => Some(k),
            _ => None,
        },
        _ => None,
    }
}

/// `C.from(source, mapfn, thisArg)` (ECMA-262 23.2.2.1) or `C.of(...items)`
/// (23.2.2.2) with `C` the realm's constructor of kind `kind`
/// (`this_kind`). `from`: the source is iterated through its
/// `@@iterator`, else read as an array-like (`typed_array_methods::source`:
/// `length`, then each index); a map function is called with (kValue, k)
/// and `this` = thisArg (perry-runtime `typed_array_from_thunk`:
/// `js_closure_call2(map, this_arg, v, k)`). Each stored value is converted
/// by the element [[Set]] (ToNumber / ToBigInt). `of`: each item is
/// converted. The result is a fresh typed array of the kind over a fresh
/// ArrayBuffer; its elements are Numbers or BigInts. A non-callable map
/// function or a nullish source is a TypeError (the runtime error every
/// region already holds). Sabotage `tafrom`: no map call, no conversion.
pub(super) fn typed_array_from(m: &mut Model, call: CallId, kind: &'static str, of: bool) {
    let c = m.calls[call as usize].clone();
    let sabotage = m.ta_from_sabotage;
    let vals = if of {
        Some(all_arg_values(m, call))
    } else {
        c.arg(0)
            .copied()
            .map(|src| typed_array_methods::source(m, call, src))
    };
    if let Some(vals) = vals {
        if !sabotage {
            string_methods::to_prim(m, vals, "TypedArray.from/of element ToNumber/ToBigInt");
        }
        if let (false, Some(&f)) = (of, c.arg(1)) {
            let k = m.node_l("typed-from-index");
            m.add_prim(k, prim::NUM);
            let this = c
                .arg(2)
                .copied()
                .map(ThisArg::Node)
                .unwrap_or(ThisArg::Undef);
            if !sabotage {
                let mapped =
                    collections::cb_call(m, call, f, this, vec![vals, k], ArgList::Complete);
                string_methods::to_prim(
                    m,
                    mapped,
                    "TypedArray.from mapped value ToNumber/ToBigInt",
                );
            }
        }
    }
    let o = site_view(m, call, "TypedArray");
    if let TokKind::Obj(tm, _) = m.toks[o as usize] {
        crate::ta_slice::site_kind(m, tm, kind);
    }
    let ab = site_tmpl(m, call, "ArrayBuffer");
    let f = viewed_buffer(m, o);
    m.add_tok(f, ab);
    let fa = m.field_any(o);
    m.add_prim(fa, prim::NUM | prim::BIGINT);
    ret_tok(m, call, o);
}
