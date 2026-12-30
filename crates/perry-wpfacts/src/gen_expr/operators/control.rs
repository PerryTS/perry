//! Short-circuit, conditional, sequence, `await` and `yield`.

use crate::r#gen::{Fx, Gen};
use crate::model::*;
use perry_hir::{Expr, LogicalOp, UnaryOp};

impl<'a> Gen<'a> {
    /// Rule R-RET-OWN: an arm's rest (`NO_NODE`: it has none).
    fn guard_part(&mut self, t: NodeId, test: u8, from: NodeId, dst: NodeId) {
        if from != NO_NODE {
            self.m.cons(t, Cons::Guard { test, from, dst });
        }
    }

    /// Operators that select or suspend.
    pub(in crate::gen_expr) fn expr_control(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        match e {
            Expr::Logical {
                op, left, right, ..
            } => {
                let cw = std::mem::take(&mut self.conv_wrap);
                let plan = match op {
                    LogicalOp::And => self.own_guard_plan(left, crate::r#gen::Region::Expr(right)),
                    LogicalOp::Or => match left.as_ref() {
                        Expr::Unary {
                            op: UnaryOp::Not,
                            operand,
                        } => self.own_guard_plan(operand, crate::r#gen::Region::Expr(right)),
                        _ => None,
                    },
                    _ => None,
                };
                // R-B1-CONV: either operand may be the logical's value.
                self.conv_operand = cw;
                let l = self.expr_zs(fx, left);
                let own = self.own_guard_arm(plan, l);
                let k = match op {
                    LogicalOp::And => self.narrow_guard(fx, left, true),
                    LogicalOp::Or => self.narrow_guard(fx, left, false),
                    LogicalOp::Coalesce => 0,
                };
                self.conv_operand = cw;
                let own_at = self.tail_own.len();
                let r = self.expr_zs(fx, right);
                self.narrow_pop(k);
                self.own_guard_done(own);
                let out = self.tmp("logical");
                // `l ?? r` is `l` when it is not nullish; `l && r` is `l`
                // when it is falsy.
                match op {
                    LogicalOp::Coalesce => self.m.cons(l, Cons::NotNullish { dst: out }),
                    LogicalOp::And => self.m.cons(l, Cons::Falsy { dst: out }),
                    LogicalOp::Or => self.m.edge(l, out),
                }
                // The right operand is the result only when the left one
                // selects it.
                let test = match op {
                    LogicalOp::And => crate::model::guard::TRUTHY,
                    LogicalOp::Or => crate::model::guard::FALSY,
                    LogicalOp::Coalesce => crate::model::guard::NULLISH,
                };
                self.m.cons(
                    l,
                    Cons::Guard {
                        test,
                        from: r,
                        dst: out,
                    },
                );
                // Rule R-RET-OWN: the left operand is in the rest.
                if let Some(rest) = self.tail_arm(own_at, l, test) {
                    let part = self.tmp("logical-rest");
                    match op {
                        LogicalOp::Coalesce => self.m.cons(l, Cons::NotNullish { dst: part }),
                        LogicalOp::And => self.m.cons(l, Cons::Falsy { dst: part }),
                        LogicalOp::Or => self.m.edge(l, part),
                    }
                    self.guard_part(l, test, rest, part);
                    self.tail_rest = Some(part);
                }
                out
            }
            // MATHB1B R2: the namespace pair (`namespace_pair`).
            Expr::Conditional {
                condition,
                then_expr,
                else_expr,
                ..
            } if self.m.ns_pairs && matches!(condition.as_ref(), Expr::NamespacePatched(_)) => {
                let Expr::NamespacePatched(ns) = condition.as_ref() else {
                    unreachable!()
                };
                self.namespace_pair(fx, ns, then_expr, else_expr)
            }
            Expr::Conditional {
                condition,
                then_expr,
                else_expr,
                ..
            } => {
                let cw = std::mem::take(&mut self.conv_wrap);
                let plan = self.own_guard_plan(condition, crate::r#gen::Region::Expr(then_expr));
                let (t, then_test, else_test) = self.guard_test(fx, condition);
                let own = self.own_guard_arm(plan, t);
                // The two branches are exclusive: the else one starts from
                // the state before the then one (`narrow_arm_start`), and
                // after the conditional a write of either counts.
                let start = self.narrow_written_all();
                let k = self.narrow_guard(fx, condition, true);
                // R-B1-CONV: a branch is the conditional's value.
                self.conv_operand = cw;
                let own_at = self.tail_own.len();
                let a = self.expr_zs(fx, then_expr);
                let a_rest = self.tail_arm(own_at, t, then_test);
                self.narrow_pop(k);
                self.own_guard_done(own);
                let after_then = self.narrow_written_all();
                self.narrow_arm_start(&start);
                let k = self.narrow_guard(fx, condition, false);
                self.conv_operand = cw;
                let own_at = self.tail_own.len();
                let b = self.expr_zs(fx, else_expr);
                let b_rest = self.tail_arm(own_at, t, else_test);
                self.narrow_pop(k);
                let after_else = self.narrow_written_all();
                self.narrow_arms_join(&[after_then, after_else]);
                let out = self.tmp("cond");
                self.m.cons(
                    t,
                    Cons::Guard {
                        test: then_test,
                        from: a,
                        dst: out,
                    },
                );
                self.m.cons(
                    t,
                    Cons::Guard {
                        test: else_test,
                        from: b,
                        dst: out,
                    },
                );
                if a_rest.is_some() || b_rest.is_some() {
                    let part = self.tmp("cond-rest");
                    self.guard_part(t, then_test, a_rest.unwrap_or(a), part);
                    self.guard_part(t, else_test, b_rest.unwrap_or(b), part);
                    self.tail_rest = Some(part);
                }
                out
            }
            Expr::Sequence(es) => {
                let cw = std::mem::take(&mut self.conv_wrap);
                let mut last = self.prim_node(prim::UNDEF);
                // A direct write in one element is what the later elements
                // read (`narrow_assigned_expr`); the narrowings end with the
                // sequence, or, when it is its statement's whole expression
                // (rule STMT-COMMA, `Gen::stmts`), with the statement list.
                let outlives = self.stmt_seq == Some(e as *const Expr);
                if outlives {
                    self.stmt_seq = None;
                }
                let mut pushed = 0;
                for (k, x) in es.iter().enumerate() {
                    self.last_local_set = None;
                    // R-B1-CONV: only the last element is the sequence's value
                    // (the TDZ check before a module-level binding read is not).
                    self.conv_operand = cw && k + 1 == es.len();
                    last = self.expr_zs(fx, x);
                    if k + 1 < es.len() {
                        pushed += self.narrow_assigned_expr(fx, x);
                    }
                }
                if outlives {
                    self.stmt_seq_kept += pushed;
                } else {
                    self.narrow_pop(pushed);
                }
                last
            }
            Expr::Await(x, _) => {
                // 27.7.5.3 Await: a rejection resumes the body with a throw
                // completion at the await, into its region (R-JOBTHROW).
                let v = self.expr(fx, x);
                let (out, rj) = self.awaited_r(v);
                let r = self.region();
                if rj != r {
                    self.m.edge(rj, r);
                }
                out
            }
            Expr::Yield { value, .. } => {
                if let Some(v) = value {
                    let vn = self.expr(fx, v);
                    self.send_to_sink(vn, "untransformed yield");
                }
                self.m.top_val("untransformed yield result")
            }
            _ => unreachable!(
                "internal compiler error: expr_inner routed another variant to expr_control"
            ),
        }
    }
}
