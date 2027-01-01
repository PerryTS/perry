//! Iteration: what iterating a value yields and the builtin iterators.

use super::calls::{cb_call, cb_call_read, to_prim};
use crate::builtins::*;

/// The values iterating `v` yields, as `Gen::iterate` models them for
/// compiled code: array-like elements, then the protocol
/// `v[Symbol.iterator]().next().value` (and `v.next().value`). The iterator
/// is no value of the program's: rule R-ITER-DIRECT (`Gen::iterate`).
pub(in crate::builtins) fn iterate(m: &mut Model, call: CallId, v: NodeId) -> NodeId {
    let region = m.calls[call as usize].region;
    iterate_in(m, call, v, region)
}

/// [`iterate`], with what the protocol calls (`[Symbol.iterator]()`,
/// `next()`, `return()`) throw going to `region`: a consumer that catches
/// them, as a Promise combinator turns them into its rejection.
pub(in crate::builtins) fn iterate_in(
    m: &mut Model,
    call: CallId,
    v: NodeId,
    region: NodeId,
) -> NodeId {
    let site = m.calls[call as usize].site;
    let v = m.own_operand(v);
    let out = m.node_l("b-iterated");
    m.set_native_frame(out, m.call_run(call));
    let ik = m.iter_key();
    m.cons(
        v,
        Cons::Load {
            key: ik,
            dst: out,
            region: m.thrown,
        },
    );
    let sub = |m: &mut Model, this: NodeId, key: Key, step: u32| -> NodeId {
        let ret = m.node_l("b-iter-ret");
        m.set_native_frame(ret, m.call_run(call));
        let Some(c2) = m.solver_call_keyed(
            call,
            (crate::summary::MK_ITERATE, step, 0),
            Some(this),
            CallSite {
                arg_list: crate::model::ArgList::Complete,
                ordered_spreads: Vec::new(),
                first_arg_fixed: false,
                spread_pos: None,
                this: ThisArg::Node(this),
                args: vec![],
                spread: vec![],
                ret,
                site,
                region,
                fwd_of: None,
                own_to: None,
            },
        ) else {
            return ret;
        };
        m.protocol_calls.insert(c2);
        m.cons(this, Cons::MCall { key, call: c2 });
        ret
    };
    // Rule R-ITER-DIRECT: the protocol never sees an ordinary Array whose
    // iteration is the intrinsic one (`solve/record_entry.rs`).
    let entry = m.node_l("b-iter-entry");
    m.set_native_frame(entry, m.call_run(call));
    m.cons(
        v,
        Cons::RecordEntry {
            dst: entry,
            of: RecordOf::Array,
        },
    );
    let wk = Key::Named(m.atom(WK_ITERATOR));
    let it = sub(m, entry, wk, 0);
    let na = Key::Named(m.atom("next"));
    let r1 = sub(m, it, na, 1);
    // R-ITER-SELF (`Cons::IterSelf`): only a value whose `@@iterator` read
    // may find no function is its own iterator.
    let own = m.node_l("b-iter-self");
    m.set_native_frame(own, m.call_run(call));
    m.cons(entry, Cons::IterSelf { dst: own });
    let r2 = sub(m, own, na, 2);
    let va = m.yield_key();
    m.cons(
        r1,
        Cons::Load {
            key: va,
            dst: out,
            region: m.thrown,
        },
    );
    m.cons(
        r2,
        Cons::Load {
            key: va,
            dst: out,
            region: m.thrown,
        },
    );
    m.step_done(r1);
    m.step_done(r2);
    // IteratorClose (ECMA-262 7.4.11): a built-in consumer that stops
    // before the iterator is done (its callback or adder threw, an entry
    // was no object) calls `return` on it.
    if m.reach_iter_close {
        let ra = Key::Named(m.atom("return"));
        let _ = sub(m, it, ra, 3);
        let _ = sub(m, own, ra, 4);
    }
    out
}

/// The values an async consumer (`Array.fromAsync`) reads from `v`:
/// GetIterator(v, async) (ECMA-262 7.4.3) and its awaited steps, as
/// `Gen::async_iterator_of` models a `for await`; where `v` has no
/// `@@asyncIterator`, the awaited values of its sync iterator or, having
/// neither, of its indices. What a step throws or rejects with goes to `rej`.
pub(in crate::builtins) fn iterate_async(
    m: &mut Model,
    call: CallId,
    v: NodeId,
    rej: NodeId,
) -> NodeId {
    let v = m.own_operand(v);
    let out = m.node_l("b-async-iterated");
    m.set_native_frame(out, m.call_run(call));
    let site = m.calls[call as usize].site;
    let sub = |m: &mut Model, this: NodeId, key: Key, step: u32| -> NodeId {
        let ret = m.node_l("b-async-iter-ret");
        m.set_native_frame(ret, m.call_run(call));
        let made = m.solver_call_keyed(
            call,
            (crate::summary::MK_ITERATE, step, 0),
            Some(this),
            CallSite {
                arg_list: crate::model::ArgList::Complete,
                ordered_spreads: Vec::new(),
                first_arg_fixed: false,
                spread_pos: None,
                this: ThisArg::Node(this),
                args: vec![],
                spread: vec![],
                ret,
                site,
                region: rej,
                fwd_of: None,
                own_to: None,
            },
        );
        if let Some(c2) = made {
            m.protocol_calls.insert(c2);
            m.cons(this, Cons::MCall { key, call: c2 });
        }
        ret
    };
    let wk = Key::Named(m.atom(WK_ASYNC_ITERATOR));
    let it = sub(m, v, wk, 5);
    let na = Key::Named(m.atom("next"));
    let next = sub(m, it, na, 6);
    // Await(next()): the iterator result, whose value is read, not awaited.
    let step = m.node_l("b-async-iter-step");
    adopt_r(m, call, next, step, rej);
    let va = m.yield_key();
    m.cons(
        step,
        Cons::Load {
            key: va,
            dst: out,
            region: rej,
        },
    );
    m.step_done(step);
    if m.reach_iter_close {
        // AsyncIteratorClose (7.4.13): the result of `return()` is awaited.
        let ra = Key::Named(m.atom("return"));
        let closed = sub(m, it, ra, 7);
        let drop = m.node_l("b-async-iter-closed");
        adopt_r(m, call, closed, drop, rej);
    }
    let sync = iterate_in(m, call, v, rej);
    let ek = m.elem_key();
    m.cons(
        v,
        Cons::Load {
            key: ek,
            dst: sync,
            region: rej,
        },
    );
    string_methods::read_prim(m, v, "length", "fromAsync source length ToLength");
    adopt_r(m, call, sync, out, rej);
    out
}

/// HIR's spelling of a well-known symbol key (`Symbol.iterator` is
/// `@@__perry_wk_iterator`), see `Gen::key_of`.
pub(crate) const WK_PREFIX: &str = "@@__perry_wk_";
pub(crate) const WK_ITERATOR: &str = "@@__perry_wk_iterator";
pub(crate) const WK_CONCAT_SPREADABLE: &str = "@@__perry_wk_isConcatSpreadable";
pub(crate) const WK_ASYNC_ITERATOR: &str = "@@__perry_wk_asyncIterator";

/// The values a builtin iterator yields, held in its `#elems` field: an
/// all-keys read (`iterate`) sees them, a named read (`it.next`) does not.
pub(in crate::builtins) fn iter_elems(m: &mut Model, it: Tok) -> NodeId {
    let a = m.atom("#elems");
    m.field(it, a)
}

/// A fresh builtin iterator of kind `what` (one template per source call
/// site and kind) yielding the values in `values`. The kind names the
/// iterator's intrinsic prototype: `members::ARRAY_ITERATOR`
/// (`%ArrayIteratorPrototype%`, what the realm declares Array, its
/// prototype's methods and `%TypedArray%.prototype` birth),
/// `members::MAP_ITERATOR`, `members::SET_ITERATOR`,
/// `members::STRING_ITERATOR`, or
/// `members::ANY_ITERATOR` where the model does not know which (an iterator
/// helper, a folded `.values()` whose receiver may be any iterable).
pub(in crate::builtins) fn iter_over(
    m: &mut Model,
    call: CallId,
    what: &'static str,
    values: NodeId,
) -> Tok {
    let it = site_tmpl(m, call, what);
    let e = iter_elems(m, it);
    m.edge(values, e);
    it
}

/// The `[key, value]` pairs of an `entries()` iterator: one array template
/// per call site, CreateArrayFromList(« key, value ») (ECMA-262 23.1.5.1,
/// 24.1.5.1, 24.2.5.1): index 0 holds `keys`, index 1 `values`, each its own
/// slot (`Model::index_slot`); `keys` = None: the index, a Number.
pub(in crate::builtins) fn entry_pairs(
    m: &mut Model,
    call: CallId,
    keys: Option<NodeId>,
    values: NodeId,
) -> NodeId {
    let pair = site_tmpl(m, call, "Array");
    // CreateArrayFromList: an ordinary Array (rule RP2).
    if let Some(tm) = m.tmpl_of(pair) {
        m.ordinary_arrays.insert(tm);
    }
    let k = m.index_slot(pair, 0);
    match keys {
        Some(keys) => m.edge(keys, k),
        None => m.add_prim(k, prim::NUM),
    }
    let v = m.index_slot(pair, 1);
    m.edge(values, v);
    let n = m.node_l("entry-pairs");
    m.add_tok(n, pair);
    n
}

/// The protocol members of a CreateAsyncFromSyncIterator wrapper, as
/// the runtime installs them (`async_from_sync_wrap_iterator`): one own
/// closure per wrapper, which steps the sync iterator it captured, whatever
/// `this` a call gives it.
pub(crate) const ASYNC_FROM_SYNC_MEMBERS: [&str; 3] = [
    "%AsyncFromSyncIteratorPrototype%.next",
    "%AsyncFromSyncIteratorPrototype%.return",
    "%AsyncFromSyncIteratorPrototype%.throw",
];

/// `dst` ⊇ member `name` of wrapper `t` read as a value (the `for await`
/// close's GetMethod(iterator, "return")): the wrapper's own closure, a
/// named native whose holder is `t` (`async_from_sync_call`). `false`:
/// `t` is no wrapper or `name` no protocol member.
pub(in crate::builtins) fn async_from_sync_member(
    m: &mut Model,
    t: Tok,
    name: &str,
    dst: NodeId,
) -> bool {
    if !async_from_sync(m, t) {
        return false;
    }
    let Some(&identity) = ASYNC_FROM_SYNC_MEMBERS
        .iter()
        .find(|i| i.rsplit_once('.').is_some_and(|(_, k)| k == name))
    else {
        return false;
    };
    let f = m.tok(TokKind::BuiltinFn(Native::Member {
        identity,
        holder: Some(t),
    }));
    m.add_tok(dst, f);
    true
}

/// A call of wrapper member `identity` (`ASYNC_FROM_SYNC_MEMBERS`) read off
/// wrapper `holder`: the member's step on that wrapper (`iterator_method`).
pub(in crate::builtins) fn async_from_sync_call(
    m: &mut Model,
    identity: &str,
    holder: Tok,
    call: CallId,
) {
    let name = identity.rsplit_once('.').map(|(_, k)| k);
    if async_from_sync(m, holder) {
        iterator_method(m, holder, name, call);
    }
}

/// Is builtin iterator `t` a CreateAsyncFromSyncIterator wrapper
/// (`members::ASYNC_FROM_SYNC_ITERATOR`)?
fn async_from_sync(m: &Model, t: Tok) -> bool {
    matches!(&m.toks[t as usize], TokKind::Obj(tm, _) if matches!(
        &m.tmpls[*tm as usize].kind,
        TmplKind::BObj { what, .. } if *what == members::ASYNC_FROM_SYNC_ITERATOR
    ))
}

/// Is `t` a builtin iterator whose kind the model does not know
/// (`members::ANY_ITERATOR`): an iterator helper, or one that may be one?
fn any_iterator(m: &Model, t: Tok) -> bool {
    matches!(&m.toks[t as usize], TokKind::Obj(tm, _) if matches!(
        &m.tmpls[*tm as usize].kind,
        TmplKind::BObj { what, .. } if *what == members::ANY_ITERATOR
    ))
}

/// What a step of builtin iterator `t` returns for iterator result `r`: `r`
/// itself, or for a CreateAsyncFromSyncIterator wrapper a promise settled
/// with it (27.1.6.4 AsyncFromSyncIteratorContinue).
fn settles_to(m: &mut Model, t: Tok, call: CallId, r: Tok) -> Tok {
    if !async_from_sync(m, t) {
        return r;
    }
    let p = site_tmpl(m, call, "Promise");
    let pv = promise_value(m, p);
    m.add_tok(pv, r);
    p
}

/// Methods of a builtin iterator: `next()` gives `{ value, done }` over its
/// values; `[Symbol.iterator]()` is itself; the iterator helpers run their
/// callback on the values. Builtin iterators have no `return`/`throw`.
pub(in crate::builtins) fn iterator_method(
    m: &mut Model,
    t: Tok,
    name: Option<&str>,
    call: CallId,
) {
    let c = m.calls[call as usize].clone();
    let elems = iter_elems(m, t);
    let num = m.prim_src(prim::NUM, "num");
    match name {
        None | Some(WK_ITERATOR) => ret_tok(m, call, t),
        Some("next") => {
            // `value` is a yielded value or, on the done result,
            // `undefined`; `#yield` (`Model::yield_key`) only the former.
            let r = site_tmpl(m, call, "IterResult");
            let ya = m.atom(crate::model::YIELD_VALUE);
            let y = m.field(r, ya);
            m.edge(elems, y);
            let va = m.atom("value");
            let v = m.field(r, va);
            m.edge(y, v);
            m.add_prim(v, prim::UNDEF);
            let da = m.atom("done");
            let d = m.field(r, da);
            m.add_prim(d, prim::BOOL);
            let step = settles_to(m, t, call, r);
            ret_tok(m, call, step);
        }
        // %AsyncFromSyncIteratorPrototype%.return / .throw (27.1.6.2.2-3):
        // the sync iterator's own (`Gen::async_iterator_of` calls its
        // `return`) settles a done result.
        Some("return" | "throw") if async_from_sync(m, t) => {
            let r = site_tmpl(m, call, "IterResult");
            let va = m.atom("value");
            let v = m.field(r, va);
            m.add_prim(v, prim::UNDEF);
            let da = m.atom("done");
            let d = m.field(r, da);
            m.add_prim(d, prim::BOOL);
            let step = settles_to(m, t, call, r);
            ret_tok(m, call, step);
        }
        // %IteratorHelperPrototype%.return (ECMA-262 27.1.2.1.2): whether the
        // helper has started or is done, the result is
        // CreateIteratorResultObject(undefined, true). The close of the
        // underlying iterator is modelled where the helper is made
        // (`gen_members::pulled`, `iterate`). The other builtin iterators
        // have no `return`, and none has a `throw`: the call throws.
        Some("return") if any_iterator(m, t) => {
            let r = site_tmpl(m, call, "IterResult");
            let va = m.atom("value");
            let v = m.field(r, va);
            m.add_prim(v, prim::UNDEF);
            let da = m.atom("done");
            let d = m.field(r, da);
            m.add_prim(d, prim::BOOL);
            ret_tok(m, call, r);
        }
        Some("return" | "throw") => {}
        Some("toArray") => {
            let arr = site_tmpl(m, call, "Array");
            let fa = m.field_any(arr);
            m.edge(elems, fa);
            ret_tok(m, call, arr);
        }
        Some("forEach" | "some" | "every" | "find" | "map" | "filter" | "flatMap") => {
            let Some(&cb) = c.arg(0) else {
                return;
            };
            let read = matches!(name, Some("map" | "flatMap"));
            let r = cb_call_read(
                m,
                call,
                cb,
                ThisArg::Undef,
                vec![elems, num],
                ArgList::Complete,
                read,
            );
            match name {
                Some("forEach") => ret_prim(m, call, prim::UNDEF),
                Some("some" | "every") => ret_prim(m, call, prim::BOOL),
                Some("find") => {
                    m.edge(elems, c.ret);
                    ret_prim(m, call, prim::UNDEF);
                }
                Some("map") => {
                    let it = iter_over(m, call, members::ANY_ITERATOR, r);
                    ret_tok(m, call, it);
                }
                Some("flatMap") => {
                    // The callback's results are iterated in turn
                    // (GetIteratorFlattenable): what iterating them yields.
                    let inner = iterate(m, call, r);
                    let it = iter_over(m, call, members::ANY_ITERATOR, inner);
                    ret_tok(m, call, it);
                }
                _ => {
                    let it = iter_over(m, call, members::ANY_ITERATOR, elems);
                    ret_tok(m, call, it);
                }
            }
        }
        Some("take" | "drop") => {
            implicit_args(m, call, "ToNumber", Protocol::ToPrimitive);
            let it = iter_over(m, call, members::ANY_ITERATOR, elems);
            ret_tok(m, call, it);
        }
        Some("reduce") => {
            let Some(&cb) = c.arg(0) else {
                return;
            };
            let acc = m.node_l("acc");
            match c.arg(1) {
                Some(&i) => m.edge(i, acc),
                None => m.edge(elems, acc),
            }
            if !c.spread.is_empty() {
                m.edge(elems, acc);
            }
            let r = cb_call(
                m,
                call,
                cb,
                ThisArg::Undef,
                vec![acc, elems, num],
                ArgList::Complete,
            );
            m.edge(r, acc);
            m.edge(acc, c.ret);
        }
        // `Iterator.prototype.join(separator)`, which the runtime installs
        // (iterator_helpers `join`): a separator other than `undefined`
        // and each yielded value other than `undefined` or `null` are made
        // strings (ToString: ToPrimitive, where a program `toString` or
        // `valueOf` runs); the result is a string. No operand is handed on.
        Some("join") => {
            to_prim(m, elems, "iterator join (element ToString)");
            if let Some(&sep) = c.arg(0) {
                to_prim(m, sep, "iterator join separator");
            }
            ret_prim(m, call, prim::STR);
        }
        // `Iterator.prototype.includes(search, skippedElements)`, which the
        // runtime installs (iterator_helpers `includes`): each yielded value
        // is compared with `search` by SameValueZero; `skippedElements` must
        // be `undefined` or an integral number (a TypeError otherwise, no
        // coercion). The result is a boolean. No operand is handed on.
        Some("includes") => ret_prim(m, call, prim::BOOL),
        Some("hasOwnProperty") => ret_prim(m, call, prim::BOOL),
        Some(n) => undescribed_method(
            m,
            Family::Iterator,
            t,
            n,
            call,
            &format!("argument of unmodeled iterator method {n}"),
        ),
    }
}
