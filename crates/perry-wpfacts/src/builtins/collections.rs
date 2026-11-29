//! Builtin summaries: the function protocol, iterators, arrays and other
//! builtin data structures.

use super::effects;
use super::*;

/// BoundFunctionCreate(target `t`, `arg(0)`, `rest(1)`) for `call`, into
/// its result (the declared `bound` operand of `Function.prototype.bind`).
pub(super) fn bound_into_result(m: &mut Model, t: Tok, call: CallId) {
    let c = m.calls[call as usize].clone();
    // One bound value per (birth site, target): a bound value is a
    // birth, so every instance's copy of the bind call makes the
    // same one. Every bound target of a site with one root target
    // shares one (`f = f.bind(x)` in a loop rebinds its own result:
    // per target that would mint a new value each round); the root
    // is what its chain is (BoundFunctionCreate, ECMA-262 10.4.1.3
    // step 1: `target.[[GetPrototypeOf]]()`, a bound target's being
    // its own target's), so it stays exact per root. Its parts
    // (target, bound `this`, bound arguments) are its own nodes, and
    // every bind call that makes it copies its operands into them:
    // the first maker may be a summarized body's shared observation
    // node, which feeds no effect, while each instance's call
    // carries its caller's values.
    let rebind = matches!(m.toks[t as usize], TokKind::Bound(_));
    let root = super::bound_root(m, t);
    let key = (m.birth_ctx(call), root, rebind);
    let b = match m.bound_index.get(&key) {
        Some(&b) => b,
        None => {
            let target = m.node_l("bind-target");
            let bthis = m.node_l("bind-this");
            let bargs: Vec<NodeId> = (1..c.args.len().max(1))
                .map(|_| m.node_l("bind-arg"))
                .collect();
            let b = m.bound.len() as u32;
            m.bound.push((target, bthis, bargs));
            m.bound_root.push(root);
            if let Some(source) = m.diagnostic_source_call(call) {
                m.diagnostic
                    .as_mut()
                    .unwrap()
                    .bound_origins
                    .insert(b, source);
            }
            m.bound_index.insert(key, b);
            b
        }
    };
    let (target, bthis, bargs) = m.bound[b as usize].clone();
    m.add_tok(target, t);
    match c.arg(0) {
        Some(&n) => m.edge(n, bthis),
        None => m.add_prim(bthis, prim::UNDEF),
    }
    let mut extra = Vec::new();
    for (i, &a) in c.args_from(1).iter().enumerate() {
        match bargs.get(i) {
            Some(&p) => m.edge(a, p),
            None => extra.push(a),
        }
    }
    let bt = m.tok(TokKind::Bound(b));
    // A Proxy target's [[GetPrototypeOf]] runs its `getPrototypeOf` trap
    // at the bind (10.4.1.3 step 1, 10.5.1): the bound value's prototype
    // node, which holds the trap's result, is made with the value.
    if matches!(m.toks[root as usize], TokKind::Proxy(_)) {
        m.proto_node(bt);
    }
    m.add_tok(c.ret, bt);
    // bind(...spread), or more bound args than the bound value's
    // first maker had (a call the solver made for the site): the
    // extra bound args land anywhere.
    for s in c.spread.iter().copied().chain(extra) {
        let r = m.reason("bind with spread arguments");
        m.sink_node(s, r);
    }
}

// ------------------------------------------------- function protocol

/// `Function.prototype.apply(thisArg, argArray)` builds its argument list by
/// CreateListFromArrayLike (ECMA-262 20.2.3.1 step 4, 7.3.20): argument `i`
/// is Get(argArray, ToString(i)), an index read, not an iteration. A program
/// function with no rest parameter and no `arguments` object observes its
/// parameters only, so each parameter `i` is the read `argArray[i]` (the
/// rule of that read: an index-exact array's slot, else its elements).
/// `Some((argArray, parameter count))` for such a target of a call without
/// a spread; any other target (rest, `arguments`, bound, class, builtin)
/// gets the array's elements in every position (a spread).
fn apply_positional(m: &Model, t: Tok, c: &CallSite) -> Option<(NodeId, u32)> {
    let TokKind::Func(f, _) = m.toks[t as usize] else {
        return None;
    };
    let &a = c.arg(1)?;
    let fi = &m.funcs[f as usize];
    if !c.spread.is_empty() || fi.rest.is_some() || fi.has_arguments || fi.ctor_of.is_some() {
        return None;
    }
    Some((a, (fi.params.len() - fi.captures.len()) as u32))
}

pub(super) fn function_method(m: &mut Model, t: Tok, name: Option<&str>, call: CallId) {
    if let Some(name @ ("call" | "apply" | "bind" | "toString")) = name {
        m.diagnostic_builtin(call, |_| format!("Function.prototype.{name}"));
    }

    // A generator object's inherited members (`gen_members`).
    if gen_members::call(m, t, name, call) {
        return;
    }
    let c = m.calls[call as usize].clone();
    match name {
        // A well-known-symbol member of `Function.prototype`: only
        // `@@hasInstance` (OrdinaryHasInstance reads `prototype`, a data
        // property of a function; it calls nothing). Any other symbol is
        // absent on a function value: a protocol touch (ToPrimitive,
        // iteration) finds nothing there, a call of it throws.
        Some(n) if n.starts_with(WK_PREFIX) => {
            if n == crate::model::WK_HAS_INSTANCE {
                // OrdinaryHasInstance( this, V ) (7.3.22): on a Proxy `this`
                // step 4 is its [[Get]] of `prototype` (10.5.8: the `get`
                // trap, Receiver the Proxy); steps 5-6 walk V's chain with
                // [[GetPrototypeOf]] (a Proxy there runs its trap), as the
                // `instanceof` operator's walk (`Model::instanceof_walk`).
                // A superset where IsCallable(this) is false (step 1: false
                // before anything runs).
                if let Some(&v) = c.arg(0) {
                    m.instanceof_walk(v);
                }
                if let TokKind::Proxy(p) = m.toks[t as usize] {
                    let k = m.atom("prototype");
                    m.proxy_get(p, Key::Named(k), NO_NODE);
                }
                ret_prim(m, call, prim::BOOL);
            }
        }
        Some("call") => {
            let this = match c.arg(0) {
                Some(&n) => ThisArg::Node(n),
                None => ThisArg::Undef,
            };
            if let Some(call2) = m.solver_call_keyed(
                call,
                (crate::summary::MK_FN_CALL, t, 0),
                None,
                CallSite {
                    first_arg_fixed: false,
                    spread_pos: None,
                    this,
                    args: c.args_from(1).iter().copied().collect(),
                    spread: c.spread.clone(),
                    ret: c.ret,
                    site: c.site,
                    region: m.calls[call as usize].region,
                },
            ) {
                m.call_tok(call2, t, None);
            }
        }
        Some("apply") if apply_positional(m, t, &c).is_some() => {
            let this = match c.arg(0) {
                Some(&n) => ThisArg::Node(n),
                None => ThisArg::Undef,
            };
            let (a, n) = apply_positional(m, t, &c).expect("guard");
            if !m.idx_done.insert((a, t, call, IDX_APPLY_POS)) {
                return;
            }
            let args: Vec<NodeId> = (0..n)
                .map(|i| {
                    let k = m.index_literal(i);
                    let p = m.node_l("apply-arg");
                    m.cons(
                        a,
                        Cons::IdxLoad {
                            idx: k,
                            dst: p,
                            shape: 0,
                            enumerable: false,
                            kept: false,
                        },
                    );
                    p
                })
                .collect();
            if let Some(call2) = m.solver_call_keyed(
                call,
                (crate::summary::MK_FN_APPLY, t, 0),
                None,
                CallSite {
                    first_arg_fixed: true,
                    spread_pos: None,
                    this,
                    args,
                    spread: vec![],
                    ret: c.ret,
                    site: c.site,
                    region: m.calls[call as usize].region,
                },
            ) {
                m.call_tok(call2, t, None);
            }
        }
        Some("apply") => {
            let this = match c.arg(0) {
                Some(&n) => ThisArg::Node(n),
                None => ThisArg::Undef,
            };
            // CreateListFromArrayLike(argArray) (20.2.3.1 step 4): the
            // target's arguments are argArray's elements, at positions no
            // one knows, as the caller's own spreads' are. Every reader of a
            // call's spreads reads each spread node as a set of arrays whose
            // elements land anywhere, so one node holding all of them is the
            // same list: the made call has one spread, whatever the caller
            // had. Pushing argArray onto the caller's spreads made the
            // `apply` a made `apply` makes one spread longer than its maker,
            // a new arity under the same root and key (`solver_call_keyed`),
            // without end (`Function.prototype.apply.bind(forEach)`).
            let spread = match (&c.spread[..], c.arg(1)) {
                ([], None) => vec![],
                ([], Some(&a)) => vec![a],
                ([s], None) => vec![*s],
                (ss, a) => {
                    let u = m.node_l("apply-spread");
                    for &s in ss.iter().chain(a) {
                        m.edge(s, u);
                    }
                    vec![u]
                }
            };
            if let Some(call2) = m.solver_call_keyed(
                call,
                (crate::summary::MK_FN_APPLY, t, 0),
                None,
                CallSite {
                    first_arg_fixed: false,
                    spread_pos: None,
                    this,
                    args: vec![],
                    spread,
                    ret: c.ret,
                    site: c.site,
                    region: m.calls[call as usize].region,
                },
            ) {
                m.call_tok(call2, t, None);
            }
        }
        // A `Function.prototype` method the runtime declares (`bind`): its
        // declaration runs.
        Some(n) if effects::declared_at("Function.prototype", n).is_some() => {
            let e = effects::declared_at("Function.prototype", n).expect("declared");
            effects::run_native(m, e, t, call);
        }
        // Generator protocol (a generator object is its step closure): the
        // step closure only. On any other function, bound function or class
        // value a named `next`/`return`/`throw` is an ordinary [[Get]]: its
        // own statics (they shadow these members, `builtin_members`), then
        // `Function.prototype` and `Object.prototype`, which define none of
        // them unless the program wrote one there (the written-method
        // arrival, `own_method_inner`); absent, the call throws a TypeError.
        // A computed key on one is an ordinary [[Get]] of one of those keys:
        // its own statics (`method_on`), else a method of the described
        // chain (`Function.prototype`, `Object.prototype`): the call of
        // each of them by its name. A member the program wrote onto the
        // chain is the written-method arrival, as for a named key.
        Some("next" | "return" | "throw") | None if !matches!(m.toks[t as usize], TokKind::Func(f, _) if m.funcs[f as usize].gen_step()) => {
            if name.is_none() {
                match members::chain_names(Family::Function) {
                    Some(names) => {
                        let fns: Vec<&str> = names
                            .filter(|n| {
                                matches!(members::member(Family::Function, n), Some(Mem::Fn))
                            })
                            .collect();
                        for n in fns {
                            function_method(m, t, Some(n), call);
                        }
                    }
                    None => unknown_method(m, call, "computed method of a function value"),
                }
            }
        }
        // An async generator's step: the function runs with this = itself.
        Some("next" | "return" | "throw") | None if matches!(m.toks[t as usize], TokKind::Func(f, _) if m.funcs[f as usize].gen_async) =>
        {
            m.call_tok(call, t, Some(t));
            // `return(v)` runs PromiseResolve(%Promise%, v) before the step
            // (27.6.3.9 AsyncGeneratorAwaitReturn, 27.2.4.7): it reads
            // `constructor` off a promise argument.
            if matches!(name, Some("return") | None) {
                if let Some(&value) = c.arg(0) {
                    let k = m.atom("constructor");
                    let cn = m.node_l("promise-resolve-constructor");
                    m.cons(
                        value,
                        Cons::Load {
                            key: Key::Named(k),
                            dst: cn,
                        },
                    );
                }
            }
            // It rejects: the shared cell.
            let thrown = m.thrown;
            gen_throw_passes(m, name, thrown, &c.args, &c.spread);
        }
        // A sync generator's public `next`/`return`/`throw`: the step runs
        // with this = itself and hands back its raw value (step kind 0
        // yield, 1 completion), which the runtime boundary wraps in a fresh
        // `{ value, done }`; a `yield*` re-yield (kind 2) hands back its
        // delegate's inner result object, returned as-is.
        Some("next" | "return" | "throw") | None => {
            // The public protocol accepts one resume value. The runtime
            // passes that value alone to a one-parameter step, otherwise
            // (numeric operation, value); public extra arguments are ignored.
            let arg = m.node_l("gen-resume-arg");
            m.nodes[arg as usize].frame = m.call_run(call);
            match c.arg(0) {
                Some(&value) => m.edge(value, arg),
                None => m.add_prim(arg, prim::UNDEF),
            }
            for &spread in &c.spread {
                let key = m.elem_key();
                m.cons(spread, Cons::Load { key, dst: arg });
            }
            let region = m.calls[call as usize].region;
            gen_throw_passes(m, name, region, &[arg], &[]);
            let args = if matches!(m.toks[t as usize], TokKind::Func(f, _) if m.funcs[f as usize].params.len() == 1)
            {
                vec![arg]
            } else {
                let op = m.node_l("gen-resume-op");
                m.nodes[op as usize].frame = m.call_run(call);
                m.add_prim(op, prim::NUM);
                vec![op, arg]
            };
            let raw = m.node_l("gen-step-raw");
            m.nodes[raw as usize].frame = m.call_run(call);
            let call2 = m.solver_call(
                call,
                CallSite {
                    first_arg_fixed: false,
                    spread_pos: None,
                    this: c.this.clone(),
                    args,
                    spread: vec![],
                    ret: raw,
                    site: c.site,
                    region: m.calls[call as usize].region,
                },
            );
            m.call_tok(call2, t, Some(t));
            let r = site_tmpl(m, call, "IterResult");
            // The raw value holds the yielded values and the completion
            // value alike: a consumer's yield read (`#yield`) is all of it.
            let ya = m.atom(crate::model::YIELD_VALUE);
            let y = m.field(r, ya);
            m.edge(raw, y);
            let va = m.atom("value");
            let v = m.field(r, va);
            m.edge(y, v);
            let da = m.atom("done");
            let d = m.field(r, da);
            m.add_prim(d, prim::BOOL);
            ret_tok(m, call, r);
            if matches!(m.toks[t as usize], TokKind::Func(f, _) if m.funcs[f as usize].gen_reyields)
            {
                m.edge(raw, c.ret);
            }
        }
        Some("toString" | "toLocaleString") => ret_prim(m, call, prim::STR),
        Some("hasOwnProperty") => ret_prim(m, call, prim::BOOL),
        _ => {}
    }
}

/// A generator's `throw(v)` the runtime raises itself when the generator has
/// not started or has finished (`generator_state.rs`, `throw_program_value`;
/// an async one rejects with it): `v` is caught as it is. A computed method
/// may be `throw`.
/// `thrown` is the region of the `throw` call, or the shared cell for an
/// async generator's (it rejects).
fn gen_throw_passes(
    m: &mut Model,
    name: Option<&str>,
    thrown: NodeId,
    args: &[NodeId],
    spread: &[NodeId],
) {
    if !matches!(name, Some("throw") | None) {
        return;
    }
    for &a in args {
        m.edge(a, thrown);
    }
    for &s in spread {
        let key = m.elem_key();
        m.cons(s, Cons::Load { key, dst: thrown });
    }
}

// ------------------------------------------------------------- arrays

/// Position value `n` of `c` where the position may also be absent: with
/// a spread argument (`Model::builtin_args_view`) the argument list may end before
/// it, and the rule then reads `undefined` there (a `thisArg`).
fn maybe_absent(m: &mut Model, c: &CallSite, n: NodeId) -> NodeId {
    if c.spread.is_empty() {
        return n;
    }
    let v = m.node_l("spread-arg-or-absent");
    m.nodes[v as usize].frame = m.nodes[n as usize].frame;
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
pub(super) fn cb_call(
    m: &mut Model,
    by: CallId,
    cb: NodeId,
    this: ThisArg,
    args: Vec<NodeId>,
) -> NodeId {
    // CALLREGION (ECMA-262 7.3.14 Call, 14.15): the builtin calls `cb`
    // synchronously, so an abrupt completion of `cb` is the builtin's
    // own, thrown into the region of the call `by` made it for.
    let region = m.calls[by as usize].region;
    cb_call_in(m, by, cb, this, args, region)
}

/// `cb_call` whose callback throws into `region` (a job's own promise, or
/// the host for a callback the event loop calls; R-JOBTHROW).
#[track_caller]
pub(super) fn cb_call_in(
    m: &mut Model,
    by: CallId,
    cb: NodeId,
    this: ThisArg,
    args: Vec<NodeId>,
    region: NodeId,
) -> NodeId {
    let ret = m.node_l("cb-ret");
    m.nodes[ret as usize].frame = m.call_run(by);
    let site = m.calls.len() as CallId;
    m.why_mint_by(site, by);
    m.chain_call(
        by,
        0,
        cb,
        CallSite {
            first_arg_fixed: false,
            spread_pos: None,
            this,
            args,
            spread: vec![],
            ret,
            site,
            region,
        },
        |m, tg, c| m.cons(tg, Cons::Call { call: c }),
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
/// the shared call's: every run's caller uses them.
#[track_caller]
fn recv_call(
    m: &mut Model,
    by: CallId,
    t: Tok,
    key: Atom,
    this: ThisArg,
    nargs: usize,
    target: NodeId,
    callee: impl FnOnce(&mut Model, NodeId, CallId),
) -> CallId {
    let home = m.fam_home(t);
    let mk = |m: &mut Model, l: &'static str| {
        let n = m.node_l(l);
        m.nodes[n as usize].frame = home;
        n
    };
    let args = (0..nargs).map(|_| mk(m, "recv-call-arg")).collect();
    let ret = mk(m, "recv-call-ret");
    let site = m.calls.len() as CallId;
    m.chain_call(
        by,
        key,
        target,
        CallSite {
            first_arg_fixed: false,
            spread_pos: None,
            this,
            args,
            spread: vec![],
            ret,
            site,
            region: m.calls[by as usize].region,
        },
        callee,
    )
}

/// The one run of the declared getter of key `key` on receiver `t`
/// (`effects::getter_load`): what a load of the key reads on `t` depends on
/// `t` alone, so every load shares it, and a `fresh` result is born once
/// per receiver. `true`: made now, the caller runs the declaration.
pub(super) fn getter_call(m: &mut Model, t: Tok, key: Atom) -> (CallId, bool) {
    member_call(m, t, key, true, ThisArg::Tok(t), 0)
}

/// The call of the setter of `key` with receiver `t` and one argument.
pub(super) fn setter_call(m: &mut Model, t: Tok, key: Atom) -> (CallId, bool) {
    member_call(m, t, key, false, ThisArg::Tok(t), 1)
}

#[track_caller]
fn member_call(
    m: &mut Model,
    t: Tok,
    key: Atom,
    get: bool,
    this: ThisArg,
    nargs: usize,
) -> (CallId, bool) {
    let home = m.fam_home(t);
    let mk = |m: &mut Model, l: &'static str| {
        let n = m.node_l(l);
        m.nodes[n as usize].frame = home;
        n
    };
    if let Some(&c) = m.recv_calls.get(&(t, key, get)) {
        return (c, false);
    }
    let args = (0..nargs).map(|_| mk(m, "recv-call-arg")).collect();
    let ret = mk(m, "recv-call-ret");
    let call = m.calls.len() as CallId;
    m.calls.push(CallSite {
        first_arg_fixed: false,
        spread_pos: None,
        this,
        args,
        spread: vec![],
        ret,
        site: call,
        region: m.thrown,
    });
    m.recv_calls.insert((t, key, get), call);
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

/// `@@split` and `@@matchAll` (22.2.6.14, 22.2.6.11) build their splitter or
/// matcher with SpeciesConstructor(rx, %RegExp%) (7.3.22): `C` = the
/// regexp's `constructor`, `S` = `C[@@species]`, then Construct(S, [rx,
/// flags]) with flags = ToString(Get(rx, "flags")). Each read is keyed: a
/// realm constructor's `@@species` is the constructor itself, and a realm
/// constructor builds the realm's own regexp (`Cons::NewProgram` makes
/// nothing for it). A constructor the program stored runs with `(rx,
/// flags)`, and what it makes the builtin then uses as its regexp (Set of
/// `lastIndex`, RegExpExec's `exec` call, 22.2.7.1): any protocol on it.
pub(super) fn regexp_species(name: &str) -> bool {
    name.strip_prefix(WK_PREFIX)
        .is_some_and(|s| matches!(s, "split" | "matchAll"))
}

fn regexp_species_constructor(m: &mut Model, t: Tok, call: CallId) {
    let recv = m.node_l("regexp");
    m.add_tok(recv, t);
    let k = m.atom("constructor");
    let cn = m.node_l("species-constructor");
    m.cons(
        recv,
        Cons::Load {
            key: Key::Named(k),
            dst: cn,
        },
    );
    let sa = m.atom("@@__perry_wk_species");
    let sp = m.node_l("species");
    m.cons(
        cn,
        Cons::Load {
            key: Key::Named(sa),
            dst: sp,
        },
    );
    let fk = m.atom("flags");
    let flags = m.node_l("regexp-flags");
    m.cons(
        recv,
        Cons::Load {
            key: Key::Named(fk),
            dst: flags,
        },
    );
    to_prim(
        m,
        flags,
        "ToString of the RegExp flags for its species constructor",
    );
    let fstr = m.node_l("regexp-flags-string");
    m.add_prim(fstr, prim::STR);
    let made = m.node_l("species-regexp");
    let c = m.calls[call as usize].clone();
    let mc = m.solver_call(
        call,
        CallSite {
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Undef,
            args: vec![recv, fstr],
            spread: vec![],
            ret: made,
            site: c.site,
            region: m.calls[call as usize].region,
        },
    );
    m.cons(sp, Cons::NewProgram { call: mc });
    let r = m.reason("regexp a program species constructor made for a RegExp builtin");
    m.cons(
        made,
        Cons::Implicit {
            reason: r,
            proto: Protocol::Any,
            region: m.thrown,
        },
    );
}

/// `then`, `catch` and `finally` (27.2.5.1, 27.2.5.3, 27.2.5.4) take the
/// result's constructor with SpeciesConstructor(p, %Promise%): `constructor`
/// is read from the promise and its `@@species` from that value. A program
/// species is constructed (NewPromiseCapability, 27.2.1.5) with the
/// capability's executor `executor` (`capability_executor`); what it makes is
/// the call's result. The realm's own promise constructors make the call's
/// own promise (the rule below).
fn promise_species(m: &mut Model, t: Tok, call: CallId, executor: Tok) {
    let recv = m.node_l("promise");
    m.add_tok(recv, t);
    let k = m.atom("constructor");
    let cn = m.node_l("species-constructor");
    m.cons(
        recv,
        Cons::Load {
            key: Key::Named(k),
            dst: cn,
        },
    );
    let sa = m.atom("@@__perry_wk_species");
    let sp = m.node_l("species");
    m.cons(
        cn,
        Cons::Load {
            key: Key::Named(sa),
            dst: sp,
        },
    );
    let exec = m.node_l("capability-executor");
    m.add_tok(exec, executor);
    let c = m.calls[call as usize].clone();
    let mc = m.solver_call(
        call,
        CallSite {
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Undef,
            args: vec![exec],
            spread: vec![],
            ret: c.ret,
            site: c.site,
            region: m.thrown,
        },
    );
    m.cons(sp, Cons::NewProgram { call: mc });
}

/// The executor NewPromiseCapability (27.2.1.5) hands `new C(executor)`: a
/// runtime function (GetCapabilitiesExecutor, 27.2.1.5.1) whose closure is
/// the capability. Called with `(resolve, reject)` it keeps them in the
/// capability and returns `undefined`; a call after one was kept throws a
/// TypeError, the runtime error every catch already holds (`gen`'s
/// THROWN). The reaction jobs (27.2.2.1) then call what it kept: resolve
/// with the value the derived promise is resolved with (`settled`: a
/// handler's result, or the receiver's value passed through), reject with
/// a rejection reason (THROWN). For `finally` (27.2.5.3) resolve gets the
/// result of `then` invoked on PromiseResolve(C, onFinally()), a call of
/// the species' own `then` the model does not follow: any value
/// (`unknown`). One executor per capability (its `settled` node).
fn capability_executor(m: &mut Model, by: CallId, settled: NodeId, unknown: bool) -> Tok {
    if let Some(&t) = m.executors.get(&settled) {
        return t;
    }
    let fx = m.funcs.len() as FnIdx;
    let tok = m.tok(TokKind::Func(fx, NO_CTX));
    let this = m.node_l("this(capability executor)");
    let ret = m.node_l("ret(capability executor)");
    let args_all = m.node_l("args(capability executor)");
    let res = m.node_l("capability-resolve");
    let rej = m.node_l("capability-reject");
    m.funcs.push(FuncInfo {
        #[cfg(test)]
        body_packet: Default::default(),
        module: 0,
        func_id: u32::MAX,
        raise: u32::MAX,
        name: "<capability executor>".into(),
        params: vec![res, rej],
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
        parent: NO_FN,
        forwarded: false,
        ret_param: None,
    });
    m.add_prim(ret, prim::UNDEF);
    m.executors.insert(settled, tok);
    let value = if unknown {
        let v = m.node_l("finally-settled");
        m.edge(settled, v);
        m.add_top(v, |_| {
            "value a finally capability is resolved with: the species' own then result".into()
        });
        v
    } else {
        settled
    };
    let thrown = m.thrown;
    let _ = cb_call_in(m, by, res, ThisArg::Undef, vec![value], thrown);
    let _ = cb_call_in(m, by, rej, ThisArg::Undef, vec![thrown], thrown);
    tok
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
    m.nodes[ret as usize].frame = m.call_run(call);
    let site = m.calls.len() as CallId;
    let site = m.solver_call(
        call,
        CallSite {
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Node(recv),
            args,
            spread: vec![],
            ret,
            site,
            region: m.calls[call as usize].region,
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

/// The values iterating `v` yields, as `Gen::iterate` models them for
/// compiled code: array-like elements, then the protocol
/// `v[Symbol.iterator]().next().value` (and `v.next().value`).
pub(super) fn iterate(m: &mut Model, call: CallId, v: NodeId) -> NodeId {
    let site = m.calls[call as usize].site;
    let out = m.node_l("b-iterated");
    m.nodes[out as usize].frame = m.call_run(call);
    let ik = m.iter_key();
    m.cons(v, Cons::Load { key: ik, dst: out });
    let sub = |m: &mut Model, this: NodeId, key: Key, step: u32| -> NodeId {
        let ret = m.node_l("b-iter-ret");
        m.nodes[ret as usize].frame = m.call_run(call);
        let Some(c2) = m.solver_call_keyed(
            call,
            (crate::summary::MK_ITERATE, step, 0),
            Some(this),
            CallSite {
                first_arg_fixed: false,
                spread_pos: None,
                this: ThisArg::Node(this),
                args: vec![],
                spread: vec![],
                ret,
                site,
                region: m.calls[call as usize].region,
            },
        ) else {
            return ret;
        };
        m.protocol_calls.insert(c2);
        m.cons(this, Cons::MCall { key, call: c2 });
        ret
    };
    let wk = Key::Named(m.atom(WK_ITERATOR));
    let it = sub(m, v, wk, 0);
    let na = Key::Named(m.atom("next"));
    let r1 = sub(m, it, na, 1);
    let r2 = sub(m, v, na, 2);
    let va = m.yield_key();
    m.cons(r1, Cons::Load { key: va, dst: out });
    m.cons(r2, Cons::Load { key: va, dst: out });
    m.step_done(r1);
    m.step_done(r2);
    // IteratorClose (ECMA-262 7.4.11): a built-in consumer that stops
    // before the iterator is done (its callback or adder threw, an entry
    // was no object) calls `return` on it.
    if m.reach_iter_close {
        let ra = Key::Named(m.atom("return"));
        let _ = sub(m, it, ra, 3);
        let _ = sub(m, v, ra, 4);
    }
    out
}

/// HIR's spelling of a well-known symbol key (`Symbol.iterator` is
/// `@@__perry_wk_iterator`), see `Gen::key_of`.
pub(crate) const WK_PREFIX: &str = "@@__perry_wk_";
pub(crate) const WK_ITERATOR: &str = "@@__perry_wk_iterator";
pub(crate) const WK_ASYNC_ITERATOR: &str = "@@__perry_wk_asyncIterator";

/// The values a builtin iterator yields, held in its `#elems` field: an
/// all-keys read (`iterate`) sees them, a named read (`it.next`) does not.
fn iter_elems(m: &mut Model, it: Tok) -> NodeId {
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
pub(super) fn iter_over(m: &mut Model, call: CallId, what: &'static str, values: NodeId) -> Tok {
    let it = site_tmpl(m, call, what);
    let e = iter_elems(m, it);
    m.edge(values, e);
    it
}

/// The `[key, value]` pairs of an `entries()` iterator: one array template
/// per call site, CreateArrayFromList(« key, value ») (ECMA-262 23.1.5.1,
/// 24.1.5.1, 24.2.5.1): index 0 holds `keys`, index 1 `values`, each its own
/// slot (`Model::index_slot`); `keys` = None: the index, a Number.
pub(super) fn entry_pairs(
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

/// Methods of a builtin iterator: `next()` gives `{ value, done }` over its
/// values; `[Symbol.iterator]()` is itself; the iterator helpers run their
/// callback on the values. Builtin iterators have no `return`/`throw`.
pub(super) fn iterator_method(m: &mut Model, t: Tok, name: Option<&str>, call: CallId) {
    let c = m.calls[call as usize].clone();
    let elems = iter_elems(m, t);
    let num = m.node_l("num");
    m.add_prim(num, prim::NUM);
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
            let r = cb_call(m, call, cb, ThisArg::Undef, vec![elems, num]);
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
            let r = cb_call(m, call, cb, ThisArg::Undef, vec![acc, elems, num]);
            m.edge(r, acc);
            m.edge(acc, c.ret);
        }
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

/// The result `made` of a call `mc` a builtin makes its array `out` with:
/// `mc` constructs the program constructors in `ctor` (`Cons::NewProgram`;
/// `%Array%` is `out` itself), and the builtin defines `out`'s elements on
/// what it makes and sets its `length` (ECMA-262 23.1.2.1, 23.1.3.21: the
/// elements by CreateDataPropertyOrThrow, the length by Set). `made` flows
/// into the builtin's result `ret`.
pub(crate) fn construct_into(
    m: &mut Model,
    ctor: NodeId,
    mc: Option<CallId>,
    out: Tok,
    made: NodeId,
    ret: NodeId,
) {
    if let Some(mc) = mc {
        m.cons(ctor, Cons::NewProgram { call: mc });
    }
    let site = m.anon_post_site("elements of an array a program constructor made");
    let elems = m.field_any(out);
    let ek = m.elem_key();
    m.cons(
        made,
        Cons::Store {
            key: ek,
            src: elems,
            site,
            region: m.thrown,
        },
    );
    let la = m.atom("length");
    let len = m.node_l("constructed-length");
    m.add_prim(len, prim::NUM);
    m.cons(
        made,
        Cons::Store {
            key: Key::Named(la),
            src: len,
            site,
            region: m.thrown,
        },
    );
    m.edge(made, ret);
}

/// ArraySpeciesCreate's construct for template `out` of `call`
/// (`array_species`): `new C(...args)` of a program species `C` (`None`:
/// `new C(length)`), a call of its own, its result one of `call`'s.
fn species_construct(m: &mut Model, out: Tok, sc: NodeId, call: CallId, args: Option<Vec<NodeId>>) {
    let c = m.calls[call as usize].clone();
    let args = args.unwrap_or_else(|| {
        let num = m.node_l("species-length");
        m.add_prim(num, prim::NUM);
        vec![num]
    });
    let made = m.node_l("species-constructed");
    let mc = m.solver_call(
        call,
        CallSite {
            first_arg_fixed: false,
            spread_pos: None,
            this: ThisArg::Undef,
            args,
            spread: vec![],
            ret: made,
            site: c.site,
            region: m.calls[call as usize].region,
        },
    );
    construct_into(m, sc, Some(mc), out, made, c.ret);
}

/// The receivers' `constructor`, read off the receivers in `src`.
fn species_ctor(m: &mut Model, src: NodeId) -> NodeId {
    let k = m.atom("constructor");
    let cn = m.node_l("array-species-constructor");
    m.cons(
        src,
        Cons::Load {
            key: Key::Named(k),
            dst: cn,
        },
    );
    cn
}

/// Template `tm`'s species node takes constructor node `cn` and its
/// `@@species`. Only this links out of a constructor node, so an edge
/// already there means the link is made (the same load twice adds nothing).
/// True when the species node is made here.
fn species_link(m: &mut Model, tm: TmplId, cn: NodeId) -> bool {
    let (sc, made) = match m.tmpls[tm as usize].species {
        Some(n) => (n, false),
        None => {
            let n = m.node_l("array-species");
            m.tmpls[tm as usize].species = Some(n);
            (n, true)
        }
    };
    let node = &m.nodes[cn as usize];
    let linked = match &node.succ_set {
        Some(s) => s.contains(&sc),
        None => node.succ.contains(&sc),
    };
    if linked {
        return made;
    }
    m.edge(cn, sc);
    let sp = m.atom("@@__perry_wk_species");
    m.cons(
        cn,
        Cons::Load {
            key: Key::Named(sp),
            dst: sc,
        },
    );
    made
}

/// `out` (a call's array) is made from receiver `t` with ArraySpeciesCreate
/// (`array_species`). What `t.constructor` reads depends on `t` alone: one
/// constructor node per receiver token, made on first use, linked to each
/// call's template. `args`: what the construct passes (`species_construct`).
pub(super) fn species_from(
    m: &mut Model,
    out: Tok,
    t: Tok,
    call: CallId,
    args: Option<Vec<NodeId>>,
) {
    let tm = m.tmpl_of(out).expect("site template");
    let cn = match m.species_ctor.get(&t) {
        Some(&n) => n,
        None => {
            let src = m.node_l("array-species-receiver");
            m.add_tok(src, t);
            let cn = species_ctor(m, src);
            m.species_ctor.insert(t, cn);
            cn
        }
    };
    if species_link(m, tm, cn) {
        let sc = m.tmpls[tm as usize].species.expect("species node");
        species_construct(m, out, sc, call, args);
    }
}

/// What iterating `t` yields: each index below the length, `undefined` at
/// a hole (`Model::hole`). It depends on `t` alone: one node per token,
/// made by the first call that iterates `t`; each call reads it through
/// its own edge.
fn arr_iterated(m: &mut Model, t: Tok) -> NodeId {
    if let Some(&n) = m.arr_iterated.get(&t) {
        return n;
    }
    let n = m.node_l("arr-iterated");
    m.arr_iterated.insert(t, n);
    let elems = m.array_like_elems(t);
    m.edge(elems, n);
    if m.is_arr(t) {
        let h = m.hole(t);
        m.edge(h, n);
    }
    n
}

/// `Array.prototype.<name>` run with `this` = object `t`, an array or not
/// (`native_receiver`): `array_method`, and for an object that is no array
/// what the method does with it beyond an array's elements. ECMA-262 23.1.3:
/// the method touches `this` only through Get, Set, HasProperty,
/// DeletePropertyOrThrow and CreateDataPropertyOrThrow, under `length` and
/// the indices, any of which may be an accessor, own or inherited. Each is
/// the program's own operation on a node holding `t` (`non_array_this`), so
/// accessors, setters and the chain are the solver's ordinary ones. Its
/// indices are [[Get]]s under a number: its own fields a number key names
/// (`num_fields`: numeric names too, `{ 0: v }`) and past them its chain
/// (`plain_key`: program prototypes' numeric fields; an intrinsic
/// prototype refuses index adds), all of them its elements here; an
/// accessor under a numeric name runs through `array_method`'s
/// `native_index_access`. `concat` makes it one element unless it is
/// spreadable (IsConcatSpreadable: its `@@isConcatSpreadable`, whose
/// elements the call already takes).
pub(super) fn array_method_on(m: &mut Model, t: Tok, name: &str, call: CallId) {
    if !m.is_arr(t) {
        non_array_this(m, t, name, call);
    }
    array_method(m, t, Some(name), call);
    if name == "concat" && !m.is_arr(t) {
        let out = site_tmpl(m, call, "Array");
        let ofa = m.field_any(out);
        m.add_tok(ofa, t);
    }
}

/// What `Array.prototype.<name>` does to a receiver `t` that is no array
/// beyond its indices, each as the program's own operation on `t`:
/// LengthOfArrayLike (Get `length`, then ToLength: ToPrimitive of what it
/// read), Set `length` (the methods that store it), DeletePropertyOrThrow
/// of an index (the program's `delete o[i]`: E7), `toString`'s Invoke of
/// `join`, `concat`'s Get of `@@isConcatSpreadable`. HasProperty runs
/// program code only as a Proxy's `has` trap, and a Proxy is ⊤.
///
/// Everything but `toString`'s `join` call reads `t` and `name` only, never
/// the call: it is made once per (receiver, method) (`array_like_model`,
/// `Model::array_like_this`) and serves every call site that applies the
/// method to `t`. The same constraints on the same nodes once instead of
/// once per site: the same facts.
fn non_array_this(m: &mut Model, t: Tok, name: &str, call: CallId) {
    let a = m.atom(name);
    let recv = match m.array_like_this.get(&(t, a)) {
        Some(&r) => r,
        None => {
            let r = array_like_model(m, t, name);
            m.array_like_this.insert((t, a), r);
            r
        }
    };
    if name == "toString" {
        let ja = m.atom("join");
        let jc = recv_call(
            m,
            call,
            t,
            ja,
            ThisArg::Tok(t),
            0,
            recv,
            move |m, tg, jc| {
                let f = m.node_l("array-like-join");
                m.cons(
                    tg,
                    Cons::Load {
                        key: Key::Named(ja),
                        dst: f,
                    },
                );
                m.tostring_join_calls.insert(jc);
                m.cons(f, Cons::Call { call: jc });
            },
        );
        let r = m.calls[jc as usize].ret;
        let ret = m.calls[call as usize].ret;
        m.edge(r, ret);
    }
}

/// The call-free part of `non_array_this` for (`t`, `name`): the index
/// reads (`num_fields` into the any-field, the plain-key chain read), the
/// receiver node and what the method does to it. Returns the receiver node.
fn array_like_model(m: &mut Model, t: Tok, name: &str) -> NodeId {
    if m.elems_in_any(t) {
        let own = m.num_fields(t);
        let elems = m.field_any(t);
        m.edge(own, elems);
        m.plain_key(t, ChainAct::Load(elems, m.thrown));
    } else {
        // Rule W10-IDX: the index reads go to their own node, never the
        // any-key field a named read of `t` reads (`array_like_elems`).
        m.array_like_elems(t);
    }
    let recv = m.node_l("array-like-this");
    m.add_tok(recv, t);
    let length = Key::Named(m.atom("length"));
    let len = m.node_l("array-like-length");
    m.cons(
        recv,
        Cons::Load {
            key: length,
            dst: len,
        },
    );
    to_prim(m, len, "array-like length (ToLength)");
    if matches!(name, "push" | "pop" | "shift" | "unshift" | "splice") {
        let num = m.node_l("array-like-new-length");
        m.add_prim(num, prim::NUM);
        let site = m.anon_store_site();
        m.cons(
            recv,
            Cons::Store {
                key: length,
                src: num,
                site,
                region: m.thrown,
            },
        );
    }
    if matches!(
        name,
        "pop" | "shift" | "splice" | "unshift" | "reverse" | "copyWithin" | "sort"
    ) {
        let reason = m.reason("E7 delete of an index by an Array.prototype method");
        m.cons(
            recv,
            Cons::Hard {
                kind: Hard::E7Delete,
                reason,
            },
        );
        // DeletePropertyOrThrow(O, ToString(index)): an index String.
        let idx = m.node_l("array-method-delete-key");
        m.add_prim(idx, prim::STR);
        m.cons(recv, Cons::DeleteIdx { idx, reason });
    }
    if name == "concat" {
        let k = Key::Named(m.atom(&format!("{WK_PREFIX}isConcatSpreadable")));
        let v = m.node_l("array-like-spreadable");
        m.cons(recv, Cons::Load { key: k, dst: v });
    }
    recv
}

pub(super) fn array_method(m: &mut Model, t: Tok, name: Option<&str>, call: CallId) {
    // A key that names no method of the array's intrinsic chain
    // (`Array.prototype`, then `Object.prototype`) has no builtin callee:
    // the lookup (7.3.2 GetMethod, 7.3.14 Call) finds a program-written
    // function, which the chain read runs (`own_method_inner`), or nothing.
    // A protocol that probes such a key (`[inspect.custom]`, `toJSON` on a
    // plain Array) then calls nothing; a source call throws. Neither runs
    // a builtin on the receiver.
    if name.is_some_and(|n| !matches!(members::member(Family::Array, n), Some(Mem::Fn))) {
        return;
    }
    // I32 at rest (PR B): a builtin method touches the elements undecoded,
    // but the fused fill of an at-rest birth (`rest_elems`) and the negative
    // control `restelem`.
    if !m.rest_elem_sabotage && !crate::rest_elems::fused_fill(m, call) {
        m.rest_used(t);
    }
    // DEADFN15 C1, C2: a rest array keeps its front for one `shift()`
    // site in its function's own body outside any loop (one run per
    // activation), the only method call that writes it.
    if m.is_rest_arr(t) && !crate::const_arrays::method_reads_only(name) {
        let site = m.calls[call as usize].site;
        let own = name == Some("shift")
            && m.rest_owner_of(t)
                .is_some_and(|f| m.call_place.get(&site) == Some(&(f, 0)));
        if !own || *m.rest_front_site.entry(t).or_insert(site) != site {
            m.rest_front_widen(t);
        }
    }
    if let Some(name) = name {
        if matches!(members::member(Family::Array, name), Some(Mem::Fn)) {
            let owner = if matches!(members::member(Family::Object, name), Some(Mem::Fn)) {
                "Object"
            } else {
                "Array"
            };
            m.diagnostic_builtin(call, |_| format!("{owner}.prototype.{name}"));
        }
    }

    // A method that may move the receiver's length (`solve::arr_len`);
    // these never do.
    let keeps_length = matches!(
        name,
        Some(
            WK_ITERATOR
                | "next"
                | "return"
                | "throw"
                | "at"
                | "indexOf"
                | "lastIndexOf"
                | "includes"
                | "join"
                | "toString"
                | "toLocaleString"
                | "slice"
                | "concat"
                | "map"
                | "filter"
                | "forEach"
                | "every"
                | "some"
                | "find"
                | "findIndex"
                | "findLast"
                | "findLastIndex"
                | "reduce"
                | "reduceRight"
                | "flat"
                | "flatMap"
                | "keys"
                | "values"
                | "entries"
                | "fill"
                | "copyWithin"
                | "reverse"
                | "sort"
                | "toReversed"
                | "toSorted"
                | "toSpliced"
                | "with"
        )
    );
    if !crate::const_arrays::method_reads_only(name) {
        m.arr_written(t);
    }
    if !keeps_length {
        // `push` included: it is no `keeps_length` name (`held_lengths`).
        m.len_event(t, call, true);
    }
    if name == Some("push") {
        m.arr_len_append(t);
    } else if !keeps_length {
        if !(m.arr_front_sabotage && name == Some("shift")) {
            m.arr_len_top(t);
        }
    } else if matches!(name, Some("reverse" | "copyWithin")) {
        m.arr_len_permuted(t);
    }
    let c = m.calls[call as usize].clone();
    // Rule W10-IDX: what the method reads at the receiver's indices
    // (`elems`) and what it writes there (`put`): one node, the any-key
    // field, for an Array (`elems_in_any`); on any other receiver the
    // index reads and the program's [[Set]] under an index key, so no
    // write reaches a name that is no index.
    let elems = m.array_like_elems(t);
    let put = m.array_like_put(t);
    if put != elems
        && matches!(
            name,
            Some("copyWithin" | "reverse" | "sort" | "splice" | "shift" | "unshift")
        )
    {
        // The method moves values between indices (Set(O, to, Get(O, from))).
        m.edge(elems, put);
    }
    // Every method here reads or writes the receiver's indices through its
    // [[Get]] and [[Set]] (ECMA-262 23.1.3), hand-modeled or declared: the
    // program's accessors under those keys run.
    m.native_index_access(t, elems);
    let num = m.node_l("num");
    m.add_prim(num, prim::NUM);
    let recv = m.node_l("arr-recv");
    m.add_tok(recv, t);
    if crate::rest_elems::fused_fill(m, call) {
        // I32 at rest: the fused fill's own receiver relay (`rest_elems`).
        m.rest_fill_relays.push(recv);
    }
    let this_arg = |m: &mut Model, i: usize| match c.arg(i) {
        Some(&n) => ThisArg::Node(maybe_absent(m, &c, n)),
        None => ThisArg::Undef,
    };
    // The index operands each method's own algorithm converts with
    // ToIntegerOrInfinity (7.1.5: ToNumber, so an object's `@@toPrimitive`,
    // `valueOf` or `toString` runs): `at` (23.1.3.1) its index; `flat`
    // (23.1.3.13) its depth; `slice` (23.1.3.28), `splice` (23.1.3.31) and
    // `toSpliced` (23.1.3.35) start and end / deleteCount; `copyWithin`
    // (23.1.3.4) target, start and end; `with` (23.1.3.39) its index;
    // `lastIndexOf` (23.1.3.20) fromIndex. The other operands (items,
    // values, the searched element) are not converted. A spread may place
    // any argument at an index position.
    let index_operands: &[usize] = match name {
        Some("at" | "flat" | "with") => &[0],
        Some("slice" | "splice" | "toSpliced") => &[0, 1],
        Some("copyWithin") => &[0, 1, 2],
        Some("lastIndexOf") => &[1],
        _ => &[],
    };
    if !index_operands.is_empty() {
        let spread = c.spread.iter().copied();
        let at = index_operands.iter().filter_map(|&i| c.arg(i).copied());
        for a in at.chain(spread) {
            to_prim(m, a, "array index operand ToIntegerOrInfinity");
        }
    }
    match name {
        // `[Symbol.iterator]()`: a fresh iterator over the elements.
        Some(WK_ITERATOR) => {
            let iterated = arr_iterated(m, t);
            let it = iter_over(m, call, members::ARRAY_ITERATOR, iterated);
            ret_tok(m, call, it);
        }
        // Any other computed-key method: one that returns the receiver, or
        // one that makes an array through its `constructor` (`splice`, `map`
        // ...). A runtime protocol's call (`Model::protocol_calls`) is made
        // per touched value and its result goes back to the runtime only:
        // an array made there holds the receiver's elements, which the
        // touch of the receiver already reaches, so the receiver stands
        // for it (an array per such call would be touched in turn, without
        // end).
        None => {
            ret_tok(m, call, t);
            if m.protocol_calls.contains(&call) {
                return;
            }
            let out = site_tmpl(m, call, "Array");
            let ofa = m.field_any(out);
            m.edge(elems, ofa);
            species_from(m, out, t, call, None);
            ret_tok(m, call, out);
        }
        // Arrays and strings are iterables, not iterators: no `next`,
        // `return` or `throw` (a call throws; `Gen::iterate` tries `next`
        // on every iterable).
        Some("next" | "return" | "throw") => {}
        // A spread argument supplies its elements, never a member a
        // computed key could name.
        Some("unshift") => {
            for &a in &c.args {
                m.edge(a, put);
            }
            let key = m.elem_key();
            for &s in &c.spread {
                m.cons(s, Cons::Load { key, dst: put });
            }
            ret_prim(m, call, prim::NUM);
        }
        Some("pop" | "shift" | "at") => {
            if name == Some("shift") && m.is_rest_arr(t) && !m.rest_front_open.contains(&t) {
                let f = m.rest_front(t);
                m.edge(f, c.ret);
                m.rest_front_reads.entry(t).or_default().push(c.ret);
            } else {
                m.edge(elems, c.ret);
            }
            ret_prim(m, call, prim::UNDEF);
        }
        // The removed elements, in an array made through the receiver's
        // `constructor`.
        Some("splice") => {
            for &a in c.args_from(2).iter() {
                m.edge(a, put);
            }
            let out = site_tmpl(m, call, "Array");
            let ofa = m.field_any(out);
            m.edge(elems, ofa);
            species_from(m, out, t, call, None);
            ret_tok(m, call, out);
        }
        // In place: the receiver itself.
        Some("copyWithin") => ret_tok(m, call, t),
        // A new array, born at this call site, holding the receiver's
        // elements and what the call adds. It is not the receiver: a write
        // into the copy never reaches the source (`args.slice()` then
        // `copy[i] = v`).
        Some("slice" | "concat" | "toReversed" | "flat" | "with" | "toSpliced") => {
            // `slice` keeps exactly the receiver's holes (it skips an absent
            // index, ECMA-262 23.1.3.28 step 15.c); `toReversed`, `with` and
            // `toSpliced` write every index, reading a hole as `undefined`.
            // An array-like receiver may lack any index, and `concat` and
            // `flat` keep the general birth.
            let dense =
                matches!(name, Some("slice" | "toReversed" | "with" | "toSpliced")) && m.is_arr(t);
            // `slice` of an Array bears a plain Array (`site_slice_arr`).
            let plain_copy = name == Some("slice") && m.slice_births && dense;
            let out = if plain_copy {
                site_slice_arr(m, call)
            } else if dense {
                site_dense_arr(m, call)
            } else {
                site_tmpl(m, call, "Array")
            };
            if dense {
                let source_holes = m.hole(t);
                if name == Some("slice") {
                    let out_holes = m.hole(out);
                    m.edge(source_holes, out_holes);
                } else {
                    let out_elems = m.field_any(out);
                    m.edge(source_holes, out_elems);
                }
            }
            if matches!(name, Some("slice" | "concat" | "flat")) {
                species_from(m, out, t, call, None);
            }
            let ofa = m.field_any(out);
            m.edge(elems, ofa);
            let added: &[NodeId] = match name {
                // Array arguments contribute their elements, others themselves.
                Some("concat") => &c.args,
                Some("with") => c.args_from(1),
                Some("toSpliced") => c.args_from(2),
                _ => &[],
            };
            for &a in added {
                m.edge(a, ofa);
                if name == Some("concat") {
                    // An array operand gives its elements (`Get(E, ToString(k))`),
                    // never a method an any-key read could name.
                    let key = m.elem_key();
                    m.cons(a, Cons::Load { key, dst: ofa });
                }
            }
            if name == Some("flat") {
                // FlattenIntoArray (ECMA-262 23.1.3.13.1): an element that
                // IsArray gives `Get(element, ToString(k))` for its indices,
                // never a member of its chain; another element is itself.
                let key = m.elem_key();
                m.cons(elems, Cons::Load { key, dst: ofa });
            }
            ret_tok(m, call, out);
        }
        // toSorted has no interpreted declaration; its comparator's result
        // is converted (ToNumber).
        Some("toSorted") => {
            if let Some(&cb) = c.arg(0) {
                let r = cb_call(m, call, cb, ThisArg::Undef, vec![elems, elems]);
                let why = m.reason("sort comparator result");
                m.cons(
                    r,
                    Cons::Implicit {
                        reason: why,
                        proto: Protocol::ToPrimitive,
                        region: m.thrown,
                    },
                );
            }
            let out = site_tmpl(m, call, "Array");
            let ofa = m.field_any(out);
            m.edge(elems, ofa);
            ret_tok(m, call, out);
        }
        // `forEach` is declared, kept here: its declaration passes the
        // callback a Map/Set receiver's key as the second argument
        // (`prim(num) | elems(this)`), an array's is a number. `map` and
        // `filter` run their declarations (`species(this, ...)`).
        Some("forEach" | "findIndex" | "findLast" | "findLastIndex" | "flatMap") => {
            let Some(&cb) = c.arg(0) else {
                return;
            };
            let this = this_arg(m, 1);
            let r = cb_call(m, call, cb, this, vec![elems, num, recv]);
            match name {
                Some("flatMap") => {
                    let out = site_tmpl(m, call, "Array");
                    species_from(m, out, t, call, None);
                    let ofa = m.field_any(out);
                    m.edge(r, ofa);
                    // FlattenIntoArray at depth 1 (23.1.3.12 step 3): the
                    // indices of a returned array, as for `flat`.
                    let key = m.elem_key();
                    m.cons(r, Cons::Load { key, dst: ofa });
                    ret_tok(m, call, out);
                }
                Some("findLast") => {
                    m.edge(elems, c.ret);
                    ret_prim(m, call, prim::UNDEF);
                }
                Some("forEach") => ret_prim(m, call, prim::UNDEF),
                _ => ret_prim(m, call, prim::NUM),
            }
        }
        Some("reduce" | "reduceRight") => {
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
            let r = cb_call(m, call, cb, ThisArg::Undef, vec![acc, elems, num, recv]);
            m.edge(r, acc);
            m.edge(acc, c.ret);
        }
        Some("lastIndexOf" | "findIndexOf") => {
            ret_prim(m, call, prim::NUM | prim::BOOL);
        }
        // Each element's own `toLocaleString(locales, options)` is invoked
        // (ECMA-402 19.5.1), its result made a string; a hole or a nullish
        // element is skipped.
        Some("toLocaleString") => {
            let a = m.atom("toLocaleString");
            let nested = recv_call(
                m,
                call,
                t,
                a,
                ThisArg::Node(elems),
                2,
                elems,
                move |m, tg, nested| {
                    m.cons(
                        tg,
                        Cons::MCall {
                            key: Key::Named(a),
                            call: nested,
                        },
                    );
                    let r = m.calls[nested as usize].ret;
                    let why = m.reason("array join (locale element ToString)");
                    m.cons(
                        r,
                        Cons::Implicit {
                            reason: why,
                            proto: Protocol::ToPrimitive,
                            region: m.thrown,
                        },
                    );
                },
            );
            let params = m.calls[nested as usize].args.clone();
            for (&x, p) in c.args.iter().zip(params) {
                m.edge(x, p);
            }
            ret_prim(m, call, prim::STR);
        }
        Some("toString") => {
            let why = m.reason("array join (element ToString)");
            m.cons(
                elems,
                Cons::Implicit {
                    reason: why,
                    proto: Protocol::ToPrimitive,
                    region: m.thrown,
                },
            );
            implicit_args(m, call, "join separator", Protocol::ToPrimitive);
            ret_prim(m, call, prim::STR);
        }
        Some("keys") => {
            let it = iter_over(m, call, members::ARRAY_ITERATOR, num);
            ret_tok(m, call, it);
        }
        Some("values") => {
            let iterated = arr_iterated(m, t);
            let it = iter_over(m, call, members::ARRAY_ITERATOR, iterated);
            ret_tok(m, call, it);
        }
        Some("entries") => {
            let iterated = arr_iterated(m, t);
            let pairs = entry_pairs(m, call, None, iterated);
            let it = iter_over(m, call, members::ARRAY_ITERATOR, pairs);
            ret_tok(m, call, it);
        }
        Some("hasOwnProperty") => ret_prim(m, call, prim::BOOL),
        // A method the runtime declares the effects of (and no arm above
        // models): its declaration runs (`effects::run_native`). A name
        // `Array.prototype` does not define is no method of the array:
        // `Object.prototype`'s run through the chain, any other is absent
        // (`split`, `valueOf` through ToPrimitive, a class's method name on
        // a value that may also be an array).
        Some(n) => match effects::declared(Family::Array, n) {
            Some(e) => effects::run_native(m, e, t, call),
            None => undescribed_method(
                m,
                Family::Array,
                t,
                n,
                call,
                &format!("argument of unmodeled array method {n}"),
            ),
        },
    }
}

pub(super) fn bobj_method(m: &mut Model, t: Tok, what: &str, name: Option<&str>, call: CallId) {
    let born = members::realm_born(what);
    if let Some(name) = name {
        let callable = match born {
            Some(b) => matches!(
                members::realm_chain_find(b, name),
                members::RealmFind::Own(p, _) if matches!(p.value, perry_hir::realm_manifest::RealmOwnValue::Reference(_))
            ),
            None => matches!(
                members::member(members::bobj_family(what), name),
                Some(Mem::Fn)
            ),
        };
        if callable {
            m.diagnostic_builtin(call, |_| format!("{what}.prototype.{name}"));
        }
    }

    let c = m.calls[call as usize].clone();
    let elems = m.field_any(t);
    // The four collection kinds share one model of their contents; a
    // member no arm models is looked up on the kind's own chain.
    let (kind, fam) = (what, members::bobj_family(what));
    // A Buffer's method `Buffer.prototype` does not own is its typed
    // array chain's.
    let buffer_owns = |m: &Model, n: &str| {
        m.declarations
            .named("Buffer.prototype", m)
            .is_some_and(|h| m.declarations.property(h, n, m).is_some())
    };
    let what = match fam {
        Family::Collection => "Collection",
        Family::Iterator => "Iterator",
        _ if what == "Buffer" && !name.is_some_and(|n| buffer_owns(m, n)) => "TypedArray",
        _ => what,
    };
    match (what, name) {
        // W-HOST (LADDER18): the host Worker's own methods
        // (`worker_method`).
        ("Worker", Some(n)) if worker_method(m, t, n, call) => {}
        // A member neither the Worker nor `Worker.prototype` owns is its
        // declared chain's (`EventEmitter.prototype`, `Object.prototype`) or
        // absent: `then`, read by a resolve function (27.2.1.3.2), is absent.
        ("Worker", Some(n)) if members::worker_inherited(n).is_some() => {
            let p = members::worker_inherited(n).expect("inherited");
            realm_born_method(m, t, p, n, call, &format!("argument of Worker.{n}"))
        }
        // An object a realm declaration made (`fresh(P)`) has `P` as its
        // [[Prototype]]: the method is the member of `P`'s declared chain,
        // or absent (`realm_born_method`).
        (_, Some(n)) if born.is_some() => {
            let why = format!("argument of {kind}.{n}");
            realm_born_method(m, t, born.expect("born"), n, call, &why)
        }
        // A method the realm declares on the prototype of an object a
        // declaration made (`AbortController.prototype.abort`): its
        // declaration runs.
        (w, Some(n)) if w.ends_with(".prototype") && effects::declared_at(w, n).is_some() => {
            let e = effects::declared_at(w, n).expect("declared");
            effects::run_native(m, e, t, call);
        }
        ("Iterator", _) => iterator_method(m, t, name, call),

        // Iterables or plain results, not iterators: no `next`/`return`/
        // `throw` (a call throws).
        (
            "Collection" | "TypedArray" | "Buffer" | "Promise" | "Error" | "IterResult"
            | "DataView" | "ArrayBuffer" | "SharedArrayBuffer",
            Some("next" | "return" | "throw"),
        ) => {}
        ("Collection", Some(WK_ITERATOR)) => {
            // `[Symbol.iterator]()`: Map entries or Set values. Map.prototype
            // [@@iterator] is Map.prototype.entries (ECMA-262 24.1.3.12): its
            // iterator yields CreateArrayFromList(« key, value ») only
            // (24.1.5.1), never a key or a value itself; Set.prototype
            // [@@iterator] is values (24.2.3.11): the elements.
            let vals = match m.keyed_collection(t) {
                true => {
                    let (keys, vals) = (m.map_keys(t), m.map_vals(t));
                    entry_pairs(m, call, Some(keys), vals)
                }
                false => {
                    let pairs = entry_pairs(m, call, Some(elems), elems);
                    let vals = m.node_l("coll-iter");
                    m.edge(elems, vals);
                    m.edge(pairs, vals);
                    vals
                }
            };
            let it = iter_over(m, call, members::collection_iterator(kind), vals);
            ret_tok(m, call, it);
        }
        (_, None) => ret_tok(m, call, t),
        ("Collection", Some("set" | "add")) => {
            // The key is compared by SameValueZero (identity for objects).
            if let Some(&k) = c.arg(0) {
                m.identity(k, IdentityRoute::Collection);
            }
            for &a in &c.args {
                m.edge(a, elems);
            }
            if matches!(kind, "Map" | "WeakMap") && name == Some("set") {
                m.map_set(t, &c.args, !c.spread.is_empty());
            }
            ret_tok(m, call, t);
        }
        ("Collection", Some("get")) => {
            if let Some(&k) = c.arg(0) {
                m.identity(k, IdentityRoute::Collection);
            }
            // A Map's or WeakMap's values, not its keys (24.1.3.6, 24.3.3.3;
            // `solve/map_vals.rs`).
            let vals = match kind {
                "Map" | "WeakMap" => m.map_vals(t),
                _ => elems,
            };
            m.edge(vals, c.ret);
            ret_prim(m, call, prim::UNDEF);
        }
        ("Collection", Some("has" | "delete")) => {
            if let Some(&k) = c.arg(0) {
                m.identity(k, IdentityRoute::Collection);
            }
            ret_prim(m, call, prim::BOOL)
        }
        ("Collection", Some("clear")) => ret_prim(m, call, prim::UNDEF),
        ("Collection", Some(n @ ("keys" | "values"))) => {
            // Map.prototype.values (24.1.3.11) iterates the entries' values
            // only; a Set's values are its elements (24.2.3.10).
            let vals = match (kind, n) {
                ("Map", "values") => m.map_vals(t),
                _ => elems,
            };
            let it = iter_over(m, call, members::collection_iterator(kind), vals);
            ret_tok(m, call, it);
        }
        ("Collection", Some("entries")) => {
            let pairs = match m.keyed_collection(t) {
                true => {
                    let (keys, vals) = (m.map_keys(t), m.map_vals(t));
                    entry_pairs(m, call, Some(keys), vals)
                }
                false => entry_pairs(m, call, Some(elems), elems),
            };
            let it = iter_over(m, call, members::collection_iterator(kind), pairs);
            ret_tok(m, call, it);
        }
        ("Collection", Some("forEach")) => {
            if let Some(&cb) = c.arg(0) {
                let recv = m.node_l("coll");
                m.add_tok(recv, t);
                let this = match c.arg(1) {
                    Some(&n) => ThisArg::Node(maybe_absent(m, &c, n)),
                    None => ThisArg::Undef,
                };
                // Map.prototype.forEach (24.1.3.5) calls back with (value,
                // key, map); a Set's value is its key (24.2.3.6).
                let first = match kind {
                    "Map" => m.map_vals(t),
                    _ => elems,
                };
                let _ = cb_call(m, call, cb, this, vec![first, elems, recv]);
            }
            ret_prim(m, call, prim::UNDEF);
        }
        ("Promise", Some("then" | "catch" | "finally")) => {
            let v = promise_value(m, t);
            let out = site_tmpl(m, call, "Promise");
            let ov = promise_value(m, out);
            let exec = capability_executor(m, call, ov, name == Some("finally"));
            promise_species(m, t, call, exec);
            let thrown = m.thrown;
            // R-JOBTHROW (27.2.5.4, 27.2.2.1 NewPromiseReactionJob): the
            // rejection handler reads this promise's reason (and `thrown`,
            // the rejections no promise holds); a handler's abrupt
            // completion rejects the derived promise `out`.
            let tr = super::promise_reason(m, t);
            let or = super::promise_reason(m, out);
            let (on_ok, on_err) = match name {
                Some("then") => (c.arg(0).copied(), c.arg(1).copied()),
                Some("catch") => (None, c.arg(0).copied()),
                _ => (c.arg(0).copied(), c.arg(0).copied()),
            };
            if let Some(f) = on_ok {
                let arg = if name == Some("finally") {
                    let u = m.node_l("undef");
                    m.add_prim(u, prim::UNDEF);
                    u
                } else {
                    v
                };
                let r = cb_call_in(m, call, f, ThisArg::Undef, vec![arg], or);
                if name != Some("finally") {
                    super::adopt_r(m, call, r, ov, or);
                } else {
                    // thenFinally / catchFinally (27.2.5.3.1-2): a rejected
                    // result of the handler rejects the derived promise.
                    let ra = super::promise_reason_atom(m);
                    m.cons(
                        r,
                        Cons::Load {
                            key: Key::Named(ra),
                            dst: or,
                        },
                    );
                }
            }
            if let Some(f) = on_err {
                let ej = m.node_l("rejection");
                m.edge(thrown, ej);
                m.edge(tr, ej);
                let r = cb_call_in(m, call, f, ThisArg::Undef, vec![ej], or);
                if name != Some("finally") {
                    super::adopt_r(m, call, r, ov, or);
                }
            }
            if name == Some("finally") || on_ok.is_none() || !c.spread.is_empty() {
                m.edge(v, ov);
            }
            if name == Some("finally") || on_err.is_none() || !c.spread.is_empty() {
                m.edge(tr, or);
            }
            ret_tok(m, call, out);
        }
        ("Error", Some("toString")) => super::error_to_string(m, t, call),
        // ECMA-262 21.4.4: getters inspect [[DateValue]], never the
        // operands. The known Date token and intrinsic_miss in own_method
        // guard this rule; a written method also takes the opaque path.
        (
            "Date",
            Some(
                "getTime" | "getDate" | "getDay" | "getFullYear" | "getYear" | "getMonth"
                | "getHours" | "getMinutes" | "getSeconds" | "getMilliseconds" | "getUTCDate"
                | "getUTCDay" | "getUTCFullYear" | "getUTCMonth" | "getUTCHours" | "getUTCMinutes"
                | "getUTCSeconds" | "getUTCMilliseconds" | "getTimezoneOffset" | "valueOf",
            ),
        ) if c.spread.is_empty() => ret_prim(m, call, prim::NUM),
        (
            "Date",
            Some(
                "toString" | "toDateString" | "toTimeString" | "toUTCString" | "toGMTString"
                | "toISOString",
            ),
        ) if c.spread.is_empty() => ret_prim(m, call, prim::STR),
        (
            "Date",
            Some(
                n @ ("setTime" | "setDate" | "setFullYear" | "setYear" | "setMonth" | "setHours"
                | "setMinutes" | "setSeconds" | "setMilliseconds" | "setUTCDate"
                | "setUTCFullYear" | "setUTCMonth" | "setUTCHours" | "setUTCMinutes"
                | "setUTCSeconds" | "setUTCMilliseconds"),
            ),
        ) if c.spread.is_empty() => {
            // Each supplied component is ToNumber'd. The setter retains
            // only the clipped numeric time and returns a Number.
            let count = match n {
                "setFullYear" | "setUTCFullYear" | "setMinutes" | "setUTCMinutes" => 3,
                "setMonth" | "setUTCMonth" | "setSeconds" | "setUTCSeconds" => 2,
                "setHours" | "setUTCHours" => 4,
                _ => 1,
            };
            for &a in c.args.iter().take(count) {
                string_methods::to_prim(m, a, "Date setter ToNumber");
            }
            ret_prim(m, call, prim::NUM);
        }
        ("Date", Some("toJSON")) if c.spread.is_empty() => {
            // 21.4.4.37: ToPrimitive(this, number), then Invoke(this,
            // "toISOString"). Its arbitrary result is returned verbatim;
            // a nonfinite primitive time instead returns null.
            let recv = m.node_l("date");
            m.add_tok(recv, t);
            string_methods::to_prim(m, recv, "Date toJSON time");
            let a = m.atom("toISOString");
            let nested = m.calls.len() as CallId;
            let _nested = m.chain_call(
                call,
                0,
                recv,
                CallSite {
                    first_arg_fixed: false,
                    spread_pos: None,
                    this: ThisArg::Node(recv),
                    args: vec![],
                    spread: vec![],
                    ret: c.ret,
                    site: nested,
                    region: m.calls[call as usize].region,
                },
                move |m, tg, nested| {
                    m.cons(
                        tg,
                        Cons::MCall {
                            key: Key::Named(a),
                            call: nested,
                        },
                    )
                },
            );
            ret_prim(m, call, prim::NULL);
        }

        // WHATWG URL: serialization reads internal slots; arguments are
        // ignored. URLSearchParams' inputs alone undergo USVString.
        ("URL", Some("toString" | "toJSON")) if c.spread.is_empty() => ret_prim(m, call, prim::STR),
        ("URLSearchParams", Some(n @ ("get" | "getAll" | "has" | "delete" | "set" | "append")))
            if c.spread.is_empty() =>
        {
            let count = if matches!(n, "get" | "getAll") { 1 } else { 2 };
            for &a in c.args.iter().take(count) {
                string_methods::to_prim(m, a, "URLSearchParams USVString operand");
            }
            match n {
                "get" => ret_prim(m, call, prim::STR | prim::NULL),
                "has" => ret_prim(m, call, prim::BOOL),
                "getAll" => {
                    let out = site_tmpl(m, call, "Array");
                    let fa = m.field_any(out);
                    m.add_prim(fa, prim::STR);
                    ret_tok(m, call, out);
                }
                _ => ret_prim(m, call, prim::UNDEF),
            }
        }
        ("URLSearchParams", Some("toString")) if c.spread.is_empty() => {
            ret_prim(m, call, prim::STR)
        }
        ("URLSearchParams", Some("sort")) if c.spread.is_empty() => ret_prim(m, call, prim::UNDEF),
        ("URLSearchParams", Some("forEach")) if c.spread.is_empty() => {
            if let Some(&cb) = c.arg(0) {
                let recv = m.node_l("params");
                m.add_tok(recv, t);
                let text = m.node_l("param-string");
                m.add_prim(text, prim::STR);
                let this = c
                    .args
                    .get(1)
                    .copied()
                    .map(ThisArg::Node)
                    .unwrap_or(ThisArg::Undef);
                let _ = cb_call(m, call, cb, this, vec![text, text, recv]);
            }
            ret_prim(m, call, prim::UNDEF);
        }
        (
            "URLSearchParams",
            Some(n @ ("keys" | "values" | "entries" | "@@__perry_wk_iterator")),
        ) if c.spread.is_empty() => {
            let text = m.node_l("param-string");
            m.add_prim(text, prim::STR);
            let vals = if matches!(n, "entries" | "@@__perry_wk_iterator") {
                entry_pairs(m, call, Some(text), text)
            } else {
                text
            };
            let it = iter_over(m, call, members::ANY_ITERATOR, vals);
            ret_tok(m, call, it);
        }
        // Encoding: input ToString for encode/encodeInto, but decode's
        // BufferSource/destination Uint8Array are validated via internal
        // slots, with no JS property reads or identity handout.
        ("TextCodec", Some("encode" | "encodeInto")) if c.spread.is_empty() => {
            if let Some(&src) = c.arg(0) {
                string_methods::to_prim(m, src, "TextEncoder source USVString");
            }
            if name == Some("encode") {
                let out = site_tmpl(m, call, "TypedArray");
                let fa = m.field_any(out);
                m.add_prim(fa, prim::NUM);
                ret_tok(m, call, out);
            } else {
                let out = site_tmpl(m, call, "Object()");
                for key in ["read", "written"] {
                    let a = m.atom(key);
                    let f = m.field(out, a);
                    m.add_prim(f, prim::NUM);
                }
                ret_tok(m, call, out);
            }
        }
        ("TextCodec", Some("decode")) if c.spread.is_empty() => {
            if let Some(&options) = c.arg(1) {
                string_methods::read_only(m, options, "stream");
            } // ToBoolean, no hooks.
            ret_prim(m, call, prim::STR);
        }
        // Node Timeout handles: no argument is consumed, callbacks/args
        // remain in the original registration; ref/refresh return this.
        ("Timer", Some("ref" | "unref" | "refresh" | "close")) if c.spread.is_empty() => {
            ret_tok(m, call, t)
        }
        ("Timer", Some("hasRef")) if c.spread.is_empty() => ret_prim(m, call, prim::BOOL),
        ("Timer", Some("@@__perry_wk_toPrimitive")) if c.spread.is_empty() => {
            ret_prim(m, call, prim::NUM)
        }
        ("Timer", Some("@@__perry_wk_dispose")) if c.spread.is_empty() => {
            ret_prim(m, call, prim::UNDEF)
        }
        // A primitive wrapper object runs the method of the primitive kind
        // it wraps, or its realm chain's (`wrapper_method`).
        (
            "BoxedNumber" | "BoxedString" | "BoxedBoolean" | "BoxedSymbol" | "BoxedBigInt",
            Some(n),
        ) => wrapper_method(m, t, &what, n, call),
        ("RegExp", Some(n)) if string_methods::regexp_described(n) => {
            string_methods::regexp_method(m, t, n, call)
        }
        // A member `RegExp.prototype` does not own is its chain's
        // (`Object.prototype.toLocaleString` uses no argument) or absent
        // (the call throws before any argument is used).
        ("RegExp", Some(n)) if members::regexp_inherited(n).is_some() => {
            let p = members::regexp_inherited(n).expect("inherited");
            realm_born_method(m, t, p, n, call, &format!("argument of RegExp.{n}"))
        }
        // The same for a Date (21.4.4): `then`, read by a resolve function
        // (27.2.1.3.2), is `Object.prototype`'s or absent.
        ("Date", Some(n)) if members::date_inherited(n).is_some() => {
            let p = members::date_inherited(n).expect("inherited");
            realm_born_method(m, t, p, n, call, &format!("argument of Date.{n}"))
        }
        // The same for a URL or URLSearchParams (WHATWG URL 6.1, 6.2): a
        // member its prototype does not own (`onUpdate`, `then`) is
        // `Object.prototype`'s or absent, and the absent call throws before
        // any argument is used.
        ("URL" | "URLSearchParams", Some(n)) if members::url_inherited(&what, n).is_some() => {
            let p = members::url_inherited(&what, n).expect("inherited");
            realm_born_method(m, t, p, n, call, &format!("argument of {what}.{n}"))
        }
        (
            "Date" | "RegExp" | "URL" | "URLSearchParams" | "TextCodec" | "builtin" | "Timer",
            Some(n),
        ) if !n.starts_with("on") && n != "addEventListener" => {
            anyfall("builtin method argument", &what, &n);
            implicit_args(m, call, "builtin method argument", Protocol::Any);
            if what == "Date" && n == "toJSON" {
                // 21.4.4.37: ToPrimitive(this), then Invoke(this, "toISOString").
                let recv = m.node_l("date");
                m.add_tok(recv, t);
                to_prim(m, recv, "Date toJSON ToPrimitive");
                method_call(m, call, recv, "toISOString", vec![]);
            }
            if what == "RegExp" && regexp_species(n) {
                regexp_species_constructor(m, t, call);
            }
            ret_prim(m, call, prim::ALL);
            let pb = site_tmpl(m, call, "primbox");
            ret_tok(m, call, pb);
            if matches!(n, "unref" | "ref" | "refresh") {
                ret_tok(m, call, t);
            }
        }
        // A view of the receiver's bytes: a Buffer, as the receiver is (not
        // a container of primitives).
        ("Buffer", Some("subarray" | "slice")) => typed_array_methods::buffer_view(m, t, call),
        // The receiver, filled or byte-swapped in place.
        ("Buffer", Some("fill" | "swap16" | "swap32" | "swap64")) => {
            implicit_args(m, call, "buffer method argument", Protocol::Any);
            ret_tok(m, call, t);
        }
        // A `Buffer.prototype` method the runtime declares the effects of.
        ("Buffer", Some(n)) if effects::declared_at("Buffer.prototype", n).is_some() => {
            let e = effects::declared_at("Buffer.prototype", n).expect("declared");
            effects::run_native(m, e, t, call);
        }
        // A key no object of the Buffer's chain holds: [[Get]] is
        // `undefined`, the call throws before its arguments are used
        // (10.1.8.1, 13.3.6.2 EvaluateCall, 7.3.14 Call), unless the
        // program wrote it there.
        ("Buffer", Some(n))
            if super::loads::view_member_absent(Some("Buffer"), n)
                && !{
                    let a = m.atom(n);
                    intrinsic_written(m, a)
                } => {}
        ("Buffer", _) => {
            anyfall("buffer method argument", &what, &name);
            implicit_args(m, call, "buffer method argument", Protocol::Any);
            ret_prim(m, call, prim::ALL);
            let pb = site_tmpl(m, call, "primbox");
            ret_tok(m, call, pb);
        }
        ("TypedArray", Some(n)) if typed_array_methods::method(m, t, n, call) => {}
        ("ArrayBuffer", Some("slice")) if c.spread.is_empty() => {
            typed_array_methods::buffer_slice(m, t, "ArrayBuffer", call)
        }
        ("SharedArrayBuffer", Some("slice")) if c.spread.is_empty() => {
            typed_array_methods::buffer_slice(m, t, "SharedArrayBuffer", call)
        }
        (
            "TypedArray" | "ArrayBuffer" | "SharedArrayBuffer",
            Some("transfer" | "transferToFixedLength" | "resize" | "grow"),
        ) => {
            let r = m.reason("B2 buffer transfer/resize");
            m.mark_hard(t, Hard::B2BufferResize, r);
            ret_tok(m, call, t);
            implicit_args(m, call, "buffer resize argument", Protocol::ToPrimitive);
        }
        // DataView.prototype get*/set* (ECMA-262 25.3.4.5-25.3.4.26, GetViewValue
        // and SetViewValue 25.3.1.5/25.3.1.6): ToIndex of the offset and
        // ToNumber / ToBigInt of a stored value (ToPrimitive on an object),
        // ToBoolean of `littleEndian` (no call). A get is a Number, a BigInt
        // for the 64-bit integer kinds; a set is undefined. A spread argument
        // may land at any position: ToPrimitive on its elements.
        ("DataView", Some(n)) if dataview_access(n).is_some() => {
            let (get, big) = dataview_access(n).expect("the guard found it");
            let r = m.reason("DataView offset / value conversion");
            let converted = if get { 1 } else { 2 };
            for &a in c.args.iter().take(converted).chain(c.spread.iter()) {
                m.cons(
                    a,
                    Cons::Implicit {
                        reason: r,
                        proto: Protocol::ToPrimitive,
                        region: m.thrown,
                    },
                );
            }
            let p = match (get, big) {
                (true, true) => prim::BIGINT,
                (true, false) => prim::NUM,
                (false, _) => prim::UNDEF,
            };
            ret_prim(m, call, p);
        }
        // A method the buffer's or DataView's prototype chain declares
        // (`slice` spread, `toString`): its arguments converted,
        // its result a primitive.
        ("DataView" | "ArrayBuffer" | "SharedArrayBuffer", Some(n))
            if !super::loads::buffer_member_absent(m, Some(what), n) =>
        {
            anyfall("buffer method argument", &what, &n);
            implicit_args(m, call, "buffer method argument", Protocol::Any);
            ret_prim(m, call, prim::ALL);
            let pb = site_tmpl(m, call, "primbox");
            ret_tok(m, call, pb);
        }
        // A key neither the buffer's own prototype nor `Object.prototype`
        // declares (`buffer_member_absent`; `@@iterator` among them: a
        // buffer is not iterable): the lookup is `undefined` and the call
        // throws a fresh TypeError. Nothing runs and nothing escapes. A key
        // a program store may have written onto a builtin prototype was
        // already answered by `own_method_inner` (the receiver is described:
        // the written method runs now, or on the replay of the miss).
        ("DataView" | "ArrayBuffer" | "SharedArrayBuffer", Some(_)) => {}
        // A key neither `%TypedArray%.prototype` nor `Object.prototype`
        // declares: the lookup is `undefined` and the call throws a fresh
        // TypeError; nothing runs and nothing escapes (as for a buffer above).
        ("TypedArray", Some(n)) if super::loads::typed_array_member_absent(m, n) => {}
        ("TypedArray", Some(_)) => {
            implicit_args(m, call, "typed array method argument", Protocol::Any);
            if name == Some("toString") {
                // Array.prototype.toString calls the receiver's `join`.
                let recv = m.node_l("typed-array");
                m.add_tok(recv, t);
                method_call(m, call, recv, "join", vec![]);
            }
            ret_prim(m, call, prim::ALL);
            let pb = site_tmpl(m, call, "primbox");
            ret_tok(m, call, pb);
        }
        (
            "primbox" | "arraybox" | "keys" | "json" | "descriptor" | "descriptors" | "groups"
            | "fromEntries" | "hostrecord" | "stringrecord" | "nullrecord",
            Some(n),
        ) => match members::box_chain(kind) {
            members::BoxChain::Array | members::BoxChain::Unknown => {
                array_method(m, t, Some(n), call)
            }
            // No `Array.prototype` on the chain (`box_chain`): past the own
            // values (never callable) an ordinary object finds
            // `Object.prototype`'s methods, run through the chain, and any
            // other key absent (final, `locked_read`); a null-prototype
            // object finds nothing (a TypeError).
            members::BoxChain::Object => undescribed_method(
                m,
                Family::Object,
                t,
                n,
                call,
                &format!("argument of {kind}.{n}"),
            ),
            members::BoxChain::Null => {}
        },
        (_, Some(n)) => undescribed_method(m, fam, t, n, call, &format!("argument of {kind}.{n}")),
    }
}

/// A DataView.prototype accessor method (ECMA-262 25.3.4): `(is a get, is a
/// 64-bit BigInt kind)`.
fn dataview_access(n: &str) -> Option<(bool, bool)> {
    match n {
        "getInt8" | "getUint8" | "getInt16" | "getUint16" | "getInt32" | "getUint32"
        | "getFloat16" | "getFloat32" | "getFloat64" => Some((true, false)),
        "getBigInt64" | "getBigUint64" => Some((true, true)),
        "setInt8" | "setUint8" | "setInt16" | "setUint16" | "setInt32" | "setUint32"
        | "setFloat16" | "setFloat32" | "setFloat64" => Some((false, false)),
        "setBigInt64" | "setBigUint64" => Some((false, true)),
        _ => None,
    }
}

/// `postMessage(v, transfer)` of a Worker (`worker_method`) and of the
/// Worker global (WGPOST, builtins.rs: perry-stdlib worker_surface.rs
/// `web_worker_post_message` ignores `this` and calls the same
/// `js_worker_threads_post_message`): StructuredSerialize of `v`, the
/// transfer list's items detached, `undefined` returned. A call with a
/// spread argument is not this (the callers keep the generic path).
pub(super) fn worker_post_message(m: &mut Model, call: CallId) {
    let c = m.calls[call as usize].clone();
    if let Some(&v) = c.arg(0) {
        let r = m.reason("Worker postMessage value cloned");
        m.cons(
            v,
            Cons::Implicit {
                reason: r,
                proto: Protocol::Clone,
                region: m.thrown,
            },
        );
    }
    if let Some(&tl) = c.arg(1) {
        let rb = m.reason("B3 transfer list");
        let inner = m.node_l("worker-transfer");
        m.cons(
            tl,
            Cons::Load {
                key: Key::any(),
                dst: inner,
            },
        );
        let ta = m.atom("transfer");
        m.cons(
            tl,
            Cons::Load {
                key: Key::Named(ta),
                dst: inner,
            },
        );
        let items = m.node_l("worker-transfer-item");
        m.edge(inner, items);
        m.cons(
            inner,
            Cons::Load {
                key: Key::any(),
                dst: items,
            },
        );
        m.cons(
            items,
            Cons::Hard {
                kind: Hard::B3Transfer,
                reason: rb,
            },
        );
    }
    ret_prim(m, call, prim::UNDEF);
}

/// W-HOST (LADDER18): a method of the host Worker `t` (perry-stdlib
/// worker_threads/worker_surface.rs, worker_pump.rs; Node worker_threads,
/// HTML Workers). `false`: a member this does not describe (generic).
/// - `postMessage(v, transfer)`: StructuredSerialize of `v` (a [[Get]] of
///   every own value, own getters run, deep; nothing is stored into `v`,
///   nothing is called); the transfer list's items (a list, or the
///   `transfer` of an options object) are detached.
/// - `addEventListener(type, cb)`: the runtime calls `cb` with an event of
///   `[[WorkerEvent]]`: a message's with `this` = the Worker
///   (`call_message_callback1`), any other's with the plain receiver.
/// - `on` / `once` / `addListener` / `prependListener` /
///   `prependOnceListener(type, cb)`: `cb` is called with the plain call
///   receiver and the payload `[[WorkerPayload]]` (`js_closure_call1`).
/// - A throw of a listener is reported by the host (`host_report`).
/// - `removeEventListener` / `off` / `removeListener` /
///   `removeAllListeners`, `ref`, `unref`: compare or flip host state, call
///   nothing; `terminate()` calls nothing and returns a Promise.
fn worker_method(m: &mut Model, t: Tok, n: &str, call: CallId) -> bool {
    let c = m.calls[call as usize].clone();
    if !c.spread.is_empty() {
        return false;
    }
    match n {
        "postMessage" => worker_post_message(m, call),
        "addEventListener"
        | "on"
        | "once"
        | "addListener"
        | "prependListener"
        | "prependOnceListener" => {
            let web = n == "addEventListener";
            let slot = if web { "WorkerEvent" } else { "WorkerPayload" };
            let a = effects::internal_atom(m, slot);
            let payload = m.field_r(t, a);
            let this = m.node_l("worker-listener-this");
            // A message listener runs with `this` = the Worker
            // (`call_message_callback1`), any other with the plain call
            // receiver (`js_closure_call1`).
            if web {
                m.add_tok(this, t);
            }
            m.add_prim(this, prim::UNDEF);
            if let Some(&cb) = c.arg(1) {
                let host = m.host_report;
                let _ = cb_call_in(m, call, cb, ThisArg::Node(this), vec![payload], host);
            }
            if web {
                ret_prim(m, call, prim::UNDEF);
            } else {
                ret_tok(m, call, t);
            }
        }
        "removeEventListener"
        | "off"
        | "removeListener"
        | "removeAllListeners"
        | "ref"
        | "unref" => {
            if n == "removeEventListener" || n == "ref" || n == "unref" {
                ret_prim(m, call, prim::UNDEF);
            } else {
                ret_tok(m, call, t);
            }
        }
        "terminate" => {
            let pr = site_tmpl(m, call, "Promise");
            ret_tok(m, call, pr);
        }
        _ => return false,
    }
    true
}
