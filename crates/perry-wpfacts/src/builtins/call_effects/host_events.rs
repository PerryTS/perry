//! Host events: Worker slots and messages, and the runtime's uncaught-error
//! report.

use crate::builtins::*;

/// A host Worker's internal slots: `[[WorkerPayload]]` (the clone tree a
/// message delivers) and `[[WorkerEvent]]` (the event its listeners get).
pub(crate) fn worker_slot_atom(m: &mut Model, name: &str) -> Atom {
    effects::internal_atom(m, name)
}

/// W-HOST step 5: the construct queues the `worker` process event
/// (worker_surface.rs `queue_process_worker_event`: [[Get]](process,
/// "nextTick") called with a host callback capturing `w`, which does
/// [[Get]](process, "emit") and calls it with ("worker", w); this =
/// process). Unwritten, both are the realm's natives: `nextTick` queues
/// the callback, `emit` hands `w` to the process listeners
/// (`Model::process_event`). A key the program or unknown code wrote
/// (`opaque_written`): a stored function is called, an opaque write is the
/// unknown call (the replay). `tick` passes `w` itself for the callback
/// (its one capture). `emit` = ("worker", w), `tick` = (w).
pub(crate) fn process_worker_event(m: &mut Model, w: NodeId, emit: CallId, tick: CallId) {
    let p = m.tok(TokKind::Builtin(BuiltinNs::Process));
    let pe = m.process_event;
    m.edge(w, pe);
    for (k, call) in [("emit", emit), ("nextTick", tick)] {
        let a = m.atom(k);
        let _ = opaque_written(m, p, a, NativeMiss::Call(p, call));
    }
}

/// R-HOSTREPORT: the runtime's readers of what it reports as uncaught
/// (exception.rs `print_uncaught`): Get `message` and Get `stack` (a getter
/// runs with this = the value), ToString of each, and ToString of the value.
pub(crate) fn host_report_readers(m: &mut Model, host: NodeId) {
    string_methods::read_prim(m, host, "message", "uncaught report");
    string_methods::read_prim(m, host, "stack", "uncaught report");
    string_methods::to_prim(m, host, "uncaught report");
}
