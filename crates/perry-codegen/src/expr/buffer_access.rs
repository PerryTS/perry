use crate::expr::i32_fast_path::I32LoweringFacts;
use crate::expr::record_value::ConversionRecord;
use crate::native_value::rep::BufferViewShape;
use anyhow::Result;
use perry_hir::Expr;

use crate::native_value::{
    BufferAccessFacts, BufferAccessMode, BufferAccessProof, BufferElem, BufferEndian,
    BufferIndexUnit, ExpectedNativeRep, LoweredValue, MaterializationReason,
};
use crate::rooting;
use crate::types::{DOUBLE, F32, I8, I16, I32, I64, PTR};

use super::{
    FnCtx, attach_buffer_view_facts, bounds_for_buffer_access_width, buffer_alias_metadata_suffix,
    buffer_view_lowered_value, can_lower_expr_as_i32, effective_alias_state_for_access,
    int_range_expr, is_numeric_expr, lower_expr, lower_expr_native,
};

#[derive(Debug, Clone, Copy)]
pub(crate) struct BufferAccessSpec {
    pub expr_kind: &'static str,
    pub buffer_expr_kind: &'static str,
    pub buffer_consumer: &'static str,
    pub access_consumer: &'static str,
    pub result_consumer: Option<&'static str>,
    pub width_bytes: u32,
    pub index_unit: BufferIndexUnit,
    pub element_width_bytes: u32,
    pub endian: BufferEndian,
    pub signed: bool,
    pub floating: bool,
}

impl BufferAccessSpec {
    pub(crate) fn uint8array_get() -> Self {
        Self {
            expr_kind: "Uint8ArrayGet",
            buffer_expr_kind: "Uint8ArrayGet.array",
            buffer_consumer: "Uint8ArrayGet.BufferView",
            access_consumer: "u8_load_zext_i32",
            result_consumer: Some("Uint8ArrayGet.native_i32"),
            width_bytes: 1,
            index_unit: BufferIndexUnit::Element,
            element_width_bytes: 1,
            endian: BufferEndian::Native,
            signed: false,
            floating: false,
        }
    }

    pub(crate) fn uint8array_set() -> Self {
        Self {
            expr_kind: "Uint8ArraySet",
            buffer_expr_kind: "Uint8ArraySet.array",
            buffer_consumer: "Uint8ArraySet.BufferView",
            access_consumer: "u8_store_trunc_i32",
            result_consumer: None,
            width_bytes: 1,
            index_unit: BufferIndexUnit::Element,
            element_width_bytes: 1,
            endian: BufferEndian::Native,
            signed: false,
            floating: false,
        }
    }

    pub(crate) fn buffer_index_get() -> Self {
        Self {
            expr_kind: "BufferIndexGet",
            buffer_expr_kind: "BufferIndexGet.buffer",
            buffer_consumer: "BufferIndexGet.BufferView",
            access_consumer: "u8_load_zext_i32",
            result_consumer: Some("BufferIndexGet.native_i32"),
            width_bytes: 1,
            index_unit: BufferIndexUnit::Byte,
            element_width_bytes: 1,
            endian: BufferEndian::Native,
            signed: false,
            floating: false,
        }
    }

    pub(crate) fn buffer_index_set() -> Self {
        Self {
            expr_kind: "BufferIndexSet",
            buffer_expr_kind: "BufferIndexSet.buffer",
            buffer_consumer: "BufferIndexSet.BufferView",
            access_consumer: "u8_store_trunc_i32",
            result_consumer: None,
            width_bytes: 1,
            index_unit: BufferIndexUnit::Byte,
            element_width_bytes: 1,
            endian: BufferEndian::Native,
            signed: false,
            floating: false,
        }
    }

    pub(crate) fn buffer_numeric_read(
        width_bytes: u32,
        endian: BufferEndian,
        signed: bool,
        floating: bool,
    ) -> Self {
        Self {
            expr_kind: "BufferNumericRead",
            buffer_expr_kind: "BufferNumericRead",
            buffer_consumer: "BufferNumericRead.BufferView",
            access_consumer: "BufferNumericRead.raw_load",
            result_consumer: None,
            width_bytes,
            index_unit: BufferIndexUnit::Byte,
            element_width_bytes: 1,
            endian,
            signed,
            floating,
        }
    }

    pub(crate) fn typed_array_get(
        expr_kind: &'static str,
        access_consumer: &'static str,
        result_consumer: &'static str,
        elem: BufferElem,
        element_width_bytes: u32,
        signed: bool,
        floating: bool,
    ) -> Self {
        let _ = elem;
        Self {
            expr_kind,
            buffer_expr_kind: "TypedArrayGet.array",
            buffer_consumer: "TypedArrayGet.BufferView",
            access_consumer,
            result_consumer: Some(result_consumer),
            width_bytes: element_width_bytes,
            index_unit: BufferIndexUnit::Element,
            element_width_bytes,
            endian: BufferEndian::Native,
            signed,
            floating,
        }
    }

    pub(crate) fn typed_array_set(
        expr_kind: &'static str,
        access_consumer: &'static str,
        elem: BufferElem,
        element_width_bytes: u32,
        signed: bool,
        floating: bool,
    ) -> Self {
        let _ = elem;
        Self {
            expr_kind,
            buffer_expr_kind: "TypedArraySet.array",
            buffer_consumer: "TypedArraySet.BufferView",
            access_consumer,
            result_consumer: None,
            width_bytes: element_width_bytes,
            index_unit: BufferIndexUnit::Element,
            element_width_bytes,
            endian: BufferEndian::Native,
            signed,
            floating,
        }
    }

    /// The view's elements are the ones this access names. The HIR spells an
    /// access by the declaration of its receiver, and the view has the kind of
    /// the array that was constructed: `const f: Uint8Array = new
    /// Float64Array(8) as any`.
    fn fits(&self, view: &crate::native_value::BufferViewSlot) -> bool {
        self.element_width_bytes == view.element_width_bytes
            && (view.elem != BufferElem::I8
                || (self.signed && matches!(self.index_unit, BufferIndexUnit::Element)))
    }

    pub(crate) fn bounds_width_units(&self) -> u32 {
        match self.index_unit {
            BufferIndexUnit::Byte => self.width_bytes.max(1),
            BufferIndexUnit::Element => 1,
        }
    }
}

pub(crate) struct BufferAccessEmission {
    pub data_ptr: String,
    pub len_i32: String,
    pub elem_ptr: String,
    pub alias_metadata: String,
    /// Join block of a [`OutOfBoundsArm::Skip`] access; the caller closes the
    /// in-bounds arm with [`finish_buffer_access`] after emitting the store.
    pub skip_join: Option<usize>,
}

/// What a native buffer access does when its index fails the bounds check.
///
/// The check itself is unconditional (see [`emit_buffer_access_pointer`]). The
/// arm only decides what the out-of-range path computes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum OutOfBoundsArm {
    /// A store: an integer-indexed typed-array `[[Set]]` outside `[0, length)`
    /// is a no-op, so the out-of-range arm jumps straight to the join.
    Skip,
    /// A load whose native result has no `undefined`: the proof that admitted
    /// the native read said the JS index is in range, so failing the check
    /// means the proof is wrong. Abort through the runtime's named internal
    /// error (`js_native_access_bounds_failed`) rather than read outside the
    /// buffer or fabricate an element value.
    Abort,
}

pub(crate) struct StoreResult {
    pub result: LoweredValue,
}

pub(crate) fn access_facts_for_spec(
    spec: BufferAccessSpec,
    view: &crate::native_value::BufferViewSlot,
    len_i32: Option<&str>,
) -> BufferAccessFacts {
    BufferAccessFacts {
        access_width_bytes: spec.width_bytes.max(1),
        index_unit: spec.index_unit,
        element_width_bytes: spec.element_width_bytes.max(1),
        endian: spec.endian,
        signed: spec.signed,
        floating: spec.floating,
        bounds_width_units: spec.bounds_width_units(),
        view_length: len_i32.map(str::to_string),
        view_byte_offset: view.view_byte_offset,
    }
}

// Both of these call `lower_expr_native(.., I32)` unconditionally: it makes the
// `can_lower_expr_as_i32` decision internally, so an outer check would be pure cost (a
// whole-subtree walk, not a shape check).

fn lower_index_i32_value(ctx: &mut FnCtx<'_>, index: &Expr) -> Result<LoweredValue> {
    let value = lower_expr_native(ctx, index, crate::native_value::ExpectedNativeRep::I32)?.value;
    Ok(LoweredValue::i32(value))
}

fn lower_value_i32(ctx: &mut FnCtx<'_>, value: &Expr) -> Result<String> {
    Ok(lower_expr_native(ctx, value, crate::native_value::ExpectedNativeRep::I32)?.value)
}

/// `PERRY_BYTE_STORE_TONUMBER=0` (also `off` / `false`) is main's byte store:
/// the value of `u8[i] = v` and `buf[i] = v` is the ToInt32 of its raw bits,
/// so an object, a string, a Boolean or a BigInt is stored as `0` with no
/// `valueOf` / `toString` / `Symbol.toPrimitive` call and no TypeError.
pub(crate) fn byte_store_tonumber_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| perry_hir::fact_flags::switch_on("PERRY_BYTE_STORE_TONUMBER"))
}

/// Does a byte store (`Uint8ArraySet`, `BufferIndexSet`) of `value` need the
/// spec's ToNumber before its ToInt32? Not when the store already takes it as
/// an exact int32 (`can_lower_integer_typed_array_store_value`) or the facts
/// prove it a canonical Number (`expr_produces_canonical_raw_f64`, the P3
/// claim): then the value's bits are the Number and the store is unchanged.
/// Any other value can be an object whose conversion runs program code (and
/// can detach or shrink the view), a string, a Boolean or a BigInt.
pub(crate) fn byte_store_value_needs_tonumber(ctx: &FnCtx<'_>, value: &Expr) -> bool {
    byte_store_tonumber_on()
        && !can_lower_integer_typed_array_store_value(ctx, value)
        && !crate::type_analysis::expr_produces_canonical_raw_f64(ctx, value)
}

/// Does a store of `value` into `view` take the native element store (no
/// runtime call)? The value gate of [`lower_typed_array_store`]; the loop
/// region planner asks it before it plans a view store bare.
pub(crate) fn typed_array_store_value_is_native(
    ctx: &FnCtx<'_>,
    view: &crate::native_value::BufferViewSlot,
    value: &Expr,
) -> bool {
    if typed_array_set_spec(view).is_none() {
        return false;
    }
    match view.elem {
        BufferElem::I8
        | BufferElem::U8
        | BufferElem::I16
        | BufferElem::U16
        | BufferElem::I32
        | BufferElem::U32 => can_lower_integer_typed_array_store_value(ctx, value),
        BufferElem::F32 | BufferElem::F64 => crate::codegen::typed_arg_is_guard_candidate(
            ctx,
            crate::codegen::TypedParamRep::F64,
            value,
        ),
        _ => true,
    }
}

pub(crate) fn can_lower_integer_typed_array_store_value(ctx: &FnCtx<'_>, value: &Expr) -> bool {
    can_lower_expr_as_i32(
        value,
        I32LoweringFacts {
            i32_slots: &ctx.i32_counter_slots,
            flat_const_arrays: ctx.flat_const_arrays,
            array_row_aliases: &ctx.array_row_aliases,
            integer_locals: ctx.native_facts.integer_locals(),
            const_number_locals: &ctx.const_number_locals,
            clamp3_fns: ctx.clamp3_functions,
            clamp_u8_fns: ctx.clamp_u8_functions,
            integer_returning_fns: ctx.integer_returning_functions,
            i32_identity_fns: ctx.i32_identity_functions,
            unsigned_locals: ctx.unsigned_i32_locals,
        },
    ) || int_range_expr(ctx, value)
        .is_some_and(|range| range.min >= i32::MIN as i64 && range.max <= i32::MAX as i64)
}

/// Can this access take the native buffer-view path without executing a
/// runtime call while evaluating its receiver or index?
///
/// This is the read-only counterpart of [`lower_buffer_access_proof`].  The
/// rooting classifier uses it for nested byte reads in a store RHS: when a
/// proven `buf[i]` load is call-free, evaluating `(buf[i] + 1) & 255` cannot
/// collect and therefore cannot stale the cached view used by the enclosing
/// `buf[i] = ...` store.  Keep the eligibility checks in lockstep with the
/// lowering below; a false negative only loses the store fast path, while a
/// false positive could reuse a stale external-view cache.
pub(crate) fn can_lower_buffer_access_without_calls(
    ctx: &FnCtx<'_>,
    buffer_expr: &Expr,
    index_expr: &Expr,
    spec: BufferAccessSpec,
) -> bool {
    if ctx.disable_buffer_fast_path {
        return false;
    }

    let (buffer_local_id, view) = match buffer_expr {
        Expr::LocalGet(id) => match ctx.receiver_descriptors.buffer_view(id) {
            Some(view) => (*id, view),
            None => return false,
        },
        _ => return false,
    };
    if !view.pointer_state.is_stable() || !spec.fits(view) {
        return false;
    }
    if !view.storage_inline_proven && rooting::operand_may_collect(ctx, index_expr) {
        return false;
    }
    if ctx.closure_captures.contains_key(&buffer_local_id)
        || matches!(
            ctx.buffer_hazard_reasons.get(&buffer_local_id),
            Some(MaterializationReason::ClosureCapture)
        )
    {
        return false;
    }
    if !bounds_for_buffer_access_width(ctx, buffer_local_id, index_expr, spec.bounds_width_units())
        .allows_inbounds()
    {
        return false;
    }
    let alias = effective_alias_state_for_access(ctx, view);
    view.native_owned.is_none() || alias.allows_noalias()
}

pub(crate) fn lower_buffer_access_proof(
    ctx: &mut FnCtx<'_>,
    buffer_expr: &Expr,
    index_expr: &Expr,
    spec: BufferAccessSpec,
) -> Result<Option<BufferAccessProof>> {
    if ctx.disable_buffer_fast_path {
        return Ok(None);
    }

    let (buffer_local_id, view) = match buffer_expr {
        Expr::LocalGet(id) => match ctx.receiver_descriptors.buffer_view(id).cloned() {
            Some(view) => (*id, view),
            None => return Ok(None),
        },
        _ => return Ok(None),
    };
    if !view.pointer_state.is_stable() || !spec.fits(&view) {
        return Ok(None);
    }

    // A view over an ArrayBuffer or NativeArena owner holds a raw data pointer
    // in `data_slot` that was resolved from its owner. Detach, resize and
    // native-arena disposal change the owner, not that compiler-created
    // alloca. If evaluating the index can collect or re-enter user code,
    // decline before evaluating anything; the caller's dynamic path keeps the
    // receiver rooted and resolves its current backing at the consuming call.
    // Fresh inline Buffer/TypedArray storage is explicitly non-movable, so its
    // hot native path remains eligible.
    if !view.storage_inline_proven && rooting::operand_may_collect(ctx, index_expr) {
        return Ok(None);
    }

    // A closure-captured buffer local is hazardous even before any escape
    // walk stamped `buffer_hazard_reasons` — the closure may mutate/realloc
    // the buffer between the proof and the access. Consult the capture map
    // directly (mirroring `buffer_access_materialization_reason`) and persist
    // the decision so later gates agree.
    if ctx.closure_captures.contains_key(&buffer_local_id)
        || matches!(
            ctx.buffer_hazard_reasons.get(&buffer_local_id),
            Some(MaterializationReason::ClosureCapture)
        )
    {
        ctx.buffer_hazard_reasons
            .entry(buffer_local_id)
            .or_insert(MaterializationReason::ClosureCapture);
        return Ok(None);
    }

    let bounds =
        bounds_for_buffer_access_width(ctx, buffer_local_id, index_expr, spec.bounds_width_units());
    if !bounds.allows_inbounds() {
        return Ok(None);
    }

    let alias = effective_alias_state_for_access(ctx, &view);
    if view.native_owned.is_some() && !alias.allows_noalias() {
        ctx.buffer_hazard_reasons
            .entry(buffer_local_id)
            .or_insert(MaterializationReason::MutableAlias);
        return Ok(None);
    }
    let index = lower_index_i32_value(ctx, index_expr)?;
    let index_window = crate::collectors::static_index_window(index_expr).filter(|&(lo, hi)| {
        // The window may be wider than the range that proved the bounds:
        // `32 & 3` has the window [0, 32]. Then the index itself is checked.
        let end = hi + i64::from(spec.bounds_width_units());
        lo >= 0
            && hi <= i64::from(i32::MAX)
            && !matches!(view.length_source,
                    Some(crate::native_value::LengthSource::Constant(len)) if end > len)
    });
    let access_mode = BufferAccessMode::UncheckedNative;
    let may_emit_inbounds =
        matches!(access_mode, BufferAccessMode::UncheckedNative) && bounds.allows_inbounds();
    let may_emit_noalias = matches!(access_mode, BufferAccessMode::UncheckedNative)
        && alias.allows_noalias()
        && view.scope_idx.is_some();
    Ok(Some(BufferAccessProof {
        buffer_local_id,
        view: view.clone(),
        index,
        index_window,
        access_mode,
        bounds,
        facts: access_facts_for_spec(spec, &view, None),
        alias,
        may_emit_inbounds,
        may_emit_noalias,
    }))
}

/// Emit the bounds check and element pointer of a proven native buffer access,
/// and before them, for an arena view, the test that its arena is not disposed.
///
/// The bounds proof that admitted this access (`lower_buffer_access_proof`) is
/// a fact about the JS index value: loop-guard, counter-range and interval
/// facts all reason in exact arithmetic. The address is computed from the
/// lowered i32 index, a representation of that value. The two agree only while
/// the representation is exact, so the proof decides which lowering to use and
/// never removes the check on the i32 that becomes the address: the check is a
/// real branch on every access, and the optimizer drops it where the IR itself
/// proves it.
///
/// The check is unsigned, so a negative i32 fails it like any index at or past
/// the length, and it is done in i64, so `index + width` cannot wrap. Two
/// facts let it be loop-invariant where they hold, neither of them about the
/// index's provenance: an index built only from literals and wrapping
/// operators lies in its static window for any operand, so `window_hi` is
/// tested in its place; and a fixed-length view of constant length is tested
/// against that constant.
pub(crate) fn emit_buffer_access_pointer(
    ctx: &mut FnCtx<'_>,
    proof: &BufferAccessProof,
    spec: BufferAccessSpec,
    oob: OutOfBoundsArm,
) -> Result<BufferAccessEmission> {
    super::require_arena_alive(ctx, proof.buffer_local_id, &proof.view)?;
    let blk = ctx.block();
    let data_ptr = blk.load(PTR, &proof.view.data_slot);
    let len_i32 = if let Some(length_slot) = proof.view.length_slot.as_ref() {
        blk.load(I32, length_slot)
    } else if let Some(crate::native_value::LengthSource::Constant(len)) = proof.view.length_source
    {
        len.to_string()
    } else {
        unreachable!("a byte view must carry its receiver length independently of its data pointer")
    };
    let bounds_width_units = spec.bounds_width_units();
    let index_i64 = blk.zext(I32, &proof.index.value, I64);
    if matches!(
        proof.bounds,
        crate::native_value::BoundsState::Proven {
            proof: crate::native_value::BoundsProof::EntryGuard
        }
    ) {
        // Checked once, at the entry of this loop copy, on the actual values.
        let byte_index = if spec.element_width_bytes > 1 {
            blk.mul(I64, &index_i64, &spec.element_width_bytes.to_string())
        } else {
            index_i64
        };
        let elem_ptr = blk.gep_inbounds(I8, &data_ptr, &[(I64, &byte_index)]);
        let alias_metadata = if proof.may_emit_noalias {
            buffer_alias_metadata_suffix(proof.view.scope_idx.expect("scope for noalias proof"))
        } else {
            String::new()
        };
        return Ok(BufferAccessEmission {
            data_ptr,
            len_i32,
            elem_ptr,
            alias_metadata,
            skip_join: None,
        });
    }
    let len_i64 = match (&proof.view.length_source, proof.view.length_fixed) {
        (Some(crate::native_value::LengthSource::Constant(len)), true) => len.to_string(),
        _ => blk.zext(I32, &len_i32, I64),
    };
    let checked_end = match proof.index_window {
        Some((_, hi)) => (hi + i64::from(bounds_width_units)).to_string(),
        None => blk.add(I64, &index_i64, &bounds_width_units.to_string()),
    };
    let in_bounds = blk.icmp_ule(I64, &checked_end, &len_i64);
    let in_idx = ctx.new_block("bufacc.inbounds");
    let oob_idx = ctx.new_block("bufacc.oob");
    let in_label = ctx.block_label(in_idx);
    let oob_label = ctx.block_label(oob_idx);
    ctx.block().cond_br(&in_bounds, &in_label, &oob_label);
    ctx.current_block = oob_idx;
    let skip_join = match oob {
        OutOfBoundsArm::Skip => {
            let join_idx = ctx.new_block("bufacc.join");
            let join_label = ctx.block_label(join_idx);
            ctx.block().br(&join_label);
            Some(join_idx)
        }
        OutOfBoundsArm::Abort => {
            ctx.block().call_void(
                "js_native_access_bounds_failed",
                &[(I32, &proof.index.value), (I32, &len_i32)],
            );
            ctx.block().unreachable();
            None
        }
    };
    ctx.current_block = in_idx;
    let blk = ctx.block();
    // In bounds, `index < length <= i32::MAX`, so the zero-extended index is
    // the element index and the byte offset fits i64 for every element width.
    let byte_index = if spec.element_width_bytes > 1 {
        blk.mul(I64, &index_i64, &spec.element_width_bytes.to_string())
    } else {
        index_i64
    };
    let elem_ptr = blk.gep_inbounds(I8, &data_ptr, &[(I64, &byte_index)]);
    let alias_metadata = if proof.may_emit_noalias {
        buffer_alias_metadata_suffix(proof.view.scope_idx.expect("scope for noalias proof"))
    } else {
        String::new()
    };
    Ok(BufferAccessEmission {
        data_ptr,
        len_i32,
        elem_ptr,
        alias_metadata,
        skip_join,
    })
}

/// Close the in-bounds arm of an [`OutOfBoundsArm::Skip`] access: branch to
/// the join the out-of-range arm already targets and continue there.
pub(crate) fn finish_buffer_access(ctx: &mut FnCtx<'_>, emission: &BufferAccessEmission) {
    if let Some(join_idx) = emission.skip_join {
        let join_label = ctx.block_label(join_idx);
        ctx.block().br(&join_label);
        ctx.current_block = join_idx;
    }
}

fn record_buffer_view(
    ctx: &mut FnCtx<'_>,
    proof: &BufferAccessProof,
    emission: &BufferAccessEmission,
    spec: BufferAccessSpec,
) {
    let buffer_value = buffer_view_lowered_value(
        &emission.data_ptr,
        &emission.len_i32,
        BufferViewShape {
            elem: proof.view.elem.clone(),
            element_width_bytes: proof.view.element_width_bytes,
            index_unit: proof.view.index_unit,
            view_byte_offset: proof.view.view_byte_offset,
            length_offset_from_data: proof.view.length_offset_from_data,
            bounds: proof.bounds.clone(),
            alias: proof.alias.clone(),
        },
    );
    let facts = access_facts_for_spec(spec, &proof.view, Some(&emission.len_i32));
    ctx.record_lowered_value_with_access_mode_and_conversion(
        spec.buffer_expr_kind,
        Some(proof.buffer_local_id),
        spec.buffer_consumer,
        &buffer_value,
        ConversionRecord {
            bounds_state: Some(proof.bounds.clone()),
            alias_state: Some(proof.alias.clone()),
            access_mode: Some(proof.access_mode),
            materialization_reason: None,
            scalar_conversion: None,
            buffer_access: Some(facts),
            emitted_inbounds: proof.may_emit_inbounds,
            emitted_noalias: proof.may_emit_noalias,
            notes: vec![format!("elem={:?}", proof.view.elem)],
        },
    );
    attach_buffer_view_facts(ctx, &proof.view);
}

pub(crate) fn lower_buffer_load(
    ctx: &mut FnCtx<'_>,
    buffer_expr: &Expr,
    index_expr: &Expr,
    spec: BufferAccessSpec,
) -> Result<Option<LoweredValue>> {
    let Some(proof) = lower_buffer_access_proof(ctx, buffer_expr, index_expr, spec)? else {
        return Ok(None);
    };
    let emission = emit_buffer_access_pointer(ctx, &proof, spec, OutOfBoundsArm::Abort)?;
    let byte_val = ctx.block().fresh_reg();
    ctx.block().emit_raw(format!(
        "{} = load i8, ptr {}{}",
        byte_val, emission.elem_ptr, emission.alias_metadata
    ));
    let result_i32 = ctx.block().zext(I8, &byte_val, I32);
    record_buffer_view(ctx, &proof, &emission, spec);
    let u8_value = LoweredValue::u8(byte_val);
    let facts = access_facts_for_spec(spec, &proof.view, Some(&emission.len_i32));
    ctx.record_lowered_value_with_access_mode_and_conversion(
        spec.expr_kind,
        Some(proof.buffer_local_id),
        spec.access_consumer,
        &u8_value,
        ConversionRecord {
            bounds_state: Some(proof.bounds.clone()),
            alias_state: Some(proof.alias.clone()),
            access_mode: Some(proof.access_mode),
            materialization_reason: None,
            scalar_conversion: None,
            buffer_access: Some(facts),
            emitted_inbounds: proof.may_emit_inbounds,
            emitted_noalias: proof.may_emit_noalias,
            notes: vec![format!("zext_to={}", result_i32)],
        },
    );
    attach_buffer_view_facts(ctx, &proof.view);
    let result = LoweredValue::i32(result_i32);
    if let Some(consumer) = spec.result_consumer {
        let facts = access_facts_for_spec(spec, &proof.view, Some(&emission.len_i32));
        ctx.record_lowered_value_with_access_mode_and_conversion(
            spec.expr_kind,
            Some(proof.buffer_local_id),
            consumer,
            &result,
            ConversionRecord {
                bounds_state: Some(proof.bounds.clone()),
                alias_state: Some(proof.alias.clone()),
                access_mode: Some(proof.access_mode),
                materialization_reason: None,
                scalar_conversion: None,
                buffer_access: Some(facts),
                emitted_inbounds: false,
                emitted_noalias: false,
                notes: Vec::new(),
            },
        );
        attach_buffer_view_facts(ctx, &proof.view);
    }
    Ok(Some(result))
}

pub(crate) fn lower_buffer_store(
    ctx: &mut FnCtx<'_>,
    buffer_expr: &Expr,
    index_expr: &Expr,
    value_expr: &Expr,
    spec: BufferAccessSpec,
) -> Result<Option<StoreResult>> {
    let view = match buffer_expr {
        Expr::LocalGet(id) => ctx.receiver_descriptors.buffer_view(id),
        _ => None,
    };
    // This store truncates, and a clamped array's does not.
    if view.is_some_and(|view| view.elem != BufferElem::U8) {
        return Ok(None);
    }
    // Same cached-view rule as `lower_buffer_access_proof`, applied before the
    // index is lowered: returning `None` afterward would make the caller's
    // fallback evaluate the index twice. Inline-owned storage is non-movable;
    // view storage must use the dynamic path when the RHS can collect.
    if view.is_some_and(|view| !view.storage_inline_proven)
        && rooting::operand_may_collect(ctx, value_expr)
    {
        return Ok(None);
    }
    // The inline store takes the value as a native int32: a value that needs
    // ToNumber (which runs program code that can detach or shrink the view)
    // takes the checked store, which converts before its bounds test.
    if byte_store_value_needs_tonumber(ctx, value_expr) {
        return Ok(None);
    }
    let Some(proof) = lower_buffer_access_proof(ctx, buffer_expr, index_expr, spec)? else {
        return Ok(None);
    };
    // #7640 section E audit: `proof` contains stable slot metadata and the
    // lowered native index, not a receiver JSValue or raw backing-store
    // pointer. The precheck above excludes movable/external views when the RHS
    // collects; for inline-owned storage, lower the RHS before
    // `emit_buffer_access_pointer` loads the non-movable pointer.
    //
    // A Number that is not an exact int32 is stored as its ToInt32, but the
    // assignment evaluates to the Number itself: `(u8[i] = s.charCodeAt(9))`
    // is NaN, not the stored 0.
    let (val_i32, raw_value) = if !byte_store_tonumber_on()
        || can_lower_integer_typed_array_store_value(ctx, value_expr)
    {
        (lower_value_i32(ctx, value_expr)?, None)
    } else {
        let v = lower_expr(ctx, value_expr)?;
        (ctx.toint32_wrap(&v), Some(v))
    };
    let emission = emit_buffer_access_pointer(ctx, &proof, spec, OutOfBoundsArm::Skip)?;
    let byte_val = ctx.block().trunc(I32, &val_i32, I8);
    ctx.block().emit_raw(format!(
        "store i8 {}, ptr {}{}",
        byte_val, emission.elem_ptr, emission.alias_metadata
    ));
    finish_buffer_access(ctx, &emission);
    record_buffer_view(ctx, &proof, &emission, spec);
    let stored = LoweredValue::u8(byte_val);
    let facts = access_facts_for_spec(spec, &proof.view, Some(&emission.len_i32));
    ctx.record_lowered_value_with_access_mode_and_conversion(
        spec.expr_kind,
        Some(proof.buffer_local_id),
        spec.access_consumer,
        &stored,
        ConversionRecord {
            bounds_state: Some(proof.bounds.clone()),
            alias_state: Some(proof.alias.clone()),
            access_mode: Some(proof.access_mode),
            materialization_reason: None,
            scalar_conversion: None,
            buffer_access: Some(facts),
            emitted_inbounds: proof.may_emit_inbounds,
            emitted_noalias: proof.may_emit_noalias,
            notes: vec![format!("source_i32={}", val_i32)],
        },
    );
    attach_buffer_view_facts(ctx, &proof.view);
    let result = match raw_value {
        Some(v) => LoweredValue::f64(v),
        None => LoweredValue::i32(val_i32.clone()),
    };
    Ok(Some(StoreResult { result }))
}

fn typed_array_get_spec(view: &crate::native_value::BufferViewSlot) -> Option<BufferAccessSpec> {
    let (access_consumer, result_consumer, signed, floating) = match view.elem {
        BufferElem::I8 => ("i8_load_sext_i32", "TypedArrayGet.native_i32", true, false),
        BufferElem::U8 | BufferElem::U8Clamped => {
            ("u8_load_zext_i32", "TypedArrayGet.native_i32", false, false)
        }
        BufferElem::I16 => ("i16_load_sext_i32", "TypedArrayGet.native_i32", true, false),
        BufferElem::U16 => (
            "u16_load_zext_u32",
            "TypedArrayGet.native_u32",
            false,
            false,
        ),
        BufferElem::I32 => ("i32_load", "TypedArrayGet.native_i32", true, false),
        BufferElem::U32 => ("u32_load", "TypedArrayGet.native_u32", false, false),
        BufferElem::F32 => ("f32_load", "TypedArrayGet.native_f32", false, true),
        BufferElem::F64 => ("f64_load", "TypedArrayGet.native_f64", false, true),
    };
    Some(BufferAccessSpec::typed_array_get(
        "TypedArrayGet",
        access_consumer,
        result_consumer,
        view.elem.clone(),
        view.element_width_bytes,
        signed,
        floating,
    ))
}

fn typed_array_set_spec(view: &crate::native_value::BufferViewSlot) -> Option<BufferAccessSpec> {
    let (access_consumer, signed, floating) = match view.elem {
        BufferElem::I8 => ("i8_store_trunc_i32", true, false),
        BufferElem::U8 => ("u8_store_trunc_i32", false, false),
        BufferElem::U8Clamped => return None,
        BufferElem::I16 => ("i16_store_trunc_i32", true, false),
        BufferElem::U16 => ("u16_store_trunc_i32", false, false),
        BufferElem::I32 => ("i32_store", true, false),
        BufferElem::U32 => ("u32_store", false, false),
        BufferElem::F32 => ("f32_store", false, true),
        BufferElem::F64 => ("f64_store", false, true),
    };
    Some(BufferAccessSpec::typed_array_set(
        "TypedArraySet",
        access_consumer,
        view.elem.clone(),
        view.element_width_bytes,
        signed,
        floating,
    ))
}

pub(crate) fn lower_typed_array_load(
    ctx: &mut FnCtx<'_>,
    array_expr: &Expr,
    index_expr: &Expr,
) -> Result<Option<LoweredValue>> {
    let view = match array_expr {
        Expr::LocalGet(id) => match ctx.receiver_descriptors.buffer_view(id).cloned() {
            Some(view) if view.index_unit == BufferIndexUnit::Element => view,
            _ => return Ok(None),
        },
        _ => return Ok(None),
    };
    if !view.alias.allows_noalias() || view.scope_idx.is_none() {
        return Ok(None);
    }
    let Some(spec) = typed_array_get_spec(&view) else {
        return Ok(None);
    };
    let Some(proof) = lower_buffer_access_proof(ctx, array_expr, index_expr, spec)? else {
        return Ok(None);
    };
    let emission = emit_buffer_access_pointer(ctx, &proof, spec, OutOfBoundsArm::Abort)?;
    let result = {
        let blk = ctx.block();
        macro_rules! load_raw {
            ($ty:expr_2021) => {{
                let raw = blk.fresh_reg();
                blk.emit_raw(format!(
                    "{} = load {}, ptr {}{}",
                    raw, $ty, emission.elem_ptr, emission.alias_metadata
                ));
                raw
            }};
        }
        match proof.view.elem {
            BufferElem::I8 => {
                let raw = load_raw!(I8);
                LoweredValue::i32(blk.sext(I8, &raw, I32))
            }
            BufferElem::U8 | BufferElem::U8Clamped => {
                let raw = load_raw!(I8);
                LoweredValue::i32(blk.zext(I8, &raw, I32))
            }
            BufferElem::I16 => {
                let raw = load_raw!(I16);
                LoweredValue::i32(blk.sext(I16, &raw, I32))
            }
            BufferElem::U16 => {
                let raw = load_raw!(I16);
                LoweredValue::u32(blk.zext(I16, &raw, I32))
            }
            BufferElem::I32 => LoweredValue::i32(load_raw!(I32)),
            BufferElem::U32 => LoweredValue::u32(load_raw!(I32)),
            BufferElem::F32 => LoweredValue::f32(load_raw!(F32)),
            BufferElem::F64 => LoweredValue::f64(load_raw!(DOUBLE)),
        }
    };
    record_buffer_view(ctx, &proof, &emission, spec);
    let facts = access_facts_for_spec(spec, &proof.view, Some(&emission.len_i32));
    ctx.record_lowered_value_with_access_mode_and_conversion(
        spec.expr_kind,
        Some(proof.buffer_local_id),
        spec.result_consumer.unwrap_or("TypedArrayGet.native_value"),
        &result,
        ConversionRecord {
            bounds_state: Some(proof.bounds.clone()),
            alias_state: Some(proof.alias.clone()),
            access_mode: Some(proof.access_mode),
            materialization_reason: None,
            scalar_conversion: None,
            buffer_access: Some(facts),
            emitted_inbounds: proof.may_emit_inbounds,
            emitted_noalias: proof.may_emit_noalias,
            notes: vec![format!("elem={:?}", proof.view.elem)],
        },
    );
    attach_buffer_view_facts(ctx, &proof.view);
    Ok(Some(result))
}

/// Numeric-context sink for a buffer-view-tracked typed-array element read.
///
/// `ta_param_f64_read::checked_typed_array_f64_kind` declines outright for a
/// receiver tracked by a buffer-view descriptor — its own doc comment says the
/// tracked view "owns this receiver via its own (stronger-bounds) native
/// path", i.e. [`lower_typed_array_load`] above. That path is real (the
/// general, non-arithmetic `IndexGet` dispatch already calls it), but until
/// now nothing routed an ARITHMETIC-operand read through it: the "don't
/// shadow" exclusion only stops the WEAKER guarded tier from running, it does
/// not on its own get a number-context caller to the STRONGER one, so the
/// read fell through the number-context helpers to the generic `lower_expr`
/// path with `fallback_coerced = false`. `expr_may_return_boxed_value_from_
/// raw_f64_fallback`'s `IndexGet` arm cannot tell which concrete lowering a
/// given call site will take — it only sees "numeric typed array class",
/// which can ALSO resolve to the boxed `js_typed_array_get` / `js_dyn_index_
/// get` fallbacks — so it conservatively answers "may be boxed" and the
/// arithmetic caller inserted a redundant `js_number_coerce` on every proven
/// in-bounds element.
///
/// [`lower_typed_array_load`] either produces a value from a proven in-bounds
/// native load (bounds, alias and view-tracking all checked by `lower_buffer_
/// access_proof`) — which is a real double or int/float widened to one, NEVER
/// a NaN-boxed fallback bit pattern — or declines (unproven bounds, mutable
/// alias, not width-tracked, or not `BufferIndexUnit::Element`), in which
/// case the caller keeps trying its other, coercion-aware tiers exactly as
/// before this function existed. So a `Some` here never needs the residual
/// coerce; the caller should treat it exactly like the guarded-tier hit above
/// it (`fallback_coerced = true`).
pub(crate) fn try_lower_typed_array_f64_read_for_number_context(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
) -> Result<Option<String>> {
    let Some(lowered) = lower_typed_array_load(ctx, object, index)? else {
        return Ok(None);
    };
    Ok(super::native_number_to_f64(ctx, &lowered))
}

pub(crate) fn lower_typed_array_store(
    ctx: &mut FnCtx<'_>,
    array_expr: &Expr,
    index_expr: &Expr,
    value_expr: &Expr,
) -> Result<Option<StoreResult>> {
    let view = match array_expr {
        Expr::LocalGet(id) => match ctx.receiver_descriptors.buffer_view(id).cloned() {
            Some(view) if view.index_unit == BufferIndexUnit::Element => view,
            _ => return Ok(None),
        },
        _ => return Ok(None),
    };
    if !view.alias.allows_noalias() || view.scope_idx.is_none() {
        return Ok(None);
    }
    if !typed_array_store_value_is_native(ctx, &view, value_expr) {
        return Ok(None);
    }
    let Some(spec) = typed_array_set_spec(&view) else {
        return Ok(None);
    };
    // `data_slot` is a raw cached pointer. It is stable across a collecting RHS
    // only for fresh inline typed-array storage; ArrayBuffer and native-arena
    // views must fall back before either index or value is evaluated.
    if !view.storage_inline_proven && rooting::operand_may_collect(ctx, value_expr) {
        return Ok(None);
    }

    // Decided before the index is evaluated.
    let expected = match view.elem {
        BufferElem::I8 | BufferElem::U8 | BufferElem::I16 | BufferElem::U16 | BufferElem::I32 => {
            ExpectedNativeRep::I32
        }
        BufferElem::U32 => ExpectedNativeRep::U32,
        BufferElem::F32 | BufferElem::F64 => ExpectedNativeRep::F64,
        BufferElem::U8Clamped => return Ok(None),
    };
    let Some(proof) = lower_buffer_access_proof(ctx, array_expr, index_expr, spec)? else {
        return Ok(None);
    };
    // #7640 section E: do not derive `data_ptr` / `elem_ptr` until after the
    // RHS has been evaluated. A numeric RHS can still be a call, and a raw
    // backing-store pointer cannot be repaired by the JSValue rooting API.
    // The gates above guarantee this is inline-owned, non-movable storage when
    // the RHS collects, so loading the slot here does not reuse a GC-stale view
    // backing pointer.
    // A declaration may nominate the floating store route, but the bytes we
    // write must come from the live value. `lower_expr_native(F64)` still has
    // legacy source-type fast paths, so annotation-only candidates are boxed
    // and explicitly ToNumber-coerced here before a raw backing-store write.
    let result = if matches!(proof.view.elem, BufferElem::F32 | BufferElem::F64)
        && !is_numeric_expr(ctx, value_expr)
    {
        let boxed = lower_expr(ctx, value_expr)?;
        let coerced = ctx
            .block()
            .call(DOUBLE, "js_number_coerce", &[(DOUBLE, &boxed)]);
        LoweredValue::f64(coerced)
    } else {
        lower_expr_native(ctx, value_expr, expected)?
    };
    let emission = emit_buffer_access_pointer(ctx, &proof, spec, OutOfBoundsArm::Skip)?;
    let stored = match proof.view.elem {
        BufferElem::I8 | BufferElem::U8 => {
            let byte = ctx.block().trunc(I32, &result.value, I8);
            ctx.block().emit_raw(format!(
                "store i8 {}, ptr {}{}",
                byte, emission.elem_ptr, emission.alias_metadata
            ));
            LoweredValue::u8(byte)
        }
        BufferElem::I16 | BufferElem::U16 => {
            let half = ctx.block().trunc(I32, &result.value, I16);
            ctx.block().emit_raw(format!(
                "store i16 {}, ptr {}{}",
                half, emission.elem_ptr, emission.alias_metadata
            ));
            LoweredValue::i32(result.value.clone())
        }
        BufferElem::I32 => {
            ctx.block().emit_raw(format!(
                "store i32 {}, ptr {}{}",
                result.value, emission.elem_ptr, emission.alias_metadata
            ));
            LoweredValue::i32(result.value.clone())
        }
        BufferElem::U32 => {
            ctx.block().emit_raw(format!(
                "store i32 {}, ptr {}{}",
                result.value, emission.elem_ptr, emission.alias_metadata
            ));
            LoweredValue::u32(result.value.clone())
        }
        BufferElem::F32 => {
            let narrow = ctx.block().fptrunc(DOUBLE, &result.value, F32);
            ctx.block().emit_raw(format!(
                "store float {}, ptr {}{}",
                narrow, emission.elem_ptr, emission.alias_metadata
            ));
            LoweredValue::f32(narrow)
        }
        BufferElem::F64 => {
            ctx.block().emit_raw(format!(
                "store double {}, ptr {}{}",
                result.value, emission.elem_ptr, emission.alias_metadata
            ));
            LoweredValue::f64(result.value.clone())
        }
        BufferElem::U8Clamped => unreachable!("U8Clamped declined before the access was emitted"),
    };
    finish_buffer_access(ctx, &emission);
    record_buffer_view(ctx, &proof, &emission, spec);
    let facts = access_facts_for_spec(spec, &proof.view, Some(&emission.len_i32));
    ctx.record_lowered_value_with_access_mode_and_conversion(
        spec.expr_kind,
        Some(proof.buffer_local_id),
        spec.access_consumer,
        &stored,
        ConversionRecord {
            bounds_state: Some(proof.bounds.clone()),
            alias_state: Some(proof.alias.clone()),
            access_mode: Some(proof.access_mode),
            materialization_reason: None,
            scalar_conversion: None,
            buffer_access: Some(facts),
            emitted_inbounds: proof.may_emit_inbounds,
            emitted_noalias: proof.may_emit_noalias,
            notes: vec![format!("elem={:?}", proof.view.elem)],
        },
    );
    attach_buffer_view_facts(ctx, &proof.view);
    Ok(Some(StoreResult { result }))
}
