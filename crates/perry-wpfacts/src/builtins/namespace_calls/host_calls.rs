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
/// receiver to no one. It keeps a binary chunk and the callback in the
/// stream's state and writes no key of them (`contract_reason`: Phase B,
/// owner 2026-11-23); beside foreign code they reach code that may write
/// them (`writes_any`). It reads other
/// members of its receiver (`_write`, `_writableState`, `emit`, ...): a store
/// under any key of the stream ends this (`host_call`'s `STAR_KEY` gate).
pub(in crate::builtins) fn stream_write(m: &mut Model, h: BuiltinNs, call: CallId) {
    let c = m.calls[call as usize].clone();
    // The stream's contract: it keeps the chunk and the callback, and the
    // program reads them back; no one writes them under any key.
    let r = m.contract_reason(&format!(
        "argument of host {h:?}.write (kept by the stream)"
    ));
    for &a in c.args.iter().chain(c.spread.iter()) {
        m.sink_node(a, r);
    }
    // K3 (A): its invoke points, which the contract escape above no longer
    // runs. A chunk that is no string and no binary view is converted by
    // ToString (perry `with_write_bytes` -> `js_jsvalue_to_string`); the
    // callback (the third argument, else the second) is queued as a tick and
    // called with no receiver and no argument (`schedule_write_callback`),
    // its throw reported by the host.
    if !c.spread.is_empty() {
        return unknown_method(m, call, "spread stream write arguments");
    }
    if let Some(&chunk) = c.arg(0) {
        string_methods::to_prim(m, chunk, "stream write chunk ToString");
    }
    let host = m.host_report;
    for i in [1, 2] {
        if let Some(&cb) = c.arg(i) {
            let _ = collections::cb_call_in(m, call, cb, ThisArg::Undef, vec![], host);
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

/// A console method's arguments. `log`, `info`, `debug`, `error`, `warn`
/// and `trace` print `js_util_format` of them (perry-runtime
/// builtins/console.rs, formatting/util_format.rs; Node
/// util.formatWithOptions): every value is shown (`Protocol::InspectShown`,
/// `format_jsvalue`: the `[util.inspect.custom]` hook only). The specifiers
/// (`%s` ToPrimitive, `%d` `%i` `%f` ToNumber, `%j` JSON.stringify, `%o`
/// `%O` inspect, `%c`) are parsed only in a String first argument and only
/// at a `%`, and they consume only later arguments: those take
/// `Protocol::Inspect` once a value that may be the first may hold a String
/// with `%` (rule CONSOLE-PCT, `Cons::ConsoleFormat`). The first argument is
/// `args[0]` when no spread precedes it (`CallSite::first_arg_fixed`); else
/// a spread's elements may be the first as well as later ones. Every other
/// method keeps `Protocol::Inspect` on each argument but a lone first one.
pub(in crate::builtins) fn console_args(m: &mut Model, call: CallId, name: &str) {
    let c = m.calls[call as usize].clone();
    let r = m.reason("console argument (formatted by the runtime)");
    let ek = m.elem_key();
    let mut elems = Vec::new();
    for &s in &c.spread {
        let dst = m.node_l("console-spread-elems");
        m.cons(s, Cons::Load { key: ek, dst });
        elems.push(dst);
    }
    if !matches!(name, "log" | "info" | "debug" | "error" | "warn" | "trace") {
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
        for (i, &a) in c.args.iter().enumerate() {
            let first = i == 0 && c.spread.is_empty();
            m.console_inspect(a, r, first, c.region, floor, ambient);
        }
        for &d in &elems {
            m.console_inspect(d, r, false, c.region, floor, ambient);
        }
        ret_prim(m, call, prim::UNDEF);
        return;
    }
    let fixed = c.first_arg_fixed || c.spread.is_empty();
    // `PERRY_WPF_IMPLSRC=1`: a formatting call whose first argument may
    // come from a spread (the call, its site and the function holding it).
    if !fixed && crate::solve::implsrc_on() {
        let f = m.call_place.get(&c.site).map(|&(f, _)| f);
        let fname = f
            .and_then(|f| m.funcs.get(f as usize))
            .map(|fi| fi.name.clone());
        eprintln!(
            "perry: wpfacts console-unfixed: call={call} site={} name={name} args={} spread={} fn={fname:?} site_call=({}, args={}, spread={}, ret={})",
            c.site,
            c.args.len(),
            c.spread.len(),
            m.calls.get(c.site as usize).map_or(false, |s| s.first_arg_fixed),
            m.calls.get(c.site as usize).map_or(0, |s| s.args.len()),
            m.calls.get(c.site as usize).map_or(0, |s| s.spread.len()),
            m.calls.get(c.site as usize).map_or(0, |s| s.ret),
        );
    }
    let mut firsts = Vec::new();
    let mut later = Vec::new();
    for (i, &a) in c.args.iter().enumerate() {
        if i == 0 {
            firsts.push(a);
        }
        if i > 0 || !fixed {
            later.push(a);
        }
    }
    for &d in &elems {
        if !fixed {
            firsts.push(d);
        }
        later.push(d);
    }
    for &a in c.args.iter().chain(&elems) {
        m.console_inspect(a, r, true, c.region, INSPECT_DEFAULT_LIMIT, true);
    }
    if !later.is_empty() {
        let agg = m.node_l("console-consumable");
        for &a in &later {
            m.edge(a, agg);
        }
        for &f in &firsts {
            m.cons(
                f,
                Cons::ConsoleFormat {
                    reason: r,
                    agg,
                    region: c.region,
                },
            );
        }
    }
    ret_prim(m, call, prim::UNDEF);
}
