//! `ta[i]++` / `ta[i]--` / `++ta[i]` / `--ta[i]` on a typed-array receiver.
//!
//! R-TA-KIND-UPDATE comes first: where the receiver's element kind is
//! selected (`typed_element::update_kind`: a site or field the whole-program
//! facts prove, R-TA-SITE / R-TA-KIND, or a binding whose declaration names
//! the kind, admitted by the owner brand test), the update is one
//! kind-specialised arm: one bounds test, one element load at the kind's
//! width, one store of the stepped lane (`lower_kind`). This covers receivers
//! the declaration test below never saw (a module `const` typed array read
//! inside a function, a class field: oxipng `observationHistogram[data[i]]++`
//! took the four-call generic update) and replaces the kind-dispatch arm
//! below for declared ones. The rest of this header describes that arm, which
//! remains for tracked views and the kinds with no inline arm.
//!
//! The generic `Expr::IndexUpdate` lowering (`member_update.rs`) is four
//! out-of-line calls per update: `js_dyn_index_get`, `js_to_numeric`,
//! `js_numeric_step` and `js_put_value_set`. That is right for an arbitrary
//! receiver, but a typed-array element is a Number by construction, and the
//! explicit `ta[i] = ta[i] - 1` already takes the guarded inline element read
//! and store. On fannkuch's `count[r]--` the difference was 21.5% of the
//! whole program's instructions.
//!
//! This lowering keeps the update's semantics and evaluates the receiver and
//! the index exactly once:
//!
//! ```text
//! old = <guarded inline element read>(obj, idx)   ; exit: complete [[Get]]
//! if old is a Number:                             ; every typed-array hit
//!     new = old + 1 | old - 1                     ; Number::add / subtract
//!     <guarded inline element store>(obj, idx, new)  ; exit: complete [[Set]]
//! else:                                           ; BigInt, a lying annotation
//!     old = ToNumeric(old); new = step(old)       ; the generic steps
//!     js_dyn_index_set_strict(obj, idx, new)      ; complete [[Set]]
//! result = prefix ? new : old
//! ```
//!
//! Both halves of the fast arm are the ones the explicit form uses, so the
//! element conversion (Int32 wraps, Uint8Clamped clamps, Float64 stores the
//! double) is the store's own: the inline store only admits the truncating
//! integer kinds and the float kinds, and everything else — clamped, Float16,
//! BigInt, a view, out of bounds, a receiver that is not a typed array at all
//! — leaves through the runtime `[[Set]]`. The expression's value is the
//! Number `new` (prefix) or `old` (postfix), not the converted element, which
//! is what the language specifies.
//!
//! `old` is tested with `JSValue::is_number`'s range. A Number needs no
//! `ToNumeric`, and `fadd old, 1.0` / `fsub old, 1.0` are exactly
//! `Number::add(old, 1)` / `Number::subtract(old, 1)`. A non-Number (an
//! out-of-bounds `undefined`, a BigInt from a lying annotation, an object from
//! a receiver that is not a typed array) runs the generic `ToNumeric` and
//! numeric step, so a BigInt stays a BigInt and a `valueOf` runs once.
//!
//! # Rooting
//!
//! Receiver and index are rooted in one group and re-read at each use: the
//! read's exit can run a getter, `ToNumeric` a `valueOf`. The slow arm owns a
//! nested group for its own `ToNumeric` / step results, which can be heap
//! BigInts live across the `[[Set]]` (#7628's result half); the group is
//! released inside the arm, so no slot outlives the diamond. The fast arm holds
//! only Numbers.

use crate::expr::typed_element::RmwElement;
use anyhow::Result;
use perry_hir::{BinaryOp, Expr};

use crate::rooting::{self, Repr};
use crate::types::{DOUBLE, I32};

use super::FnCtx;

/// Whether `object[index]` is an element of a receiver this lowering serves:
/// a declared/inferred numeric typed array (or `Uint8Array`). The key may be
/// any value but a proven Symbol (which keeps the generic lowering). A key
/// that is not a Number (`hist[buf[i]]++` past the end reads `undefined`; an
/// object key; a string) misses the inline read and the inline store, and
/// each miss runs its own complete `[[Get]]` / `[[Set]]` with its own
/// `ToPropertyKey`: GetValue and PutValue each convert the reference's name
/// (an object key's `toString` runs twice, as in node).
fn eligible(ctx: &FnCtx<'_>, object: &Expr, index: &Expr) -> bool {
    (super::index_set::is_width_tracked_typed_array_receiver(ctx, object)
        || super::index_set::is_uint8array_receiver(ctx, object))
        && !super::compare::is_proven_symbol_expr(ctx, index)
}

/// The operator of an update and its result.
#[derive(Clone, Copy)]
pub(crate) struct UpdateForm {
    pub(crate) op: BinaryOp,
    pub(crate) prefix: bool,
    pub(crate) strict: bool,
    pub(crate) result_may_be_heap: bool,
}

/// Lower a typed-array element update, or return `None` for the generic path.
pub(super) fn try_lower(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    UpdateForm {
        op,
        prefix,
        strict,
        result_may_be_heap,
    }: UpdateForm,
    element_offset: u32,
) -> Result<Option<String>> {
    if let Some((kind, proven)) =
        super::typed_element::update_kind(ctx, object, index, element_offset)
    {
        if let Some(form) = super::typed_element::update_key(ctx, index) {
            return lower_kind_lane(
                ctx,
                object,
                index,
                UpdateForm {
                    op,
                    prefix,
                    strict,
                    result_may_be_heap,
                },
                kind,
                proven,
                form,
            )
            .map(Some);
        }
        return lower_kind(
            ctx,
            object,
            index,
            UpdateForm {
                op,
                prefix,
                strict,
                result_may_be_heap,
            },
            kind,
            proven,
        )
        .map(Some);
    }
    if !eligible(ctx, object, index) {
        return Ok(None);
    }
    let strict_i32 = if strict { "1" } else { "0" };
    let step_arg = match op {
        BinaryOp::Sub => "0",
        _ => "1",
    };
    rooting::with_rooted_group(ctx, 2, |ctx, group| {
        let obj = group.lower(ctx, object, true)?;
        let idx = group.lower(ctx, index, true)?;
        let old = {
            let (obj_box, idx_box) = (group.reread(ctx, obj)?, group.reread(ctx, idx)?);
            super::index_get::lower_inline_dyn_typed_array_get(ctx, &obj_box, &idx_box, false)
        };
        if ctx.block().is_terminated() {
            return Ok(old);
        }
        let fast_idx = ctx.new_block("ta_update.number");
        let slow_idx = ctx.new_cold_block("ta_update.generic");
        let merge_idx = ctx.new_block("ta_update.merge");
        let fast_label = ctx.block_label(fast_idx);
        let slow_label = ctx.block_label(slow_idx);
        let merge_label = ctx.block_label(merge_idx);
        {
            let blk = ctx.block();
            let bits = blk.bitcast_double_to_i64(&old);
            let is_number = crate::codegen::emit_plain_number_bits_test(blk, &bits);
            blk.cond_br(&is_number, &fast_label, &slow_label);
        }

        // ---- a Number: one IEEE add, then the explicit form's store ----
        ctx.current_block = fast_idx;
        let fast_new = match op {
            BinaryOp::Sub => ctx.block().fsub(&old, "1.0"),
            _ => ctx.block().fadd(&old, "1.0"),
        };
        {
            let (obj_box, idx_box) = (group.reread(ctx, obj)?, group.reread(ctx, idx)?);
            super::index_set_typed_array::lower_inline_dyn_typed_array_set(
                ctx, &obj_box, &idx_box, &fast_new, strict, None,
            )?;
        }
        let fast_result = if prefix { fast_new } else { old.clone() };
        let fast_pred = ctx.block().label.clone();
        ctx.block().br(&merge_label);

        // ---- anything else: ToNumeric + numeric step, complete [[Set]] ----
        ctx.current_block = slow_idx;
        let slow_result = emit_generic_step(
            ctx,
            group,
            (obj, idx),
            &old,
            step_arg,
            strict_i32,
            StepResult {
                prefix,
                result_may_be_heap,
            },
        )?;
        let slow_pred = ctx.block().label.clone();
        ctx.block().br(&merge_label);

        ctx.current_block = merge_idx;
        Ok(ctx.block().phi(
            DOUBLE,
            &[(&fast_result, &fast_pred), (&slow_result, &slow_pred)],
        ))
    })
    .map(Some)
}

/// What the update returns.
#[derive(Clone, Copy)]
pub(crate) struct StepResult {
    pub(crate) prefix: bool,
    pub(crate) result_may_be_heap: bool,
}

/// The generic steps on a value `old` read by a complete `[[Get]]` or a
/// declined fast arm: ToNumeric, the numeric step, the complete `[[Set]]`.
/// Returns the expression's value (`new` for prefix, `old_num` for postfix).
fn emit_generic_step(
    ctx: &mut FnCtx<'_>,
    group: &rooting::RootedGroup<'_>,
    (obj, idx): (usize, usize),
    old: &str,
    step_arg: &str,
    strict_i32: &str,
    StepResult {
        prefix,
        result_may_be_heap,
    }: StepResult,
) -> Result<String> {
    emit_generic_step_with(
        ctx,
        |ctx| Ok((group.reread(ctx, obj)?, group.reread(ctx, idx)?)),
        old,
        step_arg,
        strict_i32,
        prefix,
        result_may_be_heap,
    )
}

/// [`emit_generic_step`] over a receiver and key that `operands` re-reads
/// where the `[[Set]]` needs them (after ToNumeric, which can run code).
fn emit_generic_step_with<'f>(
    ctx: &mut FnCtx<'f>,
    operands: impl FnOnce(&mut FnCtx<'f>) -> Result<(String, String)>,
    old: &str,
    step_arg: &str,
    strict_i32: &str,
    prefix: bool,
    result_may_be_heap: bool,
) -> Result<String> {
    rooting::with_rooted_group(ctx, 2, |ctx, inner| {
        let old_num = ctx.block().call(DOUBLE, "js_to_numeric", &[(DOUBLE, old)]);
        let old_root =
            inner.adopt_emitted(ctx, Repr::Boxed, &old_num, result_may_be_heap && !prefix);
        let new = ctx.block().call(
            DOUBLE,
            "js_numeric_step",
            &[(DOUBLE, &old_num), (I32, step_arg)],
        );
        let new_root = inner.adopt_emitted(ctx, Repr::Boxed, &new, result_may_be_heap && prefix);
        let (obj_box, idx_box) = operands(ctx)?;
        let new_arg = inner.reread_emitted(ctx, new_root);
        ctx.block().call(
            DOUBLE,
            "js_dyn_index_set_strict",
            &[
                (DOUBLE, &obj_box),
                (DOUBLE, &idx_box),
                (DOUBLE, &new_arg),
                (I32, strict_i32),
            ],
        );
        Ok(if prefix {
            inner.reread_emitted(ctx, new_root)
        } else {
            inner.reread_emitted(ctx, old_root)
        })
    })
}

/// R-TA-KIND-UPDATE (`typed_element::update_kind`): the receiver's kind is
/// known, so the update is ONE kind-specialised arm (owner tests only for a
/// declared kind, one bounds test, one element load, one store of the
/// stepped lane: `typed_element::emit_update_arm`). Every declined update
/// (out of bounds, a non-Number or non-integral key, a view, a detached
/// owner, another kind, a lying annotation) runs the complete `[[Get]]` and
/// then the generic steps above, so its ToPropertyKey runs twice like
/// GetValue + PutValue, and a BigInt stays a BigInt.
fn lower_kind(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    UpdateForm {
        op,
        prefix,
        strict,
        result_may_be_heap,
    }: UpdateForm,
    kind: u8,
    proven: super::typed_element::Proof,
) -> Result<String> {
    let strict_i32 = if strict { "1" } else { "0" };
    let decrement = matches!(op, BinaryOp::Sub);
    let step_arg = if decrement { "0" } else { "1" };
    let integer_index = super::index_get::numeric_index_has_integer_array_index_proof(ctx, index);
    let held = super::typed_element::rmw_held(ctx, object, kind, proven);
    rooting::with_rooted_group(ctx, 2, |ctx, group| {
        let obj = group.lower(ctx, object, true)?;
        let idx = group.lower(ctx, index, true)?;
        if ctx.block().is_terminated() {
            return Ok(crate::nanbox::double_literal(0.0));
        }
        let slow_idx = ctx.new_block("ta_update.kind.exit");
        let merge_idx = ctx.new_block("ta_update.kind.merge");
        let slow_label = ctx.block_label(slow_idx);
        let merge_label = ctx.block_label(merge_idx);
        let (old, new) = {
            let (obj_box, idx_box) = (group.reread(ctx, obj)?, group.reread(ctx, idx)?);
            super::typed_element::emit_update_arm(
                ctx,
                &obj_box,
                &super::typed_element::Lane::Num(idx_box),
                RmwElement {
                    kind,
                    integer_index,
                    proven,
                    held: held.as_ref(),
                },
                decrement,
                &slow_label,
            )
        };
        let fast_result = if prefix { new } else { old };
        let fast_pred = ctx.block().label.clone();
        ctx.block().br(&merge_label);

        ctx.current_block = slow_idx;
        let generic_old = {
            let (obj_box, idx_box) = (group.reread(ctx, obj)?, group.reread(ctx, idx)?);
            ctx.block().call(
                DOUBLE,
                "js_dyn_index_get",
                &[(DOUBLE, &obj_box), (DOUBLE, &idx_box)],
            )
        };
        let slow_result = emit_generic_step(
            ctx,
            group,
            (obj, idx),
            &generic_old,
            step_arg,
            strict_i32,
            StepResult {
                prefix,
                result_may_be_heap,
            },
        )?;
        let slow_pred = ctx.block().label.clone();
        ctx.block().br(&merge_label);

        ctx.current_block = merge_idx;
        Ok(ctx.block().phi(
            DOUBLE,
            &[(&fast_result, &fast_pred), (&slow_result, &slow_pred)],
        ))
    })
}

/// `PERRY_FACTS_SABOTAGE=laneupd`: the exit of a lane update takes its key
/// as 0 (negative control: an update under a key that is no element then
/// steps element 0).
fn lane_update_sabotaged() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("PERRY_FACTS_SABOTAGE")
            .is_ok_and(|v| v.split(',').any(|r| r.trim() == "laneupd"))
    })
}

/// R-LANE-UPDATE: an element update of a selected kind (`lower_kind`) whose
/// key is an integer here (`typed_element::update_key`). The hot arm is the
/// kind's arm over the integer key: one unsigned bounds compare, one load,
/// one store, with no Number of the key and no integral-key test.
///
/// The update's exit (a key out of bounds, a declined receiver) runs the
/// complete `[[Get]]` and the generic steps under the key's Number, which it
/// reads from one slot: the hot path's own exit stores `sitofp` of the
/// integer there. For a key with reads that may miss
/// (`typed_element::UpdateKey::Tree`) the slot and the exit block are the
/// miss arm's (`u8_arith::MissArm`): a read's own cold `[[Get]]` exit
/// evaluates the rest of the key as ordinary JavaScript over the reads
/// before it, leaves that value in the slot and goes to the same exit.
/// Such a value is a Number or `undefined` (the reads are proven integer
/// element reads under Number keys), never a reference, so the slot needs
/// no root. Nothing is evaluated twice and no test is added: the conditions
/// are the read's bounds test and the update's.
///
/// The receiver is the operand group's, re-read at the head of the exit
/// (its hot re-read does not dominate that block) and again at the
/// `[[Set]]`; the rooting depth is the same at the exit and at the join.
fn lower_kind_lane(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    UpdateForm {
        op,
        prefix,
        strict,
        result_may_be_heap,
    }: UpdateForm,
    kind: u8,
    proven: super::typed_element::Proof,
    form: super::typed_element::UpdateKey,
) -> Result<String> {
    use super::typed_element::{Lane, UpdateKey};
    let strict_i32 = if strict { "1" } else { "0" };
    let decrement = matches!(op, BinaryOp::Sub);
    let step_arg = if decrement { "0" } else { "1" };
    let held = super::typed_element::rmw_held(ctx, object, kind, proven);
    rooting::with_operands_rooted_across_reread(
        ctx,
        &[object],
        &[index],
        |ctx| {
            if form == UpdateKey::Tree {
                let arm = super::u8_arith::miss_arm_begin(ctx, index);
                let lowered = super::u8_arith::lower(ctx, index);
                super::u8_arith::miss_arm_end(ctx);
                let (v, _) = lowered?;
                Ok((Lane::Int(v), Some(arm)))
            } else {
                Ok((super::typed_element::lower_update_key(ctx, index)?, None))
            }
        },
        |ctx, values, (key, arm), reread| {
            if ctx.block().is_terminated() {
                return Ok(crate::nanbox::double_literal(0.0));
            }
            let (slot, exit_idx) = match &arm {
                Some(arm) => (arm.slot.clone(), arm.block),
                None => (
                    ctx.func.alloca_entry(DOUBLE),
                    ctx.new_cold_block("ta_update.lane.exit"),
                ),
            };
            let key_exit_idx = ctx.new_cold_block("ta_update.lane.key");
            let merge_idx = ctx.new_block("ta_update.lane.merge");
            let exit_label = ctx.block_label(exit_idx);
            let key_exit_label = ctx.block_label(key_exit_idx);
            let merge_label = ctx.block_label(merge_idx);
            let (old, new) = super::typed_element::emit_update_arm(
                ctx,
                &values[0],
                &key,
                RmwElement {
                    kind,
                    integer_index: true,
                    proven,
                    held: held.as_ref(),
                },
                decrement,
                &key_exit_label,
            );
            let fast_result = if prefix { new } else { old };
            let fast_pred = ctx.block().label.clone();
            ctx.block().br(&merge_label);

            // The update declined an integer key: its Number, for the exit.
            ctx.current_block = key_exit_idx;
            let number = if lane_update_sabotaged() {
                crate::nanbox::double_literal(0.0)
            } else {
                key.number(ctx)
            };
            super::u8_arith::slot_witness(ctx, &number, "key store");
            ctx.block().store(DOUBLE, &number, &slot);
            ctx.block().br(&exit_label);

            ctx.current_block = exit_idx;
            if let Some(arm) = &arm {
                super::u8_arith::miss_arm_same_depth(ctx, arm);
            }
            let generic_old = {
                let again = reread(ctx)?;
                let cold_key = ctx.block().load(DOUBLE, &slot);
                super::u8_arith::slot_witness(ctx, &cold_key, "key load at the get");
                ctx.block().call(
                    DOUBLE,
                    "js_dyn_index_get",
                    &[(DOUBLE, &again[0]), (DOUBLE, &cold_key)],
                )
            };
            let slow_result = emit_generic_step_with(
                ctx,
                |ctx| {
                    let again = reread(ctx)?;
                    let cold_key = ctx.block().load(DOUBLE, &slot);
                    super::u8_arith::slot_witness(ctx, &cold_key, "key load at the set");
                    Ok((again[0].clone(), cold_key))
                },
                &generic_old,
                step_arg,
                strict_i32,
                prefix,
                result_may_be_heap,
            )?;
            let slow_pred = ctx.block().label.clone();
            ctx.block().br(&merge_label);

            ctx.current_block = merge_idx;
            if let Some(arm) = &arm {
                super::u8_arith::miss_arm_same_depth(ctx, arm);
            }
            Ok(ctx.block().phi(
                DOUBLE,
                &[(&fast_result, &fast_pred), (&slow_result, &slow_pred)],
            ))
        },
    )
}
