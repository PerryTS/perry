//! The calls a builtin makes back into program code: callbacks, member
//! accessors and methods it looks up, and ToPrimitive.

use crate::builtins::*;
use crate::model::NO_NODE;

/// Position value `n` of `c` where the position may also be absent: with
/// a spread argument (`Model::builtin_args_view`) the argument list may end before
/// it, and the rule then reads `undefined` there (a `thisArg`).
pub(in crate::builtins) fn maybe_absent(m: &mut Model, c: &CallSite, n: NodeId) -> NodeId {
    if c.spread.is_empty() {
        return n;
    }
    let v = m.node_l("spread-arg-or-absent");
    m.set_native_frame(v, m.nodes[n as usize].frame);
    m.edge(n, v);
    m.add_prim(v, prim::UNDEF);
    v
}

/// A native's call of callback `cb` from the run of call `by`.
///
/// Where `by` is itself a callback call a native made (the callee of a
/// callback is a native that calls back: `a.some(Array.prototype.some, 1)`
/// calls `some` on `Object(1)`, whose callback is the element again), its
/// call is the one call of this code position with this many arguments
/// under the chain's root (`Model::chain_call`): a call per run never
/// settles there, since every run makes a new call, whose run on the
/// receiver its new call boxes (`Object(1)` born at the call, 7.1.18
/// ToObject) makes a new call again. Its callee constraint sits on the
/// shared call's own target node, added once; every run's `cb` flows in.
#[track_caller]
pub(in crate::builtins) fn cb_call(
    m: &mut Model,
    by: CallId,
    cb: NodeId,
    this: ThisArg,
    args: Vec<NodeId>,
    arg_list: ArgList,
) -> NodeId {
    // CALLREGION (ECMA-262 7.3.14 Call, 14.15): the builtin calls `cb`
    // synchronously, so an abrupt completion of `cb` is the builtin's
    // own, thrown into the region of the call `by` made it for.
    let region = m.calls[by as usize].region;
    cb_call_in(m, by, cb, this, args, arg_list, region)
}

/// `cb_call` whose callback throws into `region` (a job's own promise, or
/// the host for a callback the event loop calls; R-JOBTHROW).
#[track_caller]
pub(in crate::builtins) fn cb_call_in(
    m: &mut Model,
    by: CallId,
    cb: NodeId,
    this: ThisArg,
    args: Vec<NodeId>,
    arg_list: ArgList,
    region: NodeId,
) -> NodeId {
    cb_call_spread_in(
        m,
        by,
        cb,
        CbArgs {
            this,
            args,
            arg_list,
            spread: vec![],
        },
        region,
        None,
    )
}

/// What a builtin passes to its callback.
pub(crate) struct CbArgs {
    pub(crate) this: ThisArg,
    pub(crate) args: Vec<NodeId>,
    pub(crate) arg_list: ArgList,
    pub(crate) spread: Vec<NodeId>,
}

/// `cb_call_in` that also forwards spread arguments (`spread`: arrays whose
/// elements may land in any later parameter), as `Function.prototype.call`
/// forwards its caller's.
#[track_caller]
pub(in crate::builtins) fn cb_call_spread_in(
    m: &mut Model,
    by: CallId,
    cb: NodeId,
    CbArgs {
        this,
        args,
        arg_list,
        spread,
    }: CbArgs,
    region: NodeId,
    first_literal: Option<Atom>,
) -> NodeId {
    let ret = m.node_l("cb-ret");
    m.set_native_frame(ret, m.call_run(by));
    cb_call_into(
        m,
        by,
        cb,
        CbArgs {
            this,
            args,
            arg_list,
            spread,
        },
        region,
        first_literal,
        ret,
    );
    ret
}

/// `cb_call` whose result the builtin reads only when `read`: `NO_NODE`
/// otherwise (`forEach` drops what its callback returns, `some` only tests
/// it: ToBoolean runs no program code).
#[track_caller]
pub(in crate::builtins) fn cb_call_read(
    m: &mut Model,
    by: CallId,
    cb: NodeId,
    this: ThisArg,
    args: Vec<NodeId>,
    arg_list: ArgList,
    read: bool,
) -> NodeId {
    let region = m.calls[by as usize].region;
    let ret = match read {
        true => {
            let ret = m.node_l("cb-ret");
            m.set_native_frame(ret, m.call_run(by));
            ret
        }
        false => NO_NODE,
    };
    cb_call_into(
        m,
        by,
        cb,
        CbArgs {
            this,
            args,
            arg_list,
            spread: vec![],
        },
        region,
        None,
        ret,
    );
    ret
}

/// `cb_call_in` whose result nothing reads.
#[track_caller]
pub(in crate::builtins) fn cb_run_in(
    m: &mut Model,
    by: CallId,
    cb: NodeId,
    this: ThisArg,
    args: Vec<NodeId>,
    arg_list: ArgList,
    region: NodeId,
) {
    cb_call_into(
        m,
        by,
        cb,
        CbArgs {
            this,
            args,
            arg_list,
            spread: vec![],
        },
        region,
        None,
        NO_NODE,
    );
}

/// The call of `cb_call_spread_in` with its result in `ret` (`NO_NODE`: the
/// builtin does not read it).
#[track_caller]
fn cb_call_into(
    m: &mut Model,
    by: CallId,
    cb: NodeId,
    CbArgs {
        this,
        args,
        arg_list,
        spread,
    }: CbArgs,
    region: NodeId,
    first_literal: Option<Atom>,
    ret: NodeId,
) {
    // A placeholder is for makers that write the argument on the call they
    // get back, never for a callback argument.
    debug_assert!(!args.contains(&NO_NODE));
    // THROW-EXTENT: a callback the native `by` calls whenever it runs (a
    // declared effect's, a job's) has `by`'s call as its synchronous extent.
    let region = match region == m.thrown {
        true => {
            let r = m.calls[by as usize].region;
            m.extent_region(r)
        }
        false => region,
    };
    let site = m.calls.len() as CallId;
    m.why_mint_by(site, by);
    m.chain_call(
        by,
        first_literal.map_or(0, |atom| atom + 1),
        cb,
        CallSite {
            arg_list,
            ordered_spreads: Vec::new(),
            first_arg_fixed: first_literal.is_some(),
            spread_pos: None,
            this,
            args,
            spread,
            ret,
            site,
            region,
            fwd_of: None,
            own_to: None,
        },
        |m, tg, c| {
            // The literal is part of the call key, so every join supplies
            // this same first argument, including a forwarded rest tail.
            if let Some(atom) = first_literal {
                m.call_lit.insert(c, atom);
            }
            m.cons(tg, Cons::Call { call: c })
        },
    );
}

/// `new C(...args)` of each constructor value in `ctor`, made by builtin
/// call `by` (a declaration's `constructs(slot, args)`): a realm
/// constructor runs its declared construct, a program class its
/// constructor chain (`Cons::New`, newTarget = the constructor). The
/// constructed objects flow into the returned node. One shared call per
/// chain root, as `cb_call_spread_in`'s.
pub(in crate::builtins) fn cb_construct_in(
    m: &mut Model,
    by: CallId,
    ctor: NodeId,
    args: Vec<NodeId>,
    region: NodeId,
) -> NodeId {
    let ret = m.node_l("constructs-ret");
    m.set_native_frame(ret, m.call_run(by));
    let site = m.calls.len() as CallId;
    m.why_mint_by(site, by);
    m.chain_call(
        by,
        0,
        ctor,
        CallSite {
            arg_list: crate::model::ArgList::Unstated,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Undef,
            args,
            spread: vec![],
            ret,
            site,
            region,
            fwd_of: None,
            own_to: None,
        },
        |m, tg, c| m.cons(tg, Cons::New { call: c }),
    );
    ret
}

/// The one call a builtin method makes of member `key` of receiver `t`
/// (`Array.prototype.toString`'s Invoke(this, "join"), `toLocaleString`'s
/// of each element) while it runs for `by`: the one call of this code
/// position, key and argument count under the chain's root
/// (`Model::chain_call`). A call per run (or per receiver a native minted)
/// never settles when the member is the method itself
/// (`o.join = Array.prototype.toString`) or a native whose callback call
/// boxes a new receiver. `target` is the node the member's callee
/// constraint reads (the receiver); `callee` adds that constraint, once,
/// on the shared call's own target node. Its argument nodes and result are
/// the shared call's: every run's caller uses them, so no run makes any
/// (`Model::chain_call`, UNREAD-OPERAND).
#[track_caller]
pub(super) fn recv_call(
    m: &mut Model,
    by: CallId,
    key: Atom,
    this: ThisArg,
    nargs: usize,
    target: NodeId,
    callee: impl FnOnce(&mut Model, NodeId, CallId),
) -> CallId {
    let site = m.calls.len() as CallId;
    m.chain_call(
        by,
        key,
        target,
        CallSite {
            arg_list: crate::model::ArgList::Complete,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this,
            args: vec![NO_NODE; nargs],
            spread: vec![],
            ret: NO_NODE,
            site,
            region: m.calls[by as usize].region,
            fwd_of: None,
            own_to: None,
        },
        callee,
    )
}

/// Share one call for each declared accessor, property and receiver. An
/// inherited read can find different getters for the same property.
pub(in crate::builtins) fn accessor_call(
    m: &mut Model,
    t: Tok,
    key: Atom,
    entry: &'static perry_hir::realm_manifest::RealmEntry,
    nargs: usize,
    result: bool,
) -> (CallId, bool) {
    let home = 0;
    let mk = |m: &mut Model, l: &'static str| {
        let n = m.node_l(l);
        m.set_native_frame(n, home);
        n
    };
    if let Some(&c) = m.recv_calls.get(&(t, key, entry.name)) {
        return (c, false);
    }
    let args = (0..nargs).map(|_| mk(m, "recv-call-arg")).collect();
    // Rule R-LAZY-DST: a declaration that neither returns nor names
    // `result` (`effects::declares_result`) puts no value in the call's
    // result: it is the constant source of no value, not a node per call.
    let ret = match result || m.lazydst_off {
        true => mk(m, "recv-call-ret"),
        false => m.no_value(),
    };
    let call = m.calls.len() as CallId;
    // Rule R-FRESH-ROOT: the receiver's birth call is the call's program site.
    let site = m.tok_call_site(call, t);
    m.calls.push(CallSite {
        arg_list: crate::model::ArgList::Complete,
        ordered_spreads: Vec::new(),
        first_arg_fixed: false,
        spread_pos: None,
        this: ThisArg::Tok(t),
        args,
        spread: vec![],
        ret,
        site,
        region: m.thrown,
        fwd_of: None,
        own_to: None,
    });
    m.recv_calls.insert((t, key, entry.name), call);
    m.why_mint(call, Some(t), u32::MAX);
    (call, true)
}

/// ToPrimitive on `v`: its `@@toPrimitive`, `valueOf` and `toString` run.
pub(crate) fn to_prim(m: &mut Model, v: NodeId, why: &str) {
    let r = m.reason(why);
    m.cons(
        v,
        Cons::Implicit {
            reason: r,
            proto: Protocol::ToPrimitive,
            region: m.thrown,
        },
    );
}

/// ToPrimitive on the result of call `c`, asked for once by the callee
/// closure of `Model::chain_call`: every maker that joins `c` runs it. The
/// conversion completes where `c` itself completes (ECMA-262 7.4: `? ToString(?
/// Invoke(..))`), so its throw extent is `c`'s region, which reaches the
/// region of every maker, and not the native call that made `c` first.
pub(in crate::builtins) fn shared_result_to_prim(m: &mut Model, c: CallId, why: &str) {
    let (r, region) = (m.calls[c as usize].ret, m.calls[c as usize].region);
    let region = m.extent_region(region);
    let reason = m.reason(why);
    m.cons(
        r,
        Cons::Implicit {
            reason,
            proto: Protocol::ToPrimitive,
            region,
        },
    );
}

/// `recv[name](...args)` where the algorithm looks the method up as a
/// property: a method the program stored on the receiver runs, with the
/// receiver as `this`.
pub(crate) fn method_call(
    m: &mut Model,
    call: CallId,
    recv: NodeId,
    name: &str,
    args: Vec<NodeId>,
) -> NodeId {
    let a = m.atom(name);
    let ret = m.node_l("method-ret");
    m.set_native_frame(ret, m.call_run(call));
    let site = m.calls.len() as CallId;
    let site = m.solver_call(
        call,
        CallSite {
            arg_list: crate::model::ArgList::Complete,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Node(recv),
            args,
            spread: vec![],
            ret,
            site,
            region: m.calls[call as usize].region,
            fwd_of: None,
            own_to: None,
        },
    );
    m.cons(
        recv,
        Cons::MCall {
            key: Key::Named(a),
            call: site,
        },
    );
    ret
}
