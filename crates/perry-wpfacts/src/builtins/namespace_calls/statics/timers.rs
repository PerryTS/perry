//! Timer statics of the global object: setTimeout, setInterval,
//! setImmediate, queueMicrotask and their clear functions.

use crate::builtins::*;

/// A call of a timer or microtask scheduler of the global object.
pub(super) fn timer_call(m: &mut Model, call: CallId, name: &str) {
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

/// A call of a timer's clear function of the global object.
pub(super) fn clear_timer(m: &mut Model, call: CallId) {
    // HTML's long id conversion; Node's Timeout handle also has a
    // primitive id. Neither calls/retains surplus operands.
    if let Some(id) = arg(m, call, 0) {
        string_methods::to_prim(m, id, "clear timer id ToNumber");
    }
    ret_prim(m, call, prim::UNDEF);
}
