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

use crate::expr::{FnCtx, i32_bool_to_nanbox, lower_expr, nanbox_pointer_inline, unbox_to_i64};
use crate::rooting;
use crate::types::{DOUBLE, I32, I64};
use anyhow::Result;
use perry_hir::Expr;
use perry_hir::folded_call::{self, Site};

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
    if has(folded_call::SITE_TYPED_ARRAY_MEMBER_OR_NULLISH)
        && typed_array_entry(property).is_some_and(|arity| args.len() <= arity)
    {
        let operands: Vec<_> = std::iter::once(object.as_ref()).chain(args).collect();
        let nullish = edge(folded_call::SITE_TYPED_ARRAY);
        return with_receiver_tested(ctx, property, nullish, &operands, |ctx, vals| {
            let vals = witnessed(ctx, property, vals)?;
            Ok(Some(emit_typed_array_entry(ctx, property, &vals)))
        });
    }
    Ok(None)
}

/// The most arguments of the `%TypedArray%.prototype` method `name` whose
/// body has an entry [`emit_typed_array_entry`] calls. Each entry converts
/// its arguments in the order of the specification, tests the receiver's
/// buffer again after them and looks no member up.
fn typed_array_entry(name: &str) -> Option<usize> {
    match name {
        "sort" => Some(1),
        "set" | "subarray" | "slice" => Some(2),
        "fill" | "copyWithin" => Some(3),
        _ => None,
    }
}

/// Check mode: the receiver of a proven typed-array call is a typed array
/// whose `name` is the built-in. The test may collect, so the operands are
/// read again after it.
fn witnessed(ctx: &mut FnCtx<'_>, name: &str, vals: &[String]) -> Result<Vec<String>> {
    if !crate::verify_facts::enabled() {
        crate::method_site::witness_typed_array_member(ctx, &vals[0], name);
        return Ok(vals.to_vec());
    }
    rooting::with_rooted_group(ctx, vals.len(), |ctx, group| {
        let held: Vec<_> = vals
            .iter()
            .map(|v| group.adopt_emitted(ctx, rooting::Repr::Boxed, v, true))
            .collect();
        crate::method_site::witness_typed_array_member(ctx, &vals[0], name);
        Ok(held
            .into_iter()
            .map(|v| group.reread_emitted(ctx, v))
            .collect())
    })
}

/// `vals[0].name(..vals[1..])`, `vals[0]` a typed array and `name` a method
/// [`typed_array_entry`] names.
fn emit_typed_array_entry(ctx: &mut FnCtx<'_>, name: &str, vals: &[String]) -> String {
    let blk = ctx.block();
    let ta = unbox_to_i64(blk, &vals[0]);
    let undefined = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    let zero = crate::nanbox::double_literal(0.0);
    let arg = |i: usize, absent: &str| vals.get(i).cloned().unwrap_or_else(|| absent.to_string());
    let given = |i: usize| if vals.len() > i { "1" } else { "0" };
    let result = match name {
        "set" => {
            let (source, offset) = (arg(1, &undefined), arg(2, &zero));
            let operands = [(I64, ta.as_str()), (DOUBLE, &source), (DOUBLE, &offset)];
            return blk.call(DOUBLE, "js_typed_array_set_from", &operands);
        }
        "subarray" => {
            let (begin, end) = (arg(1, &undefined), arg(2, &undefined));
            let operands = [
                (I64, ta.as_str()),
                (I32, given(1)),
                (DOUBLE, &begin),
                (I32, given(2)),
                (DOUBLE, &end),
            ];
            blk.call(I64, "js_typed_array_subarray", &operands)
        }
        "slice" => {
            let (start, end) = (arg(1, &undefined), arg(2, &undefined));
            let operands = [(I64, ta.as_str()), (DOUBLE, &start), (DOUBLE, &end)];
            blk.call(I64, "js_typed_array_slice_value", &operands)
        }
        "fill" => {
            let (value, start, end) = (arg(1, &undefined), arg(2, &undefined), arg(3, &undefined));
            let operands = [
                (I64, ta.as_str()),
                (DOUBLE, &value),
                (I32, given(2)),
                (DOUBLE, &start),
                (I32, given(3)),
                (DOUBLE, &end),
            ];
            blk.call(I64, "js_typed_array_fill", &operands)
        }
        "copyWithin" => {
            let (target, start, end) = (arg(1, &undefined), arg(2, &zero), arg(3, &undefined));
            let operands = [
                (I64, ta.as_str()),
                (DOUBLE, &target),
                (DOUBLE, &start),
                (DOUBLE, &end),
            ];
            blk.call(I64, "js_typed_array_copy_within", &operands)
        }
        "sort" if vals.len() == 1 => {
            blk.call(I64, "js_typed_array_sort_default", &[(I64, ta.as_str())])
        }
        "sort" => {
            // The comparator is tested before the receiver (23.2.3.29).
            let cmp = blk.call(I64, "js_validate_array_comparator", &[(DOUBLE, &vals[1])]);
            let operands = [(I64, ta.as_str()), (I64, cmp.as_str())];
            blk.call(I64, "js_typed_array_sort_with_comparator", &operands)
        }
        _ => unreachable!("typed_array_entry"),
    };
    nanbox_pointer_inline(ctx.block(), &result)
}
