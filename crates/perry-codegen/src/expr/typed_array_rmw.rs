//! Guarded direct read-modify-write for a numeric typed-array element.
//!
//! R-TA-KIND-RMW (`try_lower_kind`) comes first: a receiver whose element
//! kind is selected takes the kind-specialised arm shared with `x[k]++`
//! (`typed_element::emit_rmw_load` / `rmw_compute` / `emit_rmw_store`) for
//! every Number operator. The Uint32 `+` arm below remains for the receivers
//! that selection does not serve (tracked views).
//!
//! Compound computed assignments are deliberately lowered through immutable
//! base/key temporaries by the HIR (`hoist_compound_member_assign`).  That
//! preserves JavaScript's once-only reference evaluation, but it also hides a
//! specialized-entry `TaPtr` behind an `Any`-typed exact alias and turns
//! `values[key] += rhs` into three independently-lowered operations.  Each
//! operation then loses a different part of the representation proof.
//!
//! This module recognizes the representation shape after those temporaries:
//!
//! ```text
//! base[key] = base[key] + numeric_rhs
//! ```
//!
//! when `base` and `key` are immutable locals and `base` traces through exact
//! local aliases to a Uint32Array candidate.  The runtime guard, rather than a
//! TypeScript annotation, proves pointer identity, owning storage, concrete
//! kind, an exact numeric index, and bounds.  Guard failure runs the unchanged
//! generic get/add/set lowering.  The RHS runs only after the direct load, and
//! the view/kind/bounds guard is checked again after the RHS; a failure there
//! performs only the pending set with the already-computed value, so user code
//! and abrupt completion are never repeated.

use crate::expr::record_value::AccessRecord;
use crate::expr::typed_element::RmwElement;
use anyhow::Result;
use perry_hir::{BinaryOp, Expr, UnaryOp};

use crate::rooting;

use crate::native_value::{
    BoundsState, BufferAccessMode, BufferElem, ExpectedNativeRep, LoweredValue,
    MaterializationReason,
};
use crate::types::{DOUBLE, I1, I32, I64, PTR};

use super::{FnCtx, lower_expr, lower_expr_native};

const UINT32_KIND: u64 = 5;

#[derive(Clone, Copy)]
struct Candidate<'a> {
    object: &'a Expr,
    index: &'a Expr,
    rhs: &'a Expr,
    receiver_id: u32,
}

fn enabled() -> bool {
    !matches!(
        std::env::var("PERRY_TYPED_ARRAY_RMW").as_deref(),
        Ok("0") | Ok("off") | Ok("false") | Ok("OFF") | Ok("FALSE")
    )
}

fn local_id(expr: &Expr) -> Option<u32> {
    match expr {
        Expr::LocalGet(id) => Some(*id),
        _ => None,
    }
}

fn exact_alias_root(ctx: &FnCtx<'_>, mut id: u32) -> u32 {
    // The alias map is fail-closed and normally acyclic.  Keep a small bound
    // anyway so corrupted/debug HIR cannot hang codegen.
    for _ in 0..64 {
        let Some(next) = ctx.local_value_aliases.get(&id).copied() else {
            break;
        };
        if next == id {
            break;
        }
        id = next;
    }
    id
}

fn receiver_is_uint32_candidate(ctx: &FnCtx<'_>, id: u32) -> Option<u32> {
    let root = exact_alias_root(ctx, id);
    if ctx
        .receiver_descriptors
        .buffer_view(root)
        .is_some_and(|view| matches!(view.elem, BufferElem::U32))
    {
        return Some(root);
    }
    matches!(
        ctx.local_type_hint(&root),
        Some(perry_hir::types::Type::Named(name)) if name == "Uint32Array"
    )
    .then_some(root)
}

fn match_shape<'a>(
    ctx: &FnCtx<'_>,
    object: &'a Expr,
    index: &'a Expr,
    value: &'a Expr,
) -> Option<(u32, &'a Expr)> {
    let (object_id, index_id) = (local_id(object)?, local_id(index)?);
    // These are the semantic condition that allows one reference snapshot to
    // replace the two syntactic reads.  The HIR-generated compound-assignment
    // temps satisfy it, and ordinary immutable user locals do too.
    if ctx.reassigned_locals.contains(&object_id) || ctx.reassigned_locals.contains(&index_id) {
        return None;
    }
    let Expr::Binary {
        op: BinaryOp::Add,
        left,
        right,
        ..
    } = value
    else {
        return None;
    };
    let (Expr::IndexGet {
        object: read_object,
        index: read_index,
        ..
    }
    | Expr::RegionOut {
        object: read_object,
        index: read_index,
        ..
    }) = left.as_ref()
    else {
        return None;
    };
    if local_id(read_object) != Some(object_id) || local_id(read_index) != Some(index_id) {
        return None;
    }
    Some((object_id, right))
}

fn record_rejection(ctx: &mut FnCtx<'_>, receiver_id: u32, reason: &str) {
    let rejected = LoweredValue::js_value("0.0".to_string());
    ctx.record_lowered_value_with_access_mode(
        "TypedArrayRmw",
        Some(receiver_id),
        "TypedArrayRmw.rejected",
        &rejected,
        AccessRecord {
            bounds_state: Some(BoundsState::Unknown),
            alias_state: None,
            access_mode: Some(BufferAccessMode::DynamicFallback),
            materialization_reason: Some(MaterializationReason::RuntimeApi),
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec![
                "typed_array_rmw=rejected".to_string(),
                format!("typed_array_rmw_rejection={reason}"),
            ],
        },
    );
}

/// Pointer/owning-storage/kind guard. Returns the unboxed header address
/// and the guard condition.  The address is used only on a passing edge.
fn proven_owner(ctx: &FnCtx<'_>, object: &Expr) -> Option<crate::native_value::BufferViewSlot> {
    super::proven_view_access::proven_view_receiver(ctx, object)
        .map(|(_, view)| view)
        .filter(|view| matches!(view.elem, BufferElem::U32))
}

fn emit_receiver_guard(ctx: &mut FnCtx<'_>, object: &Expr, object_box: &str) -> (String, String) {
    if proven_owner(ctx, object).is_some() {
        // Use the existing sealed-owner proof; no additional admission or
        // cached state is needed. Its rooted data slot also serves the RMW.
        return (super::unbox_to_i64(ctx.block(), object_box), "true".into());
    }
    super::byte_cell::owner_guard(
        ctx,
        object_box,
        super::byte_cell::brand_for_kind(UINT32_KIND as u8),
    )
}

fn emit_data_base(ctx: &mut FnCtx<'_>, object: &Expr, raw: &str, prefix: &str) -> String {
    if let Some(view) = proven_owner(ctx, object) {
        let data = ctx.block().load(PTR, &view.data_slot);
        return ctx.block().ptrtoint(&data, I64);
    }
    let word = super::byte_cell::header_word(ctx.block(), raw);
    super::byte_cell::owner_data(ctx, raw, &word, prefix)
}

fn emit_index_range_guard(ctx: &mut FnCtx<'_>, index_box: &str) -> String {
    // Ordered comparisons reject NaN and every NaN-boxed non-number.  The
    // upper bound makes the following fptosi-to-i64 defined.
    let ge_zero = ctx.block().fcmp("oge", index_box, "0.0");
    let below_u32_limit = ctx.block().fcmp("olt", index_box, "4294967296.0");
    ctx.block().and(I1, &ge_zero, &below_u32_limit)
}

fn emit_safe_toint32_range_guard(ctx: &mut FnCtx<'_>, value: &str) -> String {
    // LlBlock::toint32 implements truncation/modulo through an intermediate
    // i64.  LLVM fptosi is poison outside the signed-i64 range, so unusually
    // large finite sums (and NaN/Infinity) take the set-only semantic fallback
    // instead.  The common Uint32 accumulator stays wholly inline.
    let above_min = ctx.block().fcmp("oge", value, "-9223372036854775808.0");
    let below_max = ctx.block().fcmp("olt", value, "9223372036854775808.0");
    ctx.block().and(I1, &above_min, &below_max)
}

fn emit_exact_and_bounds_guard(
    ctx: &mut FnCtx<'_>,
    raw: &str,
    index_box: &str,
) -> (String, String) {
    let index_i64 = ctx.block().fptosi(DOUBLE, index_box, I64);
    let roundtrip = ctx.block().sitofp(I64, &index_i64, DOUBLE);
    let exact = ctx.block().fcmp("oeq", &roundtrip, index_box);
    let header_ptr = ctx.block().inttoptr(I64, raw);
    let length = ctx.block().load(I32, &header_ptr);
    let length_i64 = ctx.block().zext(I32, &length, I64);
    let in_bounds = ctx.block().icmp_ult(I64, &index_i64, &length_i64);
    (index_i64, ctx.block().and(I1, &exact, &in_bounds))
}

fn emit_generic_set(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    value: &str,
    assignment_strict: bool,
) -> Result<String> {
    // Re-read the immutable reference temporaries after any allocating RHS;
    // their slots are the GC-visible source of truth.
    let rooted_operands: [&perry_hir::Expr; 2] = [object, index];
    let (rooted_values, rooted_group) =
        crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
    let object_box = rooted_values[0].clone();
    let index_box = rooted_values[1].clone();
    let strict = if assignment_strict { "1" } else { "0" };
    let rooted_result = ctx.block().call(
        DOUBLE,
        "js_dyn_index_set_strict",
        &[
            (DOUBLE, &object_box),
            (DOUBLE, &index_box),
            (DOUBLE, value),
            (I32, strict),
        ],
    );
    rooted_group.release(ctx);
    Ok(rooted_result)
}

/// R-TA-KIND-RMW: `base[key] = base[key] op rhs` (and `base[key] op= rhs`,
/// which `hoist_compound_member_assign` brings to this shape) on a receiver
/// whose element kind is selected (`typed_element::update_kind`: a site or
/// field the whole-program facts prove, or a binding whose declaration names
/// the kind, admitted by the owner brand test). It is the update arm of
/// `x[k]++` with a right operand: one bounds test, ONE load of the element at
/// the kind's width, the operator on the lane or the Number, ONE store.
///
/// The shape: `base` and `key` are the same local (or `key` the same integer
/// literal) on both sides. Whether those locals are mutable does not matter:
/// nothing runs between the target's evaluation and the right side's read of
/// `base[key]`, so the read names the target's element, and the store uses
/// the values rooted before `rhs` runs (an `rhs` that reassigns `key` still
/// writes the old element, as `PutValue` on the evaluated reference does).
///
/// `rhs` must be a proven Number (a canonical double or a facts-proven
/// Number); anything else keeps the paths below. Evaluation order is the
/// language's: target, read, `rhs`, operator, store.
///
/// Exits:
/// - the owner proof or the bounds test fails before the read (out of range,
///   a non-integral or non-Number key, a view, a detached owner, another
///   kind, a lying annotation): the original right side is lowered unchanged
///   (its read is then the only read) and the complete `[[Set]]` runs on the
///   rooted target;
/// - `rhs` can run code or collect (anything but literals, proven-Number
///   locals and arithmetic of those): the owner proof and the bounds test run
///   again on the re-read receiver before the store, and a failure completes
///   the `[[Set]]` with the computed value, without repeating the read or
///   `rhs`;
/// - the new Number has no inline conversion to the element (|v| >= 2^63, NaN
///   or an infinity for a truncating kind): the same `[[Set]]`.
pub(super) fn try_lower_kind(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    value: &Expr,
    element_offset: u32,
    assignment_strict: bool,
) -> Result<Option<String>> {
    if !enabled() || ctx.disable_buffer_fast_path {
        return Ok(None);
    }
    let Expr::Binary {
        op, left, right, ..
    } = value
    else {
        return Ok(None);
    };
    let op = *op;
    if !super::typed_element::rmw_op_admitted(op) {
        return Ok(None);
    }
    let (read_object, read_index, read_offset) = match left.as_ref() {
        Expr::IndexGet {
            object,
            index,
            element_offset,
            ..
        } => (object.as_ref(), index.as_ref(), *element_offset),
        Expr::RegionOut { object, index } => (object.as_ref(), index.as_ref(), 0),
        _ => return Ok(None),
    };
    if !same_reference_operand(object, read_object) || !same_reference_operand(index, read_index) {
        return Ok(None);
    }
    if !matches!(object, Expr::LocalGet(_)) {
        return Ok(None);
    }
    let Some((kind, proven)) =
        super::typed_element::update_kind(ctx, object, index, element_offset).or_else(|| {
            (read_offset != 0)
                .then(|| super::typed_element::update_kind(ctx, object, index, read_offset))
                .flatten()
        })
    else {
        return Ok(None);
    };
    let rhs_expr = right.as_ref();
    if !rhs_is_number(ctx, rhs_expr) {
        return Ok(None);
    }
    let rhs_const = int32_literal(rhs_expr);
    let rhs_pure = rhs_is_pure_number(ctx, rhs_expr);
    let integer_index = super::index_get::numeric_index_has_integer_array_index_proof(ctx, index);
    let strict_i32 = if assignment_strict { "1" } else { "0" };
    let held = super::typed_element::rmw_held(ctx, object, kind, proven);

    rooting::with_rooted_group(ctx, 2, |ctx, group| {
        let obj = group.lower(ctx, object, true)?;
        let idx = group.lower(ctx, index, true)?;
        if ctx.block().is_terminated() {
            return Ok(Some(crate::nanbox::double_literal(0.0)));
        }
        let full_idx = ctx.new_block("tael.rmw.exit");
        let set_idx = ctx.new_block("tael.rmw.set_exit");
        let merge_idx = ctx.new_block("tael.rmw.merge");
        let full_l = ctx.block_label(full_idx);
        let set_l = ctx.block_label(set_idx);
        let merge_l = ctx.block_label(merge_idx);

        let (obj_box, idx_box) = (group.reread(ctx, obj)?, group.reread(ctx, idx)?);
        let elem = super::typed_element::emit_rmw_load(
            ctx,
            &obj_box,
            &super::typed_element::Lane::Num(idx_box),
            RmwElement {
                kind,
                integer_index,
                proven,
                held: held.as_ref(),
            },
            &full_l,
            "tael.rmw.load",
        );
        let rhs = match rhs_const {
            Some(v) => super::typed_element::RmwRhs::Int(v),
            None => super::typed_element::RmwRhs::Number(
                lower_expr_native(ctx, rhs_expr, ExpectedNativeRep::F64)?.value,
            ),
        };
        let new = super::typed_element::rmw_compute(ctx, &elem, kind, op, &rhs);
        let ptr = if rhs_pure {
            elem.ptr.clone()
        } else {
            let (obj_box, idx_box) = (group.reread(ctx, obj)?, group.reread(ctx, idx)?);
            super::typed_element::emit_rmw_address(
                ctx,
                &obj_box,
                &super::typed_element::Lane::Num(idx_box),
                RmwElement {
                    kind,
                    integer_index,
                    proven,
                    held: held.as_ref(),
                },
                &set_l,
                "tael.rmw.revalidated",
            )
        };
        super::typed_element::emit_rmw_store(ctx, &ptr, kind, &new, &set_l);
        let fast_pred = ctx.block().label.clone();
        ctx.block().br(&merge_l);

        // After the read: only the [[Set]] remains, with the computed Number.
        ctx.current_block = set_idx;
        // (No predecessor when `rhs` is pure and the store is an exact lane.)
        let set_pred = {
            let (obj_box, idx_box) = (group.reread(ctx, obj)?, group.reread(ctx, idx)?);
            ctx.block().call(
                DOUBLE,
                "js_dyn_index_set_strict",
                &[
                    (DOUBLE, &obj_box),
                    (DOUBLE, &idx_box),
                    (DOUBLE, &new.new),
                    (I32, strict_i32),
                ],
            );
            let label = ctx.block().label.clone();
            ctx.block().br(&merge_l);
            label
        };

        // Before the read: the original right side, then the [[Set]].
        ctx.current_block = full_idx;
        let generic = lower_expr(ctx, value)?;
        let generic_root = group.adopt(ctx, value, &generic, true);
        let (obj_box, idx_box) = (group.reread(ctx, obj)?, group.reread(ctx, idx)?);
        let generic = group.reread(ctx, generic_root)?;
        ctx.block().call(
            DOUBLE,
            "js_dyn_index_set_strict",
            &[
                (DOUBLE, &obj_box),
                (DOUBLE, &idx_box),
                (DOUBLE, &generic),
                (I32, strict_i32),
            ],
        );
        let generic = group.reread(ctx, generic_root)?;
        let full_pred = ctx.block().label.clone();
        ctx.block().br(&merge_l);

        ctx.current_block = merge_idx;
        Ok(Some(ctx.block().phi(
            DOUBLE,
            &[
                (new.new.as_str(), fast_pred.as_str()),
                (new.new.as_str(), set_pred.as_str()),
                (generic.as_str(), full_pred.as_str()),
            ],
        )))
    })
}

/// The same reference operand on both sides: one local, or one integer
/// literal key.
fn same_reference_operand(a: &Expr, b: &Expr) -> bool {
    match (a, b) {
        (Expr::LocalGet(x), Expr::LocalGet(y)) => x == y,
        (Expr::Integer(x), Expr::Integer(y)) => x == y,
        _ => false,
    }
}

/// A proven Number: a canonical double by representation, or a Number by the
/// whole-program facts. Declared types are not enough (`+` concatenates a
/// string a lying annotation let through).
fn rhs_is_number(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    crate::type_analysis::expr_produces_canonical_raw_f64(ctx, e)
        || super::facts_canonical::of(ctx, e) == Some(super::facts_canonical::Num::Number)
}

/// An int32 literal (not `-0`).
fn int32_literal(e: &Expr) -> Option<i32> {
    match e {
        Expr::Integer(v) => i32::try_from(*v).ok(),
        Expr::Number(v)
            if v.fract() == 0.0
                && *v >= i32::MIN as f64
                && *v <= i32::MAX as f64
                && !(*v == 0.0 && v.is_sign_negative()) =>
        {
            Some(*v as i32)
        }
        _ => None,
    }
}

/// `rhs` runs no code and cannot collect: literals, proven-Number locals and
/// the Number operators over those. Then nothing can detach, shrink or move
/// the storage between the load and the store.
fn rhs_is_pure_number(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        Expr::Integer(_) | Expr::Number(_) => true,
        Expr::LocalGet(_) => rhs_is_number(ctx, e),
        Expr::Unary { op, operand } => {
            matches!(op, UnaryOp::Neg | UnaryOp::Pos | UnaryOp::BitNot)
                && rhs_is_pure_number(ctx, operand)
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            !matches!(op, BinaryOp::Pow)
                && rhs_is_pure_number(ctx, left)
                && rhs_is_pure_number(ctx, right)
        }
        _ => false,
    }
}

/// Try the guarded Uint32Array `base[key] += numeric_rhs` lowering.
///
/// `Ok(None)` means the expression is outside this representation contract and
/// the ordinary IndexSet lowering must remain byte-for-byte in charge.
pub(super) fn try_lower_guarded_uint32_add(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    value: &Expr,
    assignment_strict: bool,
) -> Result<Option<String>> {
    if !enabled() {
        return Ok(None);
    }
    let Some((object_id, rhs)) = match_shape(ctx, object, index, value) else {
        return Ok(None);
    };
    let Some(receiver_id) = receiver_is_uint32_candidate(ctx, object_id) else {
        return Ok(None);
    };
    // `+` can concatenate or operate on BigInt.  Admit only a value whose
    // runtime representation is already proven to be a canonical Number;
    // declared annotations are intentionally insufficient.
    if !crate::type_analysis::expr_produces_canonical_raw_f64(ctx, rhs) {
        record_rejection(ctx, receiver_id, "rhs_not_canonical_number");
        return Ok(None);
    }
    let candidate = Candidate {
        object,
        index,
        rhs,
        receiver_id,
    };

    // The HIR has already evaluated the source base and computed key once into
    // immutable locals.  Loading those values here therefore has no user-code
    // effect and is the correct reference snapshot for both arms.
    let rooted_operands: [&perry_hir::Expr; 2] = [candidate.object, candidate.index];
    let (rooted_values, rooted_group) =
        crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
    let object_box = rooted_values[0].clone();
    let index_box = rooted_values[1].clone();
    let (raw, receiver_ok) = emit_receiver_guard(ctx, candidate.object, &object_box);
    let index_range_ok = emit_index_range_guard(ctx, &index_box);
    let precheck_ok = ctx.block().and(I1, &receiver_ok, &index_range_ok);

    let convert_idx = ctx.new_block("ta.rmw.index.convert");
    let load_idx = ctx.new_block("ta.rmw.load");
    let load_data_idx = ctx.new_block("ta.rmw.read.data");
    let full_fallback_idx = ctx.new_cold_block("ta.rmw.full_fallback");
    let post_guard_idx = ctx.new_block("ta.rmw.post_rhs_guard");
    let store_idx = ctx.new_block("ta.rmw.store");
    let store_data_idx = ctx.new_block("ta.rmw.write.data");
    let set_fallback_idx = ctx.new_cold_block("ta.rmw.set_fallback");
    let merge_idx = ctx.new_block("ta.rmw.merge");
    let convert_label = ctx.block_label(convert_idx);
    let load_label = ctx.block_label(load_idx);
    let load_data_label = ctx.block_label(load_data_idx);
    let full_fallback_label = ctx.block_label(full_fallback_idx);
    let post_guard_label = ctx.block_label(post_guard_idx);
    let store_label = ctx.block_label(store_idx);
    let store_data_label = ctx.block_label(store_data_idx);
    let set_fallback_label = ctx.block_label(set_fallback_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block()
        .cond_br(&precheck_ok, &convert_label, &full_fallback_label);

    ctx.current_block = convert_idx;
    let (index_i64, exact_and_in_bounds) = emit_exact_and_bounds_guard(ctx, &raw, &index_box);
    ctx.block()
        .cond_br(&exact_and_in_bounds, &load_data_label, &full_fallback_label);

    ctx.current_block = load_data_idx;
    let data_base = emit_data_base(ctx, candidate.object, &raw, "ta.rmw.read.data");
    ctx.block().br(&load_label);

    // Fast read and JS-number addition.  Load before RHS evaluation: that
    // ordering is observable when the RHS mutates the same element.
    ctx.current_block = load_idx;
    let old_value = {
        let blk = ctx.block();
        let byte_offset = blk.shl(I64, &index_i64, "2");
        let address = blk.add(I64, &data_base, &byte_offset);
        let ptr = blk.inttoptr(I64, &address);
        let raw_u32 = blk.load(I32, &ptr);
        blk.uitofp(I32, &raw_u32, DOUBLE)
    };
    let rhs = lower_expr_native(ctx, candidate.rhs, ExpectedNativeRep::F64)?.value;
    let sum = ctx.block().fadd(&old_value, &rhs);
    ctx.block().br(&post_guard_label);
    let fast_sum_end = ctx.block().label.clone();

    // The RHS may expose/detach backing storage or otherwise invalidate the
    // cache.  Revalidate before deriving the store address.  On failure only
    // PutValue remains; the read and RHS must not be repeated.
    ctx.current_block = post_guard_idx;
    // The RHS can allocate and trigger a moving collection.  Reload the
    // immutable reference temporary from its GC-visible slot instead of
    // retaining the pre-RHS NaN-boxed pointer SSA value.
    let post_object_box = lower_expr(ctx, candidate.object)?;
    let (post_raw, post_receiver_ok) = emit_receiver_guard(ctx, candidate.object, &post_object_box);
    let (_, post_bounds_ok) = emit_exact_and_bounds_guard(ctx, &post_raw, &index_box);
    let post_ok = ctx.block().and(I1, &post_receiver_ok, &post_bounds_ok);
    let conversion_ok = emit_safe_toint32_range_guard(ctx, &sum);
    let post_ok = ctx.block().and(I1, &post_ok, &conversion_ok);
    ctx.block()
        .cond_br(&post_ok, &store_data_label, &set_fallback_label);

    ctx.current_block = store_data_idx;
    let data_base = emit_data_base(ctx, candidate.object, &post_raw, "ta.rmw.write.data");
    ctx.block().br(&store_label);

    ctx.current_block = store_idx;
    {
        let blk = ctx.block();
        let byte_offset = blk.shl(I64, &index_i64, "2");
        let address = blk.add(I64, &data_base, &byte_offset);
        let ptr = blk.inttoptr(I64, &address);
        let wrapped = blk.toint32(&sum);
        // GC_STORE_AUDIT(POINTER_FREE): Uint32Array backing bytes cannot hold
        // a heap edge; ToUint32 shares the runtime's modulo-2^32 bit result.
        blk.store(I32, &wrapped, &ptr);
        blk.br(&merge_label);
    }
    let store_end = ctx.block().label.clone();

    ctx.current_block = set_fallback_idx;
    let set_fallback_value = emit_generic_set(
        ctx,
        candidate.object,
        candidate.index,
        &sum,
        assignment_strict,
    )?;
    ctx.block().br(&merge_label);
    let set_fallback_end = ctx.block().label.clone();

    // Full semantic fallback: lower the original get/add tree unchanged, then
    // perform the pending generic set.  This owns non-number keys, OOB,
    // fractional/negative/NaN indices, proxy/annotation lies, views, detached
    // stores, and every abrupt-completion case.
    ctx.current_block = full_fallback_idx;
    let generic_sum = lower_expr(ctx, value)?;
    let full_fallback_value = emit_generic_set(
        ctx,
        candidate.object,
        candidate.index,
        &generic_sum,
        assignment_strict,
    )?;
    ctx.block().br(&merge_label);
    let full_fallback_end = ctx.block().label.clone();

    ctx.current_block = merge_idx;
    let result = ctx.block().phi(
        DOUBLE,
        &[
            (&sum, &store_end),
            (&set_fallback_value, &set_fallback_end),
            (&full_fallback_value, &full_fallback_end),
        ],
    );

    let lowered = LoweredValue::f64(result.clone());
    ctx.record_lowered_value_with_access_mode(
        "TypedArrayRmw",
        Some(candidate.receiver_id),
        "TypedArrayRmw.guarded_direct_uint32_add",
        &lowered,
AccessRecord { bounds_state: Some(BoundsState::Guarded {
            guard_id: "typed_array_rmw_exact_index_and_bounds".to_string(),
        }),
alias_state: None,
access_mode: Some(BufferAccessMode::CheckedNative),
materialization_reason: None,
emitted_inbounds: false,
emitted_noalias: false,
notes: vec![
            "typed_array_rmw=selected".to_string(),
            "typed_array_kind=Uint32Array".to_string(),
            "typed_array_guard=owner_proof_or_pointer+owning_storage+kind+exact_numeric_index+bounds"
                .to_string(),
            "post_rhs_guard=backing_store+kind+bounds".to_string(),
            "post_rhs_receiver=reload_gc_visible_local".to_string(),
            "uint32_conversion_guard=signed_i64_range".to_string(),
            "full_fallback=generic_get+js_add+generic_set".to_string(),
            "post_rhs_fallback=generic_set_without_repeating_rhs".to_string(),
        ] },
    );
    let fallback = LoweredValue::js_value(generic_sum);
    ctx.record_lowered_value_with_access_mode(
        "TypedArrayRmw",
        Some(candidate.receiver_id),
        "TypedArrayRmw.explicit_fallback",
        &fallback,
        AccessRecord {
            bounds_state: Some(BoundsState::Unknown),
            alias_state: None,
            access_mode: Some(BufferAccessMode::DynamicFallback),
            materialization_reason: Some(MaterializationReason::RuntimeApi),
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec![
                "typed_array_rmw_fallback=guard_failure".to_string(),
                "evaluation_order=base,key,get,rhs,add,set".to_string(),
            ],
        },
    );

    // `fast_sum_end` is deliberately retained as an assertion of CFG shape:
    // the RHS block must terminate at the post-RHS guard, not at the store.
    debug_assert_ne!(fast_sum_end, store_end);
    let rooted_result = Some(result);
    rooted_group.release(ctx);
    Ok(rooted_result)
}
