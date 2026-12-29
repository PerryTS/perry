//! Method calls on primitives, own objects and prototypes: the summaries a call through a key runs.

use super::*;
use crate::summary::{Deferred, NativeRecv};

/// An intrinsic prototype on `origin`'s chain read or called under a key
/// that names none of its members (a number, DECISIONS 217): only a number
/// key a store into ⊤ wrote there, now or later in the solve
/// (`native_written` of `NUM_KEY`), as a program prototype gives its
/// numeric fields (`Model::num_fields`). None where the chain refuses the
/// add (`locked_chain_read` of `NUM_KEY`, DEC 250): the key is absent.
pub fn plain_key(m: &mut Model, origin: Tok, act: ChainAct) {
    let num = m.atom(NUM_KEY);
    if locked_chain_read(m, origin, num) {
        return;
    }
    match act {
        ChainAct::Load(dst, _) => {
            if !intrinsic_miss(m, num, NativeMiss::Load(dst)) {
                opaque_member(m, dst);
            }
        }
        ChainAct::Call(call) => {
            if !intrinsic_miss(m, num, NativeMiss::Call(origin, call)) {
                let prev = m.cur_this.replace(origin);
                unknown_method(m, call, "argument of a written intrinsic key");
                m.cur_this = prev;
            }
        }
        ChainAct::Store(_, _) | ChainAct::Lookup { .. } => {}
    }
}

/// `p[n](...)` on primitives of kinds `prim` under a number key: an index
/// of a string is a one-character string, of anything else absent; only a
/// number key a store into ⊤ wrote on the prototype is a method (DECISIONS 217).
pub fn prim_plain_key(m: &mut Model, prim: u16, call: CallId) {
    if prim & (prim::NULL | prim::UNDEF) == prim {
        return;
    }
    let num = m.atom(NUM_KEY);
    if !intrinsic_miss(m, num, NativeMiss::PrimCall(prim, call)) {
        unknown_prim_method(m, call, "argument of a written primitive method");
    }
}

pub fn tok_store(m: &mut Model, t: Tok, _key: Key, src: NodeId) {
    crate::family_reach::tok(m, t, _key);
    // This exact slot is read by the two runtime stack getters. Other
    // units or unseen modules may call them outside the current solve.
    if !m.foreign_code()
        && matches!(m.toks[t as usize], TokKind::Builtin(BuiltinNs::Error))
        && matches!(_key, Key::Named(a) if m.atoms[a as usize] == "prepareStackTrace")
    {
        return;
    }
    // An internal slot is no property: no code reads it by a key. Its
    // readers are the declarations that name it (`islot(.., k)`) and the
    // model's own cells, whatever object holds it. The stores that can reach
    // a builtin object: `[[ProcessEvent]]` of the process object (read by the
    // `warning` and `worker` listeners, `process_host_args`, and by unknown
    // code once it holds the realm, `native_protocol`); the EventTarget
    // slots, on an object whose `constructor` carries the EventTarget mark
    // (perry-runtime `is_event_target`), which only `dispatchEvent` and
    // `emit` call, both declared (the runtime dispatches by itself only on
    // the ports, sockets and signals it made). Every other declared slot
    // store belongs to an interface (streams, AbortSignal, AsyncLocalStorage,
    // FinalizationRegistry, the fs watchers) whose slot the runtime reads
    // only in that interface's declared methods, or whose brand check a
    // builtin object fails first. A store there is the slot's write, no E20
    // sink.
    if matches!(_key, Key::Named(a) if m.is_internal_atom(a))
        && matches!(m.toks[t as usize], TokKind::Builtin(_))
    {
        return;
    }
    // R-GLOBAL-NAME: a named global the runtime never reads by name is the
    // program's own property of the global object (its field, written by
    // the store); no E20 sink. The self keys (`globalThis`, `global`) are
    // such names (R-GLOBAL-SELF): the runtime reaches the global object
    // through `js_get_global_this`, and every program read of the name
    // (bare `globalThis`, `globalThis.X`, `typeof globalThis`) reads the
    // field (`declared_global_value`).
    if super::global_object(m, t) && !super::global_store_escapes(m, t, _key) {
        return;
    }
    // PROCON4: a host object whose own properties the realm declares
    // (`realm_declares_own_props`: `console`) and whose members the runtime
    // reads by name at run time only under the derived keys
    // (`host_runtime_reads`; none for `console`: compiled code reads its
    // members at program sites, `console.log`, `console[k]`, and its
    // methods are native and read no member of it). A store there under
    // another key is a write of that object whose value the solver names
    // (`note_native_data_write`, read back by the named and any-key loads of
    // the object), no E20 sink.
    if let TokKind::Builtin(ns) = m.toks[t as usize] {
        let key = match _key {
            Key::Named(a) => Some(m.atoms[a as usize].clone()),
            Key::Any(_) => None,
        };
        if super::realm_declares_own_props(ns)
            && !super::members::host_runtime_reads(ns, key.as_deref())
        {
            return;
        }
    }
    // RTOBJ25 S3: a realm-born object the runtime reads no member of on its
    // own (`members::runtime_unread_birth`, derived from the runtime's holds
    // of it: `node:module.Module.prototype`, whose `require` next.js's
    // require-hook.js replaces). A named store there is the program's write
    // of that object (the field above, which program reads see, ECMA-262
    // 10.1.8.1), no E20 sink. Not `__proto__` (its [[SetPrototypeOf]]), not
    // a computed key, not where code the analysis does not see runs.
    if !m.foreign_code() {
        // `NativeProto(X)` is `X.prototype` (`members::realm_born`).
        if let (TokKind::NativeProto(name, _), Key::Named(a)) = (&m.toks[t as usize], _key) {
            let proto = format!("{name}.prototype");
            if m.atoms[a as usize] != "__proto__"
                && super::members::realm_born(&proto).is_some()
                && super::members::runtime_unread_birth(&proto)
            {
                return;
            }
        }
    }
    // HOST-MEMBER-STORE: a declared writable data member of a host-surface
    // prototype is the program's to replace; only program code reads it.
    if crate::host::member_store::program_member(m, t, _key) {
        return;
    }
    match m.toks[t as usize] {
        // Object.prototype members are reachable from every object the
        // runtime handles: unknown code may call them with any receiver.
        TokKind::ObjectProto
        | TokKind::Builtin(_)
        | TokKind::BuiltinFn(_)
        | TokKind::ModNs(_)
        | TokKind::NativeProto(..) => {
            // E20: stored where the runtime / unmodeled code reads it.
            if m.explain {
                let kn = match _key {
                    Key::Named(a) => m.atoms[a as usize].clone(),
                    Key::Any(_) => "[computed]".into(),
                };
                eprintln!(
                    "perry: wpfacts explain: E20 store on {} key {kn}",
                    m.tok_name(t)
                );
            }
            let r = m.reason("E20 stored on a builtin/global object");
            // The realm's own value of the key, stored back (`retained`, not
            // escaped by this store): the runtime holds it there already, so
            // the store hands it nothing new. Any other value stored there
            // escapes.
            // `process`'s host-value keys (`env`, `argv`, `execArgv`: the
            // declared `strings`/`record` properties) hold the one object the
            // runtime made there (`Model::process_arrays`; `process.env` is
            // env_misc.rs `js_process_env_impl`): that token is the realm's
            // own value of the key. next.js's enhanceGlobals stores
            // `process.env = global.process.env` back on `process`.
            let host_value = match (_key, &m.toks[t as usize]) {
                (Key::Named(a), TokKind::Builtin(BuiltinNs::Process)) => {
                    m.process_arrays.iter().find(|p| p.0 == a).map(|p| p.2)
                }
                _ => None,
            };
            let retained = if host_value.is_some() {
                host_value
            } else if super::global_object(m, t) {
                match _key {
                    Key::Named(a) => m
                        .native_property(t, &m.atoms[a as usize])
                        .and_then(|p| p.native),
                    _ => None,
                }
                .and_then(|identity| {
                    let value = m.tok(TokKind::BuiltinFn(Native::Member {
                        identity,
                        holder: None,
                    }));
                    match m.toks[value as usize] {
                        TokKind::Builtin(_)
                            if !m
                                .native_shape(value)
                                .is_none_or(|s| s.global_identity.matches(identity)) =>
                        {
                            None
                        }
                        _ => Some(value),
                    }
                })
                // A global key whose value is a builtin namespace object
                // (next.js enhanceGlobals: `global.process = process`): the
                // namespace token its reads birth (`global_namespace_birth`).
                .or_else(|| match _key {
                    Key::Named(a) => {
                        let n = m.atoms[a as usize].clone();
                        super::global_namespace_birth(m, &n).map(|ns| m.tok(TokKind::Builtin(ns)))
                    }
                    _ => None,
                })
            } else {
                None
            };
            if let Some(retained) = retained {
                m.cons(
                    src,
                    Cons::RuntimeStore {
                        reason: r,
                        retained,
                    },
                );
            } else {
                m.sink_node(src, r);
            }
            // `process.argv = v`: later reads of the property see `v`.
            if matches!(m.toks[t as usize], TokKind::Builtin(BuiltinNs::Process)) {
                for i in 0..m.process_arrays.len() {
                    let (k, a, _) = m.process_arrays[i];
                    if match _key {
                        Key::Named(n) => n == k,
                        Key::Any(_) => true,
                    } {
                        m.edge(src, a);
                    }
                }
            }
        }
        _ => {}
    }
}

// ------------------------------------------------------------- methods

/// Before summaries exist, a native method run waits (`Deferred::Native`).
fn native_waits(m: &mut Model, r: NativeRecv, key: Key, call: CallId) -> bool {
    if m.sum.ready {
        return false;
    }
    m.defer(Deferred::Native(r, key, call));
    true
}

/// The native method run a `Deferred::Native` names.
pub(crate) fn native_method_at(m: &mut Model, r: NativeRecv, key: Key, call: CallId) {
    match r {
        NativeRecv::Own(t) => own_method(m, t, key, call),
        NativeRecv::Proto(p, origin) => proto_method(m, p, origin, key, call),
        NativeRecv::Prim(prim) => prim_method(m, prim, key, call),
        NativeRecv::Converted(prim) => converted_method(m, prim, key, call),
    }
}

/// A built-in method called under a computed key: a route into the
/// runtime's generic method dispatcher no named site states.
fn computed_method(m: &mut Model, key: Key) {
    if matches!(key, Key::Any(_)) {
        crate::family_reach::dispatch_route(m, |_| "a built-in method under a computed key".into());
    }
}

/// `prim_method` for a receiver that is not one of the primitives `prim`:
/// the method runs on the primitive a conversion of the receiver gives
/// (22.1.3: ToString(RequireObjectCoercible(this)); a wrapper's data), so
/// no rule may read that primitive off the call's `this` node.
pub fn converted_method(m: &mut Model, prim: u16, key: Key, call: CallId) {
    if native_waits(m, NativeRecv::Converted(prim), key, call) {
        return;
    }
    let prev = std::mem::replace(&mut m.this_converted, true);
    prim_method(m, prim, key, call);
    m.this_converted = prev;
}

pub fn prim_method(m: &mut Model, prim: u16, key: Key, call: CallId) {
    crate::family_reach::primitive(m, prim, key);
    computed_method(m, key);
    if native_waits(m, NativeRecv::Prim(prim), key, call) {
        return;
    }
    if let Key::Named(a) = key
        && matches!(
            members::prim_member(prim, &m.atoms[a as usize]),
            Some(Mem::Fn)
        )
    {
        m.diagnostic_builtin(call, |m| {
            format!("primitive({prim}).{}", m.atoms[a as usize])
        });
    }

    if prim & (prim::NULL | prim::UNDEF) == prim {
        return;
    }
    let Key::Named(a) = key else {
        return prim_method_computed(m, prim, key, call);
    };
    let name = m.atoms[a as usize].clone();
    // A key a store into ⊤ may have written onto the chain: the call runs
    // what was stored (a described method may be replaced too), unless the
    // read is final on every kind of the mask (DEC 250).
    let locked = members::prim_families(prim).all(|f| members::locked_read(f, None, &name));
    if !locked && !intrinsic_miss(m, a, NativeMiss::PrimCall(prim, call)) {
        unknown_prim_method(
            m,
            call,
            &format!("argument of a written primitive method {name}"),
        );
    }
    match members::prim_member(prim, &name) {
        // `Object.prototype`'s methods on a primitive (no own chain here).
        Some(Mem::Fn) if name == "valueOf" => ret_prim(m, call, prim),
        Some(Mem::Fn) if name == "toString" => {
            implicit_args(m, call, "ToString radix", Protocol::ToPrimitive);
            ret_prim(m, call, prim::STR);
        }
        // A Number or BigInt receiver runs its ECMA-402 toLocaleString
        // (locales and options read by the NumberFormat rule); every other
        // primitive kind runs Object.prototype.toLocaleString (20.1.3.5),
        // which Invokes `toString` with no argument: no operand is read.
        Some(Mem::Fn) if name == "toLocaleString" => {
            if prim & (prim::NUM | prim::BIGINT) != 0 {
                string_methods::number_locale_args(m, call);
            }
            ret_prim(m, call, prim::STR);
        }
        Some(Mem::Fn)
            if matches!(
                name.as_str(),
                "hasOwnProperty" | "propertyIsEnumerable" | "isPrototypeOf"
            ) =>
        {
            implicit_args(m, call, "ToPropertyKey", Protocol::ToPrimitive);
            ret_prim(m, call, prim::BOOL);
        }
        // Defines on the wrapper, which is discarded; nothing of the
        // program runs.
        Some(Mem::Fn) if name == "__defineGetter__" || name == "__defineSetter__" => {}
        Some(Mem::Fn) if name == "__lookupGetter__" || name == "__lookupSetter__" => {
            annexb_lookup_prim(m, prim, call, name == "__lookupSetter__");
        }
        // 20.4.3.5 Symbol.prototype[@@toPrimitive](hint): thisSymbolValue;
        // the hint is not read.
        Some(Mem::Fn) if name.strip_prefix(collections::WK_PREFIX) == Some("toPrimitive") => {
            ret_prim(m, call, prim::SYMBOL)
        }
        // `String.prototype[@@iterator]` (ECMA-262 22.1.3.36):
        // RequireObjectCoercible(this), ToString(this), then a String
        // Iterator over its code points (22.1.5.1 CreateIteratorFromClosure);
        // it reads no argument. No other primitive kind has `@@iterator` on
        // its chain: the call throws a TypeError there (`x is not a
        // function`), the arguments evaluated and never read.
        Some(Mem::Fn) if name == WK_ITERATOR => {
            // The string kind runs the String rule: an exact String Iterator
            // (%StringIteratorPrototype%) over the code point strings.
            if prim & prim::STR != 0 {
                string_methods::string_method(m, call, &name);
            }
        }
        Some(Mem::Fn) if string_methods::string_method(m, call, &name) => {}
        Some(Mem::Fn) => prim_method_generic(m, call),
        // `constructor` called as a method: String (22.1.1.1), Number
        // (21.1.1.1), Symbol (20.4.1.1) and BigInt (21.2.1.1) coerce their
        // argument (ToPrimitive), Boolean (20.3.1.1) reads nothing; the
        // result is a primitive (`Symbol()` and `BigInt()` called, not
        // constructed).
        Some(Mem::Ctor) => {
            string_methods::coerce_operands(m, call, "argument of a primitive constructor");
            ret_prim(
                m,
                call,
                prim::NUM | prim::STR | prim::BOOL | prim::BIGINT | prim::SYMBOL,
            );
        }
        // A data member is no function: TypeError.
        Some(_) => {}
        // Absent: a TypeError, unless written (above).
        None => {}
    }
}

/// A computed key on a primitive names one member of its chain, or none (a
/// TypeError): the call of each member the key may spell by its name, by
/// its named arm (the written-key check of `STAR_KEY` included), as for a
/// function value (`function_method`). An undescribed chain keeps the
/// generic arm.
fn prim_method_computed(m: &mut Model, prim: u16, key: Key, call: CallId) {
    let mut names: Vec<&'static str> = vec![crate::STAR_KEY];
    for fam in members::prim_families(prim) {
        match members::chain_names(fam) {
            Some(ns) => names.extend(ns),
            None => return prim_method_generic(m, call),
        }
    }
    names.sort_unstable();
    names.dedup();
    for n in names {
        if n != crate::STAR_KEY && !m.key_may_name_str(key, n) {
            continue;
        }
        let a = m.atom(n);
        prim_method(m, prim, Key::Named(a), call);
    }
}

/// A method of a primitive's chain the model does not describe one by one:
/// callbacks are called by the runtime with primitives (replace), object
/// arguments are coerced, the result is unknown.
pub(super) fn prim_method_generic(m: &mut Model, call: CallId) {
    implicit_args(m, call, "argument of a primitive method", Protocol::Any);
    ret_undescribed(m, call);
}

/// The primitive kinds a wrapper object may box.
const WRAPPED: u16 = prim::STR | prim::NUM | prim::BOOL | prim::SYMBOL | prim::BIGINT;

/// `name` called on `t`, a builtin object of family `fam`, where the model
/// describes no such method: a member of the family's own intrinsic
/// prototype runs as an unknown method (`why`: the arguments and the
/// receiver escape, the result is ⊤); a member of `Object.prototype` runs
/// through the chain (`proto_method`); a data member is no function; a name
/// no intrinsic of the chain defines is absent (a TypeError), unless it may
/// have been written onto a builtin prototype.
pub(super) fn undescribed_method(
    m: &mut Model,
    fam: Family,
    t: Tok,
    name: &str,
    call: CallId,
    why: &str,
) {
    match members::own(fam, name) {
        // A wrapper object (`Object(p)`, `new String(s)`, ...) of a primitive
        // kind the token does not name: the member is that primitive's
        // prototype member, run on the wrapper (thisStringValue,
        // thisNumberValue, ... or ToString(this)): its operands and result
        // are the primitive member's model (`prim_method`, the written-key
        // check included).
        Some(Mem::Fn) if fam == Family::Wrapper => {
            let a = m.atom(name);
            converted_method(m, WRAPPED, Key::Named(a), call)
        }
        Some(Mem::Fn) => unknown_method(m, call, why),
        Some(_) => {}
        None if members::member(Family::Object, name).is_some() => {}
        None => {
            let a = m.atom(name);
            if !intrinsic_unwritten(m, fam, None, a, NativeMiss::Call(t, call)) {
                unknown_method(m, call, why);
            }
        }
    }
}

/// `name` called on `t`, an object a realm declaration made, of kind `born`
/// (`members::realm_born`): `born` is its [[Prototype]] (W2a). The member
/// is the first declaration's own property on the declared chain
/// (`members::realm_chain_find`): a function whose effects the runtime
/// declares runs them; a primitive data member is no function (a
/// TypeError); any other member runs as an unknown method (`why`). A key no
/// declaration on the chain has is absent, a TypeError: no instance of a
/// declared prototype owns a callable property the realm leaves out (an
/// error's own `stack`/`message`/`cause` are data). A method the lookup
/// finds on `Object.prototype` is that intrinsic's own method and runs its
/// model (`proto_method`, as on any object whose chain ends there:
/// `toString` reads `@@toStringTag` and returns a string, `valueOf` returns
/// the receiver, ...), never unknown code. Found or absent, a key
/// a store into ⊤ may have written onto the chain runs what was stored
/// (`intrinsic_unwritten`, replayed when the write comes later).
pub(super) fn realm_born_method(
    m: &mut Model,
    t: Tok,
    born: &'static perry_hir::realm_manifest::RealmEntry,
    name: &str,
    call: CallId,
    why: &str,
) {
    use perry_hir::realm_manifest::{RealmKind, RealmOwnValue};
    let a = m.atom(name);
    let written = !intrinsic_unwritten(
        m,
        Family::Opaque,
        Some(born.name),
        a,
        NativeMiss::Call(t, call),
    );
    match members::realm_chain_find(born, name) {
        members::RealmFind::Unstated => unknown_method(m, call, why),
        members::RealmFind::Absent => {
            if written {
                unknown_method(m, call, why);
            }
        }
        members::RealmFind::Own(p, holder) => {
            match p.value {
                _ if holder.name == "Object.prototype"
                    && matches!(members::member(Family::Object, name), Some(Mem::Fn)) =>
                {
                    let op = m.tok(TokKind::ObjectProto);
                    proto_method(m, op, t, Key::Named(a), call);
                }
                RealmOwnValue::Undefined
                | RealmOwnValue::Null
                | RealmOwnValue::Boolean
                | RealmOwnValue::Number
                | RealmOwnValue::String
                | RealmOwnValue::Symbol
                | RealmOwnValue::Primitive => {}
                RealmOwnValue::Reference(r) => match members::realm_entry(r) {
                    Some(e)
                        if matches!(e.kind, RealmKind::Function | RealmKind::Method)
                            && !e.effects.is_empty()
                            && effects::interpretable(e.effects) =>
                    {
                        effects::run_native(m, e, t, call)
                    }
                    // Rule EE-BORN: a method of the runtime's
                    // `EventEmitter.prototype` (node_stream_event_emitter.rs)
                    // runs the C5 contract on a realm-born emitter (an HTTP
                    // server), as on every other emitter (`native_method`):
                    // `emit` calls the kept listeners, `removeListener`
                    // returns the emitter (the once wrapper's removal step).
                    Some(_)
                        if holder.name == EE_PROTO
                            && ee_born_on()
                            && native_protocol::event_emitter_method(
                                m,
                                t,
                                ThisArg::Tok(t),
                                native_protocol::emit_event_may_be_error(m, call),
                                true,
                                name,
                                call,
                            ) => {}
                    _ => unknown_method(m, call, why),
                },
                RealmOwnValue::Accessor { .. }
                | RealmOwnValue::Function
                | RealmOwnValue::Any
                | RealmOwnValue::Other => unknown_method(m, call, why),
            }
            if written {
                unknown_method(m, call, &format!("argument of a written method {name}"));
            }
        }
    }
}

/// Rule EE-BORN on every dispatch path: member `identity` of the realm's
/// `EventEmitter.prototype` called on receiver `r`, an object a realm
/// declaration made (`fresh(P)`, an HTTP server) whose declared chain finds
/// that member on `EventEmitter.prototype`. A realm-born emitter is
/// realm-born whichever path calls into it (a method call, the member read
/// as a value and called, a declaration's `calls(field(result, on))`): its
/// `_events` is the runtime's map, none of the program's (EE-REALM), so the
/// member's declared steps on a program map (`addListener`'s
/// `_addListener`) are no model of it; the C5 contract is. `Some(name)`:
/// the member's key.
pub(crate) fn ee_born_member(m: &Model, identity: &str, r: Tok) -> Option<&'static str> {
    let name = identity.strip_prefix(EE_PROTO)?.strip_prefix('.')?;
    if !ee_born_on() {
        return None;
    }
    let TokKind::Obj(tm, _) = m.toks[r as usize] else {
        return None;
    };
    // A program class whose chain ends in node's EventEmitter: its
    // instance's `_events` is the map the declared initializer made for it
    // (`EventEmitter.init` per receiver; rule EE-STORE pairs it), a runtime
    // map as a realm-born emitter's is.
    if ee_class_instance(m, tm) {
        let ee = members::realm_entry(EE_PROTO)?;
        return ee.own.iter().find(|p| p.key == name).map(|p| p.key);
    }
    let TmplKind::BObj { what, .. } = m.tmpls[tm as usize].kind else {
        return None;
    };
    let born = members::realm_born(what)?;
    match members::realm_chain_find(born, name) {
        members::RealmFind::Own(p, holder) if holder.name == EE_PROTO => Some(p.key),
        _ => None,
    }
}

/// Is `tm` a program class whose parent chain ends in the realm's
/// EventEmitter (`native_parent`), with no accessor of the chain under
/// `_events` to take init's [[Set]] of it?
fn ee_class_instance(m: &Model, tm: TmplId) -> bool {
    if !matches!(m.tmpls[tm as usize].kind, TmplKind::Class { .. }) {
        return false;
    }
    let events = m.atom_index.get("_events");
    if events.is_some_and(|a| m.tmpls[tm as usize].accessor_keys.contains(a)) {
        return false;
    }
    let mut at = Some(tm);
    while let Some(t) = at {
        if let Some((_, np)) = &m.tmpls[t as usize].native_parent {
            return np == "EventEmitter";
        }
        at = m.tmpls[t as usize].parent;
    }
    false
}

/// EE-BORN's call (`ee_born_member`): the C5 contract on realm-born
/// emitter `r`; a member C5 has no arm for runs its declaration `e`.
pub(crate) fn ee_born_call(
    m: &mut Model,
    e: &'static perry_hir::realm_manifest::RealmEntry,
    name: &str,
    r: Tok,
    call: CallId,
) {
    let may_be_error = native_protocol::emit_event_may_be_error(m, call);
    if !native_protocol::event_emitter_method(m, r, ThisArg::Tok(r), may_be_error, true, name, call)
    {
        effects::run_native(m, e, r, call);
    }
}

/// The realm's `EventEmitter.prototype` (rule EE-BORN).
const EE_PROTO: &str = "node:events.EventEmitter.prototype";

/// Rule EE-BORN's switch: `PERRY_FACTS_EEBORN=0` leaves a realm-born
/// emitter's `EventEmitter.prototype` methods without declared effects
/// unknown.
fn ee_born_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_EEBORN").as_deref() != Ok("0"))
}

/// The wrapper kind a `new Number(x)` / `new String(x)` / `new Boolean(x)`
/// token, or the ToObject wrapper of a symbol / bigint (7.1.18), names:
/// its realm prototype and the primitive kind in its [[NumberData]] /
/// [[StringData]] / [[BooleanData]] / [[SymbolData]] / [[BigIntData]] slot.
pub(super) fn wrapper_kind(what: &str) -> Option<(&'static str, u16)> {
    match what {
        "BoxedNumber" => Some(("Number.prototype", prim::NUM)),
        "BoxedString" => Some(("String.prototype", prim::STR)),
        "BoxedBoolean" => Some(("Boolean.prototype", prim::BOOL)),
        "BoxedSymbol" => Some(("Symbol.prototype", prim::SYMBOL)),
        "BoxedBigInt" => Some(("BigInt.prototype", prim::BIGINT)),
        _ => None,
    }
}

/// `name` called on `t`, a primitive wrapper object of kind `what`
/// (ECMA-262 7.1.18 ToObject; 21.1.4, 22.1.4, 20.3.4 instances own no
/// methods): [[Get]] walks its realm prototype to Object.prototype
/// (10.1.8.1 OrdinaryGet). A member of the kind's own prototype is the
/// primitive kind's method and runs that method's own rule (`prim_method`,
/// the written-key check included): its receiver is read through
/// thisNumberValue / thisBooleanValue (21.1.3, 20.3.3), or, for String,
/// thisStringValue or ToString(RequireObjectCoercible(this)) (22.1.3), the
/// ToPrimitive of the wrapper itself (7.1.1: its own or chained
/// `@@toPrimitive` / `toString` / `valueOf`, run by their rules). A member
/// found on Object.prototype, or no member at all (undefined: the call
/// throws, 13.3.6.2 EvaluateCall / 7.3.14 Call step 2, its arguments
/// handed to nothing), is the realm chain's (`realm_born_method`: a written
/// key runs what was written).
pub(super) fn wrapper_method(m: &mut Model, t: Tok, what: &str, name: &str, call: CallId) {
    let (p, k) = wrapper_kind(what).expect("wrapper kind");
    let born = members::realm_entry(p)
        .filter(|e| e.kind == perry_hir::realm_manifest::RealmKind::Prototype)
        .expect("realm wrapper prototype");
    match members::realm_chain_find(born, name) {
        members::RealmFind::Own(_, holder)
            if holder.name == p && members::prim_member(k, name).is_some() =>
        {
            if k == prim::STR && name != "toString" && name != "valueOf" {
                let recv = m.node_l("String wrapper this");
                m.add_tok(recv, t);
                string_methods::to_prim(m, recv, "String method this (ToString)");
            }
            let a = m.atom(name);
            converted_method(m, k, Key::Named(a), call)
        }
        _ => realm_born_method(m, t, born, name, call, &format!("argument of {p}.{name}")),
    }
}

/// Methods on builtin tokens (the receiver's own builtin behaviour).
pub fn own_method(m: &mut Model, t: Tok, key: Key, call: CallId) {
    crate::family_reach::tok(m, t, key);
    computed_method(m, key);
    if native_waits(m, NativeRecv::Own(t), key, call) {
        return;
    }
    let prev = m.cur_this.replace(t);
    own_method_inner(m, t, key, call);
    m.cur_this = prev;
}

pub(super) fn own_method_inner(m: &mut Model, t: Tok, key: Key, call: CallId) {
    let name = match key {
        Key::Named(a) => Some(m.atoms[a as usize].clone()),
        Key::Any(_) => None,
    };
    // A builtin function's `constructor` is the Function constructor (E14).
    // (A computed key that may name it: `ns_method_computed`.)
    if let (TokKind::Builtin(ns), Key::Named(_)) = (&m.toks[t as usize], key)
        && members::ns_chain(*ns) == Family::Function
        && m.key_may_name_str(key, "constructor")
    {
        return call_builtin_ns(m, BuiltinNs::Function, call);
    }
    // A well-known-symbol method is a named member of the intrinsic chain
    // where the chain is described (a function value, an array, a described
    // builtin object: absent unless the description names it, as the
    // iteration protocol of the builtin iterables is; a builtin namespace
    // whose own keys and chain are described, `Object[Symbol.iterator]`
    // included; a host namespace whose keys the realm declaration answers,
    // `declaration_answers_keys`: ToPrimitive of `Atomics` looks up
    // `@@toPrimitive` there, ECMA-262 7.1.1 step 2.a, and finds none, so
    // OrdinaryToPrimitive runs `Object.prototype.valueOf` / `toString`,
    // 20.1.3.7 / 20.1.3.6); on anything else it is a computed-key method.
    let described = match &m.toks[t as usize] {
        TokKind::Func(..) | TokKind::Bound(_) | TokKind::ClassObj(_) => true,
        TokKind::Builtin(ns) => name.as_deref().is_some_and(|n| {
            n.starts_with(WK_PREFIX)
                && (members::ns_member(*ns, n).is_some() || super::declaration_answers_keys(*ns))
        }),
        TokKind::Obj(tm, _) => match &m.tmpls[*tm as usize].kind {
            TmplKind::Arr { .. } => true,
            TmplKind::BObj { what, .. } => {
                members::bobj_family(what) != Family::Opaque
                    || matches!(
                        *what,
                        "Date"
                            | "TypedArray"
                            | "DataView"
                            | "ArrayBuffer"
                            | "SharedArrayBuffer"
                            | "Buffer"
                            | "URL"
                            | "URLSearchParams"
                            | "TextCodec"
                            | "Timer"
                    )
                    || (*what == "RegExp"
                        && name.as_deref().is_some_and(|n| {
                            string_methods::regexp_described(n) || collections::regexp_species(n)
                        }))
            }
            _ => false,
        },
        _ => false,
    };
    let name = match name {
        Some(n) if n.starts_with(WK_PREFIX) && !described => None,
        n => n,
    };
    // A described receiver's method under a key a store into ⊤ may have
    // written onto its chain runs what was stored, beside the description,
    // unless the read is final (DEC 250).
    if let (true, Some(n), Key::Named(a)) = (described, name.as_deref(), key) {
        let holder = super::chain_holder(m, t);
        if !locked_chain_read(m, t, a)
            && !super::intrinsic_miss_for(m, Some(t), holder, a, NativeMiss::Call(t, call))
        {
            unknown_method(m, call, &format!("argument of a written method {n}"));
        }
    }
    // Rule EE-KEY: a computed key on an emitter may name any of its emitter
    // methods (ECMA-262 13.3.6.1: the call runs what [[Get]](t, key) gives),
    // whose effect is on the listeners `t` keeps, not on what the call's
    // own arguments reach: each one the key can spell runs as its named
    // call, beside the computed call below.
    if matches!(key, Key::Any(_)) {
        for n in emitter_methods(m, t) {
            if m.key_may_name_str(key, n) {
                let a = m.atom(n);
                own_method_inner(m, t, Key::Named(a), call);
            }
        }
    }
    match m.toks[t as usize].clone() {
        // Inherited Annex B methods run through the prototype-chain
        // summary. An opaque own-method summary beside it would also
        // hand the installed callback to unknown code.
        TokKind::Builtin(ns)
            if name.as_deref().is_some_and(|n| {
                matches!(n, "__defineGetter__" | "__defineSetter__")
                    && matches!(members::ns_member(ns, n), Some(Some(Mem::Fn)))
            }) => {}
        TokKind::BuiltinFn(_)
            if matches!(
                name.as_deref(),
                Some("__defineGetter__" | "__defineSetter__")
            ) => {}
        // `Function.prototype.call/apply/bind` of a described builtin
        // method: its call, the receiver given.
        TokKind::Builtin(BuiltinNs::ObjectProtoOwn(_))
            if matches!(name.as_deref(), Some("call" | "apply" | "bind")) =>
        {
            function_method(m, t, name.as_deref(), call)
        }
        TokKind::Builtin(ns) if matches!(key, Key::Any(_)) => {
            ns_method_computed(m, t, ns, key, call)
        }
        TokKind::Builtin(ns) => ns_method(m, ns, name.as_deref(), call),
        // A class object is a function value: its chain ends at
        // `%Function.prototype%`, whose `bind` makes a bound function of
        // the class (`new` of it constructs the class) and whose
        // `call`/`apply` call it (a class called without `new` throws).
        TokKind::Func(_, _) | TokKind::Bound(_) | TokKind::ClassObj(_) => {
            function_method(m, t, name.as_deref(), call)
        }
        // A builtin function value's methods are `Function.prototype`'s
        // (and `Object.prototype`'s): what one does with its arguments is
        // unknown (`push.call(o, v)` stores). Any other name is absent.
        // `Function.prototype.call/apply/bind` of a named native: the
        // native runs with the receiver given, as a program function does
        // (unless the program wrote the key onto `Function.prototype`).
        TokKind::BuiltinFn(Native::Member { .. })
            if matches!(name.as_deref(), Some("call" | "apply" | "bind")) =>
        {
            let Key::Named(a) = key else { unreachable!() };
            let n = name.as_deref().unwrap_or_default();
            if !locked_chain_read(m, t, a) && !intrinsic_miss(m, a, NativeMiss::Call(t, call)) {
                unknown_method(m, call, &format!("argument of a written method {n}"));
            }
            function_method(m, t, Some(n), call)
        }
        TokKind::BuiltinFn(_) => match name.as_deref() {
            // Rule ANY-METHOD: its chain is `Function.prototype`'s, which the
            // member description names; each member the key can spell runs
            // as its named call. A well-known-symbol key no description
            // names calls what its read gives (`method_on`).
            None => {
                if let Key::Any(_) = key {
                    let names: Vec<&'static str> = members::chain_names(Family::Function)
                        .map(Iterator::collect)
                        .unwrap_or_default();
                    for n in names {
                        if Model::proto_link(n) || !m.key_may_name_str(key, n) {
                            continue;
                        }
                        let a = m.atom(n);
                        own_method_inner(m, t, Key::Named(a), call);
                    }
                    // A function the declaration holds under a registered
                    // symbol the key may be (`exec[promisify.custom](cmd)`).
                    let callee = m.node_l("function-symbol-member");
                    if loads::function_symbol_load(m, t, key, callee) {
                        m.bind_via(callee, call, t);
                    }
                }
            }
            Some(n) => {
                let why = format!("method {n} of an opaque builtin function");
                match members::member(Family::Function, n) {
                    Some(Mem::Fn) => unknown_method_proto(m, call, &why, None, true),
                    Some(_) => {}
                    None => {
                        let a = m.atom(n);
                        if !intrinsic_miss(m, a, NativeMiss::Call(t, call)) {
                            unknown_method_proto(m, call, &why, None, true);
                        }
                    }
                }
            }
        },
        // `Function.prototype` is itself a function (ECMA-262 20.2.3).
        TokKind::NativeProto(_, Some(BuiltinNs::Function)) => {
            function_method(m, t, name.as_deref(), call)
        }
        // A realm prototype as the receiver of its own member
        // (`Array.prototype.concat(xs)`, `getPrototypeOf(f).constructor(k)`):
        // the member runs with the prototype as `this`, as an object that
        // inherits it runs it. The chain walk starts past the receiver, so
        // no other rule calls what the prototype itself holds. A computed or
        // well-known-symbol key names no member here: the call runs the
        // values its read gives.
        TokKind::NativeProto(native, _) => match name {
            Some(n) if object_proto_holds(m, t, &native, &n, call) => {}
            Some(_) => proto_method_inner(m, t, t, key, call),
            None => {
                let member = m.node_l("realm prototype member");
                loads::tok_load(m, t, key, member);
                m.bind_via(member, call, t);
            }
        },
        // `Object.prototype`'s own members are its methods: called on it
        // they run with it as the receiver (the chain walk starts past it,
        // at its null prototype, and finds none of them).
        TokKind::ObjectProto => proto_method(m, t, t, key, call),
        TokKind::Obj(tm, _) => match m.tmpls[tm as usize].kind.clone() {
            TmplKind::Arr { .. } => array_method(m, t, name.as_deref(), call),
            TmplKind::BObj { what, .. } => match (key, name.as_deref()) {
                (Key::Any(_), _) => bobj_method_computed(m, t, what, key, call),
                (Key::Named(_), Some(n)) => bobj_method(m, t, what, Some(n), call),
                // A well-known-symbol key no description names (above).
                (Key::Named(a), None) => {
                    let n = m.atoms[a as usize].clone();
                    bobj_symbol_method(m, t, what, &n, call)
                }
            },
            _ => {}
        },
        _ => {}
    }
}

/// Is `name`, called on realm prototype `t` as the receiver, a member
/// `Object.prototype` holds and no link below it (ECMA-262 10.1.8.1
/// OrdinaryGet steps 2-3: an object without the own property asks its
/// [[Prototype]], with the same Receiver)? The realm declares the own keys of
/// `t` and of every link of its chain; the first that declares `name` is
/// `Object.prototype`, and no write may have added the key to `t`. The
/// receiver then holds no member of that name to run: the chain walk, which
/// starts past the receiver, runs `Object.prototype`'s on it
/// (`Map.prototype.valueOf()` is `Object.prototype.valueOf`, 20.1.3.7: the
/// receiver itself). Parked: a later write of the key onto `t` replays the
/// call as the written member.
fn object_proto_holds(m: &mut Model, t: Tok, native: &str, name: &str, call: CallId) -> bool {
    let declared = loads::exact_realm_proto(m, t).or_else(|| {
        members::realm_entry(&format!("{native}.prototype"))
            .filter(|e| e.kind == perry_hir::realm_manifest::RealmKind::Prototype)
    });
    let Some(declared) = declared else {
        return false;
    };
    let found = members::realm_chain_find(declared, name);
    let sabotaged = m.proto_recv_sabotage && matches!(found, members::RealmFind::Own(..));
    if !members::held_by_object_proto(&found) && !sabotaged {
        return false;
    }
    let a = m.atom(name);
    if native_protocol::native_written(m, t, a) {
        return false;
    }
    m.native_missing.push((t, a, NativeMiss::Call(t, call)));
    true
}

/// Rule ANY-METHOD (ECMA-262 13.3.6.1 EvaluateCall, 13.3.2.1, 7.1.19
/// ToPropertyKey, 10.1.8.1 OrdinaryGet): a method call on builtin object `t`
/// (kind `what`) under a key the solver does not know runs the function
/// [[Get]](t, ToPropertyKey(key)) gives. The object's declared chain names
/// every member that read can find: each one the key can spell runs as its
/// named call, by the arm that call takes (a data member there calls
/// nothing, a written key runs what was stored, a locked read stays final).
/// A member under a Symbol no atom spells is unknown code. A chain the
/// declarations leave open may hold any function: the call is an unknown
/// method (its arguments and the receiver escape). What the program stored
/// on `t` or its chain is the caller's (`method_on`).
fn bobj_method_computed(m: &mut Model, t: Tok, what: &'static str, key: Key, call: CallId) {
    let Some((names, unspelled)) = bobj_chain_members(m, what, key) else {
        return unknown_method(m, call, &format!("argument of a computed method of {what}"));
    };
    if unspelled {
        unknown_method(m, call, &format!("argument of a symbol method of {what}"));
    }
    for n in names {
        // DEC 217: a computed key of unknown string never reads a prototype
        // link (`Model::proto_link`).
        if Model::proto_link(&n) || !m.key_may_name_str(key, &n) {
            continue;
        }
        let a = m.atom(&n);
        own_method_inner(m, t, Key::Named(a), call);
    }
}

/// Rule ANY-METHOD on a builtin namespace or constructor `t` (`ns`): its own
/// statics, those of the constructors its chain passes
/// (`members::ns_static_names`) and the members of the intrinsic prototype
/// the chain ends at (`members::chain_names`: `Function.prototype` for a
/// constructor, `Object.prototype` for a namespace object) are every member
/// [[Get]](t, ToPropertyKey(key)) can find. Each one the key can spell runs
/// as its named call, by the arm that call takes (`Object[k](o, "x", d)` is
/// `Object.defineProperty` where `k` may spell it; a key that is a Symbol
/// and nothing else spells only the well-known members; `constructor` is
/// the Function constructor, E14). A namespace or a chain no description
/// states (a host object, the global object, a node module object) may hold
/// any function: the call is an unknown method, and where the chain is a
/// function's the Function constructor. What the program stored on `t` is
/// the caller's (`method_on`).
fn ns_method_computed(m: &mut Model, t: Tok, ns: BuiltinNs, key: Key, call: CallId) {
    let fam = members::ns_chain(ns);
    let names = members::ns_static_names(ns).and_then(|mut names| {
        names.extend(members::chain_names(fam)?.map(str::to_string));
        Some(names)
    });
    let Some(mut names) = names else {
        if fam == Family::Function && m.key_may_name_str(key, "constructor") {
            call_builtin_ns(m, BuiltinNs::Function, call);
        }
        return ns_method(m, ns, None, call);
    };
    names.sort_unstable();
    names.dedup();
    for n in names {
        // DEC 217: a computed key of unknown string never reads a prototype
        // link (`Model::proto_link`).
        if Model::proto_link(&n) || !m.key_may_name_str(key, &n) {
            continue;
        }
        let a = m.atom(&n);
        own_method_inner(m, t, Key::Named(a), call);
    }
}

/// Rule ANY-METHOD on a link of a prototype chain: native prototype `p`,
/// found on the chain of `origin` (a program class that extends a native,
/// `super[key](..)` in it), called under a key the solver does not know.
/// The realm declares the prototype's own properties: each one the key can
/// spell runs as its named call on `origin` (`proto_method_inner`). The
/// links past `p` are the chain walk's, each on its own
/// (`Cons::ProtoMethods`); `Object.prototype`'s members under a computed
/// key are the values its read gives the call. A native prototype the realm
/// does not declare may hold any function: an unknown method.
fn proto_method_computed(m: &mut Model, p: Tok, origin: Tok, key: Key, call: CallId) {
    let TokKind::NativeProto(native, _) = m.toks[p as usize].clone() else {
        return;
    };
    let declared = loads::exact_realm_proto(m, p).or_else(|| {
        members::realm_entry(&format!("{native}.prototype"))
            .filter(|e| e.kind == perry_hir::realm_manifest::RealmKind::Prototype)
    });
    let Some(declared) = declared else {
        return unknown_method(m, call, &format!("argument of native {native}[computed]"));
    };
    for own in declared.own.iter() {
        let n = match (own.symbol, own.key.strip_prefix("@@")) {
            (false, _) => own.key.to_string(),
            (true, Some(wk)) => format!("{WK_PREFIX}{wk}"),
            (true, None) => continue,
        };
        if Model::proto_link(&n) || !m.key_may_name_str(key, &n) {
            continue;
        }
        let a = m.atom(&n);
        proto_method_inner(m, p, origin, Key::Named(a), call);
    }
}

/// The realm declaration a builtin object of kind `what` reads its members
/// from first: the prototype a realm declaration births it with
/// (`members::realm_born`), a view's (`loads::view_chain`), the kind's realm
/// holder (`realm_holder`). `None`: the realm declares none for the kind.
fn bobj_chain_start(
    m: &Model,
    what: &'static str,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    members::realm_born(what)
        .or_else(|| loads::view_chain(Some(what)))
        .or_else(|| {
            let h = super::realm_holder(m, members::bobj_family(what), Some(what))?;
            members::realm_entry(m.declarations.shape(h).name)
        })
}

/// A well-known-symbol method of builtin object `t` (kind `what`) that no
/// description names (ECMA-262 13.3.6.1, 10.1.8.1 OrdinaryGet): the member
/// of the kind's declared chain under that symbol. Where the realm declares
/// that member as the same function a string key of the chain holds
/// (`members::realm_chain_same_function`: Web IDL 3.7.9, the `@@iterator`
/// of a pair iterable is the function object of its `entries`), the call
/// runs that function: the named call of the string key, by the arm it
/// takes, beside what a store under the symbol may have put there. Any
/// other member is `realm_born_method`'s: a function the runtime declares
/// runs its declaration, a function nothing describes is unknown code, a
/// primitive or an absent key calls nothing, a key a store may have written
/// runs what was stored. A kind the realm declares no chain for may hold
/// any function: an unknown method. The call never returns its receiver by
/// default.
fn bobj_symbol_method(m: &mut Model, t: Tok, what: &'static str, name: &str, call: CallId) {
    let why = format!("argument of a symbol method of {what}");
    let Some(start) = bobj_chain_start(m, what) else {
        return unknown_method(m, call, &why);
    };
    let Some(same) = members::realm_chain_same_function(start, name) else {
        return realm_born_method(m, t, start, name, call, &why);
    };
    let a = m.atom(name);
    let miss = NativeMiss::Call(t, call);
    if !intrinsic_unwritten(m, Family::Opaque, Some(start.name), a, miss) {
        unknown_method(m, call, &format!("argument of a written method {name}"));
    }
    let named = m.atom(same);
    own_method_inner(m, t, Key::Named(named), call);
}

/// The keys a [[Get]] on a builtin object of kind `what` can find on its
/// chain, spelled as atoms are, and whether `key` may be a Symbol-keyed
/// member that is no primitive and that no atom spells. The chain is the
/// one the kind's named members are read from: the prototype a realm
/// declaration births it with (`members::realm_born`), a view's
/// (`loads::view_chain`), the kind's realm holder (`realm_holder`), with
/// every declared [[Prototype]] above it; beside it the family's own member
/// description where it has one (`members::chain_names`), a wrapper's
/// primitive chains, a box's creator-given chain (`members::box_chain`) and
/// a Worker's own keys. `None`: no declaration states the chain, or a link
/// of it does not state its object's properties (`members::states_layout`).
fn bobj_chain_members(m: &mut Model, what: &'static str, key: Key) -> Option<(Vec<String>, bool)> {
    use perry_hir::realm_manifest::RealmOwnValue as V;
    let fam = members::bobj_family(what);
    let mut names: Vec<String> = Vec::new();
    let mut unspelled = false;
    let mut stated = false;
    if let Some(start) = bobj_chain_start(m, what) {
        let mut at = start;
        // The realm's chains are short; a cycle is no chain.
        for _ in 0..32 {
            for p in at.own.iter() {
                match (p.symbol, p.key.strip_prefix("@@")) {
                    (false, _) => names.push(p.key.to_string()),
                    (true, Some(wk)) => names.push(format!("{WK_PREFIX}{wk}")),
                    (true, None) => {
                        unspelled |= !matches!(
                            p.value,
                            V::Undefined | V::Null | V::Boolean | V::Number | V::String | V::Symbol
                        ) && loads::descriptor_key_matches(m, key, p);
                    }
                }
            }
            match at.proto.map(members::realm_entry) {
                Some(Some(next)) => at = next,
                Some(None) => return None,
                None if members::states_layout(at) => {
                    stated = true;
                    break;
                }
                None => return None,
            }
        }
        if !stated {
            return None;
        }
    }
    let families: Vec<Family> = match fam {
        Family::Wrapper => members::prim_families(WRAPPED).collect(),
        Family::Box => match members::box_chain(what) {
            members::BoxChain::Object => vec![Family::Object],
            members::BoxChain::Array => vec![Family::Array],
            _ => Vec::new(),
        },
        f => vec![f],
    };
    for f in families {
        if let Some(ns) = members::chain_names(f) {
            names.extend(ns.map(str::to_string));
            stated = true;
        }
    }
    if what == "Worker" {
        names.extend(
            perry_runtime_manifest::worker_shape::WORKER_OWN_KEYS
                .iter()
                .map(|k| k.to_string()),
        );
    }
    names.sort_unstable();
    names.dedup();
    stated.then_some((names, unspelled))
}

/// Rule EE-KEY: the methods of node's `EventEmitter.prototype` the realm
/// declares as functions of `t`, a host object (`process`, `node:cluster`'s
/// default export): none unless `emit` is one, which makes `t` an emitter.
/// (An object a realm declaration made runs every member of its declared
/// chain under a computed key: rule ANY-METHOD.)
fn emitter_methods(m: &Model, t: Tok) -> Vec<&'static str> {
    let holds = |n: &str| match &m.toks[t as usize] {
        TokKind::Builtin(ns) => m
            .namespace_property(*ns, n)
            .is_some_and(|p| p.native.is_some()),
        _ => false,
    };
    if !holds("emit") {
        return Vec::new();
    }
    members::realm_entry(EE_PROTO)
        .map_or(&[][..], |e| e.own)
        .iter()
        .filter(|p| !p.symbol && p.key != "constructor" && holds(p.key))
        .map(|p| p.key)
        .collect()
}

/// Builtin methods found on the prototype chain (`Object.prototype` and
/// native parent prototypes), run with `this` = `origin`.
pub fn proto_method(m: &mut Model, p: Tok, origin: Tok, key: Key, call: CallId) {
    let p = super::chain_link(m, origin, p);
    crate::family_reach::chain(m, origin, p, key);
    computed_method(m, key);
    if native_waits(m, NativeRecv::Proto(p, origin), key, call) {
        return;
    }
    if matches!(m.toks[p as usize], TokKind::ObjectProto)
        && let Key::Named(a) = key
        && matches!(
            members::member(Family::Object, &m.atoms[a as usize]),
            Some(Mem::Fn)
        )
    {
        m.diagnostic_builtin(call, |m| {
            format!("Object.prototype.{}", m.atoms[a as usize])
        });
    }
    let prev = m.cur_this.replace(origin);
    proto_method_inner(m, p, origin, key, call);
    m.cur_this = prev;
}

/// A call of `BuiltinNs::ObjectProtoMethod`: any method of
/// `Object.prototype`. On a receiver it is each method's call on it
/// (`proto_method`); a receiver node's values each run them on their own
/// (`Cons::NativeThis`, `object_proto_method_prims` for its primitives).
/// None of the methods hands `this` or an argument to unknown code.
pub(super) fn object_proto_method_call(m: &mut Model, call: CallId) {
    match (m.cur_this, m.calls[call as usize].this.clone()) {
        (Some(o), _) | (None, ThisArg::Tok(o)) => {
            let op = m.tok(TokKind::ObjectProto);
            for name in OBJECT_PROTO_METHODS {
                let a = m.atom(name);
                proto_method(m, op, o, Key::Named(a), call);
            }
        }
        (None, ThisArg::Undef) => object_proto_method_nullish(m, call),
        (None, ThisArg::Node(n)) => {
            let f = m.tok(TokKind::Builtin(BuiltinNs::ObjectProtoMethod));
            m.cons(n, Cons::NativeThis { call, f });
        }
    }
}

/// `Object.prototype`'s methods on `undefined` / `null`: `hasOwnProperty` /
/// `propertyIsEnumerable` convert their key before they throw,
/// `isPrototypeOf` of a primitive is `false`, `toString` is
/// `"[object Undefined]"`; the others throw (ToObject of `undefined`).
fn object_proto_method_nullish(m: &mut Model, call: CallId) {
    if let Some(k) = arg(m, call, 0) {
        let reason = m.reason("ToPropertyKey");
        m.cons(
            k,
            Cons::Implicit {
                reason,
                proto: Protocol::ToPrimitive,
                region: m.thrown,
            },
        );
    }
    ret_prim(m, call, prim::STR | prim::BOOL);
}

/// The primitive receivers `prim` of a call of `ObjectProtoMethod`:
/// `undefined` / `null` as without a receiver; another primitive runs each
/// method as its call by name on the primitive does (`prim_method`), except
/// `valueOf`, whose result is the primitive's wrapper (ToObject).
pub fn object_proto_method_prims(m: &mut Model, prim: u16, call: CallId) {
    if prim & (prim::UNDEF | prim::NULL) != 0 {
        object_proto_method_nullish(m, call);
    }
    let p = prim & !(prim::UNDEF | prim::NULL);
    if p == 0 {
        return;
    }
    for name in OBJECT_PROTO_METHODS {
        if name == "valueOf" {
            // 20.1.3.7: ToObject(this value), the wrapper of the
            // primitive's kind; it reads no argument (they go to no one).
            let v = m.node_l("value-of-primitive");
            m.add_prim(v, p);
            let wrapper = to_object(m, v, call);
            let ret = m.calls[call as usize].ret;
            m.edge(wrapper, ret);
        } else {
            let a = m.atom(name);
            prim_method(m, p, Key::Named(a), call);
        }
    }
}

/// A call of `BuiltinNs::ObjectProtoOwn(own)`, whatever its receiver
/// (ToObject(this) throws on `undefined`/`null`, reads nothing else):
/// `hasOwnProperty` / `propertyIsEnumerable` convert their key and answer
/// a boolean; `isPrototypeOf` answers a boolean (its argument is only
/// walked: no conversion).
pub(super) fn object_proto_own_call(m: &mut Model, own: crate::model::ProtoOwn, call: CallId) {
    if own != crate::model::ProtoOwn::IsPrototypeOf {
        // The key only: further arguments are ignored.
        let c = m.calls[call as usize].clone();
        let r = m.reason("ToPropertyKey");
        for &k in c.args.iter().take(1).chain(c.spread.iter()) {
            m.cons(
                k,
                Cons::Implicit {
                    reason: r,
                    proto: Protocol::ToPrimitive,
                    region: m.thrown,
                },
            );
        }
        // 20.1.3.2 / 20.1.3.4: this.[[GetOwnProperty]](key), with `this` the
        // receiver a `.call` / method form gives the function.
        let idx = c.args.first().copied().unwrap_or(NO_NODE);
        match (m.cur_this, c.this.clone()) {
            (Some(t), _) | (None, ThisArg::Tok(t)) => own_prop_recv(m, call, "hasown-recv", t, idx),
            (None, ThisArg::Node(n)) => {
                m.cons(
                    n,
                    Cons::OwnProp {
                        key: Key::any(),
                        idx,
                    },
                );
            }
            (None, ThisArg::Undef) => {}
        }
    }
    ret_prim(m, call, prim::BOOL);
}

/// The receiver `t` of `hasOwnProperty` / `propertyIsEnumerable` at `call`
/// (20.1.3.2 / 20.1.3.4: this.[[GetOwnProperty]](key)): one node per (call,
/// body) (`Model::native_recv`) that every receiver the call runs with
/// joins. `Cons::OwnProp` runs per token of its node and keeps nothing per
/// node (an ordinary object's [[GetOwnProperty]] runs no code; a Proxy's
/// trap is made once per (proxy, key, key node)), and the answer is a
/// boolean whatever the receiver: a node per receiver stated the same.
fn own_prop_recv(m: &mut Model, call: CallId, label: &'static str, t: Tok, idx: NodeId) {
    let (recv, fresh) = m.native_recv(call, label);
    m.add_tok(recv, t);
    if fresh {
        m.cons(
            recv,
            Cons::OwnProp {
                key: Key::any(),
                idx,
            },
        );
    }
}

/// `Object.prototype`'s methods, one per distinct summary in
/// `proto_method_inner`: `propertyIsEnumerable` / `isPrototypeOf` run as
/// `hasOwnProperty` does, the setter forms as the getter forms.
/// `toLocaleString` calls the receiver's `toString` (20.1.3.5), which
/// `toString` itself does not.
pub(super) const OBJECT_PROTO_METHODS: [&str; 6] = [
    "hasOwnProperty",
    "toString",
    "toLocaleString",
    "valueOf",
    "__defineGetter__",
    "__lookupGetter__",
];

pub(super) fn proto_method_inner(m: &mut Model, p: Tok, origin: Tok, key: Key, call: CallId) {
    let name = match key {
        Key::Named(a) => m.atoms[a as usize].clone(),
        Key::Any(_) => return proto_method_computed(m, p, origin, key, call),
    };
    if name.starts_with(WK_PREFIX) {
        return;
    }
    match m.toks[p as usize].clone() {
        TokKind::ObjectProto => match name.as_str() {
            "hasOwnProperty" | "propertyIsEnumerable" | "isPrototypeOf" => {
                implicit_args(m, call, "ToPropertyKey", Protocol::ToPrimitive);
                if name != "isPrototypeOf" {
                    // 20.1.3.2 / 20.1.3.4: this.[[GetOwnProperty]](key).
                    let idx = m.calls[call as usize].arg(0).copied().unwrap_or(NO_NODE);
                    own_prop_recv(m, call, "hasown-proto-recv", origin, idx);
                }
                if name == "isPrototypeOf" && m.value_records {
                    // The receiver against each object on the argument's chain.
                    let recv = m.node_l("isprototypeof-recv");
                    m.add_tok(recv, origin);
                    m.identity(recv, IdentityRoute::IsPrototypeOf);
                    if let Some(&a) = m.calls[call as usize].arg(0) {
                        m.identity(a, IdentityRoute::IsPrototypeOf);
                    }
                }
                ret_prim(m, call, prim::BOOL);
            }
            // 20.1.3.6 step 15: `Get(O, @@toStringTag)` runs a getter there;
            // what it returns is only shown.
            "toString" => {
                // F3: one receiver node per call; each receiver adds its token.
                let (recv, fresh) = m.native_recv(call, "tostringtag-recv");
                if fresh {
                    let key = Key::Named(m.atom(&format!("{WK_PREFIX}toStringTag")));
                    let dst = m.node_l("tostringtag-read");
                    m.nodes[dst as usize].sink = true;
                    m.cons(
                        recv,
                        Cons::Load {
                            key,
                            dst,
                            region: m.thrown,
                        },
                    );
                    ret_prim(m, call, prim::STR);
                }
                m.add_tok(recv, origin);
            }
            // 20.1.3.5: `Invoke(O, "toString")`. ToPrimitive's calls include
            // it (they also look up `valueOf` and `@@toPrimitive`: more can
            // run, never less).
            "toLocaleString" => {
                let r = m.reason("ToPrimitive of a toLocaleString receiver");
                m.implicit(origin, r, Protocol::ToPrimitive, m.thrown);
                ret_prim(m, call, prim::STR);
            }
            "valueOf" => ret_tok(m, call, origin),
            // No function to install: TypeError before anything else.
            "__defineGetter__" | "__defineSetter__"
                if m.calls[call as usize].args.len() < 2
                    && m.calls[call as usize].spread.is_empty() => {}
            "__defineGetter__" | "__defineSetter__" => {
                annexb_define(m, origin, call, name == "__defineSetter__");
                ret_prim(m, call, prim::UNDEF);
            }
            "__lookupGetter__" | "__lookupSetter__" => {
                annexb_lookup(m, Some(origin), call, name == "__lookupSetter__");
            }
            _ => {}
        },
        TokKind::NativeProto(name_of, ..) => native_method(m, p, &name_of, origin, &name, call),
        _ => {}
    }
}

/// Annex B defines a descriptor; only an unmodeled receiver keeps the
/// reflective escape fallback. Known holders use the descriptor accessor flow.
/// The native method the prototype `p` holds under `key`, as a load finds
/// it there (`tok_load`): the method a call that finds it there runs
/// (`proto_method`), named in its native frame (`Model::native_frame`).
pub(crate) fn proto_native(m: &mut Model, p: Tok, key: Key) -> Option<Tok> {
    let Key::Named(a) = key else { return None };
    let name = m.atoms[a as usize].clone();
    let native = match m.toks[p as usize] {
        TokKind::ObjectProto => matches!(members::member(Family::Object, &name), Some(Mem::Fn))
            .then(|| member_native(m, Family::Object, None, &name))
            .flatten(),
        TokKind::NativeProto(_, ns) => match ns.and_then(loads::proto_family) {
            Some((fam, what, _)) => member_native(m, fam, what, &name),
            None => m
                .native_property(p, &name)
                .and_then(|q| q.native)
                .map(|identity| Native::Member {
                    identity,
                    holder: None,
                }),
        },
        _ => None,
    }?;
    Some(m.tok(TokKind::BuiltinFn(native)))
}

pub(crate) fn annexb_define(m: &mut Model, origin: Tok, call: CallId, setter: bool) {
    let c = m.calls[call as usize].clone();
    if c.args.len() < 2 && c.spread.is_empty() {
        return;
    }
    if let Some(&k) = c.arg(0) {
        let reason = m.reason("ToPropertyKey");
        m.cons(
            k,
            Cons::Implicit {
                reason,
                proto: Protocol::ToPrimitive,
                region: m.thrown,
            },
        );
    }
    let key = c
        .spread
        .is_empty()
        .then(|| m.call_lit.get(&call).copied())
        .flatten()
        .unwrap_or_else(|| m.atom(crate::STAR_KEY));
    // B.2.2.2 / B.2.2.3: O = ToObject(this), DefinePropertyOrThrow(O, key,
    // accessor): the accessor is an own property of the receiver itself.
    // Object.prototype is a modeled holder: the define records the accessor
    // there as defineProperty does (an accessor on it is E23), under a
    // computed key too (the AccessorInstall any-key branch). So is every
    // other intrinsic prototype. Any other
    // object that is not a builtin prototype gets an own accessor on that
    // one object: a receiver whose keys have no modeled holder group (a
    // builtin function or namespace under a key it declares or a computed
    // one, `Object.prototype`'s method stand-in) as the any-key accessor
    // (every read of it may run the getter); no prototype is redefined.
    let objproto = m.is_chain_proto(origin);
    // A Proxy takes the define to its trap and its target
    // (`proxy_apply`: `DefineKey`, `AccessorInstall`, E5), as it takes
    // `Object.defineProperty(p, ..)`.
    let proxy = matches!(m.toks[origin as usize], TokKind::Proxy(_));
    let modeled = accessor_receiver(m, origin, key) || objproto || proxy;
    let own = !modeled && origin != TOP && !m.is_chain_proto(origin);
    // A runtime object (a builtin namespace or prototype): B.2.2.2 step 3
    // defines under ToPropertyKey(P) alone. A literal key is that key; any
    // other key node defines under each of its String constants when it
    // holds finitely many, else under any key (`Cons::AccessorKeyed`,
    // DEF-KEY). The accessor rule installs only a callable getter
    // (step 2: IsCallable(getter), else a TypeError and no define).
    // Rule ACC-KEY-BFN: a builtin function is such an object too (an
    // ordinary object, 10.3; B.2.2.2 defines on it what it defines on any
    // receiver): its computed-key define writes the names the key spells,
    // not an any-key accessor on every builtin function the receiver may
    // be (the CASCADE rule: no any-key write onto a builtin object the
    // key does not reach).
    let bfn = matches!(m.toks[origin as usize], TokKind::BuiltinFn(_)) && !m.acc_bfn_sabotage;
    let realm = own
        && c.spread.is_empty()
        && (bfn
            || matches!(
                m.toks[origin as usize],
                TokKind::Builtin(_) | TokKind::NativeProto(..)
            ));
    let lit = realm && m.call_lit.contains_key(&call);
    if modeled || own {
        let key = if own && !lit {
            m.atom(crate::STAR_KEY)
        } else {
            key
        };
        let kind = match (own, realm) {
            (false, _) => 0u8,
            (true, false) => 1,
            (true, true) => 2,
        };
        // One holder per (call, own, setter): the rules below read the
        // holder's tokens as they come (ThisFrom edges from it, Accessor
        // installs on each), and the call's key and arguments are the
        // same for every receiver, so a receiver of the same call is one
        // more token of that holder, not a copy of its rules. Generation in
        // an inert body (D2) makes its own: its rules wait for the body's
        // activation, and a receiver outside it must not wait with them.
        #[cfg(test)]
        let packet = m.packet_scope.is_some();
        #[cfg(not(test))]
        let packet = false;
        let memo = !packet && !m.gen_inert(m.cur_fn);
        if let Some(&holder) = m.annexb_holders.get(&(call, kind, setter)).filter(|_| memo) {
            m.add_tok(holder, origin);
            return;
        }
        let holder = m.node_l("annexb-holder");
        if memo {
            m.annexb_holders.insert((call, kind, setter), holder);
        }
        m.add_tok(holder, origin);
        if own {
            // The getter / setter runs with `this` = the receiver.
            for &f in c.args_from(1).iter().take(1).chain(&c.spread) {
                m.cons(f, Cons::ThisFrom { recv: holder });
            }
        }
        if realm && !lit {
            m.cons(
                c.args[0],
                Cons::AccessorKeyed {
                    holder,
                    f: c.args[1],
                    setter,
                },
            );
            return;
        }
        // The define itself, as `Object.defineProperty` with an accessor
        // descriptor makes it (B.2.2.2 / B.2.2.3 step 5 and 20.1.2.4 step 4
        // are the same DefinePropertyOrThrow, 7.3.8 -> 10.1.6.3
        // ValidateAndApplyPropertyDescriptor): a key the receiver holds as
        // data becomes an accessor, so no layout that holds it as a data
        // slot stands (`Cons::DefineKey`, rule D3). Without it a read of a
        // key present at birth kept its data value alone.
        if modeled {
            let reason = m.reason("E5 __defineGetter__/__defineSetter__");
            let star = m.atom(crate::STAR_KEY);
            m.define_on.insert((holder, key, false));
            if !c.spread.is_empty() {
                m.cons(
                    holder,
                    Cons::Hard {
                        kind: Hard::E5DefineProperty,
                        reason,
                    },
                );
            } else if key == star {
                // ToPropertyKey of a key decided at the solve: by receiver
                // and key, as a define under a computed key
                // (`Model::define_computed_key`). Its accessor installs
                // the function; there is no value. Under a key that stays
                // unknown it is one accessor of unknown code
                // (R-ANNEXB-ANY, `Model::unknown_annexb_accessor`).
                let f = m.node_l("annexb-define-fn");
                m.edge(c.args[1], f);
                let none = m.node_l("annexb-define-none");
                // `__defineSetter__` alone defines no getter (B.2.2.3
                // step 4: a descriptor with [[Set]] only).
                let (get, set) = match setter {
                    true => (m.prim_src(prim::UNDEF, "undef"), f),
                    false => (f, none),
                };
                let define = m.define_rule(crate::model::DefineAny {
                    o: holder,
                    key: c.args[0],
                    value: none,
                    get,
                    set,
                    site: u32::MAX,
                    reason,
                    accessor: true,
                    annexb: true,
                    desc: crate::model::NO_NODE,
                    en: crate::model::NO_NODE,
                });
                for n in [holder, c.args[0], f] {
                    m.cons(n, define);
                }
                return;
            } else {
                m.cons(
                    holder,
                    Cons::DefineKey {
                        key,
                        data: false,
                        reason,
                        // B.2.2.2 / B.2.2.3: { [[Enumerable]]: true }.
                        en: crate::model::NO_NODE,
                    },
                );
                if setter {
                    let get = m.prim_src(prim::UNDEF, "undef");
                    m.cons(holder, Cons::NoGetter { key, get });
                }
            }
        }
        // Spread positions are not retained in CallSite: any direct or
        // spread value may be argument 1, and its key is not known here.
        let direct = if c.spread.is_empty() {
            &c.args[1..2]
        } else {
            &c.args[..]
        };
        for &f in direct {
            m.cons(
                f,
                Cons::Accessor {
                    holder,
                    key,
                    setter,
                },
            );
        }
        for &spread in &c.spread {
            let f = m.spread_elems_of(spread);
            let key = m.atom(crate::STAR_KEY);
            m.cons(
                f,
                Cons::Accessor {
                    holder,
                    key,
                    setter,
                },
            );
        }
    } else {
        let r = m.reason("E5 __defineGetter__/__defineSetter__");
        m.mark_hard(origin, Hard::E5DefineProperty, r);
        let star = m.atom(crate::STAR_KEY);
        let ks = m.accessor_keys.entry(origin).or_default();
        if !ks.contains(&star) {
            ks.push(star);
        }
        m.escape(origin, r);
        let r = m.reason("E5 __defineGetter__ argument");
        for &f in c.args_from(1).iter().take(1).chain(&c.spread) {
            m.sink_node(f, r);
        }
    }
}

/// Is intrinsic prototype `t` one the runtime refuses every new key on
/// (`perry_abi::lock`: `Object.prototype`, `Function.prototype`)? Its image
/// members are locked too, so an accessor stands there under `constructor`
/// or not at all.
pub(crate) fn add_locked_proto(m: &Model, t: Tok) -> bool {
    use perry_abi::lock::{LockHolder, LockKey, LockMutation, refuses};
    let p = match m.toks[t as usize] {
        TokKind::ObjectProto => perry_abi::BuiltinProto::Object,
        TokKind::NativeProto(_, Some(BuiltinNs::Function)) => perry_abi::BuiltinProto::Function,
        _ => return false,
    };
    refuses(LockHolder::Proto(p), LockKey::Absent, LockMutation::Add)
}

/// Receiver shapes for which descriptor accessors have modeled holder groups.
pub(crate) fn accessor_receiver(m: &Model, t: Tok, key: Atom) -> bool {
    (matches!(
        m.toks[t as usize],
        TokKind::Obj(..) | TokKind::Func(..) | TokKind::Proto(_) | TokKind::ClassObj(_)
    ) || super::undeclared(m, t, key))
}

/// IsCallable (ECMA-262 7.2.3) of a token that is surely a function: a
/// program function, a bound function, a class, a native function, a
/// builtin constructor. ⊤ and every other token may be no
/// function.
pub(crate) fn surely_callable(m: &Model, t: Tok) -> bool {
    if t == TOP {
        return false;
    }
    match m.toks[t as usize] {
        // R-GEN-NOT-CALLABLE: a generator object is no function.
        TokKind::Func(..) => !m.generator_object(t),
        TokKind::BuiltinFn(_) | TokKind::Bound(_) | TokKind::ClassObj(_) => true,
        TokKind::Builtin(_) => m.toks.family(t) == Some(Family::Function),
        _ => false,
    }
}

/// Values that can supply a getter or setter. ProxyCreate (10.5.14)
/// preserves its target's [[Call]]. Keep the Proxy as the function value
/// so invocation uses its handler and descriptor queries return the Proxy.
pub(crate) fn accessor_callable(m: &Model, t: Tok) -> bool {
    match m.toks[t as usize] {
        TokKind::Top | TokKind::NativeProto(_, Some(BuiltinNs::Function)) => true,
        TokKind::Proxy(p) => m.proxies[p as usize].callable,
        _ => surely_callable(m, t),
    }
}
