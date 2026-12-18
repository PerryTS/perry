use super::*;

/// R9STORE1: may a named store of `key` (atom `a`) onto `t`, one object
/// literal allocation site (`TmplKind::Lit` or a literal-shape class),
/// be decided exactly as "adds or overwrites an own data property of the
/// object" (ECMA-262 13.15.2 PutValue, 10.1.9.2 OrdinarySet, 10.1.9.2
/// step 3.e CreateDataProperty / step 2.c the value of a writable own data
/// property)? The literal is born by OrdinaryObjectCreate(%Object.prototype%)
/// (13.2.5.5) with writable data properties (CreateDataPropertyOrThrow),
/// and its own accessors only from `get` / `set` entries. Own: no accessor
/// of the key and no accessor definition under it, no data definition of
/// the key (rule D2 marks no HARD), no computed store onto
/// it (a computed `__proto__` [[Set]] relinks it, B.3.1), never HARD (no
/// freeze / seal / preventExtensions, defineProperty, delete, relink or
/// Proxy target: E5-E9), not escaped (no unknown code holds it) and no
/// marker. Chain: exactly %Object.prototype% (a `__proto__: x` entry sets
/// another), which lacks the key (`__proto__` included: refused) and which
/// no program write or definition reaches under it. Each run of the site
/// is one object; the verdict holds for every run, under any branch.
pub(in crate::derive) fn literal_store(
    m: &Model,
    t: Tok,
    key: &str,
    a: Atom,
) -> Result<(), String> {
    let TokKind::Obj(tm, _) = m.toks[t as usize] else {
        return Err("not an object literal".into());
    };
    let literal = match &m.tmpls[tm as usize].kind {
        TmplKind::Lit { enum_image, .. } => !enum_image,
        TmplKind::Class { literal_shape, .. } => *literal_shape,
        _ => false,
    };
    if !literal || m.is_marker(t) || m.closed_marker(t) {
        return Err("not an object literal".into());
    }
    if m.is_private_atom(a) {
        return Err("a private name".into());
    }
    if m.is_escaped(t) {
        return Err("a known object unknown code may hold".into());
    }
    if m.hard.contains_key(&t) || m.super_relink.contains(&t) {
        return Err("a known object with a hard operation".into());
    }
    if m.accessors.contains_key(&(t, a)) || m.accessor_keys.get(&t).is_some_and(|k| k.contains(&a))
    {
        return Err("an accessor of the key on the known object".into());
    }
    // A key a data descriptor defines, at birth (BD-A, `birth_attrs`) or
    // later (rule D2, `defined_keys`: no HARD mark, key-scoped), may be
    // non-writable: 10.1.9.2 step 2.a returns false and PutValue throws in
    // strict code (6.2.5.6 step 3.h). Its attributes decide, not the
    // literal's birth.
    if m.birth_defined(tm, a) || m.defined_keys.get(&tm).is_some_and(|ks| ks.contains(&a)) {
        return Err("the key was defined by a data descriptor".into());
    }
    if m.field_any.get(&t).is_some_and(|&n| {
        let nd = &m.nodes[n as usize];
        nd.dropped() || !nd.pts.is_empty() || nd.prim != 0
    }) {
        return Err("a computed store onto the object".into());
    }
    // The chain: %Object.prototype%, directly (a `Lit`) or through the
    // literal-shape class's own prototype object, the lowering's stand-in
    // for the literal's [[Prototype]] link: one the program never writes,
    // defines on, relinks or hands to unknown code.
    let Some(&op) = m.tok_index.get(&TokKind::ObjectProto) else {
        return Err("no %Object.prototype%".into());
    };
    let protos = |h: Tok| {
        m.proto_node.get(&h).and_then(|&pn| {
            let nd = &m.nodes[pn as usize];
            (nd.prim == 0 && !nd.dropped()).then(|| nd.pts.to_sorted())
        })
    };
    let empty = |n: Option<&NodeId>| {
        n.is_none_or(|&n| {
            let nd = &m.nodes[n as usize];
            !nd.dropped() && nd.pts.is_empty() && nd.prim == 0
        })
    };
    let chain_ok = match protos(t).as_deref() {
        _ if crate::derive::absence::unmade_literal_proto(m, t) => true,
        Some([p]) if *p == op => true,
        Some([p]) => {
            m.toks[*p as usize] == TokKind::Proto(tm)
                && !m.is_marker(*p)
                && !m.is_escaped(*p)
                && !m.hard.contains_key(p)
                && !m.super_relink.contains(p)
                && empty(m.fields.get(&(*p, a)))
                && empty(m.field_any.get(p))
                && !m.accessors.contains_key(&(*p, a))
                && m.accessor_keys.get(p).is_none_or(|k| !k.contains(&a))
                && protos(*p).as_deref() == Some(&[op][..])
        }
        _ => false,
    };
    if !chain_ok {
        return Err("a prototype other than %Object.prototype%".into());
    }
    if !crate::builtins::object_proto_lacks(key) {
        return Err("the key is a builtin prototype member".into());
    }
    builtin_protos_unwritten(m, None, a)?;
    Ok(())
}

/// R9BIRTH4: may a named store of `key` (atom `a`) onto `t`, a class's
/// prototype object or class constructor, be decided exactly as "adds or
/// overwrites an own data property of `t`" (ECMA-262 10.1.9.2
/// OrdinarySetWithOwnDescriptor)? `t` is one object: its class is
/// evaluated once (`per_evaluation` classes mint one per evaluation).
/// Own: no accessor of the key (a class getter / setter, static or not);
/// an own data property of it is writable (methods and fields are created
/// writable, 10.2.8 / 7.3.6; only a definition makes one non-writable,
/// which marks the object HARD). A class constructor's own `prototype`,
/// `length` and `name` are non-writable (15.7.14, 10.2.9-10): they are
/// %Function.prototype% members by name, refused below. Chain: every
/// prototype a program class's prototype / constructor, with no accessor
/// of the key, not HARD, not escaped, not relinked, ending at
/// %Object.prototype% (a constructor: at %Function.prototype%, which
/// `ObjectProto` stands for too); the key is no member of the builtin
/// prototype the chain ends at (`__proto__`, Function's `caller` /
/// `arguments` accessors included), and no program write or definition
/// reaches a builtin prototype under it (`builtin_protos_unwritten`).
/// Extensible: `t` is never frozen, sealed or made non-extensible (E8),
/// defined on (E5, or an accessor key of a prototype), deleted from (E7),
/// relinked (E6) or a Proxy target (E9): any of those is HARD. Not
/// escaped: no unknown code holds it.
pub(in crate::derive) fn known_object_store(
    m: &Model,
    t: Tok,
    key: &str,
    a: Atom,
) -> Result<(), String> {
    let is_ctor = match m.toks[t as usize] {
        TokKind::ClassObj(tm) | TokKind::Proto(tm) => {
            if m.tmpls[tm as usize].per_evaluation {
                return Err("a class evaluated more than once".into());
            }
            matches!(m.toks[t as usize], TokKind::ClassObj(_))
        }
        _ => return Err("receiver is not a program class instance".into()),
    };
    if m.is_private_atom(a) {
        return Err("a private name".into());
    }
    let lacks = if is_ctor {
        crate::builtins::function_chain_lacks(key)
    } else {
        crate::builtins::object_proto_lacks(key)
    };
    if !lacks {
        return Err("the key is a builtin prototype member".into());
    }
    let mut seen: FxHashSet<Tok> = FxHashSet::default();
    let mut todo = vec![t];
    let mut ends = false;
    while let Some(h) = todo.pop() {
        if !seen.insert(h) {
            continue;
        }
        if h != t && !matches!(m.toks[h as usize], TokKind::Proto(_) | TokKind::ClassObj(_)) {
            return Err("a prototype from unmodeled code".into());
        }
        if m.is_marker(h) || m.is_escaped(h) {
            return Err("a known object unknown code may hold".into());
        }
        if m.hard.contains_key(&h) || m.super_relink.contains(&h) {
            return Err("a known object with a hard operation".into());
        }
        // A definition onto a prototype under a key it holds no method of
        // is an accessor key there (`Cons::DefineKey`), as a getter is.
        if m.accessors.contains_key(&(h, a))
            || m.accessor_keys.get(&h).is_some_and(|k| k.contains(&a))
        {
            return Err("an accessor of the key on the known object or its chain".into());
        }
        let Some(&pn) = m.proto_node.get(&h) else {
            return Err("an unknown prototype chain".into());
        };
        let nd = &m.nodes[pn as usize];
        if nd.prim != 0 || nd.pts.is_empty() {
            return Err("a chain that may end at null".into());
        }
        for p in nd.pts.to_sorted() {
            if p == TOP {
                return Err("a prototype from unmodeled code".into());
            }
            if m.collapsed_end(h, p) {
                ends = true;
            } else {
                todo.push(p);
            }
        }
    }
    if !ends {
        return Err("a chain that may not end at a builtin prototype".into());
    }
    builtin_protos_unwritten(m, None, a)?;
    Ok(())
}
