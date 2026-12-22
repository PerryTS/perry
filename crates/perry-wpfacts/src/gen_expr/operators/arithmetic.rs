//! Numeric operators, `typeof` and `void`.

use crate::model::*;
use crate::r#gen::{Fx, Gen};
use perry_hir::{Expr, UnaryOp};

impl<'a> Gen<'a> {
    /// A sum or the implicit `"" + value` in a template has one producer.
    /// No variable, field or call carries this permission to another sum.
    pub(crate) fn concat_operand(e: &Expr) -> bool {
        matches!(
            e,
            Expr::Binary {
                op: perry_hir::BinaryOp::Add,
                ..
            } | Expr::TemplateStringCoerce(_)
        )
    }

    /// Rule R-KEY-CONCAT: whether `e` is the sum `Gen::key_sum` names (a
    /// computed member key or a direct sum operand of one); clears it, so
    /// no other expression sees it.
    pub(crate) fn take_key_sum(&mut self, e: &Expr) -> bool {
        std::mem::take(&mut self.key_sum) == e as *const Expr as usize
    }

    /// The `Gen::key_sum` for operand `x` of a sum (`key`: the sum is a
    /// key sum): `x` when it is itself a sum or a template part.
    pub(crate) fn key_sum_of(key: bool, x: &Expr) -> usize {
        if key && Self::concat_operand(x) {
            x as *const Expr as usize
        } else {
            0
        }
    }

    /// Update, binary and unary operators.
    pub(in crate::gen_expr) fn expr_arithmetic(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let mi = fx.module;
        match e {
            Expr::Update { id, op, prefix } => {
                let site = crate::r#gen::webs::Site::expr(e);
                let l = self.local_read(mi, site, *id);
                let r = self.m.reason("ToNumeric");
                let ext = self.sync_region();
                self.m.cons(
                    l,
                    Cons::Implicit {
                        reason: r,
                        proto: Protocol::ToPrimitive,
                        region: ext,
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
                // R-TRIP-BOUND: a capped increment writes at most its
                // nest's cap; a postfix one reads at most the cap less its
                // step (`gen::trip_bound`). `out` holds both values (the
                // `Step` hull), so each is a clip of it.
                let cap = self.trip_cap(e);
                let w = match cap {
                    Some((hi, _)) => self.clip_at_most(out, hi),
                    None => out,
                };
                for d in self.local_def(mi, site, *id) {
                    self.m.edge(w, d);
                }
                self.narrowed_write(mi, *id, w);
                match cap {
                    Some((hi, k)) if !*prefix => self.clip_at_most(out, hi - k),
                    Some(_) => w,
                    None => out,
                }
            }
            Expr::Binary {
                op, left, right, ..
            } => {
                let shift = matches!(op, perry_hir::BinaryOp::UShr);
                // R-KEY-CONCAT: a key sum's direct sum operands are key sums.
                let key = self.take_key_sum(e) && matches!(op, perry_hir::BinaryOp::Add);
                let out = self.tmp("binary");
                let r = self.m.reason("ToPrimitive operand");
                // R-B1-CONV: both operands meet ToPrimitive / ToNumeric
                // only (13.15.3), `+` included.
                self.key_sum = Self::key_sum_of(key, left);
                let l = self.expr_conv(fx, left);
                self.key_sum = Self::key_sum_of(key, right);
                let rv = self.expr_conv(fx, right);
                self.key_sum = 0;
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
                if self.m.zs_record {
                    if let Some(key) = crate::zero_absorbs::key(e) {
                        self.binary_sites.push(crate::zero_absorbs::BinarySite {
                            module: mi as u32,
                            key,
                            l,
                            r: rv,
                            out,
                        });
                    }
                }
                for v in [l, rv] {
                    let ext = self.sync_region();
                    self.m.cons(
                        v,
                        Cons::Implicit {
                            reason: r,
                            proto: Protocol::ToPrimitive,
                            region: ext,
                        },
                    );
                }
                if matches!(op, perry_hir::BinaryOp::Add) {
                    // ECMA-262 13.15.3: after ToPrimitive a String operand
                    // concatenates, so a String operand makes the result a
                    // String, and the numeric kinds of one operand reach
                    // the result only when the other may be no String.
                    use crate::model::guard::NOT_STR;
                    let nested = [Self::concat_operand(left), Self::concat_operand(right)];
                    let nl = self.tmp("plus-num");
                    let nr = self.tmp("plus-num");
                    self.m.cons(
                        l,
                        Cons::Plus {
                            nested,
                            key,
                            str: out,
                            num: nl,
                            other: rv,
                            right: false,
                        },
                    );
                    self.m.cons(
                        rv,
                        Cons::Plus {
                            nested,
                            key,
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
                    // R-B1-CONV: `prim_op` walks its one operand first.
                    self.conv_operand = true;
                    self.prim_op(fx, &[operand], prim::NUM, "ToNumber", Protocol::ToPrimitive)
                }
                _ => {
                    let v = self.expr_conv(fx, operand);
                    let r = self.m.reason("ToNumeric");
                    let ext = self.sync_region();
                    self.m.cons(
                        v,
                        Cons::Implicit {
                            reason: r,
                            proto: Protocol::ToPrimitive,
                            region: ext,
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
                let out = self.tmp("typeof");
                self.m.cons(v, Cons::TypeofValue { dst: out });
                out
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
