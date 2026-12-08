//! Numeric operators, `typeof` and `void`.

use crate::model::*;
use crate::r#gen::{Fx, Gen};
use perry_hir::{Expr, UnaryOp};

impl<'a> Gen<'a> {
    /// Update, binary and unary operators.
    pub(in crate::gen_expr) fn expr_arithmetic(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let mi = fx.module;
        match e {
            Expr::Update { id, op, .. } => {
                let site = crate::r#gen::webs::Site::expr(e);
                let (base, web) = self.local_use(mi, site, *id);
                let l = match self.narrowed_read(mi, *id, web) {
                    Some(n) => n,
                    None => base,
                };
                let r = self.m.reason("ToNumeric");
                self.m.cons(
                    l,
                    Cons::Implicit {
                        reason: r,
                        proto: Protocol::ToPrimitive,
                        region: self.m.thrown,
                    },
                );
                let out = self.tmp("update");
                let step = match op {
                    perry_hir::UpdateOp::Increment => 1,
                    perry_hir::UpdateOp::Decrement => -1,
                };
                self.range_rule(crate::model::RangeOp::Step(step), l, None, out);
                self.m.cons(
                    l,
                    Cons::Arith {
                        dst: out,
                        other: crate::model::NO_NODE,
                    },
                );
                for w in self.local_def(mi, site, *id) {
                    self.m.edge(out, w);
                }
                self.narrowed_write(mi, *id, out);
                out
            }
            Expr::Binary {
                op, left, right, ..
            } => {
                let shift = matches!(op, perry_hir::BinaryOp::UShr);
                let out = self.tmp("binary");
                let r = self.m.reason("ToPrimitive operand");
                let l = self.expr_zs(fx, left);
                let rv = self.expr_zs(fx, right);
                {
                    use crate::model::RangeOp as R;
                    use perry_hir::BinaryOp as B;
                    let rop = match op {
                        B::Add => Some(R::Add),
                        B::Sub => Some(R::Sub),
                        B::Mul => Some(R::Mul),
                        B::Mod => Some(R::Mod),
                        B::BitAnd => Some(R::BitAnd),
                        B::BitOr => Some(R::BitOr),
                        B::BitXor => Some(R::BitXor),
                        B::Shl => Some(R::Shl),
                        B::Shr => Some(R::Shr),
                        B::UShr => Some(R::UShr),
                        B::Div | B::Pow => None,
                    };
                    // Every Number `out` holds is the operator's: without a
                    // rule (`/`, `**`) it is ⊤ by the fail-closed default.
                    if let Some(rop) = rop {
                        self.range_rule(rop, l, Some(rv), out);
                    }
                }
                for v in [l, rv] {
                    self.m.cons(
                        v,
                        Cons::Implicit {
                            reason: r,
                            proto: Protocol::ToPrimitive,
                            region: self.m.thrown,
                        },
                    );
                }
                if matches!(op, perry_hir::BinaryOp::Add) {
                    // ECMA-262 13.15.3: after ToPrimitive a String operand
                    // concatenates, so a String operand makes the result a
                    // String, and the numeric kinds of one operand reach
                    // the result only when the other may be no String.
                    use crate::model::guard::NOT_STR;
                    let nl = self.tmp("plus-num");
                    let nr = self.tmp("plus-num");
                    self.m.cons(
                        l,
                        Cons::Plus {
                            str: out,
                            num: nl,
                            other: rv,
                            right: false,
                        },
                    );
                    self.m.cons(
                        rv,
                        Cons::Plus {
                            str: out,
                            num: nr,
                            other: l,
                            right: true,
                        },
                    );
                    self.m.cons(
                        rv,
                        Cons::Guard {
                            test: NOT_STR,
                            from: nl,
                            dst: out,
                        },
                    );
                    self.m.cons(
                        l,
                        Cons::Guard {
                            test: NOT_STR,
                            from: nr,
                            dst: out,
                        },
                    );
                } else {
                    for (v, other) in [(l, rv), (rv, l)] {
                        self.m.cons(v, Cons::Arith { dst: out, other });
                    }
                }
                if shift {
                    // `>>>` is never a BigInt result (TypeError instead).
                    self.m.add_prim(out, prim::NUM);
                }
                out
            }
            Expr::Unary { op, operand } => match op {
                // BOOLVAL (13.5.7.1): the Boolean x's values select.
                UnaryOp::Not => {
                    let v = self.expr_zs(fx, operand);
                    self.not_value(v)
                }
                UnaryOp::Pos => {
                    self.prim_op(fx, &[operand], prim::NUM, "ToNumber", Protocol::ToPrimitive)
                }
                _ => {
                    let v = self.expr_zs(fx, operand);
                    let r = self.m.reason("ToNumeric");
                    self.m.cons(
                        v,
                        Cons::Implicit {
                            reason: r,
                            proto: Protocol::ToPrimitive,
                            region: self.m.thrown,
                        },
                    );
                    let out = self.tmp("unary");
                    let rop = match op {
                        UnaryOp::Neg => crate::model::RangeOp::Neg,
                        _ => crate::model::RangeOp::BitNot,
                    };
                    self.range_rule(rop, v, None, out);
                    self.m.cons(
                        v,
                        Cons::Arith {
                            dst: out,
                            other: crate::model::NO_NODE,
                        },
                    );
                    out
                }
            },
            Expr::TypeOf(x) => {
                let v = self.expr_zs(fx, x);
                self.typeof_operand = Some(v);
                self.prim_node(prim::STR)
            }
            Expr::Void(x) => {
                let _ = self.expr_zs(fx, x);
                self.prim_node(prim::UNDEF)
            }
            _ => unreachable!(
                "internal compiler error: expr_inner routed another variant to expr_arithmetic"
            ),
        }
    }
}
