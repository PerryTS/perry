//! Call, spread-call and function-value expressions.

use super::build::ArgItem;
use crate::model::*;
use crate::r#gen::{Fx, Gen};
use perry_hir::{CallArg, Expr};

impl<'a> Gen<'a> {
    /// A call with a spread argument list `items`: `call` makes the call(s)
    /// from the list's plain arguments and spread nodes.
    pub(crate) fn spread_call(
        &mut self,
        fx: &Fx,
        items: &[ArgItem],
        call: impl FnOnce(&mut Self, Vec<NodeId>, Vec<NodeId>) -> NodeId,
    ) -> NodeId {
        let (a, s) = self.arg_items(fx, items);
        // The calls made from this argument list hold its spread
        // nodes (fresh above): their `args[0]` is the first argument
        // unless a spread leads the list.
        let lead = matches!(items.first(), Some(ArgItem::Spread(_)));
        let (c0, spreads) = (self.m.calls.len(), s.clone());
        // The call is fixed when it is made (`new_call`): a builtin
        // model run for it then (the console formatter) reads it.
        let prev = std::mem::replace(&mut self.fixed_spreads, (!lead).then(|| spreads.clone()));
        let ret = call(self, a, s);
        self.fixed_spreads = prev;
        if !lead {
            for c in &mut self.m.calls[c0..] {
                if c.spread == spreads {
                    c.first_arg_fixed = true;
                }
            }
        }
        ret
    }

    /// `__step_self(e, true)` in a plain-async step: its error carrier.
    fn step_error_reentry(&self, mi: u32, callee: &Expr, args: &[Expr]) -> Option<NodeId> {
        match (callee, args) {
            (Expr::LocalGet(s), [_, Expr::Bool(true)]) => self.step.by_self.get(&(mi, *s)).copied(),
            _ => None,
        }
    }

    /// Calls, spread calls and function values.
    pub(in crate::gen_expr) fn expr_call(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let mi = fx.module;
        match e {
            // A step's error re-entry `__step_self(e, true)`: `e` resumes the
            // body as a throw completion only (`StepSplits`).
            Expr::Call {
                callee,
                args,
                byte_offset,
                byte_end,
                ..
            } if self.step_error_reentry(mi, callee, args).is_some() => {
                let err = self.step_error_reentry(mi, callee, args).expect("guard");
                let e = self.expr(fx, &args[0]);
                self.m.edge(e, err);
                let none = self.tmp("step-resume-none");
                let b = self.prim_node(prim::BOOL);
                let site = Some((*byte_offset, *byte_end));
                self.call_with(fx, callee, vec![none, b], vec![], site)
            }
            // A split region's call: the direct call it is, no site.
            Expr::RegionCall { callee, args } => self.call_expr(fx, callee, args, &[], None),
            Expr::Call {
                callee,
                args,
                byte_offset,
                byte_end,
                ..
            } => {
                let site = Some((*byte_offset, *byte_end));
                let result = self.call_expr(fx, callee, args, &[], site);
                self.call_kinds_at
                    .push((fx.module, *byte_offset, *byte_end, result));
                result
            }
            Expr::CallSpread { callee, args, .. } => {
                let items: Vec<ArgItem> = args
                    .iter()
                    .map(|x| match x {
                        CallArg::Expr(e) => ArgItem::Plain(e),
                        CallArg::Spread(e) => ArgItem::Spread(e),
                    })
                    .collect();
                // FACTS-GAP: a spread value call `f(...xs)` passes no site
                // (no `call_sites_at`/`read_sites` record); giving it the
                // CallSpread's identity adds facts, a separate measured step.
                let lit = match (callee.as_ref(), items.first()) {
                    (Expr::PropertyGet { .. } | Expr::IndexGet { .. }, Some(ArgItem::Plain(e))) => {
                        self.const_property_key(fx.module, e)
                            .map(|key| self.m.atom(&key))
                    }
                    _ => None,
                };
                self.spread_call(fx, &items, |g, a, s| match callee.as_ref() {
                    // `super.m(...xs)` / `super[k](...xs)` in a class: the HIR
                    // states the callee as the super reference. EvaluateCall
                    // (ECMA-262 13.3.6.2 step 1.a.ii, GetThisValue 6.2.5.2)
                    // calls its value with `this` = the reference's receiver.
                    Expr::ObjectSuperPropertyGet {
                        home,
                        key,
                        receiver,
                    } if g.class_home_of(fx, home).is_some() => {
                        g.object_super_call(fx, home, key, receiver, a, s)
                    }
                    _ => {
                        g.call_lit_arg = lit;
                        g.call_with(fx, callee, a, s, None)
                    }
                })
            }
            Expr::FuncRef(id) if self.view.is_some_and(|v| v.foreign_funcs.contains_key(id)) => {
                let name = &self.view.expect("view").foreign_funcs[id];
                self.extern_value(mi, name)
            }
            Expr::FuncRef(id) => {
                let f = self.fn_by_id(mi, *id);
                let t = self.m.funcs[f as usize].token;
                self.tok_node(t)
            }
            Expr::ExternFuncRef { name, .. } => self.extern_value(mi, name),
            Expr::Closure { .. } => self.closure(fx, e),
            _ => unreachable!(
                "internal compiler error: expr_inner routed another variant to expr_call"
            ),
        }
    }
}
