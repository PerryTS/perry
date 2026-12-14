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
//! - `typeof x` compared with the String "symbol": "symbol" exactly when
//!   `x` is a Symbol (13.5.3 table), so the compare is decided by the
//!   Symbol test of `x` (`guard::IS_SYMBOL`). A get trap's
//!   `if (typeof key === "symbol") return v;` then returns `v` only from
//!   the runs whose key may be a Symbol (rule PXGET runs the trap per key).
//! - Rule R-DEAD-REGION (A): `typeof x` compared with "object" or
//!   "function": "object" exactly for `null` and an object without [[Call]],
//!   "function" exactly for an object with [[Call]] (13.5.3 table), so the
//!   compare is decided by `guard::TYPEOF_OBJ` / `guard::TYPEOF_FN` on `x`.
//!   An object whose callability is not sure (a Proxy, a parameter marker,
//!   ⊤, a module namespace) passes both tests. auth-js `polyfillGlobalThis`:
//!   `if (typeof globalThis === 'object') return;` then decides from the
//!   values `globalThis` reads, and the rest after it (`Gen::stmts`) never
//!   runs while every value is the global object.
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
    /// `operand`) and the other the String "undefined" or "symbol": the
    /// compare's Boolean. `None` for any other compare.
    pub(crate) fn typeof_decided_value(
        &mut self,
        op: &CompareOp,
        left: &Expr,
        right: &Expr,
        operand: Option<NodeId>,
    ) -> Option<NodeId> {
        let operand = operand?;
        let (is, not) = typeof_decided(left, right)?;
        Some(match op {
            CompareOp::Eq | CompareOp::LooseEq => self.bool_by_test(operand, is, not),
            CompareOp::Ne | CompareOp::LooseNe => self.bool_by_test(operand, not, is),
            _ => return None,
        })
    }
}

/// One side `typeof o`, the other a String whose `typeof` result one
/// guard test decides (either order): its (equal, not equal) tests.
/// "undefined": `undefined` only; "symbol": a Symbol only; "object":
/// `null` or an object that is no function; "function": a function.
pub(crate) fn typeof_decided(left: &Expr, right: &Expr) -> Option<(u8, u8)> {
    use crate::model::guard::{
        IS_SYMBOL, NOT_SYMBOL, NOT_TYPEOF_FN, NOT_TYPEOF_OBJ, NOT_UNDEF, TYPEOF_FN, TYPEOF_OBJ,
        UNDEF,
    };
    let ((Expr::TypeOf(o), Expr::String(s)) | (Expr::String(s), Expr::TypeOf(o))) = (left, right)
    else {
        return None;
    };
    match s.as_str() {
        "undefined" => Some((UNDEF, NOT_UNDEF)),
        "symbol" => Some((IS_SYMBOL, NOT_SYMBOL)),
        "object" if context_free(o) => Some((TYPEOF_OBJ, NOT_TYPEOF_OBJ)),
        "function" if context_free(o) => Some((TYPEOF_FN, NOT_TYPEOF_FN)),
        _ => None,
    }
}

/// Rule R-DEAD-REGION: `e` reads no binding of a function frame or of a
/// closure context: only literals, global names (the global object's
/// properties, `globalThis`, module globals) and the operators `typeof`,
/// unary, compare and logical over them. Its values are then the same in
/// every run and closure context of the body it is in, so a region it
/// decides is dead or live for all of them at once: a summary instantiated
/// per run or per context bakes in nothing one context alone decided, and
/// no per-run test node enters the body (rules REQLIT, M3, the nested site
/// runs and the generator protocol key on the body's own nodes). `typeof`
/// with "object" or "function" (A) and the rest after an exiting `if` (B)
/// apply to such tests only.
pub(crate) fn context_free(e: &Expr) -> bool {
    match e {
        Expr::Undefined
        | Expr::Null
        | Expr::Bool(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::String(_)
        | Expr::GlobalGet(_)
        | Expr::GlobalThisExpr => true,
        Expr::PropertyGet { object, .. } => context_free(object),
        Expr::TypeOf(x) | Expr::Unary { operand: x, .. } => context_free(x),
        Expr::Compare { left, right, .. } | Expr::Logical { left, right, .. } => {
            context_free(left) && context_free(right)
        }
        // An unresolved global name (`typeof NAME`: `js_global_get_optional`;
        // `js_global_get_or_throw_unresolved`).
        Expr::Call { callee, args, .. } => {
            matches!(callee.as_ref(), Expr::ExternFuncRef { name, .. }
                if name == "js_global_get_optional" || name == "js_global_get_or_throw_unresolved")
                && args.iter().all(|a| matches!(a, Expr::String(_)))
        }
        _ => false,
    }
}
