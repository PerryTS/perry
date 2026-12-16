//! Timer statics of the global object: setTimeout, setInterval,
//! setImmediate, queueMicrotask and their clear functions; and the one
//! scheduler of the process object, `process.nextTick`.

use crate::builtins::*;

/// A call of a timer or microtask scheduler of the global object, or of
/// `process.nextTick` (`name` "nextTick").
///
/// `process.nextTick(cb, ...args)` (perry-runtime process/tick_args.rs
/// `js_process_next_tick`, the native its dispatch arm calls): the callback
/// is validated at the call (a non-callable one is the realm's TypeError,
/// thrown before anything is queued), then queued with the trailing
/// arguments; the tick drain (builtins/globals.rs) calls it later with
/// `this` undefined (`plain_call_receiver`) and exactly those arguments,
/// and a throw of it goes to the host (`uncaughtException`), not to the
/// call. The call returns undefined and reads no `this`: the native is the
/// bound method of the one process object.
pub(super) fn timer_call(m: &mut Model, call: CallId, name: &str) {
    let c = m.calls[call as usize].clone();
    if !c.spread.is_empty() {
        return unknown_method(m, call, "spread timer arguments");
    }
    // HTML timers: ToLong(timeout); callback receives precisely
    // extra arguments, with the global this. Node uses the Timeout
    // as this, so retain that host possibility beside the global.
    let timed = matches!(name, "setTimeout" | "setInterval");
    // queueMicrotask and nextTick queue a job: it is called with `this`
    // undefined, and the call returns undefined (no Timer is made);
    // queueMicrotask passes the job no argument.
    let job = matches!(name, "queueMicrotask" | "nextTick");
    let timer = (!job).then(|| site_tmpl(m, call, "Timer"));
    let this = m.node_l("timer-this");
    if let Some(timer) = timer {
        m.add_tok(this, timer);
        let global = m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
        m.add_tok(this, global);
    }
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
        let this_arg = if job {
            ThisArg::Undef
        } else {
            ThisArg::Node(this)
        };
        // R-JOBTHROW / R-HOSTREPORT: a throw of the callback goes to
        // the host (HTML 8.1.4.6 "report the exception"; perry
        // exception.rs `with_uncaught_trap`), which no program
        // `catch` reads (`Model::host_report`).
        let host = m.host_report;
        // queueMicrotask discards every extra operand. The other
        // schedulers forward a suffix, including any unstated tail.
        let list = if name == "queueMicrotask" {
            ArgList::Complete
        } else {
            c.arg_list
        };
        let _ = collections::cb_call_in(m, call, cb, this_arg, args, list, host);
        // HTML also accepts string handlers (ToString), which may
        // run arbitrary script. Perry/Node only accept functions;
        // no object handler is retained in either case.
    }
    match timer {
        None => ret_prim(m, call, prim::UNDEF),
        Some(timer) => {
            ret_tok(m, call, timer);
            ret_prim(m, call, prim::NUM);
        }
    }
}

/// A call of a timer's clear function of the global object.
pub(super) fn clear_timer(m: &mut Model, call: CallId) {
    // HTML's long id conversion; Node's Timeout handle also has a
    // primitive id. Neither calls/retains surplus operands.
    if let Some(id) = arg(m, call, 0) {
        string_methods::to_prim(m, id, "clear timer id ToNumber");
    }
    ret_prim(m, call, prim::UNDEF);
}
