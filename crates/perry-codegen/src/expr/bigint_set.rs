//! ObjectRest..FsAppendFileSync (BigInt + Set methods + filesystem writers).
//!
//! Extracted from `expr/mod.rs` to keep that file under the 2000-line cap.
//! Pure mechanical move — match arm bodies are verbatim copies, called from
//! `lower_expr`'s outer dispatch.

use crate::expr::NumberKeyFallback;
use crate::expr::NumberKeySelected;
use crate::expr::TypedValueFallback;
use crate::expr::TypedValueSelected;
use anyhow::{Result, anyhow};
use perry_hir::types::Type as HirType;
use perry_hir::{BinaryOp, Expr};

use crate::nanbox::{POINTER_MASK_I64, double_literal};
use crate::rooting::{RootedGroup, operand_may_collect, with_rooted_group};
use crate::type_analysis::{
    is_bigint_expr, set_static_type_args, string_value_is_runtime_guaranteed,
};
use crate::types::{DOUBLE, F32, I1, I32, I64, PTR};

use super::math_simple::{
    can_lower_i32_for_collection_value, is_perry_f32_type, is_perry_u32_type, literal_f64,
};
use super::{
    FnCtx, i32_bool_to_nanbox, lower_array_literal, lower_expr, lower_expr_native,
    nanbox_bigint_inline, nanbox_pointer_inline, record_collection_number_key_fallback,
    record_collection_number_key_selected, record_collection_string_key_fallback,
    record_collection_string_key_selected, record_collection_typed_value_fallback,
    record_collection_typed_value_selected, unbox_cell_or_zero, unbox_collection_receiver,
};

fn number_coerce_operand_is_already_primitive_number(ctx: &FnCtx<'_>, operand: &Expr) -> bool {
    if crate::type_analysis::expr_may_return_boxed_value_from_raw_f64_fallback(ctx, operand)
        || is_bigint_expr(ctx, operand)
    {
        return false;
    }
    match operand {
        Expr::Integer(_)
        | Expr::Number(_)
        | Expr::PodLayoutSizeOf { .. }
        | Expr::PodLayoutAlignOf { .. }
        | Expr::PodLayoutOffsetOf { .. }
        | Expr::DateNow
        | Expr::Uint8ArrayLength(_)
        | Expr::BufferLength(_) => true,
        Expr::LocalGet(id) | Expr::Update { id, .. } => ctx.integer_locals.contains(id),
        Expr::Binary {
            op, left, right, ..
        } => match op {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                number_coerce_operand_is_already_primitive_number(ctx, left)
                    && number_coerce_operand_is_already_primitive_number(ctx, right)
            }
            // `>>>` has no BigInt form. The other bitwise operators compute a
            // BigInt from two BigInt operands, so `Number(n & M)` may only be
            // elided once an operand is proven non-BigInt (#10418 — eliding it
            // returned the BigInt `n & M` unchanged).
            BinaryOp::UShr => true,
            BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor
            | BinaryOp::Shl
            | BinaryOp::Shr => {
                crate::type_analysis::is_provably_not_bigint(ctx, left)
                    || crate::type_analysis::is_provably_not_bigint(ctx, right)
            }
            BinaryOp::Pow => false,
        },
        _ => false,
    }
}

fn is_static_string_set(ctx: &FnCtx<'_>, set: &Expr) -> bool {
    matches!(
        set_static_type_args(ctx, set),
        Some([HirType::String | HirType::StringLiteral(_)])
    )
}

fn is_static_number_set(ctx: &FnCtx<'_>, set: &Expr) -> bool {
    matches!(set_static_type_args(ctx, set), Some([HirType::Number]))
}

fn guarded_set_number_add(ctx: &mut FnCtx<'_>, set_handle: &str, value_box: &str) -> String {
    let guard_raw = ctx
        .block()
        .call(I32, "js_typed_f64_arg_guard", &[(DOUBLE, value_box)]);
    let guard = ctx.block().icmp_ne(I32, &guard_raw, "0");
    let fast_idx = ctx.new_block("set_number.add.fast");
    let fallback_idx = ctx.new_cold_block("set_number.add.fallback");
    let merge_idx = ctx.new_block("set_number.add.merge");
    let fast_label = ctx.block_label(fast_idx);
    let fallback_label = ctx.block_label(fallback_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().cond_br(&guard, &fast_label, &fallback_label);

    ctx.current_block = fast_idx;
    let value_raw = ctx
        .block()
        .call(DOUBLE, "js_typed_f64_arg_to_raw", &[(DOUBLE, value_box)]);
    let fast_value = ctx.block().call(
        I64,
        "js_set_add_number",
        &[(I64, set_handle), (DOUBLE, &value_raw)],
    );
    record_collection_number_key_selected(
        ctx,
        "SetAdd",
        "collection_number_value.set_add",
        &value_raw,
        NumberKeySelected {
            receiver_kind: "set",
            fact_suffix: "number_value_helper",
            helper: "js_set_add_number",
            key_label: "value",
        },
    );
    let after_fast = ctx.block().label.clone();
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    ctx.current_block = fallback_idx;
    let fallback_value =
        ctx.block()
            .call(I64, "js_set_add", &[(I64, set_handle), (DOUBLE, value_box)]);
    record_collection_number_key_fallback(
        ctx,
        "SetAdd",
        "collection_number_value.set_add_generic",
        value_box,
        NumberKeyFallback {
            receiver_kind: "set",
            fact_suffix: "number_value_helper",
            helper: "js_set_add",
            reason: "runtime_value_guard_failed",
            key_label: "value",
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

/// The `Set` receiver's raw handle on the UNPROTECTED path of a `SetHas` /
/// `SetDelete` lowering (#9523), or `None` when the receiver is rooted.
///
/// Both arms lower the receiver, then the value, then consume the receiver as
/// a raw `i64` — the #6970 shape their Map twins (`MapGet` / `MapHas` /
/// `MapDelete`) share. The receiver is a [`RootedGroup`] operand,
/// pushed before `value` is lowered. Unboxing eagerly is only sound when the
/// group pushed nothing: then `value` cannot collect, `reread` hands the
/// original register back, and the emitted IR is that of a plain eager unbox. On the
/// protected path the handle has to come from the *re-read* box, below the value's lowering, so
/// it is derived in [`reread_set_receiver`] instead.
fn eager_set_handle(
    ctx: &mut FnCtx<'_>,
    group: &RootedGroup<'_>,
    method: &str,
) -> Result<Option<String>> {
    if group.is_rooted() {
        return Ok(None);
    }
    let s_box = group.reread(ctx, 0)?;
    Ok(Some(unbox_collection_receiver(ctx, &s_box, method)))
}

/// Re-derive the `Set` receiver handle AFTER `value` has been lowered (#9523).
///
/// Mirrors `math_simple.rs`'s `reread_map_set_receiver_and_key`: on the
/// protected path the box is read back out of its temp-root slot — mandatory,
/// since an evacuating minor inside the value's lowering rewrites the slot and
/// the register pushed beforehand names from-space — and the handle is
/// unboxed from that. On the unprotected path this is the eagerly computed
/// handle and nothing is emitted.
fn reread_set_receiver(
    ctx: &mut FnCtx<'_>,
    group: &RootedGroup<'_>,
    s_handle_unrooted: &Option<String>,
    method: &str,
) -> Result<String> {
    if let Some(handle) = s_handle_unrooted {
        return Ok(handle.clone());
    }
    let s_box = group.reread(ctx, 0)?;
    Ok(unbox_collection_receiver(ctx, &s_box, method))
}

fn guarded_set_number_has(ctx: &mut FnCtx<'_>, set_handle: &str, value_box: &str) -> String {
    let guard_raw = ctx
        .block()
        .call(I32, "js_typed_f64_arg_guard", &[(DOUBLE, value_box)]);
    let guard = ctx.block().icmp_ne(I32, &guard_raw, "0");
    let fast_idx = ctx.new_block("set_number.has.fast");
    let fallback_idx = ctx.new_cold_block("set_number.has.fallback");
    let merge_idx = ctx.new_block("set_number.has.merge");
    let fast_label = ctx.block_label(fast_idx);
    let fallback_label = ctx.block_label(fallback_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().cond_br(&guard, &fast_label, &fallback_label);

    ctx.current_block = fast_idx;
    let value_raw = ctx
        .block()
        .call(DOUBLE, "js_typed_f64_arg_to_raw", &[(DOUBLE, value_box)]);
    let fast_value = ctx.block().call(
        I32,
        "js_set_has_number",
        &[(I64, set_handle), (DOUBLE, &value_raw)],
    );
    record_collection_number_key_selected(
        ctx,
        "SetHas",
        "collection_number_value.set_has",
        &value_raw,
        NumberKeySelected {
            receiver_kind: "set",
            fact_suffix: "number_value_helper",
            helper: "js_set_has_number",
            key_label: "value",
        },
    );
    let after_fast = ctx.block().label.clone();
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    ctx.current_block = fallback_idx;
    let fallback_value =
        ctx.block()
            .call(I32, "js_set_has", &[(I64, set_handle), (DOUBLE, value_box)]);
    record_collection_number_key_fallback(
        ctx,
        "SetHas",
        "collection_number_value.set_has_generic",
        value_box,
        NumberKeyFallback {
            receiver_kind: "set",
            fact_suffix: "number_value_helper",
            helper: "js_set_has",
            reason: "runtime_value_guard_failed",
            key_label: "value",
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

fn guarded_set_number_delete(ctx: &mut FnCtx<'_>, set_handle: &str, value_box: &str) -> String {
    let guard_raw = ctx
        .block()
        .call(I32, "js_typed_f64_arg_guard", &[(DOUBLE, value_box)]);
    let guard = ctx.block().icmp_ne(I32, &guard_raw, "0");
    let fast_idx = ctx.new_block("set_number.delete.fast");
    let fallback_idx = ctx.new_cold_block("set_number.delete.fallback");
    let merge_idx = ctx.new_block("set_number.delete.merge");
    let fast_label = ctx.block_label(fast_idx);
    let fallback_label = ctx.block_label(fallback_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().cond_br(&guard, &fast_label, &fallback_label);

    ctx.current_block = fast_idx;
    let value_raw = ctx
        .block()
        .call(DOUBLE, "js_typed_f64_arg_to_raw", &[(DOUBLE, value_box)]);
    let fast_value = ctx.block().call(
        I32,
        "js_set_delete_number",
        &[(I64, set_handle), (DOUBLE, &value_raw)],
    );
    record_collection_number_key_selected(
        ctx,
        "SetDelete",
        "collection_number_value.set_delete",
        &value_raw,
        NumberKeySelected {
            receiver_kind: "set",
            fact_suffix: "number_value_helper",
            helper: "js_set_delete_number",
            key_label: "value",
        },
    );
    let after_fast = ctx.block().label.clone();
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    ctx.current_block = fallback_idx;
    let fallback_value = ctx.block().call(
        I32,
        "js_set_delete",
        &[(I64, set_handle), (DOUBLE, value_box)],
    );
    record_collection_number_key_fallback(
        ctx,
        "SetDelete",
        "collection_number_value.set_delete_generic",
        value_box,
        NumberKeyFallback {
            receiver_kind: "set",
            fact_suffix: "number_value_helper",
            helper: "js_set_delete",
            reason: "runtime_value_guard_failed",
            key_label: "value",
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

fn is_static_i32_set(ctx: &FnCtx<'_>, set: &Expr) -> bool {
    matches!(set_static_type_args(ctx, set), Some([HirType::Int32]))
}

fn is_static_u32_set(ctx: &FnCtx<'_>, set: &Expr) -> bool {
    match set_static_type_args(ctx, set) {
        Some([value_ty]) => is_perry_u32_type(ctx, value_ty),
        _ => false,
    }
}

fn is_static_f32_set(ctx: &FnCtx<'_>, set: &Expr) -> bool {
    match set_static_type_args(ctx, set) {
        Some([value_ty]) => is_perry_f32_type(ctx, value_ty),
        _ => false,
    }
}

fn is_static_boolean_set(ctx: &FnCtx<'_>, set: &Expr) -> bool {
    matches!(set_static_type_args(ctx, set), Some([HirType::Boolean]))
}

fn can_lower_u32_for_collection_value(ctx: &FnCtx<'_>, value: &Expr) -> bool {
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

fn f32_roundtrips_exact(value: f64) -> bool {
    let narrowed = value as f32;
    (narrowed as f64).to_bits() == value.to_bits()
}

fn can_lower_f32_for_collection_value(value: &Expr) -> bool {
    literal_f64(value).is_some_and(f32_roundtrips_exact)
}

fn can_lower_i1_for_collection_value(ctx: &FnCtx<'_>, value: &Expr) -> bool {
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

pub(crate) fn lower(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<String> {
    match expr {
        Expr::ObjectRest {
            object,
            exclude_keys,
            computed_keys,
        } => {
            if computed_keys.is_empty()
                && let Some(names) = super::object_spread::rest_names(ctx, exclude_keys)
            {
                let source = lower_expr(ctx, object)?;
                return Ok(ctx.block().call(
                    DOUBLE,
                    "js_object_rest_keys",
                    &[(DOUBLE, &source), (PTR, &names)],
                ));
            }
            // `exclude_keys` holds the statically named keys, each built as a
            // literal `Expr::String`. `computed_keys` holds a `{ [k]: v, ...rest }`
            // pattern's computed keys, each a local already holding its
            // property key (string or symbol), which `js_object_rest` matches.
            //
            // Build the excluded-key array FIRST, the same way a literal
            // array of the same keys (`[k1, k2, ...]`) is already built:
            // one inline bump allocation plus N `store double` (the
            // all-literal shape `lower_array_literal` takes when every
            // element is `Expr::String` — pooled interned-string handles,
            // never an allocation of their own, so no operand rooting is
            // needed around them either; see #6951's "emits nothing for
            // the all-literal / all-local shapes"). That replaces one
            // `js_array_alloc_with_length` call plus one
            // `js_array_set_f64_unchecked` call PER excluded key: each of
            // those per-key calls re-derived and re-bounds-checked a
            // receiver this site had just allocated itself, so every
            // check inside (`frozen?`, `has index descriptors?`, `index
            // in range?`) was statically true here.
            //
            // Doing this before lowering `object` — rather than after, as
            // the call-by-call version did — also means `object`'s
            // pointer is derived AFTER the only allocation left in this
            // expression, not cached across it.
            let key_exprs: Vec<Expr> = exclude_keys
                .iter()
                .map(|k| Expr::String(k.clone()))
                .chain(computed_keys.iter().cloned())
                .collect();
            let keys_arr_boxed = lower_array_literal(ctx, &key_exprs)?;
            // #11789 sweep: the excluded-keys array is held across the
            // object's evaluation (an arbitrary call), so it is rooted there
            // and its pointer re-derived below it.
            let mut rest_group = crate::rooting::open_rooted_group(1);
            let keys_root = rest_group.adopt_emitted(
                ctx,
                crate::rooting::Repr::Boxed,
                &keys_arr_boxed,
                crate::rooting::operand_may_collect(ctx, object),
            );
            let obj_box = lower_expr(ctx, object)?;
            let keys_arr_boxed = rest_group.reread_emitted(ctx, keys_root);
            let blk = ctx.block();
            let keys_arr = {
                let bits = blk.bitcast_double_to_i64(&keys_arr_boxed);
                blk.and(I64, &bits, POINTER_MASK_I64)
            };
            // The source is any value: a string has its characters to copy.
            let rest_ptr = blk.call(
                I64,
                "js_object_rest",
                &[(DOUBLE, &obj_box), (I64, &keys_arr)],
            );
            let boxed = nanbox_pointer_inline(blk, &rest_ptr);
            rest_group.release(ctx);
            Ok(boxed)
        }

        // -------- BigInt(literal) --------
        // The HIR carries the literal as a string for arbitrary
        // precision. We hand it to the runtime as a UTF-8 byte
        // pointer + length.
        //
        // Tagged with BIGINT_TAG (not POINTER_TAG): `typeof 5n`
        // reads the top 16 bits to distinguish `"bigint"` from
        // `"object"`, and `js_dynamic_add`/`_sub`/`_mul`/`_div`/`_mod`
        // use `JSValue::is_bigint()` which also checks that tag —
        // literals tagged as POINTER_TAG fooled both sites, which is
        // why arithmetic used to collapse to `NaN`. Closes GH #33.
        Expr::BigInt(s) => {
            let bytes_idx = ctx.strings.intern(s);
            let bytes_global = format!("@{}", ctx.strings.entry(bytes_idx).bytes_global);
            let len_str = (s.len() as u32).to_string();
            let blk = ctx.block();
            let result = blk.call(
                I64,
                "js_bigint_from_string",
                &[(PTR, &bytes_global), (I32, &len_str)],
            );
            Ok(nanbox_bigint_inline(blk, &result))
        }

        // -------- BigInt(value) coercion --------
        // `BigInt(42)`, `BigInt("9223372036854775807")`, `BigInt(someBigInt)`.
        // The runtime helper inspects the NaN-box tag and dispatches:
        // bigint → pass-through, int32 → i64 conversion, string →
        // parse, undefined/null → 0n, f64 → truncate-to-i64. Result
        // is a raw `BigIntHeader*`; we NaN-box with BIGINT_TAG so
        // later sites see `typeof === "bigint"` and the dynamic-
        // arithmetic check `is_bigint()` both succeed.
        Expr::BigIntCoerce(operand) => {
            let v = lower_expr(ctx, operand)?;
            let blk = ctx.block();
            let ptr = blk.call(I64, "js_bigint_from_f64", &[(DOUBLE, &v)]);
            Ok(nanbox_bigint_inline(blk, &ptr))
        }

        // -------- arr.sort(comparator) -> same array (in place) --------
        // The HIR variant always carries a comparator. If the comparator
        // is a synthetic "default" marker `js_array_sort_default` would apply, but the
        // user-comparator path is always used.
        Expr::ArraySort { array, comparator } => {
            let ordering = super::numeric_order::numeric_order(ctx, comparator);
            let key = match &ordering {
                Some(perry_hir::analysis::NumericOrder::Keyed { property, .. }) => {
                    Some(Expr::String(property.clone()))
                }
                _ => None,
            };
            // A literal key may allocate too. Root it with the original
            // operands before extracting either receiver/comparator handle.
            let mut rooted_operands: Vec<&Expr> = vec![array, comparator];
            if let Some(key) = &key {
                rooted_operands.push(key);
            }
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let arr_box = rooted_values[0].clone();
            let cmp_box = rooted_values[1].clone();
            let blk = ctx.block();
            let arr_handle = unbox_cell_or_zero(blk, &arr_box);
            // #2796: validate the comparator (function | undefined) before
            // sorting — throws TypeError for any other value, returns 0
            // (default sort) for undefined.
            let cmp_handle = blk.call(I64, "js_validate_array_comparator", &[(DOUBLE, &cmp_box)]);
            // The HIR certificate proves only callback effects/ordering.
            // The runtime admits the actual receiver shape and key domain;
            // type annotations never establish either of those facts.
            let result = match ordering {
                Some(order) => {
                    let direction = match order {
                        perry_hir::analysis::NumericOrder::Ascending => "1",
                        perry_hir::analysis::NumericOrder::Descending => "-1",
                        perry_hir::analysis::NumericOrder::Keyed { descending, .. } => {
                            if descending { "-1" } else { "1" }
                        }
                    };
                    if key.is_some() {
                        blk.call(
                            I64,
                            "js_array_sort_key_order",
                            &[
                                (I64, &arr_handle),
                                (I64, &cmp_handle),
                                (I32, direction),
                                (DOUBLE, &rooted_values[2]),
                            ],
                        )
                    } else {
                        blk.call(
                            I64,
                            "js_array_sort_numeric_order",
                            &[(I64, &arr_handle), (I64, &cmp_handle), (I32, direction)],
                        )
                    }
                }
                None => blk.call(
                    I64,
                    "js_array_sort_with_comparator",
                    &[(I64, &arr_handle), (I64, &cmp_handle)],
                ),
            };
            let rooted_result = nanbox_pointer_inline(blk, &result);
            rooted_group.release(ctx);
            Ok(rooted_result)
        }

        // -------- arr.reduce(callback, initial?) -> value --------
        Expr::ArrayReduce {
            array,
            callback,
            initial,
        }
        | Expr::ArrayReduceRight {
            array,
            callback,
            initial,
        } => {
            if let Some(value) = crate::try_lower!(
                ctx,
                super::logical_collections::array_callback_loop::try_lower(ctx, expr)
            )? {
                return Ok(value);
            }
            // The initial value is evaluated after the callback and can
            // allocate. Validation is another collecting window: hold all
            // three operands and read each below its last collection point.
            let mut rooted_group = crate::rooting::open_rooted_group(3);
            rooted_group.lower(ctx, array, true)?;
            rooted_group.lower(ctx, callback, true)?;
            if let Some(init_expr) = initial {
                rooted_group.lower(ctx, init_expr, true)?;
            }
            let cb_box = rooted_group.reread(ctx, 1)?;
            // #4091: throw TypeError for a non-callable callback before iterating.
            let cb_handle =
                ctx.block()
                    .call(I64, "js_validate_array_callback", &[(DOUBLE, &cb_box)]);
            let arr_box = rooted_group.reread(ctx, 0)?;
            let arr_handle = unbox_cell_or_zero(ctx.block(), &arr_box);
            let (has_init, init_use) = if initial.is_some() {
                ("1", rooted_group.reread(ctx, 2)?)
            } else {
                ("0", "0.0".to_string())
            };
            let runtime_fn = if matches!(expr, Expr::ArrayReduceRight { .. }) {
                "js_array_reduce_right"
            } else {
                "js_array_reduce"
            };
            let rooted_result = ctx.block().call(
                DOUBLE,
                runtime_fn,
                &[
                    (I64, &arr_handle),
                    (I64, &cb_handle),
                    (I32, has_init),
                    (DOUBLE, &init_use),
                ],
            );
            rooted_group.release(ctx);
            Ok(rooted_result)
        }

        // -------- enum members lower to constants --------
        Expr::EnumMember {
            enum_name,
            member_name,
        } => {
            let key = (enum_name.clone(), member_name.clone());
            let val = ctx.enums.get(&key).ok_or_else(|| {
                anyhow!(
                    "perry-codegen: enum member {}.{} not found in enums table",
                    enum_name,
                    member_name
                )
            })?;
            match val {
                perry_hir::EnumValue::Number(n) => {
                    Ok(double_literal(if *n == 0.0 { 0.0 } else { *n }))
                }
                perry_hir::EnumValue::Computed => {
                    anyhow::bail!("computed enum member must read its runtime binding")
                }
                perry_hir::EnumValue::String(s) => {
                    // Intern the string and load the handle global at the
                    // use site, just like a regular string literal.
                    let key_idx = ctx.strings.intern(s);
                    let handle_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
                    Ok(ctx.block().load(DOUBLE, &handle_global))
                }
            }
        }

        // -------- fs.existsSync(path) -> boolean --------
        Expr::FsExistsSync(path) => {
            let p = lower_expr(ctx, path)?;
            let blk = ctx.block();
            let i32_v = blk.call(I32, "js_fs_exists_sync", &[(DOUBLE, &p)]);
            Ok(i32_bool_to_nanbox(blk, &i32_v))
        }

        // -------- Number(value) coercion --------
        Expr::NumberCoerce(operand) => {
            if let Some(d) = super::bigint64::try_lower_number(ctx, operand)? {
                return Ok(d);
            }
            let already_number = number_coerce_operand_is_already_primitive_number(ctx, operand);
            let v = lower_expr(ctx, operand)?;
            if already_number {
                Ok(v)
            } else {
                Ok(ctx
                    .block()
                    .call(DOUBLE, "js_number_from_value", &[(DOUBLE, &v)]))
            }
        }

        // -------- set.add(value) — updates the local in place --------
        Expr::SetAdd { set_id, value } => {
            let set_expr = Expr::LocalGet(*set_id);
            let receiver_i32_set = is_static_i32_set(ctx, &set_expr);
            let use_i32_set = receiver_i32_set && can_lower_i32_for_collection_value(ctx, value);
            let receiver_u32_set = is_static_u32_set(ctx, &set_expr);
            let use_u32_set = receiver_u32_set && can_lower_u32_for_collection_value(ctx, value);
            let receiver_f32_set = is_static_f32_set(ctx, &set_expr);
            let use_f32_set = receiver_f32_set && can_lower_f32_for_collection_value(value);
            let receiver_boolean_set = is_static_boolean_set(ctx, &set_expr);
            let use_boolean_set =
                receiver_boolean_set && can_lower_i1_for_collection_value(ctx, value);
            let receiver_number_set = is_static_number_set(ctx, &set_expr);
            let use_number_set = receiver_number_set
                && crate::codegen::typed_arg_is_guard_candidate(
                    ctx,
                    crate::codegen::TypedParamRep::F64,
                    value,
                );
            let receiver_string_set = is_static_string_set(ctx, &set_expr);
            let value_is_string = string_value_is_runtime_guaranteed(ctx, value);
            let use_string_set = receiver_string_set && value_is_string;
            let new_handle = if use_i32_set {
                let value_i32 =
                    lower_expr_native(ctx, value, crate::native_value::ExpectedNativeRep::I32)?;
                let set_box = lower_expr(ctx, &set_expr)?;
                let set_handle = unbox_collection_receiver(ctx, &set_box, "add");
                let new_handle = {
                    let blk = ctx.block();
                    blk.call(
                        I64,
                        "js_set_add_i32",
                        &[(I64, &set_handle), (I32, &value_i32.value)],
                    )
                };
                record_collection_typed_value_selected(
                    ctx,
                    "SetAdd",
                    "collection_typed_value.set_add_i32",
                    &value_i32,
                    TypedValueSelected {
                        receiver_kind: "set",
                        fact_suffix: "int32_value_helper",
                        helper: "js_set_add_i32",
                        slot_boundary: "set_slot",
                    },
                );
                new_handle
            } else if use_u32_set {
                let value_u32 =
                    lower_expr_native(ctx, value, crate::native_value::ExpectedNativeRep::U32)?;
                let set_box = lower_expr(ctx, &set_expr)?;
                let set_handle = unbox_collection_receiver(ctx, &set_box, "add");
                let new_handle = {
                    let blk = ctx.block();
                    blk.call(
                        I64,
                        "js_set_add_u32",
                        &[(I64, &set_handle), (I32, &value_u32.value)],
                    )
                };
                record_collection_typed_value_selected(
                    ctx,
                    "SetAdd",
                    "collection_typed_value.set_add_u32",
                    &value_u32,
                    TypedValueSelected {
                        receiver_kind: "set",
                        fact_suffix: "uint32_value_helper",
                        helper: "js_set_add_u32",
                        slot_boundary: "set_slot",
                    },
                );
                new_handle
            } else if use_f32_set {
                let value_f32 =
                    lower_expr_native(ctx, value, crate::native_value::ExpectedNativeRep::F32)?;
                let set_box = lower_expr(ctx, &set_expr)?;
                let set_handle = unbox_collection_receiver(ctx, &set_box, "add");
                let new_handle = {
                    let blk = ctx.block();
                    blk.call(
                        I64,
                        "js_set_add_f32",
                        &[(I64, &set_handle), (F32, &value_f32.value)],
                    )
                };
                record_collection_typed_value_selected(
                    ctx,
                    "SetAdd",
                    "collection_typed_value.set_add_f32",
                    &value_f32,
                    TypedValueSelected {
                        receiver_kind: "set",
                        fact_suffix: "float32_value_helper",
                        helper: "js_set_add_f32",
                        slot_boundary: "set_slot",
                    },
                );
                new_handle
            } else if use_boolean_set {
                let value_i1 =
                    lower_expr_native(ctx, value, crate::native_value::ExpectedNativeRep::I1)?;
                let set_box = lower_expr(ctx, &set_expr)?;
                let set_handle = unbox_collection_receiver(ctx, &set_box, "add");
                let new_handle = {
                    let blk = ctx.block();
                    let value_i32 = blk.zext(I1, &value_i1.value, I32);
                    blk.call(
                        I64,
                        "js_set_add_bool",
                        &[(I64, &set_handle), (I32, &value_i32)],
                    )
                };
                record_collection_typed_value_selected(
                    ctx,
                    "SetAdd",
                    "collection_typed_value.set_add_bool",
                    &value_i1,
                    TypedValueSelected {
                        receiver_kind: "set",
                        fact_suffix: "boolean_value_helper",
                        helper: "js_set_add_bool",
                        slot_boundary: "set_slot",
                    },
                );
                new_handle
            } else if use_number_set {
                let rooted_operands: [&perry_hir::Expr; 2] = [value, &set_expr];
                let (rooted_values, rooted_group) =
                    crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
                let v = rooted_values[0].clone();
                let set_box = rooted_values[1].clone();
                let set_handle = unbox_collection_receiver(ctx, &set_box, "add");
                let rooted_result = guarded_set_number_add(ctx, &set_handle, &v);
                rooted_group.release(ctx);
                rooted_result
            } else {
                let set_box = lower_expr(ctx, &set_expr)?;
                let set_handle = unbox_collection_receiver(ctx, &set_box, "add");
                if use_string_set {
                    let value_ref = lower_expr_native(
                        ctx,
                        value,
                        crate::native_value::ExpectedNativeRep::StringRef,
                    )?;
                    let new_handle = {
                        let blk = ctx.block();

                        blk.call(
                            I64,
                            "js_set_add_string",
                            &[(I64, &set_handle), (I64, &value_ref.value)],
                        )
                    };
                    record_collection_string_key_selected(
                        ctx,
                        "SetAdd",
                        "collection_string_key.set_add",
                        &value_ref.value,
                        "set",
                        "js_set_add_string",
                    );
                    record_collection_typed_value_selected(
                        ctx,
                        "SetAdd",
                        "collection_typed_value.set_add_string",
                        &value_ref,
                        TypedValueSelected {
                            receiver_kind: "set",
                            fact_suffix: "string_value_helper",
                            helper: "js_set_add_string",
                            slot_boundary: "set_slot",
                        },
                    );
                    new_handle
                } else {
                    let v = lower_expr(ctx, value)?;
                    let new_handle = {
                        let blk = ctx.block();
                        blk.call(I64, "js_set_add", &[(I64, &set_handle), (DOUBLE, &v)])
                    };
                    let reason = if receiver_string_set {
                        "value_expr_not_definitely_string"
                    } else {
                        "receiver_value_not_static_string"
                    };
                    if receiver_i32_set {
                        record_collection_typed_value_fallback(
                            ctx,
                            "SetAdd",
                            "collection_typed_value.set_add_generic",
                            &v,
                            TypedValueFallback {
                                receiver_kind: "set",
                                fact_suffix: "int32_value_helper",
                                helper: "js_set_add",
                                reason: "value_expr_not_native_i32",
                            },
                        );
                    } else if receiver_u32_set {
                        record_collection_typed_value_fallback(
                            ctx,
                            "SetAdd",
                            "collection_typed_value.set_add_generic",
                            &v,
                            TypedValueFallback {
                                receiver_kind: "set",
                                fact_suffix: "uint32_value_helper",
                                helper: "js_set_add",
                                reason: "value_expr_not_native_u32",
                            },
                        );
                    } else if receiver_f32_set {
                        record_collection_typed_value_fallback(
                            ctx,
                            "SetAdd",
                            "collection_typed_value.set_add_generic",
                            &v,
                            TypedValueFallback {
                                receiver_kind: "set",
                                fact_suffix: "float32_value_helper",
                                helper: "js_set_add",
                                reason: "value_expr_not_native_f32",
                            },
                        );
                    } else if receiver_boolean_set {
                        record_collection_typed_value_fallback(
                            ctx,
                            "SetAdd",
                            "collection_typed_value.set_add_generic",
                            &v,
                            TypedValueFallback {
                                receiver_kind: "set",
                                fact_suffix: "boolean_value_helper",
                                helper: "js_set_add",
                                reason: "value_expr_not_native_i1",
                            },
                        );
                    } else if receiver_number_set {
                        record_collection_number_key_fallback(
                            ctx,
                            "SetAdd",
                            "collection_number_value.set_add_generic",
                            &v,
                            NumberKeyFallback {
                                receiver_kind: "set",
                                fact_suffix: "number_value_helper",
                                helper: "js_set_add",
                                reason: "value_expr_not_numeric",
                                key_label: "value",
                            },
                        );
                    } else {
                        record_collection_string_key_fallback(
                            ctx,
                            "SetAdd",
                            "collection_string_key.set_add_generic",
                            &v,
                            "set",
                            "js_set_add",
                            reason,
                        );
                    }
                    new_handle
                }
            };
            let blk = ctx.block();
            // `js_set_add*` mutate the set in place and ALWAYS return the same
            // `SetHeader` pointer they were given — `ensure_capacity` reallocs
            // only the internal elements buffer, never the header. So there is
            // no "realloc'd pointer" to write back: the previous writeback to
            // `set_id`'s storage was vestigial (copied from the array-push
            // pattern) and actively WRONG for a boxed/mutable closure capture —
            // it overwrote the capture SLOT (which holds a box pointer) with the
            // Set value, so the next read dereferenced the Set-as-box and saw
            // `undefined` (Next.js turbopack runtime: `loadedChunks.add(p)`
            // silently cleared the module-level `loadedChunks` Set captured by
            // the chunk-loader closure, SIGSEGV on the next `.add`). GC moves of
            // the header are handled by root rewriting of the variable slot, not
            // here. (origin/main bugfix; preserved over the scalar fast-path
            // restructure that produces `new_handle` above.)
            Ok(nanbox_pointer_inline(blk, &new_handle))
        }

        // -------- set.has(value) -> boolean --------
        Expr::SetHas { set, value } => {
            let receiver_i32_set = is_static_i32_set(ctx, set);
            let use_i32_set = receiver_i32_set && can_lower_i32_for_collection_value(ctx, value);
            let receiver_u32_set = is_static_u32_set(ctx, set);
            let use_u32_set = receiver_u32_set && can_lower_u32_for_collection_value(ctx, value);
            let receiver_f32_set = is_static_f32_set(ctx, set);
            let use_f32_set = receiver_f32_set && can_lower_f32_for_collection_value(value);
            let receiver_boolean_set = is_static_boolean_set(ctx, set);
            let use_boolean_set =
                receiver_boolean_set && can_lower_i1_for_collection_value(ctx, value);
            let receiver_number_set = is_static_number_set(ctx, set);
            let use_number_set = receiver_number_set
                && crate::codegen::typed_arg_is_guard_candidate(
                    ctx,
                    crate::codegen::TypedParamRep::F64,
                    value,
                );
            let use_string_set =
                is_static_string_set(ctx, set) && string_value_is_runtime_guaranteed(ctx, value);
            // #9523: the receiver is not unboxed to a raw `i64` before `value` is lowered: that would
            // be a bare SSA register across an arbitrary allocation (the #6970 shape of `MapGet` /
            // `MapHas` / `MapDelete`). Root the receiver across the value's
            // lowering and derive the handle from the re-read box; when the value cannot collect nothing is pushed and the
            // eager unbox keeps the IR byte for byte.
            let value_collects = operand_may_collect(ctx, value);
            let i32_v = with_rooted_group(ctx, 1, |ctx, group| {
                group.lower(ctx, set, value_collects)?;
                let s_handle_unrooted = eager_set_handle(ctx, group, "has")?;
                let i32_v = if use_i32_set {
                    let value_i32 =
                        lower_expr_native(ctx, value, crate::native_value::ExpectedNativeRep::I32)?;
                    let s_handle = reread_set_receiver(ctx, group, &s_handle_unrooted, "has")?;
                    let i32_v = {
                        let blk = ctx.block();
                        blk.call(
                            I32,
                            "js_set_has_i32",
                            &[(I64, &s_handle), (I32, &value_i32.value)],
                        )
                    };
                    record_collection_typed_value_selected(
                        ctx,
                        "SetHas",
                        "collection_typed_value.set_has_i32",
                        &value_i32,
                        TypedValueSelected {
                            receiver_kind: "set",
                            fact_suffix: "int32_value_helper",
                            helper: "js_set_has_i32",
                            slot_boundary: "set_slot",
                        },
                    );
                    i32_v
                } else if use_u32_set {
                    let value_u32 =
                        lower_expr_native(ctx, value, crate::native_value::ExpectedNativeRep::U32)?;
                    let s_handle = reread_set_receiver(ctx, group, &s_handle_unrooted, "has")?;
                    let i32_v = {
                        let blk = ctx.block();
                        blk.call(
                            I32,
                            "js_set_has_u32",
                            &[(I64, &s_handle), (I32, &value_u32.value)],
                        )
                    };
                    record_collection_typed_value_selected(
                        ctx,
                        "SetHas",
                        "collection_typed_value.set_has_u32",
                        &value_u32,
                        TypedValueSelected {
                            receiver_kind: "set",
                            fact_suffix: "uint32_value_helper",
                            helper: "js_set_has_u32",
                            slot_boundary: "set_slot",
                        },
                    );
                    i32_v
                } else if use_f32_set {
                    let value_f32 =
                        lower_expr_native(ctx, value, crate::native_value::ExpectedNativeRep::F32)?;
                    let s_handle = reread_set_receiver(ctx, group, &s_handle_unrooted, "has")?;
                    let i32_v = {
                        let blk = ctx.block();
                        blk.call(
                            I32,
                            "js_set_has_f32",
                            &[(I64, &s_handle), (F32, &value_f32.value)],
                        )
                    };
                    record_collection_typed_value_selected(
                        ctx,
                        "SetHas",
                        "collection_typed_value.set_has_f32",
                        &value_f32,
                        TypedValueSelected {
                            receiver_kind: "set",
                            fact_suffix: "float32_value_helper",
                            helper: "js_set_has_f32",
                            slot_boundary: "set_slot",
                        },
                    );
                    i32_v
                } else if use_boolean_set {
                    let value_i1 =
                        lower_expr_native(ctx, value, crate::native_value::ExpectedNativeRep::I1)?;
                    let s_handle = reread_set_receiver(ctx, group, &s_handle_unrooted, "has")?;
                    let i32_v = {
                        let blk = ctx.block();
                        let value_i32 = blk.zext(I1, &value_i1.value, I32);
                        blk.call(
                            I32,
                            "js_set_has_bool",
                            &[(I64, &s_handle), (I32, &value_i32)],
                        )
                    };
                    record_collection_typed_value_selected(
                        ctx,
                        "SetHas",
                        "collection_typed_value.set_has_bool",
                        &value_i1,
                        TypedValueSelected {
                            receiver_kind: "set",
                            fact_suffix: "boolean_value_helper",
                            helper: "js_set_has_bool",
                            slot_boundary: "set_slot",
                        },
                    );
                    i32_v
                } else if use_number_set {
                    let v_box = lower_expr(ctx, value)?;
                    let s_handle = reread_set_receiver(ctx, group, &s_handle_unrooted, "has")?;
                    guarded_set_number_has(ctx, &s_handle, &v_box)
                } else {
                    if use_string_set {
                        let value_ref = lower_expr_native(
                            ctx,
                            value,
                            crate::native_value::ExpectedNativeRep::StringRef,
                        )?;
                        let s_handle = reread_set_receiver(ctx, group, &s_handle_unrooted, "has")?;
                        let i32_v = {
                            let blk = ctx.block();

                            blk.call(
                                I32,
                                "js_set_has_string",
                                &[(I64, &s_handle), (I64, &value_ref.value)],
                            )
                        };
                        record_collection_string_key_selected(
                            ctx,
                            "SetHas",
                            "collection_string_key.set_has",
                            &value_ref.value,
                            "set",
                            "js_set_has_string",
                        );
                        record_collection_typed_value_selected(
                            ctx,
                            "SetHas",
                            "collection_typed_value.set_has_string",
                            &value_ref,
                            TypedValueSelected {
                                receiver_kind: "set",
                                fact_suffix: "string_value_helper",
                                helper: "js_set_has_string",
                                slot_boundary: "set_slot",
                            },
                        );
                        i32_v
                    } else {
                        let v_box = lower_expr(ctx, value)?;
                        let s_handle = reread_set_receiver(ctx, group, &s_handle_unrooted, "has")?;
                        let i32_v = {
                            let blk = ctx.block();
                            blk.call(I32, "js_set_has", &[(I64, &s_handle), (DOUBLE, &v_box)])
                        };
                        if receiver_i32_set {
                            record_collection_typed_value_fallback(
                                ctx,
                                "SetHas",
                                "collection_typed_value.set_has_generic",
                                &v_box,
                                TypedValueFallback {
                                    receiver_kind: "set",
                                    fact_suffix: "int32_value_helper",
                                    helper: "js_set_has",
                                    reason: "value_expr_not_native_i32",
                                },
                            );
                        } else if receiver_u32_set {
                            record_collection_typed_value_fallback(
                                ctx,
                                "SetHas",
                                "collection_typed_value.set_has_generic",
                                &v_box,
                                TypedValueFallback {
                                    receiver_kind: "set",
                                    fact_suffix: "uint32_value_helper",
                                    helper: "js_set_has",
                                    reason: "value_expr_not_native_u32",
                                },
                            );
                        } else if receiver_f32_set {
                            record_collection_typed_value_fallback(
                                ctx,
                                "SetHas",
                                "collection_typed_value.set_has_generic",
                                &v_box,
                                TypedValueFallback {
                                    receiver_kind: "set",
                                    fact_suffix: "float32_value_helper",
                                    helper: "js_set_has",
                                    reason: "value_expr_not_native_f32",
                                },
                            );
                        } else if receiver_boolean_set {
                            record_collection_typed_value_fallback(
                                ctx,
                                "SetHas",
                                "collection_typed_value.set_has_generic",
                                &v_box,
                                TypedValueFallback {
                                    receiver_kind: "set",
                                    fact_suffix: "boolean_value_helper",
                                    helper: "js_set_has",
                                    reason: "value_expr_not_native_i1",
                                },
                            );
                        } else if receiver_number_set {
                            record_collection_number_key_fallback(
                                ctx,
                                "SetHas",
                                "collection_number_value.set_has_generic",
                                &v_box,
                                NumberKeyFallback {
                                    receiver_kind: "set",
                                    fact_suffix: "number_value_helper",
                                    helper: "js_set_has",
                                    reason: "value_expr_not_numeric",
                                    key_label: "value",
                                },
                            );
                        } else {
                            record_collection_string_key_fallback(
                                ctx,
                                "SetHas",
                                "collection_string_key.set_has_generic",
                                &v_box,
                                "set",
                                "js_set_has",
                                "receiver_or_value_not_static_string",
                            );
                        }
                        i32_v
                    }
                };
                Ok(i32_v)
            })?;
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

        // -------- set.delete(value) -> boolean --------
        Expr::SetDelete { set, value } => {
            let receiver_i32_set = is_static_i32_set(ctx, set);
            let use_i32_set = receiver_i32_set && can_lower_i32_for_collection_value(ctx, value);
            let receiver_u32_set = is_static_u32_set(ctx, set);
            let use_u32_set = receiver_u32_set && can_lower_u32_for_collection_value(ctx, value);
            let receiver_f32_set = is_static_f32_set(ctx, set);
            let use_f32_set = receiver_f32_set && can_lower_f32_for_collection_value(value);
            let receiver_boolean_set = is_static_boolean_set(ctx, set);
            let use_boolean_set =
                receiver_boolean_set && can_lower_i1_for_collection_value(ctx, value);
            let receiver_number_set = is_static_number_set(ctx, set);
            let use_number_set = receiver_number_set
                && crate::codegen::typed_arg_is_guard_candidate(
                    ctx,
                    crate::codegen::TypedParamRep::F64,
                    value,
                );
            let use_string_set =
                is_static_string_set(ctx, set) && string_value_is_runtime_guaranteed(ctx, value);
            // #9523: the receiver is not unboxed to a raw `i64` before `value` is lowered: that would
            // be a bare SSA register across an arbitrary allocation (the #6970 shape of `MapGet` /
            // `MapHas` / `MapDelete`). Root the receiver across the value's
            // lowering and derive the handle from the re-read box; when the value cannot collect nothing is pushed and the
            // eager unbox keeps the IR byte for byte.
            let value_collects = operand_may_collect(ctx, value);
            let i32_v = with_rooted_group(ctx, 1, |ctx, group| {
                group.lower(ctx, set, value_collects)?;
                let s_handle_unrooted = eager_set_handle(ctx, group, "delete")?;
                let i32_v = if use_i32_set {
                    let value_i32 =
                        lower_expr_native(ctx, value, crate::native_value::ExpectedNativeRep::I32)?;
                    let s_handle = reread_set_receiver(ctx, group, &s_handle_unrooted, "delete")?;
                    let i32_v = {
                        let blk = ctx.block();
                        blk.call(
                            I32,
                            "js_set_delete_i32",
                            &[(I64, &s_handle), (I32, &value_i32.value)],
                        )
                    };
                    record_collection_typed_value_selected(
                        ctx,
                        "SetDelete",
                        "collection_typed_value.set_delete_i32",
                        &value_i32,
                        TypedValueSelected {
                            receiver_kind: "set",
                            fact_suffix: "int32_value_helper",
                            helper: "js_set_delete_i32",
                            slot_boundary: "set_slot",
                        },
                    );
                    i32_v
                } else if use_u32_set {
                    let value_u32 =
                        lower_expr_native(ctx, value, crate::native_value::ExpectedNativeRep::U32)?;
                    let s_handle = reread_set_receiver(ctx, group, &s_handle_unrooted, "delete")?;
                    let i32_v = {
                        let blk = ctx.block();
                        blk.call(
                            I32,
                            "js_set_delete_u32",
                            &[(I64, &s_handle), (I32, &value_u32.value)],
                        )
                    };
                    record_collection_typed_value_selected(
                        ctx,
                        "SetDelete",
                        "collection_typed_value.set_delete_u32",
                        &value_u32,
                        TypedValueSelected {
                            receiver_kind: "set",
                            fact_suffix: "uint32_value_helper",
                            helper: "js_set_delete_u32",
                            slot_boundary: "set_slot",
                        },
                    );
                    i32_v
                } else if use_f32_set {
                    let value_f32 =
                        lower_expr_native(ctx, value, crate::native_value::ExpectedNativeRep::F32)?;
                    let s_handle = reread_set_receiver(ctx, group, &s_handle_unrooted, "delete")?;
                    let i32_v = {
                        let blk = ctx.block();
                        blk.call(
                            I32,
                            "js_set_delete_f32",
                            &[(I64, &s_handle), (F32, &value_f32.value)],
                        )
                    };
                    record_collection_typed_value_selected(
                        ctx,
                        "SetDelete",
                        "collection_typed_value.set_delete_f32",
                        &value_f32,
                        TypedValueSelected {
                            receiver_kind: "set",
                            fact_suffix: "float32_value_helper",
                            helper: "js_set_delete_f32",
                            slot_boundary: "set_slot",
                        },
                    );
                    i32_v
                } else if use_boolean_set {
                    let value_i1 =
                        lower_expr_native(ctx, value, crate::native_value::ExpectedNativeRep::I1)?;
                    let s_handle = reread_set_receiver(ctx, group, &s_handle_unrooted, "delete")?;
                    let i32_v = {
                        let blk = ctx.block();
                        let value_i32 = blk.zext(I1, &value_i1.value, I32);
                        blk.call(
                            I32,
                            "js_set_delete_bool",
                            &[(I64, &s_handle), (I32, &value_i32)],
                        )
                    };
                    record_collection_typed_value_selected(
                        ctx,
                        "SetDelete",
                        "collection_typed_value.set_delete_bool",
                        &value_i1,
                        TypedValueSelected {
                            receiver_kind: "set",
                            fact_suffix: "boolean_value_helper",
                            helper: "js_set_delete_bool",
                            slot_boundary: "set_slot",
                        },
                    );
                    i32_v
                } else if use_number_set {
                    let v_box = lower_expr(ctx, value)?;
                    let s_handle = reread_set_receiver(ctx, group, &s_handle_unrooted, "delete")?;
                    guarded_set_number_delete(ctx, &s_handle, &v_box)
                } else {
                    if use_string_set {
                        let value_ref = lower_expr_native(
                            ctx,
                            value,
                            crate::native_value::ExpectedNativeRep::StringRef,
                        )?;
                        let s_handle =
                            reread_set_receiver(ctx, group, &s_handle_unrooted, "delete")?;
                        let i32_v = {
                            let blk = ctx.block();

                            blk.call(
                                I32,
                                "js_set_delete_string",
                                &[(I64, &s_handle), (I64, &value_ref.value)],
                            )
                        };
                        record_collection_string_key_selected(
                            ctx,
                            "SetDelete",
                            "collection_string_key.set_delete",
                            &value_ref.value,
                            "set",
                            "js_set_delete_string",
                        );
                        record_collection_typed_value_selected(
                            ctx,
                            "SetDelete",
                            "collection_typed_value.set_delete_string",
                            &value_ref,
                            TypedValueSelected {
                                receiver_kind: "set",
                                fact_suffix: "string_value_helper",
                                helper: "js_set_delete_string",
                                slot_boundary: "set_slot",
                            },
                        );
                        i32_v
                    } else {
                        let v_box = lower_expr(ctx, value)?;
                        let s_handle =
                            reread_set_receiver(ctx, group, &s_handle_unrooted, "delete")?;
                        let i32_v = {
                            let blk = ctx.block();
                            blk.call(I32, "js_set_delete", &[(I64, &s_handle), (DOUBLE, &v_box)])
                        };
                        if receiver_i32_set {
                            record_collection_typed_value_fallback(
                                ctx,
                                "SetDelete",
                                "collection_typed_value.set_delete_generic",
                                &v_box,
                                TypedValueFallback {
                                    receiver_kind: "set",
                                    fact_suffix: "int32_value_helper",
                                    helper: "js_set_delete",
                                    reason: "value_expr_not_native_i32",
                                },
                            );
                        } else if receiver_u32_set {
                            record_collection_typed_value_fallback(
                                ctx,
                                "SetDelete",
                                "collection_typed_value.set_delete_generic",
                                &v_box,
                                TypedValueFallback {
                                    receiver_kind: "set",
                                    fact_suffix: "uint32_value_helper",
                                    helper: "js_set_delete",
                                    reason: "value_expr_not_native_u32",
                                },
                            );
                        } else if receiver_f32_set {
                            record_collection_typed_value_fallback(
                                ctx,
                                "SetDelete",
                                "collection_typed_value.set_delete_generic",
                                &v_box,
                                TypedValueFallback {
                                    receiver_kind: "set",
                                    fact_suffix: "float32_value_helper",
                                    helper: "js_set_delete",
                                    reason: "value_expr_not_native_f32",
                                },
                            );
                        } else if receiver_boolean_set {
                            record_collection_typed_value_fallback(
                                ctx,
                                "SetDelete",
                                "collection_typed_value.set_delete_generic",
                                &v_box,
                                TypedValueFallback {
                                    receiver_kind: "set",
                                    fact_suffix: "boolean_value_helper",
                                    helper: "js_set_delete",
                                    reason: "value_expr_not_native_i1",
                                },
                            );
                        } else if receiver_number_set {
                            record_collection_number_key_fallback(
                                ctx,
                                "SetDelete",
                                "collection_number_value.set_delete_generic",
                                &v_box,
                                NumberKeyFallback {
                                    receiver_kind: "set",
                                    fact_suffix: "number_value_helper",
                                    helper: "js_set_delete",
                                    reason: "value_expr_not_numeric",
                                    key_label: "value",
                                },
                            );
                        } else {
                            record_collection_string_key_fallback(
                                ctx,
                                "SetDelete",
                                "collection_string_key.set_delete_generic",
                                &v_box,
                                "set",
                                "js_set_delete",
                                "receiver_or_value_not_static_string",
                            );
                        }
                        i32_v
                    }
                };
                Ok(i32_v)
            })?;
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

        // -------- set.size -> number --------
        Expr::SetSize(set) => {
            let s_box = lower_expr(ctx, set)?;
            let s_handle = unbox_collection_receiver(ctx, &s_box, "size");
            let blk = ctx.block();
            let i32_v = blk.call(I32, "js_set_size", &[(I64, &s_handle)]);
            Ok(blk.sitofp(I32, &i32_v, DOUBLE))
        }

        Expr::FsWriteFileSync(path, content) => {
            let rooted_operands: [&perry_hir::Expr; 2] = [path, content];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let p = rooted_values[0].clone();
            let c = rooted_values[1].clone();
            // js_fs_write_file_sync returns i32 (1=success). Discard the
            // result; fs.writeFileSync is void in JS.
            let _ = ctx
                .block()
                .call(I32, "js_fs_write_file_sync", &[(DOUBLE, &p), (DOUBLE, &c)]);
            let rooted_result = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
            rooted_group.release(ctx);
            Ok(rooted_result)
        }

        Expr::FsAppendFileSync(path, content) => {
            // Issue #226. JS and WASM backends already had arms for this
            // HIR variant; the LLVM backend was missing the case here next
            // to `FsWriteFileSync`. The runtime fn
            // (`crates/perry-runtime/src/fs.rs::js_fs_append_file_sync`)
            // is correct; the codegen + lowerer plumbing was the gap.
            // The companion fix in `crates/perry-hir/src/lower/expr_call.rs`
            // extends the namespace-import path (`fs.appendFileSync` via
            // `import * as fs from "fs"`) — without that the variant
            // never gets emitted for the common usage shape. Returns i32
            // (1=success) which we discard; appendFileSync is void in JS.
            let rooted_operands: [&perry_hir::Expr; 2] = [path, content];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let p = rooted_values[0].clone();
            let c = rooted_values[1].clone();
            let _ = ctx
                .block()
                .call(I32, "js_fs_append_file_sync", &[(DOUBLE, &p), (DOUBLE, &c)]);
            let rooted_result = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
            rooted_group.release(ctx);
            Ok(rooted_result)
        }

        // -------- NativeMethodCall (Phase H.1) --------
        // Perry's HIR uses NativeMethodCall { module, method, object, args }
        // for method calls on natively-typed receivers — specifically for
        // typed arrays (where `push`/`pop`/etc. on `T[]` get this shape
        // instead of the generic ArrayPush/Pop variants), and for
        // module-level calls (mysql.createConnection, redis.set, etc.).
        //
        // Phase H.1 handles the most common shape: `array.push_single`,
        // `array.push`, `array.pop_back` on typed arrays. The object is
        // a PropertyGet on a class instance (`this.items`) or a LocalGet.
        // We chain a get + push + set so reallocations are reflected
        // back in the source.
        _ => unreachable!("expr/mod.rs dispatched a variant not handled by this submodule"),
    }
}
