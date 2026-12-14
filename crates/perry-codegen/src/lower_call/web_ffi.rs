//! A call to a host-implemented `declare function`.

use anyhow::Result;
use perry_hir::types::Type as HirType;
use perry_hir::Expr;

use crate::expr::FnCtx;
use crate::types::I64;

pub(super) fn lower(
    ctx: &mut FnCtx<'_>,
    name: &str,
    args: &[Expr],
    return_type: &HirType,
) -> Result<String> {
    let (lowered, group) = super::lower_call_args_rooted(ctx, args)?;
    let words: Vec<String> = lowered
        .iter()
        .map(|value| ctx.block().bitcast_double_to_i64(value))
        .collect();
    let operands: Vec<_> = words.iter().map(|word| (I64, word.as_str())).collect();
    let symbol = crate::web_ffi::symbol(name, words.len());
    ctx.pending_declares
        .push((symbol.clone(), I64, vec![I64; words.len()]));
    let word = ctx.block().call(I64, &symbol, &operands);
    group.release(ctx);
    Ok(if matches!(return_type, HirType::Void) {
        crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
    } else {
        ctx.block().bitcast_i64_to_double(&word)
    })
}
