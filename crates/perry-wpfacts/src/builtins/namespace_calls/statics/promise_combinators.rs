//! The Promise combinators: `Promise.all`, `allSettled`, `race` and `any`.

use crate::builtins::*;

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
        ("all", true, Some(a)) if promise_all_index() => m.lit_elems_at(call, a),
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
    if let Some(els) = lit {
        for (i, e) in els.into_iter().enumerate() {
            let s = {
                let a = effects::internal_atom(m, &format!("PromiseAllSettled{i}"));
                m.field(p, a)
            };
            adopt_r(m, call, e, s, item_rej);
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
        adopt_r(m, call, items, settled, item_rej);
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

/// The per-index rule for `Promise.all` over an array literal, OFF by
/// default (`PERRY_FACTS_PROMISE_ALL_INDEX=1`: on). Off, the result is one
/// merged element set as for any iterable. On, the three.js skin solve
/// keeps its proven sites but its maker trees deepen (one GLTFLoader
/// per-primitive Mesh holds 10,942 objects instead of 278, work 103M ->
/// past the 285M bound; BATCHB31): the rule waits for that cost's fix.
fn promise_all_index() -> bool {
    crate::provenance::env("PERRY_FACTS_PROMISE_ALL_INDEX").as_deref() == Some("1")
}
