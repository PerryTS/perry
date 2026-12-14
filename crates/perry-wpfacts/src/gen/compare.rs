//! Equality and comparison operators (`Expr::Compare`), and where they observe
//! identity (`Cons::Identity`).
use super::*;
use perry_hir::{CompareOp, Expr};

impl<'a> Gen<'a> {
    /// `left op right`.
    pub(crate) fn compare_expr(
        &mut self,
        fx: &Fx,
        op: &CompareOp,
        left: &Expr,
        right: &Expr,
    ) -> NodeId {
        match op {
            // BOOLVAL: `typeof o == "undefined"` (`"symbol"`) compares two
            // Strings, as `===` does (7.2.14 step 1).
            CompareOp::Eq | CompareOp::Ne | CompareOp::LooseEq | CompareOp::LooseNe
                if matches!(op, CompareOp::Eq | CompareOp::Ne)
                    || bool_value::typeof_decided(left, right).is_some() =>
            {
                // `===` / `!==` (IsStrictlyEqual) runs no protocol; it
                // compares objects by identity. Against a primitive
                // literal it is a presence test, no identity.
                // `-0 === 0`: the compare absorbs the sign (`zero_sign`).
                let l = self.expr_zs(fx, left);
                let lo = self
                    .typeof_operand
                    .take()
                    .filter(|_| matches!(left, Expr::TypeOf(_)));
                let r = self.expr_zs(fx, right);
                let ro = self
                    .typeof_operand
                    .take()
                    .filter(|_| matches!(right, Expr::TypeOf(_)));
                self.raise_on(l);
                self.raise_on(r);
                if !primitive_literal(left) && !primitive_literal(right) {
                    self.m.identity(l, IdentityRoute::StrictEq);
                    self.m.identity(r, IdentityRoute::StrictEq);
                }
                self.equality_demand(left, right, l, r);
                match self.typeof_decided_value(op, left, right, lo.or(ro)) {
                    Some(b) => b,
                    None => self.prim_node(prim::BOOL),
                }
            }
            // `==` / `!=` (IsLooselyEqual): ToPrimitive on an object
            // against a primitive, identity between two objects.
            CompareOp::LooseEq | CompareOp::LooseNe
                if !primitive_literal(left) && !primitive_literal(right) =>
            {
                self.prim_op_identity(
                    fx,
                    &[left, right],
                    prim::BOOL,
                    "ToPrimitive compare",
                    IdentityRoute::LooseEq,
                )
            }
            // 13.10.1 IsLessThan: ToPrimitive (hint Number) of both
            // operands, then a Number or String compare; the operand values
            // are held by nothing after it (rule R-B1-CONV).
            _ => self.prim_op_zs(
                fx,
                &[left, right],
                prim::BOOL,
                "ToPrimitive compare",
                Protocol::ToPrimitive,
                matches!(
                    op,
                    CompareOp::Lt | CompareOp::Le | CompareOp::Gt | CompareOp::Ge
                ),
            ),
        }
    }

    /// `prim_op` with ToPrimitive whose operands are also compared by
    /// identity (`Model::identity`, value records only): the same nodes and
    /// constraints as `prim_op` otherwise.
    pub(crate) fn prim_op_identity(
        &mut self,
        fx: &Fx,
        operands: &[&Expr],
        result: u16,
        why: &str,
        route: IdentityRoute,
    ) -> NodeId {
        let r = self.m.reason(why);
        for o in operands {
            let v = self.expr(fx, o);
            let ext = self.sync_region();
            self.m.cons(
                v,
                Cons::Implicit {
                    reason: r,
                    proto: Protocol::ToPrimitive,
                    region: ext,
                },
            );
            self.m.identity(v, route);
        }
        let out = self.tmp("primop");
        self.m.add_prim(out, result);
        out
    }
}

/// A primitive literal operand: `x === undefined`, `x === 0`, `s === "k"`
/// compare a value with a primitive, which observes no object identity.
pub(crate) fn primitive_literal(e: &Expr) -> bool {
    matches!(
        e,
        Expr::Undefined
            | Expr::Null
            | Expr::Bool(_)
            | Expr::Number(_)
            | Expr::Integer(_)
            | Expr::BigInt(_)
            | Expr::String(_)
            | Expr::WtfString(_)
    )
}
