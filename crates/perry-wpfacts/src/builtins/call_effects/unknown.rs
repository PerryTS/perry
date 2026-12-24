//! Unknown methods: a call without a summary, whose arguments escape to
//! top.

use crate::builtins::*;

pub(in crate::builtins) fn unknown_method(m: &mut Model, call: CallId, why: &str) {
    unknown_method_proto(m, call, why, None, false)
}

/// `unknown_method`, where argument `proto` becomes a prototype
/// (`Object.create`, `setPrototypeOf`): reachable only along the prototype
/// chain of the object it ends up in, it escapes as the prototypes of an
/// escaped value do (`Model::chain_sinks`), no runtime-owned object given
/// to unknown code. `own`: the method is the runtime's own method of its
/// receiver (a builtin namespace's, a builtin function's), which gives that
/// object to no one.
pub(in crate::builtins) fn unknown_method_proto(
    m: &mut Model,
    call: CallId,
    why: &str,
    proto: Option<usize>,
    own: bool,
) {
    let recv = if own { Recv::Own } else { Recv::Given };
    unknown_method_at(m, call, why, proto, recv)
}

/// `unknown_method` called on a primitive receiver (a primitive's method a
/// store into ⊤ may have written onto its prototype): the method runs with
/// the primitive as `this`, so no object of the receiver node reaches it.
/// The arguments escape, the result is ⊤.
pub(in crate::builtins) fn unknown_prim_method(m: &mut Model, call: CallId, why: &str) {
    unknown_method_at(m, call, why, None, Recv::Primitive)
}

/// What the unknown method's `this` is: the receiver given (it escapes),
/// the runtime's own object (`unknown_method_proto`'s `own`), a
/// primitive (nothing escapes), or not read at all: a static whose steps
/// never read the this value (`Object.create`), called as a value with any
/// receiver (`native_namespace_call`), hands it to no one.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::builtins) enum Recv {
    Given,
    Own,
    Primitive,
    Ignored,
}

/// `unknown_method_proto(.., own = true)` for a method of builtin
/// namespace `ns` called without a receiver: its result is what a value of
/// the namespace's realm holder reaches (R-TOP-HOLDS).
pub(in crate::builtins) fn unknown_ns_method(
    m: &mut Model,
    call: CallId,
    why: &str,
    ns: BuiltinNs,
) {
    let t = m.tok(TokKind::Builtin(ns));
    let holder = crate::family_reach::tok_bound(m, t);
    let r = m.reason(why);
    m.held_state_sink(t, r);
    unknown_method_held(m, call, why, None, Recv::Own, Some(holder))
}

pub(in crate::builtins) fn unknown_method_at(
    m: &mut Model,
    call: CallId,
    why: &str,
    proto: Option<usize>,
    recv: Recv,
) {
    unknown_method_held(m, call, why, proto, recv, None)
}

/// `holder`: the bound of the method's result when the call names no
/// receiver (`Some(None)`: none); `None`: derived from the receiver.
fn unknown_method_held(
    m: &mut Model,
    call: CallId,
    why: &str,
    proto: Option<usize>,
    recv: Recv,
    holder: Option<Option<crate::family_reach::TopBound>>,
) {
    // −0 tolerance: unknown code receives the arguments.
    m.zs_call_args(call);
    if !m.realm_held && m.prov.is_some() {
        m.why_hold("method", call, None);
    }
    if crate::unksrc::on() {
        let f = crate::unksrc::call_fn(m, call);
        crate::unksrc::note("method", why, call, f);
        if !m.realm_held {
            crate::unksrc::held("method", why, call, f);
        }
    }
    // Unknown code runs, handed values or not: it holds the realm where code
    // beside the program may name it (`Model::realm_nameable`).
    if !m.realm_held && m.realm_nameable() {
        let r = m.reason("an intrinsic of the realm: unknown code holds the realm");
        if m.keysnap.is_some() {
            m.keysnap_at(
                true,
                &format!("unknown method (unknown_method_at: {why})"),
                Some(call),
                r,
                None,
            );
        }
        if m.restart_on_hold && !m.hold_restart {
            m.hold_why = Some(why.to_string());
        }
        m.hold_realm(r);
    }
    if m.diagnostic.as_ref().is_some_and(|d| d.census.is_some()) {
        let d = m.diagnostic.as_mut().unwrap();
        let c = d.census.as_mut().unwrap();
        let saved = (d.cur_call.replace(call), c.active_gate);
        c.active_gate = c
            .pending_gate
            .take()
            .filter(|(_, _, is_call, id)| *is_call && *id == call)
            .map(|(t, a, _, _)| (t, a));
        unknown_method_proto_inner(m, call, why, proto, recv, holder);
        let d = m.diagnostic.as_mut().unwrap();
        d.cur_call = saved.0;
        d.census.as_mut().unwrap().active_gate = saved.1;
        return;
    }
    unknown_method_proto_inner(m, call, why, proto, recv, holder);
}
fn unknown_method_proto_inner(
    m: &mut Model,
    call: CallId,
    why: &str,
    proto: Option<usize>,
    recv: Recv,
    holder: Option<Option<crate::family_reach::TopBound>>,
) {
    m.diagnostic_builtin(call, |_| format!("opaque-summary:{why}"));
    let c = m.calls[call as usize].clone();
    let r = m.reason(why);
    for (i, &a) in c.args.iter().enumerate() {
        if proto == Some(i) {
            let n = m.node_l("proto-arg");
            m.chain_sinks.insert(n);
            m.cons(n, Cons::TopSink { reason: r });
            m.edge(a, n);
        } else {
            m.sink_node(a, r);
        }
    }
    for &a in &c.spread {
        m.sink_node(a, r);
    }
    // A method run on one receiver token sees that token as `this`, not
    // every token of the receiver node.
    let kept = |m: &Model, t: Tok| recv == Recv::Own && m.named_shared(t).is_some();
    match (m.cur_this, &c.this) {
        _ if matches!(recv, Recv::Primitive | Recv::Ignored) => {}
        // The runtime's own object stays; what it keeps may run.
        (Some(t), _) if kept(m, t) => m.held_state_sink(t, r),
        (Some(t), _) => m.escape(t, r),
        (None, ThisArg::Node(n)) => m.sink_node(*n, r),
        (None, ThisArg::Tok(t)) if kept(m, *t) => m.held_state_sink(*t, r),
        (None, ThisArg::Tok(t)) => m.escape(*t, r),
        (None, ThisArg::Undef) => {}
    }
    // R-TOP-HOLDS: the result is what the method makes on its receiver.
    let at = std::panic::Location::caller();
    let bound = match (m.cur_this, &c.this) {
        _ if recv == Recv::Primitive => Some(crate::family_reach::TopBound::Propagated),
        (Some(t), _) => crate::family_reach::tok_bound(m, t),
        (None, ThisArg::Tok(t)) => crate::family_reach::tok_bound(m, *t),
        (None, ThisArg::Node(n)) => {
            for t in m.nodes[*n as usize].pts.to_sorted() {
                let b = crate::family_reach::tok_bound(m, t);
                crate::family_reach::top_origin(m, b, at);
            }
            Some(crate::family_reach::TopBound::Propagated)
        }
        _ => holder.flatten(),
    };
    m.add_top_bounded(c.ret, bound, |_| format!("result: {why}"));
    m.add_prim(c.ret, prim::ALL);
}

pub(in crate::builtins) fn implicit_args(m: &mut Model, call: CallId, why: &str, proto: Protocol) {
    let c = m.calls[call as usize].clone();
    let r = m.reason(why);
    for &a in c.args.iter().chain(c.spread.iter()) {
        m.why_implicit(a, r, call);
        m.cons(
            a,
            Cons::Implicit {
                reason: r,
                proto,
                region: m.thrown,
            },
        );
    }
}

/// Another unit's accessor on a shared object (`Model::replay_shared`), a
/// function this unit cannot see: what a lookup reached it from (its
/// receiver) and what a setter is given reach that unit's code, and a
/// getter returns an unknown value.
pub fn other_unit_accessor(m: &mut Model) -> Tok {
    if let Some(t) = m.other_accessor {
        return t;
    }
    let fx = m.funcs.len() as FnIdx;
    let tok = m.tok(TokKind::Func(fx, NO_CTX));
    let this = m.node_l("this(another unit's accessor)");
    let ret = m.node_l("ret(another unit's accessor)");
    let args_all = m.node_l("args(another unit's accessor)");
    let p = m.node_l("another unit's accessor-param");
    let r = m.reason("given to another unit's accessor");
    m.sink_node(this, r);
    m.sink_node(p, r);
    m.add_top(ret, |_| "result of another unit's accessor".into());
    m.add_prim(ret, prim::ALL);
    m.funcs.push(FuncInfo {
        #[cfg(test)]
        body_packet: Default::default(),
        module: 0,
        func_id: u32::MAX,
        raise: u32::MAX,
        name: "<another unit's accessor>".into(),
        params: vec![p],
        rest: None,
        this,
        ret,
        args_all,
        has_arguments: false,
        arguments: None,
        own_test: crate::model::OwnTestBody::Unknown,
        token: tok,
        ctor_of: None,
        lexical_this: false,
        no_summary: true,
        foreign_params: true,
        gen_proto: None,
        gen_fn_protos: None,
        gen_async: false,
        gen_reyields: false,
        proto: None,
        captures: Vec::new(),
        forwards_super: false,
        at_most_once: None,
        parent: NO_FN,
        forwarded: false,
        ret_param: None,
    });
    m.other_accessor = Some(tok);
    tok
}
