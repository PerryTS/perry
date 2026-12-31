//! `Array.from`, `Array.of` and `Array.fromAsync`: a fresh Array filled from
//! the arguments, an iterable or an array-like.

use crate::builtins::*;

/// A call of `Array.from` or `Array.of` (`name`).
pub(super) fn array_from(m: &mut Model, call: CallId, name: &str) {
    let arr = site_tmpl(m, call, "Array");
    let fa = m.field_any(arr);
    let vals = all_arg_values(m, call);
    if name == "of" {
        m.edge(vals, fa);
    } else {
        // ECMA-262 23.1.2.1: an iterable is iterated; an array-like
        // (no `@@iterator`) is read at its indices below `length`.
        let it = iterate(m, call, vals);
        m.edge(it, fa);
        let ek = m.elem_key();
        m.cons(
            vals,
            Cons::Load {
                key: ek,
                dst: fa,
                region: m.thrown,
            },
        );
    }
    // A map function is called with each element and its index, `this` =
    // thisArg (R-FROM-THIS: 23.1.2.1 step 5.e.v / 12.d, Call(mapfn, thisArg,
    // « v, k »)); a call that passes none gives `undefined`. The two forms
    // are two made calls: a joined one keeps the `this` of its first.
    if let Some(f) = arg(m, call, 1) {
        let f = m.own_operand(f);
        let c = m.calls[call as usize].clone();
        let this = match c.arg(2) {
            Some(&n) => ThisArg::Node(collections::maybe_absent(m, &c, n)),
            None => ThisArg::Undef,
        };
        let given = u32::from(!matches!(this, ThisArg::Undef));
        let ret = m.node_l("from-map");
        let num = m.prim_src(prim::NUM, "num");
        let call2 = m.calls.len() as CallId;
        if m.solver_call_keyed(
            call,
            (crate::summary::MK_FROM_MAP, given, 0),
            Some(f),
            CallSite {
                arg_list: crate::model::ArgList::Complete,
                ordered_spreads: Vec::new(),
                first_arg_fixed: false,
                spread_pos: None,
                this,
                args: vec![fa, num],
                spread: vec![],
                ret,
                site: call2,
                region: m.calls[call as usize].region,
                fwd_of: None,
                own_to: None,
            },
        )
        .is_some()
        {
            m.cons(f, Cons::Call { call: call2 });
        }
        m.edge(ret, fa);
    }
    ret_tok(m, call, arr);
    let ret = m.calls[call as usize].ret;
    let region = m.calls[call as usize].region;
    from_construct(m, call, arr, region, ret, 0);
}

/// IsConstructor(C) (23.1.2.1 step 4, 23.1.2.3 step 4, Array.fromAsync step
/// 3.e): the result is Construct(C) of the `this` value, with «len» (an
/// array-like source, `of`) or no argument (an iterable), its elements those
/// of `arr`; it flows into `ret`, what it throws into `region`. `form`: one
/// made call per builtin that constructs for `call`.
fn from_construct(m: &mut Model, call: CallId, arr: Tok, region: NodeId, ret: NodeId, form: u32) {
    let c = m.calls[call as usize].clone();
    let this = match c.this {
        ThisArg::Node(n) => Some(m.own_operand(n)),
        ThisArg::Tok(t) => {
            let n = m.node_l("from-this");
            m.add_tok(n, t);
            Some(n)
        }
        ThisArg::Undef => None,
    };
    if let Some(this) = this {
        let len = m.node_l("from-length");
        m.add_prim(len, prim::NUM | prim::UNDEF);
        let made = m.node_l("from-constructed");
        let mc = m.solver_call_keyed(
            call,
            (crate::summary::MK_FROM_CONSTRUCT, form, 0),
            Some(this),
            CallSite {
                arg_list: crate::model::ArgList::Projected,
                ordered_spreads: Vec::new(),
                first_arg_fixed: false,
                spread_pos: None,
                this: ThisArg::Undef,
                args: vec![len],
                spread: vec![],
                ret: made,
                site: c.site,
                region,
                fwd_of: None,
                own_to: None,
            },
        );
        construct_into(m, this, mc, arr, made, ret);
    }
}

/// `Array.fromAsync(items, mapfn, thisArg)` (ECMA-262 2026 23.1.2.2;
/// perry-runtime promise/async_step.rs `array_from_async_full`): a promise of
/// a fresh Array (or Construct(C)). The source is iterated through its
/// `@@asyncIterator` (`next()`'s result is awaited), else through its
/// `@@iterator` (CreateAsyncFromSyncIterator, 27.1.6.4: each value is
/// awaited), else read as an array-like (`length`, each index awaited). A map
/// function is called with (value, index) and `this` = thisArg, its result
/// awaited. An abrupt completion of any step rejects the promise
/// (27.2.1.1 IfAbruptRejectPromise). No operand is handed to unknown code.
pub(super) fn array_from_async(m: &mut Model, call: CallId) {
    let p = site_tmpl(m, call, "Promise");
    let rej = promise_reason(m, p);
    let arr = site_tmpl(m, call, "Array");
    let fa = m.field_any(arr);
    let c = m.calls[call as usize].clone();
    if let Some(&items) = c.arg(0) {
        let vals = collections::iterate_async(m, call, items, rej);
        m.edge(vals, fa);
        if let Some(&f) = c.arg(1) {
            let this = match c.arg(2) {
                Some(&n) => ThisArg::Node(collections::maybe_absent(m, &c, n)),
                None => ThisArg::Undef,
            };
            let k = m.node_l("from-async-index");
            m.add_prim(k, prim::NUM);
            let list = ArgList::Complete;
            let mapped = collections::cb_call_in(m, call, f, this, vec![vals, k], list, rej);
            adopt_r(m, call, mapped, fa, rej);
        }
    }
    // The promise is resolved with the result (27.2.1.3.2): a thenable one
    // is adopted.
    let made = m.node_l("from-async-result");
    m.add_tok(made, arr);
    from_construct(m, call, arr, rej, made, 1);
    let v = promise_value(m, p);
    adopt_r(m, call, made, v, rej);
    ret_tok(m, call, p);
}
