//! A call to a host-implemented `declare function`.

use anyhow::Result;
use perry_hir::types::Type as HirType;
use perry_hir::{CallArg, Expr};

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
    Ok(result(ctx, &word, return_type))
}

/// `name(...list)`: the arguments are known only at run time, so they cross as one array.
pub(crate) fn lower_spread(
    ctx: &mut FnCtx<'_>,
    name: &str,
    args: &[CallArg],
    return_type: &HirType,
) -> Result<String> {
    let symbol = crate::web_ffi::spread_symbol(name);
    ctx.pending_declares.push((symbol.clone(), I64, vec![I64]));
    crate::expr::call_spread::bundle_args_rooted(ctx, args, false, |ctx, array| {
        let array = crate::expr::nanbox_pointer_inline(ctx.block(), array);
        let array = ctx.block().bitcast_double_to_i64(&array);
        let word = ctx.block().call(I64, &symbol, &[(I64, &array)]);
        Ok(result(ctx, &word, return_type))
    })
}

fn result(ctx: &mut FnCtx<'_>, word: &str, return_type: &HirType) -> String {
    if matches!(return_type, HirType::Void) {
        crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
    } else {
        ctx.block().bitcast_i64_to_double(word)
    }
}
