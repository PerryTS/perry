//! RULE R-RET-OWN: a function hands a call back the argument THAT call
//! passes at every position whose parameter some `return` yields, beside
//! what its other `return`s yield (`FuncInfo::ret_own`, `ret_rest`; used
//! by `Model::own_into` and `summary/compose.rs`).
//!
//! ECMA-262 10.2.1.3 OrdinaryCallEvaluateBody / 10.2.11
//! FunctionDeclarationInstantiation: a simple parameter list binds each
//! parameter to the call's argument at its position (`undefined` past the
//! end) in a fresh environment of that call. A binding nothing reassigns
//! keeps that value for the whole run: no `=` / `++` / compound assignment
//! of it in the body, a parameter's default or any closure of them
//! (`LocalSet`, `Update`), no redeclaration (`Let` of its id), no `with`
//! fallback write (`WithSet`), and no `arguments` object (a sloppy mapped
//! one, 10.4.4.7, aliases the parameters: a write `arguments[i] = v`
//! changes the binding; a function with any `arguments` object is out). A
//! defaulted, rest or decorated parameter is out (its binding is not the
//! plain argument). A generator or async function returns its generator /
//! promise, not the value: out.
//!
//! What a `return` yields (14.10.1): the value of its expression. The value
//! of a conditional is one arm's (13.14.1), of a logical expression its
//! left or its right operand's (13.13.1), of a comma expression its last
//! one's (13.16.1), of a call what the callee returns (13.3.6.2). So the
//! returned value is split along those: a plain read of the parameter is
//! the call's own argument, a call that passes the parameter on yields it
//! where its callee does (`CallSite::own_to`), and everything else is the
//! rest.
//!
//! An argument of a returned call is split the same way (`Term`): what the
//! callee yields there is part own argument, part rest, so
//! `return g(h(p))` yields `p` where `g` yields its position and `h` does.
//! The recursion is over the expression, so it ends with it.
//!
//! A read of the parameter narrowed by a presence test (`gen/narrow.rs`,
//! `Implied::Present`) holds part of the binding's value: the value it
//! returns is this call's argument and is among the values of the read. Those
//! are kept beside the control node and the call gets the values in both
//! (`Cons::Meet`). A read narrowed to a Number interval stays in the rest:
//! the argument's interval is wider.
//!
//! Whether a position is returned at all is a control value
//! (`FuncInfo::ret_own`'s node): it passes the gates the returned value
//! passes (`region_read`, `live_gate`, `ret_gate`) and holds no program
//! value (`Model::arm_live`). A run whose own test selects no such `return`
//! has its own node (`Summary::own`). It only grows, so recursion is its
//! least fixed point.
//!
//! `FuncInfo::ret` keeps the whole result, for every reader that is no call.
use crate::r#gen::{Fx, Gen};
use crate::model::{Cons, FnIdx, NO_NODE, NodeId, guard, prim};
use crate::pts::FxHashSet;
use perry_hir::tdz_check::{for_each_stmt_deep, for_each_stmt_shallow, for_each_stmts_expr};
use perry_hir::{Expr, Param, Stmt, WithSetFallback};

/// What a returned value holds of one own position: the entry of
/// `FuncInfo::ret_own`, the control node that says it is the parameter as it
/// is (`NO_NODE`: never), and the values it has where the read is narrowed
/// (`NO_NODE`: none).
pub(crate) type Sig = (usize, NodeId, NodeId);

/// An argument of a returned call: its own positions, and its other values
/// (`NO_NODE`: none).
#[derive(Clone)]
pub(crate) struct Term {
    own: Vec<Sig>,
    rest: NodeId,
}

/// The tail expressions of a returned `e` and of the arguments of its
/// returned calls (`f`), and those arguments (`arg`).
fn terms<'a>(e: &'a Expr, f: &mut dyn FnMut(&'a Expr), arg: &mut dyn FnMut(&'a Expr)) {
    let mut calls: Vec<&'a [Expr]> = Vec::new();
    tails(e, &mut |x| {
        f(x);
        if let Expr::Call { args, .. } = x {
            calls.push(args);
        }
    });
    for a in calls.into_iter().flatten() {
        arg(a);
        terms(a, f, arg);
    }
}

/// The expressions whose value the value of `e` can be.
fn tails<'a>(e: &'a Expr, f: &mut impl FnMut(&'a Expr)) {
    match e {
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => {
            tails(then_expr, f);
            tails(else_expr, f);
        }
        Expr::Logical { right, .. } => tails(right, f),
        Expr::Sequence(es) => {
            if let Some(x) = es.last() {
                tails(x, f);
            }
        }
        _ => f(e),
    }
}

/// The positions of the parameters of `body` some `return` can yield: read
/// as they are, or passed on to a call whose result is returned.
fn candidates(params: &[Param], body: &[Stmt], suspends: bool) -> Vec<u32> {
    if suspends || params.iter().any(|p| p.arguments_object.is_some()) {
        return Vec::new();
    }
    let mut ids: Vec<(u32, u32)> = Vec::new();
    let mut add = |e: &Expr| {
        if let Expr::LocalGet(id) = e
            && let Some(i) = params.iter().position(|p| p.id == *id)
        {
            let p = &params[i];
            let plain = p.default.is_none() && !p.is_rest && p.decorators.is_empty();
            if plain && !ids.contains(&(i as u32, *id)) {
                ids.push((i as u32, *id));
            }
        }
    };
    for_each_stmt_shallow(body, &mut |s| {
        if let Stmt::Return(Some(e), _) = s {
            terms(e, &mut add, &mut |_| {});
        }
    });
    if ids.is_empty() {
        return Vec::new();
    }
    let mut gone: Vec<u32> = Vec::new();
    for_each_stmt_deep(body, &mut |s| {
        if let Stmt::Let { id, .. } = s {
            gone.push(*id);
        }
    });
    let mut write = |e: &Expr| match e {
        Expr::LocalSet(x, _) | Expr::Update { id: x, .. } => gone.push(*x),
        Expr::WithSet {
            fallback: WithSetFallback::Local(x),
            ..
        } => gone.push(*x),
        _ => {}
    };
    for_each_stmts_expr(body, &mut write);
    for p in params {
        if let Some(d) = &p.default {
            for_each_stmts_expr(&[Stmt::Expr(d.clone())], &mut write);
        }
    }
    ids.retain(|(_, id)| !gone.contains(id));
    ids.sort_unstable();
    ids.into_iter().map(|(i, _)| i).collect()
}

impl<'a> Gen<'a> {
    /// Split the result of `f` before its body is walked.
    pub(crate) fn split_ret(&mut self, f: FnIdx, params: &[Param], body: &[Stmt], suspends: bool) {
        let info = &self.m.funcs[f as usize];
        let ret = info.ret;
        if ret == NO_NODE || info.ret_rest != NO_NODE {
            return;
        }
        let own: Vec<(u32, NodeId)> = candidates(params, body, suspends)
            .into_iter()
            .filter_map(|i| Some((i, *info.params.get(i as usize)?)))
            .filter(|&(_, p)| p != NO_NODE)
            .collect();
        if own.is_empty() {
            return;
        }
        // The whole result: the body never reads it, a run hands back
        // `FuncInfo::ret_own` and the rest.
        self.m.own_flow.insert(ret);
        let prev = std::mem::replace(&mut self.m.cur_fn, f);
        let rest = self.tmp("ret-rest");
        self.zs_carrier(rest);
        self.m.edge(rest, ret);
        let mut lives = Vec::new();
        for (i, p) in own {
            let l = self.control("ret-own");
            self.m.cons(
                l,
                Cons::Guard {
                    test: guard::NOT_UNDEF,
                    from: p,
                    dst: ret,
                },
            );
            let part = self.own_value("ret-own-part");
            self.m.edge(part, ret);
            lives.push((i, l, part));
        }
        self.m.cur_fn = prev;
        let info = &mut self.m.funcs[f as usize];
        info.ret_rest = rest;
        info.ret_own = lives;
    }

    /// A control node (`Model::arm_live`).
    pub(crate) fn control(&mut self, label: &'static str) -> NodeId {
        let l = self.tmp(label);
        self.m.arm_live.insert(l);
        l
    }

    /// A node of `Model::own_flow`.
    pub(crate) fn own_value(&mut self, label: &'static str) -> NodeId {
        let v = self.tmp(label);
        self.zs_carrier(v);
        self.m.own_flow.insert(v);
        v
    }

    /// Control value `from` once `t` can pass `test`.
    fn control_gate(&mut self, t: NodeId, test: u8, from: NodeId) -> NodeId {
        let l = self.control("ret-own-gate");
        self.m.cons(t, Cons::Guard { test, from, dst: l });
        l
    }

    /// The values `from` once `t` can pass `test`.
    fn value_gate(&mut self, t: NodeId, test: u8, from: NodeId) -> NodeId {
        let v = self.own_value("ret-own-values");
        self.m.cons(t, Cons::Guard { test, from, dst: v });
        v
    }

    fn sig_gate(&mut self, t: NodeId, test: u8, (k, mut l, mut p): Sig) -> Sig {
        if l != NO_NODE {
            l = self.control_gate(t, test, l);
        }
        if p != NO_NODE {
            p = self.value_gate(t, test, p);
        }
        (k, l, p)
    }

    /// `s` through the gates a value returned at `fx` passes.
    fn own_gates(&mut self, fx: &Fx, mut s: Sig) -> Sig {
        if let Some((t, test)) = self.presence_guard(fx) {
            s = self.sig_gate(t, test, s);
        }
        for l in [fx.live, fx.ret_live].into_iter().flatten() {
            s = self.sig_gate(l, guard::NOT_UNDEF, s);
        }
        s
    }

    /// What `n` holds when it is a read of an own parameter of `f`.
    fn own_entry(&mut self, f: FnIdx, n: NodeId) -> Option<Sig> {
        let (mut at, mut narrowed) = (n, false);
        loop {
            let info = &self.m.funcs[f as usize];
            let k = info
                .ret_own
                .iter()
                .position(|&(i, ..)| info.params[i as usize] == at);
            if let Some(k) = k {
                return Some(match narrowed {
                    true => (k, NO_NODE, n),
                    false => (k, self.prim_node(prim::TRUE), NO_NODE),
                });
            }
            at = match (self.m.gate_src.get(&at), self.presence_src.get(&at)) {
                (Some(g), _) => g.from,
                (None, Some(&s)) => {
                    narrowed = true;
                    s
                }
                (None, None) => return None,
            };
        }
    }

    /// `return e` at `fx`: the node of what it yields beside the own
    /// arguments (`NO_NODE`: nothing). `None`: `fx.f` has no split result.
    pub(crate) fn return_split(&mut self, fx: &Fx, e: &Expr) -> Option<NodeId> {
        let info = &self.m.funcs[fx.f as usize];
        if info.ret_own.is_empty() || fx.ret != info.ret_rest {
            return None;
        }
        let at = |x: &Expr| x as *const Expr as usize;
        let (mut marks, mut args) = (FxHashSet::default(), FxHashSet::default());
        terms(
            e,
            &mut |x| {
                if matches!(x, Expr::LocalGet(_) | Expr::Call { .. }) {
                    marks.insert(at(x));
                }
            },
            &mut |x| {
                args.insert(at(x));
            },
        );
        let marks = std::mem::replace(&mut self.tail_exprs, marks);
        let args = std::mem::replace(&mut self.tail_args, args);
        let terms = std::mem::take(&mut self.tail_terms);
        let sigs = std::mem::take(&mut self.tail_own);
        self.tail_rest = None;
        let v = self.expr_zs(fx, e);
        let rest = self.tail_rest.take().unwrap_or(v);
        self.tail_exprs = marks;
        self.tail_args = args;
        self.tail_terms = terms;
        for s in std::mem::replace(&mut self.tail_own, sigs) {
            let (k, l, p) = self.own_gates(fx, s);
            let (_, live, part) = self.m.funcs[fx.f as usize].ret_own[k];
            if l != NO_NODE {
                self.m.edge(l, live);
            }
            if p != NO_NODE {
                self.m.edge(p, part);
            }
        }
        Some(rest)
    }

    /// Argument `n` of a returned call is walked (its own positions are
    /// `tail_own[at..]`).
    pub(crate) fn tail_term(&mut self, at: usize, n: NodeId) {
        let own = self.tail_own.split_off(at);
        let rest = self.tail_rest.take().unwrap_or(n);
        if !own.is_empty() {
            self.tail_terms.insert(n, Term { own, rest });
        }
    }

    /// `Term` of argument node `n` of a call of `f`.
    fn term_of(&mut self, f: FnIdx, n: NodeId) -> Option<Term> {
        let mut at = n;
        loop {
            if let Some(t) = self.tail_terms.get(&at) {
                return Some(t.clone());
            }
            match self.m.gate_src.get(&at) {
                Some(g) => at = g.from,
                None => break,
            }
        }
        let own = vec![self.own_entry(f, n)?];
        Some(Term { own, rest: NO_NODE })
    }

    /// The values of `from` a callee hands back at a position whose control
    /// node is `live` and whose narrowed values are `part`, into `dst`.
    pub(crate) fn handed_back(
        &mut self,
        (live, part): (NodeId, NodeId),
        from: NodeId,
        dst: NodeId,
    ) {
        let test = guard::NOT_UNDEF;
        self.m.cons(live, Cons::Guard { test, from, dst });
        self.meet_rule(from, part, dst);
    }

    /// The call just made, whose result node `rest` lacks what the callee
    /// hands back, yields `full`: what is recorded of its site is that value.
    pub(crate) fn whole_result(&mut self, rest: NodeId, full: NodeId) {
        if let Some((.., n)) = self.call_results_at.last_mut()
            && *n == rest
        {
            *n = full;
        }
        if let Some((.., n)) = self.call_kinds_at.last_mut()
            && *n == rest
        {
            *n = full;
        }
    }

    fn meet_rule(&mut self, arg: NodeId, part: NodeId, dst: NodeId) {
        self.m.cons(part, Cons::Meet { arg, part, dst });
    }

    /// A tail expression `e` of a `return`, walked to `n` (its calls are at
    /// `calls[c0..]`): its whole value, with what it yields beside the own
    /// arguments in `tail_rest`.
    pub(crate) fn tail_value(&mut self, fx: &Fx, e: &Expr, n: NodeId, c0: usize) -> NodeId {
        if matches!(e, Expr::LocalGet(_)) {
            if let Some(s) = self.own_entry(fx.f, n) {
                self.tail_own.push(s);
                self.tail_rest = Some(NO_NODE);
            }
            return n;
        }
        let Some(c) = (c0..self.m.calls.len()).find(|&c| {
            let cs = &self.m.calls[c];
            cs.ret == n && cs.spread.is_empty() && cs.own_to.is_none()
        }) else {
            return n;
        };
        let args = self.m.calls[c].args.clone();
        let mut to: Vec<(u32, NodeId, NodeId)> = Vec::new();
        let mut own: Vec<Term> = Vec::new();
        for (j, &a) in args.iter().enumerate() {
            if let Some(t) = self.term_of(fx.f, a) {
                let live = self.control("ret-own-call");
                let part = self.own_value("ret-own-part");
                to.push((j as u32, live, part));
                own.push(t);
            }
        }
        if to.is_empty() {
            return n;
        }
        // The call's result node holds the callee's rest; the expression's
        // value is that and the arguments the callee hands back. Its rest is
        // the callee's and what is handed back of the arguments' rests.
        let full = self.tmp("callret-full");
        self.m.own_flow.insert(full);
        if let Some(d) = &mut self.diagnostic {
            d.calls.insert(full, c as u32);
        }
        self.zs_carrier(n);
        self.m.edge(n, full);
        self.whole_result(n, full);
        let mut rest = n;
        for (&(j, live, part), t) in to.iter().zip(&own) {
            self.handed_back((live, part), args[j as usize], full);
            if t.rest != NO_NODE {
                if rest == n {
                    rest = self.tmp("callret-rest");
                    self.zs_carrier(rest);
                    self.m.edge(n, rest);
                }
                self.handed_back((live, part), t.rest, rest);
            }
            for &(k, l, p) in &t.own {
                let test = guard::NOT_UNDEF;
                let out = self.own_value("ret-own-values");
                let mut nl = NO_NODE;
                if l != NO_NODE {
                    nl = self.control_gate(live, test, l);
                    let info = &self.m.funcs[fx.f as usize];
                    let whole = info.params[info.ret_own[k].0 as usize];
                    let whole = self.value_gate(l, test, whole);
                    self.meet_rule(whole, part, out);
                }
                if p != NO_NODE {
                    self.handed_back((live, part), p, out);
                }
                self.tail_own.push((k, nl, out));
            }
        }
        self.m.calls[c].own_to = Some(to.into_boxed_slice());
        self.tail_rest = Some(rest);
        full
    }

    /// The part of `tail_own` an arm added (from `at`) passes once test
    /// node `t` selects the arm; the arm's rest is returned.
    pub(crate) fn tail_arm(&mut self, at: usize, t: NodeId, test: u8) -> Option<NodeId> {
        for k in at..self.tail_own.len() {
            self.tail_own[k] = self.sig_gate(t, test, self.tail_own[k]);
        }
        self.tail_rest.take()
    }
}
