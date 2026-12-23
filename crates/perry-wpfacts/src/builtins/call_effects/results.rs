//! Call results and arguments: the primitive or token a summary returns.

use crate::builtins::*;

pub(in crate::builtins) fn ret_prim(m: &mut Model, call: CallId, p: u16) {
    let ret = m.calls[call as usize].ret;
    m.add_prim(ret, p);
}

/// The result of a builtin method the model describes no result of: it may be
/// any value, the receiver, a fresh object of any kind or an argument
/// included (ECMA-262 10.3.1 [[Call]] of a built-in function returns what its
/// steps say). Never a narrower guess: every fact drawn from the result would
/// be false where the guess leaves a value out.
pub(in crate::builtins) fn ret_undescribed(m: &mut Model, call: CallId) {
    let ret = m.calls[call as usize].ret;
    m.add_top(ret, |_| "result of an undescribed builtin method".into());
    m.add_prim(ret, prim::ALL);
}

pub(in crate::builtins) fn ret_tok(m: &mut Model, call: CallId, t: Tok) {
    let ret = m.calls[call as usize].ret;
    if t == TOP && m.diagnostic.as_ref().is_some_and(|d| d.census.is_some()) {
        // All non-literal TOP returns here forward the native receiver.
        // Prefer its actual node over the native callee's active rule node.
        let this_node = match m.calls[call as usize].this {
            ThisArg::Node(n) => Some(n),
            _ => None,
        };
        let cause = m.diagnostic.as_ref().unwrap().cause_node;
        let source = this_node
            .into_iter()
            .chain([m.cur_src])
            .chain(cause)
            .find(|&n| {
                m.nodes
                    .get(n as usize)
                    .is_some_and(|v| v.pts.contains_tok(TOP))
            });
        if let Some(source) = source {
            let c = m.diagnostic.as_mut().unwrap().census.as_mut().unwrap();
            c.top_edges.insert((source, ret));
            let saved = std::mem::replace(&mut c.injecting, true);
            m.add_tok(ret, t);
            m.diagnostic
                .as_mut()
                .unwrap()
                .census
                .as_mut()
                .unwrap()
                .injecting = saved;
        } else {
            // A synthetic call can supply TOP as a token, with no value
            // node: the first node receiving that external input is here.
            m.add_top(ret, |_| {
                "implicit native receiver from unmodeled code".into()
            });
        }
        return;
    }
    m.add_tok(ret, t);
}

pub(in crate::builtins) fn arg(m: &Model, call: CallId, i: usize) -> Option<NodeId> {
    m.calls[call as usize].arg(i).copied()
}

/// Every fixed argument value plus the elements of every spread array.
pub(in crate::builtins) fn all_arg_values(m: &mut Model, call: CallId) -> NodeId {
    let c = m.calls[call as usize].clone();
    let out = m.node_l("argvals");
    for &a in &c.args {
        m.edge(a, out);
    }
    let ek = m.elem_key();
    for &s in &c.spread {
        m.cons(
            s,
            Cons::Load {
                key: ek,
                dst: out,
                region: m.thrown,
            },
        );
    }
    out
}

/// RTREAD14: the event the runtime calls a handler it reads by global name
/// with (`Gen::runtime_global_handlers`), born at that call when a value
/// first reaches the handler's field: a MessageEvent (perry-runtime
/// event_target/message_event.rs `delivery_with_ports`, [[Prototype]]
/// %MessageEvent.prototype%, no own property) whose [[data]] is the
/// structured clone of what the parent posted (perry-stdlib
/// channel_pump.rs `deserialize_message`; thread/clone_write.rs Message
/// mode): fresh ordinary objects and arrays, Map, Set, Date, RegExp, Error,
/// ArrayBuffer and typed arrays, each holding the others and any primitive;
/// never a program object, function or prototype. The same model as the
/// main side's Worker message (`Gen::worker_host`).
pub(crate) fn runtime_global_event(m: &mut Model, call: CallId) {
    let Some(ev) = m.runtime_event else {
        return;
    };
    m.runtime_event_born = true;
    let mut tree = Vec::new();
    for what in [
        "json",
        "Array",
        "Map",
        "Set",
        "Date",
        "RegExp",
        "Error",
        "ArrayBuffer",
        "TypedArray",
    ] {
        tree.push(site_tmpl(m, call, what));
    }
    for &o in &tree {
        let fa = m.field_any(o);
        m.add_prim(fa, prim::ALL);
        for &x in &tree {
            m.add_tok(fa, x);
        }
    }
    let mev = site_tmpl(m, call, "MessageEvent.prototype");
    let da = worker_slot_atom(m, "data");
    let data = m.field_r(mev, da);
    m.add_prim(data, prim::ALL);
    for &x in &tree {
        m.add_tok(data, x);
    }
    m.add_tok(ev, mev);
}
