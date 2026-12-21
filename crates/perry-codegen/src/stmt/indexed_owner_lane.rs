//! The integer lanes of an indexed-owner region (`indexed_owner_loop`): how a
//! scalar the region writes is carried (R-U32-LANE: a uint32 written by `>>>`
//! is its bits, read unsigned), and `+ - *` of integer operands whose exact
//! result stays inside ±2^53 as one wrapping i32 operation. `PERRY_U32_LANE=0`
//! turns both off (`exact_local::enabled`).

use perry_hir::{BinaryOp, Expr};

use super::Number;
use crate::expr::FnCtx;
use crate::types::{DOUBLE, I32};

/// How a scalar the region writes is carried between iterations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lane {
    F64,
    /// Every write is an int32 (`& | ^ << >>`).
    I32,
    /// R-U32-LANE: every write is a uint32 (`>>>`): its bits, read unsigned.
    U32,
}
impl Lane {
    /// The lane of the value one write stores.
    pub(super) fn of_write(value: &Expr) -> Self {
        match value {
            Expr::Binary {
                op:
                    BinaryOp::BitAnd
                    | BinaryOp::BitOr
                    | BinaryOp::BitXor
                    | BinaryOp::Shl
                    | BinaryOp::Shr,
                ..
            } => Lane::I32,
            Expr::Binary {
                op: BinaryOp::UShr, ..
            } if crate::expr::exact_local::enabled() => Lane::U32,
            _ => Lane::F64,
        }
    }
    pub(super) fn ty(self) -> crate::types::LlvmType {
        if self == Lane::F64 {
            DOUBLE
        } else {
            I32
        }
    }
    pub(super) fn store(self, ctx: &mut FnCtx<'_>, value: &Number, slot: &str) {
        let v = if self == Lane::F64 {
            value.f64(ctx)
        } else {
            value.i32(ctx)
        };
        ctx.block().store(self.ty(), &v, slot);
    }
    pub(super) fn load(self, ctx: &mut FnCtx<'_>, slot: &str) -> Number {
        let v = ctx.block().load(self.ty(), slot);
        match self {
            Lane::F64 => Number::F(v),
            Lane::I32 => Number::I(v),
            Lane::U32 => Number::U(v),
        }
    }
    /// The value local `id` enters the region with lies in this lane by its
    /// representation, so the entry needs no test of it.
    pub(super) fn holds(self, ctx: &FnCtx<'_>, id: u32) -> bool {
        match self {
            Lane::F64 => true,
            Lane::I32 => matches!(
                ctx.local_slot_reps.get(&id),
                Some(crate::expr::SlotRep::I32)
            ),
            Lane::U32 => {
                matches!(
                    ctx.local_slot_reps.get(&id),
                    Some(crate::expr::SlotRep::U32)
                ) || crate::expr::int64_local::holds_u32(ctx, id)
            }
        }
    }
}

impl Number {
    /// `l op r` in integers ([`Number::Exact`]), where both operands are held
    /// as integers and `range`, the exact result's, stays inside ±2^53.
    pub(super) fn exact(
        ctx: &mut FnCtx<'_>,
        op: BinaryOp,
        l: &Self,
        r: &Self,
        range: Option<(f64, f64)>,
    ) -> Option<Self> {
        const SAFE: f64 = (1u64 << 53) as f64;
        // A double read emits the whole tree; a longer sum stays a double.
        const MAX_OPS: u32 = 32;
        if !crate::expr::exact_local::enabled() {
            return None;
        }
        let (min, max) = range.filter(|(min, max)| *min > -SAFE && *max < SAFE)?;
        let size = |n: &Self| match n {
            Self::Exact { ops, .. } => *ops,
            _ => 0,
        };
        let ops = size(l) + size(r) + 1;
        if ops > MAX_OPS {
            return None;
        }
        let (a, b) = (l.low32()?.to_owned(), r.low32()?.to_owned());
        let low = match op {
            BinaryOp::Add => ctx.block().add(I32, &a, &b),
            BinaryOp::Sub => ctx.block().sub(I32, &a, &b),
            BinaryOp::Mul => ctx.block().mul(I32, &a, &b),
            _ => return None,
        };
        Some(Self::Exact {
            low,
            op,
            l: Box::new(l.clone()),
            r: Box::new(r.clone()),
            min,
            max,
            ops,
        })
    }
}
