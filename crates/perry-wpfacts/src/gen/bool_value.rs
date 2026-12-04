//! BOOLVAL: the Boolean that `!x` and `typeof x === "undefined"` give is
//! decided by the values of `x`, not left as both Booleans.
//!
//! - `!x` (ECMA-262 13.5.7.1): `true` exactly when ToBoolean(x) is false
//!   (7.1.2), so `true` once `x` holds a falsy value and `false` once it
//!   holds a truthy one.
//! - `typeof x` compared with the String "undefined" (`===`, `!==`, and
//!   `==`/`!=`, which compare two Strings the same way, 7.2.14 step 1):
//!   `typeof x` is "undefined" exactly when `x` is `undefined` (13.5.3
//!   table; the runtime has no [[IsHTMLDDA]] object), so the compare is
//!   decided by the `undefined` test of `x`.
//!
//! Both are `Cons::Guard`s on `x` (a value only adds the Boolean it
//! selects), so the DEADARM gate of an `if (!x)` arm and the falsy half of
//! `typeof R !== "undefined" && R` see only the Booleans `x`'s values give.
//! Before, both were `prim::BOOL` whatever `x` held: DOMPurify's
//! `if (!apply) apply = function apply2(func, thisArg, ...args) { return
//! func.apply(thisArg, args); }` ran although `apply` is `Reflect.apply`.

use super::*;
use perry_hir::{CompareOp, Expr};

impl<'a> Gen<'a> {
    /// A Boolean node: `true` once `x` holds a value passing `true_test`,
    /// `false` once it holds one passing `false_test`.
    pub(crate) fn bool_by_test(&mut self, x: NodeId, true_test: u8, false_test: u8) -> NodeId {
        let out = self.tmp("bool");
        let t = self.prim_node(prim::TRUE);
        let f = self.prim_node(prim::FALSE);
        self.m.cons(
            x,
            Cons::Guard {
                test: true_test,
                from: t,
                dst: out,
            },
        );
        self.m.cons(
            x,
            Cons::Guard {
                test: false_test,
                from: f,
                dst: out,
            },
        );
        out
    }

    /// `!x`, `x` the operand's node.
    pub(crate) fn not_value(&mut self, x: NodeId) -> NodeId {
        use crate::model::guard::{FALSY, TRUTHY};
        self.bool_by_test(x, FALSY, TRUTHY)
    }

    /// `left op right` where one side is `typeof o` (its operand's node
    /// `operand`) and the other the String "undefined": the compare's
    /// Boolean. `None` for any other compare.
    pub(crate) fn typeof_undefined_value(
        &mut self,
        op: &CompareOp,
        left: &Expr,
        right: &Expr,
        operand: Option<NodeId>,
    ) -> Option<NodeId> {
        use crate::model::guard::{NOT_UNDEF, UNDEF};
        let operand = operand?;
        if !typeof_vs_undefined(left, right) {
            return None;
        }
        Some(match op {
            CompareOp::Eq | CompareOp::LooseEq => self.bool_by_test(operand, UNDEF, NOT_UNDEF),
            CompareOp::Ne | CompareOp::LooseNe => self.bool_by_test(operand, NOT_UNDEF, UNDEF),
            _ => return None,
        })
    }
}

/// One side `typeof o`, the other the String "undefined" (either order).
pub(crate) fn typeof_vs_undefined(left: &Expr, right: &Expr) -> bool {
    matches!(
        (left, right),
        (Expr::TypeOf(_), Expr::String(s)) | (Expr::String(s), Expr::TypeOf(_)) if s == "undefined"
    )
}
