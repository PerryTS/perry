//! The members a generator object inherits past its own protocol.
//!
//! A generator object is its step closure (`FuncInfo::gen_step`); the
//! function-protocol rule (`collections::function_method`) gave it `next`,
//! `return` and `throw` only. Its chain goes on past its generator
//! function's `prototype` to `%GeneratorPrototype%` and
//! `%IteratorPrototype%` (an async one's to `%AsyncGeneratorPrototype%` and
//! `%AsyncIteratorPrototype%`): `[Symbol.iterator]()` returns the generator
//! itself and the iterator helpers (`map`, `filter`, `take`, `forEach` ...)
//! pull its values. Without them a call of `gen().map(f)` ran nothing and
//! `g[Symbol.iterator]` read no value: a live receiver with an empty
//! points-to set, and `f` (or the step body behind
//! `g[Symbol.iterator].call(g).next()`) was called inactive while it ran.
//! `PERRY_FACTS_REACH_GEN_MEMBERS=0` (`reach::gen_members`) turns the
//! rules off.

use super::collections::{WK_ITERATOR, iter_over, iterator_method};
use super::*;

const WK_ASYNC_DISPOSE: &str = "@@__perry_wk_asyncDispose";
const WK_ASYNC_ITERATOR: &str = "@@__perry_wk_asyncIterator";

/// The step closure's function when `t` is a generator object and the
/// rules are on: (the function, an async generator's).
fn generator(m: &Model, t: Tok) -> Option<bool> {
    if !m.reach_gen_members {
        return None;
    }
    let TokKind::Func(f, _) = m.toks[t as usize] else {
        return None;
    };
    let fi = &m.funcs[f as usize];
    fi.gen_step().then_some(fi.gen_async)
}

/// `[Symbol.iterator]` of a sync generator, `[Symbol.asyncIterator]` of an
/// async one: `%IteratorPrototype%`'s and `%AsyncIteratorPrototype%`'s
/// "return this".
fn is_self_iterator(asynchronous: bool, name: &str) -> bool {
    name == if asynchronous {
        WK_ASYNC_ITERATOR
    } else {
        WK_ITERATOR
    }
}

/// An iterator helper of `%IteratorPrototype%` (a sync generator's chain):
/// its function members but the generator's own protocol and the
/// self-iterator.
fn is_helper(asynchronous: bool, name: &str) -> bool {
    !asynchronous
        && !matches!(name, "next" | "return" | "throw")
        && name != WK_ITERATOR
        && matches!(members::own(Family::Iterator, name), Some(Mem::Fn))
}

/// Whether `name` is a `%IteratorPrototype%` helper or `[@@iterator]` that
/// operates on an arbitrary object receiver via GetIteratorDirect (ECMA-262
/// 27.1.4).
pub(crate) fn is_iterator_helper_or_self(name: &str) -> bool {
    name == WK_ITERATOR || name == "@@iterator" || is_helper(false, name)
}

/// `%IteratorPrototype%` helper or `[@@iterator]` called on an arbitrary
/// object receiver (`Iterator.prototype.<helper>.call(plainIterator, ...)`):
/// GetIteratorDirect (ECMA-262 27.1.4) reads `next` off the receiver, calls
/// it, and feeds the yielded values into the helper (which invokes any
/// callback argument).
pub(crate) fn iterator_helper_call(m: &mut Model, r: Tok, name: &str, call: CallId) {
    if name == WK_ITERATOR || name == "@@iterator" {
        ret_tok(m, call, r);
        return;
    }
    if is_helper(false, name) {
        let values = pulled(m, r, call);
        let it = iter_over(m, call, members::ANY_ITERATOR, values);
        iterator_method(m, it, Some(name), call);
    }
}

/// The protocol call `recv[name](...args)` a member makes while it runs for
/// `call`. One call per (root, `name`) (`Model::chain_call`): the method found
/// may be a helper again (`it.next = Iterator.prototype.map`), which steps the
/// same receiver, so a call per run would never end.
fn protocol_step(
    m: &mut Model,
    call: CallId,
    recv: NodeId,
    name: &str,
    args: Vec<NodeId>,
    region: NodeId,
) -> NodeId {
    let site = m.calls[call as usize].site;
    let run = m.call_run(call);
    let ret = m.node_l("generator-helper-step");
    m.set_native_frame(ret, run);
    let key = m.atom(name);
    m.chain_call(
        call,
        key,
        recv,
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
            region,
            fwd_of: None,
            own_to: None,
        },
        move |m, tg, c| {
            m.protocol_calls.insert(c);
            let key = Key::Named(key);
            m.cons(tg, Cons::MCall { key, call: c });
        },
    );
    ret
}

/// AsyncIterator.prototype[Symbol.asyncDispose] calls the current return
/// method with one undefined argument. Await adopts its result, but only
/// the rejection reaches the outer promise.
fn async_dispose(m: &mut Model, t: Tok, call: CallId) {
    let p = site_tmpl(m, call, "Promise");
    let reason = promise_reason(m, p);
    let value = promise_value(m, p);
    m.add_prim(value, prim::UNDEF);
    let error = m.runtime_error();
    m.add_tok(reason, error);
    let recv = m.node_l("async-dispose-this");
    m.set_native_frame(recv, m.call_run(call));
    m.add_tok(recv, t);
    let arg = m.prim_src(prim::UNDEF, "undefined");
    let result = protocol_step(m, call, recv, "return", vec![arg], reason);
    let ignored = m.node_l("async-dispose-fulfilled");
    m.set_native_frame(ignored, m.call_run(call));
    adopt_r(m, call, result, ignored, reason);
    ret_tok(m, call, p);
}

/// The values the generator object `t` yields to a helper called at
/// `call`: the helper reads `next` off the generator (GetIteratorDirect:
/// a `next` the program stored on the chain is the one found) and calls it
/// with no argument, a protocol call, then reads the step result as every
/// consumer does. A helper that stops early closes the generator the same
/// way (`return`).
fn pulled(m: &mut Model, t: Tok, call: CallId) -> NodeId {
    let run = m.call_run(call);
    let recv = m.node_l("generator-helper-this");
    m.set_native_frame(recv, run);
    m.add_tok(recv, t);
    let region = m.calls[call as usize].region;
    let sub = |m: &mut Model, name: &str| protocol_step(m, call, recv, name, vec![], region);
    let step = sub(m, "next");
    // Unconditional: conservative for a helper that always runs to the
    // end (`toArray`, `forEach`, `reduce`); the others may stop early.
    let _ = sub(m, "return");
    let out = m.node_l("generator-helper-values");
    m.set_native_frame(out, run);
    let va = m.yield_key();
    m.cons(
        step,
        Cons::Load {
            key: va,
            dst: out,
            region: m.thrown,
        },
    );
    m.step_done(step);
    out
}

/// A call of member `name` of generator object `t`, when it is one of the
/// inherited members: `true`, the call is modelled. A computed key
/// (`None`) may name any of them beside the protocol the caller's rule
/// goes on to run: the generator itself is a result, and a helper the
/// model cannot name receives the arguments (`false`).
pub(super) fn call(m: &mut Model, t: Tok, name: Option<&str>, call: CallId) -> bool {
    let Some(asynchronous) = generator(m, t) else {
        return false;
    };
    match name {
        Some(WK_ASYNC_DISPOSE) if asynchronous => {
            async_dispose(m, t, call);
            true
        }
        Some(n) if is_self_iterator(asynchronous, n) => {
            ret_tok(m, call, t);
            true
        }
        Some(n) if is_helper(asynchronous, n) => {
            let values = pulled(m, t, call);
            let it = iter_over(m, call, members::ANY_ITERATOR, values);
            iterator_method(m, it, Some(n), call);
            true
        }
        Some(_) => false,
        // A runtime protocol's touch under any key (`Model::protocol_calls`)
        // runs the step, as before.
        None if m.protocol_calls.contains(&call) => false,
        None => {
            ret_tok(m, call, t);
            if asynchronous {
                async_dispose(m, t, call);
            } else {
                let _ = pulled(m, t, call);
                unknown_method(m, call, "computed method of a generator object");
            }
            false
        }
    }
}

/// The realm identity of generator protocol member `name`
/// (`%GeneratorPrototype%.next` ..., `%AsyncGeneratorPrototype%.next` ...).
fn protocol_identity(asynchronous: bool, name: &str) -> Option<&'static str> {
    Some(match (asynchronous, name) {
        (false, "next") => "%GeneratorPrototype%.next",
        (false, "return") => "%GeneratorPrototype%.return",
        (false, "throw") => "%GeneratorPrototype%.throw",
        (true, "next") => "%AsyncGeneratorPrototype%.next",
        (true, "return") => "%AsyncGeneratorPrototype%.return",
        (true, "throw") => "%AsyncGeneratorPrototype%.throw",
        _ => return None,
    })
}

/// Is `identity` a generator protocol member (`protocol_identity`)?
pub(crate) fn is_protocol_identity(identity: &str) -> bool {
    [false, true].into_iter().any(|a| {
        ["next", "return", "throw"]
            .into_iter()
            .any(|n| protocol_identity(a, n) == Some(identity))
    })
}

/// A call of generator protocol member `identity` with receiver `r`
/// (`f.call(g)`, the `for await` close's `Call(return, iterator)`): on a
/// generator object of its kind, that generator's step, as the method call
/// `g.return()` runs it (`function_method`; 27.5.3.2-4, 27.6.1.2-4).
/// Any other receiver fails the brand check: GeneratorValidate throws a
/// TypeError (27.5.3.2), AsyncGeneratorValidate rejects the promise the
/// call returns (27.6.3.x, `IfAbruptRejectPromise`).
pub(crate) fn protocol_call(m: &mut Model, identity: &str, r: Tok, call: CallId) {
    let asynchronous = identity.starts_with("%AsyncGeneratorPrototype%.");
    let name = identity.rsplit_once('.').map(|(_, k)| k);
    if generator(m, r) == Some(asynchronous) {
        super::collections::function_method(m, r, name, call);
    } else {
        brand_check_fails(m, asynchronous, call);
    }
}

/// A call of generator protocol member `identity` with a primitive `this`
/// (`undefined` for a bare call of the value, `f.call(null)`, `f.call(1)`):
/// the brand check fails (`protocol_call`).
pub(crate) fn protocol_call_undefined_this(m: &mut Model, identity: &str, call: CallId) {
    let asynchronous = identity.starts_with("%AsyncGeneratorPrototype%.");
    brand_check_fails(m, asynchronous, call);
}

/// The receiver is no generator of the member's kind. GeneratorValidate
/// throws a TypeError (ECMA-262 27.5.3.2 step 2, RequireInternalSlot);
/// AsyncGeneratorValidate's abrupt completion rejects the promise the call
/// returns with that TypeError (27.6.1.2-4 step 4, IfAbruptRejectPromise):
/// the call returns that promise and throws nothing.
fn brand_check_fails(m: &mut Model, asynchronous: bool, call: CallId) {
    let err = m.runtime_error();
    if asynchronous {
        let p = site_tmpl(m, call, "Promise");
        let reason = super::promise_reason(m, p);
        m.add_tok(reason, err);
        ret_tok(m, call, p);
    } else {
        let region = m.calls[call as usize].region;
        m.add_tok(region, err);
    }
}

/// A read of member `name` of generator object `t` as a value
/// (`const f = g[Symbol.iterator]`, `g.next`), when the intrinsic chain
/// holds it: the function value there, which the model does not name (a
/// call of it with the generator as `this` is a call of an opaque builtin
/// function: the generator escapes to it). `true`: `dst` holds it.
pub(super) fn load(m: &mut Model, t: Tok, name: &str, dst: NodeId) -> bool {
    let Some(asynchronous) = generator(m, t) else {
        return false;
    };
    if !(matches!(name, "next" | "return" | "throw")
        || (asynchronous && name == WK_ASYNC_DISPOSE)
        || is_self_iterator(asynchronous, name)
        || is_helper(asynchronous, name))
    {
        return false;
    }
    let a = m.atom(name);
    // `next`, `return`, `throw`: the realm's member of `%GeneratorPrototype%`
    // / `%AsyncGeneratorPrototype%` (its declaration names them), called
    // per receiver (`protocol_call`). The self-iterator and the helpers are
    // the generic built-in function token, with no identity: a call of one
    // with `g` as `this` lets `g` escape and returns ⊤.
    let bf = match protocol_identity(asynchronous, name) {
        Some(identity) => m.tok(TokKind::BuiltinFn(Native::Member {
            identity,
            holder: None,
        })),
        None => builtin_fn(m, "generator object member"),
    };
    m.add_tok(dst, bf);
    // A key a store into ⊤ may have written onto the chain reads what was
    // stored too, unless the read is final (DEC 250).
    if !locked_chain_read(m, t, a) && !intrinsic_miss(m, a, NativeMiss::Load(dst)) {
        opaque_member(m, dst);
    }
    true
}
