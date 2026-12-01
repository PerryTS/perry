//! The function protocol: `bind`, `call`, `apply` and the generator methods.

use super::iteration::WK_PREFIX;
use crate::builtins::effects;
use crate::builtins::*;

/// BoundFunctionCreate(target `t`, `arg(0)`, `rest(1)`) for `call`, into
/// its result (the declared `bound` operand of `Function.prototype.bind`).
pub(in crate::builtins) fn bound_into_result(m: &mut Model, t: Tok, call: CallId) {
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
    let root = crate::builtins::bound_root(m, t);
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

/// F5: the call `Function.prototype.call`/`apply` makes for the program or
/// made call `call` on its receiver function `t` (20.2.3.3, 20.2.3.1 step
/// 5: Call(func, thisArg, argList)). The made call is one per (call, maker
/// `mk`, argument-list form `form`), not one per receiver: every receiver
/// function of `call` is a callee of the same call, held on its target node
/// (`Model::fp_targets`), whose `Call` constraint binds each one with its
/// own `this`, parameters and result, as a program call with several
/// callees does (`bind_via`'s per-call relay). The arguments, `this` and
/// result nodes are the same for every receiver (they are `call`'s), so
/// the targets see what one made call per receiver gave them. `form`: 0
/// for `call` and the spread `apply`, 1 + the parameter count for a
/// positional `apply` (`apply_positional`: its argument nodes are that
/// many index reads of argArray).
fn fp_made_call(
    m: &mut Model,
    call: CallId,
    t: Tok,
    mk: u8,
    form: u32,
    site: impl FnOnce(&mut Model) -> CallSite,
) {
    let target = match m.fp_targets.get(&(call, mk, form)) {
        Some(&n) => n,
        None => {
            let n = m.node_l("fp-target");
            m.nodes[n as usize].frame = m.call_run(call);
            m.fp_targets.insert((call, mk, form), n);
            let cs = site(m);
            if let Some(call2) = m.solver_call_keyed(call, (mk, 0, form), Some(n), cs) {
                m.cons(n, Cons::Call { call: call2 });
            }
            n
        }
    };
    m.add_tok(target, t);
}

pub(in crate::builtins) fn function_method(
    m: &mut Model,
    t: Tok,
    name: Option<&str>,
    call: CallId,
) {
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
            fp_made_call(m, call, t, crate::summary::MK_FN_CALL, 0, |_| {
                let this = match c.arg(0) {
                    Some(&n) => ThisArg::Node(n),
                    None => ThisArg::Undef,
                };
                CallSite {
                    first_arg_fixed: false,
                    spread_pos: None,
                    this,
                    args: c.args_from(1).iter().copied().collect(),
                    spread: c.spread.clone(),
                    ret: c.ret,
                    site: c.site,
                    region: c.region,
                    fwd_of: None,
                }
            });
        }
        Some("apply") if apply_positional(m, t, &c).is_some() => {
            let (a, n) = apply_positional(m, t, &c).expect("guard");
            fp_made_call(m, call, t, crate::summary::MK_FN_APPLY, n + 1, |m| {
                let this = match c.arg(0) {
                    Some(&n) => ThisArg::Node(n),
                    None => ThisArg::Undef,
                };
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
                CallSite {
                    first_arg_fixed: true,
                    spread_pos: None,
                    this,
                    args,
                    spread: vec![],
                    ret: c.ret,
                    site: c.site,
                    region: c.region,
                    fwd_of: None,
                }
            });
        }
        Some("apply") => {
            fp_made_call(m, call, t, crate::summary::MK_FN_APPLY, 0, |m| {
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
                CallSite {
                    first_arg_fixed: false,
                    spread_pos: None,
                    this,
                    args: vec![],
                    spread,
                    ret: c.ret,
                    site: c.site,
                    region: c.region,
                    fwd_of: None,
                }
            });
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
                    fwd_of: None,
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
