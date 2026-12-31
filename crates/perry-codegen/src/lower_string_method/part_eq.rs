//! `===` of a part of a string, decided without building the part.
//!
//! * `s[i] === "c"` for a one-byte literal compares the byte
//!   (`char_code_at::lower_index_is_inline`).
//! * `s.slice(a, b) === t`, `s.substring(a, b) === t` and
//!   `s.substr(a, n) === t` compare `t` with the bytes of `s` in place
//!   (runtime `string/compare/range_eq.rs`). Operands whose evaluation is the
//!   builtin's answer "undecided" and take the ordinary call and `js_eq`.
//!
//! The receiver's declared type only selects these routes. The tag tests of
//! the calls they replace decide, and the slow arm is the ordinary lowering
//! on the evaluated operands, so a wrong annotation changes no answer.

use crate::lower_call::property_get::StringMethodCall;
use anyhow::Result;
use perry_hir::Expr;

use super::{
    EntryGuard, StringProof, certified_string_proof, emit_string_entry_call, lower_string_receiver,
    string_proof_for,
};
use crate::expr::{FnCtx, lower_expr};
use crate::rooting::{Repr, open_rooted_group, operand_may_collect};
use crate::type_analysis::{is_string_expr, receiver_class_name, static_type_of};
use crate::types::{DOUBLE, I1, I32, I64};

/// The `i1` of `left === right` when one side is a part of a string this
/// module decides in place.
pub(crate) fn try_lower_strict_eq(
    ctx: &mut FnCtx<'_>,
    left: &Expr,
    right: &Expr,
) -> Result<Option<String>> {
    if !crate::expr::static_string_lowering_enabled() {
        return Ok(None);
    }
    if let Some(bit) = try_index(ctx, left, right)? {
        return Ok(Some(bit));
    }
    if let Some(bit) = try_range(ctx, left, right, true)? {
        return Ok(Some(bit));
    }
    try_range(ctx, right, left, false)
}

/// Does `e` usually hold a string: proven, or declared one (`string`, a
/// literal, either with `null` and `undefined`)?
fn is_claimed_string(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    use perry_hir::types::Type;
    let string = |t: &Type| matches!(t, Type::String | Type::StringLiteral(_));
    is_string_expr(ctx, e)
        || static_type_of(ctx, e).is_some_and(|ty| match &ty {
            Type::Union(members) => {
                members.iter().any(string)
                    && members
                        .iter()
                        .all(|m| string(m) || matches!(m, Type::Null | Type::Void))
            }
            ty => string(ty),
        })
}

fn try_index(ctx: &mut FnCtx<'_>, left: &Expr, right: &Expr) -> Result<Option<String>> {
    // The literal has no evaluation effects: either side may hold it.
    let ((Expr::IndexGet { object, index, .. }, Expr::String(lit))
    | (Expr::String(lit), Expr::IndexGet { object, index, .. })) = (left, right)
    else {
        return Ok(None);
    };
    let &[unit] = lit.as_bytes() else {
        return Ok(None);
    };
    // A string key is a property name, never an index the inline arm takes.
    if !is_claimed_string(ctx, object) || is_string_expr(ctx, index) {
        return Ok(None);
    }
    let operands = std::slice::from_ref(index.as_ref());
    let entry = crate::expr::index_get::string_index_entry(ctx, index);
    crate::expr::with_character_read(ctx, object, operands, |ctx| {
        crate::rooting::with_operands_rooted(
            ctx,
            &[object.as_ref(), index.as_ref()],
            |ctx, vals| {
                let (recv, idx) = (vals[0].clone(), vals[1].clone());
                Ok(super::char_code_at::lower_index_is_inline(
                    ctx, object, &recv, &idx, entry, unit,
                ))
            },
        )
    })
}

/// The runtime predicate of `property`, or `None` when the method is none of
/// the three.
fn range_entry(property: &str) -> Option<&'static str> {
    Some(match property {
        "slice" => "js_string_slice_eq",
        "substring" => "js_string_substring_eq",
        "substr" => "js_string_substr_eq",
        _ => return None,
    })
}

fn try_range(
    ctx: &mut FnCtx<'_>,
    part: &Expr,
    other: &Expr,
    part_first: bool,
) -> Result<Option<String>> {
    let Expr::Call {
        callee,
        args,
        callee_text,
        ..
    } = part
    else {
        return Ok(None);
    };
    let Expr::PropertyGet {
        object, property, ..
    } = callee.as_ref()
    else {
        return Ok(None);
    };
    let Some(entry) = range_entry(property) else {
        return Ok(None);
    };
    // `other` is read once, at its source position. Only a value no call can
    // change stays right when the ordinary call runs user code after it.
    let other_fixed = match other {
        Expr::String(_) => true,
        Expr::LocalGet(_) => {
            !crate::expr::method_site::args_may_observe_lookup(ctx, std::slice::from_ref(other))
                && !operand_may_collect(ctx, other)
        }
        _ => false,
    };
    // A build with call locations keeps the ordinary call, which records them.
    let proven = is_string_expr(ctx, object);
    if !other_fixed
        || ctx.strings.debug_locations_enabled()
        || crate::builtin_proto::string_entry(property, args.len()).is_none()
        || !(proven || is_claimed_string(ctx, object) && receiver_class_name(ctx, object).is_none())
        || crate::lower_call::property_get::patched_proto::guards(ctx, object, property)
    {
        return Ok(None);
    }
    for arg in args {
        crate::expr::downgrade_buffer_aliases_in_expr(
            ctx,
            arg,
            crate::native_value::MaterializationReason::UnknownCallEscape,
        );
    }
    let certified = certified_string_proof(ctx, callee, args).is_some();
    let pre_read = !certified && string_proof_for(ctx, property, args) == StringProof::EntryPreRead;

    let operands_collect = args.iter().any(|a| operand_may_collect(ctx, a));
    let mut group = open_rooted_group(2);
    let other_first = if part_first {
        None
    } else {
        let value = lower_expr(ctx, other)?;
        let collects = operands_collect || operand_may_collect(ctx, object);
        Some(group.adopt_emitted(ctx, Repr::Boxed, &value, collects))
    };
    let recv = lower_string_receiver(ctx, object, property, args)?;
    let recv = group.adopt_emitted(ctx, Repr::Boxed, &recv, operands_collect);
    // The method is read before its arguments run.
    let patched = (!certified).then(|| {
        crate::builtin_proto::emit_patched_test(ctx, crate::builtin_proto::BuiltinProto::String)
    });
    let (values, arg_group) = crate::lower_call::lower_call_args_rooted(ctx, args)?;
    let recv = group.reread_emitted(ctx, recv);
    let other = match other_first {
        Some(value) => group.reread_emitted(ctx, value),
        None => lower_expr(ctx, other)?,
    };

    let slow = ctx.new_cold_block("parteq.slow");
    let merge = ctx.new_block("parteq.merge");
    let slow_label = ctx.block_label(slow);
    let merge_label = ctx.block_label(merge);
    if let Some(patched) = &patched {
        let fast = ctx.new_block("parteq.fast");
        let fast_label = ctx.block_label(fast);
        ctx.block().cond_br(patched, &slow_label, &fast_label);
        ctx.current_block = fast;
    }
    let undefined = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    let arg = |i: usize| values.get(i).unwrap_or(&undefined).as_str();
    let decided = ctx.block().call(
        I32,
        entry,
        &[
            (DOUBLE, recv.as_str()),
            (DOUBLE, arg(0)),
            (DOUBLE, arg(1)),
            (DOUBLE, other.as_str()),
        ],
    );
    let fast_bit = ctx.block().icmp_sgt(I32, &decided, "0");
    let undecided = ctx.block().icmp_slt(I32, &decided, "0");
    let fast_pred = ctx.block().label.clone();
    ctx.block().cond_br(&undecided, &slow_label, &merge_label);

    ctx.current_block = slow;
    let mut held = open_rooted_group(1);
    let other = held.adopt_emitted(ctx, Repr::Boxed, &other, true);
    let pre_read = patched.as_deref().filter(|_| pre_read);
    let value = if certified {
        let guard = EntryGuard::Certified;
        emit_string_entry_call(ctx, object, property, &recv, &values, guard, None)?
    } else if proven {
        let guard = EntryGuard::from_pre_read(pre_read);
        emit_string_entry_call(ctx, object, property, &recv, &values, guard, None)?
    } else {
        let enclosing = ctx.strings.replace_pending_callee_text(callee_text.clone());
        let value = crate::lower_call::property_get::emit_tag_guarded_string_call(
            ctx,
            StringMethodCall {
                object,
                property,
                args,
                call_byte_offset: 0,
            },
            &recv,
            &values,
            pre_read,
            None,
        );
        ctx.strings.replace_pending_callee_text(enclosing);
        value?
    };
    let other = held.reread_emitted(ctx, other);
    let value_bits = ctx.block().bitcast_double_to_i64(&value);
    let other_bits = ctx.block().bitcast_double_to_i64(&other);
    let equal = ctx
        .block()
        .call(I64, "js_eq", &[(I64, &value_bits), (I64, &other_bits)]);
    let slow_bit = ctx
        .block()
        .icmp_eq(I64, &equal, crate::nanbox::TAG_TRUE_I64);
    held.release(ctx);
    let slow_pred = ctx.block().label.clone();
    ctx.block().br(&merge_label);

    ctx.current_block = merge;
    let bit = ctx
        .block()
        .phi(I1, &[(&fast_bit, &fast_pred), (&slow_bit, &slow_pred)]);
    arg_group.release(ctx);
    group.release(ctx);
    Ok(Some(bit))
}

#[cfg(test)]
#[path = "part_eq_tests.rs"]
mod tests;
