//! Promise settlement: resolve and reject functions, adoption of thenables,
//! and the result and reason slots.

use super::*;

/// A synthetic resolve function of the promise whose settled value is
/// `dst` (ECMA-262 27.2.1.3.2): its first parameter is adopted into `dst`
/// (`adopt`), so a thenable passes on what it resolves, never itself.
pub fn resolver(m: &mut Model, by: CallId, dst: NodeId) -> Tok {
    if !m.reach_thenable {
        return plain_resolver(m, dst);
    }
    if let Some(&t) = m.resolvers.get(&dst) {
        return t;
    }
    // Memoized before `adopt`, which asks for this resolver again.
    let (tok, p) = settle_fn(m, "<resolver>", dst, false);
    m.resolvers.insert(dst, tok);
    adopt(m, by, p, dst);
    tok
}

/// A synthetic reject function (27.2.1.3.1): its first parameter is the
/// reason, as it is (a reject function adopts nothing).
pub fn rejecter(m: &mut Model, dst: NodeId) -> Tok {
    if !m.reach_thenable {
        return plain_resolver(m, dst);
    }
    if let Some(&t) = m.rejecters.get(&dst) {
        return t;
    }
    let (tok, _) = settle_fn(m, "<rejecter>", dst, true);
    m.rejecters.insert(dst, tok);
    tok
}

/// `PERRY_FACTS_REACH_THENABLE=0` (`reach::thenable`): the previous model,
/// one synthetic function for both sides whose first parameter flows into
/// `dst` as it is.
pub(crate) fn plain_resolver(m: &mut Model, dst: NodeId) -> Tok {
    if let Some(&t) = m.resolvers.get(&dst) {
        return t;
    }
    let (tok, _) = settle_fn(m, "<resolver>", dst, true);
    m.resolvers.insert(dst, tok);
    tok
}

/// A resolve or reject function's token and first parameter; `plain`: the
/// parameter flows into `dst` as it is.
fn settle_fn(m: &mut Model, name: &str, dst: NodeId, plain: bool) -> (Tok, NodeId) {
    let fx = m.funcs.len() as FnIdx;
    let tok = m.tok(TokKind::Func(fx, NO_CTX));
    let this = m.node_l("this(resolver)");
    let ret = m.node_l("ret(resolver)");
    let args_all = m.node_l("args(resolver)");
    let p = m.node_l("resolver-param");
    if plain {
        m.edge(p, dst);
    }
    m.funcs.push(FuncInfo {
        #[cfg(test)]
        body_packet: Default::default(),
        module: 0,
        func_id: u32::MAX,
        raise: u32::MAX,
        name: name.into(),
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
        lexical_this: true,
        no_summary: false,
        foreign_params: false,
        gen_proto: None,
        gen_fn_protos: None,
        gen_async: false,
        gen_reyields: false,
        proto: None,
        captures: Vec::new(),
        forwards_super: false,
        at_most_once: None,
        parent: NO_FN,
        ret_own: Vec::new(),
        ret_rest: crate::model::NO_NODE,
    });
    m.add_prim(ret, prim::UNDEF);
    (tok, p)
}

/// A promise's settled value is its [[PromiseResult]] internal slot
/// (ECMA-262 27.2.6), no property: no chain holds it, so a value that is
/// no promise reads nothing under it (`Model::is_internal_atom`).
pub(crate) fn promise_result_atom(m: &mut Model) -> Atom {
    effects::internal_atom(m, "PromiseResult")
}

/// The settled-value field of a promise token.
pub(super) fn promise_value(m: &mut Model, p: Tok) -> NodeId {
    let a = promise_result_atom(m);
    m.field(p, a)
}

/// R-JOBTHROW: a rejected promise's reason is its [[PromiseResult]] in the
/// rejected state (ECMA-262 27.2.1.7 RejectPromise). The model keeps it in
/// its own internal slot beside the fulfilled value: what the promise's
/// rejection handlers (27.2.5.4 PerformPromiseThen, 27.2.2.1) and an
/// `await` of it (27.7.5.3 Await) read, never a program `catch` directly.
/// A rejection the model cannot place on its promise stays in `thrown`,
/// which every rejection reader also reads.
pub(crate) fn promise_reason_atom(m: &mut Model) -> Atom {
    effects::internal_atom(m, "PromiseReason")
}

/// The rejection-reason field of a promise token (`promise_reason_atom`).
pub(crate) fn promise_reason(m: &mut Model, p: Tok) -> NodeId {
    let a = promise_reason_atom(m);
    let r = m.field(p, a);
    // R-HOSTREPORT: a rejection no handler takes is the host's to report
    // (promise/rejection.rs `report_unhandled`).
    let h = m.host_report;
    m.edge(r, h);
    // R-PROCLISTEN: a rejection listener may be handed the promise itself.
    let hp = m.host_promises;
    m.add_tok(hp, p);
    r
}

/// `v` adopted by a promise: the value, the settled value of promise
/// tokens in it, and whatever a thenable's `then` resolves.
pub fn adopt(m: &mut Model, by: CallId, v: NodeId, dst: NodeId) {
    let thrown = m.thrown;
    adopt_r(m, by, v, dst, thrown)
}

/// `adopt` by a promise whose rejection reason is `rej`: an adopted
/// promise's reason and what a thenable's `then` rejects with reach `rej`
/// (27.2.1.3.2 step 13, 27.2.2.2 NewPromiseResolveThenableJob).
pub fn adopt_r(m: &mut Model, by: CallId, v: NodeId, dst: NodeId, rej: NodeId) {
    adopt_with(m, by, v, dst, rej, false);
}

/// `adopt_r`; `element`: `v`'s `then` may also be handed a resolve element
/// function (27.2.4.1.3, 27.2.4.2.2), which stores its argument as it is, a
/// thenable included.
pub(super) fn adopt_with(
    m: &mut Model,
    by: CallId,
    v: NodeId,
    dst: NodeId,
    rej: NodeId,
    element: bool,
) {
    let ra = promise_reason_atom(m);
    m.cons(
        v,
        Cons::Load {
            key: Key::Named(ra),
            dst: rej,
            region: m.thrown,
        },
    );
    if m.reach_thenable {
        m.cons(v, Cons::Fulfil { dst });
    } else {
        m.edge(v, dst);
    }
    let a = promise_result_atom(m);
    m.cons(
        v,
        Cons::Load {
            key: Key::Named(a),
            dst,
            region: m.thrown,
        },
    );
    let res = resolver(m, by, dst);
    let rej = rejecter(m, rej);
    let rn = m.node_l("resolver");
    m.add_tok(rn, res);
    if element {
        let store = rejecter(m, dst);
        m.add_tok(rn, store);
    }
    let jn = m.node_l("rejecter");
    m.add_tok(jn, rej);
    let then = m.atom("then");
    let call = m.calls.len() as CallId;
    let _call = m.chain_call(
        by,
        0,
        v,
        CallSite {
            arg_list: crate::model::ArgList::Complete,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Node(v),
            args: vec![rn, jn],
            spread: vec![],
            // The job drops what `then` returns (27.2.2.2 step 1.b).
            ret: crate::model::NO_NODE,
            site: call,
            region: m.thrown,
            fwd_of: None,
            own_to: None,
        },
        move |m, tg, call| {
            m.cons(
                tg,
                Cons::MCall {
                    key: Key::Named(then),
                    call,
                },
            )
        },
    );
}
