//! Host calls: methods of host objects (process streams, console) and the
//! store that replaces them.

use crate::builtins::*;

/// A call of member `n` of host `h`: the runtime's own method (`native`)
/// until a store reaches `gate` (the member's key, or `STAR_KEY` for a method
/// that reads other members of its receiver), then an unknown method of the
/// host (`this`). A write later in the solve replays it (`NativeMiss::Call`).
/// A write of the member's own key whose stored values every record names
/// calls those values (one that is not callable throws: ECMA-262 7.3.14
/// Call, its arguments reach no one), beside the native where the write did
/// not happen (`native_protocol::answer_stored`, as the replay does).
pub(in crate::builtins) fn host_call(
    m: &mut Model,
    h: BuiltinNs,
    n: &str,
    gate: &str,
    call: CallId,
    native: impl FnOnce(&mut Model),
) {
    let t = m.tok(TokKind::Builtin(h));
    let a = m.atom(gate);
    if gate == n
        && host_written(m, h, a)
        && native_protocol::answer_stored(m, t, a, NativeMiss::Call(t, call))
    {
        native(m);
        return;
    }
    if host_written(m, h, a) {
        // Census: the call hangs off the write that opened the gate, as a
        // replay does.
        m.census_native_read(t, a, NativeMiss::Call(t, call));
        let prev = m.cur_this.replace(t);
        unknown_method(
            m,
            call,
            &format!("argument of written host member {h:?}.{n}"),
        );
        m.cur_this = prev;
    } else {
        m.native_missing.push((t, a, NativeMiss::Call(t, call)));
        native(m);
    }
}

/// A host stream's own `write(chunk, encoding?, cb?)` (node's Writable,
/// perry's `process_stdout_write_stub`): it returns a boolean and hands its
/// receiver to no one. It reads other members of its receiver (`_write`,
/// `_writableState`, `emit`, ...): a store under any key of the stream ends
/// this (`host_call`'s `STAR_KEY` gate).
pub(in crate::builtins) fn stream_write(m: &mut Model, h: BuiltinNs, call: CallId) {
    let c = m.calls[call as usize].clone();
    // perry's stdout / stderr `write` copies the chunk's bytes before it
    // returns and keeps no reference to the chunk or the callback (stdin's
    // `write` does nothing): neither escapes. Beside foreign code the member
    // may be unknown code's replacement, which gets every argument.
    let r = m.foreign_only_reason(&format!(
        "argument of host {h:?}.write (beside foreign code)"
    ));
    for &a in c.args.iter().chain(c.spread.iter()) {
        m.sink_node(a, r);
    }
    // A chunk that is no string and
    // no binary view is converted by ToString (perry `with_write_bytes` ->
    // `js_jsvalue_to_string`); the callback (the third argument, else the
    // second) is queued as a tick and called with no receiver and no
    // argument (`schedule_write_callback`), its throw reported by the host.
    if !c.spread.is_empty() {
        return unknown_method(m, call, "spread stream write arguments");
    }
    if let Some(&chunk) = c.arg(0) {
        string_methods::to_prim(m, chunk, "stream write chunk ToString");
    }
    let host = m.host_report;
    for i in [1, 2] {
        if let Some(&cb) = c.arg(i) {
            collections::cb_run_in(m, call, cb, ThisArg::Undef, vec![], ArgList::Complete, host);
        }
    }
    ret_prim(m, call, prim::BOOL);
}

/// Rule R2: builtin namespace `ns` is an ordinary object (its chain ends
/// at `Object.prototype`), which the formatter shows only within the inspect
/// depth limit; any other is a function or of unknown kind.
pub(crate) fn ns_is_ordinary(ns: BuiltinNs) -> bool {
    members::ns_chain(ns) == Family::Object
}

/// A console method inspects its arguments and returns undefined.
pub(in crate::builtins) fn console_args(m: &mut Model, call: CallId, name: &str) {
    // R-HELD F1: a method the runtime declares at its body (`console.log`
    // formats its arguments and calls the `console.<m>` channel's
    // subscribers with their array) runs that declaration.
    if let Some(e) = declared_member(&format!("console.{name}")) {
        run_function(m, e, call);
        return;
    }
    if matches!(name, "log" | "info" | "debug" | "error" | "warn" | "trace") {
        crate::host::format::util_format(m, call, name, 0);
        ret_prim(m, call, prim::UNDEF);
        return;
    }
    let c = m.calls[call as usize].clone();
    let r = m.reason("console argument (formatted by the runtime)");
    let elems = crate::host::format::spread_elems(m, &c);
    // Rule R2: `console.dir(x, opts)` formats under the options' depth
    // (console.rs:1738 `decode_dir_depth_option`): any value up to
    // Infinity, which the solver keeps no constant of, so the hard cap.
    // Every other method sets no limit of its own (ambient).
    let dir_opts = name == "dir" && (c.args.len() >= 2 || !c.spread.is_empty());
    let (floor, ambient) = if dir_opts {
        (INSPECT_HARD_CAP, false)
    } else {
        (INSPECT_DEFAULT_LIMIT, true)
    };
    if dir_opts {
        // `sorted` can be a comparison function, called with texts. Behind a
        // spread any argument can be the options.
        let skipped = usize::from(c.spread.is_empty());
        let sorted = m.node_l("console-dir-sorted");
        let key = Key::Named(m.atom("sorted"));
        for &options in c.args.iter().skip(skipped).chain(&elems) {
            m.cons(
                options,
                Cons::Load {
                    key,
                    dst: sorted,
                    region: m.thrown,
                },
            );
        }
        let r = m.reason("console argument (the sorted function of console.dir)");
        m.sink_node(sorted, r);
    }
    if name == "table" {
        // The own properties of the table and of each of its rows are read,
        // which runs the traps of a Proxy (console.table's `table_of_rows`).
        let data = c.args.first().filter(|_| c.spread.is_empty());
        for &table in data.into_iter().chain(&elems) {
            let rows = m.node_l("console-table-rows");
            let cells = m.node_l("console-table-cells");
            for (from, dst) in [(table, rows), (rows, cells)] {
                m.cons(
                    from,
                    Cons::OwnValues {
                        dst,
                        region: m.thrown,
                    },
                );
                m.console_inspect(dst, r, true, c.region, floor, ambient);
            }
        }
    }
    for (i, &a) in c.args.iter().enumerate() {
        let first = i == 0 && c.spread.is_empty();
        m.console_inspect(a, r, first, c.region, floor, ambient);
    }
    for &d in &elems {
        m.console_inspect(d, r, false, c.region, floor, ambient);
    }
    ret_prim(m, call, prim::UNDEF);
}
