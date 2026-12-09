//! Chain links: the prototypes born above a token, the bound root, and a
//! namespace's prototype token.

use crate::builtins::*;

/// Rule OPROTO (M1): is `q` one of the intrinsic prototypes `t` is born
/// inheriting from (its seeds, `intrinsic_proto_seeds`, and up their
/// declared chains, `declared_proto`, short of `Object.prototype`), or of a
/// generator object's? A lookup on `t` at such a link reads what the
/// collapsed chain read there (`chain_link`).
fn born_chain_link(m: &mut Model, t: Tok, q: Tok) -> bool {
    let op = m.tok(TokKind::ObjectProto);
    let mut todo = match &m.toks[t as usize] {
        TokKind::Func(f, _) if m.funcs[*f as usize].gen_step() => {
            let f = *f;
            vec![generator_realm_proto(m, f)]
        }
        _ => birth_links(m, t),
    };
    let mut seen = Vec::new();
    while let Some(p) = todo.pop() {
        if p == q {
            return true;
        }
        if p == op || seen.contains(&p) {
            continue;
        }
        seen.push(p);
        todo.extend(birth_links(m, p));
    }
    false
}

/// The realm's prototype of the generator objects that step closure `f`
/// stands for: `%GeneratorPrototype%`, or `%AsyncGeneratorPrototype%` for an
/// async generator's (`FuncInfo::gen_async`).
pub(crate) fn generator_realm_proto(m: &mut Model, f: FnIdx) -> Tok {
    let name = match m.funcs[f as usize].gen_async {
        true => "%AsyncGeneratorPrototype%",
        false => "%GeneratorPrototype%",
    };
    loads::realm_proto_tok(m, name)
}

/// The intrinsic prototypes `t`'s chain was seeded with at its birth
/// (`Model::birth_protos`, filled where `Model::proto_node` seeds it; for
/// an intrinsic prototype whose chain was not made yet, its declared
/// [[Prototype]]).
fn birth_links(m: &mut Model, t: Tok) -> Vec<Tok> {
    if let Some(v) = m.birth_protos.get(&t) {
        return v.clone();
    }
    match m.toks[t as usize] {
        TokKind::NativeProto(..) if !m.proto_node.contains_key(&t) => {
            declared_proto(m, t).ok().flatten().into_iter().collect()
        }
        _ => Vec::new(),
    }
}

/// Rule OPROTO (M1): the links above born link `q` (`chain_link`), up its
/// declared chain as `Model::proto_node` seeds it (`declared_proto`; a
/// prototype the realm declares none for reaches `Object.prototype`), to
/// `Object.prototype` or a null [[Prototype]]. The collapsed read at `q`
/// stands for the builtin members of all of them, as `ObjectProto` did
/// before the chain was exact; above `q` a lookup adds only what the
/// program stored on them.
pub(crate) fn born_links_above(m: &mut Model, q: Tok) -> Vec<Tok> {
    let op = m.tok(TokKind::ObjectProto);
    let mut out = Vec::new();
    let mut p = q;
    while p != op {
        let up = match declared_proto(m, p) {
            Ok(Some(u)) => u,
            Ok(None) => break,
            Err(()) => op,
        };
        if up == q || out.contains(&up) {
            break;
        }
        out.push(up);
        p = up;
    }
    out
}

/// Rule OPROTO (M1): the token a lookup of `t` reads at chain link `q`. A
/// builtin-made receiver's chain holds its exact intrinsic prototypes; its
/// own dispatch models their members (`function_method`, the family's
/// methods), and a member read there is its family's chain read
/// (`seed_family`): `ObjectProto` with `t` as origin, as before the chain
/// was exact. Any other link reads as itself.
pub(crate) fn chain_link(m: &mut Model, t: Tok, q: Tok) -> Tok {
    if matches!(m.toks[q as usize], TokKind::NativeProto(..))
        && (born_chain_link(m, t, q) || link_born_on_chain(m, t, q))
    {
        return m.tok(TokKind::ObjectProto);
    }
    q
}

/// Rule OPROTO (M1): is `q` a birth link (`born_chain_link`) of a link of
/// `t`'s chain (`Model::cp`, as the solve knows it): a class's parent class
/// object, a builtin function given as a prototype? Where the chain was
/// collapsed that position held `ObjectProto`, read with `t` as origin.
fn link_born_on_chain(m: &mut Model, t: Tok, q: Tok) -> bool {
    let Some(&cp) = m.cp_nodes.get(&t) else {
        return false;
    };
    let links = m.nodes[cp as usize].pts.to_sorted();
    links
        .into_iter()
        .any(|p| p != q && p != crate::model::TOP && born_chain_link(m, p, q))
}

pub(in crate::builtins) fn intrinsic_proto_seed(m: &mut Model, t: Tok) -> Option<Tok> {
    let (fam, what) = match &m.toks[t as usize] {
        TokKind::Func(f, _) if m.funcs[*f as usize].gen_step() => return None,
        // An async, generator or async-generator function is born with
        // another intrinsic prototype (`born_with_function_proto`).
        TokKind::Func(f, _) if !born_with_function_proto(m, *f) => return None,
        TokKind::Func(_, _) | TokKind::Bound(_) | TokKind::BuiltinFn(_) | TokKind::ClassObj(_) => {
            (Family::Function, None)
        }
        TokKind::Builtin(ns) => (members::ns_chain(*ns), None),
        TokKind::Obj(tm, _) => match &m.tmpls[*tm as usize].kind {
            TmplKind::Arr { .. } => (Family::Array, None),
            TmplKind::BObj { what, .. } => (members::bobj_family(what), Some(*what)),
            _ => return None,
        },
        _ => return None,
    };
    loads::family_proto_tok(m, fam, what)
}

/// The root target of `t` when it is a bound value, else `t`: the function
/// value whose [[Prototype]] BoundFunctionCreate gave it (ECMA-262 10.4.1.3
/// step 1: `target.[[GetPrototypeOf]]()`, through every bound target). The
/// chain of a bound value is its root's, past the root's own keys.
pub(crate) fn bound_root(m: &Model, t: Tok) -> Tok {
    match m.toks[t as usize] {
        TokKind::Bound(b) => m.bound_root[b as usize],
        _ => t,
    }
}

/// The builtin whose prototype object is the `ObjectProto` the chain of
/// `t` starts with (`proto_node` seeds it; `seed_family`'s kinds): an
/// array's `Array`, a site builtin object's own builtin, a function's
/// `Function` (a bound value's: its root target's); a typed array prototype's goes on to `%TypedArray%.prototype`,
/// which the one `TypedArray` prototype stands for. `None`: the chain's
/// prototypes are values or a class's, or `t` is no builtin receiver.
pub(crate) fn chain_ns(m: &Model, t: Tok) -> Option<BuiltinNs> {
    match &m.toks[t as usize] {
        TokKind::Bound(b) => chain_ns(m, m.bound_root[*b as usize]),
        TokKind::Obj(_, _) if m.virt_protos.contains_key(&t) => None,
        TokKind::Obj(tm, _) => match &m.tmpls[*tm as usize].kind {
            TmplKind::Arr { .. } => Some(BuiltinNs::Array),
            TmplKind::BObj {
                what: "TypedArray" | "Buffer",
                ..
            } => Some(BuiltinNs::TypedArray),
            TmplKind::BObj { what, .. } => ns_by_name(what),
            _ => None,
        },
        TokKind::Func(_, _) | TokKind::BuiltinFn(_) => Some(BuiltinNs::Function),
        TokKind::ClassObj(tm) => {
            let tm = &m.tmpls[*tm as usize];
            (tm.parent.is_none() && tm.parent_value.is_none()).then_some(BuiltinNs::Function)
        }
        TokKind::Builtin(ns) if members::ns_chain(*ns) == Family::Function => {
            Some(BuiltinNs::Function)
        }
        TokKind::NativeProto(_, ns)
            if matches!(
                ns,
                Some(BuiltinNs::TypedArray | BuiltinNs::TypedArrayKind(_))
            ) =>
        {
            Some(BuiltinNs::TypedArray)
        }
        _ => None,
    }
}

/// The token of builtin `ns`'s prototype object taken as a value: the
/// native prototype of its global (`native_proto`, resolved back through
/// `ns_by_name` and `loads::proto_family`), whose reads are that builtin's
/// described members. `None` for `Object.prototype`, which `ObjectProto`
/// is, and for a builtin whose prototype the model does not describe.
pub(crate) fn builtin_proto_tok(m: &mut Model, ns: BuiltinNs) -> Option<Tok> {
    match loads::proto_family(ns)? {
        (Family::Object, _, _) => None,
        (_, _, global) => Some(native_proto(m, global)),
    }
}
