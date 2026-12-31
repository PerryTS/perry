//! IndexSet (arr[i] = v).
//!
//! Split out of `expr/mod.rs` to keep that file under the 2000-line cap; called from
//! `lower_expr`'s outer dispatch.
//!
//! # Rooting (Layer 1, slice 4)
//!
//! Migrated onto [`crate::rooting`]; this module names no `expr::temp_root`
//! symbol. Every arm is the same window — `o[k] = v` evaluates the reference
//! before the value (spec order), so the receiver, and on the dynamic arms the
//! key too, sit in SSA registers while arbitrary user code runs.
//!
//! Each arm is one call to [`crate::rooting::with_operands_rooted`] over
//! `[object, index, value]` (the value is lowered by `lower_expr`) or to
//! [`crate::rooting::with_operands_rooted_across`] over `[object]` / `[object,
//! index]` with `[index, value]` as the window (the value is lowered by
//! `lower_value_for_dynamic_index_set`, which the operand list cannot produce).
//! The point of the operand-list form is that it *derives* the per-operand
//! window rather than restating it: #7201's disjunction — the receiver is live
//! across BOTH the key and the value — falls out of the list order instead of
//! being a hand-written `recv_collects`, which is easy to get wrong (#7638, #7639).

use crate::expr::index::IndexSetMode;
use crate::expr::index_set_guarded::InboundsStoreMode;
use crate::expr::index_set_packed_loop::PackedStoreMode;
use crate::expr::record_value::AccessRecord;
use crate::expr::record_value::FactsRecord;
use crate::expr::record_value::ValueRecord;
use anyhow::Result;
use perry_hir::{BinaryOp, Expr};

use crate::nanbox::{POINTER_MASK_I64, double_literal};
use crate::native_value::{
    BoundsState, BufferAccessMode, ExpectedNativeRep, LoweredValue, MaterializationReason,
    NativeRep, SemanticKind,
};
use crate::rooting;
use crate::type_analysis::{
    is_array_expr, is_claimed_string_key, is_numeric_expr, is_string_expr, receiver_class_name,
};
use crate::types::{DOUBLE, I32, I64};

use super::index_get::load_packed_loop_index_i32;
pub(super) use super::index_get::packed_f64_loop_fact;
use super::index_set_head::{emit_local_box_writeback, may_assign, store_into_assignable};
use super::index_set_packed_loop::lower_packed_numeric_loop_index_set;
use super::index_set_typed_array::lower_inline_dyn_typed_array_set;
use super::{
    BufferAccessSpec, FnCtx, PackedF64LoopFact, PackedNumericLoopKind, TypedFeedbackContract,
    TypedFeedbackKind, array_store_needs_layout_note, array_store_needs_write_barrier,
    attach_buffer_view_pointer_state_for_expr, buffer_access_materialization_reason,
    emit_root_nanbox_store_on_block, emit_typed_feedback_register_site,
    expr_has_numeric_pointer_free_array_layout, int_range_expr, lower_buffer_store, lower_expr,
    lower_expr_native, lower_index_set_fast, lower_typed_array_store, materialize_js_value,
    nanbox_pointer_inline, raw_f64_layout_fact, unbox_str_handle, unbox_to_i64,
};

pub(super) fn canonicalize_raw_f64_numeric_store_value(
    blk: &mut crate::block::LlBlock,
    value_double: &str,
) -> String {
    blk.call(
        DOUBLE,
        "js_array_numeric_value_to_raw_f64",
        &[(DOUBLE, value_double)],
    )
}

fn lower_value_for_optional_barrier(
    ctx: &mut FnCtx<'_>,
    value: &Expr,
    write_barrier_needed: bool,
) -> Result<(String, Option<String>)> {
    if !write_barrier_needed {
        let value_double = lower_expr(ctx, value)?;
        let lowered_js = LoweredValue::js_value(value_double.clone());
        ctx.record_lowered_value_with_access_mode(
            "WriteBarrierElided",
            None,
            "write_barrier.elided_non_pointer_child",
            &lowered_js,
            AccessRecord {
                bounds_state: None,
                alias_state: None,
                access_mode: None,
                materialization_reason: None,
                emitted_inbounds: false,
                emitted_noalias: false,
                notes: vec!["reason=statically_non_pointer_child".to_string()],
            },
        );
        return Ok((value_double, None));
    }
    let value_bits = lower_expr_native(ctx, value, ExpectedNativeRep::JsValueBits)?.value;
    let value_double = ctx.block().bitcast_i64_to_double(&value_bits);
    Ok((value_double, Some(value_bits)))
}

fn lower_value_for_dynamic_index_set(
    ctx: &mut FnCtx<'_>,
    value: &Expr,
    consumer: &str,
    boxed_at: &str,
) -> Result<(String, String)> {
    let lowered = lower_expr_native(ctx, value, ExpectedNativeRep::JsValueBits)?;
    let value_bits = lowered.value.clone();
    let value_double = ctx.block().bitcast_i64_to_double(&value_bits);
    ctx.record_lowered_value(
        "IndexSet",
        None,
        consumer,
        &lowered,
        ValueRecord {
            bounds_state: None,
            alias_state: None,
            materialization_reason: None,
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec![format!("boxed_at={boxed_at}")],
        },
    );
    Ok((value_double, value_bits))
}

/// #7494: `static_type_of`, not `receiver_class_name` — see the sibling in
/// `index_get.rs` for the full rationale. In short: every tier this predicate
/// gates is either tracked by a buffer-view descriptor (which reassignment
/// already invalidates on its own) or a genuinely dynamic runtime call that
/// re-validates the object's actual GC kind, so `receiver_class_name`'s
/// blanket "reassigned local → unknown" answer only broke the dynamic-
/// fallback arm's own documented promise ("aliases, reassigned locals, and
/// unknown bounds stay on the runtime helper") by never letting execution
/// reach it — sending a reassigned typed array's `arr[i] = v` on to
/// `is_array_expr`'s PLAIN-array element layout (byte 8) against a real
/// typed-array object (data at byte 16): a type-confused write, not a missed
/// optimization.
pub(super) fn is_width_tracked_typed_array_receiver(ctx: &FnCtx<'_>, object: &Expr) -> bool {
    if matches!(object, Expr::LocalGet(id) if ctx.receiver_descriptors.contains_buffer_view(id)) {
        return true;
    }
    let ty = match object {
        Expr::LocalGet(id) => ctx.local_type_hint(id).cloned(),
        _ => crate::type_analysis::static_type_of(ctx, object),
    };
    matches!(
        ty,
        Some(perry_hir::types::Type::Named(name)) if matches!(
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

/// A statically `BigInt64Array` / `BigUint64Array` receiver. The width-tracked
/// predicate above leaves these out (their elements are BigInts, not numbers),
/// but they are still %TypedArray% objects, never plain `Array`s, so a
/// computed store must reach the typed-array setter, not the array one.
fn is_bigint_typed_array_receiver(ctx: &FnCtx<'_>, object: &Expr) -> bool {
    let ty = match object {
        Expr::LocalGet(id) => ctx.local_type_hint(id).cloned(),
        _ => crate::type_analysis::static_type_of(ctx, object),
    };
    matches!(
        ty,
        Some(perry_hir::types::Type::Named(name))
            if matches!(name.as_str(), "BigInt64Array" | "BigUint64Array")
    )
}

pub(super) fn is_uint8array_receiver(ctx: &FnCtx<'_>, object: &Expr) -> bool {
    matches!(
        receiver_class_name(ctx, object).as_deref(),
        Some("Uint8Array")
    )
}

fn numeric_index_has_integer_array_index_proof(ctx: &FnCtx<'_>, index: &Expr) -> bool {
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
            ctx.integer_locals.contains(id)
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

fn bitand_has_nonnegative_i32_mask(left: &Expr, right: &Expr) -> bool {
    fn mask(expr: &Expr) -> Option<i64> {
        match expr {
            Expr::Integer(i) => Some(*i),
            Expr::Number(n) if n.is_finite() && n.fract() == 0.0 => Some(*n as i64),
            _ => None,
        }
    }
    mask(left)
        .or_else(|| mask(right))
        .is_some_and(|mask| (0..=i32::MAX as i64).contains(&mask))
}

/// #6011: fact lookup for `(arr, index-expr)` where the index may be
/// `i` or `i ± c`. Non-zero offsets only match hole-tolerant (range-guarded)
/// facts — see the twin helper in `index_get.rs`.
fn packed_f64_loop_fact_for_index(
    ctx: &FnCtx<'_>,
    arr_id: u32,
    index: &Expr,
) -> Option<(PackedF64LoopFact, u32, i32)> {
    let (idx_id, offset) = super::packed_f64_loop_index_parts(index)?;
    let fact = packed_f64_loop_fact(ctx, arr_id, idx_id)?;
    // A dense range guard validated the whole constant-offset window too
    // (`window_validated` without `allow_holes`), so its offsets are proven
    // exactly like the hole-tolerant guard's (#10718). Only the length-bound
    // guard of the versioned matcher leaves an offset store unproven; an
    // affine fact proves the receiver only.
    if offset != 0 && !fact.allow_holes && (!fact.window_validated || fact.affine_indices) {
        return None;
    }
    Some((fact, idx_id, offset))
}

fn numeric_index_has_loop_array_index_proof(ctx: &FnCtx<'_>, object: &Expr, index: &Expr) -> bool {
    let Expr::LocalGet(arr_id) = object else {
        return false;
    };
    let Some((idx_id, offset)) = super::packed_f64_loop_index_parts(index) else {
        return false;
    };
    if !ctx.i32_counter_slots.contains_key(&idx_id) {
        return false;
    }
    if packed_f64_loop_fact_for_index(ctx, *arr_id, index).is_some() {
        return true;
    }
    offset == 0 && ctx.receiver_descriptors.has_bounded_index(*arr_id, idx_id)
}

fn numeric_index_needs_runtime_key(ctx: &FnCtx<'_>, object: &Expr, index: &Expr) -> bool {
    // The inline array fast paths take an i32 index, so the conversion is only
    // sound after proving JS array-index semantics. A dynamic numeric value like
    // `let k = 1.5; arr[k] = v` must reach the runtime key helper and write the
    // property "1.5" instead of truncating to element 1 before a guard can see it.
    is_numeric_expr(ctx, index)
        && !numeric_index_has_integer_array_index_proof(ctx, index)
        && !numeric_index_has_loop_array_index_proof(ctx, object, index)
}

/// Whether a value is worth routing through the numeric-array store guard.
///
/// A source type is only a candidate here: both guarded store tiers validate
/// the live JSValue before a raw-f64 store and retain the boxed fallback.  It
/// must never be reused to elide layout notes or write barriers.
fn guarded_numeric_array_store_candidate(ctx: &FnCtx<'_>, value: &Expr) -> bool {
    crate::codegen::typed_arg_is_guard_candidate(ctx, crate::codegen::TypedParamRep::F64, value)
}

fn typed_array_index_needs_runtime_key(ctx: &FnCtx<'_>, object: &Expr, index: &Expr) -> bool {
    !numeric_index_has_integer_array_index_proof(ctx, index)
        && !numeric_index_has_loop_array_index_proof(ctx, object, index)
}

/// How the store is named and what is known of it.
pub(crate) struct RuntimeKeyStore<'a> {
    pub(crate) source_label: &'a str,
    /// #9394: the assignment's own `Throw` flag, carried to the runtime helper
    /// so a rejected element write is a TypeError only in strict code.
    pub(crate) assignment_strict: bool,
    /// Key signs: what the facts prove of this store's key (`index_key::
    /// store_key_fact`).
    pub(crate) key: Option<super::index_key::KeyFact>,
    /// The receiver's rep when the rep-keyed store takes the site
    /// (`index_set_rep::fact`).
    pub(crate) rep: Option<super::index_get::proven_array::RepRead>,
}

/// The rep-keyed store's value proof (`index_set_rep::emit`): native fp
/// arithmetic, or a value the facts prove a Number, is a plain double.
fn rep_value_is_plain(ctx: &FnCtx<'_>, value: &Expr) -> bool {
    crate::type_analysis::expr_produces_canonical_raw_f64(ctx, value)
        || super::facts_canonical::of(ctx, value) == Some(super::facts_canonical::Num::Number)
}

fn lower_array_index_set_via_runtime_key(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    value: &Expr,
    RuntimeKeyStore {
        source_label,
        assignment_strict,
        key,
        rep,
    }: RuntimeKeyStore<'_>,
) -> Result<String> {
    let layout_note_needed = array_store_needs_layout_note(ctx, object, value);
    let may_assign = matches!(object, Expr::LocalGet(id) if may_assign(ctx, *id, &[index, value]));
    // A value the facts prove a Number (`a[j] ?? 0` over an Array of
    // Numbers whose static type says nothing) selects the guarded store's
    // number-over-number arm as a statically numeric one does: the arm
    // tests the value itself, so this is a choice of code, not a proof.
    let value_is_numeric = is_numeric_expr(ctx, value)
        || super::facts_canonical::of(ctx, value) == Some(super::facts_canonical::Num::Number);
    let value_plain = rep.is_some() && rep_value_is_plain(ctx, value);
    // #7341, same hazard as the packed path: the receiver is live across both
    // `index` and `value` lowering, and an allocating RHS is a collection
    // point. Without this the store writes through a pre-evacuation address.
    //
    // `across` rather than the plain operand form: the value is lowered by
    // `lower_value_for_dynamic_index_set`, a native-rep lowering the operand
    // list cannot produce. Passing `[index, value]` as the window keeps its
    // extent answered by `operand_protection` — the #7201 disjunction — rather
    // than by a `recv_collects` flag this function re-derives.
    rooting::with_operands_rooted_across(
        ctx,
        &[object],
        &[index, value],
        |ctx| {
            // A key the range proofs bound to int32 is lowered as that i32
            // (`int32_key`): the guarded store takes it as a native key.
            let idx_double = if super::int32_key::proven(ctx, index) {
                super::int32_key::lower(ctx, index)?
            } else {
                lower_expr(ctx, index)?
            };
            let value_needs_barrier = array_store_needs_write_barrier(ctx, value);
            let (val_double, _) = lower_value_for_dynamic_index_set(
                ctx,
                value,
                "index_set.array_runtime_key_value_bits",
                "array_runtime_key_set_helper_edge",
            )?;
            Ok((idx_double, value_needs_barrier, val_double))
        },
        |ctx, vals, (idx_double, value_needs_barrier, val_double)| {
            let arr_box = vals[0].clone();
            // The key is only statically NUMERIC: a fractional, negative,
            // non-finite or >i32 value names a property, not an element, so it
            // must reach the exact helper. Recognize a canonical element index
            // at runtime instead of sending every store out of line — the read
            // side does this (`aidx.canonical`, #7286). A rejected key
            // becomes index -1, which the guarded in-bounds store declines
            // onto the same helper arm, so the helper is emitted once.
            // N10: every arm of that store is behind `idx <u capacity`, and
            // every decline takes this one helper with the original key, so
            // a widened native index needs no sign test in front of it.
            // Key signs: a key the facts prove an int32 is that `i32` with
            // no normalizer; a negative one declines as above.
            let guard_idx_i32 = match key {
                Some(fact) => super::index_key::exact_i32(ctx, &idx_double, fact),
                None => super::index_key::normalize_unsigned(ctx, &idx_double, Some(index)),
            };
            let exact = |ctx: &mut FnCtx<'_>| {
                emit_array_runtime_key_store(
                    ctx,
                    object,
                    may_assign,
                    LoweredKeyStore {
                        arr_box: &arr_box,
                        idx_double: &idx_double,
                        val_double: &val_double,
                        value_needs_barrier,
                    },
                    source_label,
                    assignment_strict,
                )
            };
            // The guarded inline store, the site's store without a rep; its
            // own misses take the exact store.
            let guarded = |ctx: &mut FnCtx<'_>| {
                super::index_set_guarded::emit_guarded_inbounds_array_store(
                    ctx,
                    &arr_box,
                    &guard_idx_i32,
                    &val_double,
                    "idxset.runtime_key",
                    InboundsStoreMode {
                        layout_note_needed,
                        write_barrier_needed: value_needs_barrier,
                        value_is_numeric,
                        append_grow: super::index_set_guarded::AppendGrow::for_receiver(
                            object, may_assign,
                        ),
                    },
                    exact,
                )
            };
            match rep {
                // A miss of the Boxed arm (an old element that is not a
                // singleton special, an F64-kind Array, a moved receiver)
                // takes the guarded store, which retires an old pointer
                // inline (`index_set_rep`, the Boxed arm).
                Some(read) if read.rep.elem == crate::codegen::FactsElemRep::Boxed => {
                    super::index_set_rep::emit(
                        ctx,
                        &arr_box,
                        &guard_idx_i32,
                        &val_double,
                        value_plain,
                        read,
                        guarded,
                    )
                }
                Some(read) => super::index_set_rep::emit(
                    ctx,
                    &arr_box,
                    &guard_idx_i32,
                    &val_double,
                    value_plain,
                    read,
                    exact,
                ),
                None => guarded(ctx),
            }
        },
    )
}

/// The stores a loop copy proved, in their order: the guard-free
/// `Ptr<NumArray>` store, the masked-window store and the packed-loop store.
/// Each is a bare store on proven storage (or takes its fact's side exit), so
/// they go before the rep-keyed store, whose cold arm is a runtime call: a copy
/// that kept that call would not be entered at all.
fn try_lower_loop_proven_array_store(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    value: &Expr,
) -> Result<Option<String>> {
    // Repsel Phase 4a.3: guard-free `Ptr<NumArray>` store — the
    // local proof (raw-f64-or-hole slots forever, length never
    // shrinks, binding never stale) + a per-site in-bounds proof
    // + a canonical-raw-f64 RHS lower `a[i] = v` to slot reload →
    // mask → gep → `store double`, with no guard tier, no bounds
    // arms, no barrier, no note, no length bump (in-bounds ⇒
    // length unchanged). Anything unproven falls to the guarded
    // tiers below, which maintain the same invariants.
    if let Some(value) =
        super::ptr_numarray_access::try_lower_num_array_guard_free_set(ctx, object, index, value)?
    {
        return Ok(Some(value));
    }
    // Masked-window dense store: the dense range guard proved
    // the whole static index window in bounds and hole-free on a
    // plain raw-f64 array at loop entry, the matcher admitted
    // this store's RHS as a provably genuine double, and the
    // fact's scope allows stores — so the store is a bare
    // in-window `store double`, no guard, no value check, no
    // barrier. Mirrors the masked-window read lane in
    // `index_get.rs`.
    if let Expr::LocalGet(arr_id) = object
        && let Some(fact) =
            super::masked_window::masked_window_store_fact_for_index(ctx, *arr_id, index)
        && super::masked_window::masked_store_rhs_is_genuine_f64(ctx, value)
    {
        let arr_box = lower_expr(ctx, object)?;
        let idx_i32 = super::lower_expr_as_i32(ctx, index)?;
        let val_double = lower_expr(ctx, value)?;
        super::masked_window::lower_masked_window_index_set(
            ctx,
            *arr_id,
            &arr_box,
            &idx_i32,
            &val_double,
            &fact,
        );
        return Ok(Some(val_double));
    }
    // The packed-loop store: the copy's entry guard proved the receiver; an
    // offset or hole-tolerant store takes the fact's side exit.
    if let Expr::LocalGet(arr_id) = object
        && let Some((fact, idx_id, offset)) = packed_f64_loop_fact_for_index(ctx, *arr_id, index)
    {
        // Packed-U32 typed-slot stores are not implemented; rather
        // than abort codegen, let U32 facts fall through to the
        // generic/bounded array-store path below (correct, just
        // not the packed fast path).
        // A dense range copy has no side exit to take: an
        // iteration must run entirely in one copy, because a
        // multi-statement body may already have stored. The
        // matcher admits a store there only with a statically
        // genuine RHS (`dense_masked_store_rhs_is_admissible`,
        // this predicate's match-time twin); a store that
        // reaches here without that proof is matcher/lowering
        // drift and must not get a side-exiting store.
        let dense_copy = !fact.allow_holes && fact.window_validated && !fact.affine_indices;
        let side_exit_forbidden_but_needed =
            dense_copy && !super::masked_window::masked_store_rhs_is_genuine_f64(ctx, value);
        debug_assert!(
            !side_exit_forbidden_but_needed,
            "dense range store without a genuine-f64 RHS proof"
        );
        if !matches!(fact.array_kind, PackedNumericLoopKind::U32)
            && !side_exit_forbidden_but_needed
            && let Some(i32_slot) = ctx.i32_counter_slots.get(&idx_id).cloned()
        {
            let idx_i32 = load_packed_loop_index_i32(ctx, &i32_slot, offset);
            return lower_packed_numeric_loop_index_set(
                ctx,
                *arr_id,
                &idx_i32,
                value,
                PackedStoreMode {
                    guard_id: &fact.guard_id,
                    side_exit_label: &fact.store_side_exit_label,
                    array_kind: fact.array_kind,
                    allow_holes: fact.allow_holes,
                },
            )
            .map(Some);
        }
    }
    Ok(None)
}

/// The lowered operands of the store.
#[derive(Clone, Copy)]
pub(crate) struct LoweredKeyStore<'a> {
    pub(crate) arr_box: &'a str,
    pub(crate) idx_double: &'a str,
    pub(crate) val_double: &'a str,
    pub(crate) value_needs_barrier: bool,
}

/// The exact store for a numeric key the inline tier declined: the helper
/// resolves `ToPropertyKey`, extends/reallocates, and returns the live head,
/// which is written back to the receiver's binding; with `may_assign`
/// (`index_set_head::may_assign`) only while that still holds the array.
///
/// #11335: the write-back goes through `emit_push_writeback`, the one storage
/// chain `push` / `unshift` already use. Storing the new head straight into
/// `ctx.locals[id]` is wrong for a BOXED local (a `var` captured by a closure, e.g. every
/// module-level `var` of a CommonJS module): that slot holds the box pointer, not the value,
/// so the grown array pointer would overwrite it and later reads would decode an array as a
/// box.
fn emit_array_runtime_key_store(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    may_assign: bool,
    LoweredKeyStore {
        arr_box,
        idx_double,
        val_double,
        value_needs_barrier,
    }: LoweredKeyStore<'_>,
    source_label: &str,
    assignment_strict: bool,
) -> Result<String> {
    let site_id = emit_typed_feedback_register_site(
        ctx,
        TypedFeedbackKind::ArrayElement,
        source_label,
        TypedFeedbackContract::array_set_index_or_string(),
    );
    let strict_flag = if assignment_strict { "1" } else { "0" };
    let store = |ctx: &mut FnCtx<'_>| {
        super::helpers::store_keeping_value(ctx, val_double, value_needs_barrier, |ctx| {
            ctx.block().call(
                DOUBLE,
                "js_typed_feedback_array_set_index_or_string",
                &[
                    (I64, &site_id),
                    (DOUBLE, arr_box),
                    (DOUBLE, idx_double),
                    (DOUBLE, val_double),
                    (I32, strict_flag),
                ],
            )
        })
    };
    if let (Expr::LocalGet(id), true) = (object, may_assign) {
        return Ok(store_into_assignable(ctx, *id, arr_box, store)?.1);
    }
    let (new_box, kept) = store(ctx);
    if let Expr::LocalGet(id) = object {
        emit_local_box_writeback(ctx, *id, &new_box)?;
    }
    Ok(kept)
}

/// #9459: the SLOPPY object-by-name tail for `Expr::IndexSet`.
///
/// #9459 / #9495: the terminal store for the two string-key object arms below,
/// in BOTH modes.
///
/// Those arms used to reach `js_typed_feedback_object_set_field_by_name` →
/// `js_object_set_field_by_name`: no `strict` parameter, so a rejected sloppy
/// write threw (#9459 -- #9426 had carried `assignment_strict` to the ARRAY
/// element lanes only), and an OWN-property store, so a strict write skipped
/// the prototype walk (#9495 -- an inherited setter never ran, an inherited
/// non-writable / getter-only property never threw, and an own property was
/// created where ES2024 SS10.1.9.2 creates none).
///
/// `Set(O, ToPropertyKey(k), V, Throw)` is `js_put_value_set(target, key, value,
/// receiver, strict)` — the same entry `o[k] = v` already reaches, because
/// `put_value_index_fast_path` keeps statically-known string keys off this file
/// entirely (`expr/proxy_reflect.rs`). Routing here makes the spellings agree.
///
/// The typed-feedback `PropertySet` site the arms carried moves with the store
/// (`property_set::emit_typed_feedback_property_set_observation`), keyed by the
/// same `operation` label each arm used.
///
/// Rooting is the #7639/#7201 window: receiver AND key are live across
/// `value`'s lowering, which is arbitrary user code and can drive an evacuating
/// minor. `target` and `receiver` are one evaluation of the base, so the single
/// lowered box fills both operand slots.
fn lower_object_index_set_put_value(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    value: &Expr,
    assignment_strict: bool,
    operation: &str,
) -> Result<String> {
    rooting::with_operands_rooted_across(
        ctx,
        &[object, index],
        &[value],
        |ctx| {
            lower_value_for_dynamic_index_set(
                ctx,
                value,
                "index_set.object_string_key_value_bits",
                "object_string_key_index_set_helper_edge",
            )
        },
        |ctx, vals, (val_double, _val_bits)| {
            let (obj_box, key_box) = (vals[0].clone(), vals[1].clone());
            let obj_bits = ctx.block().bitcast_double_to_i64(&obj_box);
            // `undefined[k] = 1` is a TypeError in BOTH modes -- `GetValue` on
            // the base runs before `PutValue` ever consults `Throw`.
            super::property_set::emit_nullish_write_guard(ctx, &obj_bits, "index", "iset.object");
            super::property_set::emit_typed_feedback_property_set_observation(
                ctx,
                operation,
                &obj_bits,
                // #7640 section D: the SSO-safe key unbox can allocate, and
                // `obj_bits` is the NaN-boxed receiver the group re-read --
                // no raw handle is derived from it before this.
                |ctx| unbox_str_handle(ctx.block(), &key_box),
            );
            super::builtin_write_guard::check(ctx, index, &obj_box, &key_box, Some(&val_double));
            let strict_flag = if assignment_strict { "1" } else { "0" };
            // The value the runtime kept across an inherited setter.
            Ok(ctx.block().call(
                DOUBLE,
                "js_put_value_set",
                &[
                    (DOUBLE, &obj_box),
                    (DOUBLE, &key_box),
                    (DOUBLE, &val_double),
                    (DOUBLE, &obj_box),
                    (I32, strict_flag),
                ],
            ))
        },
    )
}

pub(crate) fn lower(
    ctx: &mut FnCtx<'_>,
    expr: &Expr,
    value_discarded: bool,
    assignment_strict: bool,
) -> Result<String> {
    super::proto_key_guard::guarded(ctx, expr, |ctx| {
        lower_unguarded(ctx, expr, value_discarded, assignment_strict)
    })
}

fn lower_unguarded(
    ctx: &mut FnCtx<'_>,
    expr: &Expr,
    // #7590: THIS expression's value is discarded (not merely the statement's).
    value_discarded: bool,
    // `PutValueSet` may route a strict module-level reference through this
    // fast path even though the synthetic module-init function is non-strict.
    assignment_strict: bool,
) -> Result<String> {
    let _fallback = crate::fallback_diag::enter_expr(ctx, expr);
    let _consumed = crate::facts_consumed::enter(expr, &ctx.func.name);
    crate::verify_facts::dead_site(ctx, expr);
    match expr {
        Expr::IndexSet {
            object,
            index,
            value,
            element_offset,
            ..
        } => {
            if let Some(floor) = super::rest_elems::write_floor(ctx, expr) {
                return super::rest_elems::lower_write(ctx, object, index, value, floor);
            }
            if let Some(result) = crate::layout_desc::function_families::lower_symbol_store(
                ctx,
                object,
                index,
                value,
                assignment_strict,
            )? {
                return Ok(result);
            }
            if let Some(result) = crate::try_lower!(
                ctx,
                super::array_append::try_lower(ctx, object, index, value, assignment_strict)
            )? {
                return Ok(result);
            }
            // Step 4b / #10741: a planned-bare element store inside a loop
            // region (a dense raw-f64 array, the index and value proven).

            if let Some(result) = super::typed_array_rmw::try_lower_kind(
                ctx,
                object,
                index,
                value,
                *element_offset,
                assignment_strict,
            )? {
                if value_discarded {
                    return Ok(double_literal(0.0));
                }
                return Ok(result);
            }
            if let Some(result) = super::typed_array_rmw::try_lower_guarded_uint32_add(
                ctx,
                object,
                index,
                value,
                assignment_strict,
            )? {
                if value_discarded {
                    return Ok(double_literal(0.0));
                }
                return Ok(result);
            }
            // A field declared as a typed array (expr/typed_element.rs).
            if let Some(result) = super::typed_element::try_lower_store(
                ctx,
                object,
                index,
                value,
                *element_offset,
                assignment_strict,
                value_discarded,
            )? {
                if value_discarded {
                    return Ok(double_literal(0.0));
                }
                return Ok(result);
            }
            // Issue #611: `globalThis[<key>] = value` writes to the
            // persistent global-this singleton (see the matching IndexGet
            // arm above for context).
            if matches!(object.as_ref(), Expr::GlobalGet(_))
                && is_string_expr(ctx, index)
                && !is_claimed_string_key(ctx, index)
            {
                let global_box = ctx.block().call(DOUBLE, "js_get_global_this", &[]);
                // #7640 section A: `key_box` is a heap string by construction
                // on this arm (`is_string_expr`) and `global_box` a copy of
                // the (registered-root-backed, but movable) globalThis
                // singleton — both were held as bare registers across
                // `value`'s lowering, which is arbitrary user code and can
                // allocate. Root both in one group; `index`'s own window ends
                // at `value` (nothing else is lowered after it), so `value`
                // itself takes no slot.
                return rooting::with_rooted_group(ctx, 2, |ctx, group| {
                    let global_idx =
                        group.adopt_emitted(ctx, rooting::Repr::Boxed, &global_box, true);
                    let key_idx = group.lower(ctx, index, true)?;
                    let val_double = lower_expr(ctx, value)?;
                    let key_box = group.reread(ctx, key_idx)?;
                    let global_box = group.reread_emitted(ctx, global_idx);
                    super::builtin_write_guard::check(
                        ctx,
                        index,
                        &global_box,
                        &key_box,
                        Some(&val_double),
                    );
                    let (obj_handle, key_handle) = {
                        let blk = ctx.block();
                        // #7640 section D: key first — `unbox_str_handle` can
                        // allocate (SSO materialisation), and a raw receiver
                        // pointer taken above it is unrootable.
                        let key_handle = unbox_str_handle(blk, &key_box);
                        let obj_handle = unbox_to_i64(blk, &global_box);
                        (obj_handle, key_handle)
                    };
                    let site_id = emit_typed_feedback_register_site(
                        ctx,
                        TypedFeedbackKind::PropertySet,
                        "globalThis[index]",
                        TypedFeedbackContract::object_set_by_name(),
                    );
                    let (_, kept) = super::helpers::store_keeping_value(
                        ctx,
                        &val_double,
                        !value_discarded && array_store_needs_write_barrier(ctx, value),
                        |ctx| {
                            ctx.block().call_void(
                                "js_typed_feedback_object_set_field_by_name",
                                &[
                                    (I64, &site_id),
                                    (I64, &obj_handle),
                                    (I64, &key_handle),
                                    (DOUBLE, &val_double),
                                ],
                            );
                        },
                    );
                    Ok(kept)
                });
            }
            if is_width_tracked_typed_array_receiver(ctx, object) {
                // A non-numeric index (a Symbol, or a string property name) is
                // never an integer-indexed element. The width-tracked native
                // store coerces the index with `fptosi`, which truncates a
                // NaN-boxed Symbol to 0 and clobbers element 0 instead of
                // storing the symbol property (test262 TypedArray symbol-key
                // internals, #5735). Route such keys through the runtime
                // dispatcher, which triages symbol / string / numeric keys —
                // mirroring the symmetric IndexGet guard (index_get.rs). A
                // literal / loop-counter index stays `is_numeric_expr`, so every
                // proven element fast path below is preserved.
                if !is_numeric_expr(ctx, index) {
                    // A key that is a Number, BigInt or `undefined` on a
                    // storage-proven view: one run-time index test, then a
                    // bare store; a miss exits to the same runtime setter.
                    if let Some(stored) = super::try_lower_proven_view_guarded_store(
                        ctx,
                        object,
                        index,
                        value,
                        assignment_strict,
                    )? {
                        if value_discarded {
                            return Ok(double_literal(0.0));
                        }
                        return Ok(stored);
                    }
                    // #7640 section A: receiver AND key were both lowered
                    // before `value`, with no rooting decision at all. The
                    // typed-array object itself is old-arena/non-movable
                    // (CLAUDE.md's GC section), but the KEY is not — a
                    // non-numeric index here is a Symbol or string, and a
                    // `Symbol()`/computed-key expression can allocate the
                    // interned symbol, leaving a from-space key by the time
                    // `value`'s own (arbitrary, allocating) evaluation runs.
                    return rooting::with_operands_rooted(
                        ctx,
                        &[object, index, value],
                        |ctx, vals| {
                            // The guarded inline store the runtime-key arm below
                            // takes, instead of an unconditional
                            // `js_typed_array_index_set_dynamic` call. Its index
                            // guard is an ordered `fcmp`, so a NaN-boxed Symbol,
                            // string or `undefined` key always exits to
                            // `js_dyn_index_set_strict`, which triages symbol
                            // keys before any element store (#5735).
                            lower_inline_dyn_typed_array_set(
                                ctx,
                                &vals[0],
                                &vals[1],
                                &vals[2],
                                assignment_strict,
                                None,
                            )
                        },
                    );
                }
                if let Some(store) = lower_typed_array_store(ctx, object, index, value)? {
                    if value_discarded {
                        return Ok(double_literal(0.0));
                    }
                    return Ok(materialize_js_value(
                        ctx,
                        store.result,
                        MaterializationReason::FunctionAbi,
                    ));
                }
                // Phase 2: storage-proven view with a dynamic (bounds-unproven)
                // exact-i32 index — inline checked store (OOB = silent no-op),
                // no kind guard, no runtime call.
                if let Some(stored) = crate::try_lower!(
                    ctx,
                    super::try_lower_proven_view_checked_store(ctx, object, index, value)
                )? {
                    if value_discarded {
                        return Ok(double_literal(0.0));
                    }
                    return Ok(materialize_js_value(
                        ctx,
                        stored,
                        MaterializationReason::FunctionAbi,
                    ));
                }
                // The same view with an index of unproven shape or a value
                // that is not statically ToInt32-exact: run-time tests.
                if let Some(stored) = super::try_lower_proven_view_guarded_store(
                    ctx,
                    object,
                    index,
                    value,
                    assignment_strict,
                )? {
                    if value_discarded {
                        return Ok(double_literal(0.0));
                    }
                    return Ok(stored);
                }
                if typed_array_index_needs_runtime_key(ctx, object.as_ref(), index.as_ref()) {
                    return rooting::with_operands_rooted(
                        ctx,
                        &[object, index, value],
                        |ctx, vals| {
                            // Same guarded inline store an `any` receiver takes
                            // (#5525), instead of an unconditional
                            // `js_typed_array_index_set_dynamic` call per store.
                            // Its exit, `js_dyn_index_set`, is the complete
                            // dynamic `[[Set]]`.
                            let result = lower_inline_dyn_typed_array_set(
                                ctx,
                                &vals[0],
                                &vals[1],
                                &vals[2],
                                assignment_strict,
                                None,
                            )?;
                            let slow = LoweredValue::js_value(result.clone());
                            ctx.record_lowered_value_with_access_mode(
                                "TypedArraySet",
                                None,
                                "TypedArraySet.slow_path",
                                &slow,
                                AccessRecord {
                                    bounds_state: Some(BoundsState::Unknown),
                                    alias_state: None,
                                    access_mode: Some(BufferAccessMode::DynamicFallback),
                                    materialization_reason: Some(
                                        buffer_access_materialization_reason(ctx, object),
                                    ),
                                    emitted_inbounds: false,
                                    emitted_noalias: false,
                                    notes: vec![
                                        "typed_array_fallback=untracked_or_unproven".to_string(),
                                    ],
                                },
                            );
                            attach_buffer_view_pointer_state_for_expr(ctx, object);
                            Ok(result)
                        },
                    );
                }

                // Stores fall back for untracked views, unknown bounds, unsafe
                // conversions, and Uint8ClampedArray's ToUint8Clamp semantics.
                return rooting::with_operands_rooted(ctx, &[object, index, value], |ctx, vals| {
                    // The guarded inline typed-array store (#5525) keeps an
                    // owning numeric typed array out of line only on a guard
                    // miss; `js_dyn_index_set` owns the rest (views, clamped
                    // and BigInt kinds, out-of-bounds, a lying annotation).
                    let result = lower_inline_dyn_typed_array_set(
                        ctx,
                        &vals[0],
                        &vals[1],
                        &vals[2],
                        assignment_strict,
                        None,
                    )?;
                    let slow = LoweredValue::js_value(result.clone());
                    ctx.record_lowered_value_with_access_mode(
                        "TypedArraySet",
                        None,
                        "TypedArraySet.slow_path",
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
            if is_uint8array_receiver(ctx, object) && is_numeric_expr(ctx, index) {
                if let Some(store) = lower_buffer_store(
                    ctx,
                    object,
                    index,
                    value,
                    BufferAccessSpec::uint8array_set(),
                )? {
                    if value_discarded {
                        return Ok(double_literal(0.0));
                    }
                    return Ok(materialize_js_value(
                        ctx,
                        store.result,
                        MaterializationReason::FunctionAbi,
                    ));
                }
                if !super::ta_element_read::byte_receiver_is_proven(ctx, object) {
                    return super::index_set_typed_array::lower_dynamic_byte_store(
                        ctx,
                        object,
                        index,
                        value,
                        assignment_strict,
                    );
                }
                // A value that needs ToNumber takes the runtime element store
                // too: it converts before its bounds test (`Uint8ArraySet`).
                if typed_array_index_needs_runtime_key(ctx, object.as_ref(), index.as_ref())
                    || super::byte_store_value_needs_tonumber(ctx, value)
                {
                    return rooting::with_operands_rooted(
                        ctx,
                        &[object, index, value],
                        |ctx, vals| {
                            let blk = ctx.block();
                            let arr_bits = blk.bitcast_double_to_i64(&vals[0]);
                            let arr_i64 = blk.and(I64, &arr_bits, POINTER_MASK_I64);
                            Ok(blk.call(
                                DOUBLE,
                                "js_typed_array_index_set_dynamic",
                                &[(I64, &arr_i64), (DOUBLE, &vals[1]), (DOUBLE, &vals[2])],
                            ))
                        },
                    );
                }
            }
            // #5525: when the receiver's static type is genuinely unknown
            // (`Type::Any`/`Type::Unknown`) and the index is numeric, route the
            // write through `js_dyn_index_set` — the exact symmetric counterpart
            // of the IndexGet `recv_unknown` arm (index_get.rs), which routes
            // reads through `js_dyn_index_get`. Both helpers carry the #5525
            // process-global typed-array kind cache + inline `typed_array_fast_
            // index_{get,set}` fast path, so a hot monomorphic `S[i]`/`P[i] = v`
            // on an `Int32Array` reaching a function through an untyped
            // `Array.<number>` parameter (bcryptjs's Blowfish P/S boxes) lands on
            // a cached load/store instead of the polymorphic feedback helper's
            // thread-local registry dispatch (`typed_array_owner_*` →
            // `_tlv_get_addr`). Pre-fix this fell all the way through to
            // `js_typed_feedback_object_set_index_polymorphic`, whose
            // `typed_array_set_numeric_index` path dominated the bcrypt profile.
            // The gate is narrow (only Any/Unknown receiver + numeric index) so
            // every statically-typed array / typed-array / object fast path below
            // is preserved.
            let recv_ty = crate::type_analysis::static_type_of(ctx, object);
            let recv_untyped = matches!(
                recv_ty,
                None | Some(perry_hir::types::Type::Any) | Some(perry_hir::types::Type::Unknown)
            );
            // A receiver the facts give an Arr rep with Number elements takes
            // the rep-keyed store (`index_set_rep`) below, whatever its key.
            let rep_store = super::index_set_rep::fact(ctx, object.as_ref(), expr);
            // The entry guard of a loop copy tests the array itself, so its
            // store needs no declared type. The dynamic store and a rep-keyed
            // store with a test keep a runtime call, and a copy that holds one
            // is never entered. A rep-keyed store without a test is the
            // cheapest of all and stays.
            if recv_untyped
                && !rep_store.is_some_and(|rep| {
                    super::index_set_rep::is_test_free(rep, rep_value_is_plain(ctx, value))
                })
                && let Some(value) = try_lower_loop_proven_array_store(ctx, object, index, value)?
            {
                return Ok(value);
            }
            let recv_unknown = recv_untyped && rep_store.is_none();
            // The index may be numeric, a runtime string, or (rarely) a runtime
            // symbol — `js_dyn_index_set` triages all three. We only keep the
            // statically-known string-literal / symbol keys on their dedicated
            // (interned-handle / symbol-side-table) routes below; everything else
            // on an unknown receiver goes through the cached fast path. bcryptjs's
            // `lr[off]`/`lr[off + 1]` writes have an `off` param typed `any`, so
            // `off + 1` is NOT provably numeric — gating on `is_numeric_expr`
            // (the original #5525 attempt) missed exactly those ~4M hot writes
            // and they kept falling through to `js_put_value_set`.
            let index_is_static_string_or_symbol = matches!(
                index.as_ref(),
                Expr::String(_)
                    | Expr::WtfString(_)
                    | Expr::SymbolFor(_)
                    | Expr::WellKnownSymbol(_)
            ) || is_string_expr(ctx, index);
            if recv_unknown && !index_is_static_string_or_symbol {
                let strict = assignment_strict;
                // #10513: the receiver's layout is unknown, so the layout note
                // stays on; the barrier and numeric note follow the VALUE.
                let array_facts = super::index_set_typed_array::DynArrayStoreFacts {
                    layout_note_needed: true,
                    write_barrier_needed: array_store_needs_write_barrier(ctx, value),
                    value_is_numeric: is_numeric_expr(ctx, value),
                };
                return rooting::with_operands_rooted_across(
                    ctx,
                    &[object, index],
                    &[value],
                    |ctx| {
                        // Keep the RHS on the js_value_bits evidence contract even
                        // on the #5525 inline typed-array route — the slow edge
                        // hands the boxed value to `js_dyn_index_set` unchanged.
                        lower_value_for_dynamic_index_set(
                            ctx,
                            value,
                            "index_set.dynamic_value_bits",
                            "polymorphic_index_set_helper_edge",
                        )
                    },
                    |ctx, vals, (val_double, _val_bits)| {
                        // #5525 follow-up: guarded inline typed-array element STORE
                        // at the access site, falling back to `js_dyn_index_set` on
                        // any guard miss. #7640: both the receiver and key are
                        // re-read after the allocating RHS.
                        lower_inline_dyn_typed_array_set(
                            ctx,
                            &vals[0],
                            &vals[1],
                            &val_double,
                            strict,
                            Some(array_facts),
                        )
                    },
                );
            }
            if is_array_expr(ctx, object) && is_string_expr(ctx, index) {
                // The raw string-key helper has a silent rejection contract.
                // Strict writes need OrdinarySet's Throw flag even for "length".
                // It also takes a string pointer, and a claimed key may hold
                // any value: that one goes through ToPropertyKey.
                if assignment_strict || is_claimed_string_key(ctx, index) {
                    return lower_object_index_set_put_value(
                        ctx,
                        object,
                        index,
                        value,
                        assignment_strict,
                        "array[string_index]",
                    );
                }
                // #7638: neither operand was guarded. The receiver AND the key
                // are lowered before the value, and the key is a heap string by
                // construction on this arm (`is_string_expr`) with no
                // registered root of its own — `unbox_str_handle` below would
                // hand the setter a pre-move `StringHeader*`. `for (const i in
                // src) out[i] = mk();` is the shape, which is the very pattern
                // the arm was added for (#637).
                let value_needs_barrier = array_store_needs_write_barrier(ctx, value);
                return rooting::with_operands_rooted_across(
                    ctx,
                    &[object.as_ref(), index.as_ref()],
                    &[value.as_ref()],
                    |ctx| lower_value_for_optional_barrier(ctx, value, value_needs_barrier),
                    |ctx, vals, (val_double, _val_bits)| {
                        let (arr_box, key_box) = (vals[0].clone(), vals[1].clone());
                        let key_handle = unbox_str_handle(ctx.block(), &key_box);
                        let site_id = emit_typed_feedback_register_site(
                            ctx,
                            TypedFeedbackKind::ArrayElement,
                            "array[string_index]",
                            TypedFeedbackContract::array_set_string_key(),
                        );
                        let (_, kept) = super::helpers::store_keeping_value(
                            ctx,
                            &val_double,
                            value_needs_barrier,
                            |ctx| {
                                ctx.block().call_void(
                                    "js_typed_feedback_array_set_string_key",
                                    &[
                                        (I64, &site_id),
                                        (DOUBLE, &arr_box),
                                        (I64, &key_handle),
                                        (DOUBLE, &val_double),
                                    ],
                                )
                            },
                        );
                        Ok(kept)
                    },
                );
            }
            // Issue #637 followup: `arr[k] = X` where receiver is array
            // but index is dynamically-typed (Any) — most commonly a
            // forEach callback's `(item, k)` parameter where `k` could
            // be a string (for-in over object keys, replace callback
            // capture-group params, etc.). The array fast-path's
            // `fptosi(double, i32)` collapses NaN-boxed strings to slot 0.
            // Route to a runtime helper that detects the tag at runtime:
            // string → parse + array-extend; numeric → fptosi + extend.
            // Only fires when index isn't statically numeric (otherwise
            // the existing fast path is correct and avoids the runtime
            // dispatch overhead).
            if is_array_expr(ctx, object) && !is_numeric_expr(ctx, index) {
                // #7341: receiver live across `index` and `value` lowering.
                //
                // #7638: the KEY is live across `value` too and must be rooted. This arm fires exactly when
                // the index is NOT statically numeric, so `idx_double` is routinely a NaN-boxed heap
                // string that `js_typed_feedback_array_set_index_or_string` parses as a key; a from-space
                // `StringHeader*` there stores the element under a garbage key. The dynamic-string-key arm
                // below guards the same way (#7154).
                //
                // One operand group derives both windows rather than restating
                // either: the receiver's spans `index` and `value`, the key's
                // spans `value`, and `value` is lowered last so it takes
                // nothing.
                let value_needs_barrier = array_store_needs_write_barrier(ctx, value);
                return rooting::with_operands_rooted(ctx, &[object, index, value], |ctx, vals| {
                    let (arr_box, idx_double, val_double) = (&vals[0], &vals[1], &vals[2]);
                    let site_id = emit_typed_feedback_register_site(
                        ctx,
                        TypedFeedbackKind::ArrayElement,
                        "array[dynamic_index]",
                        TypedFeedbackContract::array_set_index_or_string(),
                    );
                    let strict_flag = if assignment_strict { "1" } else { "0" };
                    let (_, kept) = super::helpers::store_keeping_value(
                        ctx,
                        val_double,
                        value_needs_barrier,
                        |ctx| {
                            ctx.block().call(
                                DOUBLE,
                                "js_typed_feedback_array_set_index_or_string",
                                &[
                                    (I64, &site_id),
                                    (DOUBLE, arr_box),
                                    (DOUBLE, idx_double),
                                    (DOUBLE, val_double),
                                    (I32, strict_flag),
                                ],
                            )
                        },
                    );
                    Ok(kept)
                });
            }
            if is_bigint_typed_array_receiver(ctx, object)
                && typed_array_index_needs_runtime_key(ctx, object.as_ref(), index.as_ref())
            {
                // `big[k] = v` with a key not proven to be a canonical array
                // index (`o.f / 8`, `i | 0` of a non-counter): the array
                // runtime-key helper treats the receiver as an `Array` and
                // replaces it with a fresh empty one. The guarded dynamic
                // typed-array store owns every key kind and BigInt value.
                return rooting::with_operands_rooted(ctx, &[object, index, value], |ctx, vals| {
                    lower_inline_dyn_typed_array_set(
                        ctx,
                        &vals[0],
                        &vals[1],
                        &vals[2],
                        assignment_strict,
                        None,
                    )
                });
            }
            if is_array_expr(ctx, object)
                && let Some(value) = try_lower_loop_proven_array_store(ctx, object, index, value)?
            {
                return Ok(value);
            }
            if rep_store.is_some() && !is_string_expr(ctx, index)
                || is_array_expr(ctx, object)
                    && numeric_index_needs_runtime_key(ctx, object.as_ref(), index.as_ref())
            {
                return lower_array_index_set_via_runtime_key(
                    ctx,
                    object.as_ref(),
                    index.as_ref(),
                    value.as_ref(),
                    RuntimeKeyStore {
                        source_label: "array[dynamic_numeric_index]",
                        assignment_strict,
                        key: super::index_key::store_key_fact(ctx, expr),
                        rep: super::index_set_rep::fact(ctx, object.as_ref(), expr),
                    },
                );
            }
            // Same dispatch tree as IndexGet: known array → fast inline,
            // string key on dynamic receiver → object field set, otherwise
            // bail with a clear error.
            if is_array_expr(ctx, object) {
                // Bounded-index fast-fast path: when the surrounding
                // for-loop has registered `(counter_id, arr_id)` as a
                // bounded pair (via `lower_for`'s
                // `classify_for_length_hoist` analysis) and this
                // IndexSet matches it, we can skip the bound check +
                // capacity check + realloc fallback entirely. The
                // for-loop already proved `i < arr.length` and the
                // body provably can't change `arr.length`, so the
                // IndexSet at `arr[i]` is statically inbounds.
                if let (Expr::LocalGet(arr_id), Expr::LocalGet(idx_id)) =
                    (object.as_ref(), index.as_ref())
                    && ctx.receiver_descriptors.has_bounded_index(*arr_id, *idx_id)
                {
                    let Some(i32_slot) = ctx.i32_counter_slots.get(idx_id).cloned() else {
                        return lower_array_index_set_via_runtime_key(
                            ctx,
                            object.as_ref(),
                            index.as_ref(),
                            value.as_ref(),
                            RuntimeKeyStore {
                                source_label: "array[dynamic_numeric_index]",
                                assignment_strict,
                                key: super::index_key::store_key_fact(ctx, expr),
                                rep: super::index_set_rep::fact(ctx, object.as_ref(), expr),
                            },
                        );
                    };
                    let layout_note_needed = array_store_needs_layout_note(ctx, object, value);
                    let write_barrier_needed = array_store_needs_write_barrier(ctx, value);
                    let value_is_numeric = is_numeric_expr(ctx, value);
                    let require_numeric_layout = guarded_numeric_array_store_candidate(ctx, value)
                        && expr_has_numeric_pointer_free_array_layout(ctx, object);
                    // #7640 section A: the receiver was lowered, then the
                    // index, then — the hazard — the VALUE, with no
                    // rooting decision at all. `classify_for_length_hoist`'s
                    // body predicate accepts an allocating RHS
                    // (`Expr::Object` / `Array` / `ArraySpread`) at exactly
                    // this call site, so `for (let i=0;i<a.length;i++) a[i]
                    // = {v:i};` left `arr_box` a bare SSA register across
                    // the object literal's allocation — sharpened by
                    // sitting immediately above the generic array-store arm
                    // #7341 already closed. Root [object, index, value] in
                    // one group; `idx_i32` is a plain loop-counter i32 read
                    // (never GC-managed) and stays exactly where it was —
                    // between the index and value lowerings — so the
                    // counter's observed value is unchanged even if `value`
                    // has side effects.
                    return rooting::with_rooted_group(ctx, 3, |ctx, group| {
                        let recv_idx = group.lower(ctx, object, true)?;
                        let index_idx = group.lower(ctx, index, true)?;
                        let idx_i32 = ctx.block().load(I32, &i32_slot);
                        let value_idx = group.lower(ctx, value, true)?;
                        let arr_box = group.reread(ctx, recv_idx)?;
                        let idx_double = group.reread(ctx, index_idx)?;
                        let val_double = group.reread(ctx, value_idx)?;
                        if require_numeric_layout {
                            let feedback_site_id = emit_typed_feedback_register_site(
                                ctx,
                                TypedFeedbackKind::ArrayElement,
                                "array[index]=",
                                TypedFeedbackContract::numeric_array_set_index(),
                            );
                            let fast_idx = ctx.new_block("idxset.bounded_numeric_fast");
                            let fallback_idx =
                                ctx.new_cold_block("idxset.bounded_numeric_fallback");
                            let merge_idx = ctx.new_block("idxset.bounded_numeric_merge");
                            let fast_label = ctx.block_label(fast_idx);
                            let fallback_label = ctx.block_label(fallback_idx);
                            let merge_label = ctx.block_label(merge_idx);

                            let guard_ok = {
                                let blk = ctx.block();
                                let guard_i32 = blk.call(
                                    I32,
                                    "js_typed_feedback_numeric_array_index_set_guard",
                                    &[
                                        (I64, &feedback_site_id),
                                        (DOUBLE, &arr_box),
                                        (I32, &idx_i32),
                                        (DOUBLE, &val_double),
                                        (I32, "1"),
                                    ],
                                );
                                blk.icmp_ne(I32, &guard_i32, "0")
                            };
                            ctx.block().cond_br(&guard_ok, &fast_label, &fallback_label);

                            ctx.current_block = fallback_idx;
                            let (fallback_value, fallback_end);
                            {
                                let strict_flag = if assignment_strict { "1" } else { "0" };
                                let fallback_box = ctx.block().call(
                                    DOUBLE,
                                    "js_typed_feedback_array_index_set_fallback_boxed",
                                    &[
                                        (I64, &feedback_site_id),
                                        (DOUBLE, &arr_box),
                                        (DOUBLE, &idx_double),
                                        (DOUBLE, &val_double),
                                        (I32, strict_flag),
                                    ],
                                );
                                if let Some(slot) = ctx.locals.get(arr_id).cloned() {
                                    ctx.block().store(DOUBLE, &fallback_box, &slot);
                                }
                                fallback_value = group.reread(ctx, value_idx)?;
                                fallback_end = ctx.current_block_label();
                                ctx.block().br(&merge_label);
                                let fallback = LoweredValue {
                                    semantic: SemanticKind::JsValue,
                                    rep: NativeRep::JsValue,
                                    llvm_ty: DOUBLE,
                                    value: fallback_box,
                                };
                                ctx.record_lowered_value_with_access_mode_and_facts(
                                    "NumericArrayIndexSet",
                                    Some(*arr_id),
                                    "js_typed_feedback_array_index_set_fallback_boxed",
                                    &fallback,
                                    FactsRecord {
                                        bounds_state: Some(BoundsState::Unknown),
                                        alias_state: None,
                                        access_mode: Some(BufferAccessMode::DynamicFallback),
                                        materialization_reason: Some(
                                            MaterializationReason::RuntimeApi,
                                        ),
                                        scalar_conversion: None,
                                        buffer_access: None,
                                        extra_consumed_facts: Vec::new(),
                                        extra_rejected_facts: vec![
                                            raw_f64_layout_fact(
                                                Some(*arr_id),
                                                "rejected",
                                                "numeric_array_index_set_guard",
                                                Some(MaterializationReason::RuntimeApi),
                                            ),
                                            raw_f64_layout_fact(
                                                Some(*arr_id),
                                                "invalidated",
                                                "runtime_api",
                                                Some(MaterializationReason::RuntimeApi),
                                            ),
                                        ],
                                        emitted_inbounds: false,
                                        emitted_noalias: false,
                                        notes: Vec::new(),
                                    },
                                );
                            }

                            ctx.current_block = fast_idx;
                            let value_is_canonical_raw_f64 =
                                crate::type_analysis::expr_produces_canonical_raw_f64(ctx, value);
                            {
                                let blk = ctx.block();
                                let arr_bits = blk.bitcast_double_to_i64(&arr_box);
                                let arr_handle = blk.and(I64, &arr_bits, POINTER_MASK_I64);
                                // The numeric-array set guard above was called with
                                // `in_bounds=true`, so it has already proved a live,
                                // non-forwarded plain Array in raw-f64 layout, a numeric
                                // RHS, and an in-bounds index. Store the f64 slot inline
                                // instead of calling the helper that re-validates the same
                                // facts before doing this store.
                                let idx_i64 = blk.zext(I32, &idx_i32, I64);
                                let byte_offset = blk.shl(I64, &idx_i64, "3");
                                let elements_addr = blk.array_elements_addr(&arr_handle);
                                let element_addr = blk.add(I64, &elements_addr, &byte_offset);
                                let element_ptr = blk.inttoptr(I64, &element_addr);
                                // GC_STORE_AUDIT(POINTER_FREE): guarded raw-f64
                                // numeric store — the (canonical) value is a
                                // plain f64, never a GC pointer, so no barrier.
                                if value_is_canonical_raw_f64 {
                                    // Repsel 4a.0: canonical by construction —
                                    // skip js_array_numeric_value_to_raw_f64.
                                    blk.store(DOUBLE, &val_double, &element_ptr);
                                } else {
                                    let numeric_value =
                                        canonicalize_raw_f64_numeric_store_value(blk, &val_double);
                                    // GC_STORE_AUDIT(POINTER_FREE): the
                                    // canonicalizer returns a plain unboxed
                                    // f64, never a GC pointer — no barrier.
                                    blk.store(DOUBLE, &numeric_value, &element_ptr);
                                }
                                blk.br(&merge_label);
                            }
                            let stored = LoweredValue {
                                semantic: SemanticKind::JsNumber,
                                rep: NativeRep::F64,
                                llvm_ty: DOUBLE,
                                value: val_double.clone(),
                            };
                            ctx.record_lowered_value_with_access_mode_and_facts(
                                "NumericArrayIndexSet",
                                Some(*arr_id),
                                "js_array_numeric_set_f64_unboxed",
                                &stored,
                                FactsRecord {
                                    bounds_state: Some(BoundsState::Guarded {
                                        guard_id: "numeric_array_index_set_guard".to_string(),
                                    }),
                                    alias_state: None,
                                    access_mode: Some(BufferAccessMode::CheckedNative),
                                    materialization_reason: None,
                                    scalar_conversion: None,
                                    buffer_access: None,
                                    extra_consumed_facts: vec![raw_f64_layout_fact(
                                        Some(*arr_id),
                                        "consumed",
                                        "numeric_array_index_set_guard",
                                        None,
                                    )],
                                    extra_rejected_facts: Vec::new(),
                                    emitted_inbounds: false,
                                    emitted_noalias: false,
                                    notes: Vec::new(),
                                },
                            );

                            let fast_end = ctx.current_block_label();
                            ctx.current_block = merge_idx;
                            return Ok(ctx.block().phi(
                                DOUBLE,
                                &[(&val_double, &fast_end), (&fallback_value, &fallback_end)],
                            ));
                        }
                        // #11891: the bounded counter proves only
                        // `i < receiver.length`; the declared `T[]` type
                        // does not prove an ArrayHeader layout. Use the
                        // ordinary guarded in-bounds store so a Proxy
                        // handle (and every other non-array shape) reaches
                        // the boxed [[Set]] fallback before any header or
                        // element address is read.
                        let feedback_site_id = emit_typed_feedback_register_site(
                            ctx,
                            TypedFeedbackKind::ArrayElement,
                            "array[index]=",
                            TypedFeedbackContract::array_set_index(),
                        );
                        let arr_box_c = arr_box.clone();
                        let idx_double_c = idx_double.clone();
                        let val_double_c = val_double.clone();
                        let feedback_site_id_c = feedback_site_id.clone();
                        let strict_flag = if assignment_strict { "1" } else { "0" };
                        let local_slot = ctx.locals.get(arr_id).cloned();
                        super::index_set_guarded::emit_guarded_inbounds_array_store(
                            ctx,
                            &arr_box,
                            &idx_i32,
                            &val_double,
                            "idxset.bounded",
                            InboundsStoreMode {
                                layout_note_needed,
                                write_barrier_needed,
                                value_is_numeric,
                                // The bounded key is below `length`: never an
                                // append.
                                append_grow: super::index_set_guarded::AppendGrow::Off,
                            },
                            |ctx| {
                                let fallback_box = ctx.block().call(
                                    DOUBLE,
                                    "js_typed_feedback_array_index_set_fallback_boxed",
                                    &[
                                        (I64, &feedback_site_id_c),
                                        (DOUBLE, &arr_box_c),
                                        (DOUBLE, &idx_double_c),
                                        (DOUBLE, &val_double_c),
                                        (I32, strict_flag),
                                    ],
                                );
                                if let Some(slot) = &local_slot {
                                    ctx.block().store(DOUBLE, &fallback_box, slot);
                                }
                                group.reread(ctx, value_idx)
                            },
                        )
                    });
                }

                let layout_note_needed = array_store_needs_layout_note(ctx, object, value);
                let write_barrier_needed = array_store_needs_write_barrier(ctx, value);
                let value_is_numeric = is_numeric_expr(ctx, value);
                let require_numeric_layout = guarded_numeric_array_store_candidate(ctx, value)
                    && expr_has_numeric_pointer_free_array_layout(ctx, object);
                let local_id = if let Expr::LocalGet(id) = object.as_ref() {
                    Some(*id)
                } else {
                    None
                };
                // #7341: this array path skipped the store-operand guard the
                // generic object paths below already apply (#7154). `a[i] = v`
                // evaluates the receiver first and the value last — spec order
                // — so the receiver sits in an SSA register while an allocating
                // RHS runs. The *slot* it was loaded from is a registered root
                // and evacuation rewrites it; the register is not, so the store
                // lands in retired from-space.
                //
                // Reproduced deterministically (6/6) by a module-level array
                // written in a loop from inside a function:
                //
                //     const sink: unknown[] = new Array(1024);
                //     function churn(n) { for (...) sink[i & 1023] = { a: i }; }
                //
                // The same loop at top level is clean, and a *local* array is
                // clean, which is why this went unnoticed. Both root backends
                // fault identically — the value was never given a root slot at
                // all, so neither lowering could have covered it.
                //
                // The window is the disjunction over `index` and `value`
                // (#7201): the receiver is live across both. The operand group
                // derives that from the list order; the index is numeric on
                // this path, so it takes no slot and the IR is unchanged.
                // The facts' Arr rep proves the receiver an Array: its slow
                // store call needs no pointer test.
                let receiver_test = crate::method_site::annotation_receiver_tests_enabled()
                    && !super::index_get::proven_array::receiver_is_proven_array(ctx, object);
                return rooting::with_operands_rooted(ctx, &[object, index, value], |ctx, vals| {
                    let (arr_box, idx_double, val_double) =
                        (vals[0].clone(), vals[1].clone(), vals[2].clone());
                    let feedback_site_id = emit_typed_feedback_register_site(
                        ctx,
                        TypedFeedbackKind::ArrayElement,
                        "array[index]=",
                        if require_numeric_layout {
                            TypedFeedbackContract::numeric_array_set_index()
                        } else {
                            TypedFeedbackContract::array_set_index()
                        },
                    );
                    // Use the fast inlined IndexSet path only when the
                    // receiver is a local that's actually in ctx.locals
                    // (stack slot). Module-level arrays accessed from inside
                    // a function are in ctx.module_globals instead — for
                    // those we use js_array_set_f64_extend (the realloc-
                    // capable variant) and write the new pointer back to
                    // the global slot. Issue #221: the previous code
                    // funneled module globals through js_array_set_f64
                    // which returns silently when `index >= length` — so
                    // every `arr[i] = v` against a `const A: T[] = []`
                    // declared empty was a silent no-op, both the value
                    // and the implicit length update vanishing.
                    let store = AnnotatedStore {
                        arr_box: &arr_box,
                        feedback_site_id: &feedback_site_id,
                        val_double: &val_double,
                        receiver_test,
                        strict: assignment_strict,
                        protect: !value_discarded && write_barrier_needed,
                    };
                    if let Some(id) = local_id {
                        let may_assign = may_assign(ctx, id, &[index, value]);
                        // #11335: a BOXED local's slot holds the box pointer,
                        // not the array head, so it cannot take the slot
                        // write-back `lower_index_set_fast` does on growth —
                        // that store clobbered the box, and every later read
                        // of the binding dereferenced the array as a box. It
                        // takes the captured arm below, which writes the new
                        // head back through the box.
                        if ctx.locals.contains_key(&id) && !ctx.boxed_vars.contains(&id) {
                            let value_is_canonical_raw_f64 =
                                crate::type_analysis::expr_produces_canonical_raw_f64(ctx, value);
                            lower_index_set_fast(
                                ctx,
                                &arr_box,
                                &idx_double,
                                &val_double,
                                id,
                                IndexSetMode {
                                    layout_note_needed,
                                    write_barrier_needed,
                                    value_is_numeric,
                                    require_numeric_layout,
                                    value_is_canonical_raw_f64,
                                    assignment_strict,
                                    feedback_site_id: &feedback_site_id,
                                    may_assign,
                                },
                            )
                        } else if let Some(global_name) = ctx.module_globals.get(&id).cloned() {
                            // A module-global receiver took a bare extend call
                            // on EVERY store — the only receiver shape with no
                            // inline arm at all (params and slot locals get
                            // `lower_index_set_fast`, property receivers get
                            // the guarded diamond below): 9.1 vs 3.4 ns per
                            // in-bounds store. A STRICTLY in-bounds store
                            // changes no head and no length, so the global
                            // root needs no re-store on the fast arm — the
                            // head write-back below is slow-arm-only, exactly
                            // like `lower_index_set_fast`'s slot write-back.
                            let idx_i32 = {
                                let blk = ctx.block();
                                blk.fptosi(DOUBLE, &idx_double, I32)
                            };

                            // R-APPEND-GROW: the grown head goes to the global
                            // root, as the slow arm's does.
                            let append_grow = super::index_set_guarded::AppendGrow::for_receiver(
                                &Expr::LocalGet(id),
                                may_assign,
                            );
                            let slow_store = |ctx: &mut FnCtx<'_>| -> Result<String> {
                                if may_assign {
                                    let stored = store_into_assignable(ctx, id, &arr_box, |ctx| {
                                        emit_annotated_set_extend(ctx, &store, &idx_i32)
                                    })?;
                                    return Ok(stored.1);
                                }
                                let (new_box, kept) =
                                    emit_annotated_set_extend(ctx, &store, &idx_i32);
                                let g_ref = format!("@{}", global_name);
                                // GC_STORE_AUDIT(ROOT): module global array slot is a registered mutable GC root.
                                emit_root_nanbox_store_on_block(ctx.block(), &new_box, &g_ref);
                                // The extending runtime setter barriers the actual
                                // destination slot on every pointer-bearing store.
                                Ok(kept)
                            };
                            if !super::typed_feedback_emission_enabled() {
                                super::index_set_guarded::emit_guarded_inbounds_array_store(
                                    ctx,
                                    &arr_box,
                                    &idx_i32,
                                    &val_double,
                                    "idxset.recv_global",
                                    InboundsStoreMode {
                                        layout_note_needed,
                                        write_barrier_needed,
                                        value_is_numeric,
                                        append_grow,
                                    },
                                    slow_store,
                                )
                            } else {
                                // Feedback-emission builds keep the out-of-line
                                // call so observation stays complete.
                                slow_store(ctx)
                            }
                        } else {
                            // Closure-captured array, or local without a
                            // stack slot (rare). Issue #637 followup / hono r2:
                            // pre-fix this called `js_array_set_f64` (non-
                            // extending), which silently returned when `index
                            // >= length` (matching `js_array_set_f64`'s in-
                            // bounds gate at array.rs:571). For an empty
                            // captured array (common pattern: closure body
                            // does `arr[++i] = X` to populate from outer
                            // scope), this dropped every write. Switch to
                            // `js_array_set_f64_extend` — the forwarding-
                            // pointer mechanism (issue #233) handles realloc
                            // visibility for the caller, so we don't need a
                            // writeback target here. Discard the returned
                            // pointer; downstream reads via clean_arr_ptr
                            // follow the forwarding chain to the new head.
                            // Same inline-arm treatment as the global and
                            // property receivers: strictly in-bounds needs no
                            // writeback (forwarding covers the realloc case on
                            // the slow arm, per the note above).
                            let idx_i32 = {
                                let blk = ctx.block();
                                blk.fptosi(DOUBLE, &idx_double, I32)
                            };

                            // #11335: a boxed binding gets the grown head
                            // written back through its box (the same chain
                            // `push` uses), so no reader depends on the old
                            // head's forwarding pointer.
                            let write_back_boxed = ctx.boxed_vars.contains(&id);
                            // R-APPEND-GROW: the grown head goes where the
                            // slow arm's goes (the box), else stays forwarded.
                            let append_grow = if write_back_boxed {
                                super::index_set_guarded::AppendGrow::for_receiver(
                                    &Expr::LocalGet(id),
                                    may_assign,
                                )
                            } else {
                                super::index_set_guarded::AppendGrow::forwarded()
                            };
                            let slow_store = |ctx: &mut FnCtx<'_>| -> Result<String> {
                                if write_back_boxed && may_assign {
                                    let stored = store_into_assignable(ctx, id, &arr_box, |ctx| {
                                        emit_annotated_set_extend(ctx, &store, &idx_i32)
                                    })?;
                                    return Ok(stored.1);
                                }
                                let (new_box, kept) =
                                    emit_annotated_set_extend(ctx, &store, &idx_i32);
                                if write_back_boxed {
                                    super::array_push::emit_push_writeback(
                                        ctx, id, &new_box, "IndexSet",
                                    )?;
                                }
                                // The extending runtime setter barriers the actual
                                // destination slot on every pointer-bearing store.
                                Ok(kept)
                            };
                            if !super::typed_feedback_emission_enabled() {
                                super::index_set_guarded::emit_guarded_inbounds_array_store(
                                    ctx,
                                    &arr_box,
                                    &idx_i32,
                                    &val_double,
                                    "idxset.recv_captured",
                                    InboundsStoreMode {
                                        layout_note_needed,
                                        write_barrier_needed,
                                        value_is_numeric,
                                        append_grow,
                                    },
                                    slow_store,
                                )
                            } else {
                                slow_store(ctx)
                            }
                        }
                    } else {
                        let idx_i32 = {
                            let blk = ctx.block();
                            blk.fptosi(DOUBLE, &idx_double, I32)
                        };
                        // The receiver is not a stack local (`this.vals[i] = v`,
                        // `obj.arr[i] = v`), so `lower_index_set_fast` cannot
                        // serve it — it needs a slot to write a realloc'd head
                        // back to. A STRICTLY in-bounds store changes no head
                        // and no length, so it needs no writeback and can be
                        // inlined here; everything else still goes to the
                        // extend helper below. Feedback-emission builds keep
                        // the out-of-line call so observation stays complete.
                        if !super::typed_feedback_emission_enabled() {
                            return super::index_set_guarded::emit_guarded_inbounds_array_store(
                                ctx,
                                &arr_box,
                                &idx_i32,
                                &val_double,
                                "idxset.recv_prop",
                                InboundsStoreMode {
                                    layout_note_needed,
                                    write_barrier_needed,
                                    value_is_numeric,
                                    append_grow: super::index_set_guarded::AppendGrow::forwarded(),
                                },
                                |ctx| {
                                    let (_, kept) =
                                        emit_annotated_set_extend(ctx, &store, &idx_i32);
                                    // The helper owns the precise slot barrier.
                                    Ok(kept)
                                },
                            );
                        }
                        // Issue #637 followup / hono r2: use the extend variant
                        // so `arr[i] = X` for i >= length grows the array per
                        // JS spec, instead of silently no-op'ing (which the
                        // non-extend `js_array_set_f64` did via `if index >=
                        // length { return; }`). The hono Trie's
                        // `indexReplacementMap[++captureIndex] = N` pattern
                        // (sparse-extend from a closure capturing the array)
                        // was the load-bearing site — pre-fix the array stayed
                        // length 0 inside the closure, so `for (const i in
                        // indexReplacementMap)` outside the closure iterated
                        // zero times and `handlerMap` ended up empty.
                        let (_, kept) = emit_annotated_set_extend(ctx, &store, &idx_i32);
                        Ok(kept)
                    }
                });
            }
            if let Some(property) = super::proxy_reflect::static_string_write_key(ctx, index) {
                // A static string key (a literal, or an immutable `const`
                // string local) names one property, as `o.k` does: the
                // static-key store site (`expr/put_value_store_ic.rs`, the store
                // probe, else the receiver-aware strict-aware `[[Set]]`), the
                // same lowering `o["k"] = v` takes through `PutValueSet`. The
                // compound and logical assignments (`o["k"] ??= v`,
                // `o["k"] += v`) reach here as `IndexSet`. The receiver is
                // evaluated once and rooted across the value
                // (`property_set::lower_static_key_store`).
                let value = super::proxy_reflect::value_after_static_key(ctx, index, value);
                return super::property_set::lower_put_value_property_set_by_name(
                    ctx,
                    object,
                    &property,
                    &value,
                    assignment_strict,
                );
            }
            if is_string_expr(ctx, index) {
                // #9459 / #9495: as above. #7154 / #7639: the KEY sits in the
                // same rooting window as the receiver -- a non-literal string
                // key is an ordinary heap string with no registered root of its
                // own, and `o[f()] = 1` lowers the receiver before an allocating
                // key. The helper roots both as one operand group.
                return lower_object_index_set_put_value(
                    ctx,
                    object,
                    index,
                    value,
                    assignment_strict,
                    "object[string_index]",
                );
            }
            // Fallback with runtime STRING_TAG check, matching IndexGet.
            // Layout: first runtime-check whether the index is a Symbol
            // (POINTER_TAG with SYMBOL_MAGIC). If so, dispatch to the
            // symbol-property side table. Otherwise fall through to the
            // string/numeric dispatch.
            //
            // #7639: both operands of this arm need a store-operand guard, as every sibling arm above
            // has (#7154). It is the most exposed of them all — it is reached precisely when NOTHING
            // about the receiver or the key is statically known, so both are
            // ordinary heap values by default, and both are consumed after
            // `lower_value_for_dynamic_index_set` has lowered arbitrary user
            // code. `js_object_set_symbol_property` takes the receiver box
            // directly and the string arm masks the key to a `StringHeader*`,
            // so an evacuating minor in the RHS lands the write on a stale
            // object under a stale key. `m[k] = f()` on an `any`-typed `m`
            // reaches it.
            rooting::with_operands_rooted_across(
                ctx,
                &[object.as_ref(), index.as_ref()],
                &[value.as_ref()],
                |ctx| {
                    lower_value_for_dynamic_index_set(
                        ctx,
                        value,
                        "index_set.dynamic_value_bits",
                        "polymorphic_index_set_helper_edge",
                    )
                },
                |ctx, vals, (val_double, _val_bits)| {
                    let (obj_box, idx_box) = (vals[0].clone(), vals[1].clone());
                    let obj_bits = ctx.block().bitcast_double_to_i64(&obj_box);
                    super::property_set::emit_nullish_write_guard(ctx, &obj_bits, "index", "iset");
                    let feedback_site_id = emit_typed_feedback_register_site(
                        ctx,
                        TypedFeedbackKind::ArrayElement,
                        "index_set",
                        TypedFeedbackContract::polymorphic_index_set(),
                    );
                    // Symbol check: js_is_symbol returns 1 if idx_box is a Symbol.
                    let is_sym_i32 = ctx.block().call(I32, "js_is_symbol", &[(DOUBLE, &idx_box)]);
                    let is_sym_bit = ctx.block().icmp_ne(I32, &is_sym_i32, "0");
                    let sym_set = ctx.new_block("iset.sym");
                    let nonsym_set = ctx.new_block("iset.nonsym");
                    let str_set = ctx.new_block("iset.str");
                    let num_set = ctx.new_block("iset.num");
                    let set_merge = ctx.new_block("iset.merge");
                    let sym_lbl = ctx.block_label(sym_set);
                    let nonsym_lbl = ctx.block_label(nonsym_set);
                    let str_lbl = ctx.block_label(str_set);
                    let num_lbl = ctx.block_label(num_set);
                    let merge_lbl = ctx.block_label(set_merge);
                    ctx.block().cond_br(&is_sym_bit, &sym_lbl, &nonsym_lbl);
                    // Symbol key → side-table set.
                    ctx.current_block = sym_set;
                    let strict = i32::from(assignment_strict).to_string();
                    let symbol_value = ctx.block().call(
                        DOUBLE,
                        "js_dyn_index_set_strict",
                        &[
                            (DOUBLE, &obj_box),
                            (DOUBLE, &idx_box),
                            (DOUBLE, &val_double),
                            (I32, &strict),
                        ],
                    );
                    let symbol_end = ctx.current_block_label();
                    ctx.block().br(&merge_lbl);
                    // Not a symbol — recompute idx_bits in this block (LLVM SSA, no
                    // dominance issue: each branch starts fresh).
                    ctx.current_block = nonsym_set;
                    let blk = ctx.block();
                    let idx_bits = blk.bitcast_double_to_i64(&idx_box);
                    let top16 = blk.lshr(I64, &idx_bits, "48");
                    // Emitted inline for speed; `value/string_word.rs` is the runtime's copy.
                    // STRING_TAG (0x7FFF) heap pointer + SHORT_STRING_TAG (0x7FF9) SSO.
                    // See IndexGet path comment / issue #434 for the SSO rationale.
                    let is_str_tag_heap = blk.icmp_eq(I64, &top16, "32767");
                    let lower48 = blk.and(I64, &idx_bits, POINTER_MASK_I64);
                    let is_valid_ptr = blk.icmp_ugt(I64, &lower48, "4095");
                    let is_str_heap = blk.and(crate::types::I1, &is_str_tag_heap, &is_valid_ptr);
                    let is_str_tag_sso = blk.icmp_eq(I64, &top16, "32761");
                    let is_str = blk.or(crate::types::I1, &is_str_heap, &is_str_tag_sso);
                    ctx.block().cond_br(&is_str, &str_lbl, &num_lbl);
                    // String key → polymorphic helper that detects array receivers
                    // and parses numeric-string keys as array indices, falling
                    // through to `js_object_set_field_by_name` for Object/Closure
                    // receivers. Issue #637: pre-fix this called the object setter
                    // unconditionally, which silently no-op'd `arr[stringKey] = X`
                    // on captured arrays whose static type was lost across the
                    // closure boundary (forEach callbacks, replace callbacks, etc.).
                    ctx.current_block = str_set;
                    // The receiver goes over whole, as a value: the unbox of the
                    // key can allocate, and a raw address would not survive it.
                    let key_handle = unbox_str_handle(ctx.block(), &idx_box);
                    let (_, string_value) = super::helpers::store_keeping_value(
                        ctx,
                        &val_double,
                        !value_discarded && array_store_needs_write_barrier(ctx, value),
                        |ctx| {
                            ctx.block().call_void(
                                "js_typed_feedback_array_set_string_key",
                                &[
                                    (I64, &feedback_site_id),
                                    (DOUBLE, &obj_box),
                                    (I64, &key_handle),
                                    (DOUBLE, &val_double),
                                ],
                            );
                        },
                    );
                    let string_end = ctx.current_block_label();
                    ctx.block().br(&merge_lbl);
                    // Numeric key → polymorphic dispatch.
                    //
                    // Closes #471: the previous fallback emitted an inline
                    // `obj_handle + 8 + idx*8` store on the assumption that the
                    // receiver had an ArrayHeader (8-byte header) layout. That's
                    // a load-bearing assumption for `arr[i] = v` against an
                    // unknown-typed receiver where `is_array_expr` couldn't
                    // narrow it statically — but the header spans object_slot_base_bytes(.., form) bytes, then inline slots, plus
                    // `max(field_count, 8)` inline slots, so writing at offset
                    // `8 + idx*8` for any `idx ≥ 7` overflows the object's
                    // allocation and corrupts the adjacent heap object. The
                    // @perryts/mongodb #471 repro hit this with `idMap[i] = …`
                    // (a `Record<number, unknown>`) and trampled the keys_array
                    // of an unrelated object that the BSON encoder later read
                    // as an empty doc, producing structurally-truncated wire data.
                    //
                    // Route through the runtime which checks the receiver's GC
                    // type and dispatches: arrays/buffers/typed-arrays through
                    // js_array_set_f64_extend (handles forwarding + per-kind
                    // stores), plain objects through stringify-the-index +
                    // js_object_set_field_by_name. The forwarding-chain handling
                    // that the previous code's inline-vs-fwd branch did is now
                    // inside js_array_set_f64_extend's clean_arr_ptr_mut.
                    ctx.current_block = num_set;
                    let (_, numeric_value) = super::helpers::store_keeping_value(
                        ctx,
                        &val_double,
                        !value_discarded && array_store_needs_write_barrier(ctx, value),
                        |ctx| {
                            let blk = ctx.block();
                            blk.call_void(
                                "js_typed_feedback_object_set_index_polymorphic",
                                &[
                                    (I64, &feedback_site_id),
                                    (DOUBLE, &obj_box),
                                    (DOUBLE, &idx_box),
                                    (DOUBLE, &val_double),
                                ],
                            );
                        },
                    );
                    let numeric_end = ctx.current_block_label();
                    ctx.block().br(&merge_lbl);
                    ctx.current_block = set_merge;
                    Ok(ctx.block().phi(
                        DOUBLE,
                        &[
                            (&symbol_value, &symbol_end),
                            (&string_value, &string_end),
                            (&numeric_value, &numeric_end),
                        ],
                    ))
                },
            )
        }

        // `obj.field = v` — generic object field write.
        _ => unreachable!("expr/mod.rs dispatched a variant not handled by this submodule"),
    }
}

#[derive(Clone, Copy)]
struct AnnotatedStore<'a> {
    arr_box: &'a str,
    feedback_site_id: &'a str,
    val_double: &'a str,
    receiver_test: bool,
    strict: bool,
    protect: bool,
}

/// `js_typed_feedback_array_set_f64_extend` for an element store whose
/// receiver was chosen as an Array from its ANNOTATION, returning the new head
/// box and the live assignment result. The entry takes the receiver's ADDRESS; a String, `null` or a Number
/// behind the annotation has none (a short string's payload is its bytes), so
/// unless the facts prove the receiver an Array (`receiver_test` false: its
/// Arr rep, or the switch off) a receiver that is no heap pointer
/// takes the complete `[[Set]]` (`js_put_value_set_dynamic`, the assignment's
/// own `Throw` flag) and the head stays the receiver.
fn emit_annotated_set_extend(
    ctx: &mut FnCtx<'_>,
    store: &AnnotatedStore<'_>,
    idx_i32: &str,
) -> (String, String) {
    let AnnotatedStore {
        arr_box,
        feedback_site_id,
        val_double,
        receiver_test,
        strict,
        protect,
    } = *store;
    let call = |ctx: &mut FnCtx<'_>| {
        super::helpers::store_keeping_value(ctx, val_double, protect, |ctx| {
            let blk = ctx.block();
            let arr_bits = blk.bitcast_double_to_i64(arr_box);
            let arr_handle = blk.and(I64, &arr_bits, POINTER_MASK_I64);
            let new_handle = blk.call(
                I64,
                if strict {
                    "js_typed_feedback_array_set_f64_extend"
                } else {
                    "js_typed_feedback_array_set_f64_extend_sloppy"
                },
                &[
                    (I64, feedback_site_id),
                    (I64, &arr_handle),
                    (I32, idx_i32),
                    (DOUBLE, val_double),
                ],
            );
            nanbox_pointer_inline(blk, &new_handle)
        })
    };
    if !receiver_test {
        return call(ctx);
    }
    let heap_idx = ctx.new_block("idxset.recv.heap");
    let other_idx = ctx.new_block("idxset.recv.other");
    let join_idx = ctx.new_block("idxset.recv.join");
    let (heap_label, other_label, join_label) = (
        ctx.block_label(heap_idx),
        ctx.block_label(other_idx),
        ctx.block_label(join_idx),
    );
    {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(arr_box);
        let biased = blk.sub(
            I64,
            &bits,
            super::array_proto_guard::HEAP_POINTER_BAND_BASE_I64,
        );
        let heap = blk.icmp_ult(
            I64,
            &biased,
            super::array_proto_guard::HEAP_POINTER_BAND_SPAN_I64,
        );
        blk.cond_br(&heap, &heap_label, &other_label);
    }
    ctx.current_block = heap_idx;
    let (new_box, heap_value) = call(ctx);
    let heap_end = ctx.block().label.clone();
    ctx.block().br(&join_label);
    ctx.current_block = other_idx;
    let other_value;
    {
        // The shape directory first (`perry_probe_get_keyed`'s argument):
        // the store's hit path names no thread-local.
        let dir = crate::expr::agent_ptr::emit_agent_ptr_or(
            ctx,
            crate::runtime_abi::AGENT_PTR_SHAPE_DIR,
            "@PERRY_EMPTY_SHAPE_DIR",
        );
        let blk = ctx.block();
        let idx_double = blk.sitofp(I32, idx_i32, DOUBLE);
        other_value = blk.call(
            DOUBLE,
            "js_put_value_set_dynamic",
            &[
                (crate::types::PTR, &dir),
                (DOUBLE, arr_box),
                (DOUBLE, &idx_double),
                (DOUBLE, val_double),
                (I32, if strict { "1" } else { "0" }),
            ],
        );
        blk.br(&join_label);
    }
    // The directory read may end in its own join block (Apple TSD).
    let other_end = ctx.block_label(ctx.current_block);
    ctx.current_block = join_idx;
    let head = ctx
        .block()
        .phi(DOUBLE, &[(&new_box, &heap_end), (arr_box, &other_end)]);
    let kept = ctx.block().phi(
        DOUBLE,
        &[(&heap_value, &heap_end), (&other_value, &other_end)],
    );
    (head, kept)
}

#[cfg(test)]
#[path = "packed_loop_untyped_store_tests.rs"]
mod packed_loop_untyped_store_tests;
#[cfg(test)]
#[path = "index_set_static_key_tests.rs"]
mod static_key_tests;
