//! Namespace statics: the summary of a call of a builtin namespace's own
//! function (Object, Array, JSON, Promise, Reflect, timers and the rest).

use crate::builtins::*;

mod array_from;
mod json;
mod promise_combinators;
mod timers;
mod typed_array_from;
use array_from::{array_from, array_from_async};
use json::{json_parse, json_stringify};
use promise_combinators::promise_combinator;
use timers::{clear_timer, timer_call};
use typed_array_from::{this_kind, typed_array_from};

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

/// The `this` of a Promise static call, as a node; `None` when it is
/// `%Promise%` or absent.
fn combinator_this(m: &mut Model, call: CallId) -> Option<NodeId> {
    let promise_tok = m.tok(TokKind::Builtin(BuiltinNs::Promise));
    let c = m.calls[call as usize].clone();
    Some(match (m.cur_this, c.this) {
        (Some(t), _) if t == promise_tok => return None,
        (Some(t), _) => {
            let n = m.node_l("promise-cap-this");
            m.add_tok(n, t);
            n
        }
        (None, ThisArg::Tok(t)) if t == promise_tok => return None,
        (None, ThisArg::Tok(t)) => {
            let n = m.node_l("promise-cap-this");
            m.add_tok(n, t);
            n
        }
        (None, ThisArg::Node(n)) => n,
        (None, ThisArg::Undef) => return None,
    })
}

/// ECMA-262 27.2.1.5 NewPromiseCapability(C): a Promise static called with a
/// constructor `this` other than `%Promise%` (`Promise.resolve.call(C, v)`,
/// `Promise.all.call(Z, [])`, `Sub.resolve(v)`) runs `new C(executor)` using
/// the modeled capability executor so `resolve`/`reject` callbacks receive the
/// `settled` value and the `rejected` reason without leaking `TOP`. Returns
/// the node holding the capability's promise, the object `new C` made, which
/// `resolve`, `reject` and the combinators return (27.2.4.7.1 PromiseResolve,
/// 27.2.4.1 step 9); `None` when `this` is `%Promise%`.
fn promise_capability_this(
    m: &mut Model,
    call: CallId,
    settled: NodeId,
    rejected: NodeId,
) -> Option<NodeId> {
    let this = combinator_this(m, call)?;
    let c = m.calls[call as usize].clone();
    let executor = collections::capability_executor(m, call, settled, rejected);
    let ex = m.node_l("promise-cap-executor");
    m.add_tok(ex, executor);
    let made = m.node_l("promise-cap-made");
    if let Some(mc) = m.solver_call_keyed(
        call,
        (crate::summary::MK_PROMISE_CAP, 0, 0),
        Some(this),
        CallSite {
            arg_list: crate::model::ArgList::Complete,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Undef,
            args: vec![ex],
            spread: vec![],
            ret: made,
            site: c.site,
            region: m.calls[call as usize].region,
            fwd_of: None,
        },
    ) {
        m.promise_cap_calls.insert(mc);
        m.cons(this, Cons::NewProgram { call: mc });
    }
    Some(made)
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

/// R-PROCLISTEN: a call that may register a process listener (`process.on`
/// and the other EventEmitter registrations on the one process object; a
/// computed key may name the method). The listener is program code (or
/// whatever the listener argument holds: an unknown callee escapes its
/// arguments by the call rule itself); the host calls it with exactly what
/// the runtime passes when it emits the event (`process_host_args`), with
/// `this` undefined (`emit_process_event`: `plain_call_receiver`). Its own
/// throw is the host's to report. A registration hands nothing to unknown
/// code.
pub(crate) fn process_listener_registered(m: &mut Model, call: CallId) {
    let c = m.calls[call as usize].clone();
    let Some(&cb) = c.arg(1) else {
        return;
    };
    // The event name: a constant first argument (`Model::call_lit`, its
    // ToString), else any event.
    let event = match c.spread.is_empty() {
        true => m
            .call_lit
            .get(&call)
            .map(|&a| m.atoms[a as usize].to_string()),
        false => None,
    };
    let args = process_host_args(m, call, event.as_deref());
    let h = m.host_report;
    // Unknown events join deliveries.
    let list = match event.as_deref() {
        None => ArgList::Projected,
        Some(_) => ArgList::Complete,
    };
    collections::cb_run_in(m, call, cb, ThisArg::Undef, args, list, h);
}

/// `process.setUncaughtExceptionCaptureCallback(f)` and
/// `addUncaughtExceptionCaptureCallback(f)`: the host calls `f` with what it
/// reports as uncaught and nothing else, `this` undefined
/// (os_process_emitter.rs `offer_uncaught_exception`); the throw of `f` is
/// the host's to report.
fn process_capture_registered(m: &mut Model, call: CallId) {
    let Some(&cb) = m.calls[call as usize].arg(0) else {
        return;
    };
    let mut args = process_host_args(m, call, Some("uncaughtException"));
    args.truncate(1);
    let h = m.host_report;
    collections::cb_run_in(m, call, cb, ThisArg::Undef, args, ArgList::Complete, h);
}

/// The event names perry-runtime and perry-stdlib emit on the process
/// object with arguments, each a case of `process_host_args`, beside the
/// signals ([`is_signal_event`]). Every other name (`disconnect`, emitted with
/// no argument, and names the host never emits) gets nothing from the host.
/// `tests::process_listeners` derives the emitted names from the runtime
/// sources and checks them against this list.
pub(crate) const PROCESS_EVENTS_WITH_ARGS: &[&str] = &[
    "uncaughtException",
    "uncaughtExceptionMonitor",
    "unhandledRejection",
    "rejectionHandled",
    "exit",
    "beforeExit",
    "worker",
    "warning",
    "message",
    "workerMessage",
];

/// Whether `event` can name a signal: os/signal.rs gives every signal event
/// the name of its signal.
fn is_signal_event(event: &str) -> bool {
    event.starts_with("SIG")
}

/// What the host hands a process listener of `event` (`None`: any event)
/// when it emits it, by position:
/// - `uncaughtException`, `uncaughtExceptionMonitor`: (the reported value, the
///   origin) (os_process_emitter.rs `offer_uncaught_exception`); a rejection reason
///   that is no error is replaced by an Error the runtime makes
///   (`unhandled_rejection_error`);
/// - `unhandledRejection`: (reason, promise) (`report_unhandled`);
/// - `rejectionHandled`: (promise) (`emit_rejection_handled`);
/// - `exit`, `beforeExit`: (the exit code, a number);
/// - `worker`: (the Worker) (worker_surface.rs `emit_process_worker_event`);
/// - `warning`: (the warning: an Error the runtime makes, or the object the
///   program handed `process.emitWarning`) (env_misc.rs
///   `process_warning_callback`);
/// - `message`: (the IPC message) (ipc.rs `js_process_ipc_drain_impl`):
///   a JSON.parse tree, or under `serialization: "advanced"`, which the
///   parent process chooses, a structured clone (`v8_deserialize`): any
///   primitive and the clone tree (`clone_tree`, `%ProcessEventClone%`),
///   which may hold a Date;
/// - `workerMessage`: (the clone of the message, the sender's thread id)
///   (perry-stdlib worker_threads/direct_message.rs `deliver_worker_message`);
/// - a signal: (its name, its number) (os_process_emitter.rs
///   `js_process_signal_drain`);
/// - every other name: nothing.
///
/// The reported value and the promises are `Model::host_report` and
/// `Model::host_promises`; the Worker and the program's warnings are
/// `Model::process_event`.
fn process_host_args(m: &mut Model, call: CallId, event: Option<&str>) -> Vec<NodeId> {
    let is = |e: &str| event.is_none_or(|n| n == e);
    let frame = m.call_run(call);
    let a0 = m.node_l("process-listener-arg0");
    let a1 = m.node_l("process-listener-arg1");
    for n in [a0, a1] {
        m.nodes[n as usize].frame = frame;
    }
    let (h, hp, pe) = (m.host_report, m.host_promises, m.process_event);
    let mut len = 0;
    let uncaught = is("uncaughtException") || is("uncaughtExceptionMonitor");
    if uncaught || is("unhandledRejection") {
        m.edge(h, a0);
        // Any code can fail in the runtime (a stack overflow, a read of
        // `undefined`), and no throw site feeds those errors to `h`.
        let error = m.runtime_error();
        m.add_tok(a0, error);
        len = 2;
    }
    if uncaught {
        m.add_prim(a1, prim::STR);
    }
    if is("unhandledRejection") {
        m.edge(hp, a1);
    }
    if is("rejectionHandled") {
        m.edge(hp, a0);
        len = len.max(1);
    }
    if is("exit") || is("beforeExit") {
        m.add_prim(a0, prim::NUM);
        len = len.max(1);
    }
    if is("worker") {
        m.edge(pe, a0);
        len = len.max(1);
    }
    if is("warning") {
        let w = m.runtime_error();
        m.add_tok(a0, w);
        m.edge(pe, a0);
        len = len.max(1);
    }
    if is("message") || is("workerMessage") {
        for x in clone_tree(m, call) {
            m.add_tok(a0, x);
        }
        m.add_prim(a0, prim::ALL);
        len = len.max(1);
    }
    if is("workerMessage") {
        m.add_prim(a1, prim::NUM);
        len = 2;
    }
    if event.is_none_or(is_signal_event) {
        m.add_prim(a0, prim::STR);
        m.add_prim(a1, prim::NUM);
        len = 2;
    }
    debug_assert!(
        event.is_none_or(
            |e| (len > 0) == (is_signal_event(e) || PROCESS_EVENTS_WITH_ARGS.contains(&e))
        )
    );
    [a0, a1][..len].to_vec()
}

/// C5 on the one process object: the realm's `process` is an EventEmitter
/// whose emitter methods are bound to it (os_process_emitter.rs: each
/// ignores `this`; a registration, a removal and `setMaxListeners` return
/// the process object, `process_namespace_value`). A call of such a member,
/// by name or as its function value, runs the EventEmitter contract with
/// the process object as the emitter and `this` undefined for its listeners
/// (`event_emitter_method`); the host's calls of a registered listener are
/// `process_listener_registered`. The event name is ToString'd
/// (`coerce_event_name`).
/// `false`: a member the realm does not declare on `process`, or no method
/// of the contract.
pub(crate) fn process_emitter_call(m: &mut Model, name: &str, call: CallId) -> bool {
    if matches!(
        name,
        "setUncaughtExceptionCaptureCallback" | "addUncaughtExceptionCaptureCallback"
    ) {
        process_capture_registered(m, call);
        return false;
    }
    if m.unit_mode || members::realm_entry(&format!("process.{name}")).is_none() {
        return false;
    }
    process_emitter(m, name, call)
}

/// The EventEmitter contract on the process object: the event name of a
/// method that takes one is ToString'd (os_process_emitter.rs
/// `coerce_event_name`), the listeners run with `this` undefined.
fn process_emitter(m: &mut Model, name: &str, call: CallId) -> bool {
    if !matches!(name, "setMaxListeners" | "getMaxListeners" | "eventNames") {
        if let Some(&e) = m.calls[call as usize].arg(0) {
            string_methods::to_prim(m, e, "process event name");
        }
    }
    let event_may_be_error = native_protocol::emit_event_may_be_error(m, call);
    let p = m.tok(TokKind::Builtin(BuiltinNs::Process));
    // Its listeners are the runtime's registry (`PROCESS_EMITTER`), no `_events`.
    native_protocol::event_emitter_method(
        m,
        p,
        ThisArg::Undef,
        event_may_be_error,
        false,
        name,
        call,
    )
}

/// The declaration of what a call of the process object's own method `name`
/// does: the realm entry its property names (`process.cwd`; a member the
/// realm declares under the module, `node:process.availableMemory`), when
/// the runtime declares its effects at that body.
fn process_declared(
    m: &Model,
    name: &str,
) -> Option<&'static perry_hir::realm_manifest::RealmEntry> {
    if m.unit_mode {
        return None;
    }
    let identity = m.namespace_property(BuiltinNs::Process, name)?.native?;
    effects::declared_member(identity)
}

pub(in crate::builtins) fn ns_method_inner(
    m: &mut Model,
    ns: BuiltinNs,
    name: Option<&str>,
    call: CallId,
    identified: bool,
) {
    if ns == BuiltinNs::ReadlineStdinHandle {
        return unknown_method(m, call, "registered native handle method");
    }
    // HOSTSURF: a global a provider declares is called as the provider's
    // member (`host::effects::global_call`), not by perry's model of it.
    if let (BuiltinNs::Other | BuiltinNs::GlobalThis, Some(n)) = (ns, name) {
        if crate::host::effects::global_call(m, n, call) {
            return;
        }
    }
    // A provider's `console` (it replaces perry's): `console.log(x)`, lowered
    // as `log` on the global sentinel, calls the provider's member.
    if let (BuiltinNs::Other, Some(n)) = (ns, name) {
        if crate::host::effects::console_call(m, n, call) {
            return;
        }
    }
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

    // R-PROCLISTEN: a call that may register a process listener (a
    // computed key may name the method) hands the listener what the host
    // passes for its event (`process_listener_registered`).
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
        return unknown_ns_method(
            m,
            call,
            &format!("argument of builtin {ns:?}[computed]"),
            ns,
        );
    };
    // Unknown code holds the realm: it may have replaced this member of the
    // namespace (`native_protocol::realm_replaced`, the one write predicate).
    // The call is the realm's function below or unknown code, now or when
    // the realm comes to be held later in the solve (the replay). Every
    // namespace member call passes here, method and value call alike. The
    // member is its holder's: `console.log(x)` lowers to a call on the
    // global sentinel (`host_of`), and `log` there is a member of `console`,
    // not a key of the global object, which interpreted code writes only
    // under the program's global keys (`PROGRAM_GLOBAL_KEY`; it replaces no
    // builtin namespace member, owner rule 2026-11-29). Through the sentinel
    // the call reads the holder's global binding first (`console`, the one
    // host `host_of` gives the sentinel): a write of that key (a program
    // store, unseen code; not interpreted code, which rebinds no
    // realm-declared global) may have replaced the whole object.
    {
        let holder = host_of(ns, name, true).unwrap_or(ns);
        let t = m.tok(TokKind::Builtin(holder));
        let a = m.atom(name);
        let rebound = holder != ns && {
            let g = m.tok(TokKind::Builtin(ns));
            let b = m.atom("console");
            opaque_written(m, g, b, NativeMiss::Call(g, call))
        };
        let replaced =
            !builtin_function(m, t) && opaque_written(m, t, a, NativeMiss::Call(t, call));
        if rebound || replaced {
            let prev = m.cur_this.replace(t);
            unknown_method(
                m,
                call,
                &format!(
                    "argument of builtin {holder:?}.{name} (unknown code may have replaced it)"
                ),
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
    if identified && ns == BuiltinNs::Process && name == "getBuiltinModule" {
        if let Some(atom) = m.call_lit.get(&call).copied() {
            let specifier = m.atoms[atom as usize].clone();
            let ret = m.calls[call as usize].ret;
            if builtin_resolver_result(m, &specifier, ret) {
                return;
            }
            // Any other supported builtin: process.rs builtin_module_value
            // gives cjs_default.rs native_module_get_builtin_module_value,
            // the module's namespace object (`builtin_module_tok`, as a
            // `require` of the literal names it).
            let name = perry_realm_table::supported_builtin_module_name(&specifier);
            if let Some(t) = name.and_then(|n| builtin_module_tok(m, n)) {
                m.add_tok(ret, t);
                return;
            }
        }
    }
    if ns == BuiltinNs::Process && process_emitter_call(m, name, call) {
        return;
    }
    // VALUE-CALL-MODELS: the eight Object statics run the direct call's steps.
    if object_statics::value_call(m, ns, name, call) {
        return;
    }
    // REFLAPPLY: so do the Reflect statics the HIR lowers to their own
    // expressions by name (`apply`, `construct`, `get`, `set`, ...).
    if reflect_statics::value_call(m, ns, name, call) {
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
        // `process.stdin[Symbol.asyncIterator]()` (for-await over stdin):
        // perry-runtime node_stream/async_iterator.rs `ns_async_iterator`,
        // the realm's `process.stdin["@@asyncIterator"]`, a closure over the
        // stream: an async iterator whose steps settle with iterator results
        // of the stream's chunks, a Buffer or (after `setEncoding`) a
        // string. It hands the stream to no one.
        (BuiltinNs::Stdin, n) if n == WK_ASYNC_ITERATOR => {
            host_call(m, ns, n, n, call, |m| stdin_async_iterator(m, call))
        }
        // STDOUT-CHAIN: a stdio stream is one of two layouts
        // (`members::stdio_layouts`). A key they do not hold alike calls
        // each layout's value: none where the layout lacks the key or holds
        // a primitive (TypeError, ECMA-262 7.3.13 Call), the declared
        // effects of the realm function it holds, an unknown call where the
        // realm declares none.
        (BuiltinNs::Stdout | BuiltinNs::Stderr | BuiltinNs::Stdin, n)
            if !matches!(members::ns_member(ns, n), Some(Some(_)))
                && members::stdio_layouts(ns, n).is_some() =>
        {
            let layouts = members::stdio_layouts(ns, n).expect("guarded").has;
            host_call(m, ns, n, n, call, |m| {
                for has in layouts {
                    stdio_layout_call(m, ns, n, has, call);
                }
            })
        }
        // A stream method whose effects the runtime declares at its body
        // (`process.stdout.emit`: `process_stream_emit_stub` calls no listener,
        // keeps no argument and returns true) runs that declaration.
        (BuiltinNs::Stdout | BuiltinNs::Stderr | BuiltinNs::Stdin, n) => {
            let stream = match ns {
                BuiltinNs::Stdout => "stdout",
                BuiltinNs::Stderr => "stderr",
                _ => "stdin",
            };
            let declared = (!m.unit_mode)
                .then(|| effects::declared_static(&format!("process.{stream}.{n}")))
                .flatten();
            host_call(m, ns, n, n, call, |m| match declared {
                Some(e) => effects::run_function(m, e, call),
                None => unknown_ns_method(m, call, &format!("argument of host {ns:?}.{n}"), ns),
            })
        }
        (BuiltinNs::Other, "setTimeout" | "setInterval" | "setImmediate" | "queueMicrotask") => {
            timer_call(m, call, name)
        }
        (BuiltinNs::Other, "clearTimeout" | "clearInterval" | "clearImmediate") => {
            clear_timer(m, call)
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
            if !indirect_eval(m, call) {
                set_dyn_eval(m, "E14 indirect eval call");
                unknown_method(m, call, "E14 dynamic code");
            }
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
        // dispatch arm calls (`process.cwd`, `node:process.availableMemory`),
        // reached through its function value (`process.cwd?.()`,
        // `const f = process.cwd; f()`): the native is the bound method of
        // the one process object, so the declaration runs whatever `this`
        // is, as the direct call does. The declaration is the one the
        // process object's own property names (`process_declared`).
        (BuiltinNs::Process, n) if process_declared(m, n).is_some() => {
            let e = process_declared(m, n).expect("the guard found it");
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
                collections::cb_call_in(m, call, stored, ThisArg::Undef, c.args, c.arg_list, thrown)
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
                m.cons(
                    o,
                    Cons::OwnValues {
                        dst: fa,
                        region: m.thrown,
                    },
                );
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
                m.cons(
                    o,
                    Cons::OwnValues {
                        dst: vs,
                        region: m.thrown,
                    },
                );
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
                // DECISIONS 217: the runtime's Set funnel checks every key.
                m.stores[site as usize].proto_checked = true;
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
                            region: m.thrown,
                        },
                    );
                    m.cons(inner, Cons::Spread { into: t, site });
                }
                m.edge(t, c.ret);
            }
        }
        (BuiltinNs::Array, "isArray") => ret_prim(m, call, prim::BOOL),
        (BuiltinNs::Array, "from" | "of") => array_from(m, call, name),
        // `Array.fromAsync(..)` lowers to a call on the global sentinel
        // (`sentinel_user_global`).
        (BuiltinNs::Array | BuiltinNs::Other, "fromAsync") => array_from_async(m, call),
        (BuiltinNs::Json, "stringify") => json_stringify(m, call),
        (BuiltinNs::Json, "parse") => json_parse(m, call),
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
                m.cons(
                    s,
                    Cons::Load {
                        key: ek,
                        dst: subs,
                        region: m.thrown,
                    },
                );
                if c.args.is_empty() {
                    m.cons(
                        s,
                        Cons::Load {
                            key: ek,
                            dst: cooked,
                            region: m.thrown,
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
            ret_undescribed(m, call);
        }
        (BuiltinNs::Number | BuiltinNs::BigInt, _) | (BuiltinNs::String, _) => {
            implicit_args(m, call, "ToPrimitive", Protocol::ToPrimitive);
            if name == "raw" || name == "split" {
                ret_undescribed(m, call);
            } else {
                ret_prim(m, call, prim::ALL);
            }
        }
        // Rule SYMFOR-CALL (ECMA-262 20.4.2.2, the GlobalSymbolRegistry):
        // `Symbol.for(key)` is ToString(key), then the one registry Symbol
        // for that String: a Symbol, never a String or `undefined`. A
        // constant key (`Model::call_lit`, ToString of a primitive constant)
        // names it (rule SYM-ID, `@@__perry_sf_<key>`, the identity the
        // HIR's `Expr::SymbolFor` gets in `Gen::symbol_kids`): the same key
        // gives the same Symbol, another key another one. A computed key
        // gives a Symbol of unknown identity.
        (BuiltinNs::Symbol, "for") if !m.symfor_sabotage => {
            implicit_args(m, call, "ToString", Protocol::ToPrimitive);
            let ret = m.calls[call as usize].ret;
            match m.call_lit.get(&call).copied() {
                Some(a) => {
                    let name = format!("{}{}", crate::model::SF_PREFIX, &m.atoms[a as usize]);
                    let sy = m.atom(&name);
                    let syms = m.str_set(&[sy]);
                    m.add_sy(ret, &[], prim::SYMBOL, STRS_NONE, syms);
                }
                None => m.add_prim(ret, prim::SYMBOL),
            }
        }
        // `Symbol.keyFor(sym)` (20.4.2.6): the registry key of a registered
        // Symbol, else `undefined`; a non-Symbol argument throws a TypeError
        // with no conversion. It returns no Symbol.
        (BuiltinNs::Symbol, "keyFor") if !m.symfor_sabotage => {
            ret_prim(m, call, prim::STR | prim::UNDEF);
        }
        (BuiltinNs::Symbol, _) => {
            implicit_args(m, call, "ToString", Protocol::ToPrimitive);
            ret_prim(m, call, prim::SYMBOL | prim::STR | prim::UNDEF);
        }
        (BuiltinNs::Promise, "resolve" | "reject") => {
            promise_resolve_reject(m, name, call);
            let a = arg(m, call, 0).unwrap_or_else(|| {
                let u = m.node_l("promise-cap-undef");
                m.add_prim(u, prim::UNDEF);
                u
            });
            let (settled, rejected) = if name == "resolve" {
                (a, m.caught)
            } else {
                (m.node_l("promise-cap-unresolved"), a)
            };
            if let Some(made) = promise_capability_this(m, call, settled, rejected) {
                let ret = m.calls[call as usize].ret;
                m.edge(made, ret);
            }
        }
        (BuiltinNs::Promise, "all" | "allSettled" | "race" | "any") => {
            promise_combinator(m, call, name);
            let p = site_tmpl(m, call, "Promise");
            let settled = promise_value(m, p);
            // Item rejections, and what acquiring the iterator throws.
            let rejected = m.node_l("promise-cap-rejected");
            let r = promise_reason(m, p);
            m.edge(r, rejected);
            m.edge(m.caught, rejected);
            if let Some(made) = promise_capability_this(m, call, settled, rejected) {
                let ret = m.calls[call as usize].ret;
                m.edge(made, ret);
            }
        }
        (BuiltinNs::Promise, "withResolvers" | "try") => {
            let settled = m.node_l("promise-cap-any");
            m.add_top(settled, |_| "Promise static capability value".into());
            let caught = m.caught;
            promise_capability_this(m, call, settled, caught);
            // The rest stays the generic summary of an unmodeled static: the
            // receiver is the static's own, given to no one.
            unknown_method_at(
                m,
                call,
                &format!("argument of builtin {ns:?}.{name}"),
                None,
                Recv::Own,
            );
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
            if let Some(target) = arg(m, call, 0) {
                m.cons(target, Cons::CaptureStack { call });
            } else {
                let err = m.runtime_error();
                m.add_tok(m.calls[call as usize].region, err);
            }
            ret_prim(m, call, prim::UNDEF);
        }
        // `Function.call(t, ...)` is the constructor's call on the rest.
        (BuiltinNs::Function, "call") if !function_ctor_runs_code(m, call, 1, false) => {}
        // `Function.call(t, ...)`: the constructor runs on the rest (DYN-SRC).
        (BuiltinNs::Function, "call")
            if dynamic_function(m, call, 1, "E14 Function(...) value call") => {}
        (BuiltinNs::Function, "call" | "apply" | "bind") => {
            // `Function.apply`/`bind`: the Function constructor runs (E14).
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
        // is the receiver's own field or chain value (`method_on`). The
        // absence holds only when the self-checked realm declaration says
        // absent too (R-UNSTATED); otherwise the call is an unknown call.
        (_, n)
            if members::ns_member(ns, n) == Some(None)
                && members::realm_confirms_absent(ns, n, true) => {}
        // The realm's own `node:module.createRequire` called as its value
        // (`import { createRequire as cr } from "node:module"; cr(p)`, the
        // perry-cjs support module's `__perry_cjs_support_create_require`;
        // `const c = M.createRequire; c(p)`): perry-runtime
        // `module_require.rs` `js_module_create_require`. It reads its
        // argument as a string or a URL object's own slots (no conversion
        // protocol runs; any other value throws), ignores `this`, and returns
        // the require function `make_require` builds over that base: the
        // program's `require`, the token the HIR's direct call and the devirt
        // entry give (`gen_rest.rs`, `gen_call.rs`). A call of it resolves
        // per specifier (`require_by_spec`); its `resolve`, `cache`,
        // `extensions` and `main` are the loader's (`loads::tok_load`).
        (BuiltinNs::Module(n), "createRequire") if identified && same_builtin(n, "module") => {
            let t = m.tok(TokKind::Builtin(BuiltinNs::Require));
            ret_tok(m, call, t);
        }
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
        // A reached call of the native `executionAsyncResource`: inside a
        // resource's scope it returns that resource (perry-runtime
        // `swap_resource_value`, node's `executionAsyncResource()`), so every
        // value declared `async_resource` may come back to the program
        // through a call whose result is unknown: they escape as they do to
        // an enabled hook's `init`.
        (BuiltinNs::Module("node:async_hooks"), "executionAsyncResource") => {
            async_hook_may_run(m, "a reached call of async_hooks.executionAsyncResource");
            unknown_method_proto(
                m,
                call,
                "argument of builtin node:async_hooks.executionAsyncResource",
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
        // The realm's own concrete constructor as `this` (`Float32Array.from`).
        (BuiltinNs::TypedArray | BuiltinNs::TypedArrayKind(_), "from" | "of")
            if m.calls[call as usize].spread.is_empty() && this_kind(m, call).is_some() =>
        {
            let k = this_kind(m, call).unwrap();
            typed_array_from(m, call, k, name == "of")
        }
        // `process.nextTick` called as its function value (`const nt =
        // process.nextTick; nt(cb, x)`, a member call the HIR does not lower
        // to `Expr::ProcessNextTick`): the native's contract, the job
        // scheduler rule of `timer_call`. A call by name on a process token
        // is the [[Get]] of the key first (the arm below), which reads this
        // value or what the program stored there.
        (BuiltinNs::Process, "nextTick") if identified => timer_call(m, call, "nextTick"),
        // R-NS-PRIM-CALL: a member the namespace description declares as a
        // primitive (`Mem::Prim`: `Object.name`, `Object.length`, a stdio
        // stream's `columns`), called as a method (a program call, or a
        // protocol's call of a runtime key such as the formatter's `name`):
        // EvaluateCall (ECMA-262 13.3.6.2 step 4) finds no [[Call]] on the
        // realm's value and throws a TypeError before any argument is handed
        // anywhere; the call has no result. What a program stored under the
        // key is bound by the method lookup itself (`method_on`: the own
        // field), and a write unknown code may have made is the replaced arm
        // above.
        (_, n) if !m.ns_prim_call_sabotage && ns_prim_member(ns, n) => {}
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
            let why = format!("argument of builtin {ns:?}.{n}");
            if recv == Recv::Own {
                // Its function value is bound to the namespace: without a
                // receiver too it may run what that object keeps.
                let t = m.tok(TokKind::Builtin(ns));
                let r = m.reason(&why);
                m.held_state_sink(t, r);
            }
            unknown_method_at(m, call, &why, None, recv)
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

/// The async iterator `process.stdin[Symbol.asyncIterator]()` returns,
/// born at `call`: an iterator of the async-from-sync kind
/// (`members::ASYNC_FROM_SYNC_ITERATOR`, whose `next` settles a promise with
/// an iterator result) yielding the stream's chunks: a Buffer or a string.
fn stdin_async_iterator(m: &mut Model, call: CallId) {
    let it = site_tmpl(m, call, crate::builtins::ASYNC_FROM_SYNC_ITERATOR_KIND);
    let chunk = site_tmpl(m, call, "Buffer");
    let ea = m.atom("#elems");
    let e = m.field(it, ea);
    m.add_tok(e, chunk);
    m.add_prim(e, prim::STR);
    ret_tok(m, call, it);
}

/// STDOUT-CHAIN: a call of what one layout of a stdio stream holds
/// under `n` (`members::stdio_layouts`).
fn stdio_layout_call(m: &mut Model, ns: BuiltinNs, n: &str, has: members::StdioHas, call: CallId) {
    use perry_hir::realm_manifest::RealmOwnValue as V;
    let why = format!("argument of host {ns:?}.{n}");
    match has {
        members::StdioHas::Absent | members::StdioHas::TtyOwn(members::Mem::Prim(_)) => {}
        members::StdioHas::Realm(p, _) => match p.value {
            V::Undefined | V::Null | V::Boolean | V::Number | V::String | V::Symbol => {}
            // A method of the TTY chain (`node:stream.Readable.prototype.pause`)
            // runs its prototype declaration where the runtime makes one.
            V::Reference(r) => match (!m.unit_mode)
                .then(|| effects::declared_static(r).or_else(|| effects::declared_proto_method(r)))
                .flatten()
            {
                Some(e) => effects::run_function(m, e, call),
                None => unknown_ns_method(m, call, &why, ns),
            },
            _ => unknown_ns_method(m, call, &why, ns),
        },
        _ => unknown_ns_method(m, call, &why, ns),
    }
}
