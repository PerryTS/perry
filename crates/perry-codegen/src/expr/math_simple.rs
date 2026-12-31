//! IsNaN..MapNew: Math/Map/Set/WebAssembly/JsonStringify helpers.
//!
//! Extracted from `expr/mod.rs` to keep that file under the 2000-line cap.
//! Pure mechanical move — match arm bodies are verbatim copies, called from
//! `lower_expr`'s outer dispatch.

use crate::expr::NumberKeyFallback;
use crate::expr::NumberKeySelected;
use crate::expr::TypedValueFallback;
use crate::expr::TypedValueSelected;
use crate::expr::i32_fast_path::I32LoweringFacts;
use anyhow::Result;
use perry_hir::types::Type as HirType;
use perry_hir::{BinaryOp, Expr};

use crate::rooting::{RootedGroup, operand_may_collect, with_operands_rooted, with_rooted_group};
use crate::type_analysis::{map_static_type_args, string_value_is_runtime_guaranteed};
use crate::types::{DOUBLE, F32, I1, I32, I64};

use super::{
    FnCtx, can_lower_expr_as_i32, imul_operand_i32_lowerable_in_current_region, lower_expr,
    lower_expr_native, lower_imul_operand_i32, lower_math_operand, nanbox_pointer_inline,
    nanbox_string_inline, record_collection_number_key_fallback,
    record_collection_number_key_selected, record_collection_string_key_fallback,
    record_collection_string_key_selected, record_collection_string_key_value_selected,
    record_collection_typed_value_fallback, record_collection_typed_value_selected,
    unbox_cell_or_zero, unbox_collection_receiver, unbox_str_handle,
};

fn is_static_string_number_map(ctx: &FnCtx<'_>, map: &Expr) -> bool {
    matches!(
        map_static_type_args(ctx, map),
        Some([
            HirType::String | HirType::StringLiteral(_),
            HirType::Number | HirType::Int32
        ])
    )
}

fn is_static_string_i32_map(ctx: &FnCtx<'_>, map: &Expr) -> bool {
    matches!(
        map_static_type_args(ctx, map),
        Some([HirType::String | HirType::StringLiteral(_), HirType::Int32])
    )
}

pub(super) fn is_perry_u32_type(ctx: &FnCtx<'_>, ty: &HirType) -> bool {
    match ty {
        HirType::Named(name) if name == "PerryU32" => true,
        HirType::Named(name) => ctx
            .type_aliases
            .get(name)
            .is_some_and(|alias| is_perry_u32_type(ctx, alias)),
        _ => false,
    }
}

fn is_static_string_u32_map(ctx: &FnCtx<'_>, map: &Expr) -> bool {
    match map_static_type_args(ctx, map) {
        Some([HirType::String | HirType::StringLiteral(_), value_ty]) => {
            is_perry_u32_type(ctx, value_ty)
        }
        _ => false,
    }
}

pub(super) fn is_perry_f32_type(ctx: &FnCtx<'_>, ty: &HirType) -> bool {
    match ty {
        HirType::Named(name) if name == "PerryF32" => true,
        HirType::Named(name) => ctx
            .type_aliases
            .get(name)
            .is_some_and(|alias| is_perry_f32_type(ctx, alias)),
        _ => false,
    }
}

fn is_static_string_f32_map(ctx: &FnCtx<'_>, map: &Expr) -> bool {
    match map_static_type_args(ctx, map) {
        Some([HirType::String | HirType::StringLiteral(_), value_ty]) => {
            is_perry_f32_type(ctx, value_ty)
        }
        _ => false,
    }
}

fn is_static_string_boolean_map(ctx: &FnCtx<'_>, map: &Expr) -> bool {
    matches!(
        map_static_type_args(ctx, map),
        Some([
            HirType::String | HirType::StringLiteral(_),
            HirType::Boolean
        ])
    )
}

fn is_static_string_string_map(ctx: &FnCtx<'_>, map: &Expr) -> bool {
    matches!(
        map_static_type_args(ctx, map),
        Some([
            HirType::String | HirType::StringLiteral(_),
            HirType::String | HirType::StringLiteral(_)
        ])
    )
}

pub(super) fn can_lower_i32_for_collection_value(ctx: &FnCtx<'_>, value: &Expr) -> bool {
    can_lower_expr_as_i32(
        value,
        I32LoweringFacts {
            i32_slots: &ctx.i32_counter_slots,
            flat_const_arrays: ctx.flat_const_arrays,
            array_row_aliases: &ctx.array_row_aliases,
            integer_locals: ctx.integer_locals,
            const_number_locals: &ctx.const_number_locals,
            clamp3_fns: ctx.clamp3_functions,
            clamp_u8_fns: ctx.clamp_u8_functions,
            integer_returning_fns: ctx.integer_returning_functions,
            i32_identity_fns: ctx.i32_identity_functions,
            unsigned_locals: ctx.unsigned_i32_locals,
        },
    )
}

fn can_use_string_i32_map_value(ctx: &FnCtx<'_>, value: &Expr) -> bool {
    can_lower_i32_for_collection_value(ctx, value)
}

fn can_use_string_u32_map_value(ctx: &FnCtx<'_>, value: &Expr) -> bool {
    match value {
        Expr::Integer(n) => *n >= 0 && u32::try_from(*n).is_ok(),
        Expr::Binary {
            op: BinaryOp::UShr,
            left,
            right,
            ..
        } => {
            can_lower_i32_for_collection_value(ctx, left)
                && can_lower_i32_for_collection_value(ctx, right)
        }
        Expr::Uint8ArrayGet { .. }
        | Expr::BufferIndexGet { .. }
        | Expr::Uint8ArrayLength(_)
        | Expr::BufferLength(_) => true,
        Expr::LocalGet(id) => ctx.unsigned_i32_locals.contains(id),
        _ => false,
    }
}

pub(super) fn literal_f64(expr: &Expr) -> Option<f64> {
    match expr {
        Expr::Integer(n) => Some(*n as f64),
        Expr::Number(n) => Some(*n),
        _ => None,
    }
}

fn f32_roundtrips_exact(value: f64) -> bool {
    let narrowed = value as f32;
    (narrowed as f64).to_bits() == value.to_bits()
}

fn can_use_string_f32_map_value(value: &Expr) -> bool {
    literal_f64(value).is_some_and(f32_roundtrips_exact)
}

fn can_use_string_boolean_map_value(ctx: &FnCtx<'_>, value: &Expr) -> bool {
    match value {
        Expr::Bool(_) => true,
        Expr::LocalGet(id) => {
            ctx.i1_local_slots.contains_key(id)
                && !ctx.closure_captures.contains_key(id)
                && !ctx.boxed_vars.contains(id)
                && !ctx.module_globals.contains_key(id)
        }
        _ => false,
    }
}

pub(super) fn is_static_string_key_map(ctx: &FnCtx<'_>, map: &Expr) -> bool {
    matches!(
        map_static_type_args(ctx, map),
        Some([HirType::String | HirType::StringLiteral(_), _])
    )
}

pub(super) fn is_static_number_key_map(ctx: &FnCtx<'_>, map: &Expr) -> bool {
    matches!(
        map_static_type_args(ctx, map),
        Some([HirType::Number | HirType::Int32, _])
    )
}

fn is_static_number_string_map(ctx: &FnCtx<'_>, map: &Expr) -> bool {
    matches!(
        map_static_type_args(ctx, map),
        Some([
            HirType::Number | HirType::Int32,
            HirType::String | HirType::StringLiteral(_)
        ])
    )
}

fn guarded_map_number_key_set(
    ctx: &mut FnCtx<'_>,
    map_handle: &str,
    key_box: &str,
    value_box: &str,
) -> String {
    let guard_raw = ctx
        .block()
        .call(I32, "js_typed_f64_arg_guard", &[(DOUBLE, key_box)]);
    let guard = ctx.block().icmp_ne(I32, &guard_raw, "0");
    let fast_idx = ctx.new_block("map_number_key.set.fast");
    let fallback_idx = ctx.new_cold_block("map_number_key.set.fallback");
    let merge_idx = ctx.new_block("map_number_key.set.merge");
    let fast_label = ctx.block_label(fast_idx);
    let fallback_label = ctx.block_label(fallback_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().cond_br(&guard, &fast_label, &fallback_label);

    ctx.current_block = fast_idx;
    let key_raw = ctx
        .block()
        .call(DOUBLE, "js_typed_f64_arg_to_raw", &[(DOUBLE, key_box)]);
    let fast_value = ctx.block().call(
        I64,
        "js_map_set_number_key",
        &[(I64, map_handle), (DOUBLE, &key_raw), (DOUBLE, value_box)],
    );
    record_collection_number_key_selected(
        ctx,
        "MapSet",
        "collection_number_key.map_set",
        &key_raw,
        NumberKeySelected {
            receiver_kind: "map",
            fact_suffix: "number_key_helper",
            helper: "js_map_set_number_key",
            key_label: "key",
        },
    );
    let after_fast = ctx.block().label.clone();
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    ctx.current_block = fallback_idx;
    let fallback_value = ctx.block().call(
        I64,
        "js_map_set",
        &[(I64, map_handle), (DOUBLE, key_box), (DOUBLE, value_box)],
    );
    record_collection_number_key_fallback(
        ctx,
        "MapSet",
        "collection_number_key.map_set_generic",
        key_box,
        NumberKeyFallback {
            receiver_kind: "map",
            fact_suffix: "number_key_helper",
            helper: "js_map_set",
            reason: "runtime_key_guard_failed",
            key_label: "key",
        },
    );
    let after_fallback = ctx.block().label.clone();
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    ctx.current_block = merge_idx;
    ctx.block().phi(
        I64,
        &[
            (fast_value.as_str(), after_fast.as_str()),
            (fallback_value.as_str(), after_fallback.as_str()),
        ],
    )
}

/// Re-read the `MapSet` receiver + key after `value` has been lowered (#6970).
///
/// Every `Expr::MapSet` branch lowers `value` before it touches the receiver
/// handle or the key, and that lowering is the collection point. On the
/// protected path this hands back values read out of their temp-root slots —
/// mandatory, since an evacuating cycle rewrites the slot in place — and
/// derives the receiver handle from the re-read box. On the unprotected path
/// `RootedOperands::reread` returns the original registers and
/// `m_handle_unrooted` is the eagerly computed handle, so nothing is emitted.
fn reread_map_set_receiver_and_key(
    ctx: &mut FnCtx<'_>,
    group: &RootedGroup<'_>,
    m_handle_unrooted: &Option<String>,
) -> Result<(String, String)> {
    let values = group.reread_all(ctx)?;
    let k_box = values[1].clone();
    let m_handle = match m_handle_unrooted {
        Some(handle) => handle.clone(),
        None => {
            let m_box = values[0].clone();
            unbox_collection_receiver(ctx, &m_box, "set")
        }
    };
    Ok((m_handle, k_box))
}

fn guarded_map_number_key_get(ctx: &mut FnCtx<'_>, map_handle: &str, key_box: &str) -> String {
    let guard_raw = ctx
        .block()
        .call(I32, "js_typed_f64_arg_guard", &[(DOUBLE, key_box)]);
    let guard = ctx.block().icmp_ne(I32, &guard_raw, "0");
    let fast_idx = ctx.new_block("map_number_key.get.fast");
    let fallback_idx = ctx.new_cold_block("map_number_key.get.fallback");
    let merge_idx = ctx.new_block("map_number_key.get.merge");
    let fast_label = ctx.block_label(fast_idx);
    let fallback_label = ctx.block_label(fallback_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().cond_br(&guard, &fast_label, &fallback_label);

    ctx.current_block = fast_idx;
    let key_raw = ctx
        .block()
        .call(DOUBLE, "js_typed_f64_arg_to_raw", &[(DOUBLE, key_box)]);
    let fast_value = ctx.block().call(
        DOUBLE,
        "js_map_get_number_key",
        &[(I64, map_handle), (DOUBLE, &key_raw)],
    );
    record_collection_number_key_selected(
        ctx,
        "MapGet",
        "collection_number_key.map_get",
        &key_raw,
        NumberKeySelected {
            receiver_kind: "map",
            fact_suffix: "number_key_helper",
            helper: "js_map_get_number_key",
            key_label: "key",
        },
    );
    let after_fast = ctx.block().label.clone();
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    ctx.current_block = fallback_idx;
    let fallback_value = ctx.block().call(
        DOUBLE,
        "js_map_get",
        &[(I64, map_handle), (DOUBLE, key_box)],
    );
    record_collection_number_key_fallback(
        ctx,
        "MapGet",
        "collection_number_key.map_get_generic",
        key_box,
        NumberKeyFallback {
            receiver_kind: "map",
            fact_suffix: "number_key_helper",
            helper: "js_map_get",
            reason: "runtime_key_guard_failed",
            key_label: "key",
        },
    );
    let after_fallback = ctx.block().label.clone();
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    ctx.current_block = merge_idx;
    ctx.block().phi(
        DOUBLE,
        &[
            (fast_value.as_str(), after_fast.as_str()),
            (fallback_value.as_str(), after_fallback.as_str()),
        ],
    )
}

fn guarded_map_number_key_has(ctx: &mut FnCtx<'_>, map_handle: &str, key_box: &str) -> String {
    let guard_raw = ctx
        .block()
        .call(I32, "js_typed_f64_arg_guard", &[(DOUBLE, key_box)]);
    let guard = ctx.block().icmp_ne(I32, &guard_raw, "0");
    let fast_idx = ctx.new_block("map_number_key.has.fast");
    let fallback_idx = ctx.new_cold_block("map_number_key.has.fallback");
    let merge_idx = ctx.new_block("map_number_key.has.merge");
    let fast_label = ctx.block_label(fast_idx);
    let fallback_label = ctx.block_label(fallback_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().cond_br(&guard, &fast_label, &fallback_label);

    ctx.current_block = fast_idx;
    let key_raw = ctx
        .block()
        .call(DOUBLE, "js_typed_f64_arg_to_raw", &[(DOUBLE, key_box)]);
    let fast_value = ctx.block().call(
        I32,
        "js_map_has_number_key",
        &[(I64, map_handle), (DOUBLE, &key_raw)],
    );
    record_collection_number_key_selected(
        ctx,
        "MapHas",
        "collection_number_key.map_has",
        &key_raw,
        NumberKeySelected {
            receiver_kind: "map",
            fact_suffix: "number_key_helper",
            helper: "js_map_has_number_key",
            key_label: "key",
        },
    );
    let after_fast = ctx.block().label.clone();
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    ctx.current_block = fallback_idx;
    let fallback_value =
        ctx.block()
            .call(I32, "js_map_has", &[(I64, map_handle), (DOUBLE, key_box)]);
    record_collection_number_key_fallback(
        ctx,
        "MapHas",
        "collection_number_key.map_has_generic",
        key_box,
        NumberKeyFallback {
            receiver_kind: "map",
            fact_suffix: "number_key_helper",
            helper: "js_map_has",
            reason: "runtime_key_guard_failed",
            key_label: "key",
        },
    );
    let after_fallback = ctx.block().label.clone();
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    ctx.current_block = merge_idx;
    ctx.block().phi(
        I32,
        &[
            (fast_value.as_str(), after_fast.as_str()),
            (fallback_value.as_str(), after_fallback.as_str()),
        ],
    )
}

pub(crate) fn lower(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<String> {
    match expr {
        Expr::IsNaN(operand) => {
            let v = lower_expr(ctx, operand)?;
            Ok(ctx.block().call(DOUBLE, "js_is_nan", &[(DOUBLE, &v)]))
        }

        // -------- Math.pow (special variant — separate from Binary::Pow) --------
        Expr::MathPow(base, exp) => {
            super::dispatch::with_math_operands(ctx, &[base, exp], |ctx, v| {
                Ok(super::binary::lower_number_pow(ctx, &v[0], exp, &v[1]))
            })
        }

        // -------- Math.imul — 32-bit wrapping integer multiply --------
        // ECMA-262 21.3.2.19: ToUint32 of each operand (in order, after both
        // argument expressions), the product modulo 2^32 as a signed int32.
        // The low 32 bits of a product do not depend on signedness, so
        // `mul i32` over the two ToInt32 values is exact. Operands proven
        // in-range i32 enter as they are; any other Number goes through the
        // exact inline ToInt32 (`toint32_wrap`: NaN and +-Infinity to 0,
        // truncation, modulo 2^32), and a non-Number operand is coerced once
        // by `with_math_operands` (valueOf order, BigInt TypeError).
        Expr::MathImul(a, b) => {
            if imul_operand_i32_lowerable_in_current_region(ctx, a)
                && imul_operand_i32_lowerable_in_current_region(ctx, b)
            {
                let a_i32 = lower_imul_operand_i32(ctx, a)?;
                let b_i32 = lower_imul_operand_i32(ctx, b)?;
                let r = ctx.block().mul(I32, &a_i32, &b_i32);
                return Ok(ctx.block().sitofp(I32, &r, DOUBLE));
            }
            super::dispatch::with_math_operands(ctx, &[a, b], |ctx, v| {
                let a_i32 = ctx.toint32_wrap(&v[0]);
                let b_i32 = ctx.toint32_wrap(&v[1]);
                let r = ctx.block().mul(I32, &a_i32, &b_i32);
                Ok(ctx.block().sitofp(I32, &r, DOUBLE))
            })
        }

        // -------- new Error() / new Error(message) --------
        Expr::ErrorNew(opt_msg, byte_offset) => {
            if let Some(msg_expr) = opt_msg {
                let msg = lower_expr(ctx, msg_expr)?;
                // ERRLINE1: the error's `.stack` line is the construct site's.
                crate::expr::calls::emit_call_location_at(ctx, *byte_offset);
                let blk = ctx.block();
                let err_handle = blk.call(I64, "js_error_new_from_value", &[(DOUBLE, &msg)]);
                Ok(nanbox_pointer_inline(blk, &err_handle))
            } else {
                crate::expr::calls::emit_call_location_at(ctx, *byte_offset);
                let err_handle = ctx.block().call(I64, "js_error_new", &[]);
                Ok(nanbox_pointer_inline(ctx.block(), &err_handle))
            }
        }

        // -------- arr.pop() / arr.shift() (special HIR variants) --------
        // Like ArrayPush, the HIR pre-resolves these so we get the
        // local id directly. Pop returns the removed element (NaN if
        // empty); shift removes from the front. We currently support
        // pop only.
        Expr::ArrayPop(array_id) => {
            // pop is a read-only access for the storage; we don't need
            // to write back. Resolve via LocalGet so closure captures
            // and module globals work transparently.
            let arr_box = lower_expr(ctx, &Expr::LocalGet(*array_id))?;
            let blk = ctx.block();
            let arr_handle = unbox_cell_or_zero(blk, &arr_box);
            Ok(super::array_proto_guard::emit_array_pop_call(
                blk,
                &arr_box,
                &arr_handle,
            ))
        }

        // -------- arr.map(callback) (special variant) --------
        // The runtime js_array_map takes a closure header pointer and
        // calls it for each element. The callback expression usually
        // lowers to a NaN-boxed closure value, which we unbox to i64.
        Expr::ArrayMap { array, callback } => {
            if let Some(value) = crate::try_lower!(
                ctx,
                super::logical_collections::array_callback_loop::try_lower(ctx, expr)
            )? {
                return Ok(value);
            }
            // #7615 slice 8: the receiver was lowered, then `callback` was
            // lowered, and only THEN was the receiver unboxed — so the unbox
            // sat *below* its own window and masked a stale box rather than
            // repairing it (#7280 taxonomy (c): an operand-to-operand window).
            // `arr.map(x => …)` allocates a closure for the callback at
            // minimum, and an arbitrary callback expression runs user code, so
            // the window is not hypothetical.
            //
            // `js_validate_array_map_callback` between the unbox and
            // `js_array_map` is deliberately NOT treated as a second window:
            // it is `AllocNoReentry` in `gc_call_effects.rs` (a type check plus
            // a static-message throw), and #7198's position is that a helper
            // which merely allocates cannot initiate a moving collection.
            with_operands_rooted(ctx, &[array, callback], |ctx, values| {
                let blk = ctx.block();
                let arr_handle = unbox_cell_or_zero(blk, &values[0]);
                // #4091: throw TypeError for a non-callable callback before iterating.
                // `map` uses a receiver-aware validator (TypedArray.map renders its
                // non-callable message differently than Array.prototype.map).
                let cb_handle = blk.call(
                    I64,
                    "js_validate_array_map_callback",
                    &[(I64, &arr_handle), (DOUBLE, &values[1])],
                );
                let result = blk.call(
                    I64,
                    "js_array_map",
                    &[(I64, &arr_handle), (I64, &cb_handle)],
                );
                Ok(nanbox_pointer_inline(blk, &result))
            })
        }

        // -------- map.set(key, value) / .get / .has --------
        Expr::MapSet { map, key, value } => {
            let fusion_region = crate::expr::map_entry_fusion::open_set(ctx, expr);
            let has_string_key_map =
                is_static_string_key_map(ctx, map) && string_value_is_runtime_guaranteed(ctx, key);
            let use_number_key_map = !has_string_key_map
                && is_static_number_key_map(ctx, map)
                && crate::codegen::typed_arg_is_guard_candidate(
                    ctx,
                    crate::codegen::TypedParamRep::F64,
                    key,
                );
            let static_number_string_map =
                use_number_key_map && is_static_number_string_map(ctx, map);
            let use_number_string_map =
                static_number_string_map && string_value_is_runtime_guaranteed(ctx, value);
            let use_string_i32_map = is_static_string_i32_map(ctx, map)
                && string_value_is_runtime_guaranteed(ctx, key)
                && can_use_string_i32_map_value(ctx, value);
            let use_string_u32_map = is_static_string_u32_map(ctx, map)
                && string_value_is_runtime_guaranteed(ctx, key)
                && can_use_string_u32_map_value(ctx, value);
            let use_string_f32_map = is_static_string_f32_map(ctx, map)
                && string_value_is_runtime_guaranteed(ctx, key)
                && can_use_string_f32_map_value(value);
            let use_string_number_map = is_static_string_number_map(ctx, map)
                && string_value_is_runtime_guaranteed(ctx, key);
            let static_string_boolean_map = is_static_string_boolean_map(ctx, map)
                && string_value_is_runtime_guaranteed(ctx, key);
            let use_string_boolean_map =
                static_string_boolean_map && can_use_string_boolean_map_value(ctx, value);
            let use_string_string_map = is_static_string_string_map(ctx, map)
                && string_value_is_runtime_guaranteed(ctx, key)
                && string_value_is_runtime_guaranteed(ctx, value);
            // #6970: each operand is finished before the next is lowered, and
            // both are live in nothing but SSA registers until the runtime
            // call. `m.set(fresh(k), churn(N))` aborted inside `js_map_set` on
            // a key whose header had been recycled.
            //
            // Root each one BEFORE lowering the next, not after the whole list:
            // the receiver's exposure starts at `key`'s lowering, not `value`'s,
            // and rooting a list that is already lowered can publish an
            // already-dangling pointer into a scanned slot — strictly worse
            // than not rooting at all.
            let key_collects = operand_may_collect(ctx, key);
            let value_collects = operand_may_collect(ctx, value);
            let new_handle = with_rooted_group(ctx, 2, |ctx, group| {
                group.lower(ctx, map, key_collects || value_collects)?;
                group.lower(ctx, key, value_collects)?;
                // Unbox eagerly only on the unprotected path, so its IR — including register numbering —
                // is that of a plain eager unbox.
                // On the protected path the handle has to come from the *re-read*
                // box, so it is derived after `value` is lowered instead.
                //
                // `reread` of an UNROOTED operand emits nothing and hands the
                // original register back, so this is a plain eager unbox:
                // a Map receiver is never `Expr::String`, the only expression
                // `operand_is_reloadable` would re-lower here.
                // A fused `set` checks its receiver only on the arm that calls
                // the runtime: the `get` of its region already did, on the same
                // never-reassigned binding.
                let fused_set_cells = crate::expr::map_entry_fusion::set_cells(ctx, expr);
                let m_handle_unrooted = if group.is_rooted() || fused_set_cells.is_some() {
                    None
                } else {
                    let m_box = group.reread(ctx, 0)?;
                    Some(unbox_collection_receiver(ctx, &m_box, "set"))
                };
                let new_handle = if use_string_i32_map {
                    let value_i32 =
                        lower_expr_native(ctx, value, crate::native_value::ExpectedNativeRep::I32)?;
                    let (m_handle, k_box) =
                        reread_map_set_receiver_and_key(ctx, group, &m_handle_unrooted)?;
                    let (k_handle, new_handle) = {
                        let blk = ctx.block();
                        let k_handle = unbox_str_handle(blk, &k_box);
                        let new_handle = blk.call(
                            I64,
                            "js_map_set_string_i32",
                            &[(I64, &m_handle), (I64, &k_handle), (I32, &value_i32.value)],
                        );
                        (k_handle, new_handle)
                    };
                    record_collection_string_key_value_selected(
                        ctx,
                        "MapSet",
                        "collection_string_key.map_set_string_i32",
                        &value_i32,
                        "map",
                        "int32_value_helper",
                        "js_map_set_string_i32",
                    );
                    record_collection_string_key_selected(
                        ctx,
                        "MapSet",
                        "collection_string_key.map_set_string_i32_key",
                        &k_handle,
                        "map",
                        "js_map_set_string_i32",
                    );
                    new_handle
                } else if use_string_u32_map {
                    let value_u32 =
                        lower_expr_native(ctx, value, crate::native_value::ExpectedNativeRep::U32)?;
                    let (m_handle, k_box) =
                        reread_map_set_receiver_and_key(ctx, group, &m_handle_unrooted)?;
                    let (k_handle, new_handle) = {
                        let blk = ctx.block();
                        let k_handle = unbox_str_handle(blk, &k_box);
                        let new_handle = blk.call(
                            I64,
                            "js_map_set_string_u32",
                            &[(I64, &m_handle), (I64, &k_handle), (I32, &value_u32.value)],
                        );
                        (k_handle, new_handle)
                    };
                    record_collection_string_key_value_selected(
                        ctx,
                        "MapSet",
                        "collection_string_key.map_set_string_u32",
                        &value_u32,
                        "map",
                        "uint32_value_helper",
                        "js_map_set_string_u32",
                    );
                    record_collection_string_key_selected(
                        ctx,
                        "MapSet",
                        "collection_string_key.map_set_string_u32_key",
                        &k_handle,
                        "map",
                        "js_map_set_string_u32",
                    );
                    new_handle
                } else if use_string_f32_map {
                    let value_f32 =
                        lower_expr_native(ctx, value, crate::native_value::ExpectedNativeRep::F32)?;
                    let (m_handle, k_box) =
                        reread_map_set_receiver_and_key(ctx, group, &m_handle_unrooted)?;
                    let (k_handle, new_handle) = {
                        let blk = ctx.block();
                        let k_handle = unbox_str_handle(blk, &k_box);
                        let new_handle = blk.call(
                            I64,
                            "js_map_set_string_f32",
                            &[(I64, &m_handle), (I64, &k_handle), (F32, &value_f32.value)],
                        );
                        (k_handle, new_handle)
                    };
                    record_collection_string_key_value_selected(
                        ctx,
                        "MapSet",
                        "collection_string_key.map_set_string_f32",
                        &value_f32,
                        "map",
                        "float32_value_helper",
                        "js_map_set_string_f32",
                    );
                    record_collection_string_key_selected(
                        ctx,
                        "MapSet",
                        "collection_string_key.map_set_string_f32_key",
                        &k_handle,
                        "map",
                        "js_map_set_string_f32",
                    );
                    new_handle
                } else if use_string_number_map {
                    let v_box = lower_expr(ctx, value)?;
                    let (m_handle, k_box) =
                        reread_map_set_receiver_and_key(ctx, group, &m_handle_unrooted)?;
                    let (k_handle, new_handle) = {
                        let blk = ctx.block();
                        let k_handle = unbox_str_handle(blk, &k_box);
                        let new_handle = blk.call(
                            I64,
                            "js_map_set_string_number",
                            &[(I64, &m_handle), (I64, &k_handle), (DOUBLE, &v_box)],
                        );
                        (k_handle, new_handle)
                    };
                    record_collection_string_key_selected(
                        ctx,
                        "MapSet",
                        "collection_string_key.map_set_string_number",
                        &k_handle,
                        "map",
                        "js_map_set_string_number",
                    );
                    new_handle
                } else if use_string_boolean_map {
                    let value_i1 =
                        lower_expr_native(ctx, value, crate::native_value::ExpectedNativeRep::I1)?;
                    let (m_handle, k_box) =
                        reread_map_set_receiver_and_key(ctx, group, &m_handle_unrooted)?;
                    let (k_handle, new_handle) = {
                        let blk = ctx.block();
                        let k_handle = unbox_str_handle(blk, &k_box);
                        let value_i32 = blk.zext(I1, &value_i1.value, I32);
                        let new_handle = blk.call(
                            I64,
                            "js_map_set_string_bool",
                            &[(I64, &m_handle), (I64, &k_handle), (I32, &value_i32)],
                        );
                        (k_handle, new_handle)
                    };
                    record_collection_string_key_value_selected(
                        ctx,
                        "MapSet",
                        "collection_string_key.map_set_string_bool",
                        &value_i1,
                        "map",
                        "boolean_value_helper",
                        "js_map_set_string_bool",
                    );
                    record_collection_string_key_selected(
                        ctx,
                        "MapSet",
                        "collection_string_key.map_set_string_bool_key",
                        &k_handle,
                        "map",
                        "js_map_set_string_bool",
                    );
                    new_handle
                } else if use_string_string_map {
                    let v_box = lower_expr(ctx, value)?;
                    let (m_handle, k_box) =
                        reread_map_set_receiver_and_key(ctx, group, &m_handle_unrooted)?;
                    let (k_handle, v_handle, new_handle) = {
                        let blk = ctx.block();
                        let k_handle = unbox_str_handle(blk, &k_box);
                        let v_handle = unbox_str_handle(blk, &v_box);
                        let new_handle = blk.call(
                            I64,
                            "js_map_set_string_string",
                            &[(I64, &m_handle), (I64, &k_handle), (I64, &v_handle)],
                        );
                        (k_handle, v_handle, new_handle)
                    };
                    let lowered_value = crate::native_value::LoweredValue::string_ref(&v_handle);
                    record_collection_string_key_value_selected(
                        ctx,
                        "MapSet",
                        "collection_string_key.map_set_string_string",
                        &lowered_value,
                        "map",
                        "string_value_helper",
                        "js_map_set_string_string",
                    );
                    record_collection_string_key_selected(
                        ctx,
                        "MapSet",
                        "collection_string_key.map_set_string_string_key",
                        &k_handle,
                        "map",
                        "js_map_set_string_string",
                    );
                    new_handle
                } else if has_string_key_map {
                    let v_box = lower_expr(ctx, value)?;
                    let (m_handle, k_box) =
                        reread_map_set_receiver_and_key(ctx, group, &m_handle_unrooted)?;
                    let (k_handle, new_handle) = {
                        let blk = ctx.block();
                        let k_handle = unbox_str_handle(blk, &k_box);
                        let new_handle = blk.call(
                            I64,
                            "js_map_set_string_key",
                            &[(I64, &m_handle), (I64, &k_handle), (DOUBLE, &v_box)],
                        );
                        (k_handle, new_handle)
                    };
                    record_collection_string_key_selected(
                        ctx,
                        "MapSet",
                        "collection_string_key.map_set_string_key",
                        &k_handle,
                        "map",
                        "js_map_set_string_key",
                    );
                    if static_string_boolean_map {
                        record_collection_typed_value_fallback(
                            ctx,
                            "MapSet",
                            "collection_typed_value.map_set_string_bool_generic",
                            &v_box,
                            TypedValueFallback {
                                receiver_kind: "map",
                                fact_suffix: "boolean_value_helper",
                                helper: "js_map_set_string_key",
                                reason: "value_expr_not_native_i1",
                            },
                        );
                    }
                    new_handle
                } else if use_number_string_map {
                    let v_box = lower_expr(ctx, value)?;
                    let (m_handle, k_box) =
                        reread_map_set_receiver_and_key(ctx, group, &m_handle_unrooted)?;
                    let (v_handle, v_slot_box) = {
                        let blk = ctx.block();
                        let v_handle = unbox_str_handle(blk, &v_box);
                        let v_slot_box = nanbox_string_inline(blk, &v_handle);
                        (v_handle, v_slot_box)
                    };
                    let lowered_value = crate::native_value::LoweredValue::string_ref(&v_handle);
                    record_collection_typed_value_selected(
                        ctx,
                        "MapSet",
                        "collection_typed_value.map_set_number_string",
                        &lowered_value,
                        TypedValueSelected {
                            receiver_kind: "map",
                            fact_suffix: "string_value_helper",
                            helper: "js_map_set_number_key",
                            slot_boundary: "map_slot",
                        },
                    );
                    guarded_map_number_key_set(ctx, &m_handle, &k_box, &v_slot_box)
                } else if use_number_key_map {
                    let v_box = lower_expr(ctx, value)?;
                    let (m_handle, k_box) =
                        reread_map_set_receiver_and_key(ctx, group, &m_handle_unrooted)?;
                    if static_number_string_map {
                        record_collection_typed_value_fallback(
                            ctx,
                            "MapSet",
                            "collection_typed_value.map_set_number_string_generic",
                            &v_box,
                            TypedValueFallback {
                                receiver_kind: "map",
                                fact_suffix: "string_value_helper",
                                helper: "js_map_set_number_key",
                                reason: "value_expr_not_definitely_string",
                            },
                        );
                    }
                    guarded_map_number_key_set(ctx, &m_handle, &k_box, &v_box)
                } else {
                    let v_box = lower_expr(ctx, value)?;
                    let (new_handle, k_box) = if let Some(cells) = &fused_set_cells {
                        let values = group.reread_all(ctx)?;
                        let handle = crate::expr::map_entry_fusion::emit_set(
                            ctx, cells, &values[0], &values[1], &v_box,
                        );
                        (handle, values[1].clone())
                    } else {
                        let (m_handle, k_box) =
                            reread_map_set_receiver_and_key(ctx, group, &m_handle_unrooted)?;
                        let handle = {
                            let blk = ctx.block();
                            blk.call(
                                I64,
                                "js_map_set",
                                &[(I64, &m_handle), (DOUBLE, &k_box), (DOUBLE, &v_box)],
                            )
                        };
                        (handle, k_box)
                    };
                    record_collection_string_key_fallback(
                        ctx,
                        "MapSet",
                        "collection_string_key.map_set_generic",
                        &k_box,
                        "map",
                        "js_map_set",
                        "receiver_or_key_not_static_string",
                    );
                    new_handle
                };
                // Released by `with_rooted_group` on every path out, including the
                // `?` of a value lowering above: the runtime call allocates while
                // it reads the key, so the group stays rooted across it.
                Ok(new_handle)
            })?;
            // map.set returns the (possibly-realloc'd) map. Re-NaN-box
            // and return. The caller may need to write this back to a
            // local; that's the caller's problem if Map is held in a
            // mutable variable that grows.
            crate::expr::map_entry_fusion::close_set(ctx, fusion_region);
            let blk = ctx.block();
            Ok(nanbox_pointer_inline(blk, &new_handle))
        }
        Expr::MapGet { map, key } => {
            let use_string_key_map =
                is_static_string_key_map(ctx, map) && string_value_is_runtime_guaranteed(ctx, key);
            let use_number_key_map = !use_string_key_map
                && is_static_number_key_map(ctx, map)
                && crate::codegen::typed_arg_is_guard_candidate(
                    ctx,
                    crate::codegen::TypedParamRep::F64,
                    key,
                );
            // #6970: `key` is lowered after the receiver and can collect, so the
            // receiver would otherwise sit unrooted in an SSA register across it.
            let value = with_operands_rooted(ctx, &[map, key], |ctx, values| {
                let (m_box, k_box) = (values[0].clone(), values[1].clone());
                let (m_handle, map_constructed) = crate::expr::select_collection_receiver(
                    ctx,
                    map,
                    &m_box,
                    "get",
                    crate::expr::collection_receiver::ConstructedKind::Map,
                );
                let value = if use_string_key_map {
                    let (k_handle, value) = {
                        let blk = ctx.block();
                        let k_handle = unbox_str_handle(blk, &k_box);
                        let value = blk.call(
                            DOUBLE,
                            "js_map_get_string_key",
                            &[(I64, &m_handle), (I64, &k_handle)],
                        );
                        (k_handle, value)
                    };
                    record_collection_string_key_selected(
                        ctx,
                        "MapGet",
                        "collection_string_key.map_get",
                        &k_handle,
                        "map",
                        "js_map_get_string_key",
                    );
                    value
                } else if use_number_key_map {
                    guarded_map_number_key_get(ctx, &m_handle, &k_box)
                } else {
                    let entry = if map_constructed {
                        "js_map_get__Map"
                    } else {
                        "js_map_get"
                    };
                    let fused = crate::expr::map_entry_fusion::lower_get(
                        ctx,
                        expr,
                        &m_handle,
                        &k_box,
                        map_constructed,
                    );
                    let value = match fused {
                        Some(value) => value,
                        None => {
                            let blk = ctx.block();
                            blk.call(DOUBLE, entry, &[(I64, &m_handle), (DOUBLE, &k_box)])
                        }
                    };
                    record_collection_string_key_fallback(
                        ctx,
                        "MapGet",
                        "collection_string_key.map_get_generic",
                        &k_box,
                        "map",
                        "js_map_get",
                        "receiver_or_key_not_static_string",
                    );
                    value
                };
                Ok(value)
            })?;
            Ok(value)
        }
        Expr::MapHas { map, key } => {
            let use_string_key_map =
                is_static_string_key_map(ctx, map) && string_value_is_runtime_guaranteed(ctx, key);
            let use_number_key_map = !use_string_key_map
                && is_static_number_key_map(ctx, map)
                && crate::codegen::typed_arg_is_guard_candidate(
                    ctx,
                    crate::codegen::TypedParamRep::F64,
                    key,
                );
            // #6970: same hazard as `MapGet` — the key's lowering can collect
            // while the receiver is live only in an SSA register.
            let i32_v = with_operands_rooted(ctx, &[map, key], |ctx, values| {
                let (m_box, k_box) = (values[0].clone(), values[1].clone());
                let m_handle = unbox_collection_receiver(ctx, &m_box, "has");
                let i32_v = if use_string_key_map {
                    let (k_handle, i32_v) = {
                        let blk = ctx.block();
                        let k_handle = unbox_str_handle(blk, &k_box);
                        let i32_v = blk.call(
                            I32,
                            "js_map_has_string_key",
                            &[(I64, &m_handle), (I64, &k_handle)],
                        );
                        (k_handle, i32_v)
                    };
                    record_collection_string_key_selected(
                        ctx,
                        "MapHas",
                        "collection_string_key.map_has",
                        &k_handle,
                        "map",
                        "js_map_has_string_key",
                    );
                    i32_v
                } else if use_number_key_map {
                    guarded_map_number_key_has(ctx, &m_handle, &k_box)
                } else {
                    let i32_v = {
                        let blk = ctx.block();
                        blk.call(I32, "js_map_has", &[(I64, &m_handle), (DOUBLE, &k_box)])
                    };
                    record_collection_string_key_fallback(
                        ctx,
                        "MapHas",
                        "collection_string_key.map_has_generic",
                        &k_box,
                        "map",
                        "js_map_has",
                        "receiver_or_key_not_static_string",
                    );
                    i32_v
                };
                Ok(i32_v)
            })?;
            // NaN-tagged boolean for "true"/"false" printing.
            let blk = ctx.block();
            let bit = blk.icmp_ne(I32, &i32_v, "0");
            let tagged = blk.select(
                crate::types::I1,
                &bit,
                I64,
                crate::nanbox::TAG_TRUE_I64,
                crate::nanbox::TAG_FALSE_I64,
            );
            Ok(blk.bitcast_i64_to_double(&tagged))
        }

        // -------- Math.* unary helpers (Phase B.15) --------
        // Math.* unary functions: use LLVM intrinsics directly so the
        // generated code becomes a single hardware instruction (or
        // libm call resolved at link time, which is always present).
        // Avoids depending on `js_math_*` runtime symbols which the
        // auto-optimizer's dead-stripping was removing from the
        // built `libperry_runtime.a`.
        //
        // Uses LLVM intrinsics (llvm.sqrt.f64, llvm.floor.f64, etc.).
        Expr::MathSqrt(operand) => {
            let v = lower_math_operand(ctx, operand)?;
            Ok(ctx.block().call(DOUBLE, "llvm.sqrt.f64", &[(DOUBLE, &v)]))
        }
        Expr::MathFloor(operand) => {
            let v = lower_math_operand(ctx, operand)?;
            Ok(ctx.block().call(DOUBLE, "llvm.floor.f64", &[(DOUBLE, &v)]))
        }
        Expr::MathCeil(operand) => {
            let v = lower_math_operand(ctx, operand)?;
            Ok(ctx.block().call(DOUBLE, "llvm.ceil.f64", &[(DOUBLE, &v)]))
        }
        Expr::MathRound(operand) => {
            // JS Math.round: round-half-toward-+∞ with -0 preservation. The
            // inline `floor(x + 0.5)` is wrong for `x = 0.5 - ε/4` (the add
            // pre-rounds to 1.0) and large odd integers (the `.5` is lost) — see
            // js_math_round_value / test262 Math/round/S15.8.2.15_A7 — so route
            // through the runtime helper that compares the exact fractional part.
            let v = lower_math_operand(ctx, operand)?;
            Ok(ctx.block().call(DOUBLE, "js_math_round", &[(DOUBLE, &v)]))
        }
        Expr::MathTrunc(operand) => {
            let v = lower_expr(ctx, operand)?;
            Ok(ctx.block().call(DOUBLE, "js_math_trunc", &[(DOUBLE, &v)]))
        }
        Expr::MathSign(operand) => {
            let v = lower_expr(ctx, operand)?;
            Ok(ctx.block().call(DOUBLE, "js_math_sign", &[(DOUBLE, &v)]))
        }
        Expr::MathAbs(operand) => {
            let v = lower_math_operand(ctx, operand)?;
            Ok(ctx.block().call(DOUBLE, "llvm.fabs.f64", &[(DOUBLE, &v)]))
        }
        Expr::MathLog(operand) => {
            let v = lower_math_operand(ctx, operand)?;
            Ok(ctx.block().call(DOUBLE, "llvm.log.f64", &[(DOUBLE, &v)]))
        }
        Expr::MathLog2(operand) => {
            let v = lower_math_operand(ctx, operand)?;
            Ok(ctx.block().call(DOUBLE, "llvm.log2.f64", &[(DOUBLE, &v)]))
        }
        Expr::MathLog10(operand) => {
            let v = lower_math_operand(ctx, operand)?;
            Ok(ctx.block().call(DOUBLE, "llvm.log10.f64", &[(DOUBLE, &v)]))
        }
        Expr::MathLog1p(operand) => {
            let v = lower_math_operand(ctx, operand)?;
            Ok(ctx.block().call(DOUBLE, "js_math_log1p", &[(DOUBLE, &v)]))
        }
        // Math.random — return 0.5 sentinel. Real impl needs a PRNG
        // we'd link in; sentinel keeps the compile-pass count up.
        Expr::MathRandom => Ok(ctx.block().call(DOUBLE, "js_math_random", &[])),

        // ── WebAssembly host (issue #76) ──────────────────────────────
        // The runtime shims (perry-runtime/src/webassembly.rs) handle
        // bytes extraction, instance handles, and error reporting. The
        // wasmi engine itself is in the optional `perry-wasm-host`
        // crate, only linked when the user passes
        // `--enable-wasm-runtime`. Programs that never call these
        // builtins never reference the runtime shims, so the linker
        // dead-strips them and `perry_wasm_host_*` is never demanded.
        Expr::WebAssemblyValidate(bytes) => {
            let v = lower_expr(ctx, bytes)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_webassembly_validate", &[(DOUBLE, &v)]))
        }
        Expr::WebAssemblyCompile(bytes) => {
            let v = lower_expr(ctx, bytes)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_webassembly_compile", &[(DOUBLE, &v)]))
        }
        Expr::WebAssemblyModuleNew(bytes) => {
            let v = lower_expr(ctx, bytes)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_webassembly_module_new", &[(DOUBLE, &v)]))
        }
        Expr::WebAssemblyModuleExports(module) => {
            let v = lower_expr(ctx, module)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_webassembly_module_exports", &[(DOUBLE, &v)]))
        }
        Expr::WebAssemblyModuleImports(module) => {
            let v = lower_expr(ctx, module)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_webassembly_module_imports", &[(DOUBLE, &v)]))
        }
        Expr::WebAssemblyModuleCustomSections { module, name } => {
            let rooted_operands: [&perry_hir::Expr; 2] = [module, name];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let module_v = rooted_values[0].clone();
            let name_v = rooted_values[1].clone();
            let rooted_result = ctx.block().call(
                DOUBLE,
                "js_webassembly_module_custom_sections",
                &[(DOUBLE, &module_v), (DOUBLE, &name_v)],
            );
            rooted_group.release(ctx);
            Ok(rooted_result)
        }
        Expr::WebAssemblyInstantiate { bytes, imports } => {
            let bytes = lower_expr(ctx, bytes)?;
            let imports = match imports {
                Some(imports) => lower_expr(ctx, imports)?,
                None => crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)),
            };
            Ok(ctx.block().call(
                DOUBLE,
                "js_webassembly_instantiate",
                &[(DOUBLE, &bytes), (DOUBLE, &imports)],
            ))
        }
        Expr::WebAssemblyCallExport {
            instance,
            name,
            args,
        } => {
            // The instance and the name are held across every argument, so
            // they and the arguments are one group.
            let rooted_operands: Vec<&perry_hir::Expr> = [&**instance, &**name]
                .into_iter()
                .chain(args.iter())
                .collect();
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let inst = rooted_values[0].clone();
            let name_v = rooted_values[1].clone();
            let lowered_args: Vec<String> = rooted_values[2..].to_vec();
            let blk = ctx.block();
            let rooted_result = match lowered_args.len() {
                0 => Ok(blk.call(
                    DOUBLE,
                    "js_webassembly_call_export_0",
                    &[(DOUBLE, &inst), (DOUBLE, &name_v)],
                )),
                1 => Ok(blk.call(
                    DOUBLE,
                    "js_webassembly_call_export_1",
                    &[
                        (DOUBLE, &inst),
                        (DOUBLE, &name_v),
                        (DOUBLE, &lowered_args[0]),
                    ],
                )),
                2 => Ok(blk.call(
                    DOUBLE,
                    "js_webassembly_call_export_2",
                    &[
                        (DOUBLE, &inst),
                        (DOUBLE, &name_v),
                        (DOUBLE, &lowered_args[0]),
                        (DOUBLE, &lowered_args[1]),
                    ],
                )),
                3 => Ok(blk.call(
                    DOUBLE,
                    "js_webassembly_call_export_3",
                    &[
                        (DOUBLE, &inst),
                        (DOUBLE, &name_v),
                        (DOUBLE, &lowered_args[0]),
                        (DOUBLE, &lowered_args[1]),
                        (DOUBLE, &lowered_args[2]),
                    ],
                )),
                _ => Ok(blk.call(
                    DOUBLE,
                    "js_webassembly_call_export_4",
                    &[
                        (DOUBLE, &inst),
                        (DOUBLE, &name_v),
                        (DOUBLE, &lowered_args[0]),
                        (DOUBLE, &lowered_args[1]),
                        (DOUBLE, &lowered_args[2]),
                        (DOUBLE, &lowered_args[3]),
                    ],
                )),
            };
            rooted_group.release(ctx);
            rooted_result
        }

        // `JSON.stringify(value, replacer, indent)` — full form via
        // runtime `js_json_stringify_full` which handles array/function
        // replacers, indent spaces, circular detection (throws
        // TypeError), and `toJSON`.
        Expr::JsonStringifyFull(value, replacer, indent) => {
            let rooted_operands: [&perry_hir::Expr; 3] = [value, replacer, indent];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let v = rooted_values[0].clone();
            let r = rooted_values[1].clone();
            let i = rooted_values[2].clone();
            let blk = ctx.block();
            let result_i64 = blk.call(
                I64,
                "js_json_stringify_full",
                &[(DOUBLE, &v), (DOUBLE, &r), (DOUBLE, &i)],
            );
            let rooted_result = blk.bitcast_i64_to_double(&result_i64);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }

        // `new Map()` — alloc with default capacity 8 (the runtime grows
        // as needed). Result is NaN-boxed with POINTER_TAG.
        Expr::MapNew => {
            let cap = "8".to_string();
            let handle = ctx.block().call(I64, "js_map_alloc", &[(I32, &cap)]);
            Ok(nanbox_pointer_inline(ctx.block(), &handle))
        }

        // -------- Logical operators (Phase B.6) --------
        // `a && b` and `a || b` short-circuit. We compile `a` first, branch
        // on its truthiness (treating 0.0 as false / non-zero as true),
        // and either evaluate `b` or jump straight to the merge with `a`'s
        // value. The merge block uses a phi to pick the right result.
        // `??` (Coalesce) requires NaN-tag inspection (null/undefined
        // checks), so it lands in a later slice.
        _ => unreachable!("expr/mod.rs dispatched a variant not handled by this submodule"),
    }
}
