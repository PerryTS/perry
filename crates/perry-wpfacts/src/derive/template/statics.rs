use super::*;

/// FVA 3.4: the class object's own statics whose read is the one load of
/// the property the class's evaluation created. The class object reaches no
/// unknown code (which could write or delete them), carries no HARD
/// operation (defineProperty, delete), has no computed static member, and
/// the key is no accessor. A static method (or `prototype`) is its
/// declaration for the program's life: no store of the key on the class
/// object exists (`Model::class_writers`: an instance field of that name is
/// another object's property), so a call of it is the declaration's body.
/// A declared static field whose key no static method has is one load
/// whatever stores it later: they widen its value set, which every reader
/// already takes (the HIR stores the definition where the class is
/// evaluated, once or more for a nested class).
pub(in crate::derive) fn constant_statics(m: &Model, tm: TmplId) -> Vec<String> {
    // Rule C (DECISIONS 251): each evaluation is its own class object; the
    // template's statics are no one evaluation's.
    if m.tmpls[tm as usize].per_evaluation {
        return Vec::new();
    }
    let Some(&cobj) = m.tok_index.get(&TokKind::ClassObj(tm)) else {
        return Vec::new();
    };
    let holds = |n: NodeId| {
        let nd = &m.nodes[n as usize];
        !nd.pts.is_empty() || nd.prim != 0
    };
    if m.is_escaped(cobj)
        || m.hard.contains_key(&cobj)
        || m.field_any.get(&cobj).is_some_and(|&n| holds(n))
    {
        return Vec::new();
    }
    let accessors = m.accessor_keys.get(&cobj);
    let mut out: Vec<String> = Vec::new();
    for &a in m.field_keys.get(&cobj).into_iter().flatten() {
        if accessors.is_some_and(|ks| ks.contains(&a)) {
            continue;
        }
        if !m.fields.get(&(cobj, a)).is_some_and(|&n| holds(n)) {
            continue;
        }
        let stored = m
            .class_writers
            .get(&(tm, a))
            .is_some_and(|w| !w.ctor.is_empty() || !w.post.is_empty());
        // R9BIRTH7: a settled top-level `X.k = v` defines the own data
        // property before any code can read `X` (`gen::settled`), as a
        // class-body static field does.
        let settled = m
            .settled_static
            .get(&(tm, a))
            .is_some_and(|w| window_own(m, w) && store_creates(m, cobj, a, true));
        let field = m.static_fields.contains(&(tm, a));
        // A static call of a declared method runs the declared body, so a
        // static field or any store of the same key ends it: both replace the
        // method's property (15.7.14 defines the methods before the fields).
        let declared_method = m.tmpls[tm as usize].static_methods.contains(&a);
        let constant = if declared_method {
            !stored && !settled && !field
        } else {
            field || !stored || settled
        };
        if constant {
            out.push(m.atoms[a as usize].clone());
        }
    }
    out.sort();
    out.dedup();
    out
}

/// ECMA-262 15.7.14 ClassDefinitionEvaluation: the prototype object of a
/// class is created with each method of the class body (15.4.4
/// DefineMethodProperty) and `constructor` (MakeConstructor) as own,
/// writable, non-enumerable data properties, before any code can reach the
/// object. The prototype's own members whose read is one own data lookup
/// for the program's life: the prototype reaches no unknown code (which
/// could redefine or delete them), carries no HARD operation
/// (defineProperty, delete), takes no computed-key store and has no
/// computed member (either may name the key), and the key is no accessor.
/// A program store of the key is an ordinary [[Set]] on an own writable
/// data property (10.1.9.2 OrdinarySetWithOwnDescriptor): the key stays a
/// data property and the store's value joins the field node the read takes.
/// An object literal's layout is no class (decision 17); each evaluation of
/// a per-evaluation class is its own prototype (Rule C).
pub(in crate::derive) fn constant_proto_members(m: &Model, tm: TmplId) -> Vec<String> {
    let tpl = &m.tmpls[tm as usize];
    if tpl.per_evaluation
        || tpl.has_computed_members
        || !matches!(
            tpl.kind,
            TmplKind::Class {
                literal_shape: false,
                ..
            }
        )
    {
        return Vec::new();
    }
    let Some(&proto) = m.tok_index.get(&TokKind::Proto(tm)) else {
        return Vec::new();
    };
    let holds = |n: NodeId| {
        let nd = &m.nodes[n as usize];
        !nd.pts.is_empty() || nd.prim != 0
    };
    if m.is_escaped(proto)
        || m.hard.contains_key(&proto)
        || m.field_any.get(&proto).is_some_and(|&n| holds(n))
    {
        return Vec::new();
    }
    let accessors = m.accessor_keys.get(&proto);
    let mut out: Vec<String> = Vec::new();
    for &a in &tpl.proto_members {
        if tpl.accessor_keys.contains(&a) || accessors.is_some_and(|ks| m.accessor_key_in(ks, a)) {
            continue;
        }
        if m.fields.get(&(proto, a)).is_some_and(|&n| holds(n)) {
            out.push(m.atoms[a as usize].clone());
        }
    }
    // Rule 3 (`gen::proto_first`, RAYBOX3): a key that a static block opening
    // the class body stores on the prototype (`C.prototype.K = lit`). The
    // static elements run in ClassDefinitionEvaluation (15.7.14) before the
    // outer binding is initialized; the inner one is reachable only from code
    // of the class body, and none of it runs before the store (the scan
    // admits only earlier such stores and literal static fields). So the key
    // is an own data property of the prototype before any instance or any
    // other code can reach the prototype. It stays one while every writer of
    // the key on the prototype is such a store (`proto_writers`), no builtin
    // prototype is reshaped under the key, and the prototype checks above
    // hold (no escape, no HARD operation such as delete or defineProperty, no
    // computed-key store, no accessor): the solver's `proto_first_holds` at
    // its own link.
    if !m.reshaped_any {
        let mut firsts: Vec<Atom> = m
            .proto_first_keys
            .iter()
            .filter(|&&(c, _)| c == tm)
            .map(|&(_, a)| a)
            .collect();
        firsts.sort_unstable();
        for a in firsts {
            if m.reshaped_keys.contains(&a)
                || m.is_private_atom(a)
                || tpl.accessor_keys.contains(&a)
                || accessors.is_some_and(|ks| m.accessor_key_in(ks, a))
            {
                continue;
            }
            if only_proto_first_writers(m, tm, a)
                && m.fields.get(&(proto, a)).is_some_and(|&n| holds(n))
            {
                out.push(m.atoms[a as usize].clone());
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Rule 3: every writer of `a` on the prototype of `tm` is a static-block
/// store opening the class body (`gen::proto_first`).
pub(in crate::derive) fn only_proto_first_writers(m: &Model, tm: TmplId, a: Atom) -> bool {
    m.proto_writers.get(&(tm, a)).is_none_or(|w| {
        w.ctor.is_empty()
            && w.post
                .iter()
                .all(|&s| m.stores[s as usize].proto_first == Some(tm))
    })
}
