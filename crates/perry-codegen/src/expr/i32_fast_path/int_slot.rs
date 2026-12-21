//! R-U32-LANE: a local held in an integer slot (`expr::int64_local`) as an
//! operand of the i32 chain, and `x >>> k` as the bits of its uint32.

use anyhow::Result;
use perry_hir::{BinaryOp, Expr};

use super::{
    can_lower_expr_as_i32_in_current_region, f64_exact_bits, integer_magnitude_bits,
    lower_expr_as_i32, FnCtx,
};

/// R-U32-LANE: a local in an integer slot (`int64_local`: an i64, or a
/// uint32's bits) as an operand of any chain operator. The facts prove its
/// value the exact integer of the slot, so its low 32 bits are the lane and
/// its interval is the bound the 2^53 rule wants: `(s + u[i]) >>> 0` with `s`
/// a uint32 is a 33-bit sum, one wrapping `add i32`. Only as an operand: a
/// bare read of the local is no chain, since its value may be no int32.
pub(super) fn int_slot_operand_bits(ctx: &FnCtx<'_>, e: &Expr) -> Option<u32> {
    let Expr::LocalGet(id) = e else {
        return None;
    };
    let range = crate::expr::int64_local::range(ctx, *id)?;
    f64_exact_bits(integer_magnitude_bits(range.min).max(integer_magnitude_bits(range.max)))
}

/// `x >>> k` as the i32 bits of its uint32, when `x` and `k` are i32 chain
/// operands; `None` for every other expression, which emits nothing.
pub(crate) fn lower_ushr_u32(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<Option<String>> {
    if !matches!(
        e,
        Expr::Binary {
            op: BinaryOp::UShr,
            ..
        }
    ) || !can_lower_expr_as_i32_in_current_region(ctx, e)
    {
        return Ok(None);
    }
    lower_expr_as_i32(ctx, e).map(Some)
}
