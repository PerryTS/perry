//! Member presence: whether a builtin value holds, lacks or replaced a
//! member, from its declaration and the stores into it.

use crate::builtins::*;

/// SITEB1: key `a` read off the global object `t` (`globalThis`, or the
/// HIR's global sentinel a bare global name is read off: 9.1.1.4.6
/// GetBindingValue of the global environment's object record, [[Get]] of
/// the global object) is an own data property the realm gives the global
/// object (`%Global%`'s declared own keys, ECMA-262 19.1-19.4: `Math`,
/// `Map`, `console`, ...; not an accessor such as `localStorage`), and no
/// write the solve sees reached the key on any global-object token or on ⊤:
/// every [[Set]] (`globalThis.N = v`, a sloppy or strict `N = v`, a computed
/// store whose key may be `N`), [[DefineOwnProperty]], [[Delete]] and a
/// global object handed to unknown code record one in `native_writes`
/// (as `derive::namespace_callee`'s "global binding not replaced"), and
/// no program store left a value in a global-object field under the key or
/// under any key. Then
/// 10.1.8.1 OrdinaryGet finds that own property, the realm's value. No
/// namespace object is a lock holder, so an unseen module, which may write
/// any global, refuses. Interpreted code writes no realm-declared global
/// (owner rule 2026-11-29, `PROGRAM_GLOBAL_KEY`). Whole-program solves only.
pub(crate) fn global_declared_unwritten(m: &Model, t: Tok, a: Atom) -> bool {
    use perry_hir::realm_manifest::RealmOwnValue;
    if m.unit_mode || m.unseen_module_runs || m.is_private_atom(a) || !global_object(m, t) {
        return false;
    }
    let name = m.atoms[a as usize].as_str();
    let data = members::realm_entry("%Global%").is_some_and(|e| {
        e.own.iter().any(|p| {
            !p.symbol && p.key == name && !matches!(p.value, RealmOwnValue::Accessor { .. })
        })
    });
    let written = |w: Tok| {
        m.native_writes.contains_key(&(w, None)) || m.native_writes.contains_key(&(w, Some(a)))
    };
    // A program store onto the global object (a named store, a computed
    // one whose key may be `a`) puts its value in the global's field, not
    // in `native_writes` (`native_protocol::written_by`, `stored_key`).
    let empty = |n: Option<&NodeId>| {
        n.is_none_or(|&n| {
            let nd = &m.nodes[n as usize];
            !nd.dropped() && nd.pts.is_empty() && nd.prim == 0
        })
    };
    let stored = [BuiltinNs::GlobalThis, BuiltinNs::Other]
        .into_iter()
        .any(|ns| {
            m.tok_index
                .get(&TokKind::Builtin(ns))
                .is_some_and(|&g| !empty(m.fields.get(&(g, a))) || !empty(m.field_any.get(&g)))
        });
    // A program store onto the global object under a String key the solve
    // cannot name (`globalThis[k] = v`, a computed-key define) takes the
    // global's any-key field of its key shape (`global_any_field`), which a
    // read of binding `a` takes when the shape can spell `a`
    // (`global_any_read`): the same test makes it a write of `a`. A
    // Number-key store (an index property, 7.1.19) shares the shape-0
    // field here; under W10-IDX it has its own field (`global_num_field`),
    // which no realm-declared name reads, so the test stays the same.
    let any_stored = m
        .global_any_fields
        .iter()
        .any(|&(s, f)| m.key_may_name_str(Key::Any(s), name) && !empty(Some(&f)));
    data && !stored
        && !any_stored
        && !written(TOP)
        && !m
            .native_writes
            .keys()
            .any(|&(w, k)| w != TOP && global_object(m, w) && k.is_none_or(|k| k == a))
}

/// R-GLOBAL-ACCESSOR-READ: key `a` read off the global object `t` (as
/// `global_declared_unwritten`) is an own ACCESSOR property the realm gives
/// the global object (`%Global%`: `performance`, `navigator`,
/// `localStorage`, ...) whose getter the runtime declares (`<name>.<get>`
/// with effects, the getter `loads::declared_global_getter` runs), and no
/// [[DefineOwnProperty]] or [[Delete]] the solve sees replaced it: none
/// under the key or under any key on a global-object token or through ⊤
/// (`native_writes`), and no definition under a String key the solve
/// cannot name (it takes the global's any-key field, `global_any_field`,
/// as a computed [[Set]] does; both refuse). A named program [[Set]] does
/// not disqualify (its entry stays `NativeWrite::sets_only`; a definition
/// under the key clears it): with a setter it calls the setter (10.1.9.2
/// OrdinarySetWithOwnDescriptor steps 3-7) and the accessor stays; with
/// none it fails and writes nothing (step 7.b). Then [[Get]] (10.1.8.1
/// OrdinaryGet) calls the realm's getter with the global object as
/// `this`: codegen's guarded getter arm (`layout_read::begin_global_accessor`).
/// An unseen module may define any global: refused. Whole-program solves only.
pub(crate) fn global_declared_accessor_unreplaced(m: &Model, t: Tok, a: Atom) -> bool {
    use perry_hir::realm_manifest::RealmOwnValue;
    if m.unit_mode || m.unseen_module_runs || m.is_private_atom(a) || !global_object(m, t) {
        return false;
    }
    let name = m.atoms[a as usize].as_str();
    // The getter the realm's own property names (`performance.<get>`):
    // a declaration with effects (what a call of it does), as the read's
    // value takes it.
    let getter = members::realm_entry("%Global%").is_some_and(|e| {
        e.own.iter().any(|p| {
            !p.symbol
                && p.key == name
                && matches!(p.value, RealmOwnValue::Accessor { get: Some(g), .. }
                    if members::realm_entry(g).is_some_and(|g| !g.effects.is_empty()))
        })
    });
    if !getter {
        return false;
    }
    let empty = |n: NodeId| {
        let nd = &m.nodes[n as usize];
        nd.dropped() || (nd.pts.is_empty() && nd.prim == 0)
    };
    let any_stored = m
        .global_any_fields
        .iter()
        .any(|&(s, f)| m.key_may_name_str(Key::Any(s), name) && !empty(f));
    !any_stored
        && !m.native_writes.iter().any(|(&(w, k), nw)| {
            (w == TOP || global_object(m, w))
                && k.is_none_or(|k| k == a)
                && !(k == Some(a) && nw.sets_only)
        })
}

/// R9READ9: named key `a` is absent on builtin function value `t` and its
/// whole chain: a described language constructor or namespace
/// (`members::ns_member`: neither its own statics nor its chain,
/// `Function.prototype` / `Object.prototype`, list the key), or a builtin
/// method value (its own `length` and `name`, 10.3.4 CreateBuiltinFunction;
/// no `prototype`; its chain `Function.prototype` then `Object.prototype`,
/// `members::member(Function, _)`). No accessor and no write the solve sees
/// reached the key on `t` (its own field values; `native_written`: a
/// named or computed store, a write through ⊤). The caller adds the chain's own writes
/// (`builtin_protos_unwritten`, `object_proto_unwritten`). Unknown code
/// holding the realm or interpreted code may add the key: refused.
/// 10.1.8.1 OrdinaryGet: `undefined`. Whole-program solves only.
pub(crate) fn builtin_value_absent(m: &Model, t: Tok, a: Atom) -> bool {
    if m.unit_mode || m.unseen_builtin_writer() || m.is_private_atom(a) {
        return false;
    }
    let name = m.atoms[a as usize].as_str();
    let absent = builtin_described_absent(m, t, name);
    // The solve's own value of the key on `t`: a store onto the function
    // object itself (a named store, a computed one, `__proto__`).
    absent && m.native_property(t, name).is_none() && builtin_value_untouched(m, t, a)
}

/// R9READ10: is `a` the own `length` of the builtin function value `t` (a
/// builtin constructor or namespace whose described chain is a function's,
/// or a builtin method value), untouched by the program? Every builtin
/// function has an own `length` data property, a Number (20.2.4.1, 10.2.9
/// SetFunctionLength: { [[Writable]]: false, [[Enumerable]]: false,
/// [[Configurable]]: true }). Being configurable, `delete` and
/// `Object.defineProperty` may remove or replace it: either marks the token
/// hard (E7Delete / E5DefineProperty), an accessor lands in its accessor
/// keys. A plain store cannot change it (10.1.9.2 OrdinarySet step 2.a:
/// non-writable: false; PutValue throws in strict code): the model still
/// refuses any store that reaches the key on the token. Unknown code
/// holding the realm and interpreted code refuse.
pub(crate) fn builtin_fn_own_length(m: &Model, t: Tok, a: Atom) -> bool {
    if m.unit_mode || m.unseen_builtin_writer() || m.is_private_atom(a) {
        return false;
    }
    let name = m.atoms[a as usize].as_str();
    if name != "length" {
        return false;
    }
    let present = match &m.toks[t as usize] {
        TokKind::Builtin(ns) => {
            !members::is_host(*ns)
                && matches!(
                    members::ns_member(*ns, name),
                    Some(Some(Mem::Prim(p))) if p == crate::model::prim::NUM
                )
        }
        TokKind::BuiltinFn(Native::Member { .. }) => matches!(
            members::member(Family::Function, name),
            Some(Mem::Prim(p)) if p == crate::model::prim::NUM
        ),
        _ => false,
    };
    // The realm declaration of the own `length` (`native_property`) is that
    // same property: it does not refuse here.
    present && builtin_value_untouched(m, t, a)
}

/// R9READ11: is `a` a method of `Function.prototype` (`call`, `apply`,
/// `bind`, ...: `members::member(Function, a)` a builtin function) that
/// the builtin method value `t` reads off its chain, untouched by the
/// program? A builtin method value is a builtin function object whose
/// [[Prototype]] is %Function.prototype% (10.3.4 CreateBuiltinFunction
/// step 6) with only `length` and `name` own (10.2.9, 10.2.8): no own
/// `call`; no store, accessor, escape or hard operation reached the key on
/// `t` (`builtin_value_untouched`). The caller adds that no builtin
/// prototype is written under `a`. Unknown code holding the realm and
/// interpreted code refuse.
pub(crate) fn builtin_fn_proto_method(m: &Model, t: Tok, a: Atom) -> bool {
    if m.unit_mode || m.unseen_builtin_writer() || m.is_private_atom(a) {
        return false;
    }
    let name = m.atoms[a as usize].as_str();
    matches!(
        m.toks[t as usize],
        TokKind::BuiltinFn(Native::Member { .. })
    ) && matches!(members::member(Family::Function, name), Some(Mem::Fn))
        && builtin_value_untouched(m, t, a)
}

/// FNPROTO1: the key `a` a program function value reads off its chain.
/// A program function `t` (`Func`: a function declaration, expression,
/// arrow or method body) born with %Function.prototype% as its
/// [[Prototype]] (`born_with_function_proto`: no generator or async
/// function, whose prototype is another intrinsic, 27.3.3, 27.7.3; 10.2.3
/// OrdinaryFunctionCreate step 1) is an ordinary function object with own
/// `length` and `name` (10.2.9,
/// 10.2.8) and, for a constructor, `prototype` (10.2.5 MakeConstructor):
/// every other own key is one the program stores, which the solve holds.
/// A bound function `t` (`Bound`) has own `length` and `name` (20.2.3.2)
/// and its root target's [[Prototype]] (10.4.1.3 BoundFunctionCreate step
/// 2): the root must be a program function whose prototype no operation
/// changed. `Some(true)`: `a` names a method of that chain (`call`,
/// `apply`, `bind`, `toString`, ...: `members::member(Function, a)` a
/// builtin function); `Some(false)`: the chain lacks `a` and so does `t`
/// (10.1.8.1 OrdinaryGet: `undefined`). No store, accessor, escape or hard
/// operation reached `a` on `t` (`builtin_value_untouched`). The caller
/// adds that no builtin prototype is written under `a`. `None`: undecided
/// (an own key, a touched value, unknown code holding the realm,
/// interpreted code).
pub(crate) fn program_fn_chain_member(m: &Model, t: Tok, a: Atom) -> Option<bool> {
    if m.unit_mode || m.unseen_builtin_writer() || m.is_private_atom(a) {
        return None;
    }
    let root = bound_root(m, t);
    if !matches!(m.toks[root as usize], TokKind::Func(f, _) if born_with_function_proto(m, f))
        || !matches!(m.toks[t as usize], TokKind::Func(..) | TokKind::Bound(_))
    {
        return None;
    }
    let name = m.atoms[a as usize].as_str();
    if matches!(name, "length" | "name" | "prototype") {
        return None;
    }
    let root_chain_kept = root == t
        || (!m.super_relink.contains(&root) && !m.is_escaped(root) && !m.hard.contains_key(&root));
    if !root_chain_kept || !builtin_value_untouched(m, t, a) {
        return None;
    }
    match members::member(Family::Function, name) {
        Some(Mem::Fn) => Some(true),
        None => Some(false),
        Some(_) => None,
    }
}

/// FLOOR5A: does the [[Get]] of key `a` on the function value `t` read the
/// realm method `%Object.prototype%` holds, with nothing on the way able to
/// hold `a`? A function object (a program function of any body kind, a
/// bound function, a class object, a builtin method value) is an ordinary
/// object whose own keys are `length`, `name`, `prototype` and what the
/// program stores (10.2.9, 10.2.8, 10.2.5; 10.3.4 for a builtin, 10.4.1.3
/// for a bound one). Its [[Prototype]] is the intrinsic prototype of its
/// kind (10.2.3 OrdinaryFunctionCreate step 1: %Function.prototype%,
/// %AsyncFunction.prototype%, %GeneratorFunction.prototype%,
/// %AsyncGeneratorFunction.prototype%); a bound function's is its root
/// target's (10.4.1.3 step 2), a class's is its parent class or
/// %Function.prototype% (15.7.14 ClassDefinitionEvaluation step 8). The
/// realm's declared chain from that intrinsic prototype finds `a` first on
/// `Object.prototype` (`realm_chain_find`), which holds it as a method
/// (`object_proto_method`). No store, accessor, escape, hard operation or
/// relink reached `a` on `t` or on a class of its parent chain
/// (`builtin_value_untouched`; no static method `a`, no per-evaluation
/// class). OrdinaryGet (10.1.8.1) then climbs to `%Object.prototype%` and
/// reads the realm's method. The caller adds that no builtin prototype is
/// written under `a` (`object_proto_unwritten`, `builtin_protos_unwritten`).
/// Unknown code holding the realm and interpreted code refuse.
pub(crate) fn fn_object_proto_member(m: &Model, t: Tok, a: Atom) -> bool {
    if m.unit_mode || m.unseen_builtin_writer() || m.is_private_atom(a) {
        return false;
    }
    let name = m.atoms[a as usize].as_str();
    if !members::object_proto_method(name) || matches!(name, "length" | "name" | "prototype") {
        return false;
    }
    fn_chain_lacks(m, t, a, name, &mut Vec::new())
}

/// [`fn_object_proto_member`] on the function value `t` and the class
/// objects of its parent chain (`seen`: the classes already walked).
fn fn_chain_lacks(m: &Model, t: Tok, a: Atom, name: &str, seen: &mut Vec<Tok>) -> bool {
    use perry_hir::fn_proto::FnProtoKind as K;
    if !builtin_value_untouched(m, t, a) {
        return false;
    }
    let kind = match &m.toks[t as usize] {
        TokKind::Func(..) | TokKind::Bound(_) => {
            let root = bound_root(m, t);
            let TokKind::Func(f, _) = m.toks[root as usize] else {
                return false;
            };
            let fi = &m.funcs[f as usize];
            let root_chain_kept = root == t
                || (!m.super_relink.contains(&root)
                    && !m.is_escaped(root)
                    && !m.hard.contains_key(&root));
            match fi.proto {
                Some(kind) if !fi.gen_step() && root_chain_kept => kind,
                _ => return false,
            }
        }
        TokKind::BuiltinFn(Native::Member { .. }) if m.native_property(t, name).is_none() => {
            K::Function
        }
        TokKind::ClassObj(tm) => {
            let tmpl = &m.tmpls[*tm as usize];
            if tmpl.per_evaluation || tmpl.static_methods.contains(&a) {
                return false;
            }
            // Its [[Prototype]]: the parent class, or %Function.prototype%
            // for a class without heritage (`proto_node` seeds its token).
            let Some(protos) = m.proto_node.get(&t).map(|&pn| &m.nodes[pn as usize]) else {
                return false;
            };
            if protos.prim != 0 || protos.pts.is_empty() {
                return false;
            }
            for p in protos.pts.to_sorted() {
                let lacks = match &m.toks[p as usize] {
                    TokKind::NativeProto(n, _) => n == "Function",
                    TokKind::ClassObj(_) if seen.contains(&p) => true,
                    TokKind::ClassObj(_) => {
                        seen.push(p);
                        fn_chain_lacks(m, p, a, name, seen)
                    }
                    // A built-in constructor parent (`extends Array`): its
                    // described statics and constructor chain end at
                    // %Function.prototype% without the key, and the program
                    // never touched the key on it.
                    TokKind::Builtin(ns) => {
                        members::ns_ctor_lacks(*ns, name) && builtin_value_untouched(m, p, a)
                    }
                    _ => false,
                };
                if !lacks {
                    return false;
                }
            }
            K::Function
        }
        _ => return false,
    };
    let start = match kind {
        K::Function => "Function.prototype",
        K::Async => "%AsyncFunctionPrototype%",
        K::Generator => "%GeneratorFunctionPrototype%",
        K::AsyncGenerator => "%AsyncGeneratorFunctionPrototype%",
    };
    members::realm_entry(start).is_some_and(|e| {
        matches!(members::realm_chain_find(e, name),
            members::RealmFind::Own(_, holder) if holder.name == "Object.prototype")
    })
}

/// No store, accessor, `__proto__` store, escape or hard operation reaches
/// key `a` on the builtin function value `t` in the solve.
fn builtin_value_untouched(m: &Model, t: Tok, a: Atom) -> bool {
    let holds_nothing = |n: Option<&NodeId>| {
        n.is_none_or(|&n| {
            let nd = &m.nodes[n as usize];
            !nd.dropped() && nd.pts.is_empty() && nd.prim == 0
        })
    };
    holds_nothing(m.fields.get(&(t, a)))
        && holds_nothing(m.field_any.get(&t))
        && !m.super_relink.contains(&t)
        && m.accessor_keys.get(&t).is_none_or(|k| !k.contains(&a))
        && !m.is_escaped(t)
        && !m.hard.contains_key(&t)
        && !native_written(m, t, a)
}

/// The intrinsic description of builtin function value `t` lists no
/// property `name`, own or on its chain (`builtin_value_absent`).
fn builtin_described_absent(m: &Model, t: Tok, name: &str) -> bool {
    match &m.toks[t as usize] {
        TokKind::Builtin(ns) => {
            !members::is_host(*ns) && matches!(members::ns_member(*ns, name), Some(None))
        }
        TokKind::BuiltinFn(Native::Member { .. }) => {
            name != "prototype" && members::member(Family::Function, name).is_none()
        }
        _ => false,
    }
}

/// R9STORE5 (i): a named store of key `a` onto builtin function value `t`
/// adds or overwrites an own data property of `t` and runs no user code.
/// The description lists `a` neither as an own property of `t` (so not the
/// non-writable `length` / `name`, 10.3.4) nor on its chain
/// (`Function.prototype` / `Object.prototype`: not the `caller` /
/// `arguments` %ThrowTypeError% accessors, 10.2.4); no accessor, definition,
/// delete or unknown writer reached `a` on `t` (a program store makes a
/// writable data property, so it may), `t` is never HARD (freeze, seal,
/// preventExtensions, defineProperty), never escaped and never relinked.
/// ECMA-262 10.1.9.2 step 2.c-e: an own writable data property is set in
/// place, else CreateDataProperty on the extensible `t` (10.3.4). The caller
/// checks the builtin prototypes' writes under `a` (`builtin_chain_plain`).
pub(crate) fn builtin_value_sets(m: &Model, t: Tok, a: Atom) -> bool {
    let name = m.atoms[a as usize].as_str();
    builtin_described_absent(m, t, name)
        && m.native_property(t, name).is_none()
        && !m.super_relink.contains(&t)
        && !m.accessors.contains_key(&(t, a))
        && m.accessor_keys.get(&t).is_none_or(|k| !k.contains(&a))
        && !m.is_escaped(t)
        && !m.hard.contains_key(&t)
        && !native_nonplain_written(m, t, a)
}
