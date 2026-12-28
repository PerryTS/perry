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
                // literal it is a presence test, no identity; so it is
                // against a well-known Symbol (R-PRIM-EQ-SYM): an object
                // is never a Symbol (7.2.15 step 1).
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
                let no_identity =
                    |e: &Expr| primitive_literal(e) || matches!(e, Expr::WellKnownSymbol(_));
                if !no_identity(left) && !no_identity(right) {
                    self.m.identity(l, IdentityRoute::StrictEq);
                    self.m.identity(r, IdentityRoute::StrictEq);
                }
                self.equality_demand(left, right, l, r);
                match self.typeof_decided_value(op, left, right, lo.or(ro)) {
                    Some(b) => b,
                    None => match self.prim_eq_value(op, left, right, l, r) {
                        Some(b) => b,
                        None => match self.int_eq_value(op, left, right, l, r) {
                            Some(b) => b,
                            None => self.strict_presence(op, l, r),
                        },
                    },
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

    /// R-EQ-PRESENCE. IsStrictlyEqual (ECMA-262 7.2.15) can only
    /// return true for two values of the same type. In particular both
    /// are nullish or neither is. Admit inequality in either case. The
    /// two gates per case see late additions on either operand, including
    /// markers and top. No identity or coercion rule is changed.
    fn strict_presence(&mut self, op: &CompareOp, l: NodeId, r: NodeId) -> NodeId {
        if !matches!(op, CompareOp::Eq | CompareOp::Ne) {
            return self.prim_node(prim::BOOL);
        }
        let (yes, no) = match op {
            CompareOp::Eq => (prim::TRUE, prim::FALSE),
            _ => (prim::FALSE, prim::TRUE),
        };
        let out = self.tmp("strict-presence");
        self.m.add_prim(out, no);
        let equal = self.prim_node(yes);
        for test in [guard::NULLISH, guard::NOT_NULLISH] {
            if self.m.eq_presence_sabotage && test == guard::NOT_NULLISH {
                continue;
            }
            let pass = self.tmp("strict-presence-left");
            self.m.cons(
                l,
                Cons::Guard {
                    test,
                    from: equal,
                    dst: pass,
                },
            );
            self.m.cons(
                r,
                Cons::Guard {
                    test,
                    from: pass,
                    dst: out,
                },
            );
        }
        out
    }

    /// Rule R-PRIM-EQ: `x === lit` / `x !== lit` (either order) with
    /// `lit` a String, Boolean, `null` or `undefined` literal: the Boolean
    /// is decided by the values of `x` (`Cons::PrimEqual`). Rule
    /// R-PRIM-EQ-SYM: so it is with `lit` a well-known Symbol
    /// (`Symbol.iterator`, ...): `Symbol.<name>` is non-writable and
    /// non-configurable (ECMA-262 20.4.2.*) and names one Symbol value
    /// (6.1.5.1), the one its identity atom stands for. `None`: another
    /// compare (a Number or BigInt literal, two non-literals, two
    /// literals), handled by the strict presence test when applicable.
    fn prim_eq_value(
        &mut self,
        op: &CompareOp,
        left: &Expr,
        right: &Expr,
        l: NodeId,
        r: NodeId,
    ) -> Option<NodeId> {
        use crate::model::PrimLit;
        if !matches!(op, CompareOp::Eq | CompareOp::Ne) {
            return None;
        }
        let is_lit = |e: &Expr| {
            matches!(
                e,
                Expr::Undefined
                    | Expr::Null
                    | Expr::Bool(_)
                    | Expr::String(_)
                    | Expr::WellKnownSymbol(_)
            )
        };
        let (x, lit) = match (is_lit(left), is_lit(right)) {
            (false, true) => (l, right),
            (true, false) => (r, left),
            _ => return None,
        };
        let lit = match lit {
            Expr::Undefined => PrimLit::Undef,
            Expr::Null => PrimLit::Null,
            Expr::Bool(true) => PrimLit::True,
            Expr::Bool(false) => PrimLit::False,
            Expr::String(s) => PrimLit::Str(self.m.str_const_atom(s)?),
            // The identity atom `symbol_kids` gives the Symbol's value.
            Expr::WellKnownSymbol(name) => PrimLit::Sym(
                self.m
                    .atom(&format!("{}{name}", crate::builtins::WK_PREFIX)),
            ),
            _ => return None,
        };
        let out = self.tmp("primeq");
        self.m.cons(
            x,
            Cons::PrimEqual {
                lit,
                ne: matches!(op, CompareOp::Ne),
                dst: out,
            },
        );
        Some(out)
    }

    /// Rule R-INT-EQ: `x === k` / `x !== k` (either order) with `k` an
    /// integer Number literal: IsStrictlyEqual (ECMA-262 7.2.15, then
    /// Number::equal 6.1.6.1.13) decided by the values of `x`
    /// (`Cons::IntegerEqual`): no value but a Number is equal, and a Number
    /// by its interval: `true` only when `k` lies in it, `false` unless it
    /// is `[k, k]` (an interval holds integers only, never NaN or `-0`;
    /// any other Number has ⊤). So an arm the compare guards opens when a
    /// value that selects it arrives, not before. `!==` is the other
    /// Boolean of each. `None`: no integer literal, or two.
    fn int_eq_value(
        &mut self,
        op: &CompareOp,
        left: &Expr,
        right: &Expr,
        l: NodeId,
        r: NodeId,
    ) -> Option<NodeId> {
        if !matches!(op, CompareOp::Eq | CompareOp::Ne) || !self.arr_lengths {
            return None;
        }
        let int = |e: &Expr| match e {
            Expr::Integer(i) => i32::try_from(*i).ok(),
            Expr::Number(f) if f.fract() == 0.0 && f.abs() <= f64::from(i32::MAX) => {
                Some(*f as i32)
            }
            _ => None,
        };
        let (x, value) = match (int(left), int(right)) {
            (None, Some(k)) => (l, k),
            (Some(k), None) => (r, k),
            _ => return None,
        };
        let eq = self.tmp("inteq");
        self.m.cons(x, Cons::IntegerEqual { value, dst: eq });
        if matches!(op, CompareOp::Eq) {
            return Some(eq);
        }
        let out = self.tmp("intne");
        for (test, b) in [(guard::TRUTHY, prim::FALSE), (guard::FALSY, prim::TRUE)] {
            let from = self.prim_node(b);
            self.m.cons(
                eq,
                Cons::Guard {
                    test,
                    from,
                    dst: out,
                },
            );
        }
        Some(out)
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
