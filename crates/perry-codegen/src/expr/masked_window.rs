//! Masked-window array-read lowering for the dense packed-f64 range loop.
//!
//! The dense range guard (`js_typed_feedback_packed_f64_range_loop_guard_dense`
//! / `_dense_i32`, see `stmt/loops.rs`) validates a whole static index window
//! `[min_idx, max_idx_exclusive)` of a plain raw-f64 numeric array at loop
//! entry — hole-free, so in-window reads need no guard call, no hole check,
//! and no side exit. The helpers here consult the per-scope
//! [`MaskedWindowArrayFact`]s that guard establishes and emit the bare
//! in-window element loads (`S[x & 1023]`, `S[256 + ((x >>> 16) & 0xff)]` —
//! the bcryptjs Blowfish S-box shapes).

use crate::expr::record_value::FactsRecord;
use anyhow::Result;
use perry_hir::Expr;

use crate::native_value::{
    BoundsState, BufferAccessMode, LoweredValue, NativeFactUse, NativeRep, SemanticKind,
};
use crate::types::{DOUBLE, I32, I64};

use super::{
    FnCtx, MaskedWindowArrayFact, MaskedWindowElem, array_kind_fact, lower_expr, lower_expr_as_i32,
    raw_f64_layout_fact,
};

/// Look up an active masked-window fact for `(arr, index-expr)`: the index's
/// static value window (`collectors::static_index_window` — the same function
/// the range-loop matcher used, so match-time and lowering-time agree) must
/// sit inside a window the dense range guard validated for this array in the
/// current fast-loop scope.
pub(crate) fn masked_window_fact_for_index(
    ctx: &FnCtx<'_>,
    arr_id: u32,
    index: &Expr,
) -> Option<MaskedWindowArrayFact> {
    let (lo, hi) = crate::collectors::static_index_window(index)?;
    ctx.receiver_descriptors
        .masked_window_array_facts()
        .rev()
        .find(|fact| {
            fact.array_local_id == arr_id && lo >= fact.min_idx && hi < fact.max_idx_exclusive
        })
        .cloned()
}

/// Emit the raw in-window f64 element load of the plain-array tiers:
/// `header + 8 + idx * 8` on the pointer-masked array handle.
fn emit_raw_window_load(
    ctx: &mut FnCtx<'_>,
    arr_id: Option<u32>,
    arr_box: &str,
    idx_i32: &str,
    elements_slot: Option<&str>,
) -> String {
    let elements_addr = match elements_slot {
        Some(slot) => ctx.block().load(I64, slot),
        None => {
            let arr_handle = super::receiver_descriptor_handle_i64(ctx, arr_id, arr_box);
            ctx.block().array_elements_addr(&arr_handle)
        }
    };
    let blk = ctx.block();
    let idx_i64 = blk.zext(I32, idx_i32, I64);
    let byte_offset = blk.shl(I64, &idx_i64, "3");
    let element_addr = blk.add(I64, &elements_addr, &byte_offset);
    let element_ptr = blk.inttoptr(I64, &element_addr);
    blk.load(DOUBLE, &element_ptr)
}

/// Emit the raw in-window typed-array element load of the TA tiers:
/// `data_ptr + idx << shift`, where `data_ptr` is the element-0 address the
/// preheader probe hoisted (stable — the fast copy is call-free).
fn emit_ta_window_load(
    ctx: &mut FnCtx<'_>,
    data_ptr: &str,
    idx_i32: &str,
    shift: &str,
    elem_ty: crate::types::LlvmType,
) -> String {
    let blk = ctx.block();
    let idx_i64 = blk.zext(I32, idx_i32, I64);
    let byte_offset = blk.shl(I64, &idx_i64, shift);
    let element_addr = blk.add(I64, data_ptr, &byte_offset);
    let element_ptr = blk.inttoptr(I64, &element_addr);
    blk.load(elem_ty, &element_ptr)
}

/// Emit the in-window element load for `fact`, materialized as a DOUBLE
/// (number semantics): plain raw-f64 and Float64Array slots load directly;
/// Int32Array loads sign-extend (`sitofp`), Uint32Array loads are UNSIGNED
/// (`uitofp` — elements may exceed `i32::MAX`).
fn emit_window_load_f64(
    ctx: &mut FnCtx<'_>,
    arr_box: &str,
    idx_i32: &str,
    fact: &MaskedWindowArrayFact,
) -> String {
    match &fact.elem {
        MaskedWindowElem::PlainF64 => emit_raw_window_load(
            ctx,
            Some(fact.array_local_id),
            arr_box,
            idx_i32,
            fact.elements_slot.as_deref(),
        ),
        MaskedWindowElem::TaI32 { data_ptr } => {
            let data_ptr = data_ptr.clone();
            let raw = emit_ta_window_load(ctx, &data_ptr, idx_i32, "2", I32);
            ctx.block().sitofp(I32, &raw, DOUBLE)
        }
        MaskedWindowElem::TaU32 { data_ptr } => {
            let data_ptr = data_ptr.clone();
            let raw = emit_ta_window_load(ctx, &data_ptr, idx_i32, "2", I32);
            ctx.block().uitofp(I32, &raw, DOUBLE)
        }
        MaskedWindowElem::TaF64 { data_ptr } => {
            let data_ptr = data_ptr.clone();
            let lane = emit_ta_window_load(ctx, &data_ptr, idx_i32, "3", DOUBLE);
            // #10779: unlike `PlainF64` above — a JS `Array<number>` raw-f64
            // slot, canonical by the store-side invariant
            // (`js_array_numeric_value_to_raw_f64`) — this lane is
            // ArrayBuffer-backed and holds whatever bytes the program wrote
            // through any view of the buffer. Canonicalise it.
            crate::expr::nanbox_inline::canonicalize_lane_f64(ctx.block(), &lane)
        }
    }
}

/// Storage-layout audit facts + note for `fact`'s tier.
fn window_layout_facts(fact: &MaskedWindowArrayFact, arr_id: u32) -> (Vec<NativeFactUse>, String) {
    match &fact.elem {
        MaskedWindowElem::PlainF64 => (
            vec![raw_f64_layout_fact(
                Some(arr_id),
                "consumed",
                &fact.guard_id,
                None,
            )],
            "storage_layout=raw_f64_numeric_slots".to_string(),
        ),
        MaskedWindowElem::TaI32 { .. } => (
            vec![array_kind_fact(
                Some(arr_id),
                "consumed",
                &fact.guard_id,
                None,
            )],
            "storage_layout=typed_array_i32_slots".to_string(),
        ),
        MaskedWindowElem::TaU32 { .. } => (
            vec![array_kind_fact(
                Some(arr_id),
                "consumed",
                &fact.guard_id,
                None,
            )],
            "storage_layout=typed_array_u32_slots".to_string(),
        ),
        MaskedWindowElem::TaF64 { .. } => (
            vec![array_kind_fact(
                Some(arr_id),
                "consumed",
                &fact.guard_id,
                None,
            )],
            "storage_layout=typed_array_f64_slots".to_string(),
        ),
    }
}

/// Emit the in-window element load for a masked-window fact: the entry guard
/// already proved a numeric array with every slot in
/// `[min_idx, max_idx_exclusive)` an in-bounds number (no holes), so the load
/// is a bare width-correct read — no guard call, no hole check, no side exit.
pub(crate) fn lower_masked_window_index_get(
    ctx: &mut FnCtx<'_>,
    arr_id: u32,
    arr_box: &str,
    idx_i32: &str,
    fact: &MaskedWindowArrayFact,
) -> String {
    // #7640 section E audit: `static_index_window` alone admits collecting
    // operands such as `(+key) & 7`. The loop and region matchers pair their
    // structural walk with `masked_window_indices_are_non_collecting`, so a
    // fact reaching this helper has a non-collecting index and may consume the
    // tier's hoisted typed-array pointer directly.
    let value = emit_window_load_f64(ctx, arr_box, idx_i32, fact);
    let lowered = LoweredValue {
        semantic: SemanticKind::JsNumber,
        rep: NativeRep::F64,
        llvm_ty: DOUBLE,
        value: value.clone(),
    };
    let (layout_facts, layout_note) = window_layout_facts(fact, arr_id);
    ctx.record_lowered_value_with_access_mode_and_facts(
        "NumericArrayIndexGet",
        Some(arr_id),
        "packed_f64_masked_window_load",
        &lowered,
        FactsRecord {
            bounds_state: Some(BoundsState::Guarded {
                guard_id: fact.guard_id.clone(),
            }),
            alias_state: None,
            access_mode: Some(BufferAccessMode::CheckedNative),
            materialization_reason: None,
            scalar_conversion: None,
            buffer_access: None,
            extra_consumed_facts: layout_facts,
            extra_rejected_facts: Vec::new(),
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec![
                "index_range=static_window_guarded".to_string(),
                "length_range=guarded_i32".to_string(),
                layout_note,
            ],
        },
    );
    value
}

/// Look up an active masked-window fact that admits STORES for
/// `(arr, index-expr)`: same window containment as
/// [`masked_window_fact_for_index`], but only facts from a store-admitting
/// dense scope qualify, and only the plain raw-f64 tier (the TA tiers'
/// hoisted pointers serve reads only; the i32 tier's all-slots-i32 proof
/// would not survive a double store).
pub(crate) fn masked_window_store_fact_for_index(
    ctx: &FnCtx<'_>,
    arr_id: u32,
    index: &Expr,
) -> Option<MaskedWindowArrayFact> {
    let fact = masked_window_fact_for_index(ctx, arr_id, index)?;
    if !fact.allows_stores || !matches!(fact.elem, MaskedWindowElem::PlainF64) {
        return None;
    }
    Some(fact)
}

/// True when lowering `expr` provably materializes a genuine (unboxed)
/// double — never a NaN-boxed value — so a raw in-window `store double` of it
/// cannot corrupt a dense raw-f64 window and needs no per-store value check:
///
/// * number/integer literals lower to constant doubles;
/// * a local with a shared i32 shadow slot (a versioned-loop counter) reads
///   as `sitofp i32 -> double`;
/// * an in-window masked load reads a slot the dense guard proved holds a
///   raw-f64 number (and TA-tier loads materialize via `sitofp`/`uitofp` /
///   raw f64 loads).
///
/// Float arithmetic (`+ - * /`, unary negation) over these operands is also
/// admitted: both sides being genuine doubles pins the numeric lowering to a
/// bare float instruction (the boxed-`+`-helper hazard needs a non-numeric
/// operand, and every admitted operand is numeric by construction), and the
/// pinning test asserts the fast clone stays call-free so a lowering change
/// that broke this would go red, not silent. `%` and `**` stay excluded —
/// they can lower through runtime helpers.
///
/// Closed under IEEE semantics: a raw-f64 slot never holds a payload-NaN in
/// the box tag range (that is the raw-f64 invariant canonicalization exists
/// to maintain), none of these shapes fabricates one, and a float op over
/// canonical operands produces the default quiet NaN (0x7FF8...), which is a
/// genuine double.
pub(crate) fn masked_store_rhs_is_genuine_f64(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
    match expr {
        Expr::Number(_) | Expr::Integer(_) => true,
        Expr::LocalGet(id) => ctx.i32_counter_slots.contains_key(id),
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            match object.as_ref() {
                Expr::LocalGet(arr_id) => {
                    masked_window_fact_for_index(ctx, *arr_id, index.as_ref()).is_some()
                        || counter_read_is_genuine_f64(ctx, *arr_id, index.as_ref())
                }
                _ => false,
            }
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            matches!(
                op,
                perry_hir::BinaryOp::Add
                    | perry_hir::BinaryOp::Sub
                    | perry_hir::BinaryOp::Mul
                    | perry_hir::BinaryOp::Div
            ) && masked_store_rhs_is_genuine_f64(ctx, left)
                && masked_store_rhs_is_genuine_f64(ctx, right)
        }
        Expr::Unary {
            op: perry_hir::UnaryOp::Neg,
            operand,
        } => masked_store_rhs_is_genuine_f64(ctx, operand),
        _ => false,
    }
}

/// #10718: a counter-offset read (`a[i]`, `a[i ± c]`) served by an active
/// raw-f64 `PackedF64LoopFact` materializes a genuine double. Every lowering
/// of such a read either loads a slot the entry guard proved holds a raw-f64
/// number (canonical by the store-side invariant) or leaves the iteration
/// first: the hole-tolerant range copy hole-checks and side-exits, and an
/// offset the length-bound guard does not cover bounds-checks and
/// side-exits — both BEFORE the value exists. Affine (receiver-only) facts
/// and the i32/u32 kinds are excluded; they are not this argument.
fn counter_read_is_genuine_f64(ctx: &FnCtx<'_>, arr_id: u32, index: &Expr) -> bool {
    crate::expr::index_get::packed_f64_loop_offset_read(ctx, arr_id, index).is_some_and(
        |(fact, idx_id, _, _)| {
            matches!(fact.array_kind, crate::expr::PackedNumericLoopKind::F64)
                && !fact.affine_indices
                && ctx.i32_counter_slots.contains_key(&idx_id)
        },
    )
}

/// Emit the in-window element STORE for a store-admitting fact: the dense
/// entry guard proved a plain, integrity-clean raw-f64 numeric array with the
/// whole static window in bounds and hole-free, and the caller proved the
/// value is a genuine double — so this is a bare `store double`, no guard
/// call, no value check, no side exit. A number carries no heap edge, so no
/// write barrier and no layout note; the array pointer is re-derived from the
/// receiver box per store (root-slot reload), exactly like the plain-tier
/// loads, so a loop-poll GC move cannot strand it.
pub(crate) fn lower_masked_window_index_set(
    ctx: &mut FnCtx<'_>,
    arr_id: u32,
    arr_box: &str,
    idx_i32: &str,
    val_double: &str,
    fact: &MaskedWindowArrayFact,
) {
    {
        let arr_handle = super::receiver_descriptor_handle_i64(ctx, Some(arr_id), arr_box);
        let blk = ctx.block();
        let idx_i64 = blk.zext(I32, idx_i32, I64);
        let byte_offset = blk.shl(I64, &idx_i64, "3");
        let elements_addr = blk.array_elements_addr(&arr_handle);
        let element_addr = blk.add(I64, &elements_addr, &byte_offset);
        let element_ptr = blk.inttoptr(I64, &element_addr);
        // GC_STORE_AUDIT(POINTER_FREE): masked-window dense store — the
        // matcher/lowering proved `val_double` is a genuine (unboxed) double,
        // never a heap pointer, so the slot carries no edge.
        blk.store(DOUBLE, val_double, &element_ptr);
    }
    let stored = LoweredValue {
        semantic: SemanticKind::JsNumber,
        rep: NativeRep::F64,
        llvm_ty: DOUBLE,
        value: val_double.to_string(),
    };
    ctx.record_lowered_value_with_access_mode_and_facts(
        "MaskedWindowStore",
        Some(arr_id),
        "packed_f64_masked_window_store",
        &stored,
        FactsRecord {
            bounds_state: Some(BoundsState::Guarded {
                guard_id: fact.guard_id.clone(),
            }),
            alias_state: None,
            access_mode: Some(BufferAccessMode::CheckedNative),
            materialization_reason: None,
            scalar_conversion: None,
            buffer_access: None,
            extra_consumed_facts: vec![raw_f64_layout_fact(
                Some(arr_id),
                "consumed",
                &fact.guard_id,
                None,
            )],
            extra_rejected_facts: Vec::new(),
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec![
                "index_range=static_window_guarded".to_string(),
                "rhs_numeric_guard=static_genuine_f64_proof".to_string(),
                "storage_layout=raw_f64_numeric_slots".to_string(),
            ],
        },
    );
}

/// True when `object[index]` matches an active i32-tier masked-window fact —
/// the dense-i32 range guard proved every window slot is an i32-representable
/// integer, so the load can produce a native `i32` with a bare exact `fptosi`.
pub(crate) fn masked_window_i32_load_is_provable(
    ctx: &FnCtx<'_>,
    object: &Expr,
    index: &Expr,
) -> bool {
    let Expr::LocalGet(arr_id) = object else {
        return false;
    };
    masked_window_fact_for_index(ctx, *arr_id, index).is_some_and(|fact| fact.values_i32)
}

/// i32-tier masked-window load. Plain tier: raw in-window f64 element load +
/// bare `fptosi` (exact — the dense-i32 guard proved the value is an i32
/// integer). Int32Array tier: a direct `load i32` from the hoisted data
/// pointer — no float round-trip at all. Returns `None` when no i32-tier
/// fact covers the access (`values_i32` is never set for the Uint32Array /
/// Float64Array tiers, whose elements are not i32-representable).
pub(crate) fn lower_masked_window_index_get_i32(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
) -> Result<Option<String>> {
    let Expr::LocalGet(arr_id) = object else {
        return Ok(None);
    };
    let Some(fact) =
        masked_window_fact_for_index(ctx, *arr_id, index).filter(|fact| fact.values_i32)
    else {
        return Ok(None);
    };
    let arr_box = lower_expr(ctx, object)?;
    let idx_i32 = lower_expr_as_i32(ctx, index)?;
    let (value, materialization_note) = match &fact.elem {
        MaskedWindowElem::PlainF64 => {
            let raw_f64 = emit_raw_window_load(
                ctx,
                Some(fact.array_local_id),
                &arr_box,
                &idx_i32,
                fact.elements_slot.as_deref(),
            );
            (
                ctx.block().fptosi(DOUBLE, &raw_f64, I32),
                "integer_materialization=fptosi_guarded_dense_i32",
            )
        }
        MaskedWindowElem::TaI32 { data_ptr } => {
            let data_ptr = data_ptr.clone();
            (
                emit_ta_window_load(ctx, &data_ptr, &idx_i32, "2", I32),
                "integer_materialization=direct_i32_load_ta",
            )
        }
        MaskedWindowElem::TaU32 { .. } | MaskedWindowElem::TaF64 { .. } => {
            unreachable!("values_i32 fact with non-i32 element kind")
        }
    };
    let lowered = LoweredValue {
        semantic: SemanticKind::JsNumber,
        rep: NativeRep::I32,
        llvm_ty: I32,
        value: value.clone(),
    };
    let (layout_facts, layout_note) = window_layout_facts(&fact, *arr_id);
    ctx.record_lowered_value_with_access_mode_and_facts(
        "NumericArrayIndexGet",
        Some(*arr_id),
        "packed_f64_masked_window_load_i32",
        &lowered,
        FactsRecord {
            bounds_state: Some(BoundsState::Guarded {
                guard_id: fact.guard_id.clone(),
            }),
            alias_state: None,
            access_mode: Some(BufferAccessMode::CheckedNative),
            materialization_reason: None,
            scalar_conversion: None,
            buffer_access: None,
            extra_consumed_facts: layout_facts,
            extra_rejected_facts: Vec::new(),
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec![
                "index_range=static_window_guarded".to_string(),
                "length_range=guarded_i32".to_string(),
                layout_note,
                materialization_note.to_string(),
            ],
        },
    );
    Ok(Some(value))
}
