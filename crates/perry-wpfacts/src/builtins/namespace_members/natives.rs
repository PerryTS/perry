//! Namespace natives: which runtime function a namespace or host member
//! stands for, and whether a store replaced it.

use crate::builtins::*;

/// Constructibility is the realm declaration's object shape, independent
/// of whether this solver has a specialized constructor call model.
pub(crate) fn native_constructible(m: &Model, t: Tok) -> bool {
    m.native_coordinates(t).is_some_and(|c| c.constructible)
}

/// Does builtin namespace object `t` hold `a` as an own property
/// (ECMA-262 10.1.8.1 OrdinaryGet: a lookup ends at it, its prototype is
/// not read)? A static the realm declares on the object itself
/// (`native_property`, data or accessor) or the namespace's own static
/// table (`Promise.all`, 27.2.4.1), not its chain's member. A store that
/// may replace or delete it is the namespace's own written key
/// (`native_written` of `t`), which `ns_load` replays. The global object
/// is not one: its own keys are the program's globals (`global_value_written`).
pub(crate) fn namespace_owns(m: &Model, t: Tok, a: Atom) -> bool {
    let TokKind::Builtin(ns) = m.toks[t as usize] else {
        return false;
    };
    if m.unit_mode || global_object(m, t) {
        return false;
    }
    let name = m.atoms[a as usize].as_str();
    (m.native_property(t, name).is_some() || members::ns_own_member(ns, name))
        && !namespace_inherits(m, t, ns, name)
}

/// Does constructor namespace 't' find 'name' past itself: its
/// [[Prototype]] is another builtin constructor ('ns_parent': 'Error' for
/// 'TypeError', '%TypedArray%' for 'Uint8Array') and 't' does not own the
/// key, so OrdinaryGet (ECMA-262 10.1.8.1 step 2) asks that parent, an
/// ordinary object the program may store onto, define on, delete from or
/// give another prototype? Not own: the namespace's own statics do not
/// list it, and what its declared shape names under it is the function its
/// parent holds under the same key ('TypeError.captureStackTrace' is
/// 'Error.captureStackTrace') or only its chain's end describes it
/// ('TypeError.apply': '%Function.prototype%', past 'Error'). Such a read
/// is the chain walk's: neither present at 't' nor ended there.
pub(crate) fn namespace_inherits(m: &Model, t: Tok, ns: BuiltinNs, name: &str) -> bool {
    let Some(parent) = ns_parent(ns) else {
        return false;
    };
    if m.nsinherit_sabotage || members::ns_own_member(ns, name) {
        return false;
    }
    match m.native_property(t, name) {
        Some(p) => {
            p.native.is_some()
                && m.namespace_property(parent, name).and_then(|q| q.native) == p.native
        }
        None => true,
    }
}

/// Read the function reference from this receiver's declared property shape.
pub(crate) fn namespace_native(m: &Model, t: Tok, ns: BuiltinNs, name: &str) -> Option<Native> {
    if let Some(identity) = m.native_property(t, name).and_then(|p| p.native) {
        return Some(Native::Member {
            identity,
            holder: None,
        });
    }
    matches!(members::ns_member(ns, name), Some(Some(Mem::Fn)))
        .then(|| member_native(m, members::ns_chain(ns), None, name))
        .flatten()
}

/// REALM-PRESENT: is key `a` of builtin object `t` a property the realm
/// creates (ECMA-262 9.1.1.4, 19.1-19.4: the global object's own
/// properties, its constructors and namespaces; 21.3.2 and the like: a
/// namespace's or constructor's own function properties), whose read
/// `tok_load` answers with the realm's value, and with every primitive and
/// ⊤ once a write or delete may reach the key? Then the read is never
/// `undefined` by absence. The unknown-code half is the model's write
/// record: for a global, `global_value_written` (`native_protocol::
/// written_by`: an unmodeled writer, an accessor, a write under any key,
/// the global object in ⊤) with its replay `NativeMiss::Global`
/// (`loads::declared_global_load`), and a program store is in the
/// global's field, which the read takes; for a namespace member,
/// `opaque_written` (`native_written`) with its replay `NativeMiss::Load`
/// (`loads::ns_load`). A unit sees no other unit's writes
/// (`declared_global_load` tracks none in unit mode): never there.
pub(crate) fn declared_present(m: &Model, t: Tok, a: Atom) -> bool {
    if m.unit_mode {
        return false;
    }
    let n = m.atoms[a as usize].as_str();
    match m.toks[t as usize] {
        TokKind::Builtin(BuiltinNs::Other) => ns_by_name(n).is_some(),
        TokKind::Builtin(BuiltinNs::GlobalThis) => {
            !global_user_key(m, n) && ns_by_name(n).is_some()
        }
        TokKind::Builtin(
            BuiltinNs::Require
            | BuiltinNs::Process
            | BuiltinNs::Module(_)
            | BuiltinNs::ObjectProtoMethod
            | BuiltinNs::ObjectProtoOwn(_),
        ) => false,
        // A constructor's own `prototype` (20.1.2.19 `Object.prototype` and
        // the like: { [[Writable]]: false, [[Configurable]]: false }): no
        // store replaces it, no delete removes it, and `tok_load` answers
        // it with the realm's prototype object (`builtin_proto_value`).
        TokKind::Builtin(ns) if n == "prototype" => {
            matches!(members::ns_member(ns, n), Some(Some(Mem::Proto)))
                && members::ns_own_member(ns, n)
        }
        TokKind::Builtin(ns) => {
            !n.starts_with("@@")
                && n != "prototype"
                && n != "constructor"
                && namespace_native(m, t, ns, n).is_some()
                && !namespace_receiver_getter(m, t, n)
                // Found on a parent constructor or past it: not this
                // object's own property (`namespace_inherits`).
                && !namespace_inherits(m, t, ns, n)
        }
        // BUFCALL: a realm function's own declared function property (the
        // declaration `<identity>.<key>`: `Buffer.from`, `URL.canParse`),
        // which `native_own_load` answers. Its shape also lists what its
        // chain holds (`Uint8Array.fromBase64` under `Buffer`, `Function`
        // under `constructor`): not own, and not present here. An own one
        // ends the lookup (ECMA-262 10.1.8.1 OrdinaryGet): never
        // `undefined`, never the chain's member of the same name
        // (`%TypedArray%.from` under `Buffer.from`).
        TokKind::BuiltinFn(Native::Member { identity, .. }) => {
            !n.starts_with("@@")
                && n != "prototype"
                && n != "constructor"
                && m.native_property(t, n)
                    .and_then(|p| p.native)
                    .is_some_and(|v| {
                        v.strip_prefix(identity).and_then(|r| r.strip_prefix('.')) == Some(n)
                    })
        }
        _ => false,
    }
}

/// Native `t` constructs with its `this`: `%TypedArray%.from` / `.of`
/// (ECMA-262 23.2.2.1, 23.2.2.2), which throw a TypeError first when `this`
/// is no constructor (step 2).
pub(crate) fn constructs_this(m: &Model, t: Tok) -> bool {
    matches!(
        m.native_coordinates(t).and_then(|c| c.namespace),
        Some((
            BuiltinNs::TypedArray | BuiltinNs::TypedArrayKind(_),
            "from" | "of"
        ))
    )
}

/// The function value carries its canonical namespace call coordinates.
/// It runs on the receiver token `this_tok` the call is made for (a method
/// call binds one per receiver value), else on the call's own `this`: what
/// the namespace's model does to its receiver is decided per token, as for
/// a call by name on that token (`own_method`). A bare `fetch(u)` is made
/// on the unresolved-global sentinel, the namespace's own object, which
/// the native gives to no one (`unknown_method_proto`'s `own`).
pub(crate) fn native_namespace_call(
    m: &mut Model,
    t: Tok,
    call: CallId,
    this_tok: Option<Tok>,
) -> bool {
    if m.unit_mode {
        return false;
    }
    let Some((ns, name)) = m.native_coordinates(t).and_then(|c| c.namespace) else {
        return false;
    };
    if m.bind_done
        .insert((call, t, this_tok.unwrap_or(u32::MAX - 6)))
    {
        // R-NATIVE-EXACT: `%TypedArray%.from` / `.of` construct with their
        // `this` (ECMA-262 23.2.2.1, 23.2.2.2). A receiver node
        // (`from.call(C, ..)`) runs them once per value that reaches it
        // (`Cons::NativeThis`), as a method call does; a primitive is no
        // constructor (step 2 throws).
        if let (None, ThisArg::Node(n)) = (this_tok, m.calls[call as usize].this.clone()) {
            if constructs_this(m, t) {
                m.diagnostic_callee(call, t);
                m.cons(n, Cons::NativeThis { call, f: t });
                return true;
            }
        }
        m.diagnostic_callee(call, t);
        let prev = std::mem::replace(&mut m.cur_this, this_tok);
        m.with_native(call, |m, call| {
            ns_method_inner(m, ns, Some(name), call, true)
        });
        m.cur_this = prev;
    }
    true
}

/// The host object a member access on a token of `ns` under `name` reads:
/// a member of `console` or a stdio stream the host owns, and `console` for
/// a call of one of its own methods on the global sentinel (`console.log(x)`
/// lowers to a call on `GlobalGet(0)`; the console lowering takes the names
/// `perry_hir::method_call::console_method_name` accepts). A key the host's
/// description places on its chain (`console.toString`, `Object.prototype`'s)
/// or declares absent (`console[Symbol.toPrimitive]`) is no host member: it
/// reads as on any described namespace. A stream key its description does
/// not list may be on its undeclared TTY layout: the host's.
pub(crate) fn host_of(ns: BuiltinNs, name: &str, call: bool) -> Option<BuiltinNs> {
    match ns {
        BuiltinNs::Other
            if call
                && perry_hir::method_call::console_method_name(name)
                && members::ns_own_fn(BuiltinNs::Console, name)
                && !crate::host::effects::console_sentinel(name) =>
        {
            Some(BuiltinNs::Console)
        }
        ns if members::is_host(ns)
            && (members::ns_own_member(ns, name) || members::ns_member(ns, name).is_none()) =>
        {
            Some(ns)
        }
        _ => None,
    }
}

/// DECISIONS 255 store funnel on a host object: may the program (or code
/// holding the object as ⊤) have stored into host `h` under key `a`? Until
/// then a described member is the runtime's own. The solver's host calls
/// and loads and `derive`'s site verdict read this one predicate.
pub(crate) fn host_written(m: &Model, h: BuiltinNs, a: Atom) -> bool {
    let t = m
        .tok_index
        .get(&TokKind::Builtin(h))
        .copied()
        .unwrap_or(TOP);
    native_written(m, t, a)
}

/// The site verdict's half of [`host_written`]: member `a` of host `h` is
/// described as a function (any access) or a data member (a read), and
/// unwritten.
pub(crate) fn host_native(m: &Model, h: BuiltinNs, a: Atom, call: bool) -> bool {
    let described = match members::ns_member(h, &m.atoms[a as usize]) {
        Some(Some(Mem::Fn)) => true,
        Some(Some(Mem::Prim(_))) => !call,
        _ => false,
    };
    described && !host_written(m, h, a)
}

/// HASOWN7 PURE-READ (B): key `a` of builtin namespace token `t` is an
/// own data property the realm gives the object (9.3.2 CreateIntrinsics):
/// a static function, or a constructor's `prototype`, which no write the
/// solve sees reached ([`ns_native`]: no getter, no store of the key, no
/// computed-key store, nothing through ⊤). Its [[Get]] (10.1.8.1) is that
/// value: no code runs and nothing throws. Members found on the chain are
/// not admitted.
pub(crate) fn ns_pure_member(m: &Model, t: Tok, ns: BuiltinNs, a: Atom) -> bool {
    let name = m.atoms[a as usize].as_str();
    let data = match members::ns_member(ns, name) {
        Some(Some(Mem::Fn)) => true,
        Some(Some(Mem::Proto)) => name == "prototype",
        _ => false,
    };
    data && members::ns_own_member(ns, name) && ns_native(m, t, ns, a, false)
}

/// BNSRECV: the site verdict's half of `loads::ns_load` on a builtin
/// namespace or constructor that is no host object. Key `a` of namespace
/// token `t` reads the realm's own value (ECMA-262 9.3.2 CreateIntrinsics:
/// an own property the realm gives the object): its native function
/// (`namespace_native`), a described primitive, or for `prototype` the
/// family's prototype object, and no write the solve sees reached the key
/// (`native_written`: a store of the key, a computed-key store, a write
/// through ⊤). No namespace object is a lock holder (perry-abi lock.rs
/// `LockHolder`): the runtime admits every replacement, so the caller adds
/// that no unknown or interpreted code runs. Whole-program solves only.
pub(crate) fn ns_native(m: &Model, t: Tok, ns: BuiltinNs, a: Atom, call: bool) -> bool {
    if m.unit_mode || members::is_host(ns) {
        return false;
    }
    let name = &m.atoms[a as usize];
    if m.native_property(t, name).is_some_and(|p| p.get.is_some()) {
        return false;
    }
    let own = match members::ns_member(ns, name) {
        Some(Some(Mem::Fn)) => namespace_native(m, t, ns, name).is_some(),
        Some(Some(Mem::Prim(_))) => !call,
        Some(Some(Mem::Proto)) => !call && name == "prototype",
        _ => false,
    };
    own && !native_written(m, t, a) && ns_chain_unstored(m, ns, a)
}

/// Does no program store, accessor, definition or relink reach key `a` on
/// builtin namespace `ns` or on a constructor of its chain (`ns_parent`)
/// passed before the key's holder? [[Get]] (10.1.8.1) asks each in turn, so
/// `Error.apply = g` is what `TypeError.apply` reads, and after
/// `Object.setPrototypeOf(Error, P)` so is `P`'s. A store on a builtin
/// constructor is in its fields only (`solve::store` records no native write
/// for a `builtin_function`). A constructor no value names (no token) is
/// written by nothing. Writes through ⊤ are `native_written`'s.
///
/// Any stored value refuses, a primitive (`Array.from = 5`) and one under a
/// key that may name `a` too: a static function is writable (clause 17). A
/// delete or a freeze stores none here (`mark_hard_effects`). Only a holder's
/// own non-writable data property refuses the store itself, so a primitive
/// there does not count: `length` and `name` (clause 17), `prototype`,
/// `BYTES_PER_ELEMENT` (23.2.6.1), the constants of `Number` (21.1.2);
/// `@@species` has no setter. V8's `Error.stackTraceLimit` is writable.
pub(crate) fn ns_chain_unstored(m: &Model, ns: BuiltinNs, a: Atom) -> bool {
    let name = m.atoms[a as usize].as_str();
    let empty = |n: Option<&NodeId>| {
        n.is_none_or(|&n| {
            let nd = &m.nodes[n as usize];
            !nd.dropped() && nd.pts.is_empty() && nd.prim == 0
        })
    };
    let mut at = Some(ns);
    while let Some(ns) = at {
        let own = members::ns_own_member(ns, name);
        if let Some(&t) = m.tok_index.get(&TokKind::Builtin(ns)) {
            let field = m.fields.get(&(t, a));
            let constant = own
                && match members::ns_member(ns, name) {
                    Some(Some(Mem::Prim(_))) => {
                        ns == BuiltinNs::Number
                            || matches!(name, "length" | "name" | "BYTES_PER_ELEMENT")
                    }
                    Some(Some(Mem::Proto | Mem::Ctor)) => true,
                    _ => false,
                };
            let stored = if constant {
                field.is_some_and(|&n| !m.nodes[n as usize].pts.is_empty())
            } else {
                !empty(field)
                    || !empty(m.field_any.get(&t))
                    || m.shaped_of.get(&t).is_some_and(|v| {
                        v.iter().any(|&(k, _, _)| {
                            m.shaped_stores.contains_key(&(t, k)) && m.key_may_name(Key::Any(k), a)
                        })
                    })
                    || (!own && m.super_relink.contains(&t))
            };
            if stored
                || native_written(m, t, a)
                || m.accessor_keys.get(&t).is_some_and(|k| {
                    m.accessor_key_in(k, a)
                        || m.atom_index
                            .get(crate::STAR_KEY)
                            .is_some_and(|s| k.contains(s))
                })
            {
                return false;
            }
        }
        if own {
            return true;
        }
        at = ns_parent(ns);
    }
    true
}
