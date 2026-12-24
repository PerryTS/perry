//! The integer lanes of an indexed-owner region (`indexed_owner_loop`): how a
//! scalar the region writes is carried (R-U32-LANE: a uint32 written by `>>>`
//! is its bits, read unsigned), and `+ - *` of integer operands whose exact
//! result stays inside ±2^53 as one wrapping i32 operation. `PERRY_U32_LANE=0`
//! turns both off (`exact_local::enabled`).

use perry_hir::{BinaryOp, Expr};

use super::Number;
use crate::expr::FnCtx;
use crate::types::{DOUBLE, I32, I64};

/// How a scalar the region writes is carried between iterations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lane {
    F64,
    /// Every write is an int32 (`& | ^ << >>`, `Math.imul`).
    I32,
    /// R-U32-LANE: every write is a uint32 (`>>>`): its bits, read unsigned.
    U32,
    /// R-REGION-SUM: every value is an integer in `[min, max]`, inside ±2^53.
    I64 {
        min: i64,
        max: i64,
    },
}
impl Lane {
    /// The lane of a scalar that lives in the region's body.
    pub(super) fn of_sum(p: &super::Plan, id: u32) -> Self {
        p.sums.get(&id).map_or(Lane::F64, |(min, max)| Lane::I64 {
            min: *min as i64,
            max: *max as i64,
        })
    }
    /// R-REGION-INT-REP: the lane of a local the body declares, where its
    /// initializer and every write give a value of one integer lane. `slots`:
    /// the lanes settled before it.
    pub(super) fn of_let(
        p: &super::Plan,
        id: u32,
        slots: &std::collections::BTreeMap<u32, (String, Self)>,
    ) -> Self {
        let writes = p.int_writes.get(&id).copied().unwrap_or(Lane::F64);
        if !super::int_rep() || !matches!(writes, Lane::I32 | Lane::U32) {
            return Lane::F64;
        }
        let fits = match p.inits.get(&id) {
            Some(Expr::Integer(n)) if writes == Lane::U32 => u32::try_from(*n).is_ok(),
            Some(Expr::Integer(n)) => i32::try_from(*n).is_ok(),
            Some(Expr::LocalGet(from)) => match slots.get(from) {
                Some((_, Lane::I64 { min, max })) if writes == Lane::U32 => {
                    u32::try_from(*min).is_ok() && u32::try_from(*max).is_ok()
                }
                Some((_, Lane::I64 { min, max })) => {
                    i32::try_from(*min).is_ok() && i32::try_from(*max).is_ok()
                }
                lane => lane.is_some_and(|(_, lane)| *lane == writes),
            },
            Some(init) => Self::of_write(init) == writes,
            None => false,
        };
        if fits {
            writes
        } else {
            Lane::F64
        }
    }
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
            }
            | Expr::MathImul(..) => Lane::I32,
            Expr::Binary {
                op: BinaryOp::UShr, ..
            } if crate::expr::exact_local::enabled() => Lane::U32,
            _ => Lane::F64,
        }
    }
    pub(super) fn ty(self) -> crate::types::LlvmType {
        match self {
            Lane::F64 => DOUBLE,
            Lane::I64 { .. } => I64,
            Lane::I32 | Lane::U32 => I32,
        }
    }
    pub(super) fn store(self, ctx: &mut FnCtx<'_>, value: &Number, slot: &str) {
        let v = match self {
            Lane::F64 => value.f64(ctx),
            Lane::I64 { .. } => value.wide(ctx),
            Lane::I32 | Lane::U32 => value.i32(ctx),
        };
        ctx.block().store(self.ty(), &v, slot);
    }
    pub(super) fn load(self, ctx: &mut FnCtx<'_>, slot: &str) -> Number {
        let v = ctx.block().load(self.ty(), slot);
        match self {
            Lane::F64 => Number::F(v),
            Lane::I32 => Number::I(v),
            Lane::U32 => Number::U(v),
            Lane::I64 { min, max } => Number::Wide {
                low: ctx.block().trunc(I64, &v, I32),
                wide: v,
                min: min as f64,
                max: max as f64,
            },
        }
    }
    /// R-REGION-INT-REP: the lane of a local the function holds in an integer
    /// slot ([`super::integer_slot`]): the integer of that slot. Every value
    /// the local takes is one of its representation, inside the region as
    /// outside, so each write converts as the ordinary store into the slot
    /// does and no iteration rebuilds a double of it.
    pub(super) fn of_slot(ctx: &FnCtx<'_>, id: u32) -> Option<Self> {
        if !super::integer_slot(ctx, id) {
            return None;
        }
        if let Some(range) = crate::expr::int64_local::range(ctx, id) {
            return Some(Lane::I64 {
                min: range.min,
                max: range.max,
            });
        }
        match ctx.local_slot_reps.get(&id) {
            Some(crate::expr::SlotRep::I32) => Some(Lane::I32),
            Some(crate::expr::SlotRep::U32) => Some(Lane::U32),
            _ => None,
        }
    }
    /// The value local `id` enters the region with lies in this lane by its
    /// representation, so the entry needs no test of it.
    pub(super) fn holds(self, ctx: &FnCtx<'_>, id: u32) -> bool {
        match self {
            Lane::F64 | Lane::I64 { .. } => true,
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
