//! A call to a host-implemented `declare function`.

use anyhow::Result;
use perry_hir::types::Type as HirType;
use perry_hir::Expr;

use crate::expr::FnCtx;
use crate::types::I64;

pub(super) fn lower(
    ctx: &mut FnCtx<'_>,
    symbol: &str,
    arity: usize,
    args: &[Expr],
    return_type: &HirType,
) -> Result<String> {
    let (lowered, group) = super::lower_call_args_rooted(ctx, args)?;
    // One signature per import: extra arguments are dropped, missing ones are `undefined`.
    let words: Vec<String> = (0..arity)
        .map(|i| match lowered.get(i) {
            Some(value) => ctx.block().bitcast_double_to_i64(value),
            None => crate::nanbox::TAG_UNDEFINED_I64.to_string(),
        })
        .collect();
    let operands: Vec<_> = words.iter().map(|word| (I64, word.as_str())).collect();
    ctx.pending_declares
        .push((symbol.to_string(), I64, vec![I64; arity]));
    let word = ctx.block().call(I64, symbol, &operands);
    group.release(ctx);
    Ok(if matches!(return_type, HirType::Void) {
        crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
    } else {
        ctx.block().bitcast_i64_to_double(&word)
    })
}
