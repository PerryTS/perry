//! The Promise combinators: `Promise.all`, `allSettled`, `race` and `any`.

use crate::builtins::*;

/// What `C.resolve(item)` gives for a combinator called on a constructor `C`
/// that is not `%Promise%` (27.2.4.1.1 GetPromiseResolve, 27.2.4.1.2 step
/// 8.h): the program's own `resolve` runs with `this` = `C`. The item itself
/// stays in the result, for a `this` that may be `%Promise%` as well.
fn constructor_resolve(
    m: &mut Model,
    call: CallId,
    ctor: Option<NodeId>,
    item: NodeId,
    disc: u32,
) -> NodeId {
    let Some(ctor) = ctor else {
        return item;
    };
    let next = m.node_l("promise-next");
    m.edge(item, next);
    let resolve = m.atom("resolve");
    let site = m.calls[call as usize].site;
    let _call = m.chain_call(
        call,
        disc,
        ctor,
        CallSite {
            arg_list: crate::model::ArgList::Complete,
            ordered_spreads: Vec::new(),
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Node(ctor),
            args: vec![item],
            spread: vec![],
            ret: next,
            site,
            region: m.thrown,
            fwd_of: None,
            own_to: None,
        },
        move |m, target, call| {
            m.cons(
                target,
                Cons::MCall {
                    key: Key::Named(resolve),
                    call,
                },
            )
        },
    );
    next
}

/// A call of the Promise combinator `name`.
pub(super) fn promise_combinator(m: &mut Model, call: CallId, name: &str) {
    let p = site_tmpl(m, call, "Promise");
    let v = promise_value(m, p);
    let arr = site_tmpl(m, call, "Array");
    let fa = m.field_any(arr);
    // ECMA-262 27.2.4.1 ff.: the iterable is iterated
    // (GetIterator); its values are the items.
    // `Promise.all([e0, …, en-1])` over a literal: the literal is
    // fresh, only the iteration holds it and %ArrayIteratorPrototype%
    // is locked, so item `i` is `ei`; its resolve element function
    // writes index `i` of the result only (27.2.4.1.2 step 8, 27.2.4.1.3).
    let lit = match (
        name,
        m.calls[call as usize].spread.is_empty(),
        arg(m, call, 0),
    ) {
        ("all", true, Some(a)) => m.lit_elems_at(call, a),
        _ => None,
    };
    // 27.2.4.1-5: the settle functions of a run are born with its
    // result promise: internal fields of the promise.
    let settled = {
        let a = effects::internal_atom(m, "PromiseAllSettled");
        m.field(p, a)
    };
    // R-JOBTHROW: an item's rejection goes where the combinator
    // sends it (27.2.4.1.2 / .2.2 / .3.1 / .5.1): `all` and `race`
    // reject their promise with it, `allSettled` records it, `any`
    // collects it into the AggregateError's errors; never the
    // shared thrown cell.
    let item_rej = {
        let a = effects::internal_atom(m, "PromiseAllItemReason");
        m.field(p, a)
    };
    // The constructor, when it is not `%Promise%`: one node per result
    // promise, so that a re-run joins the same calls.
    let ctor = super::combinator_this(m, call).map(|this| {
        let a = effects::internal_atom(m, "PromiseConstructor");
        let ctor = m.field(p, a);
        m.edge(this, ctor);
        ctor
    });
    // Also for `%Promise%`: a native promise may have a `then` of its own.
    let element = matches!(name, "all" | "allSettled");
    if let Some(els) = lit {
        // `C.resolve` is read once, for no items as well (27.2.4.1 step 5).
        if let (Some(ctor), true) = (ctor, els.is_empty()) {
            let key = Key::Named(m.atom("resolve"));
            let dst = m.node_l("promise-resolve-fn");
            let region = m.thrown;
            m.cons(ctor, Cons::Load { key, dst, region });
        }
        for (i, e) in els.into_iter().enumerate() {
            let s = {
                let a = effects::internal_atom(m, &format!("PromiseAllSettled{i}"));
                m.field(p, a)
            };
            let e = constructor_resolve(m, call, ctor, e, i as u32);
            adopt_with(m, call, e, s, item_rej, element);
            m.edge(s, settled);
            let slot = m.index_slot(arr, i as u32);
            m.edge(s, slot);
        }
    } else {
        let vals = all_arg_values(m, call);
        // 27.2.4.1 step 7 IfAbruptRejectPromise: what the iterator protocol
        // throws rejects the result promise, for every combinator.
        let r = promise_reason(m, p);
        let items = collections::iterate_in(m, call, vals, r);
        let items = constructor_resolve(m, call, ctor, items, 0);
        adopt_with(m, call, items, settled, item_rej, element);
        m.edge(settled, fa);
    }
    if name == "allSettled" {
        // {status, value|reason} records
        let rec = site_tmpl(m, call, "settledRecord");
        let rfa = m.field_any(rec);
        m.edge(settled, rfa);
        m.edge(m.caught, rfa);
        m.edge(item_rej, rfa);
        m.add_prim(rfa, prim::STR);
        m.add_tok(fa, rec);
    }
    if name == "all" || name == "allSettled" {
        m.add_tok(v, arr);
    } else {
        m.edge(settled, v);
    }
    if name == "all" || name == "race" {
        let r = promise_reason(m, p);
        m.edge(item_rej, r);
    }
    if name == "any" {
        // Every item rejected: an AggregateError whose `errors` are
        // the reasons (rejections are what `thrown` holds).
        let e = error_tok(m, call, u32::MAX);
        let errs = site_tmpl(m, call, "Array");
        let efa = m.field_any(errs);
        let thrown = m.thrown;
        m.edge(m.caught, efa);
        m.edge(item_rej, efa);
        let ea = m.atom("errors");
        let f = m.error_birth_field(e, ea);
        m.add_tok(f, errs);
        m.add_tok(thrown, e);
        let r = promise_reason(m, p);
        m.add_tok(r, e);
    }
    ret_tok(m, call, p);
}
