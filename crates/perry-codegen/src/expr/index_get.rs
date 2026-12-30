//! IndexGet (arr[i] / obj[k]).
//!
//! Extracted from `expr/mod.rs` to keep that file under the 2000-line cap.
//! Pure mechanical move — match arm bodies are verbatim copies, called from
//! `lower_expr`'s outer dispatch.
//!
//! # Rooting (Layer 1, slice 4)
//!
//! Migrated onto [`crate::rooting`]; this module names no `expr::temp_root`
//! symbol. Both windows here are the READ counterpart of the store-operand
//! guard — `o[f()]` evaluates the base before the key, so the base is live in
//! an SSA register while arbitrary user code runs — and both are one call to
//! [`crate::rooting::with_operands_rooted`] over `[base, key]`. The key needs
//! no protection of its own because it is lowered last, which the operand list
//! derives rather than asserts.
//!
//! The remaining `js_*` calls in this file return `DOUBLE` (NaN-boxed) or are
//! consumed in the block that produced them, so there is no raw-pointer
//! register to root: `call_rooted` has no site here.

use crate::expr::index_get::guarded_array::ArrayReadMode;
use crate::expr::index_get::runtime_key::CanonicalReadMode;
use crate::expr::record_value::AccessRecord;
use anyhow::Result;
use perry_hir::types::Type as HirType;
use perry_hir::{BinaryOp, Expr};

use crate::nanbox::POINTER_MASK_I64;
use crate::native_value::{
    BoundsState, BufferAccessMode, LoweredValue, MaterializationReason, NativeRep, SemanticKind,
};
use crate::rooting;
use crate::type_analysis::{
    is_array_expr, is_claimed_string_key, is_numeric_expr, is_string_expr, reads_as_string,
    receiver_class_name,
};
use crate::types::{DOUBLE, I1, I8, I32, I64};

use super::{
    BufferAccessSpec, FnCtx, PackedF64LoopFact, TypedFeedbackContract, TypedFeedbackKind,
    array_kind_fact, attach_buffer_view_pointer_state_for_expr,
    buffer_access_materialization_reason, emit_typed_feedback_register_site,
    expr_has_numeric_pointer_free_array_layout, int_range_expr, invalidate_buffer_view_pointer,
    lower_buffer_load, lower_expr, lower_expr_as_i32, lower_typed_array_load, materialize_js_value,
    raw_f64_layout_fact, try_lower_flat_const_index_get, typed_feedback_emission_enabled,
    unbox_str_handle, unbox_to_i64,
};

pub(crate) mod arguments_rep;
#[cfg(test)]
mod arguments_rep_tests;
pub(crate) mod array_rep;
mod const_array;
pub(crate) mod descriptor_read;
pub(crate) mod elem_floor;
pub(crate) mod field_base;
mod foreign_counter;
pub(super) mod guarded_array;
pub(crate) mod proven_array;
#[cfg(test)]
pub(in crate::expr) mod proven_array_tests;
pub(crate) mod rep_default;
pub(crate) mod walk_read;
pub(crate) use foreign_counter::{
    affine_counter_occurrences, affine_index_fits_i64, emit_affine_index_i64_with,
    packed_f64_loop_index_parts, packed_f64_loop_offset_read,
};
use foreign_counter::{
    affine_packed_loop_read, foreign_packed_loop_read, lower_affine_packed_read,
};
pub(super) mod inline_dyn_typed_array;

pub(super) use guarded_array::packed_f64_loop_fact;
use guarded_array::{
    lower_guarded_array_index_get, lower_packed_f64_loop_index_get,
    lower_region_validated_array_index_get,
};
pub(super) use inline_dyn_typed_array::lower_inline_dyn_typed_array_get;
mod runtime_key;
use runtime_key::{
    lower_array_index_get_via_canonical_i32_split, lower_array_index_get_via_runtime_key,
    lower_claimable_array_string_key_get,
};

mod symbol_ic;
pub(crate) use symbol_ic::lower_symbol_property_get_ic;

/// #7494: deliberately `static_type_of`, not `receiver_class_name`.
///
/// `receiver_class_name` returns `None` for any `Expr::LocalGet(id)` with
/// `ctx.reassigned_locals.contains(id)` — correct for its OTHER callers,
/// which use the resolved name for FIXED-OFFSET class-layout dispatch that
/// really would be unsound against a value an `as any` reassignment swapped
/// in (#6906). Every consumer gated on THIS predicate is different: either a
/// buffer-view descriptor proof that reassignment already
/// invalidates on its own (`lower_typed_array_store`, `try_lower_proven_
/// view_checked_store`/`proven_view_for` — see their own descriptor
/// lookups), or a genuinely dynamic runtime call (`js_typed_array_set`,
/// `js_typed_array_get`, `js_typed_array_index_{get,set}_dynamic`) that
/// re-validates the object's actual GC kind before touching memory, exactly
/// like `js_array_push_f64` does for a non-array receiver (#7574). The
/// dynamic-fallback arm's own comment already promises this: "aliases,
/// reassigned locals, and unknown bounds stay on the runtime helper" — a
/// promise `receiver_class_name` silently broke by answering `None` for a
/// reassigned local before that arm was ever reached, which sent the access
/// on to `is_array_expr`'s PLAIN-array layout instead (element 0 at byte 8,
/// not the typed-array data region at byte 16) for a real typed-array
/// object: a type-confused, `unbox`ed-pointer-plus-wrong-offset write,
/// not merely a missed optimization.
fn is_width_tracked_typed_array_receiver(ctx: &FnCtx<'_>, object: &Expr) -> bool {
    if matches!(object, Expr::LocalGet(id) if ctx.receiver_descriptors.contains_buffer_view(id)) {
        return true;
    }
    // This predicate selects only runtime-validated typed-array helpers (or a
    // buffer-view descriptor proof that invalidates on assignment), as documented
    // above. Preserve the declared kind as a hint for that dynamic fallback;
    // the general `static_type_of` deliberately drops reassigned bindings.
    let ty = match object {
        Expr::LocalGet(id) => ctx.local_type_hint(id).cloned(),
        _ => crate::type_analysis::static_type_of(ctx, object),
    };
    matches!(
        ty,
        Some(HirType::Named(name)) if matches!(
            name.as_str(),
            "Int8Array"
                | "Uint8ClampedArray"
                | "Int16Array"
                | "Uint16Array"
                | "Int32Array"
                | "Uint32Array"
                | "Float16Array"
                | "Float32Array"
                | "Float64Array"
        )
    )
}

fn is_uint8array_receiver(ctx: &FnCtx<'_>, object: &Expr) -> bool {
    matches!(
        receiver_class_name(ctx, object).as_deref(),
        Some("Buffer" | "Uint8Array")
    )
}

pub(crate) fn numeric_index_has_integer_array_index_proof(ctx: &FnCtx<'_>, index: &Expr) -> bool {
    fn range_is_nonnegative_i32(ctx: &FnCtx<'_>, index: &Expr) -> bool {
        int_range_expr(ctx, index)
            .is_some_and(|range| range.min >= 0 && range.max <= i32::MAX as i64)
    }

    match index {
        Expr::Integer(i) => (0..=i32::MAX as i64).contains(i),
        Expr::Number(n) => n.is_finite() && n.fract() == 0.0 && *n >= 0.0 && *n <= i32::MAX as f64,
        Expr::Binary {
            op: BinaryOp::BitAnd,
            left,
            right,
            ..
        } => bitand_has_nonnegative_i32_mask(left, right),
        Expr::LocalGet(id) => {
            (ctx.integer_locals.contains(id)
                || matches!(ctx.local_slot_reps.get(id), Some(super::SlotRep::I32)))
                && ctx.i32_counter_slots.contains_key(id)
                && (ctx.nonnegative_integer_locals.contains(id)
                    || ctx
                        .int_range_facts
                        .iter()
                        .any(|fact| fact.local_id == *id && fact.range.min >= 0))
                || range_is_nonnegative_i32(ctx, index)
        }
        _ => range_is_nonnegative_i32(ctx, index),
    }
}

use super::proven_view_access::bitand_has_nonnegative_i32_mask;

/// `cond` goes on to a new block `name`, else to `other`; the new block is
/// current.
pub(crate) fn branch(ctx: &mut FnCtx<'_>, cond: &str, name: &str, other: &str) {
    let on = ctx.new_block(name);
    let on_l = ctx.block_label(on);
    ctx.block().cond_br(cond, &on_l, other);
    ctx.current_block = on;
}

/// Load the packed-loop counter's i32 shadow slot and apply the constant
/// index offset.
pub(super) fn load_packed_loop_index_i32(
    ctx: &mut FnCtx<'_>,
    i32_slot: &str,
    offset: i32,
) -> String {
    let idx_i32 = ctx.block().load(I32, i32_slot);
    match offset.cmp(&0) {
        std::cmp::Ordering::Equal => idx_i32,
        std::cmp::Ordering::Greater => ctx.block().add(I32, &idx_i32, &offset.to_string()),
        std::cmp::Ordering::Less => ctx.block().sub(I32, &idx_i32, &(-offset).to_string()),
    }
}

fn numeric_index_has_loop_array_index_proof(ctx: &FnCtx<'_>, object: &Expr, index: &Expr) -> bool {
    let Expr::LocalGet(arr_id) = object else {
        return false;
    };
    // An affine read under its fact (`lower_affine_packed_read`) is an
    // integer index too: materialised in i64, then window-proven or
    // bounds-tested against the fact's side exit.
    if affine_packed_loop_read(ctx, *arr_id, index).is_some() {
        return true;
    }
    let Some((idx_id, offset)) = packed_f64_loop_index_parts(index) else {
        return false;
    };
    if !ctx.i32_counter_slots.contains_key(&idx_id) {
        return false;
    }
    // #9259: an offset index is still an integer array index even when the
    // loop bound does not prove it in range, so it must not fall through to
    // the runtime-key helper -- that call is what the clone's call-free scan
    // rejects. In-range-ness is settled by the inline bounds check instead.
    if packed_f64_loop_offset_read(ctx, *arr_id, index).is_some() {
        return true;
    }
    offset == 0 && ctx.receiver_descriptors.has_bounded_index(*arr_id, idx_id)
}

fn numeric_index_needs_runtime_key(ctx: &FnCtx<'_>, object: &Expr, index: &Expr) -> bool {
    // The inline array fast paths take an i32 index, so the conversion is only
    // sound after proving JS array-index semantics. A dynamic numeric value like
    // `let k = 1.5; arr[k]` must reach the runtime key helper and read the
    // property "1.5" instead of truncating to element 1.
    is_numeric_expr(ctx, index)
        && !numeric_index_has_integer_array_index_proof(ctx, index)
        && !numeric_index_has_loop_array_index_proof(ctx, object, index)
}

fn typed_array_index_needs_runtime_key(ctx: &FnCtx<'_>, object: &Expr, index: &Expr) -> bool {
    !numeric_index_has_integer_array_index_proof(ctx, index)
        && !numeric_index_has_loop_array_index_proof(ctx, object, index)
}

/// The runtime entry of `s[index]` on a string: a key proven a Number names no
/// method, so its entry never yields a function value.
pub(crate) fn string_index_entry(ctx: &FnCtx<'_>, index: &Expr) -> &'static str {
    if crate::type_analysis::is_numeric_expr(ctx, index) {
        "js_string_index_get_number"
    } else {
        "js_string_index_get_boxed"
    }
}

fn is_proven_canonical_numeric_string_literal(key: &[u8]) -> bool {
    if matches!(key, b"-0" | b"NaN" | b"Infinity" | b"-Infinity") {
        return true;
    }

    let digits = key.strip_prefix(b"-").unwrap_or(key);
    if digits.is_empty()
        || (digits.len() > 1 && digits[0] == b'0')
        || !digits.iter().all(u8::is_ascii_digit)
    {
        return false;
    }

    // Decimal integers through Number.MAX_SAFE_INTEGER are exact, and this
    // range is below the threshold where JS Number#toString switches to
    // exponent notation. Their source spelling therefore proves
    // CanonicalNumericIndexString without invoking runtime conversion.
    digits
        .iter()
        .try_fold(0_u64, |value, digit| {
            value.checked_mul(10)?.checked_add(u64::from(digit - b'0'))
        })
        .is_some_and(|value| value <= 9_007_199_254_740_991)
}

fn runtime_key_may_expose_typed_array_backing_buffer(index: &Expr) -> bool {
    match index {
        Expr::String(key) => !is_proven_canonical_numeric_string_literal(key.as_bytes()),
        Expr::WtfString(key) => !is_proven_canonical_numeric_string_literal(key),
        Expr::Integer(_) | Expr::Number(_) => false,
        _ => true,
    }
}

fn is_async_dispose_symbol_index(index: &Expr) -> bool {
    matches!(index, Expr::WellKnownSymbol("asyncDispose"))
}

/// True when `object` evaluates to a constructor function object or flagged
/// class-prototype reference. Preserve its boxed value for class-aware
/// property lookup rather than assuming an ordinary instance layout.
///
/// Covers three shapes:
///   * `Expr::ClassRef` / imported-class `ExternFuncRef` — a class ref value.
///   * `LocalGet` of a local aliased to a class (`var C = class {…}` lowers to
///     `Let { init: ClassRef }`, recording `local_class_aliases["C"] = "C"`).
///     A literal member name (`C.x`) folds to `PropertyGet` and resolves on its
///     own, but an integer-like / empty key stays an `IndexGet` and lands here.
///   * `C.prototype` of either of the above — a prototype ref value, so
///     `C.prototype['']` reaches the instance-vtable getter.
pub(crate) fn index_object_is_class_or_proto_ref(ctx: &FnCtx<'_>, object: &Expr) -> bool {
    match object {
        Expr::ClassRef(_) => true,
        Expr::ExternFuncRef { name, .. } => {
            !ctx.imported_vars.contains(name)
                && !ctx.namespace_imports.contains(name)
                && ctx.class_ids.contains_key(name)
        }
        Expr::LocalGet(id) => ctx
            .local_id_to_name
            .get(id)
            .and_then(|name| ctx.local_class_aliases.get(name))
            .map(|cls| ctx.class_ids.contains_key(cls))
            .unwrap_or(false),
        Expr::PropertyGet {
            object: inner,
            property,
            ..
        } if property.as_str() == "prototype" => {
            index_object_is_class_or_proto_ref(ctx, inner.as_ref())
        }
        _ => false,
    }
}

/// Compute the receiver handle to pass to `js_object_get_field_by_name`-family
/// helpers from a NaN-boxed receiver value (`obj_bits`). Only a *genuine heap
/// pointer* — POINTER_TAG (`0x7FFD`, plain objects/arrays) or STRING_TAG
/// (`0x7FFF`, heap strings) — may be masked down to a raw pointer for the runtime
/// to dereference. Every other receiver shape keeps its full NaN-boxed bits:
///
/// * a flagged class-prototype reference (`0x7FFE`, bit 32 set) keeps its tag
///   for the runtime's prototype lookup; constructor function objects follow
///   the pointer path above;
/// * a plain number, SSO string, bigint, or bool/null/undefined keeps its bits
///   so the by-name runtime helper recognizes the tag and returns `undefined`
///   instead of masking the value's low 48 bits into a bogus heap address and
///   dereferencing it.
///
/// The masking-everything-but-classref predecessor crashed on `(<number>)[k]`:
/// the timestamp float `dayjs(1749820051142)` (`0x4279_7696_70ec_6000`) had its
/// low 48 bits (`0x7696_70ec_6000`) masked into a plausible-looking heap pointer,
/// and `js_typed_feedback_object_get_field_by_name_f64` then deref'd `ptr - 8`
/// for the GcHeader → SIGSEGV (#5429). Keeping full bits routes the number
/// through `normalize_raw_object_addr`, which rejects it (top16 `0x4279` masks to
/// `0`), matching the dotted `n.format` path's receiver-tag triage.
///
/// When the receiver's heap-pointer-ness is known at compile time
/// (`static_known` — a class or `.prototype` ref), pass full bits unconditionally;
/// otherwise branch at runtime on the tag so a runtime class-ref value (e.g. a
/// function parameter bound to a class — `function f(C, k){ return C[k]; }`) is
/// handled too.
pub(crate) fn classref_preserving_handle(
    blk: &mut crate::block::LlBlock,
    obj_bits: &str,
    static_known: bool,
) -> String {
    if static_known {
        return obj_bits.to_string();
    }
    let top16 = blk.lshr(I64, obj_bits, "48");
    // (top16 & 0xFFFD) == 0x7FFD is true for exactly POINTER_TAG (0x7FFD) and
    // STRING_TAG (0x7FFF) — the two heap-pointer-carrying tags.
    let masked_tag = blk.and(I64, &top16, "65533"); // 0xFFFD
    let is_heap_ptr = blk.icmp_eq(I64, &masked_tag, "32765"); // 0x7FFD
    let masked = blk.and(I64, obj_bits, POINTER_MASK_I64);
    // A value whose top 16 bits are clear is a Number (a denormal, or +0):
    // in value context an object always carries POINTER_TAG. The handle
    // entries read a word with clear top bits as a raw object pointer, so
    // such a Number must not reach them with its own bits. These entries do
    // not observe WHICH Number the receiver is: they take an integer-index
    // read (`undefined` on a Number), an indexed store and a string-keyed
    // store (the primitive [[Set]]). So 1.0 is only a placeholder meaning
    // "a Number, not an object"; it is never the `this` of a call or the
    // result of a read. A site where the Number itself is observed (a named
    // read: `e["toFixed"]`, `e["constructor"]` bind or answer from the
    // receiver) uses `named_get_on_unproven_receiver` instead, and symbol
    // and string keys of a computed read go through the keyed probe with
    // the boxed receiver, not through this handle.
    let is_raw_shaped_number = blk.icmp_ult(I64, obj_bits, RAW_SHAPE_LIMIT_I64);
    let non_pointer = blk.select(
        crate::types::I1,
        &is_raw_shaped_number,
        I64,
        NUMBER_ONE_BITS_I64,
        obj_bits,
    );
    blk.select(crate::types::I1, &is_heap_ptr, I64, &masked, &non_pointer)
}

/// `1 << 48`: a value word below it has its top 16 bits clear.
pub(crate) const RAW_SHAPE_LIMIT_I64: &str = "281474976710656";
/// The bits of the Number `1.0` (`0x3FF0_0000_0000_0000`).
const NUMBER_ONE_BITS_I64: &str = "4607182418800017408";

/// A named read whose receiver the site cannot prove to be an object.
///
/// The by-name entries (`js_object_get_field_by_name_f64` and the typed
/// feedback wrapper) take a receiver HANDLE: a word with clear top 16 bits is
/// a raw object pointer there. In value context that same shape is a Number
/// (a denormal, or +0), so such a receiver takes the VALUE entry
/// (`js_object_get_field_value`), which reads it as the Number it is. Every
/// other receiver runs `handle_read`, the site's own read through the handle
/// entry.
pub(crate) fn named_get_on_unproven_receiver(
    ctx: &mut FnCtx<'_>,
    obj_bits: &str,
    key_raw: &str,
    site_id: &str,
    handle_read: impl FnOnce(&mut FnCtx<'_>) -> String,
) -> String {
    let number_idx = ctx.new_block("nget.number");
    let handle_idx = ctx.new_block("nget.handle");
    let merge_idx = ctx.new_block("nget.merge");
    let number_lbl = ctx.block_label(number_idx);
    let handle_lbl = ctx.block_label(handle_idx);
    let merge_lbl = ctx.block_label(merge_idx);
    let is_raw_shaped_number = ctx.block().icmp_ult(I64, obj_bits, RAW_SHAPE_LIMIT_I64);
    ctx.block()
        .cond_br(&is_raw_shaped_number, &number_lbl, &handle_lbl);
    ctx.current_block = number_idx;
    let v_number = ctx.block().call(
        DOUBLE,
        "js_object_get_field_value",
        &[(I64, obj_bits), (I64, key_raw), (I64, site_id)],
    );
    let number_end_lbl = ctx.block().label.clone();
    ctx.block().br(&merge_lbl);
    ctx.current_block = handle_idx;
    let v_handle = handle_read(ctx);
    let handle_end_lbl = ctx.block().label.clone();
    ctx.block().br(&merge_lbl);
    ctx.current_block = merge_idx;
    ctx.block().phi(
        DOUBLE,
        &[(&v_number, &number_end_lbl), (&v_handle, &handle_end_lbl)],
    )
}

fn lower_class_method_bind(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    method_name: &str,
) -> Result<String> {
    let recv_box = lower_expr(ctx, object)?;
    let key_idx = ctx.strings.intern(method_name);
    let entry = ctx.strings.entry(key_idx);
    let bytes_global = format!("@{}", entry.bytes_global);
    let len_str = entry.byte_len.to_string();
    let blk = ctx.block();
    let bytes_i64 = blk.ptrtoint(&bytes_global, I64);
    Ok(blk.call(
        DOUBLE,
        "js_class_method_bind",
        &[(DOUBLE, &recv_box), (I64, &bytes_i64), (I64, &len_str)],
    ))
}

// Callers always supply an index that is statically a non-negative `i32`
// (proven via `numeric_index_has_integer_array_index_proof` / a bounded loop
// counter), so the guard takes only `idx_i32` (no `f64` index) — keeping the
// int→fp conversion out of the hot region. The boxed fallback still needs the
// `f64` index, so it is materialized lazily inside the (cold) fallback block.
/// A packed-f64 loop fact is a runtime proof: the versioned loop's guard
/// admitted this receiver local's live layout and its matched body cannot
/// replace the receiver or change its length. The declared type only chose
/// the lowering, so an erased (`any`) receiver reads the same raw slot.
fn lower_guard_proven_packed_read(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
) -> Result<Option<String>> {
    let Expr::LocalGet(arr_id) = object else {
        return Ok(None);
    };
    if let Some((fact, idx_id, offset, needs_bounds_check)) =
        packed_f64_loop_offset_read(ctx, *arr_id, index)
        && let Some(i32_slot) = ctx.i32_counter_slots.get(&idx_id).cloned()
    {
        let arr_box = packed_read_receiver_box(ctx, object, *arr_id, needs_bounds_check)?;
        let idx_i32 = load_packed_loop_index_i32(ctx, &i32_slot, offset);
        return Ok(Some(lower_packed_f64_loop_index_get(
            ctx,
            *arr_id,
            &arr_box,
            &idx_i32,
            &fact,
            needs_bounds_check,
        )));
    }
    Ok(None)
}

/// Repsel 4a.2 (#6904): the receiver's repairable local slot, when it is a
/// plain (non-boxed, non-captured) stack local. The guard tiers' COLD arm
/// stores the chain-followed live array head back into it so a stale
/// growth-forwarded binding (e.g. left behind by a specialized-ABI callee
/// growing a caller-allocated array) self-heals instead of pinning every
/// access to the boxed fallback. Boxed/captured locals are excluded — their
/// slot holds the box/capture pointer, not the array head.
fn receiver_repair_slot(ctx: &FnCtx<'_>, object: &Expr) -> Option<String> {
    let Expr::LocalGet(id) = object else {
        return None;
    };
    if ctx.boxed_vars.contains(id) || ctx.closure_captures.contains_key(id) {
        return None;
    }
    ctx.locals.get(id).cloned()
}

pub(crate) fn lower_numeric_index_get_for_number_context(
    ctx: &mut FnCtx<'_>,
    expr: &Expr,
) -> Result<Option<String>> {
    let Expr::IndexGet {
        object,
        index,
        element_offset,
        ..
    } = expr
    else {
        return Ok(None);
    };
    if let Some(floor) = super::rest_elems::read_floor(ctx, expr) {
        let number = super::rest_elems::Want::Number;
        return super::rest_elems::lower_read(ctx, expr, floor, number).map(Some);
    }
    if let Some(v) = crate::try_lower!(ctx, const_array::try_lower(ctx, expr))? {
        return Ok(Some(v));
    }
    if let Some(v) = crate::try_lower!(ctx, walk_read::try_lower(ctx, expr))? {
        return Ok(Some(v));
    }
    // The floor's own witness first: a key past it is that claim's miss,
    // which the read's value claim (`array_rep::claimed_number`) would
    // report too.
    elem_floor::witness(ctx, expr)?;
    array_rep::witness(ctx, expr)?;
    // b2: a loop's descriptor read (`descriptor_read`).
    if let Some(v) = crate::try_lower!(ctx, descriptor_read::try_lower(ctx, expr, true))? {
        return Ok(Some(v));
    }
    if let Some(v) = super::held_len::lower_read(ctx, object, index, *element_offset, true)? {
        return Ok(Some(v));
    }
    // A planned-bare region read lowers through the value path's hook.

    // Masked-window fast path first: the dense range guard proved the whole
    // static index window at loop entry, so the read needs neither the static
    // layout proof below nor a per-access guard. The fact can only exist for
    // a range-loop-eligible binding (never scalar-replaced or aliased).
    if let Expr::LocalGet(arr_id) = object.as_ref()
        && let Some(fact) =
            super::masked_window::masked_window_fact_for_index(ctx, *arr_id, index.as_ref())
    {
        let arr_box = lower_expr(ctx, object)?;
        let idx_i32 = lower_expr_as_i32(ctx, index)?;
        return Ok(Some(super::masked_window::lower_masked_window_index_get(
            ctx, *arr_id, &arr_box, &idx_i32, &fact,
        )));
    }
    if !is_array_expr(ctx, object) || !expr_has_numeric_pointer_free_array_layout(ctx, object) {
        return lower_guard_proven_packed_read(ctx, object, index);
    }

    // A scalar-replaced array has no heap allocation at all: its elements live
    // in stack slots and the local never holds an array. Lowering `arr[i]`
    // through the guarded element path would take that empty slot as the
    // receiver — the guard sees a null array and declines, and the boxed
    // fallback coerces the resulting `undefined` to NaN. So
    // `const a = [1, 2, 3]; a[0] + 1` produced NaN while a bare `a[0]` (which
    // `lower` serves from the scalar slot) was correct. Leave these locals to
    // `lower`, exactly as the inline-TA path already does.
    if let Expr::LocalGet(id) = object.as_ref()
        && (ctx.scalar_replaced_arrays.contains_key(id)
            || ctx.array_row_aliases.contains_key(id)
            || ctx.scalar_replaced.contains_key(id))
    {
        return Ok(None);
    }

    // Repsel Phase 4a.3: guard-free `Ptr<NumArray>` load — supersedes the
    // packed/bounded/guarded tiers when the local proof + a per-site
    // in-bounds proof both hold.
    if let Some(value) = super::ptr_numarray_access::try_lower_num_array_guard_free_get(
        ctx,
        object.as_ref(),
        index.as_ref(),
    )? {
        return Ok(Some(value));
    }

    if let Expr::LocalGet(arr_id) = object.as_ref() {
        if let Some((fact, idx_id, offset, needs_bounds_check)) =
            packed_f64_loop_offset_read(ctx, *arr_id, index.as_ref())
            && let Some(i32_slot) = ctx.i32_counter_slots.get(&idx_id).cloned()
        {
            let arr_box = packed_read_receiver_box(ctx, object, *arr_id, needs_bounds_check)?;
            let idx_i32 = load_packed_loop_index_i32(ctx, &i32_slot, offset);
            return Ok(Some(lower_packed_f64_loop_index_get(
                ctx,
                *arr_id,
                &arr_box,
                &idx_i32,
                &fact,
                needs_bounds_check,
            )));
        }
        // The same clone, read at an index that is NOT its counter: an
        // enclosing loop's i32 counter, admitted by
        // `is_packed_f64_loop_foreign_read_index` for read-only bodies. The
        // guard already proved this receiver's packed layout, so the element
        // load is the clone's raw slot load behind one inline bounds check.

        // #9253: `a[i * size + k]` against a receiver-only affine fact
        // (`lower_affine_packed_read`).
        if let Some(v) = lower_affine_packed_read(ctx, object, *arr_id, index)? {
            return Ok(Some(v));
        }
        if let Some((fact, idx_id)) = foreign_packed_loop_read(ctx, *arr_id, index.as_ref())
            && let Some(i32_slot) = ctx.i32_counter_slots.get(&idx_id).cloned()
        {
            let arr_box = lower_expr(ctx, object)?;
            let idx_i32 = ctx.block().load(I32, &i32_slot);
            return Ok(Some(lower_packed_f64_loop_index_get(
                ctx, *arr_id, &arr_box, &idx_i32, &fact, true,
            )));
        }
    }
    if let (Expr::LocalGet(arr_id), Expr::LocalGet(idx_id)) = (object.as_ref(), index.as_ref())
        && ctx.receiver_descriptors.has_bounded_index(*arr_id, *idx_id)
        && let Some(i32_slot) = ctx.i32_counter_slots.get(idx_id).cloned()
    {
        let repair_slot = receiver_repair_slot(ctx, object);
        let arr_box = lower_expr(ctx, object)?;
        let idx_i32 = ctx.block().load(I32, &i32_slot);
        return lower_region_validated_array_index_get(
            ctx,
            *arr_id,
            &arr_box,
            &idx_i32,
            "bidx.num",
            ArrayReadMode {
                require_numeric_layout: true,
                coerce_numeric_fallback: true,
                receiver_slot: repair_slot.as_deref(),
            },
        )
        .map(Some);
    }

    let repair_slot = receiver_repair_slot(ctx, object);
    if !numeric_index_has_integer_array_index_proof(ctx, index) {
        let proven = proven_array::fact(ctx, object, *element_offset);
        return rooting::with_operands_rooted(ctx, &[object, index], |ctx, vals| {
            lower_array_index_get_via_canonical_i32_split(
                ctx,
                &vals[0],
                &vals[1],
                index,
                CanonicalReadMode {
                    require_numeric_layout: true,
                    coerce_numeric_fallback: true,
                    preserve_claimed_receiver_fallback: false,
                    receiver_slot: repair_slot.as_deref(),
                    proven,
                    key: super::index_key::split_key_fact(ctx, *element_offset),
                },
            )
            .map(Some)
        });
    }
    rooting::with_operands_rooted_across(
        ctx,
        &[object],
        &[index],
        |ctx| lower_expr_as_i32(ctx, index),
        |ctx, vals, idx_i32| {
            if let Some(fact) = proven_array::fact(ctx, object, *element_offset) {
                return Ok(proven_array::lower(ctx, &vals[0], &idx_i32, fact, true));
            }
            lower_guarded_array_index_get(
                ctx,
                &vals[0],
                &idx_i32,
                "arr",
                true,
                true,
                repair_slot.as_deref(),
            )
        },
    )
    .map(Some)
}

/// #5525: lower an `S[i]` read whose receiver is an *untyped* (`any`/unknown)
/// local — bcryptjs's Blowfish `S`/`P`/`lr` boxes reach their `Int32Array`
/// state through plain `Array.<number>` parameters — directly as a guaranteed
/// **Number**, for use as a non-`+` arithmetic / bitwise operand.
///
/// The generic `obj[i]` lowering ([`lower_inline_dyn_typed_array_get`] via
/// [`lower`]) already emits the guarded inline typed-array load, but leaves its
/// cold slow branch boxed, so the arithmetic site must wrap the whole result in
/// a per-element `js_number_coerce`. Here we instead sink that coercion into the
/// slow branch (`coerce_slow_to_number = true`), so the hot per-kind fast path —
/// ~100% of bcrypt's ~600M reads — pays *no* coerce at all and the caller skips
/// its site coerce. Operators like `^`/`-`/`*`/`<<` always `ToNumber` their
/// operands, so coercing early is semantics-preserving; `+` (which may be string
/// concat) never reaches this path (its untyped operands route through
/// `js_dynamic_string_or_number_add`).
///
/// Returns `None` (caller falls back to `lower_expr` + a site coerce) unless the
/// receiver is exactly a non-special `any`/unknown `LocalGet` — the one shape
/// for which [`lower`]'s `IndexGet` arm provably reaches the inline-TA path, so
/// this never diverges from the value the generic path would have produced.
pub(crate) fn lower_unknown_local_index_get_for_number_context(
    ctx: &mut FnCtx<'_>,
    expr: &Expr,
) -> Result<Option<String>> {
    let (Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. }) = expr
    else {
        return Ok(None);
    };
    if let Some(floor) = super::rest_elems::read_floor(ctx, expr) {
        let number = super::rest_elems::Want::Number;
        return super::rest_elems::lower_read(ctx, expr, floor, number).map(Some);
    }
    // Receiver must be a plain local of erased static type. Restricting to
    // `LocalGet` (not arbitrary expressions) guarantees none of `lower`'s
    // earlier `IndexGet` branches (Server/globalThis/width-tracked-TA/Uint8Array/
    // scalar-replaced/flat-const/class-ref/string-receiver) can pre-empt the
    // inline-TA path, so coercing the slow branch here matches the generic path.
    let Expr::LocalGet(id) = object.as_ref() else {
        return Ok(None);
    };
    if let Some(v) = crate::try_lower!(ctx, walk_read::try_lower(ctx, expr))? {
        return Ok(Some(v));
    }
    // The floor's own witness first: a key past it is that claim's miss,
    // which the read's value claim (`array_rep::claimed_number`) would
    // report too.
    elem_floor::witness(ctx, expr)?;
    array_rep::witness(ctx, expr)?;
    // #6750 follow-up: an active masked-window fact wins over the guarded
    // inline-TA probe — the fact's entry guard already proved storage + the
    // whole index window, so the read needs no per-access cache probe at all.
    if let Some(fact) = super::masked_window::masked_window_fact_for_index(ctx, *id, index.as_ref())
    {
        let arr_box = lower_expr(ctx, object)?;
        let idx_i32 = lower_expr_as_i32(ctx, index)?;
        return Ok(Some(super::masked_window::lower_masked_window_index_get(
            ctx, *id, &arr_box, &idx_i32, &fact,
        )));
    }
    let recv_unknown = matches!(
        crate::type_analysis::static_type_of(ctx, object),
        None | Some(HirType::Any) | Some(HirType::Unknown)
    );
    if !recv_unknown {
        return Ok(None);
    }
    // The facts' Arr rep proves every value of the receiver an Array of
    // that rep: `lower`'s array route reads it through the rep tier
    // (`proven_array`), not through the unknown-receiver probe.
    let offset = match expr {
        Expr::IndexGet { element_offset, .. } => *element_offset,
        _ => 0,
    };
    if proven_array::proven_array_at(ctx, object, offset) {
        return Ok(None);
    }
    // Bail if this local is tracked by any specialized lowering that `lower`
    // would dispatch ahead of the inline-TA path.
    if ctx.scalar_replaced_arrays.contains_key(id)
        || ctx.array_row_aliases.contains_key(id)
        || ctx.scalar_replaced.contains_key(id)
        || is_string_expr(ctx, object)
        || index_object_is_class_or_proto_ref(ctx, object)
    {
        return Ok(None);
    }
    // A statically-string / symbol key is an ordinary [[Get]], not an element
    // read — leave it to `lower`'s dedicated routes.
    let index_is_static_string_or_symbol = matches!(
        index.as_ref(),
        Expr::String(_) | Expr::WtfString(_) | Expr::SymbolFor(_) | Expr::WellKnownSymbol(_)
    ) || reads_as_string(ctx, index)
        || super::compare::is_proven_symbol_expr(ctx, index);
    if index_is_static_string_or_symbol {
        return Ok(None);
    }
    // #7640 section B: receiver live across an unconstrained index.
    let args_rep = arguments_rep::picked(ctx, object);
    rooting::with_operands_rooted(ctx, &[object, index], |ctx, vals| {
        let (obj_box, idx_d) = (vals[0].clone(), vals[1].clone());
        // R-ARGS-REP: an arguments-only receiver reads its birth layout
        // first (a hit only on a Number word); the miss is the site below.
        let arm = args_rep.then(|| arguments_rep::begin_index(ctx, &obj_box, &idx_d, index, true));
        let v = lower_inline_dyn_typed_array_get(ctx, &obj_box, &idx_d, true);
        Ok(Some(match arm {
            Some(arm) => arguments_rep::finish(ctx, arm, &v),
            None => v,
        }))
    })
}

fn lower_bounded_array_index_get(
    ctx: &mut FnCtx<'_>,
    arr_id: u32,
    arr_box: &str,
    idx_i32: &str,
) -> Result<String> {
    let Some(access) = ctx.receiver_descriptors.array_access(arr_id, false) else {
        return lower_bounded_array_index_get_checked(ctx, arr_box, idx_i32);
    };

    let fast_idx = ctx.new_block("bidx.receiver_region.fast");
    let fallback_idx = ctx.new_cold_block("bidx.receiver_region.fallback");
    let merge_idx = ctx.new_block("bidx.receiver_region.merge");
    let fast_label = ctx.block_label(fast_idx);
    let fallback_label = ctx.block_label(fallback_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block()
        .cond_br(&access.valid_i1, &fast_label, &fallback_label);

    ctx.current_block = fast_idx;
    let array_handle = ctx.block().load(I64, &access.base_handle_slot);
    let fast_value =
        guarded_array::lower_trusted_plain_array_index_get(ctx, &array_handle, idx_i32);
    let fast_end = ctx.block().label.clone();
    ctx.block().br(&merge_label);

    ctx.current_block = fallback_idx;
    let fallback_value = lower_bounded_array_index_get_checked(ctx, arr_box, idx_i32)?;
    let fallback_end = ctx.block().label.clone();
    ctx.block().br(&merge_label);

    ctx.current_block = merge_idx;
    Ok(ctx.block().phi(
        DOUBLE,
        &[(&fast_value, &fast_end), (&fallback_value, &fallback_end)],
    ))
}

fn lower_bounded_array_index_get_checked(
    ctx: &mut FnCtx<'_>,
    arr_box: &str,
    idx_i32: &str,
) -> Result<String> {
    let lazy_idx = ctx.new_block("bidx.lazy");
    let header_idx = ctx.new_block("bidx.header");
    let fast_idx = ctx.new_block("bidx.fast");
    let merge_idx = ctx.new_block("bidx.merge");
    let lazy_label = ctx.block_label(lazy_idx);
    let header_label = ctx.block_label(header_idx);
    let fast_label = ctx.block_label(fast_idx);
    let merge_label = ctx.block_label(merge_idx);

    let blk = ctx.block();
    let arr_bits = blk.bitcast_double_to_i64(arr_box);
    let arr_handle = blk.and(I64, &arr_bits, POINTER_MASK_I64);
    // #11875: the receiver must be a heap pointer before its header is read.
    // A declared `T[]` is a hint: a Proxy bound to it is a POINTER-tagged id in
    // the handle band, and the header loads below dereferenced it (SIGSEGV in
    // a counter loop over `Body[]`). The fused tag + handle-band compare every
    // sibling element guard already pays (`receiver_range`); anything else
    // takes the generic read, which routes a proxy through its `[[Get]]`.
    let receiver = crate::expr::receiver_range::emit_fused_receiver_test(blk, &arr_bits);
    blk.cond_br(&receiver.is_object_pointer, &header_label, &lazy_label);

    ctx.current_block = header_idx;
    let blk = ctx.block();

    // Issue #179 Phase 3: lazy-array guard on the bounded-index fast path.
    // Same story as the generic path below: a LazyArrayHeader has unrelated
    // bytes at `arr + 8 + idx*8`, so route through the slow path only when
    // the receiver is lazy. Issue #233: also detect FORWARDED arrays; the
    // slow path's `clean_arr_ptr` follows the chain.
    //
    // #7574: the test is POSITIVE — `obj_type == GC_TYPE_ARRAY` — not "not lazy": a DECLARED
    // `Type::Array` is a hint, never a layout fact (CLAUDE.md, *Known Limitations*), so
    // `const a: number[] = new MyArr()` (a `class X extends Array` instance, a plain
    // `ObjectHeader`) must not reach the raw `gep + load double`, which would read the
    // `keys_array` and `meta` POINTERS out as user doubles. `index_get/guarded_array.rs` tests
    // `GC_TYPE_ARRAY` the same way.
    //
    // `GC_TYPE_LAZY_ARRAY` is 9, so `!= GC_TYPE_ARRAY` subsumes `== GC_TYPE_LAZY_ARRAY`, and a
    // single `icmp ne` does the whole test.
    let gc_type_addr = blk.sub(I64, &arr_handle, "8");
    let gc_type_ptr = blk.inttoptr(I64, &gc_type_addr);
    let gc_type = blk.load(I8, &gc_type_ptr);
    let not_array = crate::target_layout::emit_gc_type_is_not_array(blk, I8, &gc_type);
    let gc_flags_addr = blk.sub(I64, &arr_handle, "7");
    let gc_flags_ptr = blk.inttoptr(I64, &gc_flags_addr);
    let gc_flags = blk.load(I8, &gc_flags_ptr);
    let fwd_bits = blk.and(I8, &gc_flags, "128"); // GC_FLAG_FORWARDED
    let is_fwd = blk.icmp_ne(I8, &fwd_bits, "0");
    let needs_slow = blk.or(I1, &not_array, &is_fwd);
    // Index accessors / custom attribute descriptors (`Object.defineProperty
    // (arr, i, { get })`) divert element reads through the array's named
    // layout — the raw slot load below would bypass them (test262
    // sort/precise-*). A null `ArrayHeader.named` proves there is none.
    let has_named = crate::expr::array_proto_guard::emit_array_has_named_layout(blk, &arr_handle);
    let needs_slow = blk.or(I1, &needs_slow, &has_named);
    // The loop bounds the key by the length only: a holey Array's length may
    // pass its store (`new Array(k)` past the dense bound, #15608).
    let header_ptr = blk.inttoptr(I64, &arr_handle);
    let capacity_ptr = blk.gep(I8, &header_ptr, &[(I64, "4")]);
    let capacity = blk.load(I32, &capacity_ptr);
    let past_store = blk.icmp_uge(I32, idx_i32, &capacity);
    let needs_slow = blk.or(I1, &needs_slow, &past_store);
    ctx.block().cond_br(&needs_slow, &lazy_label, &fast_label);

    ctx.current_block = lazy_idx;
    let lazy_blk = ctx.block();
    let lazy_val = lazy_blk.call(
        DOUBLE,
        "js_array_get_f64",
        &[(I64, &arr_handle), (I32, idx_i32)],
    );
    let lazy_end_label = lazy_blk.label.clone();
    lazy_blk.br(&merge_label);

    ctx.current_block = fast_idx;
    let fast_blk = ctx.block();
    let idx_i64 = fast_blk.zext(I32, idx_i32, I64);
    let byte_offset = fast_blk.shl(I64, &idx_i64, "3");
    let elements_addr = fast_blk.array_elements_addr(&arr_handle);
    let element_addr = fast_blk.add(I64, &elements_addr, &byte_offset);
    let element_ptr = fast_blk.inttoptr(I64, &element_addr);
    let fast_raw = fast_blk.load(DOUBLE, &element_ptr);
    // #11876: a hole (`delete a[i]`, `new Array(n)`) is not `undefined`: per
    // OrdinaryGet the read continues on the prototype chain, where
    // `Array.prototype[i]` (or a custom prototype) can answer. Nothing on this
    // path proves the chain carries no indexed property, so a hole takes the
    // generic read above (`js_array_get_f64` resolves it through
    // `array_oob_prototype_get`). A present element costs the same compare
    // and a branch in place of the old `select`.
    let fast_raw_bits = fast_blk.bitcast_double_to_i64(&fast_raw);
    let is_hole = fast_blk.icmp_eq(I64, &fast_raw_bits, crate::nanbox::TAG_HOLE_I64);
    let fast_end_label = fast_blk.label.clone();
    fast_blk.cond_br(&is_hole, &lazy_label, &merge_label);

    ctx.current_block = merge_idx;
    Ok(ctx.block().phi(
        DOUBLE,
        &[(&fast_raw, &fast_end_label), (&lazy_val, &lazy_end_label)],
    ))
}

/// Is `object` a confined array binding (`collectors::definite_init`)?
fn confined_receiver(ctx: &FnCtx<'_>, object: &Expr) -> bool {
    matches!(object, Expr::LocalGet(id) if ctx.confined_arrays.contains(id))
}

/// Run `f` (which emits the guarded element tier for an already-lowered
/// receiver and key) with `FnCtx::confined_array_read` set to `confined`.
/// Operands are lowered before this, so no nested read sees the flag.
fn with_confined_read<'a, T>(
    ctx: &mut FnCtx<'a>,
    confined: bool,
    f: impl FnOnce(&mut FnCtx<'a>) -> T,
) -> T {
    let previous = std::mem::replace(&mut ctx.confined_array_read, confined);
    let result = f(ctx);
    ctx.confined_array_read = previous;
    result
}

pub(crate) fn lower(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<String> {
    let _fallback = crate::fallback_diag::enter_expr(ctx, expr);
    let _consumed = crate::facts_consumed::enter(expr, &ctx.func.name);
    crate::verify_facts::dead_site(ctx, expr);
    if let Some(v) = lower_for_in_key(ctx, expr)? {
        return Ok(v);
    }
    if let Some(v) = super::logical_collections::for_in_slot::lower_slot_read(ctx, expr)? {
        return Ok(v);
    }
    if let Some(floor) = super::rest_elems::read_floor(ctx, expr) {
        let value = super::rest_elems::Want::Value;
        return super::rest_elems::lower_read(ctx, expr, floor, value);
    }
    if let Some(v) = crate::try_lower!(ctx, const_array::try_lower(ctx, expr))? {
        return Ok(v);
    }
    if let Some(v) = crate::try_lower!(ctx, walk_read::try_lower(ctx, expr))? {
        return Ok(v);
    }
    // The floor's own witness first: a key past it is that claim's miss,
    // which the read's value claim (`array_rep::claimed_number`) would
    // report too.
    elem_floor::witness(ctx, expr)?;
    array_rep::witness(ctx, expr)?;
    // b2: a loop's descriptor read (`descriptor_read`).
    if let Some(v) = crate::try_lower!(ctx, descriptor_read::try_lower(ctx, expr, false))? {
        return Ok(v);
    }
    // Step 4b / array S3: a planned-bare element read inside a loop region.

    match expr {
        Expr::IndexGet {
            object,
            index,
            element_offset,
            ..
        } => {
            // A loop that holds the receiver's length by the facts reads at
            // its bounded counter (`held_len`).
            if let Some(value) =
                super::held_len::lower_read(ctx, object, index, *element_offset, false)?
            {
                return Ok(value);
            }
            // The private record cursor starts at zero, advances only after a
            // successful read, and is bounded by the array's u32 length here.
            // Consume that proof in the ordinary guarded indexed backend.
            if let Expr::NativeMethodCall {
                module,
                class_name: None,
                object: None,
                method,
                args,
                ..
            } = index.as_ref()
                && module == "__perry_runtime"
                && method == "arrayRecordIndex"
            {
                if let Some(value) = crate::array_record_stack::read(ctx, object, &args[0])? {
                    return Ok(value);
                }
                let repair_slot = receiver_repair_slot(ctx, object);
                return rooting::with_operands_rooted(ctx, &[object, &args[0]], |ctx, values| {
                    guarded_array::lower_unsigned_array_index_get(
                        ctx,
                        &values[0],
                        &values[1],
                        repair_slot.as_deref(),
                    )
                });
            }
            // #10509: must precede every receiver-proof tier below.
            if let Some(v) = crate::try_lower!(
                ctx,
                crate::codegen::arguments::try_lower_elided_arguments_index_get(ctx, object, index)
            )? {
                return Ok(v);
            }
            // A field declared as a typed array: the declared kind selects the
            // inline owner-brand proof (expr/typed_element.rs).
            if let Some(value) = crate::try_lower!(
                ctx,
                super::typed_element::try_lower_read(ctx, object, index, *element_offset, false)
            )? {
                return Ok(value);
            }
            // A declared array keeps its own tier order below.
            if !is_array_expr(ctx, object)
                && let Some(value) = lower_guard_proven_packed_read(ctx, object, index)?
            {
                return Ok(value);
            }
            if let Some(value) =
                crate::stmt::stable_packed_loop::try_lower_index_get(ctx, object, index)
            {
                return Ok(value);
            }
            if let (Expr::LocalGet(array_id), Expr::LocalGet(index_id)) =
                (object.as_ref(), index.as_ref())
            {
                let versioned_handle = ctx
                    .versioned_indexed_loop_facts
                    .last()
                    .filter(|fact| fact.counter_local_id == *index_id)
                    .and_then(|fact| fact.live_array_handles.get(array_id))
                    .cloned();
                if let (Some(array_handle), Some(index_slot)) = (
                    versioned_handle,
                    ctx.i32_counter_slots.get(index_id).cloned(),
                ) {
                    crate::expr::store_census::bump(
                        ctx,
                        crate::expr::store_census::ELEM_READ_VERSIONED_INDEXED,
                    );
                    let idx_i32 = ctx.block().load(I32, &index_slot);
                    return Ok(guarded_array::lower_trusted_plain_array_index_get(
                        ctx,
                        &array_handle,
                        &idx_i32,
                    ));
                }
                if let (Some(array_handle), Some(index_slot)) = (
                    ctx.trusted_array_param_handles.get(array_id).cloned(),
                    ctx.i32_counter_slots.get(index_id).cloned(),
                ) {
                    let idx_i32 = ctx.block().load(I32, &index_slot);
                    return Ok(guarded_array::lower_trusted_plain_array_index_get(
                        ctx,
                        &array_handle,
                        &idx_i32,
                    ));
                }
            }
            if receiver_class_name(ctx, object).as_deref() == Some("Server")
                && is_async_dispose_symbol_index(index)
            {
                return lower_class_method_bind(ctx, object, "@@__perry_wk_asyncDispose");
            }
            // Issue #611: `globalThis[<key>]` reads from the persistent
            // global-this singleton. Pre-fix, `Expr::GlobalGet` lowered
            // to the `0.0` sentinel and the generic IndexGet path called
            // `js_object_get_field_by_name_f64(0, key)` which returned
            // undefined — `(globalThis as any)[id] = m; (globalThis as
            // any)[id]` round-trip lost the value. Route through the
            // real singleton (`js_get_global_this`) when receiver is
            // GlobalGet AND the key is string-typed.
            if matches!(object.as_ref(), Expr::GlobalGet(_))
                && is_string_expr(ctx, index)
                && !is_claimed_string_key(ctx, index)
            {
                let key_box = lower_expr(ctx, index)?;
                // A computed key can name `process` / `console` (or read a
                // console method off the collapsed `console` receiver).
                crate::expr::property_get::globalget::emit_global_value_installs(ctx, "globalThis");
                let blk = ctx.block();
                let key_handle = unbox_str_handle(blk, &key_box);
                return Ok(blk.call(
                    DOUBLE,
                    "js_global_or_console_property_by_name",
                    &[(I64, &key_handle)],
                ));
            }
            if is_width_tracked_typed_array_receiver(ctx, object) {
                // A symbol-keyed read on a typed array (`ta[Symbol.toStringTag]`,
                // `ta[Symbol.iterator]`) must NOT take the dynamic-index helper
                // below — it stringifies the key and reads an ordinary [[Get]],
                // missing the `%TypedArray%.prototype` symbol accessors. Route
                // symbol keys to the symbol-property resolver (mirrors the array
                // path), which exposes `@@toStringTag` (`safe-stable-stringify`)
                // and `@@iterator`.
                if super::compare::is_proven_symbol_expr(ctx, index) {
                    // #7640 section B (MEDIUM): `Expr::SymbolFor` lowers to a
                    // real `js_symbol_for` call, which INTERNS — it allocates a
                    // SymbolHeader on first use — so the receiver was live
                    // across an allocation.
                    return rooting::with_operands_rooted(ctx, &[object, index], |ctx, vals| {
                        let (obj_box, key_box) = (vals[0].clone(), vals[1].clone());
                        Ok(lower_symbol_property_get_ic(ctx, &obj_box, &key_box))
                    });
                }
                // #2063 / fractional numeric keys: only proven integer element
                // indices may take an i32 helper path. Try native
                // buffer-view lowering first because it carries stronger
                // bounds facts than the syntactic integer-key predicate.
                if let Some(value) = lower_typed_array_load(ctx, object, index)? {
                    return Ok(materialize_js_value(
                        ctx,
                        value,
                        MaterializationReason::RuntimeApi,
                    ));
                }
                // Phase 2 checked tier: see expr/proven_view_access.rs.
                if let Some(v) = super::try_lower_proven_view_checked_f64_load(ctx, object, index)?
                {
                    return Ok(v);
                }
                // Same proven view, a Number/BigInt/undefined key of unproven
                // shape: one run-time index test (expr/proven_view_guarded.rs).
                if let Some(v) = crate::try_lower!(
                    ctx,
                    super::try_lower_proven_view_guarded_load(ctx, object, index)
                )? {
                    return Ok(v);
                }
                if let Some(value) = crate::try_lower!(
                    ctx,
                    super::ta_element_read::try_lower(
                        ctx,
                        object,
                        index,
                        super::ta_element_read::element_offset_of(expr),
                        false,
                    )
                )? {
                    return Ok(value);
                }
                if typed_array_index_needs_runtime_key(ctx, object.as_ref(), index.as_ref()) {
                    if runtime_key_may_expose_typed_array_backing_buffer(index)
                        && let Expr::LocalGet(id) = object.as_ref()
                        && ctx.receiver_descriptors.contains_buffer_view(id)
                    {
                        invalidate_buffer_view_pointer(
                            ctx,
                            *id,
                            MaterializationReason::MutableAlias,
                        );
                    }
                    return rooting::with_operands_rooted(ctx, &[object, index], |ctx, vals| {
                        // An unproven index on a DECLARED typed array takes the guarded inline typed-array arm
                        // (60 instructions), not `js_typed_array_index_get_dynamic` (a registry kind lookup,
                        // receiver classification and address extraction per read: 299 instructions); a read
                        // through `any` takes the same arm. Its exit is the
                        // complete dynamic `[[Get]]`, which covers views,
                        // buffers, non-canonical keys and a lying annotation.
                        let result =
                            lower_inline_dyn_typed_array_get(ctx, &vals[0], &vals[1], false);
                        let slow = LoweredValue::js_value(result.clone());
                        ctx.record_lowered_value_with_access_mode(
                            "TypedArrayGet",
                            None,
                            "TypedArrayGet.slow_path",
                            &slow,
                            AccessRecord {
                                bounds_state: Some(BoundsState::Unknown),
                                alias_state: None,
                                access_mode: Some(BufferAccessMode::DynamicFallback),
                                materialization_reason: Some(buffer_access_materialization_reason(
                                    ctx, object,
                                )),
                                emitted_inbounds: false,
                                emitted_noalias: false,
                                notes: vec![
                                    "typed_array_fallback=untracked_or_unproven".to_string(),
                                ],
                            },
                        );
                        attach_buffer_view_pointer_state_for_expr(ctx, object);
                        Ok(result)
                    });
                }

                // Numeric-context read of a typed-array PARAM (e.g. bcryptjs
                // `_encipher`'s `n = S[l >>> 24]; n += S[...]`): an inline checked
                // f64 load that is bit-exact with `js_typed_array_get` (numeric
                // element in-bounds, `TAG_UNDEFINED` OOB), replacing the per-read
                // runtime call. Gated on a proven integer index; guard misses
                // (view/detached/wrong-kind) defer to the memory-safe helper.
                if let Some(value) = crate::try_lower!(
                    ctx,
                    super::ta_param_f64_read::try_lower_ta_param_f64_read(ctx, object, index)
                )? {
                    return Ok(value);
                }

                // Width-aware typed-array native lowering is only sound for
                // tracked fresh views with proven/guarded element bounds. All
                // aliases, reassigned locals, and unknown bounds stay on the
                // runtime helper, with artifact evidence for the fallback.
                //
                // `js_typed_array_get` takes a cell address, so only a view
                // binding no assignment can replace hands it one. The declared
                // kind of any other binding is a hint: its value may be a
                // string, a number or `null`, whose masked bits are no address.
                // That receiver keeps its tag in the guarded inline read an
                // `any` receiver takes, and its misses the complete `[[Get]]`.
                let proven = matches!(
                    object.as_ref(),
                    Expr::LocalGet(id)
                        if ctx.receiver_descriptors.contains_buffer_view(id)
                            && !ctx.reassigned_locals.contains(id)
                );
                return rooting::with_operands_rooted(ctx, &[object, index], |ctx, vals| {
                    let result = if proven {
                        let blk = ctx.block();
                        let arr_bits = blk.bitcast_double_to_i64(&vals[0]);
                        let arr_i64 = blk.and(I64, &arr_bits, POINTER_MASK_I64);
                        let idx_i32 = blk.fptosi(DOUBLE, &vals[1], I32);
                        blk.call(
                            DOUBLE,
                            "js_typed_array_get",
                            &[(I64, &arr_i64), (I32, &idx_i32)],
                        )
                    } else {
                        lower_inline_dyn_typed_array_get(ctx, &vals[0], &vals[1], false)
                    };
                    let slow = LoweredValue::js_value(result.clone());
                    ctx.record_lowered_value_with_access_mode(
                        "TypedArrayGet",
                        None,
                        "TypedArrayGet.slow_path",
                        &slow,
                        AccessRecord {
                            bounds_state: Some(BoundsState::Unknown),
                            alias_state: None,
                            access_mode: Some(BufferAccessMode::DynamicFallback),
                            materialization_reason: Some(buffer_access_materialization_reason(
                                ctx, object,
                            )),
                            emitted_inbounds: false,
                            emitted_noalias: false,
                            notes: vec!["typed_array_fallback=untracked_or_unproven".to_string()],
                        },
                    );
                    attach_buffer_view_pointer_state_for_expr(ctx, object);
                    Ok(result)
                });
            }
            if let Some(value) = crate::try_lower!(
                ctx,
                super::ta_element_read::try_lower(
                    ctx,
                    object,
                    index,
                    super::ta_element_read::element_offset_of(expr),
                    false,
                )
            )? {
                return Ok(value);
            }
            if is_uint8array_receiver(ctx, object) && is_numeric_expr(ctx, index) {
                if let Some(value) =
                    lower_buffer_load(ctx, object, index, BufferAccessSpec::uint8array_get())?
                {
                    let reason = buffer_access_materialization_reason(ctx, object);
                    return Ok(materialize_js_value(ctx, value, reason));
                }
                if typed_array_index_needs_runtime_key(ctx, object.as_ref(), index.as_ref()) {
                    return rooting::with_operands_rooted(ctx, &[object, index], |ctx, vals| {
                        let param_access = super::u8_buffer_read::byte_view_param_for(
                            ctx,
                            object,
                            &vals[0],
                            &super::u8_buffer_read::U8_BRANDS,
                            super::byte_cell::Owners::MaybeShared,
                        );
                        // Keep the boxed receiver: numeric bits must never
                        // become an unchecked raw pointer. This existing
                        // dynamic guard preserves fractional/OOB/key semantics.
                        Ok(inline_dyn_typed_array::lower_inline_dyn_typed_array_get_with_byte_view_param(
                            ctx, &vals[0], &vals[1], false, param_access.as_ref(),
                        ))
                    });
                }
                // #6088: the index is a proven non-negative i32 key, but the
                // inline load above bailed, so its value is NOT proven in
                // bounds. The native `js_uint8array_get` accessor returns the
                // `0` byte-sentinel for an out-of-range read; a JS-value
                // `buf[i]` / `uint8array[i]` must instead read `undefined`
                // (ECMAScript IntegerIndexedExotic `[[Get]]`). Route the
                // unproven-bounds slow path through the JS-value getter (robust
                // for both a real Uint8Array and a Buffer-backed receiver) —
                // in-range reads still return the byte as a number.
                let proven = super::ta_element_read::byte_receiver_is_proven(ctx, object);
                return rooting::with_operands_rooted_across(
                    ctx,
                    &[object],
                    &[index],
                    |ctx| lower_expr_as_i32(ctx, index),
                    |ctx, vals, idx_i32| {
                        let blk = ctx.block();
                        if !proven {
                            // A declared receiver may be `null` or another
                            // object: the boxed [[Get]] keeps its tag.
                            let key = blk.sitofp(I32, &idx_i32, DOUBLE);
                            return Ok(blk.call(
                                DOUBLE,
                                "js_dyn_index_get",
                                &[(DOUBLE, &vals[0]), (DOUBLE, &key)],
                            ));
                        }
                        let handle = unbox_to_i64(blk, &vals[0]);
                        Ok(blk.call(
                            DOUBLE,
                            "js_uint8array_index_get_value",
                            &[(I64, &handle), (I32, &idx_i32)],
                        ))
                    },
                );
            }
            // Scalar-replaced array literal: `arr[k]` where arr was bound to
            // `[...]` and never escaped, and k is a compile-time index in
            // range. Loads directly from the kth stack alloca — no heap,
            // no runtime call, no bounds check. See `collect_non_escaping_arrays`.
            if let Expr::LocalGet(id) = object.as_ref()
                && let Some(slots) = ctx.scalar_replaced_arrays.get(id).cloned()
            {
                let k = match index.as_ref() {
                    Expr::Integer(k) if *k >= 0 => Some(*k as usize),
                    Expr::Number(f) if f.is_finite() && *f >= 0.0 && f.fract() == 0.0 => {
                        Some(*f as usize)
                    }
                    _ => None,
                };
                if let Some(k) = k
                    && k < slots.len()
                {
                    let value = ctx.block().load(DOUBLE, &slots[k]);
                    let raw_f64_element =
                        crate::type_analysis::scalar_replaced_array_element_is_raw_f64(
                            ctx,
                            object.as_ref(),
                            index.as_ref(),
                        );
                    let lowered_js = LoweredValue {
                        semantic: SemanticKind::JsValue,
                        rep: NativeRep::JsValue,
                        llvm_ty: DOUBLE,
                        value: value.clone(),
                    };
                    ctx.record_lowered_value_with_access_mode(
                        "ScalarArrayIndexGet",
                        Some(*id),
                        "scalar_array_element_load",
                        &lowered_js,
                        AccessRecord {
                            bounds_state: None,
                            alias_state: None,
                            access_mode: None,
                            materialization_reason: None,
                            emitted_inbounds: false,
                            emitted_noalias: false,
                            notes: vec![
                                format!("index={}", k),
                                format!("raw_f64_element={}", raw_f64_element as u8),
                            ],
                        },
                    );
                    if raw_f64_element {
                        let lowered_f64 = LoweredValue::f64(value.clone());
                        ctx.record_lowered_value_with_access_mode(
                            "ScalarArrayIndexGet",
                            Some(*id),
                            "scalar_array_element_load.raw_f64",
                            &lowered_f64,
                            AccessRecord {
                                bounds_state: None,
                                alias_state: None,
                                access_mode: None,
                                materialization_reason: None,
                                emitted_inbounds: false,
                                emitted_noalias: false,
                                notes: vec![
                                    format!("index={}", k),
                                    "raw_f64_element=1".to_string(),
                                ],
                            },
                        );
                    }
                    return Ok(value);
                }
            }

            // Issue #50: flat-const 2D int array fast path. Replaces
            // `X[i][j]` (inline) and `krow[j]` (aliased row pattern)
            // with a direct GEP + load from a private `[N x i32]`
            // global emitted at module compile. Skips the arena header
            // + length check + double reload per access. Returns the
            // element as a NaN-boxed double (`sitofp i32 → double`) so
            // callers that expect fp receive the same JSValue shape
            // they already do; callers that expect i32 (via the #49
            // `lower_expr_as_i32` path) collapse the `fptosi(sitofp)`
            // round-trip during instcombine.
            if let Some(v) =
                crate::try_lower!(ctx, try_lower_flat_const_index_get(ctx, object, index))?
            {
                return Ok(v);
            }

            // String indexing fast path: `s[i]` returns the char at
            // position i as a single-char string. Handled before the
            // array path so `str[0]` doesn't fall through to a raw
            // double load. The entry tests the tag of the receiver, so a claim
            // is enough.
            if reads_as_string(ctx, object) {
                // #7640 section B: the receiver is a HEAP STRING and the index
                // is unconstrained here — `s[f()]` lowers arbitrary user code
                // between the two. The group states the decision; when the
                // index provably cannot collect (a literal, a plain local)
                // `operand_protection` answers `Reuse` and this emits nothing.
                let entry = string_index_entry(ctx, index);
                return rooting::with_operands_rooted(ctx, &[object, index], |ctx, vals| {
                    let (s_box, idx_d) = (vals[0].clone(), vals[1].clone());
                    let blk = ctx.block();
                    // #3987: route through the canonical-index runtime helper (it
                    // takes the raw NaN-boxed key, not an `fptosi`'d i32) so a valid
                    // array index returns its char and every non-canonical key
                    // (`NaN`, `1.5`, negatives, OOB, `"01"`, non-numeric strings)
                    // returns `undefined` — matching ECMAScript / Node — instead of
                    // truncating the index and returning `""` for OOB.
                    // Pass the receiver STILL BOXED. Unboxing here masked off the
                    // low 48 bits, which is only a pointer for a heap STRING_TAG
                    // value — an inline SHORT_STRING_TAG (SSO) value's payload is
                    // the characters themselves, so the mask produced a garbage
                    // pointer and `(a + b)[0]` segfaulted on any short
                    // concatenation. The boxed entry point decides by tag.
                    Ok(blk.call(DOUBLE, entry, &[(DOUBLE, &s_box), (DOUBLE, &idx_d)]))
                });
            }
            if let Some(value) = crate::try_lower!(
                ctx,
                super::string_window::try_lower_index_get(ctx, object, index)
            )? {
                return Ok(value);
            }
            // #6750 follow-up: a masked-window fact (dense range-loop or
            // straight-line region fast copy) covering this access means the
            // entry guard already proved the receiver's storage layout and
            // the whole static index window — the read is a bare inline load
            // even though the STATIC type is erased (`any` parameter). Must
            // run before the unknown-receiver `js_dyn_index_get` route below.
            if let Expr::LocalGet(arr_id) = object.as_ref()
                && let Some(fact) =
                    super::masked_window::masked_window_fact_for_index(ctx, *arr_id, index.as_ref())
            {
                let arr_box = lower_expr(ctx, object)?;
                let idx_i32 = lower_expr_as_i32(ctx, index)?;
                return Ok(super::masked_window::lower_masked_window_index_get(
                    ctx, *arr_id, &arr_box, &idx_i32, &fact,
                ));
            }
            // Issue #514: when the receiver's static type is genuinely
            // unknown (`Type::Any` / `Type::Unknown`) and the index is
            // numeric, route through the runtime tag-aware dispatcher.
            // The pre-fix array fast path interpreted `*StringHeader`
            // pointers as `*ArrayHeader`, returning the byte_len as a
            // subnormal f64 — the load-bearing bug behind hono's
            // mergePath template-literal logic that mixes `s?.[0]` /
            // `s?.at(-1)` / `s?.slice(1)` on `(s: any)` parameters.
            // The gate is narrow (only Type::Any/Unknown) so existing
            // TypedArray, Object-with-numeric-keys, and class-instance
            // fast paths keep their inline-offset reads.
            let recv_ty = crate::type_analysis::static_type_of(ctx, object);
            // R-ARGS-REP: a receiver the facts pick takes the unknown-receiver
            // route below whatever its declared type (a typed `arguments`).
            let args_rep = arguments_rep::picked(ctx, object);
            let recv_unknown = args_rep
                || matches!(
                    recv_ty,
                    None | Some(perry_hir::types::Type::Any)
                        | Some(perry_hir::types::Type::Unknown)
                );
            // #5525: route every non-static-string/symbol read on an unknown
            // receiver through `js_dyn_index_get` (numeric, runtime-string, and
            // runtime-symbol are all triaged in the runtime). The earlier
            // `is_numeric_expr(index)` gate missed `lr[off]`/`lr[off + 1]`
            // (bcryptjs `_encipher`'s `off` is an `any` param, so `off + 1` is
            // not provably numeric); statically-known string-literal / symbol
            // keys keep their dedicated interned-handle / symbol routes below.
            let index_is_static_string_or_symbol = matches!(
                index.as_ref(),
                Expr::String(_)
                    | Expr::WtfString(_)
                    | Expr::SymbolFor(_)
                    | Expr::WellKnownSymbol(_)
            ) || reads_as_string(ctx, index)
                || super::compare::is_proven_symbol_expr(ctx, index);
            // #7854 recovered a receiver's declared array type for a LOCAL
            // (`const names = e.names`), never for the read used directly as a
            // receiver (`e.vals[i]`, `p.toks[p.pos]`) — the HIR types a
            // `PropertyGet` off a UNION receiver as `Any`, so those land in the
            // `recv_unknown` arm below and pay `js_dyn_index_get` plus the
            // `js_array_length` its miss path calls.
            //
            // A declared property type is a CLAIM. It is admissible here and
            // only here because the tier this unlocks —
            // `lower_guarded_array_index_get` — re-checks `GC_TYPE_ARRAY`, the
            // forwarding flag, descriptors, the prototype latch and the bounds
            // on the receiver itself and routes every failure to the boxed
            // fallback. A violated claim costs a branch, not an answer. (#6132
            // records that the same guard is what makes a typed-array-valued
            // member receiver safe on this path.)
            //
            // Restricted to a NON-string, NON-symbol key because only the
            // numeric array tier has its own receiver guard. String-valued
            // keys on an array claim are handled below by an SSO-tag guard;
            // heap strings remain pointers and are classified inside the
            // established array-key fallback before object lookup.
            // A scoped mutable binding keeps its erased array claim even
            // after reassignment. It selects only the guarded element tier:
            // the current receiver, canonical key and layout prove the load.
            let scoped_array_claim = match object.as_ref() {
                Expr::LocalGet(id) if ctx.scope_map.slot(*id).is_some() => match recv_ty.as_ref() {
                    Some(HirType::Array(_) | HirType::Tuple(_)) => true,
                    Some(HirType::Generic { base, .. }) => {
                        matches!(base.as_str(), "Array" | "ReadonlyArray")
                    }
                    _ => false,
                },
                _ => false,
            };
            let readonly_array_claim = matches!(recv_ty.as_ref(), Some(HirType::Generic { base, .. }) if base == "ReadonlyArray");
            // The facts' Arr rep proves every value of the receiver an Array
            // (`proven_array::receiver_rep`): the array route's rep tier
            // reads it with no receiver test.
            let declared_array_claim = scoped_array_claim
                || readonly_array_claim
                || crate::type_analysis::declared_array_property_claim(ctx, object)
                || proven_array::proven_array_at(ctx, object, *element_offset);
            let claimed_array =
                recv_unknown && !index_is_static_string_or_symbol && declared_array_claim;
            let recv_unknown = recv_unknown && !claimed_array;
            if recv_unknown && !index_is_static_string_or_symbol {
                // #7640 section B: receiver live across an unconstrained index.
                return rooting::with_operands_rooted(ctx, &[object, index], |ctx, vals| {
                    let (obj_box, idx_d) = (vals[0].clone(), vals[1].clone());
                    // R-ARGS-REP: the birth-layout arm first, the miss below.
                    if args_rep {
                        let arm = arguments_rep::begin_index(ctx, &obj_box, &idx_d, index, false);
                        let v = symbol_ic::lower_unknown_key_get(ctx, &obj_box, &idx_d);
                        return Ok(arguments_rep::finish(ctx, arm, &v));
                    }
                    // #5525 follow-up: guarded inline typed-array element load at the
                    // access site (cache probe + bounds check + direct slot load),
                    // falling back to `js_dyn_index_get` on any guard miss. Removes
                    // the per-element out-of-line call + `lookup_typed_array_kind` +
                    // `js_number_coerce` on bcrypt's hot Int32Array `S[i]`/`P[i]`.
                    Ok(symbol_ic::lower_unknown_key_get(ctx, &obj_box, &idx_d))
                });
            }
            // Three cases:
            //   1. Receiver is a known array → inline f64 element load
            //   2. Index is a string (literal or string-typed local) →
            //      generic object field access via js_object_get_field_by_name_f64
            //   3. Anything else → fall back to dynamic object field
            //      access by stringifying the index at runtime
            if is_array_expr(ctx, object) || declared_array_claim {
                // #321: a symbol-keyed array read (`arr[Symbol.iterator]`) must
                // NOT take the numeric fast path below — `fptosi` on the symbol
                // value yields a garbage index (returned a number). Route symbol
                // keys to the symbol-property resolver, which exposes the array
                // iterator for `Symbol.iterator`.
                if super::compare::is_proven_symbol_expr(ctx, index) {
                    // #7640 section B (MEDIUM): `Expr::SymbolFor` lowers to a
                    // real `js_symbol_for` call, which INTERNS — it allocates a
                    // SymbolHeader on first use — so the receiver was live
                    // across an allocation.
                    return rooting::with_operands_rooted(ctx, &[object, index], |ctx, vals| {
                        let (obj_box, key_box) = (vals[0].clone(), vals[1].clone());
                        Ok(lower_symbol_property_get_ic(ctx, &obj_box, &key_box))
                    });
                }
                if !is_numeric_expr(ctx, index) {
                    // #7891: this route must retain the receiver's NaN-box tag.
                    // `is_array_expr` trusts an erased declaration, so the
                    // runtime value can be a String. The ordinary array helper
                    // takes an already unboxed ArrayHeader pointer; its
                    // string-key arm therefore answered `undefined` for a
                    // string-valued receiver's canonical key (`xs["0"]`) and
                    // could not represent SSO strings at all. The local tag
                    // guard routes the immediate SSO encoding to the boxed
                    // string index helper. Heap strings remain pointers and the
                    // array helper classifies them before object lookup; every
                    // other shape keeps the existing fallback. Numeric keys
                    // retain the guarded array tier below.
                    //
                    // #7640 section B: `!is_numeric_expr` also does not restrict
                    // the index to a safe shape — `arr[f()]` is exactly this arm.
                    if index_is_static_string_or_symbol {
                        return rooting::with_operands_rooted(
                            ctx,
                            &[object, index],
                            |ctx, vals| {
                                Ok(lower_claimable_array_string_key_get(
                                    ctx, &vals[0], &vals[1],
                                ))
                            },
                        );
                    }

                    // Generic/branded keys can still carry an ordinary number
                    // at runtime (ComponentId<T> is a common example). Split
                    // those canonical values into the guarded element tier,
                    // while retaining the boxed-receiver helper for every
                    // string, symbol, object and rejected number key.
                    let repair_slot = receiver_repair_slot(ctx, object);
                    let confined = confined_receiver(ctx, object);
                    let proven = proven_array::fact(ctx, object, *element_offset);
                    return rooting::with_operands_rooted(ctx, &[object, index], |ctx, vals| {
                        with_confined_read(ctx, confined, |ctx| {
                            lower_array_index_get_via_canonical_i32_split(
                                ctx,
                                &vals[0],
                                &vals[1],
                                index,
                                CanonicalReadMode {
                                    require_numeric_layout: false,
                                    coerce_numeric_fallback: false,
                                    preserve_claimed_receiver_fallback: true,
                                    receiver_slot: repair_slot.as_deref(),
                                    proven,
                                    key: super::index_key::split_key_fact(ctx, *element_offset),
                                },
                            )
                        })
                    });
                }
                if numeric_index_needs_runtime_key(ctx, object.as_ref(), index.as_ref()) {
                    // #7640 section B: `is_numeric_expr` is a TYPE predicate,
                    // not an effect-free one — a numeric-typed but unproven
                    // dynamic index (a getter, a call) is this arm's target.
                    // Preserve full property-key semantics for rejected values,
                    // but recover the guarded element tier for runtime-proven
                    // canonical signed-i32 keys (notably branded number IDs).
                    let repair_slot = receiver_repair_slot(ctx, object);
                    let confined = confined_receiver(ctx, object);
                    let proven = proven_array::fact(ctx, object, *element_offset);
                    // A key the range proofs bound to int32 (of either sign)
                    // is lowered as that i32: the split takes it as a native
                    // key, with no normalizer call (`int32_key`).
                    if super::int32_key::proven(ctx, index) {
                        return rooting::with_operands_rooted_across(
                            ctx,
                            &[object],
                            &[index],
                            |ctx| super::int32_key::lower(ctx, index),
                            |ctx, vals, key| {
                                with_confined_read(ctx, confined, |ctx| {
                                    lower_array_index_get_via_canonical_i32_split(
                                        ctx,
                                        &vals[0],
                                        &key,
                                        index,
                                        CanonicalReadMode {
                                            require_numeric_layout: false,
                                            coerce_numeric_fallback: false,
                                            preserve_claimed_receiver_fallback: false,
                                            receiver_slot: repair_slot.as_deref(),
                                            proven,
                                            // The key is already its i32 here
                                            // (`int32_key::lower`): the split
                                            // takes it as a native key, so no
                                            // key-sign fact applies to it.
                                            key: None,
                                        },
                                    )
                                })
                            },
                        );
                    }
                    return rooting::with_operands_rooted(ctx, &[object, index], |ctx, vals| {
                        with_confined_read(ctx, confined, |ctx| {
                            lower_array_index_get_via_canonical_i32_split(
                                ctx,
                                &vals[0],
                                &vals[1],
                                index,
                                CanonicalReadMode {
                                    require_numeric_layout: false,
                                    coerce_numeric_fallback: false,
                                    preserve_claimed_receiver_fallback: false,
                                    receiver_slot: repair_slot.as_deref(),
                                    proven,
                                    key: super::index_key::split_key_fact(ctx, *element_offset),
                                },
                            )
                        })
                    });
                }
                let require_numeric_layout =
                    expr_has_numeric_pointer_free_array_layout(ctx, object);
                // Bounded-index fast path (mirrors the IndexSet
                // optimization in the same file): if the surrounding
                // for-loop registered `(counter_id, arr_id)` as
                // bounded via `lower_for`'s `classify_for_length_hoist`,
                // we can skip the bound check + OOB phi entirely.
                // The loop already proved `i < arr.length` and the
                // body provably can't change `arr.length`.
                if let Expr::LocalGet(arr_id) = object.as_ref() {
                    if let Some((fact, idx_id, offset, needs_bounds_check)) =
                        packed_f64_loop_offset_read(ctx, *arr_id, index.as_ref())
                        && let Some(i32_slot) = ctx.i32_counter_slots.get(&idx_id).cloned()
                    {
                        let arr_box =
                            packed_read_receiver_box(ctx, object, *arr_id, needs_bounds_check)?;
                        let idx_i32 = load_packed_loop_index_i32(ctx, &i32_slot, offset);
                        return Ok(lower_packed_f64_loop_index_get(
                            ctx,
                            *arr_id,
                            &arr_box,
                            &idx_i32,
                            &fact,
                            needs_bounds_check,
                        ));
                    }
                    if let Some((fact, idx_id)) =
                        foreign_packed_loop_read(ctx, *arr_id, index.as_ref())
                        && let Some(i32_slot) = ctx.i32_counter_slots.get(&idx_id).cloned()
                    {
                        let arr_box = lower_expr(ctx, object)?;
                        let idx_i32 = ctx.block().load(I32, &i32_slot);
                        return Ok(lower_packed_f64_loop_index_get(
                            ctx, *arr_id, &arr_box, &idx_i32, &fact, true,
                        ));
                    }
                    if let Some(v) = lower_affine_packed_read(ctx, object, *arr_id, index)? {
                        return Ok(v);
                    }
                    if let Some(fact) = super::masked_window::masked_window_fact_for_index(
                        ctx,
                        *arr_id,
                        index.as_ref(),
                    ) {
                        let arr_box = lower_expr(ctx, object)?;
                        let idx_i32 = lower_expr_as_i32(ctx, index)?;
                        return Ok(super::masked_window::lower_masked_window_index_get(
                            ctx, *arr_id, &arr_box, &idx_i32, &fact,
                        ));
                    }
                }
                if let (Expr::LocalGet(arr_id), Expr::LocalGet(idx_id)) =
                    (object.as_ref(), index.as_ref())
                    && ctx.receiver_descriptors.has_bounded_index(*arr_id, *idx_id)
                    && let Some(i32_slot) = ctx.i32_counter_slots.get(idx_id).cloned()
                {
                    let repair_slot = receiver_repair_slot(ctx, object);
                    let arr_box = lower_expr(ctx, object)?;
                    let idx_i32 = ctx.block().load(I32, &i32_slot);
                    if require_numeric_layout {
                        return lower_region_validated_array_index_get(
                            ctx,
                            *arr_id,
                            &arr_box,
                            &idx_i32,
                            "bidx.num",
                            ArrayReadMode {
                                require_numeric_layout: true,
                                coerce_numeric_fallback: false,
                                receiver_slot: repair_slot.as_deref(),
                            },
                        );
                    }
                    return lower_bounded_array_index_get(ctx, *arr_id, &arr_box, &idx_i32);
                }

                let repair_slot = receiver_repair_slot(ctx, object);
                let confined = confined_receiver(ctx, object);
                if !numeric_index_has_integer_array_index_proof(ctx, index) {
                    return rooting::with_operands_rooted(ctx, &[object, index], |ctx, vals| {
                        Ok(with_confined_read(ctx, confined, |ctx| {
                            lower_array_index_get_via_runtime_key(ctx, &vals[0], &vals[1], false)
                        }))
                    });
                }
                // #6132: a member receiver of unknown type (e.g. `n.buf[i]` where
                // `n.buf` is a Uint32Array) must NOT go through the legacy inline
                // reader — that path reads the value as a plain `ArrayHeader`
                // (gc_type at `handle-8`, raw f64 slot at `handle+8+i*8`), but a
                // small typed array is off-heap with no GcHeader, so both reads
                // are garbage and it returned nondeterministic junk. Route through
                // the typed-feedback-guarded path: its runtime guard rejects
                // non-plain arrays and takes the boxed fallback (which dispatches
                // typed arrays correctly), while plain arrays keep the fast path.
                return rooting::with_operands_rooted_across(
                    ctx,
                    &[object],
                    &[index],
                    |ctx| lower_expr_as_i32(ctx, index),
                    |ctx, vals, idx_i32| {
                        if let Some(fact) = proven_array::fact(ctx, object, *element_offset) {
                            return Ok(proven_array::lower(ctx, &vals[0], &idx_i32, fact, false));
                        }
                        with_confined_read(ctx, confined, |ctx| {
                            lower_guarded_array_index_get(
                                ctx,
                                &vals[0],
                                &idx_i32,
                                "arr",
                                require_numeric_layout,
                                false,
                                repair_slot.as_deref(),
                            )
                        })
                    },
                );
            }
            // Generic dynamic object access: stringify the index (no-op
            // for already-string keys, format for numeric keys) and
            // call js_object_get_field_by_name_f64.
            if let Expr::String(literal) = index.as_ref() {
                // Static string key: use the interned StringPool entry
                // so we get the same handle as obj["foo"].
                let preserve_class_ref_bits =
                    index_object_is_class_or_proto_ref(ctx, object.as_ref());
                let obj_box = lower_expr(ctx, object)?;
                let key_idx = ctx.strings.intern(literal);
                let key_handle_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
                let blk = ctx.block();
                let obj_bits = blk.bitcast_double_to_i64(&obj_box);
                let key_box = blk.load(DOUBLE, &key_handle_global);
                let key_bits = blk.bitcast_double_to_i64(&key_box);
                let key_raw = blk.and(I64, &key_bits, POINTER_MASK_I64);
                let site_id = emit_typed_feedback_register_site(
                    ctx,
                    TypedFeedbackKind::PropertyGet,
                    literal,
                    TypedFeedbackContract::object_get_by_name(),
                );
                let handle_read = |ctx: &mut FnCtx<'_>| {
                    let blk = ctx.block();
                    let obj_handle =
                        classref_preserving_handle(blk, &obj_bits, preserve_class_ref_bits);
                    blk.call(
                        DOUBLE,
                        "js_typed_feedback_object_get_field_by_name_f64",
                        &[(I64, &site_id), (I64, &obj_handle), (I64, &key_raw)],
                    )
                };
                if preserve_class_ref_bits {
                    // A class or `.prototype` reference is never a Number.
                    return Ok(handle_read(ctx));
                }
                return Ok(named_get_on_unproven_receiver(
                    ctx,
                    &obj_bits,
                    &key_raw,
                    &site_id,
                    handle_read,
                ));
            }
            if reads_as_string(ctx, index) {
                let claimed_key = is_claimed_string_key(ctx, index);
                // Dynamic string key: pass the key VALUE. It may be an SSO
                // value (e.g. from JSON.parse, .slice, or any
                // short-string-producing op); the by-key entry's generic
                // fallback materialises it before anything dereferences it as
                // `*StringHeader` (issue #214 SSO bug class).
                let preserve_class_ref_bits =
                    index_object_is_class_or_proto_ref(ctx, object.as_ref());
                // #7154: `o[f()]` evaluates the base first and the key second,
                // leaving the base in a bare SSA register while `f()` runs. An
                // evacuating minor inside `f()` relocates the base; the location
                // it was read from is a root and gets rewritten, the register is
                // not, and the field read then dereferences from-space memory.
                //
                // This is the READ counterpart of #7192's `index_set` /
                // `property_set` receiver guard. zod's `core/checks.ts:68`
                // (`numericOriginMap[typeof def.value]`) is the instance that
                // SIGSEGV'd `sfw-registry --help` under
                // `PERRY_GC_MOVING_LOOP_POLLS=1`: `numericOriginMap` is a module
                // global (a registered root the collector rewrites) and the key
                // `typeof def.value` is a property get that can collect.
                //
                // The base and the key are one operand group: the base's window
                // is the key's lowering, the key's window is empty (it is
                // lowered last), and `operand_protection` derives both from the
                // list rather than from a hand-written `collects` flag.
                return rooting::with_operands_rooted(ctx, &[object, index], |ctx, vals| {
                    let (obj_box, key_box) = (&vals[0], &vals[1]);
                    // #10753: the key travels as its VALUE. The by-key entry
                    // answers from the receiver's shape first (the key word
                    // against the shape's canonical key list, then the read
                    // stub's own-slot and confirmed-absent entries) and only
                    // then takes the by-value read, which materialises an SSO
                    // key itself, rooting the receiver across it. Unboxing the
                    // key here (`js_get_string_pointer_unified`) cost a call
                    // and, for an SSO key, an allocation on every read; and
                    // with no allocation left before the call, the raw handle
                    // below crosses no collection point (#7640 section D).
                    let blk = ctx.block();
                    let obj_bits = blk.bitcast_double_to_i64(obj_box);
                    let obj_handle =
                        classref_preserving_handle(blk, &obj_bits, preserve_class_ref_bits);
                    let site_id = emit_typed_feedback_register_site(
                        ctx,
                        TypedFeedbackKind::PropertyGet,
                        "object[index]",
                        TypedFeedbackContract::object_get_by_name(),
                    );
                    let _ = obj_handle;
                    // Object model step 5 (§3.7 case 3): the receiver's own
                    // layout and its chain answer the key's atom
                    // (`perry_probe_get_keyed`, a GC leaf); only a decline
                    // takes the complete keyed read.
                    Ok(symbol_ic::emit_keyed_probe(ctx, obj_box, key_box, |ctx| {
                        symbol_ic::keyed_slow(ctx, obj_box, key_box, &site_id, claimed_key)
                    }))
                });
            }
            // Last-resort fallback with runtime tag checks on the index.
            // First runtime-check whether the index is a Symbol; if so,
            // dispatch to the symbol-property side table — mirrors the
            // IndexSet branch. Otherwise fall through to string/numeric.
            let preserve_class_ref_bits = index_object_is_class_or_proto_ref(ctx, object.as_ref());
            // #7154: same window as the dynamic-string-key arm above — the base
            // is live in a register while the key expression is lowered, and an
            // evacuating minor inside the key relocates it.
            //
            // The group is released after `body` returns, which lands the
            // truncate in the merge block — below every arm's getter, any of
            // which can run a user getter and therefore collect.
            rooting::with_operands_rooted(ctx, &[object, index], |ctx, vals| {
                let (obj_box, idx_box) = (vals[0].clone(), vals[1].clone());
                // RequireObjectCoercible(base): `null[k]` / `undefined[k]` must throw
                // a TypeError per spec, NOT silently return undefined. The dotted
                // PropertyGet path already guards nullish receivers; the computed
                // form fell through to the by-name runtime helper (masked handle
                // `2`/`1`) which returned undefined. The check fires here — after
                // both the base and the property-key *expression* are evaluated but
                // before ToPropertyKey (key coercion / `toString`) — matching the
                // ECMAScript evaluation order (test262 compound-assignment S11.13.2_A7.*,
                // prefix/postfix increment A6). A non-nullish receiver passes through
                // unchanged. (#4918 non-class language remnant.)
                let obj_box =
                    ctx.block()
                        .call(DOUBLE, "js_require_object_coercible", &[(DOUBLE, &obj_box)]);
                if super::compare::is_proven_symbol_expr(ctx, index) {
                    return Ok(lower_symbol_property_get_ic(ctx, &obj_box, &idx_box));
                }
                let blk = ctx.block();
                let is_sym_i32 = blk.call(I32, "js_is_symbol", &[(DOUBLE, &idx_box)]);
                let is_sym_bit = blk.icmp_ne(I32, &is_sym_i32, "0");
                let sym_idx = ctx.new_block("iget.sym");
                let nonsym_idx = ctx.new_block("iget.nonsym");
                let str_idx = ctx.new_block("iget.str");
                let num_idx = ctx.new_block("iget.num");
                let merge_idx = ctx.new_block("iget.merge");
                let sym_lbl = ctx.block_label(sym_idx);
                let nonsym_lbl = ctx.block_label(nonsym_idx);
                let str_lbl = ctx.block_label(str_idx);
                let num_lbl = ctx.block_label(num_idx);
                let merge_lbl = ctx.block_label(merge_idx);
                ctx.block().cond_br(&is_sym_bit, &sym_lbl, &nonsym_lbl);
                // Symbol key → own-shape IC or the canonical property resolver.
                ctx.current_block = sym_idx;
                let v_sym = lower_symbol_property_get_ic(ctx, &obj_box, &idx_box);
                let sym_end_lbl = ctx.block().label.clone();
                ctx.block().br(&merge_lbl);
                // Not a symbol → recompute idx_bits in this block.
                ctx.current_block = nonsym_idx;
                let blk = ctx.block();
                let idx_bits = blk.bitcast_double_to_i64(&idx_box);
                let top16 = blk.lshr(I64, &idx_bits, "48");
                // Emitted inline for speed; `value/string_word.rs` is the runtime's copy.
                // STRING_TAG (0x7FFF = 32767): heap StringHeader pointer.
                let is_str_tag_heap = blk.icmp_eq(I64, &top16, "32767");
                let lower48 = blk.and(I64, &idx_bits, POINTER_MASK_I64);
                let is_valid_ptr = blk.icmp_ugt(I64, &lower48, "4095");
                let is_str_heap = blk.and(crate::types::I1, &is_str_tag_heap, &is_valid_ptr);
                // SHORT_STRING_TAG (0x7FF9 = 32761): inline SSO from JSON.parse,
                // .slice, etc. Lower 48 encode length+bytes, NOT a pointer, so we
                // can't AND-mask to a StringHeader; route through unbox_str_handle
                // which materializes SSO to a heap StringHeader (issue #434).
                let is_str_tag_sso = blk.icmp_eq(I64, &top16, "32761");
                let is_str = blk.or(crate::types::I1, &is_str_heap, &is_str_tag_sso);
                ctx.block().cond_br(&is_str, &str_lbl, &num_lbl);
                // String key → object field access.
                ctx.current_block = str_idx;
                // #7640 section D, the cross-block half. `unbox_str_handle`
                // calls `js_get_string_pointer_unified`, which materialises an
                // SSO value into a fresh heap `StringHeader` — one allocation.
                // The entry block's `obj_handle` is a RAW `i64` computed two
                // conditional branches above it, so it crossed that allocation
                // with no root able to name it. Re-derive it HERE, below the
                // key unbox, from the boxed receiver.
                // Shadowing the entry block's `obj_handle` would be a verifier
                // error, not a style choice: the NUMERIC sibling block below
                // uses that one, and a definition in THIS block does not
                // dominate it.
                // The by-VALUE entry takes the key as its NaN-boxed value, so
                // an SSO key is probed against the read stub on its content
                // bits and a hit never materialises a `StringHeader` at all.
                // That also removes the allocation the comment above works
                // around on the fast path; the runtime entry roots the
                // receiver across the fallback materialisation, which is where
                // that hazard now lives.
                let str_obj_handle = {
                    let blk = ctx.block();
                    let obj_bits = blk.bitcast_double_to_i64(&obj_box);
                    classref_preserving_handle(blk, &obj_bits, preserve_class_ref_bits)
                };
                let site_id = emit_typed_feedback_register_site(
                    ctx,
                    TypedFeedbackKind::PropertyGet,
                    "object[index]",
                    TypedFeedbackContract::object_get_by_name(),
                );
                // #10753: the by-key entry answers from shapes before it
                // takes the by-value read (see the dynamic-string arm above).
                let _ = str_obj_handle;
                // The probe first (§3.7 case 3), as the dynamic-string arm.
                let v_str = symbol_ic::emit_keyed_probe(ctx, &obj_box, &idx_box, |ctx| {
                    symbol_ic::keyed_slow(ctx, &obj_box, &idx_box, &site_id, false)
                });
                let str_end_lbl = ctx.block().label.clone();
                ctx.block().br(&merge_lbl);
                // Numeric key → polymorphic dispatch.
                //
                // Closes #471 (read side, paired with the IndexSet polymorphic
                // fix above): the previous fallback emitted an inline
                // `obj_handle + 8 + idx*8` load on the assumption that the
                // receiver had an ArrayHeader (8-byte header) layout. Once the
                // IndexSet path stopped writing through that layout for plain
                // objects, the read side had to follow — `constMap[i] = v;
                // constMap[i]` would otherwise set via the object setter
                // (key stringified into the keys_array) and read from
                // `obj+8+i*8` (stale ObjectHeader fields), returning garbage
                // f64 values.
                //
                // Route through the runtime which checks the receiver's GC
                // type and dispatches: arrays/lazy/buffers/typed-arrays
                // through js_array_get_f64 (handles forwarding-chain follow
                // + lazy-materialize + per-kind reads), plain objects
                // through stringify-the-index + js_object_get_field_by_name_f64.
                //
                // The entry reads a word with clear top bits as a raw object
                // pointer. Here that word is +0 or a denormal, and an indexed
                // getter of `Number.prototype` sees which: the value entry.
                ctx.current_block = num_idx;
                let poly_idx = ctx.new_block("dyn_index_get.poly");
                let small_idx = ctx.new_cold_block("dyn_index_get.small_number");
                let poly_lbl = ctx.block_label(poly_idx);
                let small_lbl = ctx.block_label(small_idx);
                let blk = ctx.block();
                let obj_bits = blk.bitcast_double_to_i64(&obj_box);
                let is_small = blk.icmp_ult(I64, &obj_bits, RAW_SHAPE_LIMIT_I64);
                blk.cond_br(&is_small, &small_lbl, &poly_lbl);
                ctx.current_block = small_idx;
                let v_small = ctx.block().call(
                    DOUBLE,
                    "js_dyn_index_get",
                    &[(DOUBLE, &obj_box), (DOUBLE, &idx_box)],
                );
                ctx.block().br(&merge_lbl);
                ctx.current_block = poly_idx;
                let v_num = ctx.block().call(
                    DOUBLE,
                    "js_object_get_index_polymorphic",
                    &[(I64, &obj_bits), (DOUBLE, &idx_box)],
                );
                ctx.block().br(&merge_lbl);
                // Merge.
                ctx.current_block = merge_idx;
                let merged = ctx.block().phi(
                    DOUBLE,
                    &[
                        (&v_sym, &sym_end_lbl),
                        (&v_str, &str_end_lbl),
                        (&v_small, &small_lbl),
                        (&v_num, &poly_lbl),
                    ],
                );
                Ok(merged)
            })
        }

        // Phase H err: `agg.errors.length` — receiver is
        // PropertyGet(.., "errors") which resolves to a NaN-boxed
        // ArrayHeader pointer (via the dedicated "errors" arm below).
        // Inline-read length at offset 0 just like any other array.
        // Placed ahead of the generic length fast path so we don't
        // need static type analysis to recognize the shape.
        _ => unreachable!("expr/mod.rs dispatched a variant not handled by this submodule"),
    }
}

#[cfg(test)]
mod array_record_tests;

pub(crate) fn lower_record_index(
    ctx: &mut FnCtx<'_>,
    array: &str,
    index: &str,
    record: &str,
    payload_slot: &str,
    index_slot: &str,
) -> Result<String> {
    guarded_array::lower_record_index(ctx, array, index, record, payload_slot, index_slot)
}

pub(crate) fn lower_record_next(
    ctx: &mut FnCtx<'_>,
    array: &str,
    index: (u32, &str),
    protocol: &str,
    record: &crate::array_record_stack::Record,
) -> Result<(String, String)> {
    guarded_array::lower_record_next(ctx, array, index, protocol, record)
}

pub(crate) use guarded_array::{lower_live_element, lower_live_index};

/// The receiver box a packed fast read consumes: only its foreign-index
/// bounds check and a clone with no hoisted handle read it
/// (`lower_packed_f64_loop_index_get`). Otherwise the read takes the hoisted
/// handle and the box is never used, and not lowering it matters: the box
/// comes out of its root slot through the root-reload launder, an opaque
/// `asm` that LLVM keeps in the loop and that pins the element-base loads
/// (capacity, offset) the hoisted handle exists to make loop-invariant.
fn packed_read_receiver_box(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    arr_id: u32,
    bounds_check: bool,
) -> Result<String> {
    if !bounds_check && ctx.receiver_descriptors.base_handle_slot(arr_id).is_some() {
        return Ok(crate::nanbox::double_literal(f64::from_bits(
            crate::nanbox::TAG_UNDEFINED,
        )));
    }
    lower_expr(ctx, object)
}

/// The for-in binding read `key = keys[i]` (DYNP E3d) of a loop whose deletion
/// check this function lowered (`FnCtx::for_in_snapshots`): one load of element
/// `i`. No guard is needed by structure: `keys` is the loop's snapshot, born for
/// the loop and held only by its internal immutable local (no user code names
/// it), and `i` is the loop counter, below the snapshot's length by the loop
/// condition and changed only by the loop's own update.
fn lower_for_in_key(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<Option<String>> {
    let Expr::IndexGet {
        object,
        index,
        element_offset: 0,
        ..
    } = expr
    else {
        return Ok(None);
    };
    let (Expr::LocalGet(k), Expr::LocalGet(idx_id)) = (object.as_ref(), index.as_ref()) else {
        return Ok(None);
    };
    if !ctx.for_in_snapshots.contains(k) {
        return Ok(None);
    }
    let keys_v = lower_expr(ctx, object)?;
    let i = if let Some(i32_slot) = ctx.i32_counter_slots.get(idx_id).cloned() {
        let n = ctx.block().load(crate::types::I32, &i32_slot);
        ctx.block().sext(crate::types::I32, &n, I64)
    } else {
        let d = lower_expr(ctx, index)?;
        ctx.block().fptosi(DOUBLE, &d, I64)
    };
    // DYNP2 R3: plus the loop's key offset (nonzero only for in-place keys of
    // an attributed list, which keeps words before its elements).
    let i = match ctx.for_in.key_offs.get(k).cloned() {
        Some(off_slot) => {
            let off = ctx.block().load(I64, &off_slot);
            ctx.block().add(I64, &i, &off)
        }
        None => i,
    };
    let arr = crate::expr::helpers::unbox_to_i64(ctx.block(), &keys_v);
    let arr_p = ctx.block().inttoptr(I64, &arr);
    let elems = ctx.block().gep(
        I8,
        &arr_p,
        &[(
            I64,
            &crate::target_layout::ARRAY_HEADER_SIZE_BYTES.to_string(),
        )],
    );
    let p = ctx.block().gep(DOUBLE, &elems, &[(I64, &i)]);
    Ok(Some(ctx.block().load(DOUBLE, &p)))
}
