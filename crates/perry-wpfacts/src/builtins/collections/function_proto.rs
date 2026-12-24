//! The function protocol: `bind`, `call`, `apply` and the generator methods.

use super::iteration::WK_PREFIX;
use crate::builtins::effects;
use crate::builtins::*;

/// BoundFunctionCreate(target `t`, `arg(0)`, `rest(1)`) for `call`, into
/// its result (the declared `bound` operand of `Function.prototype.bind`).
pub(in crate::builtins) fn bound_into_result(m: &mut Model, t: Tok, call: CallId) {
    let raw = m.spread_view_source.get(&call).copied().unwrap_or(call);
    let mut c = m.calls[call as usize].clone();
    if !m.calls[raw as usize].ordered_spreads.is_empty() {
        let shape = m.bound_spread_shape(raw);
        if shape != SpreadShape::Variable {
            let lengths = match shape {
                SpreadShape::Pending => {
                    m.bound_literal_guards.insert((call, t), None);
                    return;
                }
                SpreadShape::Fixed(lengths) => lengths,
                SpreadShape::Variable => unreachable!(),
            };
            c.args = m.expanded_arguments(raw, &lengths);
            m.bound_literal_guards.insert((call, t), Some(lengths));
            c.spread.clear();
        }
    }
    // A variable-length list has a fixed prefix, followed by the
    // remaining iterator yields and any displaced explicit arguments.
    let mut tail = None;
    if !c.spread.is_empty() {
        let source = &m.calls[raw as usize];
        let first = source.ordered_spreads.first().map_or_else(
            || {
                source
                    .spread_pos
                    .map_or(source.first_arg_fixed as usize, |p| p.fixed as usize)
            },
            |op| op.before,
        );
        c.args = source.args[..first].to_vec();
        if first == 0 {
            c.args.push(m.argument_projection(raw, 0, false));
        }
        tail = Some(m.argument_projection(raw, first.max(1), true));
    }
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
    // In the finite fallback one bound value per root target joins every
    // bind site's (DESIGN WIDEN24 section 2, key 5): bound tokens are at
    // most |Func| x 2 x (A + 1) x 2, not the origins times the roots
    // reaching them. Its parts are nodes every maker copies into, so the
    // join is the union of the per-site values (sound); a bind site with
    // one root still calls that one target.
    let ctx = if m.finite_fallback {
        crate::model::NO_CTX
    } else {
        m.birth_ctx(call)
    };
    let key = (
        ctx,
        root,
        rebind,
        c.args.len().saturating_sub(1),
        !c.spread.is_empty(),
        c.arg_list,
    );
    let b = match m.bound_index.get(&key) {
        Some(&b) => b,
        None => {
            let target = m.node_l("bind-target");
            let bthis = m.node_l("bind-this");
            let bargs: Vec<NodeId> = (1..c.args.len().max(1))
                .map(|_| m.node_l("bind-arg"))
                .collect();
            let b = m.bound.len() as u32;
            m.bound.push((target, bthis, bargs, c.arg_list));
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
    let (target, bthis, bargs, _) = m.bound[b as usize].clone();
    m.add_tok(target, t);
    match c.arg(0) {
        Some(&n) => m.edge(n, bthis),
        None => m.add_prim(bthis, prim::UNDEF),
    }
    for (&a, &p) in c.args_from(1).iter().zip(&bargs) {
        m.edge(a, p);
    }
    if let Some(tail) = tail {
        let list = site_tmpl_born(m, raw, "bound argument list", true, false);
        let elements = m.field_any(list);
        m.edge(tail, elements);
        let captured = match m.bound_list_spread.get(&b) {
            Some(&n) => n,
            None => {
                let n = m.node_l("bound-spread-list");
                m.bound_list_spread.insert(b, n);
                n
            }
        };
        m.add_tok(captured, list);
    }
    let bt = m.tok(TokKind::Bound(b));
    // A Proxy target's [[GetPrototypeOf]] runs its `getPrototypeOf` trap
    // at the bind (10.4.1.3 step 1, 10.5.1): the bound value's prototype
    // node, which holds the trap's result, is made with the value.
    if matches!(m.toks[root as usize], TokKind::Proxy(_)) {
        m.proto_node(bt);
    }
    m.add_tok(c.ret, bt);
}

#[derive(PartialEq)]
enum SpreadShape {
    Pending,
    Fixed(Vec<usize>),
    Variable,
}

impl Model {
    fn bound_spread_read(&mut self, source: NodeId, index: u32) -> NodeId {
        if let Some(&read) = self.bound_spread_reads.get(&(source, index)) {
            return read;
        }
        let dst = self.node_l("bound-spread-arg");
        let idx = self.index_literal(index);
        self.cons(
            source,
            Cons::IdxLoad {
                idx,
                dst,
                shape: 0,
                enumerable: false,
                kept: false,
                conv: false,
                region: self.thrown,
            },
        );
        self.bound_spread_reads.insert((source, index), dst);
        dst
    }

    fn expanded_arguments(&mut self, call: CallId, lengths: &[usize]) -> Vec<NodeId> {
        let c = self.calls[call as usize].clone();
        let mut args = Vec::new();
        let mut plain = 0;
        for (op, &len) in c.ordered_spreads.iter().zip(lengths) {
            args.extend_from_slice(&c.args[plain..op.before]);
            if let Some(values) = &op.literal {
                args.extend_from_slice(values);
            } else {
                for k in 0..len {
                    args.push(self.bound_spread_read(op.source, k as u32));
                }
            }
            plain = op.before;
        }
        args.extend_from_slice(&c.args[plain..]);
        args
    }

    /// The value at an argument position, or all values in the suffix
    /// starting there (rest). The relay survives loss of a width proof.
    pub(crate) fn argument_projection(&mut self, call: CallId, pos: usize, rest: bool) -> NodeId {
        let select = if rest {
            ArgumentPosition::Rest(pos)
        } else {
            ArgumentPosition::At(pos)
        };
        self.project_argument(call, select)
    }

    pub(crate) fn project_argument(&mut self, call: CallId, select: ArgumentPosition) -> NodeId {
        let key = (call, select);
        if let Some(&node) = self.argument_projections.get(&key) {
            return node;
        }
        let node = self.node_l("ordered-argument");
        self.argument_projections.insert(key, node);
        let shape = self.bound_spread_shape(call);
        self.wire_projection(key, shape);
        node
    }

    fn wire_projection(&mut self, key: (CallId, ArgumentPosition), shape: SpreadShape) {
        let (call, select) = key;
        let dst = self.argument_projections[&key];
        match shape {
            SpreadShape::Pending => {
                self.argument_guards.insert(key, None);
            }
            SpreadShape::Fixed(widths) => {
                let args = self.expanded_arguments(call, &widths);
                let arg = match select {
                    ArgumentPosition::Rest(pos) => {
                        for &arg in args.iter().skip(pos) {
                            self.edge(arg, dst);
                        }
                        None
                    }
                    ArgumentPosition::At(pos) => args.get(pos),
                    ArgumentPosition::Last => args.last(),
                };
                if let Some(&arg) = arg {
                    self.edge(arg, dst);
                } else if !matches!(select, ArgumentPosition::Rest(_)) {
                    self.add_prim(dst, prim::UNDEF);
                }
                self.argument_guards.insert(key, Some(widths));
            }
            SpreadShape::Variable => {
                let c = self.calls[call as usize].clone();
                let (pos, rest) = match select {
                    ArgumentPosition::At(pos) => (pos, false),
                    ArgumentPosition::Rest(pos) => (pos, true),
                    ArgumentPosition::Last => {
                        if let Some(&arg) = c.args.last() {
                            self.edge(arg, dst);
                        } else {
                            self.add_prim(dst, prim::UNDEF);
                        }
                        // A spread before a later explicit argument cannot supply the last value.
                        for (i, &source) in c.spread.iter().enumerate() {
                            let trailing = c.ordered_spreads.get(i).map_or_else(
                                || {
                                    c.spread_pos
                                        .map_or(true, |s| s.fixed as usize == c.args.len())
                                },
                                |s| s.before == c.args.len(),
                            );
                            if trailing {
                                let elems = self.spread_elems_of(source);
                                self.edge(elems, dst);
                            }
                        }
                        return;
                    }
                };
                let first = c
                    .ordered_spreads
                    .first()
                    .map_or(c.first_arg_fixed as usize, |op| op.before);
                for (i, &arg) in c.args.iter().enumerate() {
                    let may_reach = if rest {
                        i >= pos || i >= first
                    } else {
                        i == pos || (first <= i && i < pos)
                    };
                    if may_reach {
                        self.edge(arg, dst);
                    }
                }
                for (j, &s) in c.spread.iter().enumerate() {
                    let before = c.ordered_spreads.get(j).map_or(first, |op| op.before);
                    if rest || before <= pos {
                        let elems = self.spread_elems_of(s);
                        self.edge(elems, dst);
                    }
                }
                if !rest && pos >= c.args.len() {
                    self.add_prim(dst, prim::UNDEF);
                }
            }
        }
    }

    pub(crate) fn settle_argument_projections(&mut self) -> bool {
        for (key, previous) in std::mem::take(&mut self.argument_guards) {
            let shape = self.bound_spread_shape(key.0);
            let unchanged = match (&shape, &previous) {
                (SpreadShape::Fixed(new), Some(old)) => new == old,
                (SpreadShape::Pending, None) => true,
                _ => false,
            };
            if unchanged {
                self.argument_guards.insert(key, previous);
            } else {
                self.wire_projection(key, shape);
            }
        }
        !self.wl.is_empty()
    }

    fn bound_spread_shape(&mut self, raw: CallId) -> SpreadShape {
        let ops = self.calls[raw as usize].ordered_spreads.clone();
        if ops.is_empty() {
            return SpreadShape::Variable;
        }
        let mut lengths = Vec::with_capacity(ops.len());
        for op in ops {
            let node = &self.nodes[op.source as usize];
            if node.prim != 0 {
                return SpreadShape::Variable;
            }
            let tokens = node.pts.to_sorted();
            if tokens.is_empty() {
                return SpreadShape::Pending;
            }
            let mut length = None;
            for t in tokens {
                if !self.spread_positional(t) {
                    return SpreadShape::Variable;
                }
                let TokKind::Obj(tm, _) = self.toks[t as usize] else {
                    return SpreadShape::Variable;
                };
                // Materialize positions only for a length witnessed by an actual
                // list of source initializers. A numeric allocation length can be
                // arbitrarily larger than the program that constructs the array.
                let Some(&birth) = self.literal_width.get(&tm) else {
                    return SpreadShape::Variable;
                };
                let n = self.arr_len(t);
                let iv = self.rg(n).num;
                if iv.lo != birth || iv.hi != birth || length.is_some_and(|k| k != birth) {
                    return SpreadShape::Variable;
                }
                length = Some(birth);
            }
            let count = length.unwrap() as usize;
            if op.literal.as_ref().is_some_and(|els| els.len() != count) {
                return SpreadShape::Variable;
            }
            lengths.push(count);
        }
        SpreadShape::Fixed(lengths)
    }

    pub(crate) fn settle_bound_literals(&mut self) -> bool {
        let guards = std::mem::take(&mut self.bound_literal_guards);
        for ((call, t), previous) in guards {
            let raw = self.spread_view_source.get(&call).copied().unwrap_or(call);
            let shape = self.bound_spread_shape(raw);
            let same = match (&shape, &previous) {
                (SpreadShape::Fixed(new), Some(old)) => new == old,
                (SpreadShape::Pending, None) => true,
                _ => false,
            };
            if same {
                self.bound_literal_guards.insert((call, t), previous);
            } else {
                bound_into_result(self, t, call);
            }
        }
        !self.wl.is_empty()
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
            m.set_native_frame(n, m.call_run(call));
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
        // `@@hasInstance` (OrdinaryHasInstance). Any other symbol is
        // absent on a function value: a protocol touch (ToPrimitive,
        // iteration) finds nothing there, a call of it throws.
        Some(n) if n.starts_with(WK_PREFIX) => {
            if n == crate::model::WK_HAS_INSTANCE {
                // OrdinaryHasInstance( this, V ) (7.3.22): step 4 is Get(
                // this, "prototype" ) (`Model::instanceof_prototype`), on a
                // Proxy `this` its [[Get]] (10.5.8: the `get` trap, Receiver
                // the Proxy); steps 5-6 walk V's chain with
                // [[GetPrototypeOf]] (a Proxy there runs its trap), as the
                // `instanceof` operator's walk (`Model::instanceof_walk`).
                // A superset where IsCallable(this) is false (step 1: false
                // before anything runs).
                if let Some(&v) = c.arg(0) {
                    m.instanceof_walk(v);
                }
                m.instanceof_prototype(t);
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
                    arg_list: c.arg_list,
                    ordered_spreads: Vec::new(),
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
                string_methods::read_prim(m, a, "length", "apply argument list length");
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
                                conv: false,
                                region: m.thrown,
                            },
                        );
                        // Step 3: an undefined or null argArray is an empty
                        // argument list, so every parameter is undefined.
                        let undef = m.prim_src(prim::UNDEF, "apply-no-list");
                        m.cons(
                            a,
                            Cons::Guard {
                                test: crate::model::guard::NULLISH,
                                from: undef,
                                dst: p,
                            },
                        );
                        p
                    })
                    .collect();
                CallSite {
                    arg_list: crate::model::ArgList::Projected,
                    ordered_spreads: Vec::new(),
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
                if let Some(&list) = c.arg(1) {
                    string_methods::read_prim(m, list, "length", "apply argument list length");
                }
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
                    arg_list: crate::model::ArgList::Projected,
                    ordered_spreads: Vec::new(),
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
                            region: m.thrown,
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
            m.set_native_frame(arg, m.call_run(call));
            match c.arg(0) {
                Some(&value) => m.edge(value, arg),
                None => m.add_prim(arg, prim::UNDEF),
            }
            for &spread in &c.spread {
                let key = m.elem_key();
                m.cons(
                    spread,
                    Cons::Load {
                        key,
                        dst: arg,
                        region: m.thrown,
                    },
                );
            }
            let region = m.calls[call as usize].region;
            gen_throw_passes(m, name, region, &[arg], &[]);
            let args = if matches!(m.toks[t as usize], TokKind::Func(f, _) if m.funcs[f as usize].params.len() == 1)
            {
                vec![arg]
            } else {
                let op = m.node_l("gen-resume-op");
                m.set_native_frame(op, m.call_run(call));
                m.add_prim(op, prim::NUM);
                vec![op, arg]
            };
            let raw = m.node_l("gen-step-raw");
            m.set_native_frame(raw, m.call_run(call));
            let call2 = m.solver_call(
                call,
                CallSite {
                    arg_list: crate::model::ArgList::Complete,
                    ordered_spreads: Vec::new(),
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
        m.cons(
            s,
            Cons::Load {
                key,
                dst: thrown,
                region: m.thrown,
            },
        );
    }
}
