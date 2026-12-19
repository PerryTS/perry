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

/// Where a host Worker construct is modelled (rule W-HOST): the generator
/// for HIR `Expr::WorkerNew`, the solver for `new` of the
/// `node:worker_threads.Worker` value (rule W-VAL, `worker_construct`).
/// Both are perry-stdlib `worker_new_prepared`: one model, two places that
/// make its nodes and the host's calls.
pub(crate) trait WorkerSite {
    fn model(&mut self) -> &mut Model;
    /// A fresh node of the construct.
    fn node(&mut self, what: &'static str) -> NodeId;
    /// The call `disc` the host makes for the Worker, its callee given by
    /// the caller; its throw is the host's report.
    fn host_call(&mut self, this: ThisArg, args: Vec<NodeId>, disc: u32) -> CallId;
}

/// W-HOST: the `filename` operand of `new Worker(filename, options)`. An eval-mode
/// Worker runs JS SOURCE and stays unmodeled (CLOSED-WORLD PREMISE: no
/// eval / dynamic code; perry-stdlib runs `worker_eval_not_compiled`).
/// The worker module is a program module run in its own agent with its own
/// realm; the construct shares no value with it: the filename is converted
/// to a string (a URL: ToString, its href), each option is read by [[Get]]
/// (getters run), workerData / argv / env are cloned (StructuredSerialize
/// reads their values recursively, getters run; argv and env values are
/// string-coerced), transferList items are detached.
pub(crate) fn worker_filename<S: WorkerSite>(s: &mut S, filename: NodeId, region: NodeId) {
    let m = s.model();
    let rf = m.reason("Worker filename");
    m.cons(
        filename,
        Cons::Implicit {
            reason: rf,
            proto: Protocol::ToPrimitive,
            region,
        },
    );
}

/// W-HOST: the `options` operand of `new Worker` (`worker_filename`).
pub(crate) fn worker_options<S: WorkerSite>(s: &mut S, o: NodeId, region: NodeId) {
    let opt = s.node("load");
    let m = s.model();
    m.cons(
        o,
        Cons::Load {
            key: Key::any(),
            dst: opt,
            region,
        },
    );
    let rc = m.reason("Worker option cloned");
    m.cons(
        opt,
        Cons::Implicit {
            reason: rc,
            proto: Protocol::Clone,
            region,
        },
    );
    let item = s.node("load");
    let m = s.model();
    m.cons(
        opt,
        Cons::Load {
            key: Key::any(),
            dst: item,
            region,
        },
    );
    let rs = m.reason("Worker argv/env value");
    m.cons(
        item,
        Cons::Implicit {
            reason: rs,
            proto: Protocol::ToPrimitive,
            region,
        },
    );
    let rb = m.reason("B3 transfer list");
    m.cons(
        item,
        Cons::Hard {
            kind: Hard::B3Transfer,
            reason: rb,
        },
    );
    // `transferList` is read as an Array by index, or as an object whose
    // `transfer` is that Array (perry-stdlib worker_threads/clone.rs
    // `legacy_constructor_transfer`; no `@@iterator` read): the second
    // form's items are transferred as well.
    let list = s.node("load");
    let listed = s.node("load");
    let m = s.model();
    let ta = m.atom("transfer");
    m.cons(
        opt,
        Cons::Load {
            key: Key::Named(ta),
            dst: list,
            region,
        },
    );
    m.cons(
        list,
        Cons::Load {
            key: Key::any(),
            dst: listed,
            region,
        },
    );
    m.cons(
        listed,
        Cons::Hard {
            kind: Hard::B3Transfer,
            reason: rb,
        },
    );
}

/// W-HOST: what the host does with the fresh Worker `t` (node `w`), a
/// fresh host object no unknown code holds; the runtime only calls the
/// listeners the program installed on it.
/// - `[[WorkerPayload]]` is `payload`, the clone tree a message delivers
///   (structured clone in the worker's realm, deserialized here).
/// - `[[WorkerEvent]]` is what a web listener gets: for `message` the
///   MessageEvent `mev` (perry-runtime event_target/message_event.rs
///   `delivery`; [[Prototype]] %MessageEvent.prototype% -> %Event.prototype%,
///   no own property; its `data` getter returns its [[data]] slot, the
///   payload), for any other event (`error`, `messageerror`, `exit`) the
///   HOSTEV record `ev` of perry-stdlib worker_threads.rs `event_object`
///   (Object.prototype): exactly the own data fields `type` (the event
///   name), `target` and `currentTarget` (the Worker), `defaultPrevented`
///   (false) and `constructor`, `ctor`, a fresh plain object whose one own
///   field `name` is "Event". No clone value reaches `ev` (worker_pump.rs
///   hands `data` to the "message" event only).
/// - A property handler (`onmessage`, `onerror`, `onmessageerror`, also
///   under any key that may spell it) is called with `this` = the Worker
///   and the event; its throw is reported by the host
///   (`run_resource_scope_catching`): no program `catch` sees it.
/// - The construct queues `process.emit("worker", worker)`
///   (`process_worker_event`).
///
/// Listener registration and `postMessage` are the Worker methods of
/// `bobj_method` (builtins/collections/builtin_objects.rs `worker_method`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn worker_host<S: WorkerSite>(
    s: &mut S,
    t: Tok,
    w: NodeId,
    payload: NodeId,
    mev: Tok,
    ev: Tok,
    ctor: Tok,
) {
    let m = s.model();
    let pa = worker_slot_atom(m, "WorkerPayload");
    let pf = m.field_r(t, pa);
    m.edge(payload, pf);
    let da = worker_slot_atom(m, "data");
    let data = m.field_r(mev, da);
    m.edge(payload, data);
    let na = m.atom("name");
    let name = m.field(ctor, na);
    m.add_prim(name, prim::STR);
    for (k, p, v) in [
        ("type", prim::STR, None),
        ("target", 0, Some(t)),
        ("currentTarget", 0, Some(t)),
        ("defaultPrevented", prim::FALSE, None),
        ("constructor", 0, Some(ctor)),
    ] {
        let a = m.atom(k);
        let f = m.field(ev, a);
        if p != 0 {
            m.add_prim(f, p);
        }
        if let Some(v) = v {
            m.add_tok(f, v);
        }
    }
    let ea = worker_slot_atom(m, "WorkerEvent");
    let evn = m.field_r(t, ea);
    m.add_tok(evn, mev);
    m.add_tok(evn, ev);
    let any = m.field_any(t);
    for (i, k) in ["onmessage", "onerror", "onmessageerror"]
        .into_iter()
        .enumerate()
    {
        let m = s.model();
        let a = m.atom(k);
        let f = m.field_r(t, a);
        let arg = s.node("tok");
        s.model()
            .add_tok(arg, if k == "onmessage" { mev } else { ev });
        let id = s.host_call(ThisArg::Node(w), vec![arg], i as u32);
        let m = s.model();
        m.cons(f, Cons::Call { call: id });
        m.cons(any, Cons::Call { call: id });
    }
    let p = s.model().tok(TokKind::Builtin(BuiltinNs::Process));
    let pn = s.node("tok");
    s.model().add_tok(pn, p);
    let name = s.node("worker-event-name");
    s.model().add_prim(name, prim::STR);
    let emit = s.host_call(ThisArg::Node(pn), vec![name, w], 3);
    let tick = s.host_call(ThisArg::Node(pn), vec![w], 4);
    process_worker_event(s.model(), w, emit, tick);
}

/// Rule W-VAL switch: `PERRY_FACTS_WORKERVAL=0` leaves `new` of the
/// `node:worker_threads.Worker` value the unknown constructor.
pub(crate) fn worker_value_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_WORKERVAL").as_deref() != Ok("0"))
}

/// Rule W-VAL: `F` is the `node:worker_threads.Worker` constructor value.
pub(crate) fn is_worker_constructor(identity: &str) -> bool {
    identity == "node:worker_threads.Worker"
}

/// The solver's construct site of rule W-VAL: nodes of the `new` call `by`
/// (its native frame), host calls made under it (`Model::chain_call`).
struct SolveWorker<'m> {
    m: &'m mut Model,
    by: CallId,
}

impl WorkerSite for SolveWorker<'_> {
    fn model(&mut self) -> &mut Model {
        self.m
    }

    fn node(&mut self, what: &'static str) -> NodeId {
        let n = self.m.node_l(what);
        let frame = self.m.call_run(self.by);
        self.m.set_native_frame(n, frame);
        n
    }

    fn host_call(&mut self, this: ThisArg, args: Vec<NodeId>, disc: u32) -> CallId {
        let ret = self.node("worker-host-ret");
        let target = self.node("worker-host-target");
        let region = self.m.host_report;
        let site = self.m.calls.len() as CallId;
        self.m.chain_call(
            self.by,
            disc,
            target,
            CallSite {
                arg_list: crate::model::ArgList::Complete,
                ordered_spreads: Vec::new(),
                first_arg_fixed: false,
                spread_pos: None,
                this,
                args,
                spread: vec![],
                ret,
                site,
                region,
                fwd_of: None,
                top_recv: false,
            },
            |_, _, _| {},
        )
    }
}

/// Rule W-VAL: `new F(filename, options)` at `call`, `F` the
/// `node:worker_threads.Worker` value read off the module
/// (`const { Worker } = require("worker_threads")`, `wt.Worker`, a stored
/// reference). perry-runtime constructs it with the Worker perry-stdlib
/// registers (class_registry/construct.rs `worker_threads_construct` ->
/// `js_worker_threads_worker_new_by_spec(args[0], args[1])` ->
/// `worker_new_prepared`), the construct HIR `Expr::WorkerNew` compiles
/// to: the W-HOST model, its objects born at `call`. A spread argument's
/// elements may be either operand.
pub(crate) fn worker_construct(m: &mut Model, call: CallId) {
    let c = m.calls[call as usize].clone();
    let mut s = SolveWorker { m, by: call };
    let mut filenames: Vec<NodeId> = c.args.first().copied().into_iter().collect();
    let mut options: Vec<NodeId> = c.args.get(1).copied().into_iter().collect();
    for &sp in &c.spread {
        let e = s.node("worker-spread-arg");
        s.m.cons(
            sp,
            Cons::Load {
                key: Key::any(),
                dst: e,
                region: c.region,
            },
        );
        filenames.push(e);
        options.push(e);
    }
    for &f in &filenames {
        worker_filename(&mut s, f, c.region);
    }
    for &o in &options {
        worker_options(&mut s, o, c.region);
    }
    let t = site_tmpl(s.m, call, "Worker");
    let w = s.node("tok");
    s.m.add_tok(w, t);
    ret_tok(s.m, call, t);
    let payload = s.m.clone_any(call, &[]);
    let mev = site_tmpl(s.m, call, "MessageEvent.prototype");
    let ev = site_tmpl(s.m, call, "hostrecord");
    let ctor = native_protocol::anon_tmpl(s.m, "hostrecord");
    worker_host(&mut s, t, w, payload, mev, ev, ctor);
}
