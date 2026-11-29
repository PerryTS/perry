//! Namespace statics: the summary of a call of a builtin namespace's own
//! function (Object, Array, JSON, Promise, Reflect, timers and the rest).

use crate::builtins::*;

/// %Promise%.resolve / %Promise%.reject with this = %Promise% (ECMA-262
/// 27.2.4.7 PromiseResolve, 27.2.4.6 NewPromiseCapability and its reject
/// function): a fresh promise; `resolve` adopts the argument (a thenable's
/// `then` is called in a later job), `reject` makes the argument the
/// rejection value a `.catch` handler or an `await`'s throw arm reads.
fn promise_resolve_reject(m: &mut Model, name: &str, call: CallId) {
    let p = site_tmpl(m, call, "Promise");
    let v = promise_value(m, p);
    if let Some(a) = arg(m, call, 0) {
        if name == "resolve" {
            let r = promise_reason(m, p);
            adopt_r(m, call, a, v, r);
        } else {
            let r = promise_reason(m, p);
            m.edge(a, r);
        }
    } else {
        m.add_prim(v, prim::UNDEF);
    }
    ret_tok(m, call, p);
}

pub(in crate::builtins) fn ns_method(
    m: &mut Model,
    ns: BuiltinNs,
    name: Option<&str>,
    call: CallId,
) {
    crate::family_reach::namespace(m, ns, name);
    ns_method_inner(m, ns, name, call, false)
}

/// R-HOSTREPORT: a call that may register a process listener (`process.on`
/// and the other EventEmitter registrations on the one process object;
/// any event, a computed key may name the method) hands the listener what
/// the host reports and the process events.
pub(crate) fn process_listener_registered(m: &mut Model, call: CallId) {
    let (h, e) = (m.host_report, m.esc_raise);
    m.edge(h, e);
    // W-HOST: the listener is handed the process events too
    // (`Model::process_event`).
    let pe = m.process_event;
    m.edge(pe, e);
    // The listener itself runs with them (os_process_emitter.rs
    // `emit_process_uncaught_exception`: listener(err, origin), this =
    // process); another event name, or a computed one, may be any of
    // them. Its own throw is the host's to report.
    let c = m.calls[call as usize].clone();
    if let Some(&cb) = c.arg(1) {
        let arg = m.node_l("process-listener-arg");
        m.edge(h, arg);
        m.edge(pe, arg);
        let p = m.tok(TokKind::Builtin(BuiltinNs::Process));
        let this = m.node_l("process-listener-this");
        m.add_tok(this, p);
        let _ = collections::cb_call_in(m, call, cb, ThisArg::Node(this), vec![arg], h);
    }
}

pub(in crate::builtins) fn ns_method_inner(
    m: &mut Model,
    ns: BuiltinNs,
    name: Option<&str>,
    call: CallId,
    identified: bool,
) {
    // The step driver of an async function (perry-transform
    // generator/lower/async_step.rs, resume.rs) settles its promise with
    // `GlobalGet(0).reject(e)`. Codegen lowers a `resolve` / `reject` call on
    // the global sentinel to the runtime's function itself
    // (lower_call/console_promise.rs `try_lower_promise_static_call`:
    // `js_promise_resolved` / `js_promise_rejected`): it reads no binding of
    // the global object, so no store replaces it. That is %Promise%.reject /
    // .resolve with this = %Promise% (ECMA-262 27.2.4.6, 27.2.4.7): a fresh
    // promise settled by the argument; no program code runs at the call.
    if ns == BuiltinNs::Other {
        if let Some(n @ ("resolve" | "reject")) = name {
            m.diagnostic_builtin(call, |_| format!("Promise.{n}"));
            return promise_resolve_reject(m, n, call);
        }
    }
    if let Some(name) = name {
        if matches!(members::ns_member(ns, name), Some(Some(Mem::Fn)))
            || ns == BuiltinNs::Other && (identified || global_function(m, name))
        {
            m.diagnostic_builtin(call, |_| format!("{ns:?}.{name}"));
        }
    }
    // A solved call through the `node:vm` module object (`const vm =
    // require("vm"); (0, vm.runInNewContext)(src, ctx)`): its functions
    // compile and run source text, so interpreted code runs where this call
    // runs (DECISIONS 225/235), as at the HIR's direct `node:vm` call
    // (`gen_rest.rs`). Only a member the realm declares on `node:vm` is one
    // of them: a key it does not declare (`platform`, read through a
    // computed `require` that holds every builtin module object) is no vm
    // function. The realm does not say which of its members take a source,
    // so every declared member counts (`createContext` and `isContext`
    // too). A computed key may name any of them.
    if matches!(ns, BuiltinNs::Module(n) if same_builtin(n, "vm"))
        && name.is_none_or(|k| vm_member(m, k))
    {
        set_dyn_eval(m, "E14 node:vm");
    }

    // R-HOSTREPORT: a process listener ("uncaughtException",
    // "unhandledRejection": os_process_emitter.rs
    // `emit_process_uncaught_exception`, promise/rejection.rs
    // `report_unhandled`) is handed what the host reports. A call that may
    // register one (any event; a computed key may name the method) gives
    // the report to unknown code, as the listener is.
    if ns == BuiltinNs::Process
        && match name {
            None => true,
            Some(n) => matches!(
                n,
                "on" | "once" | "addListener" | "prependListener" | "prependOnceListener"
            ),
        }
    {
        process_listener_registered(m, call);
    }

    // A computed key may name any member, one no rule describes included
    // (the last arm); on the global object any host global (an unknown
    // function) and `Function` (E14), as a read under it holds them.
    let Some(name) = name else {
        if ns == BuiltinNs::GlobalThis {
            call_builtin_ns(m, BuiltinNs::Function, call);
        }
        return unknown_method_proto(
            m,
            call,
            &format!("argument of builtin {ns:?}[computed]"),
            None,
            true,
        );
    };
    // Unknown code holds the realm: it may have replaced this member of the
    // namespace (`native_protocol::realm_replaced`, the one write predicate).
    // The call is the realm's function below or unknown code, now or when
    // the realm comes to be held later in the solve (the replay). Every
    // namespace member call passes here, method and value call alike.
    {
        let t = m.tok(TokKind::Builtin(ns));
        let a = m.atom(name);
        if !builtin_function(m, t) && opaque_written(m, t, a, NativeMiss::Call(t, call)) {
            let prev = m.cur_this.replace(t);
            unknown_method(
                m,
                call,
                &format!("argument of builtin {ns:?}.{name} (unknown code may have replaced it)"),
            );
            m.cur_this = prev;
        }
    }
    // MATHB1B: the generic-arm call of a namespace pair naming this member
    // runs no model of the original: the pair's intrinsic arm is that call
    // (`Gen::namespace_pair`). A write that may have replaced the member
    // (above, and the stored values bound as callees) still binds here.
    if m.ns_pair_of(call)
        .is_some_and(|(pns, k)| pns == ns && m.atoms[k as usize] == name)
    {
        return;
    }
    // VALUE-CALL-MODELS: the eight Object statics run the direct call's steps.
    if object_statics::value_call(m, ns, name, call) {
        return;
    }
    match (ns, name) {
        (BuiltinNs::Other | BuiltinNs::Console, n)
            if host_of(ns, n, true) == Some(BuiltinNs::Console) =>
        {
            host_call(m, BuiltinNs::Console, n, n, call, |m| {
                console_args(m, call, n)
            })
        }
        // A stream method: the runtime's own, which hands its receiver to no
        // one; a listener it registers is called by the runtime (escaped).
        (BuiltinNs::Stdout | BuiltinNs::Stderr | BuiltinNs::Stdin, "write") => {
            host_call(m, ns, "write", crate::STAR_KEY, call, |m| {
                stream_write(m, ns, call)
            })
        }
        (BuiltinNs::Stdout | BuiltinNs::Stderr | BuiltinNs::Stdin, n) => {
            host_call(m, ns, n, n, call, |m| {
                unknown_method_proto(m, call, &format!("argument of host {ns:?}.{n}"), None, true)
            })
        }
        (BuiltinNs::Other, "setTimeout" | "setInterval" | "setImmediate" | "queueMicrotask") => {
            let c = m.calls[call as usize].clone();
            if !c.spread.is_empty() {
                return unknown_method(m, call, "spread timer arguments");
            }
            // HTML timers: ToLong(timeout); callback receives precisely
            // extra arguments, with the global this. Node uses the Timeout
            // as this, so retain that host possibility beside the global.
            let timer = site_tmpl(m, call, "Timer");
            let this = m.node_l("timer-this");
            m.add_tok(this, timer);
            let global = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
            m.add_tok(this, global);
            let timed = matches!(name, "setTimeout" | "setInterval");
            if timed {
                if let Some(&delay) = c.arg(1) {
                    string_methods::to_prim(m, delay, "timer timeout ToNumber");
                }
            }
            if let Some(&cb) = c.arg(0) {
                let args = if name == "queueMicrotask" {
                    vec![]
                } else {
                    c.args
                        .iter()
                        .skip(if timed { 2 } else { 1 })
                        .copied()
                        .collect()
                };
                let this_arg = if name == "queueMicrotask" {
                    ThisArg::Undef
                } else {
                    ThisArg::Node(this)
                };
                // R-JOBTHROW / R-HOSTREPORT: a throw of the callback goes to
                // the host (HTML 8.1.4.6 "report the exception"; perry
                // timer.rs `with_timer_uncaught_trap`), which no program
                // `catch` reads (`Model::host_report`).
                let host = m.host_report;
                let _ = collections::cb_call_in(m, call, cb, this_arg, args, host);
                // HTML also accepts string handlers (ToString), which may
                // run arbitrary script. Perry/Node only accept functions;
                // no object handler is retained in either case.
            }
            if name == "queueMicrotask" {
                ret_prim(m, call, prim::UNDEF);
            } else {
                ret_tok(m, call, timer);
                ret_prim(m, call, prim::NUM);
            }
        }
        (BuiltinNs::Other, "clearTimeout" | "clearInterval" | "clearImmediate") => {
            // HTML's long id conversion; Node's Timeout handle also has a
            // primitive id. Neither calls/retains surplus operands.
            if let Some(id) = arg(m, call, 0) {
                string_methods::to_prim(m, id, "clear timer id ToNumber");
            }
            ret_prim(m, call, prim::UNDEF);
        }
        // A call of the realm's `eval` function under any spelling that is
        // not a direct eval (`(0, eval)(s)`, `const e = eval; e(s)`,
        // `globalThis.eval(s)`, `eval?.(s)`) is an indirect eval: with the
        // interpreter linked it runs its string argument as global code
        // (`global_this_eval_thunk`), which reads and calls what the program
        // stored on the global object (DECISIONS 150/235), as a call of the
        // Function constructor does. Without the interpreter it runs no
        // program code.
        (BuiltinNs::Other, "eval") if m.interp_linked => {
            set_dyn_eval(m, "E14 indirect eval call");
            unknown_method(m, call, "E14 dynamic code");
        }
        // The runtime's `gc([force])`: the argument is ignored.
        (BuiltinNs::Other, "gc") => ret_prim(m, call, prim::UNDEF),
        // A method of the global object named by one of the runtime's global
        // functions is that function, which ignores `this`: the global object
        // is not handed to unknown code by the call (`global.gc()`). A key the
        // program may write onto the global object (now or later in the
        // solve) is the opaque call as well.
        (BuiltinNs::GlobalThis, n) if global_function(m, n) => {
            let g = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
            let a = m.atom(n);
            if opaque_written(m, g, a, NativeMiss::Call(g, call)) {
                let prev = m.cur_this.replace(g);
                unknown_method(m, call, &format!("argument of builtin GlobalThis.{n}"));
                m.cur_this = prev;
            } else {
                ns_method(m, BuiltinNs::Other, Some(n), call);
            }
        }
        // A process method whose effects the runtime declares at the body its
        // dispatch arm calls (`process.cwd`), reached through its function
        // value (`process.cwd?.()`, `const f = process.cwd; f()`): the
        // native is the bound method of the one process object, so the
        // declaration runs whatever `this` is, as the direct call does.
        (BuiltinNs::Process, n)
            if !m.unit_mode && effects::declared_member(&format!("process.{n}")).is_some() =>
        {
            let e = effects::declared_member(&format!("process.{n}")).expect("the guard found it");
            effects::run_function(m, e, call);
        }
        // WGPOST: `postMessage(v, t)`, a bare call on the global sentinel.
        // S8 (gen_call.rs) keeps it a member call only in a module a Worker
        // may run (`Model::worker_side`); on the main realm the name is
        // [[Get]](globalThis, "postMessage"), absent: a ReferenceError that
        // calls nothing. In the Worker it is the Worker global's own
        // `postMessage` (perry-stdlib worker_surface.rs
        // `install_web_worker_globals`, `web_worker_post_message`), which
        // ignores `this` and is Worker.postMessage's structured clone: its
        // model (`worker_post_message`). A write under the name by code the
        // model does not see (now, or later in the solve: the replay) is the
        // unknown call again. A program store under the name (named, or
        // under a key that may spell it: R-GLOBAL, program stores are
        // exact) replaces the native's property: [[Get]](globalThis,
        // "postMessage") reads it (`loads::tok_load`, the global's field of
        // a program-owned key), and the call calls it with `this` undefined
        // (ECMA-262 13.3.6.1 EvaluateCall, 9.1.1.4.6 GetBindingValue), as
        // the bare call of a module no Worker runs does (gen_call.rs S8).
        (BuiltinNs::Other, "postMessage")
            if !m.unit_mode
                && native_protocol::sentinel_user_global(m, "postMessage")
                && m.calls[call as usize].spread.is_empty() =>
        {
            let g = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
            let a = m.atom("postMessage");
            if opaque_written(m, g, a, NativeMiss::Call(g, call)) {
                let prev = m.cur_this.replace(g);
                unknown_method(m, call, "argument of builtin Other.postMessage");
                m.cur_this = prev;
            } else {
                collections::worker_post_message(m, call);
            }
            let c = m.calls[call as usize].clone();
            let stored = m.node_l("worker-global-stored");
            loads::tok_load(m, g, Key::Named(a), stored);
            let r = {
                let thrown = m.thrown;
                collections::cb_call_in(m, call, stored, ThisArg::Undef, c.args, thrown)
            };
            m.edge(r, c.ret);
        }
        // A global function the realm declares (`fetch`), while the global
        // holds it: what its declaration says. A write under the name (now,
        // or later in the solve: the replay) is the unknown call again.
        (BuiltinNs::Other, n) if !m.unit_mode && effects::declared_function(n).is_some() => {
            let e = effects::declared_function(n).expect("the guard found it");
            let g = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
            let a = m.atom(n);
            if opaque_written(m, g, a, NativeMiss::Call(g, call)) {
                let prev = m.cur_this.replace(g);
                unknown_method(m, call, &format!("argument of builtin Other.{n}"));
                m.cur_this = prev;
            } else {
                effects::run_function(m, e, call);
            }
        }
        (
            BuiltinNs::Other,
            "parseInt" | "parseFloat" | "isNaN" | "isFinite" | "encodeURIComponent"
            | "decodeURIComponent" | "encodeURI" | "decodeURI" | "escape" | "unescape" | "atob"
            | "btoa" | "String" | "Number" | "Boolean" | "BigInt",
        ) => {
            // ECMA-262 19.2.2-19.2.6, B.2.1, 20.3.1.1, 21.1.1.1, 21.2.1.1,
            // 22.1.1.1; HTML atob/btoa (DOMString): each converts its
            // arguments by ToString / ToNumber (ToPrimitive on an object),
            // `Boolean` by ToBoolean (no call); the result kind is fixed.
            if name != "Boolean" {
                implicit_args(m, call, "ToPrimitive", Protocol::ToPrimitive);
            }
            let p = match name {
                "parseInt" | "parseFloat" | "Number" => prim::NUM,
                "isNaN" | "isFinite" | "Boolean" => prim::BOOL,
                "BigInt" => prim::BIGINT,
                _ => prim::STR,
            };
            ret_prim(m, call, p);
        }
        // EnumerableOwnProperties(key) and GetOwnPropertyKeys(string) are
        // Strings, GetOwnPropertyKeys(symbol) Symbols (ECMA-262 20.1.2.18,
        // 20.1.2.10, 20.1.2.11; a Proxy's `ownKeys` result is filtered by
        // type, 10.5.11).
        (BuiltinNs::Object, "keys" | "getOwnPropertyNames" | "getOwnPropertySymbols") => {
            let pb = site_tmpl(m, call, "keys");
            let fa = m.field_any(pb);
            match (name, arg(m, call, 0)) {
                // Rule PK: the own names of the argument.
                ("getOwnPropertyNames", Some(o)) => m.cons(o, Cons::OwnNames { dst: fa }),
                // Rule EK: its own enumerable String keys (7.3.23).
                ("keys", Some(o)) => m.cons(o, Cons::OwnKeys { dst: fa }),
                ("getOwnPropertySymbols", _) => m.add_prim(fa, prim::SYMBOL),
                _ => m.add_prim(fa, prim::STR),
            }
            ret_tok(m, call, pb);
        }
        (BuiltinNs::Object, "values") => {
            let arr = site_tmpl(m, call, "Array");
            let fa = m.field_any(arr);
            // Own enumerable values only (EnumerableOwnProperties): no
            // inherited member is among them.
            if let Some(o) = arg(m, call, 0) {
                m.cons(o, Cons::OwnValues { dst: fa });
            }
            m.add_prim(fa, prim::STR);
            ret_tok(m, call, arr);
        }
        // Each entry is CreateArrayFromList(« key, value ») (ECMA-262 7.3.23
        // step 4.a.ii.2.b), a new ordinary Array: index 0 the key (rule EK,
        // `Cons::OwnKeys`), index 1 the value, each its own slot, as
        // `Gen` models a direct `Object.entries` call.
        (BuiltinNs::Object, "entries") => {
            let arr = site_tmpl(m, call, "Array");
            let fa = m.field_any(arr);
            if let Some(o) = arg(m, call, 0) {
                let pair = site_tmpl_born(m, call, "entry", true, false);
                if let Some(tm) = m.tmpl_of(pair) {
                    m.ordinary_arrays.insert(tm);
                }
                let ks = m.node_l("ownkeys");
                m.cons(o, Cons::OwnKeys { dst: ks });
                let k0 = m.index_slot(pair, 0);
                m.edge(ks, k0);
                let vs = m.node_l("ownvalues");
                m.cons(o, Cons::OwnValues { dst: vs });
                let v1 = m.index_slot(pair, 1);
                m.edge(vs, v1);
                m.add_tok(fa, pair);
            }
            ret_tok(m, call, arr);
        }
        (BuiltinNs::Object, "freeze" | "seal" | "preventExtensions") => {
            if let Some(o) = arg(m, call, 0) {
                let r = m.reason("E8 Object.freeze (as a value call)");
                let kind = match name {
                    "freeze" => Hard::E8Freeze,
                    "seal" => Hard::E8Seal,
                    _ => Hard::E8PreventExtensions,
                };
                m.cons(o, Cons::Hard { kind, reason: r });
                let ret = m.calls[call as usize].ret;
                m.edge(o, ret);
            }
        }
        (BuiltinNs::Object, "is") => {
            for i in 0..2 {
                if let Some(a) = arg(m, call, i) {
                    m.identity(a, IdentityRoute::ObjectIs);
                }
            }
            ret_prim(m, call, prim::BOOL);
        }
        (BuiltinNs::Object, "isFrozen" | "isSealed" | "isExtensible") => {
            if let Some(o) = arg(m, call, 0) {
                is_extensible_ops(m, o, name != "isExtensible");
            }
            ret_prim(m, call, prim::BOOL);
        }
        // 20.1.2.13: ToObject(O), ToPropertyKey(P), then O.[[GetOwnProperty]](P):
        // a Proxy's `getOwnPropertyDescriptor` trap runs.
        (BuiltinNs::Object, "hasOwn") => {
            if let Some(o) = arg(m, call, 0) {
                let idx = arg(m, call, 1).unwrap_or(NO_NODE);
                m.cons(
                    o,
                    Cons::OwnProp {
                        key: Key::any(),
                        idx,
                    },
                );
            }
            ret_prim(m, call, prim::BOOL);
        }
        // Only a call with a spread argument (`object_statics::value_call`
        // models every other). Neither reads the this value (ECMA-262
        // 20.1.2.2, 20.1.2.23, 28.1.13): it is given to no one.
        (BuiltinNs::Object, "create") => unknown_method_at(
            m,
            call,
            "argument of builtin Object.create",
            Some(0),
            Recv::Ignored,
        ),
        (BuiltinNs::Object | BuiltinNs::Reflect, "setPrototypeOf") => unknown_method_at(
            m,
            call,
            &format!("argument of builtin {ns:?}.setPrototypeOf"),
            Some(1),
            Recv::Ignored,
        ),
        (BuiltinNs::Object, "getPrototypeOf") | (BuiltinNs::Reflect, "getPrototypeOf") => {
            if let Some(o) = arg(m, call, 0) {
                let ret = m.calls[call as usize].ret;
                m.cons(o, Cons::ProtoOf { dst: ret });
            }
        }
        (BuiltinNs::Object, "assign") => {
            let c = m.calls[call as usize].clone();
            if let Some(&target) = c.arg(0) {
                // ECMA-262 20.1.2.1 step 1: `to` is ToObject(target), the
                // result; the sources copy into it.
                let t = to_object(m, target, call);
                let site = m.anon_post_site("Object.assign (value call)");
                m.stores[site as usize].assign = true;
                for &s in c.args_from(1).iter() {
                    m.cons(s, Cons::Spread { into: t, site });
                }
                for &s in &c.spread {
                    let inner = m.node_l("assign-src");
                    let ek = m.elem_key();
                    m.cons(
                        s,
                        Cons::Load {
                            key: ek,
                            dst: inner,
                        },
                    );
                    m.cons(inner, Cons::Spread { into: t, site });
                }
                m.edge(t, c.ret);
            }
        }
        (BuiltinNs::Array, "isArray") => ret_prim(m, call, prim::BOOL),
        (BuiltinNs::Array, "from" | "of") => {
            let arr = site_tmpl(m, call, "Array");
            let fa = m.field_any(arr);
            let vals = all_arg_values(m, call);
            if name == "of" {
                m.edge(vals, fa);
            } else {
                // ECMA-262 23.1.2.1: an iterable is iterated; an array-like
                // (no `@@iterator`) is read at its indices below `length`.
                let it = iterate(m, call, vals);
                m.edge(it, fa);
                let ek = m.elem_key();
                m.cons(vals, Cons::Load { key: ek, dst: fa });
            }
            // A map function is called with each element.
            if let Some(f) = arg(m, call, 1) {
                let ret = m.node_l("from-map");
                let num = m.node_l("num");
                m.add_prim(num, prim::NUM);
                let call2 = m.calls.len() as CallId;
                if m.solver_call_keyed(
                    call,
                    (crate::summary::MK_FROM_MAP, 0, 0),
                    Some(f),
                    CallSite {
                        first_arg_fixed: false,
                        spread_pos: None,
                        this: ThisArg::Undef,
                        args: vec![fa, num],
                        spread: vec![],
                        ret,
                        site: call2,
                        region: m.calls[call as usize].region,
                    },
                )
                .is_some()
                {
                    m.cons(f, Cons::Call { call: call2 });
                }
                m.edge(ret, fa);
            }
            ret_tok(m, call, arr);
            // IsConstructor(C) (23.1.2.1 step 4, 23.1.2.3 step 4): the
            // result is Construct(C) of the `this` value, with «len» (an
            // array-like source, `of`) or no argument (an iterable).
            let c = m.calls[call as usize].clone();
            let this = match c.this {
                ThisArg::Node(n) => Some(n),
                ThisArg::Tok(t) => {
                    let n = m.node_l("from-this");
                    m.add_tok(n, t);
                    Some(n)
                }
                ThisArg::Undef => None,
            };
            if let Some(this) = this {
                let len = m.node_l("from-length");
                m.add_prim(len, prim::NUM | prim::UNDEF);
                let made = m.node_l("from-constructed");
                let mc = m.solver_call_keyed(
                    call,
                    (crate::summary::MK_FROM_CONSTRUCT, 0, 0),
                    Some(this),
                    CallSite {
                        first_arg_fixed: false,
                        spread_pos: None,
                        this: ThisArg::Undef,
                        args: vec![len],
                        spread: vec![],
                        ret: made,
                        site: c.site,
                        region: m.calls[call as usize].region,
                    },
                );
                construct_into(m, this, mc, arr, made, c.ret);
            }
        }
        (BuiltinNs::Json, "stringify") => {
            // The value is serialized; a replacer is called back.
            let c = m.calls[call as usize].clone();
            let r = m.reason("JSON.stringify value");
            let rr = m.reason("JSON.stringify replacer");
            for (i, &a) in c.args.iter().enumerate() {
                let (reason, proto) = if i == 0 {
                    (r, Protocol::Json)
                } else {
                    (rr, Protocol::Any)
                };
                m.cons(
                    a,
                    Cons::Implicit {
                        reason,
                        proto,
                        region: m.thrown,
                    },
                );
            }
            for &a in &c.spread {
                m.cons(
                    a,
                    Cons::Implicit {
                        reason: rr,
                        proto: Protocol::Any,
                        region: m.thrown,
                    },
                );
            }
            // A replacer function is called back (`json_replacer_calls`).
            if m.reach_json_replacer && (c.args.len() > 1 || !c.spread.is_empty()) {
                let holder = site_tmpl(m, call, "json");
                m.json_replacer_builtin_call(call, holder);
            }
            ret_prim(m, call, prim::STR | prim::UNDEF);
        }
        (BuiltinNs::Json, "parse") => {
            implicit_args(m, call, "JSON.parse text", Protocol::ToPrimitive);
            let reviver = arg(m, call, 1).is_some();
            let positions = !reviver && m.json_positions;
            let (j, ja) = json_value(m, call, positions, reviver);
            let fa = m.field_any(j);
            ret_tok(m, call, j);
            ret_tok(m, call, ja);
            ret_prim(m, call, if reviver { prim::ALL } else { prim::JSON });
            if let Some(rv) = arg(m, call, 1) {
                // reviver(key, value) with `this` = the holder, an object
                // or an array
                let ret = m.calls[call as usize].ret;
                let s = m.node_l("str");
                m.add_prim(s, prim::STR);
                for (hi, holder) in [j, ja].into_iter().enumerate() {
                    let call2 = m.calls.len() as CallId;
                    let _call2 = m.chain_call(
                        call,
                        hi as u32,
                        rv,
                        CallSite {
                            first_arg_fixed: false,
                            spread_pos: None,
                            this: ThisArg::Tok(holder),
                            args: vec![s, fa],
                            spread: vec![],
                            ret,
                            site: call2,
                            region: m.calls[call as usize].region,
                        },
                        move |m, tg, call2| m.cons(tg, Cons::Call { call: call2 }),
                    );
                }
                m.edge(ret, fa);
                let fja = m.field_any(ja);
                m.edge(ret, fja);
            }
        }
        // Every Math function returns a Number (ECMA-262 Math).
        (BuiltinNs::Math, _) => {
            implicit_args(m, call, "ToPrimitive", Protocol::ToPrimitive);
            ret_prim(m, call, prim::NUM);
        }
        // The `Number.is*` predicates test the operand's type (ECMA-262
        // 21.1.2.2-21.1.2.5): a Boolean, nothing converted.
        (BuiltinNs::Number, "isFinite" | "isInteger" | "isNaN" | "isSafeInteger") => {
            ret_prim(m, call, prim::BOOL)
        }
        // 21.1.2.12/13 (%parseFloat%, %parseInt%): ToString, a Number.
        (BuiltinNs::Number, "parseFloat" | "parseInt") => {
            implicit_args(m, call, "ToPrimitive", Protocol::ToPrimitive);
            ret_prim(m, call, prim::NUM);
        }
        // 22.1.2.1/2: ToNumber of each code unit / point, a String.
        (BuiltinNs::String, "fromCharCode" | "fromCodePoint") => {
            implicit_args(m, call, "ToPrimitive", Protocol::ToPrimitive);
            ret_prim(m, call, prim::STR);
        }
        // 21.2.2.1/2: ToIndex of `bits`, ToBigInt of the value, a BigInt.
        (BuiltinNs::BigInt, "asIntN" | "asUintN") => {
            implicit_args(m, call, "ToPrimitive", Protocol::ToPrimitive);
            ret_prim(m, call, prim::BIGINT);
        }
        // `String.raw` (22.1.2.4, `string_methods::string_raw`): a String.
        (BuiltinNs::String, "raw") => {
            let c = m.calls[call as usize].clone();
            let cooked = m.node_l("String.raw-template");
            let subs = m.node_l("String.raw-substitution");
            if let Some(&a0) = c.args.first() {
                m.edge(a0, cooked);
            }
            for &a in c.args.iter().skip(1) {
                m.edge(a, subs);
            }
            let ek = m.elem_key();
            for &s in &c.spread {
                m.cons(s, Cons::Load { key: ek, dst: subs });
                if c.args.is_empty() {
                    m.cons(
                        s,
                        Cons::Load {
                            key: ek,
                            dst: cooked,
                        },
                    );
                }
            }
            string_methods::string_raw(m, cooked, subs);
            ret_prim(m, call, prim::STR);
        }
        (BuiltinNs::Number, _) if name == "raw" => {
            // `String.raw` reads `raw` and its elements.
            implicit_args(m, call, "String.raw template", Protocol::Any);
            ret_prim(m, call, prim::ALL);
            let pb = site_tmpl(m, call, "primbox");
            ret_tok(m, call, pb);
        }
        (BuiltinNs::Number | BuiltinNs::BigInt, _) | (BuiltinNs::String, _) => {
            implicit_args(m, call, "ToPrimitive", Protocol::ToPrimitive);
            ret_prim(m, call, prim::ALL);
            if name == "raw" || name == "split" {
                let pb = site_tmpl(m, call, "primbox");
                ret_tok(m, call, pb);
            }
        }
        (BuiltinNs::Symbol, _) => {
            implicit_args(m, call, "ToString", Protocol::ToPrimitive);
            ret_prim(m, call, prim::SYMBOL | prim::STR | prim::UNDEF);
        }
        (BuiltinNs::Promise, "resolve" | "reject") => promise_resolve_reject(m, name, call),
        (BuiltinNs::Promise, "all" | "allSettled" | "race" | "any") => {
            let p = site_tmpl(m, call, "Promise");
            let v = promise_value(m, p);
            let arr = site_tmpl(m, call, "Array");
            let fa = m.field_any(arr);
            // ECMA-262 27.2.4.1 ff.: the iterable is iterated
            // (GetIterator); its values are the items.
            // `Promise.all([e0, …, en-1])` over a literal: the literal is
            // fresh, only the iteration holds it and %ArrayIteratorPrototype%
            // is locked, so item `i` is `ei`; its resolve element function
            // writes index `i` of the result only (27.2.4.1.2 step 8, 27.2.4.1.3).
            let lit = match (
                name,
                m.calls[call as usize].spread.is_empty(),
                arg(m, call, 0),
            ) {
                ("all", true, Some(a)) if promise_all_index() => m.lit_elems_at(call, a),
                _ => None,
            };
            // 27.2.4.1-5: the settle functions of a run are born with its
            // result promise: internal fields of the promise.
            let settled = {
                let a = effects::internal_atom(m, "PromiseAllSettled");
                m.field(p, a)
            };
            // R-JOBTHROW: an item's rejection goes where the combinator
            // sends it (27.2.4.1.2 / .2.2 / .3.1 / .5.1): `all` and `race`
            // reject their promise with it, `allSettled` records it, `any`
            // collects it into the AggregateError's errors; never the
            // shared thrown cell.
            let item_rej = {
                let a = effects::internal_atom(m, "PromiseAllItemReason");
                m.field(p, a)
            };
            if let Some(els) = lit {
                for (i, e) in els.into_iter().enumerate() {
                    let s = {
                        let a = effects::internal_atom(m, &format!("PromiseAllSettled{i}"));
                        m.field(p, a)
                    };
                    adopt_r(m, call, e, s, item_rej);
                    m.edge(s, settled);
                    let slot = m.index_slot(arr, i as u32);
                    m.edge(s, slot);
                }
            } else {
                let vals = all_arg_values(m, call);
                let items = iterate(m, call, vals);
                adopt_r(m, call, items, settled, item_rej);
                m.edge(settled, fa);
            }
            if name == "allSettled" {
                // {status, value|reason} records
                let rec = site_tmpl(m, call, "settledRecord");
                let rfa = m.field_any(rec);
                m.edge(settled, rfa);
                let thrown = m.thrown;
                m.edge(thrown, rfa);
                m.edge(item_rej, rfa);
                m.add_prim(rfa, prim::STR);
                m.add_tok(fa, rec);
            }
            if name == "all" || name == "allSettled" {
                m.add_tok(v, arr);
            } else {
                m.edge(settled, v);
            }
            if name == "all" || name == "race" {
                let r = promise_reason(m, p);
                m.edge(item_rej, r);
            }
            if name == "any" {
                // Every item rejected: an AggregateError whose `errors` are
                // the reasons (rejections are what `thrown` holds).
                let e = error_tok(m, call);
                let errs = site_tmpl(m, call, "Array");
                let efa = m.field_any(errs);
                let thrown = m.thrown;
                m.edge(thrown, efa);
                m.edge(item_rej, efa);
                let ea = m.atom("errors");
                let f = m.field(e, ea);
                m.add_tok(f, errs);
                m.add_tok(thrown, e);
                let r = promise_reason(m, p);
                m.add_tok(r, e);
            }
            ret_tok(m, call, p);
        }
        // An Array of the target's own keys.
        (BuiltinNs::Reflect, "ownKeys") => {
            implicit_args(m, call, "ToPropertyKey", Protocol::ToPrimitive);
            let pb = site_tmpl(m, call, "arraybox");
            let fa = m.field_any(pb);
            // P-PROTOKEY: its Strings are reflective keys.
            m.add_prim(fa, prim::SYMBOL);
            let set = m.reflective_key_strs();
            m.add_s(fa, &[], prim::STR, set);
            ret_tok(m, call, pb);
        }
        (BuiltinNs::Reflect, "has") => {
            implicit_args(m, call, "ToPropertyKey", Protocol::ToPrimitive);
            ret_prim(m, call, prim::BOOL);
        }
        // `TypeError.captureStackTrace` is `Error`'s, read through the chain.
        (
            BuiltinNs::Error | BuiltinNs::NativeError(_) | BuiltinNs::AggregateError,
            "captureStackTrace",
        ) => {
            // E21: a writer of `stack` on the target. The runtime installs a
            // lazy `stack` GETTER (`install_lazy_stack_accessor`), an
            // accessor definition like `defineProperty` (E5): the slot no
            // longer holds the value, so the target is HARD.
            if let Some(o) = arg(m, call, 0) {
                let r = m.reason("E21 Error.captureStackTrace installs a stack accessor");
                m.cons(
                    o,
                    Cons::Hard {
                        kind: Hard::E5DefineProperty,
                        reason: r,
                    },
                );
                let a = m.atom("stack");
                let s = m.node_l("stack");
                m.add_prim(s, prim::STR);
                let site = m.anon_post_site("Error.captureStackTrace");
                m.cons(
                    o,
                    Cons::Store {
                        key: Key::Named(a),
                        src: s,
                        site,
                        region: m.thrown,
                    },
                );
            }
            ret_prim(m, call, prim::UNDEF);
        }
        // `Function.call(t, ...)` is the constructor's call on the rest.
        (BuiltinNs::Function, "call") if !function_ctor_runs_code(m, call, 1, false) => {}
        (BuiltinNs::Function, "call" | "apply" | "bind") => {
            // `Function.call(...)`: the Function constructor runs (E14).
            set_dyn_eval(m, "E14 Function(...) value call");
            unknown_method(m, call, "E14 dynamic code");
        }
        (BuiltinNs::Function, _) => {
            // Not a method of the Function constructor (TypeError).
        }
        // `ArrayBuffer.isView(a)` (ECMA-262 25.1.5.1): a Boolean; it reads
        // only the argument's [[ViewedArrayBuffer]] slot and runs no code.
        (BuiltinNs::ArrayBuffer, "isView") => ret_prim(m, call, prim::BOOL),
        // The Date statics called through the constructor (a program that
        // writes one of them lowers each call as `Date.m(…)`, perry-hir
        // `try_patched_builtin_call`): the realm's own functions, the steps
        // of the intrinsic forms (`Expr::DateNow` / `DateParse` / `DateUtc`,
        // gen_rest.rs; perry-runtime date_proto_thunks.rs
        // `date_now_static` / `date_parse_static` / `date_utc_static`).
        // ECMA-262 21.4.3.1 `now`: a Number, no argument read, `this`
        // ignored. 21.4.3.2 `parse`: ToString of the one operand. 21.4.3.4
        // `UTC`: ToNumber of each component. A value the program stored
        // under the key is bound as the callee besides (the ordinary read),
        // and a write unknown code may make holds the realm where the read
        // gives ⊤.
        (BuiltinNs::Date, "now") => ret_prim(m, call, prim::NUM),
        (BuiltinNs::Date, "parse" | "UTC") => {
            implicit_args(m, call, "ToPrimitive", Protocol::ToPrimitive);
            ret_prim(m, call, prim::NUM);
        }
        // A key the namespace's description (its own keys and its chain)
        // declares absent is no method (TypeError); one the program added
        // is the receiver's own field or chain value (`method_on`).
        (_, n) if members::ns_member(ns, n) == Some(None) => {}
        // A reached call of the native `createHook`: the hook it makes may
        // be enabled, and its `init` (unknown code: createHook is otherwise
        // undeclared) gets every value declared `async_resource`.
        (BuiltinNs::Module("node:async_hooks"), "createHook") => {
            async_hook_may_run(m, "a reached call of async_hooks.createHook");
            unknown_method_proto(
                m,
                call,
                "argument of builtin node:async_hooks.createHook",
                None,
                true,
            )
        }
        // %TypedArray%.from / .of (ECMA-262 23.2.2.1 step 2, 23.2.2.2
        // step 3): a this value that is no constructor (IsConstructor,
        // 7.2.4) is a TypeError before any step reads an argument: no code
        // runs, nothing is handed on, the realm is not held.
        (BuiltinNs::TypedArray | BuiltinNs::TypedArrayKind(_), "from" | "of")
            if this_no_constructor(m, call) => {}
        // A host object no namespace model describes (`ns_statics` lists no
        // members: the global object, `process`, `require`, a host namespace
        // or node module object such as `Atomics`, `Intl`, `node:fs`), under
        // a key no arm above models: a method call on it (a program call, a
        // protocol's lookup such as SerializeJSONProperty's `toJSON`,
        // ECMA-262 25.5.2.2 step 2) is EvaluateCall's GetV then Call
        // (13.3.6.1, 7.3.20): it calls what [[Get]] of the key reads, which
        // the realm declaration answers for every key in whole-program mode
        // (`loads::tok_load`, REALMVAL: a key it lacks reads `undefined`, or
        // what a write stored). A call of the member's own value
        // (`identified`) is that value's call, not a lookup.
        (_, n) if !identified && declaration_answers_keys(m, ns) => {
            let t = m.tok(TokKind::Builtin(ns));
            let a = m.atom(n);
            m.call_read_member(t, Key::Named(a), call)
        }
        (_, n) => {
            let recv = if statics_ignore_this(ns) && members::ns_own_fn(ns, n) {
                Recv::Ignored
            } else {
                Recv::Own
            };
            unknown_method_at(
                m,
                call,
                &format!("argument of builtin {ns:?}.{n}"),
                None,
                recv,
            )
        }
    }
}

/// A namespace none of whose own static functions reads the this value:
/// `Object` (ECMA-262 20.1.2), `Reflect` (28.1), `Math` (21.3.2) and `JSON`
/// (25.5). Such a static called as a value with any receiver (a field
/// holding it, called as its object's method; the ToPrimitive call of
/// `toString` / `valueOf`) does what the plain call does: the receiver is
/// given to no one. Not `Array.from` / `of`, `Promise.*` or
/// `%TypedArray%.from` / `of`, which construct with the this value; and a
/// member found on the namespace's chain (`Function.prototype.call`) is no
/// own static.
/// The this value of `call` is no constructor: the receiver token the call
/// runs on (given to the call, or the call's own `ThisArg::Tok`, as a
/// model's call has it) is an object without [[Call]]
/// (`Model::no_call_tok`), or the call has no receiver (`undefined`).
fn this_no_constructor(m: &Model, call: CallId) -> bool {
    match (m.cur_this, &m.calls[call as usize].this) {
        (Some(t), _) | (None, &ThisArg::Tok(t)) => m.no_call_tok(t),
        (None, ThisArg::Undef) => true,
        (None, ThisArg::Node(_)) => false,
    }
}

fn statics_ignore_this(ns: BuiltinNs) -> bool {
    matches!(
        ns,
        BuiltinNs::Object | BuiltinNs::Reflect | BuiltinNs::Math | BuiltinNs::Json
    )
}

/// The per-index rule for `Promise.all` over an array literal, OFF by
/// default (`PERRY_FACTS_PROMISE_ALL_INDEX=1`: on). Off, the result is one
/// merged element set as for any iterable. On, the three.js skin solve
/// keeps its proven sites but its maker trees deepen (one GLTFLoader
/// per-primitive Mesh holds 10,942 objects instead of 278, work 103M ->
/// past the 285M bound; BATCHB31): the rule waits for that cost's fix.
fn promise_all_index() -> bool {
    crate::provenance::env("PERRY_FACTS_PROMISE_ALL_INDEX").as_deref() == Some("1")
}
