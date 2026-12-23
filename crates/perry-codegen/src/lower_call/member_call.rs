//! `recv.m(..args)` where the facts prove the member is the realm's built-in
//! of one receiver family (`perry_hir::folded_call::SITE_ARRAY_MEMBER`, ..):
//! the built-in's direct call, with no member lookup and no other arm.
//!
//! The proof is the solver's `NativeMember` verdict over every receiver
//! value: each is an object of the family, owns no such key, keeps its
//! intrinsic prototype, and no builtin prototype is written under the key.
//! The member read is then a data property of a locked prototype, so it is
//! unobservable and the call is receiver, arguments, built-in (13.3.6.1).
//!
//! R4: where the receiver may also be `null` or `undefined`
//! (`.._OR_NULLISH`), the member read throws for those before the argument
//! list is evaluated: the receiver is tested between the two, and that edge
//! is the complete read, which does not return.

use crate::expr::{i32_bool_to_nanbox, lower_expr, unbox_to_i64, FnCtx};
use crate::rooting;
use crate::types::{DOUBLE, I32, I64};
use anyhow::Result;
use perry_hir::folded_call::{self, Site};
use perry_hir::Expr;

/// The nullish test a proven member call makes between its receiver and its
/// arguments: `Some(offset)` where a receiver may be `null` or `undefined`.
pub(crate) type NullishEdge = Option<u32>;

/// Lower `operands` (the receiver first) as a rooted group, with the
/// receiver's nullish test, if any, before the arguments.
pub(crate) fn with_receiver_tested<'f, R>(
    ctx: &mut FnCtx<'f>,
    property: &str,
    nullish: NullishEdge,
    operands: &[&Expr],
    body: impl FnOnce(&mut FnCtx<'f>, &[String]) -> Result<R>,
) -> Result<R> {
    let Some(offset) = nullish else {
        return rooting::with_operands_rooted(ctx, operands, body);
    };
    let mut receiver = true;
    rooting::with_operands_rooted_lowered(
        ctx,
        operands,
        |ctx, e| {
            let value = lower_expr(ctx, e)?;
            if std::mem::take(&mut receiver) {
                crate::expr::wpfacts_access::emit_nullish_throw_test(
                    ctx, e, &value, property, offset, None,
                );
            }
            Ok((value, ()))
        },
        |ctx, vals, _| body(ctx, vals),
    )
}

pub(crate) fn try_lower(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    args: &[Expr],
) -> Result<Option<String>> {
    let Expr::PropertyGet {
        object,
        property,
        byte_offset,
        ..
    } = callee
    else {
        return Ok(None);
    };
    if ctx.wpfacts_off || !folded_call::named_callee(callee) {
        return Ok(None);
    }
    let Some(&flags) = ctx
        .wpfacts
        .method_sites
        .get(&(Site::Callee(*byte_offset), property.clone()))
    else {
        return Ok(None);
    };
    let has = |bit: u16| flags & bit != 0;
    let edge = |exact: u16| (!has(exact)).then_some(*byte_offset);
    if (has(folded_call::SITE_ARRAY_MEMBER) || has(folded_call::SITE_ARRAY_MEMBER_OR_NULLISH))
        && crate::lower_array_method::has_direct_form(property, args.len())
    {
        let nullish = edge(folded_call::SITE_ARRAY_MEMBER);
        return crate::lower_array_method::lower_array_member(ctx, object, property, args, nullish)
            .map(Some);
    }
    if has(folded_call::SITE_MAP_MEMBER_OR_NULLISH)
        && folded_call::direct_map_call(callee, args.len())
    {
        let operands: Vec<_> = std::iter::once(object.as_ref()).chain(args).collect();
        let nullish = edge(folded_call::SITE_MAP);
        return with_receiver_tested(ctx, property, nullish, &operands, |ctx, vals| {
            let blk = ctx.block();
            let map = unbox_to_i64(blk, &vals[0]);
            Ok(Some(super::property_get::emit_map_kind_entry(
                blk,
                property,
                &map,
                &vals[1..],
            )))
        });
    }
    if has(folded_call::SITE_SET_MEMBER_OR_NULLISH)
        && matches!(
            (property.as_str(), args.len()),
            ("has" | "delete" | "add", 1)
        )
    {
        let operands = [object.as_ref(), &args[0]];
        let nullish = edge(folded_call::SITE_SET);
        return with_receiver_tested(ctx, property, nullish, &operands, |ctx, vals| {
            let blk = ctx.block();
            let set = unbox_to_i64(blk, &vals[0]);
            let operands = [(I64, set.as_str()), (DOUBLE, vals[1].as_str())];
            if property == "add" {
                // `add` returns the receiver, re-read below the call.
                return Ok(Some(rooting::with_rooted_group(ctx, 1, |ctx, group| {
                    let recv = group.adopt_emitted(ctx, rooting::Repr::Boxed, &vals[0], true);
                    ctx.block().call_void("js_set_add", &operands);
                    Ok(group.reread_emitted(ctx, recv))
                })?));
            }
            let entry = if property == "has" {
                "js_set_has"
            } else {
                "js_set_delete"
            };
            let found = blk.call(I32, entry, &operands);
            Ok(Some(i32_bool_to_nanbox(blk, &found)))
        });
    }
    Ok(None)
}
