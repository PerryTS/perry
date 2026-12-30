//! Node's EventEmitter steps on the `_events` map a program may hold
//! (lib/events.js of Node v26.12.1, as perry-runtime runs them:
//! node_stream_event_emitter.rs and its emit.rs). Every step reads the map
//! through `Cons::EventsPart` (`events_part::MAP`): the program's own maps
//! only: never ⊤ (an escaped value), and never the `_events` record
//! `super()` into EventEmitter gives a subclass instance (rule EE-INIT,
//! `native_parent_ctor_named`; rule EE-CELL, `Model::ee_init_maps`). An
//! EventEmitter subclass or a native emitter takes no step here: its
//! listeners are the summary's internal cell (`event_listeners`).
//!
//! Where perry-runtime and Node differ, the facts follow the runtime (each
//! difference is named at its step).

use super::native_protocol::event_literal;
use super::*;

/// The event key of emitter call `call`: its literal, else any key.
fn event_key(m: &Model, call: CallId) -> Key {
    match event_literal(m, call) {
        Some(a) => Key::Named(a),
        None => Key::Any(0),
    }
}

fn named(m: &mut Model, k: &str) -> Key {
    Key::Named(m.atom(k))
}

/// The event name argument of `call` (`undefined` when absent).
fn event_arg(m: &mut Model, call: CallId) -> NodeId {
    match m.calls[call as usize].arg(0) {
        Some(&t) => t,
        None => {
            let t = m.node_l("ee-type");
            m.add_prim(t, prim::UNDEF);
            t
        }
    }
}

/// A String node of the one constant `s`.
fn str_node(m: &mut Model, s: &str) -> NodeId {
    let n = m.node_l("ee-meta-event");
    let a = m.atom(s);
    let strs = m.str_set(&[a]);
    m.add_s(n, &[], prim::STR, strs);
    n
}

/// The arguments of a call an event step makes.
struct StepArgs {
    args: Vec<NodeId>,
    arg_list: ArgList,
    spread: Vec<NodeId>,
}

/// `recv[key](...args)`: the program's own method call on `recv` (a
/// program override or a Proxy trap runs), made by `call`.
#[track_caller]
fn step_mcall(
    m: &mut Model,
    call: CallId,
    disc: u32,
    recv: NodeId,
    key: Key,
    StepArgs {
        args,
        arg_list,
        spread,
    }: StepArgs,
) {
    step_mcall_named(
        m,
        call,
        disc,
        recv,
        key,
        StepArgs {
            args,
            arg_list,
            spread,
        },
        None,
    );
}

/// `step_mcall` of an `emit` whose event is the constant `event` (the
/// runtime's `newListener` / `removeListener` announcements): the call's
/// event literal, as a program call with a constant event has.
#[track_caller]
fn step_mcall_named(
    m: &mut Model,
    call: CallId,
    disc: u32,
    recv: NodeId,
    key: Key,
    StepArgs {
        args,
        arg_list,
        spread,
    }: StepArgs,
    event: Option<&str>,
) {
    let call2 = m.calls.len() as CallId;
    let region = m.calls[call as usize].region;
    let made = m.chain_call(
        call,
        disc,
        recv,
        CallSite {
            arg_list,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Node(recv),
            args,
            spread,
            ret: crate::model::NO_NODE,
            site: call2,
            region,
            fwd_of: None,
            own_to: None,
        },
        move |m, tg, c2| m.cons(tg, Cons::MCall { key, call: c2 }),
    );
    if let Some(e) = event {
        let a = m.atom(e);
        m.call_lit.insert(made, a);
    }
}

/// `Reflect.apply(f, this, args)` of every function in `f`, made by `call`.
#[track_caller]
fn step_call(
    m: &mut Model,
    call: CallId,
    disc: u32,
    f: NodeId,
    this: ThisArg,
    StepArgs {
        args,
        arg_list,
        spread,
    }: StepArgs,
) -> NodeId {
    let ret = m.node_l("ee-listener-ret");
    let call2 = m.calls.len() as CallId;
    let region = m.calls[call as usize].region;
    m.chain_call(
        call,
        disc,
        f,
        CallSite {
            arg_list,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this,
            args,
            spread,
            ret,
            site: call2,
            region,
            fwd_of: None,
            own_to: None,
        },
        move |m, tg, c2| m.cons(tg, Cons::Call { call: c2 }),
    );
    ret
}

/// `target._events` and its program maps (`events_part::MAP`).
fn events_of(m: &mut Model, target: NodeId) -> (NodeId, NodeId) {
    let raw = m.node_l("ee-events-read");
    let k = named(m, "_events");
    m.cons(
        target,
        Cons::Load {
            key: k,
            dst: raw,
            region: m.thrown,
        },
    );
    let events = m.node_l("ee-events");
    m.cons(
        raw,
        Cons::EventsPart {
            part: events_part::MAP,
            dst: events,
        },
    );
    (raw, events)
}

/// A fresh map the runtime stores as `target._events` (`reset_events`:
/// `new_events_object`, node's `{ __proto__: null }`) at `call`, with
/// `target._eventsCount = 0`, both when `when` holds a value. Returns the
/// map's node. One abstract map stands for every one made for emitter
/// `origin`: they hold the same listeners under the same keys, and a map per
/// call makes each later step on the emitter visit one map per step before
/// it. A `target` beside `origin` takes `origin`'s map too (a superset).
fn fresh_events(
    m: &mut Model,
    call: CallId,
    origin: Tok,
    target: NodeId,
    when: NodeId,
    test: u8,
) -> NodeId {
    let t = match m.fresh_events.get(&origin) {
        Some(&t) => t,
        None => {
            let t = site_tmpl(m, call, "nullrecord");
            m.fresh_events.insert(origin, t);
            t
        }
    };
    let fresh = m.node_l("ee-fresh-events");
    m.add_tok(fresh, t);
    let made = m.node_l("ee-events-made");
    m.cons(
        when,
        Cons::Guard {
            test,
            from: fresh,
            dst: made,
        },
    );
    let zero = m.node_l("ee-count-zero");
    m.add_prim(zero, prim::NUM);
    let counted = m.node_l("ee-count-reset");
    m.cons(
        when,
        Cons::Guard {
            test,
            from: zero,
            dst: counted,
        },
    );
    let site = m.anon_post_site("EventEmitter _events reset");
    let region = m.calls[call as usize].region;
    let k = named(m, "_events");
    m.cons(
        target,
        Cons::Store {
            key: k,
            src: made,
            site,
            region,
        },
    );
    let k = named(m, "_eventsCount");
    m.cons(
        target,
        Cons::Store {
            key: k,
            src: counted,
            site,
            region,
        },
    );
    made
}

/// `events.removeListener !== undefined`: `target.emit("removeListener",
/// type, announced)` (runtime `emit_remove_listener_if_watched`).
fn announce_removal(
    m: &mut Model,
    call: CallId,
    disc: u32,
    target: NodeId,
    events: NodeId,
    ty: NodeId,
    announced: NodeId,
) {
    let rl = m.node_l("ee-remove-watch");
    let k = named(m, "removeListener");
    m.cons(
        events,
        Cons::Load {
            key: k,
            dst: rl,
            region: m.thrown,
        },
    );
    let recv = m.node_l("ee-remove-announce");
    m.cons(
        rl,
        Cons::Guard {
            test: guard::NOT_UNDEF,
            from: target,
            dst: recv,
        },
    );
    let meta = str_node(m, "removeListener");
    let emit = named(m, "emit");
    step_mcall_named(
        m,
        call,
        disc,
        recv,
        emit,
        StepArgs {
            args: vec![meta, ty, announced],
            arg_list: ArgList::Complete,
            spread: Vec::new(),
        },
        Some("removeListener"),
    );
}

/// Rule EE-ADD: node's `_addListener(target, type, listener, prepend)` on
/// the program's map (runtime `add_stream_listener_for_event_with_options`,
/// `add_listener_fast`): `events = target._events`; a defined
/// `events.newListener` emits `newListener` on the target first (with the
/// original listener, also for `once`); `existing = events[type]`;
/// `undefined`: `events[type] = stored` and `++target._eventsCount`; a
/// function: `events[type] = [existing, stored]` (prepend: `[stored,
/// existing]`); any other value is a list: `existing.push(stored)`
/// (prepend: `unshift`), which runs the list's own method. Then the leak
/// check reads `target._maxListeners` and the list's `length` and
/// `warned`, and may set `warned`. `stored` is the listener, or the once
/// wrapper (`once_wrapper`).
///
/// Rule EE-NEW: a primitive `_events` (runtime `events_of` is `None`) is
/// replaced by a fresh map at the call (`reset_events`: `target._events =
/// map`, `target._eventsCount = 0`), and the listener goes there. PERRY vs
/// NODE: the runtime does so for any primitive; node only for `undefined`
/// (`null` throws at `events.newListener`).
pub(super) fn program_events_add(
    m: &mut Model,
    origin: Tok,
    call: CallId,
    prepend: bool,
    stored: NodeId,
) {
    let c = m.calls[call as usize].clone();
    let Some(&listener) = c.arg(1) else {
        return;
    };
    // The runtime's own [[Set]]s, at no program store site.
    let site = m.anon_post_site("EventEmitter registration (_addListener)");
    let region = c.region;
    let target = m.node_l("ee-target");
    m.add_tok(target, origin);
    let (_, events) = events_of(m, target);
    // EE-NEW, on the program's own objects (a realm-born emitter always
    // holds the runtime's map).
    let owner = m.node_l("ee-owner");
    m.cons(
        target,
        Cons::EventsPart {
            part: events_part::OWNER,
            dst: owner,
        },
    );
    let owned = m.node_l("ee-owner-events");
    let k = named(m, "_events");
    m.cons(
        owner,
        Cons::Load {
            key: k,
            dst: owned,
            region: m.thrown,
        },
    );
    let prims = m.node_l("ee-events-prim");
    m.cons(
        owned,
        Cons::EventsPart {
            part: events_part::PRIM,
            dst: prims,
        },
    );
    for test in [
        guard::NULLISH,
        guard::BOXED_NUM,
        guard::BOXED_STR,
        guard::BOXED_BOOL,
        guard::BOXED_OTHER,
    ] {
        let made = fresh_events(m, call, origin, owner, prims, test);
        m.edge(made, events);
    }
    // `events.newListener !== undefined`: `target.emit("newListener", type, listener)`.
    let nl = m.node_l("ee-new-listener");
    let k = named(m, "newListener");
    m.cons(
        events,
        Cons::Load {
            key: k,
            dst: nl,
            region: m.thrown,
        },
    );
    let announce = m.node_l("ee-announce");
    m.cons(
        nl,
        Cons::Guard {
            test: guard::NOT_UNDEF,
            from: target,
            dst: announce,
        },
    );
    let meta = str_node(m, "newListener");
    let ty = event_arg(m, call);
    let emit = named(m, "emit");
    step_mcall_named(
        m,
        call,
        1,
        announce,
        emit,
        StepArgs {
            args: vec![meta, ty, listener],
            arg_list: ArgList::Complete,
            spread: Vec::new(),
        },
        Some("newListener"),
    );
    // `existing = events[type]`.
    let key = event_key(m, call);
    let existing = m.node_l("ee-existing");
    m.cons(
        events,
        Cons::Load {
            key,
            dst: existing,
            region: m.thrown,
        },
    );
    // `undefined`: `events[type] = stored; ++target._eventsCount`.
    let first = m.node_l("ee-first");
    m.cons(
        existing,
        Cons::Guard {
            test: guard::UNDEF,
            from: stored,
            dst: first,
        },
    );
    m.cons(
        events,
        Cons::Store {
            key,
            src: first,
            site,
            region,
        },
    );
    let count = m.node_l("ee-count");
    let k = named(m, "_eventsCount");
    m.cons(
        target,
        Cons::Load {
            key: k,
            dst: count,
            region: m.thrown,
        },
    );
    let one = m.node_l("ee-count-one");
    m.add_prim(one, prim::NUM);
    let counted = m.node_l("ee-count-new");
    m.cons(
        existing,
        Cons::Guard {
            test: guard::UNDEF,
            from: one,
            dst: counted,
        },
    );
    m.cons(
        target,
        Cons::Store {
            key: k,
            src: counted,
            site,
            region,
        },
    );
    // A function: the pair, stored under `type`.
    let func = m.node_l("ee-existing-fn");
    m.cons(
        existing,
        Cons::EventsPart {
            part: events_part::FN,
            dst: func,
        },
    );
    let pair = site_tmpl(m, call, "Array");
    let elems = m.field_any(pair);
    m.edge(func, elems);
    m.edge(stored, elems);
    let pair_node = m.node_l("ee-pair");
    m.add_tok(pair_node, pair);
    let paired = m.node_l("ee-paired");
    m.cons(
        func,
        Cons::Guard {
            test: guard::TRUTHY,
            from: pair_node,
            dst: paired,
        },
    );
    m.cons(
        events,
        Cons::Store {
            key,
            src: paired,
            site,
            region,
        },
    );
    // A list: its own `push` / `unshift`.
    let list = m.node_l("ee-existing-list");
    m.cons(
        existing,
        Cons::EventsPart {
            part: events_part::LIST,
            dst: list,
        },
    );
    let grow = named(m, if prepend { "unshift" } else { "push" });
    step_mcall(
        m,
        call,
        2,
        list,
        grow,
        StepArgs {
            args: vec![stored],
            arg_list: ArgList::Complete,
            spread: Vec::new(),
        },
    );
    // The leak check: `_getMaxListeners(target)`, then the list's
    // `length` and `warned`, and `existing.warned = true`.
    let max = m.node_l("ee-max");
    let k = named(m, "_maxListeners");
    m.cons(
        target,
        Cons::Load {
            key: k,
            dst: max,
            region: m.thrown,
        },
    );
    let checked = m.node_l("ee-checked");
    m.edge(list, checked);
    m.edge(paired, checked);
    let yes = m.node_l("ee-warned-true");
    m.add_prim(yes, prim::BOOL);
    for (k, store) in [("length", false), ("warned", true)] {
        let k = named(m, k);
        let read = m.node_l("ee-check-read");
        m.cons(
            checked,
            Cons::Load {
                key: k,
                dst: read,
                region: m.thrown,
            },
        );
        if store {
            m.cons(
                checked,
                Cons::Store {
                    key: k,
                    src: yes,
                    site,
                    region,
                },
            );
        }
    }
}

/// `events[type]` of the program maps of `target`, split into the
/// function (`FN`) and the list (`LIST`) values.
fn handler_parts(m: &mut Model, events: NodeId, key: Key) -> (NodeId, NodeId) {
    let handler = m.node_l("ee-handler");
    m.cons(
        events,
        Cons::Load {
            key,
            dst: handler,
            region: m.thrown,
        },
    );
    let func = m.node_l("ee-handler-fn");
    m.cons(
        handler,
        Cons::EventsPart {
            part: events_part::FN,
            dst: func,
        },
    );
    let list = m.node_l("ee-handler-list");
    m.cons(
        handler,
        Cons::EventsPart {
            part: events_part::LIST,
            dst: list,
        },
    );
    (func, list)
}

/// The entries of a listener list (`LIST` values). PERRY vs NODE: the
/// runtime copies only a real Array, element by element without [[Get]]
/// (`emit_stream_event_rooted`, `stored_listeners`); a list that is no
/// Array yields nothing; node's `arrayClone` reads `length` and the
/// indices of any list. The element read here is a superset of both.
fn list_entries(m: &mut Model, list: NodeId) -> NodeId {
    let e = m.node_l("ee-list-entry");
    let k = m.elem_key();
    m.cons(
        list,
        Cons::Load {
            key: k,
            dst: e,
            region: m.thrown,
        },
    );
    e
}

/// Rule EE-EMIT: node's `emit(type, ...args)` on the program's map
/// (runtime `emit_stream_event_rooted`): for `"error"`, a defined
/// `events[errorMonitor]` emits `errorMonitor` first (`target.emit`, the
/// receiver's own method); `handler = events[type]`; a function is called
/// with `this` = the emitter and the arguments; a list is copied and each
/// entry called the same way. The unhandled `"error"` throw and the Boolean
/// result are the summary's (`event_emitter_method`). The monitor read is
/// of any key here (a superset of the registered symbol's). Returns what
/// the called listeners return.
pub(super) fn program_events_emit(
    m: &mut Model,
    origin: Tok,
    call: CallId,
    listener_this: ThisArg,
    may_be_error: bool,
) -> NodeId {
    let c = m.calls[call as usize].clone();
    let target = m.node_l("ee-target");
    m.add_tok(target, origin);
    let (_, events) = events_of(m, target);
    let args: Vec<NodeId> = c.args_from(1).to_vec();
    if may_be_error {
        let monitor = m.node_l("ee-error-monitor");
        m.cons(
            events,
            Cons::Load {
                key: Key::Any(0),
                dst: monitor,
                region: m.thrown,
            },
        );
        let recv = m.node_l("ee-monitor-emit");
        m.cons(
            monitor,
            Cons::Guard {
                test: guard::NOT_UNDEF,
                from: target,
                dst: recv,
            },
        );
        let sym = m.node_l("ee-monitor-symbol");
        m.add_prim(sym, prim::SYMBOL);
        let emit = named(m, "emit");
        let mut margs = vec![sym];
        margs.extend(args.iter().copied());
        step_mcall(
            m,
            call,
            3,
            recv,
            emit,
            StepArgs {
                args: margs,
                arg_list: c.arg_list,
                spread: c.spread.clone(),
            },
        );
    }
    let key = event_key(m, call);
    let (func, list) = handler_parts(m, events, key);
    let results = m.node_l("ee-emit-results");
    let r = step_call(
        m,
        call,
        4,
        func,
        listener_this.clone(),
        StepArgs {
            args: args.clone(),
            arg_list: c.arg_list,
            spread: c.spread.clone(),
        },
    );
    m.edge(r, results);
    let entries = list_entries(m, list);
    let r = step_call(
        m,
        call,
        5,
        entries,
        listener_this,
        StepArgs {
            args,
            arg_list: c.arg_list,
            spread: c.spread.clone(),
        },
    );
    m.edge(r, results);
    results
}

/// `listener.listener` of the callable values of `entries` that is neither
/// `undefined` nor `null`, into `dst` (runtime `unwrap_listener`: a
/// callable entry's own `listener`; node: `evlistener.listener ||
/// evlistener` for one function, a function `listener` in a list).
fn unwrapped(m: &mut Model, entries: NodeId, dst: NodeId) {
    let func = m.node_l("ee-unwrap-fn");
    m.cons(
        entries,
        Cons::EventsPart {
            part: events_part::FN,
            dst: func,
        },
    );
    let inner = m.node_l("ee-unwrap-read");
    let k = named(m, "listener");
    m.cons(
        func,
        Cons::Load {
            key: k,
            dst: inner,
            region: m.thrown,
        },
    );
    m.cons(inner, Cons::NotNullish { dst });
}

/// Rule EE-LIST: `listeners(type)` / `rawListeners(type)` on the program's
/// map (runtime `stream_listeners_array_for_event`): the entries of
/// `events[type]` in a new Array `fa` holds; `listeners` also holds each
/// callable entry's `listener` (a once wrapper's original). `cell`: the
/// summary's internal entries, unwrapped the same way.
pub(super) fn program_events_listeners(
    m: &mut Model,
    origin: Tok,
    call: CallId,
    unwrap: bool,
    cell: NodeId,
    fa: NodeId,
) {
    let target = m.node_l("ee-target");
    m.add_tok(target, origin);
    let (_, events) = events_of(m, target);
    let key = event_key(m, call);
    let (func, list) = handler_parts(m, events, key);
    let entries = list_entries(m, list);
    m.edge(func, fa);
    m.edge(entries, fa);
    if unwrap {
        unwrapped(m, func, fa);
        unwrapped(m, entries, fa);
        unwrapped(m, cell, fa);
    }
}

/// Rule EE-COUNT: `listenerCount(type[, listener])` on the program's map:
/// the reads of `target._events` and `events[type]` (an accessor or a
/// Proxy trap runs); the count is a Number (`event_emitter_method`).
pub(super) fn program_events_count(m: &mut Model, origin: Tok, call: CallId) {
    let target = m.node_l("ee-target");
    m.add_tok(target, origin);
    let (_, events) = events_of(m, target);
    let key = event_key(m, call);
    handler_parts(m, events, key);
}

/// `getMaxListeners()`: `target._maxListeners` when it is not `undefined`,
/// of any type the program stored; else the default, a Number
/// (`event_emitter_method`).
pub(super) fn program_events_max(m: &mut Model, origin: Tok, call: CallId) {
    let target = m.node_l("ee-target");
    m.add_tok(target, origin);
    let held = m.node_l("ee-max");
    let k = named(m, "_maxListeners");
    m.cons(
        target,
        Cons::Load {
            key: k,
            dst: held,
            region: m.thrown,
        },
    );
    let ret = m.calls[call as usize].ret;
    m.cons(
        held,
        Cons::Guard {
            test: guard::NOT_UNDEF,
            from: held,
            dst: ret,
        },
    );
}

/// Rule EE-REMOVE: node's `removeListener(type, listener)` on the program's
/// map (runtime `remove_stream_listener_for_event`). `list = events[type]`;
/// a function (the listener, or a wrapper whose `listener` it is):
/// `--target._eventsCount`, then `delete events[type]`, or, at count 0,
/// `target._events` = a fresh map; a defined `events.removeListener` emits
/// `removeListener` with `list.listener || listener`. A list: the runtime
/// removes the last matching entry in place (`js_array_splice`, a real
/// Array only), and a list left with one entry is replaced by it
/// (`events[type] = list[0]`); then the same announcement with `listener`.
/// The in-place removal is the list's `splice` here (its length and index
/// delete, `array_method`): a superset, since a program `splice` override
/// or a Proxy trap would run there while the runtime's internal splice
/// runs none.
pub(super) fn program_events_remove(
    m: &mut Model,
    origin: Tok,
    target: NodeId,
    call: CallId,
    key: Key,
    ty: NodeId,
    listener: NodeId,
) {
    let site = m.anon_post_site("EventEmitter removeListener");
    let region = m.calls[call as usize].region;
    let (_, events) = events_of(m, target);
    let (func, list) = handler_parts(m, events, key);
    // A function entry.
    let inner = m.node_l("ee-remove-inner");
    let k = named(m, "listener");
    m.cons(
        func,
        Cons::Load {
            key: k,
            dst: inner,
            region: m.thrown,
        },
    );
    let count = m.node_l("ee-count");
    let k = named(m, "_eventsCount");
    m.cons(
        target,
        Cons::Load {
            key: k,
            dst: count,
            region: m.thrown,
        },
    );
    let num = m.node_l("ee-count-num");
    m.add_prim(num, prim::NUM);
    let counted = m.node_l("ee-count-less");
    m.cons(
        func,
        Cons::Guard {
            test: guard::TRUTHY,
            from: num,
            dst: counted,
        },
    );
    m.cons(
        target,
        Cons::Store {
            key: k,
            src: counted,
            site,
            region,
        },
    );
    fresh_events(m, call, origin, target, func, guard::TRUTHY);
    let gone = m.node_l("ee-remove-from");
    m.cons(
        func,
        Cons::Guard {
            test: guard::TRUTHY,
            from: events,
            dst: gone,
        },
    );
    let reason = m.reason("EventEmitter removeListener deletes events[type]");
    match key {
        Key::Named(a) => m.cons(gone, Cons::DeleteKey { key: a, reason }),
        Key::Any(_) => m.cons(
            gone,
            Cons::Hard {
                kind: Hard::E7Delete,
                reason,
            },
        ),
    }
    let announced = m.node_l("ee-remove-announced");
    m.cons(inner, Cons::NotNullish { dst: announced });
    m.edge(listener, announced);
    let fn_recv = m.node_l("ee-remove-fn-target");
    m.cons(
        func,
        Cons::Guard {
            test: guard::TRUTHY,
            from: target,
            dst: fn_recv,
        },
    );
    announce_removal(m, call, 6, fn_recv, events, ty, announced);
    // A list entry.
    let pos = m.node_l("ee-remove-position");
    m.add_prim(pos, prim::NUM);
    let splice = named(m, "splice");
    step_mcall(
        m,
        call,
        7,
        list,
        splice,
        StepArgs {
            args: vec![pos, pos],
            arg_list: ArgList::Complete,
            spread: Vec::new(),
        },
    );
    let entries = list_entries(m, list);
    m.cons(
        events,
        Cons::Store {
            key,
            src: entries,
            site,
            region,
        },
    );
    let list_recv = m.node_l("ee-remove-list-target");
    m.cons(
        list,
        Cons::Guard {
            test: guard::TRUTHY,
            from: target,
            dst: list_recv,
        },
    );
    announce_removal(m, call, 8, list_recv, events, ty, listener);
}

/// Rule EE-REMOVE-ALL: node's `removeAllListeners(type)` on the program's
/// map (runtime `emit_remove_listener_if_watched` per removed listener):
/// with a defined `events.removeListener`, each listener of `events[type]`
/// (of every key without `type`, `key` = any) is announced as
/// `removeListener` does: `target.emit("removeListener", type,
/// listener.listener ?? listener)`. The runtime calls the `removeListener`
/// listeners from this call, synchronously (R-HELD: no declaration names
/// that call; the model makes it here).
pub(super) fn program_events_remove_all(
    m: &mut Model,
    target: NodeId,
    call: CallId,
    key: Key,
    ty: NodeId,
) {
    let (_, events) = events_of(m, target);
    let (func, list) = handler_parts(m, events, key);
    let entries = list_entries(m, list);
    let all = m.node_l("ee-remove-all-entry");
    m.edge(func, all);
    m.edge(entries, all);
    let announced = m.node_l("ee-remove-all-announced");
    unwrapped(m, all, announced);
    m.edge(all, announced);
    announce_removal(m, call, 9, target, events, ty, announced);
}

/// Rule EE-CAPTURE: an emitter with `captureRejections` (node's
/// `addCatch`; runtime event_emitter capture path) emits `error` on itself
/// with the rejection reason of a promise a listener returned:
/// `target.emit("error", reason)` from the event loop. No declaration names
/// that call (R-HELD); the model makes it at the `emit` whose listener
/// returned the promise, or calls its `Symbol.for("nodejs.rejection")`
/// method. Every emitter is taken to capture, but the `error`
/// emit exists only once some listener result holds a rejection reason
/// (undefined included): an emitter whose listeners return no promise that
/// can reject gets no call, so the superset costs no facts there.
pub(super) fn capture_rejections(m: &mut Model, call: CallId, target: NodeId, results: NodeId) {
    let reason = m.node_l("ee-capture-reason");
    let ra = crate::builtins::promise_reason_atom(m);
    m.cons(
        results,
        Cons::Load {
            key: Key::Named(ra),
            dst: reason,
            region: m.thrown,
        },
    );
    let recv = m.node_l("ee-capture-target");
    for test in [guard::UNDEF, guard::NOT_UNDEF] {
        m.cons(
            reason,
            Cons::Guard {
                test,
                from: target,
                dst: recv,
            },
        );
    }
    let meta = str_node(m, "error");
    let emit = named(m, "emit");
    step_mcall_named(
        m,
        call,
        10,
        recv,
        emit,
        StepArgs {
            args: vec![meta, reason],
            arg_list: ArgList::Complete,
            spread: Vec::new(),
        },
        Some("error"),
    );
    // With a function under `Symbol.for("nodejs.rejection")` node calls it
    // instead: `ee[kRejection](reason, type, ...args)` (both, a superset).
    let c = m.calls[call as usize].clone();
    let rejection = named(m, &format!("{}nodejs.rejection", crate::model::SF_PREFIX));
    let mut args = vec![reason, event_arg(m, call)];
    args.extend(c.args_from(1).iter().copied());
    step_mcall(
        m,
        call,
        11,
        recv,
        rejection,
        StepArgs {
            args,
            arg_list: c.arg_list,
            spread: c.spread.clone(),
        },
    );
}

/// Rule EE-ONCE: node's `_onceWrap(target, type, listener)` (perry-runtime
/// `once_wrap`): a function value of its own per registration site, whose
/// own `listener` is the original (`length` 0, `name` "wrapper"; PERRY vs
/// NODE: node v26's `function wrapper` also has an own `prototype`). Its
/// parts are `Model::once_wraps`; a call runs `once_wrapper_call`.
pub(super) fn once_wrapper(m: &mut Model, origin: Tok, call: CallId) -> NodeId {
    let c = m.calls[call as usize].clone();
    let site = c.site;
    let key = event_key(m, call);
    let i = match m.once_wrap_index.get(&site) {
        Some(&i) => i,
        None => {
            let i = m.once_wraps.len() as u32;
            let parts = OnceWrap {
                origin,
                target: m.node_l("once-target"),
                ty: m.node_l("once-type"),
                listener: m.node_l("once-listener"),
                key,
                removal: None,
            };
            m.once_wraps.push(parts);
            m.once_wrap_index.insert(site, i);
            i
        }
    };
    if m.once_wraps[i as usize].key != key {
        m.once_wraps[i as usize].key = Key::Any(0);
        if m.once_wraps[i as usize].removal.is_some() {
            once_removal(m, i);
        }
    }
    let OnceWrap {
        target,
        ty,
        listener,
        ..
    } = m.once_wraps[i as usize].clone();
    m.add_tok(target, origin);
    let event = event_arg(m, call);
    m.edge(event, ty);
    if let Some(&l) = c.arg(1) {
        m.edge(l, listener);
    }
    let w = m.tok(TokKind::BuiltinFn(Native::OnceWrapper(i)));
    let la = m.atom("listener");
    let own = m.field(w, la);
    m.edge(listener, own);
    let na = m.atom("name");
    let name = m.field(w, na);
    let strs = {
        let a = m.atom("wrapper");
        m.str_set(&[a])
    };
    m.add_s(name, &[], prim::STR, strs);
    let lena = m.atom("length");
    let len = m.field(w, lena);
    m.add_prim(len, prim::NUM);
    let n = m.node_l("once-wrapper");
    m.add_tok(n, w);
    n
}

/// Once wrapper `i`'s removal of itself (runtime `ns_once_wrapper`):
/// `target.removeListener(type, wrapper)` (the target's own method; with
/// none callable, the runtime's removal, `program_events_remove`, which
/// runs here in either case: a superset). Every operand is a part of the
/// wrapper, so the steps run for one call per wrapper: a removal announces
/// `removeListener`, whose listeners may be once wrappers again, and steps
/// per caller multiply without end. The call has no program site
/// (`Model::origin_of`): it is in no one caller's body. Returns the node of
/// what the removal throws.
fn once_removal(m: &mut Model, i: u32) -> NodeId {
    let OnceWrap {
        origin,
        target,
        ty,
        key,
        removal,
        ..
    } = m.once_wraps[i as usize].clone();
    let call = match removal {
        Some((call, done)) if done == key => return m.calls[call as usize].region,
        Some((call, _)) => call,
        None => {
            let call = m.calls.len() as CallId;
            let ret = m.node_l("once-removal-ret");
            let region = m.node_l("once-removal-raise");
            m.calls.push(CallSite {
                arg_list: crate::model::ArgList::Complete,
                ordered_spreads: Vec::new(),
                first_arg_fixed: false,
                spread_pos: None,
                this: ThisArg::Undef,
                args: Vec::new(),
                spread: Vec::new(),
                ret,
                site: call,
                region,
                fwd_of: None,
                own_to: None,
            });
            call
        }
    };
    // Before the steps: they may call this wrapper again.
    m.once_wraps[i as usize].removal = Some((call, key));
    let w = m.tok(TokKind::BuiltinFn(Native::OnceWrapper(i)));
    let wn = m.node_l("once-wrapper");
    m.add_tok(wn, w);
    let rl = named(m, "removeListener");
    step_mcall(
        m,
        call,
        1,
        target,
        rl,
        StepArgs {
            args: vec![ty, wn],
            arg_list: ArgList::Complete,
            spread: Vec::new(),
        },
    );
    program_events_remove(m, origin, target, call, key, ty, wn);
    m.calls[call as usize].region
}

/// A call of once wrapper `i` (runtime `ns_once_wrapper`): unless it fired,
/// its removal (`once_removal`), then `listener` with `this` = the target
/// and the call's arguments; the result is the listener's, or `undefined`
/// (fired, or no callable listener).
pub(crate) fn once_wrapper_call(m: &mut Model, call: CallId, i: u32) {
    let c = m.calls[call as usize].clone();
    let raised = once_removal(m, i);
    m.edge(raised, c.region);
    let OnceWrap {
        target, listener, ..
    } = m.once_wraps[i as usize].clone();
    let r = step_call(
        m,
        call,
        2,
        listener,
        ThisArg::Node(target),
        StepArgs {
            args: c.args.clone(),
            arg_list: c.arg_list,
            spread: c.spread.clone(),
        },
    );
    m.edge(r, c.ret);
    m.add_prim(c.ret, prim::UNDEF);
}
