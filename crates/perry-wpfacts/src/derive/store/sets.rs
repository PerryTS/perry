use super::*;

/// R9STORE5: no builtin prototype holds an accessor or a non-writable
/// property under `key` that the description does not list: no program
/// write or definition reaches a builtin prototype under it
/// (`builtin_protos_unwritten`, `object_proto_unwritten`), no unknown code
/// beside an unseen module (`Model::unseen_builtin_writer`); not `__proto__` (the
/// `Object.prototype` accessor, B.2.2.1) and not a private name.
pub(in crate::derive) fn builtin_chain_plain(m: &Model, key: &str, a: Atom) -> bool {
    !m.unit_mode
        && !m.unseen_builtin_writer()
        && !m.is_private_atom(a)
        && key != "__proto__"
        && builtin_protos_unwritten(m, None, a).is_ok()
        && object_proto_unwritten(m, a)
}

/// R9STORE5 (i): a named store of `key` onto `t` adds or overwrites an own
/// data property with no user code: a builtin function value
/// (`builtins::builtin_value_sets`) or an Array (`exact_array`) under a key
/// that is no array index and not `length`: an Array's [[Set]] is
/// OrdinarySet and its [[DefineOwnProperty]] is OrdinaryDefineOwnProperty
/// for such a key (10.4.2.1 step 3; the chain `Array.prototype` /
/// `Object.prototype` has no setter for it, `builtin_chain_plain`; the
/// array still has that chain, `birth_proto_kept`), on an array never HARD,
/// escaped or relinked and with no own accessor.
pub(in crate::derive) fn builtin_store_sets(m: &Model, t: Tok, key: &str, a: Atom) -> bool {
    let array = || {
        exact_array(m, t)
            && key != "length"
            && !crate::builtins::members::is_index_name(key)
            && !m.is_escaped(t)
            && !m.hard.contains_key(&t)
            && !m.super_relink.contains(&t)
            && m.birth_proto_kept(t)
            && !m.accessors.contains_key(&(t, a))
            && m.accessor_keys.get(&t).is_none_or(|k| !k.contains(&a))
    };
    builtin_chain_plain(m, key, a) && (crate::builtins::builtin_value_sets(m, t, a) || array())
}

/// BIRTH1 rule GS: a named store of `key` (atom `a`) onto the global
/// object `t` (`globalThis.k = v`, `g["k"] = v` with `g` the global object)
/// where `key` is a program-owned global (`global_user_key`: neither the
/// realm's `%Global%` declarations nor `Object.prototype` list it) adds or
/// overwrites an own data property and runs no user code. The global
/// object is an ordinary extensible object (ECMA-262 19, 9.1.1.4); 10.1.9.2
/// OrdinarySetWithOwnDescriptor: its own `key`, if any, is a writable data
/// property, since only program stores make it (the solver models each as
/// the global's field, `solve/store.rs`, while `native_written` is false:
/// no store into ⊤ and no unknown writer names the key; in whole-program
/// mode an escaped global records no any-key write, owner decision
/// 2026-11-18, closed world 11-14) and no accessor, definition, freeze,
/// seal or preventExtensions reaches it (`accessors`, `accessor_keys`,
/// `hard`); else the chain `%Object.prototype%` lacks the key
/// and no program write or definition reaches a builtin prototype under it
/// (`object_proto_unwritten`, `builtin_protos_unwritten`), so step 2.e
/// CreateDataProperty creates it. Not `__proto__`, not a private name, no
/// interpreted code, not unit mode (another unit's writes are unseen).
/// A key the realm declares counts when it is a writable data global the
/// runtime cannot call (`declared_data_global`, owner decision 2026-11-19).
pub(in crate::derive) fn global_user_sets(m: &Model, t: Tok, key: &str, a: Atom) -> bool {
    let star = m.atom_index.get(crate::STAR_KEY).copied();
    crate::builtins::global_object(m, t)
        && !m.unit_mode
        && !m.interp_runs
        && !m.is_private_atom(a)
        && key != "__proto__"
        && if crate::builtins::global_user_key(m, key) {
            !crate::builtins::native_written(m, t, a)
        } else {
            // A declared key has no R1 field (`builtin_field`): the
            // program's own [[Set]] is recorded as a plain data write onto
            // the global object, the value `global_value_written` keeps in
            // the global's field. Every other writer still counts there
            // (unknown code through ⊤ once the global object reached it, a
            // write under any key, an accessor, a given prototype, the
            // realm replaced); a definition or an integrity operation
            // makes the global object hard (below).
            crate::builtins::declared_data_global(m, t, key)
                && !crate::builtins::global_value_written(m, t, a)
        }
        && !m.hard.contains_key(&t)
        && !m.super_relink.contains(&t)
        && !m.accessors.contains_key(&(t, a))
        && m.accessor_keys
            .get(&t)
            .is_none_or(|k| !k.iter().any(|&k| k == a || Some(k) == star))
        && object_proto_unwritten(m, a)
        && builtin_protos_unwritten(m, None, a).is_ok()
}

/// R9STORE6 item 3: `t.length = n`, `t` an Array exotic object
/// (`exact_array`), `n` a Number literal integer in 0 ..= 2^32 - 1
/// (`Access::Set::uint_value`). 10.1.9.2 OrdinarySet: `length` is an own
/// data property of every Array (10.4.2.2 ArrayCreate step 6), so step 2.d
/// calls the array's [[DefineOwnProperty]] (10.4.2.1 step 1) and
/// ArraySetLength (10.4.2.4): ToUint32(n) = ToNumber(n) (no RangeError, no
/// user code: a primitive); `length` stays writable and every element
/// configurable unless a definition or an integrity operation reaches the
/// array: `Object.defineProperty` / freeze / seal / preventExtensions mark
/// it HARD (E5 / E8), so step 17-19 deletes the elements >= n and sets the
/// length; nothing throws. Not escaped (unknown code could define), no own
/// accessor (none can exist on an Array's `length`).
pub(in crate::derive) fn array_length_sets(m: &Model, t: Tok, a: Atom) -> bool {
    exact_array(m, t)
        && !m.is_escaped(t)
        && !m.hard.contains_key(&t)
        && !m.accessors.contains_key(&(t, a))
        && m.accessor_keys.get(&t).is_none_or(|k| !k.contains(&a))
}

/// R9STORE4 rule A (CWN decision 2026-11-16): a named store of `key`
/// (atom `a`) onto `t`, an instance of a prefix-stable program class (the
/// caller's row: no hard operation on any instance (E5 defineProperty, E8
/// freeze / seal / preventExtensions, E9 Proxy), no escape, no native
/// parent, no defined key) whose chain `accessor_one` found free of an
/// accessor or a data property under the key, adds or overwrites an own
/// data property of `t` and runs no user code: ECMA-262 10.1.9.2
/// OrdinarySetWithOwnDescriptor: an own `key` is a writable data property
/// (only a definition makes one otherwise, refused above) and is set in
/// place (step 2.c-d); else the chain, program prototypes only ending at
/// %Object.prototype% which lacks the key and which no program write or
/// definition reaches under it (`chain_absent`), holds no property of the
/// key, so step 2.e CreateDataProperty creates it on the extensible `t`.
/// Not relinked (`__proto__` store, B.2.2.1.2) and not a private name.
/// With a nullish receiver beside it (rule N) the generic store the
/// verdict keeps throws the TypeError of 6.2.5.6 step 3.a.
pub(in crate::derive) fn instance_sets(m: &Model, t: Tok, key: &str, a: Atom) -> bool {
    matches!(m.toks[t as usize], TokKind::Obj(..))
        && !m.is_marker(t)
        && !m.is_private_atom(a)
        && !m.is_escaped(t)
        && !m.hard.contains_key(&t)
        && !m.super_relink.contains(&t)
        && !m.accessors.contains_key(&(t, a))
        && m.accessor_keys.get(&t).is_none_or(|k| !k.contains(&a))
        && chain_absent(m, t, key, a, false)
}

/// STORESTAB1 rule STORE-DEL: the template `tm` is out of prefix stability
/// only through HARD marks that store no value (`Model::hard_unseeded`: a
/// delete, ECMA-262 13.5.1.2 / 10.1.10 OrdinaryDelete, removes one own key
/// or none; a named data definition, rule D1, defines its one key as data):
/// no escape, no chain problem, no accessor defined on a layout key, and
/// every HARD token of the template unseeded. Neither mark installs an
/// accessor, writes the [[Prototype]] or makes the object non-extensible.
pub(in crate::derive) fn value_free_layout(m: &Model, tm: TmplId, tf: &TemplateFacts) -> bool {
    let ts = m.tmpl_toks(tm);
    tf.escape.is_none()
        && tf.chain.is_none()
        && ts.iter().any(|t| m.hard.contains_key(t))
        && ts
            .iter()
            .all(|t| !m.hard.contains_key(t) || m.hard_unseeded.contains(t))
        && ts.iter().all(|&t| accessor_exit(m, tm, t).is_none())
}

/// STORESTAB1 rule STORE-DEL: rule A ([`instance_sets`]) on a token of a
/// `value_free_layout` template. After any number of deletes and named data
/// definitions each key of `t` is an own data property or absent
/// (OWNABS1); one no definition made (`defined_keys`, `birth_attrs`) is
/// writable (only a definition makes it otherwise), so 10.1.9.2
/// OrdinarySetWithOwnDescriptor sets it in place (step 2.c-d) or, the chain
/// holding nothing under it (`chain_absent`), creates it on the extensible
/// `t` (step 2.e). No user code runs; no slot is claimed (a delete moves
/// later slots in the runtime's compacting lanes): codegen keeps the
/// generic store (`Verdict::KnownObjectStore`).
pub(in crate::derive) fn value_free_sets(
    m: &Model,
    tm: TmplId,
    t: Tok,
    key: &str,
    a: Atom,
) -> bool {
    matches!(m.toks[t as usize], TokKind::Obj(..))
        && !m.is_marker(t)
        && !m.is_private_atom(a)
        && !m.is_escaped(t)
        && m.writer_escape_why(t).is_none()
        && (!m.hard.contains_key(&t) || m.hard_unseeded.contains(&t))
        && !m.birth_defined(tm, a)
        && m.defined_keys.get(&tm).is_none_or(|ks| !ks.contains(&a))
        && !m.super_relink.contains(&t)
        && !m.accessors.contains_key(&(t, a))
        && m.accessor_keys.get(&t).is_none_or(|k| !k.contains(&a))
        && chain_absent(m, t, key, a, false)
}

/// R9STORE6 item 2: a named store of `key` (atom `a`) onto `t`, a program
/// class instance with the own conditions of [`instance_sets`], whose chain
/// holds the key as a DATA property of a program prototype (a class method:
/// DefineMethodProperty, ECMA-262 15.7.14 / 10.2.8, [[Writable]] true; or a
/// plain store onto the prototype). 10.1.9.2 OrdinarySetWithOwnDescriptor:
/// the walk (step 1.c, the parent's [[Set]]) stops at the first holder; its
/// descriptor is a writable data property (step 2.a passes: only a
/// definition makes one non-writable, and `Object.defineProperty` of a
/// member key marks the prototype HARD, `Cons::DefineKey` in solve/apply/define.rs; freeze /
/// seal too), so step 2.c-e sets the Receiver's own writable data
/// property or creates it on the extensible `t`. No user code runs. Each
/// prototype on the way: a program prototype with no accessor and no
/// accessor definition under the key, no computed store, not HARD, not
/// escaped, not relinked; a branch that holds no data property reaches
/// %Object.prototype%, which lacks the key and which no program write
/// reaches under it (as `chain_absent`).
pub(in crate::derive) fn proto_data_sets(m: &Model, t: Tok, key: &str, a: Atom) -> bool {
    let own = matches!(m.toks[t as usize], TokKind::Obj(..))
        && !m.is_marker(t)
        && !m.is_private_atom(a)
        && !m.is_escaped(t)
        && !m.hard.contains_key(&t)
        && !m.super_relink.contains(&t)
        && !m.accessors.contains_key(&(t, a))
        && m.accessor_keys.get(&t).is_none_or(|k| !k.contains(&a));
    let Some(&op) = m.tok_index.get(&TokKind::ObjectProto) else {
        return false;
    };
    if !own {
        return false;
    }
    let has = |n: Option<&NodeId>| {
        n.is_some_and(|&n| {
            let nd = &m.nodes[n as usize];
            nd.dropped() || !nd.pts.is_empty() || nd.prim != 0
        })
    };
    let (mut held, mut ends) = (false, false);
    let mut seen: FxHashSet<Tok> = FxHashSet::default();
    let mut todo = vec![t];
    while let Some(h) = todo.pop() {
        let Some(protos) = m.proto_node.get(&h).map(|&pn| &m.nodes[pn as usize]) else {
            return false;
        };
        if protos.prim != 0 || protos.dropped() || protos.pts.is_empty() {
            return false;
        }
        for p in protos.pts.to_sorted() {
            if !seen.insert(p) {
                continue;
            }
            if p == op || m.collapsed_end(h, p) {
                ends = true;
                continue;
            }
            let plain = matches!(m.toks[p as usize], TokKind::Proto(_))
                && !m.hard.contains_key(&p)
                && !m.is_escaped(p)
                && !m.super_relink.contains(&p)
                && !m.accessors.contains_key(&(p, a))
                && m.accessor_keys.get(&p).is_none_or(|k| !k.contains(&a))
                && !has(m.field_any.get(&p));
            if !plain {
                return false;
            }
            if has(m.fields.get(&(p, a))) {
                held = true;
            } else {
                todo.push(p);
            }
        }
    }
    held && (!ends
        || (crate::builtins::object_proto_lacks(key)
            && builtin_protos_unwritten(m, None, a).is_ok()))
}
