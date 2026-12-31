//! ArrayPush / ArrayPushSpread.
//!
//! Extracted from `expr/mod.rs` to keep that file under the 2000-line cap.
//! Pure mechanical move — match arm bodies are verbatim copies, called from
//! `lower_expr`'s outer dispatch.
//!
//! # Layer 1 migrated module (#7615, slice 3)
//!
//! Nothing here names `expr::temp_root`, and nothing here did before the
//! migration either — so the ledger line is **vacuous on the committed source**
//! and only means something because the slice ran the sabotage arm (a real
//! `temp_root_push_i64` / `temp_root_truncate` pair injected here turns
//! `migrated_modules_do_not_reach_past_the_rooting_api` red). Slices 1a and 1b
//! carried the same caveat. `ArrayPushSpread`'s operand pair goes through
//! [`crate::rooting::with_operands_rooted`], which is a documentation change
//! rather than a repair: the group's window is empty, so it emits nothing.
//!
//! ## Two orders, and the as-if test that picks between them (#7634)
//!
//! The historical arms lower the **pushed value first and the receiver
//! second**, and the receiver is `Expr::LocalGet`, i.e. a load from the local's
//! alloca / box / module global. A load taken *after* the value's arbitrary
//! user code observes whatever an evacuating cycle wrote back into that
//! storage, so there is no stale register to repair and `operand_protection`
//! answers `Reuse`. Everything the arms emit below that point —
//! `js_array_push_f64`, `js_array_concat`, the header probes,
//! `js_gc_note_slot_layout`, `js_write_barrier_slot`, `js_array_length` —
//! either consumes the pointer it is handed or cannot re-enter user code, so no
//! value crosses a moving window.
//!
//! That safety was a **consequence of an evaluation order the spec does not
//! permit**: ES2024 evaluates the `MemberExpression` `a.push` to a Reference
//! before the argument list, so `a.push(f())` must push onto the array `a`
//! named *before* `f` ran. Perry pushed onto whatever `a` named afterwards.
//!
//! The repair is not a blanket reorder, because a blanket reorder makes the
//! receiver live across the argument on **every** push and buys an observable
//! difference on almost none of them. [`push_receiver_is_rebindable`] is the
//! as-if test: unless the argument can rebind the receiver's binding — it
//! assigns the id itself, or the binding is boxed (captured *and* mutated) or a
//! module global and the argument can reach a collection point — the two orders
//! name the same array and the historical lowering is kept, tiers, register
//! numbering and all. `an_unreachable_binding_keeps_the_historical_order_and_
//! roots_nothing` pins that.
//!
//! When the test does fire, the spec fix and the rooting fix are one change
//! (#7634's own framing) and [`lower_array_push_spec_order`] is both: the
//! receiver is an operand of `with_operands_rooted_across`, rooted before the
//! argument and re-read after it. The append is the ordinary inline tier; only
//! the write-back of a replaced head is conditional, because once the argument
//! may have rebound the binding an unconditional store lands on the wrong array
//! ([`PushReceiverHome::IfStillBound`]).

use crate::expr::record_value::AccessRecord;
use crate::expr::record_value::FactsRecord;
use anyhow::{Result, anyhow};
use perry_hir::Expr;

use super::array_push_own::{OwnPushJoin, method_tiers_enabled, push_entry};
use crate::block::LlBlock;
use crate::nanbox::double_literal;
use crate::native_value::{
    BoundsState, BufferAccessMode, ExpectedNativeRep, LoweredValue, MaterializationReason,
    NativeRep, SemanticKind,
};
use crate::rooting::{self, Repr};
use crate::type_analysis::is_numeric_expr;
use crate::types::{DOUBLE, I1, I8, I16, I32, I64};

use super::{
    FnCtx, TypedFeedbackContract, TypedFeedbackKind, array_store_needs_layout_note,
    array_store_needs_write_barrier, emit_array_numeric_write_note_on_block,
    emit_layout_note_slot_on_block, emit_may_carry_heap_pointer_check,
    emit_root_nanbox_store_on_block, emit_typed_feedback_register_site,
    emit_write_barrier_slot_generation_tested, expr_has_numeric_pointer_free_array_layout,
    lower_expr, lower_expr_native, nanbox_pointer_inline, raw_f64_layout_fact, unbox_cell_or_zero,
    unbox_to_i64,
};

/// Runtime entry the inline push tier calls when only room failed: grows the
/// admitted array without collecting, or declines with null.
pub(crate) const GROW_FOR_PUSH: &str = "js_array_grow_for_push";

/// `PERRY_PUSH_GROW_INLINE=0` keeps every full-capacity push on the complete
/// runtime push and the guarded length loads (A/B control: the previous IR).
/// It also keeps every full-capacity index append (R-APPEND-GROW:
/// `expr/index.rs`, `index_set_guarded.rs`, `array_append.rs`) on its exact
/// store.
pub(crate) fn grow_for_push_enabled() -> bool {
    std::env::var("PERRY_PUSH_GROW_INLINE").as_deref() != Ok("0")
}

/// `length` of a receiver the `apush.nofwd` admission has already read the
/// header of (`payload - 6`). That read proved a live array user pointer, so
/// `safe_load_i32_from_ptr`'s small-address guard (a compare, a select and a
/// register for the guard global, once per push) has nothing left to catch.
/// `PERRY_PUSH_GROW_INLINE=0` keeps the guarded load, i.e. the previous IR.
fn admitted_length_load(blk: &mut LlBlock, handle: &str) -> String {
    if grow_for_push_enabled() {
        let ptr = blk.inttoptr(I64, handle);
        blk.load(I32, &ptr)
    } else {
        blk.safe_load_i32_from_ptr(handle)
    }
}

/// Metadata may admit the #7839 append tier because that tier tests the live
/// result bits before doing GC bookkeeping. A lying numeric operand makes JS
/// `+` produce a heap value; the pointer test then takes the note/barrier
/// arm, so the annotation selects a checked lowering, not an answer.
fn guarded_numeric_add_push_candidate(ctx: &FnCtx<'_>, value: &Expr) -> bool {
    if is_numeric_expr(ctx, value) {
        return true;
    }
    match value {
        Expr::LocalGet(id) => matches!(
            ctx.local_type_hint(id),
            Some(perry_hir::types::Type::Number | perry_hir::types::Type::Int32)
        ),
        Expr::Binary {
            op: perry_hir::BinaryOp::Add,
            left,
            right,
            ..
        } => {
            guarded_numeric_add_push_candidate(ctx, left)
                && guarded_numeric_add_push_candidate(ctx, right)
        }
        _ => false,
    }
}

/// The expression's result: the new length per ES2024 `Array.prototype.push`.
///
/// `js_array_length` is NOT a field read — it resolves Proxy arrays through
/// the `get` trap and probes the registered-Set/Map side tables — and a
/// statement-position `arr.push(x);` discards its result, so on push-heavy
/// workloads it was 8–13% of the run computing a number nobody reads.
/// `value_discarded` is the `mem::take`n per-expression signal from
/// `dispatch::lower_expr` (#7590: it reaches exactly the statement's own
/// expression, never an operand — a consumed `n = arr.push(x)` always
/// computes the real length). When set, the placeholder constant is returned
/// without emitting the call.
/// The `nofwd` admission test for a #7839 numeric push: the integrity mask
/// `0x0007` PLUS the three `_reserved` states in which
/// `js_gc_note_slot_layout` does real work for a **non-pointer** value stored
/// into a `GC_TYPE_ARRAY`. Every other state that function can be in is a
/// provable no-op for such a value (see
/// [`emit_numeric_push_bookkeeping_pointer_tested`]).
///
/// * `0x0007` `FROZEN|SEALED|NO_EXTEND` — the integrity bits. Element
///   descriptors (a non-writable `length`) and an own `push` live in the
///   array's named layout, which every push admission tests beside the mask
///   (`emit_array_has_named_layout`).
/// * `0x0800` `GC_ARRAY_ELEMENT_SHAPE` — a live element-shape proof (#7480).
///   `note_element_store` must CLEAR it when a non-object lands in the array,
///   and that call sits ahead of every early return in `layout_note_slot`.
/// * `0x1000` — `GC_OBJ_TYPED_LAYOUT_INTACT` as `layout_note_slot` reads it
///   (`GC_ARRAY_RAW_F64_HOLES` as `gc::types` writes it for an array; the two
///   share the bit and are disjoint by `obj_type`). Set, it routes into the
///   typed-descriptor probe, whose `slot_index >= slot_count` arm downgrades.
/// * `0x2000` `GC_LAYOUT_ALL_POINTERS` — a non-pointer store into an
///   all-pointer array calls `layout_mark_unknown`, which is a real state
///   change, not a no-op.
///
/// `GC_LAYOUT_SIDE_MASK` is deliberately absent. Skipping the note there leaves
/// a stale set bit over a non-pointer, and `mark_field_into_worklist`
/// re-validates every slot word, so the cost is one rejected visit and never a
/// stranded child — the identical argument `class_field_store_needs_layout_note`
/// already ships.
///
/// Failing this test costs the push its inline store: it takes
/// `js_array_push_f64`, which notes the slot exactly as it always did. So a
/// widening here can only ever be slower, never wrong — the same direction of
/// approximation `emit_may_carry_heap_pointer_check` documents.
///
/// `0x0007 | 0x3800` == `0x3807` == 14343.
const ARRAY_PUSH_NUMERIC_CLEAN_I16: &str = "14343";

/// Header admission mask for the dynamic pointer-append bookkeeping fast arm.
///
/// A generic value cannot use #7469's static all-pointer-array tier, but its
/// live bits can still prove a heap pointer (`POINTER_TAG`, or a `STRING_TAG`
/// heap string) at the store. When the receiver also carries
/// `SIDE_MASK | ALL_POINTERS`, with both raw-f64 flags and the optional
/// homogeneous element-shape proof clear, the generic calls are dead:
///
/// * appending it preserves the all-pointer GC layout;
/// * both raw-f64 flags are already clear, so the numeric-layout note is a
///   no-op.
///
/// `0xF880` is `LAYOUT_STATE_MASK | ALL_POINTERS | RAW_F64_HOLES |
/// ELEMENT_SHAPE | RAW_F64_LAYOUT`; the admitted value is exactly
/// `SIDE_MASK | ALL_POINTERS` (`0xA000`). Integrity and prototype cleanliness
/// are checked by the enclosing `apush.nofwd` block as before.
const ARRAY_PUSH_POINTER_LAYOUT_MASK_I16: &str = "63616";
const ARRAY_PUSH_POINTER_LAYOUT_EXPECT_I16: &str = "40960";

/// The slot an inline push fills: `(length, element address)`.
fn push_slot(blk: &mut LlBlock, arr_handle: &str) -> (String, String) {
    let length = admitted_length_load(blk, arr_handle);
    let length_i64 = blk.zext(I32, &length, I64);
    let byte_offset = blk.shl(I64, &length_i64, "3");
    let elements_addr = blk.array_elements_addr(arr_handle);
    let element_addr = blk.add(I64, &elements_addr, &byte_offset);
    (length, element_addr)
}

/// The bookkeeping of a dynamically typed append, all of it before the store
/// (the caller writes the slot and the length in the continuation): the kind
/// note, the generation-tested write barrier, then the layout note. Both notes
/// are bypassed when the value and receiver's live header jointly prove the
/// pointer-only case. The barrier is not part of that bypass: an all-pointer
/// layout says which slots the collector scans, not that an old parent cannot
/// receive a young child.
fn emit_dynamic_pointer_push_bookkeeping(
    ctx: &mut FnCtx<'_>,
    arr_handle: &str,
    value_double: &str,
    value_bits_override: Option<&str>,
    object_flags: &str,
    layout_note_needed: bool,
    write_barrier_needed: bool,
) -> (String, String) {
    let (length, element_addr, value_bits) = {
        let blk = ctx.block();
        let (length, element_addr) = push_slot(blk, arr_handle);
        let value_bits = value_bits_override
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| blk.bitcast_double_to_i64(value_double));
        (length, element_addr, value_bits)
    };
    // A heap string is pointer-bearing exactly like an object pointer, so it
    // is admitted by the same header proof. `layout_pointer_bearing_bits`
    // accepts a `STRING_TAG` payload iff it is non-zero; a string below the
    // `>= 0x1000` floor takes the full sequence.
    let fast = {
        let blk = ctx.block();
        let top16 = blk.lshr(I64, &value_bits, "48");
        let is_object_pointer = blk.icmp_eq(I64, &top16, crate::nanbox::POINTER_TAG_TOP16_I64);
        // Emitted inline for speed; `value/string_word.rs` is the runtime's copy.
        let is_heap_string = blk.icmp_eq(I64, &top16, crate::nanbox::STRING_TAG_TOP16_I64);
        let payload = blk.and(I64, &value_bits, crate::nanbox::POINTER_MASK_I64);
        let payload_valid = blk.icmp_uge(I64, &payload, "4096");
        let string_ok = blk.and(I1, &is_heap_string, &payload_valid);
        let admitted_value = blk.or(I1, &is_object_pointer, &string_ok);
        let proof_bits = blk.and(I16, object_flags, ARRAY_PUSH_POINTER_LAYOUT_MASK_I16);
        let pointer_layout = blk.icmp_eq(I16, &proof_bits, ARRAY_PUSH_POINTER_LAYOUT_EXPECT_I16);
        blk.and(I1, &admitted_value, &pointer_layout)
    };
    // The kind note. This helper is selected only for a value whose static
    // construction cannot prove numeric, so the note is owed whenever the
    // joint live proof fails.
    let kind_idx = ctx.new_block("apush.pointer_layout.kind");
    let kind_done_idx = ctx.new_block("apush.pointer_layout.kind_done");
    let kind_label = ctx.block_label(kind_idx);
    let kind_done_label = ctx.block_label(kind_done_idx);
    ctx.block().cond_br(&fast, &kind_done_label, &kind_label);
    ctx.current_block = kind_idx;
    emit_array_numeric_write_note_on_block(ctx.block(), arr_handle, &value_bits);
    ctx.block().br(&kind_done_label);
    ctx.current_block = kind_done_idx;
    if write_barrier_needed {
        // `arr_handle` reached this block through the `nofwd` header test, so
        // it is a live, non-forwarded GC array user pointer, the precondition
        // for reading its header byte.
        emit_write_barrier_slot_generation_tested(
            ctx,
            arr_handle,
            arr_handle,
            &element_addr,
            &value_bits,
            "apush",
        );
    }
    if layout_note_needed {
        // Last: it describes the array with the pushed element in it.
        let note_idx = ctx.new_block("apush.pointer_layout.bookkeeping");
        let done_idx = ctx.new_block("apush.pointer_layout.done");
        let note_label = ctx.block_label(note_idx);
        let done_label = ctx.block_label(done_idx);
        ctx.block().cond_br(&fast, &done_label, &note_label);
        ctx.current_block = note_idx;
        emit_layout_note_slot_on_block(ctx.block(), arr_handle, &length, &value_bits);
        ctx.block().br(&done_label);
        ctx.current_block = done_idx;
    }
    (length, element_addr)
}

/// #7839 — the inline array append's GC bookkeeping behind ONE live test.
///
/// The `apush.inbounds` store used to pay `js_gc_note_slot_layout`
/// unconditionally and then an `ldar` on
/// `PERRY_INCREMENTAL_MARK_BARRIER_ACTIVE_COUNT` for the barrier gate —
/// cross-crate obligations on *every* element of a `number[]` push loop, where
/// all are dead. `bench/push_num.ts` is 20M such pushes.
///
/// The static proof that would retire them (`array_store_needs_layout_note` →
/// `expr_produces_non_pointer_bits_by_construction`) cannot be made for the
/// shape that matters: `keep.push(base + j)` is an `Expr::Binary { Add }`, and
/// that arm answers `false` unconditionally because `+` is string concatenation
/// for non-numeric operands. It fires only for a bare canonical-i32 local
/// (`keep.push(j)`), which is why the same loop is ~1.7x faster written that
/// way. This is #7511's answer to the identical problem on class fields: ask
/// the question ONCE inline, on the live bits, and branch over all of them.
///
/// Why each obligation is dead when the test says no:
///
/// * `js_write_barrier_slot` opens with `barrier_child_prologue`, which returns
///   immediately when `decode_heap_addr(child) == 0`. The predicate is a
///   superset of every address that decoder resolves.
/// * `js_gc_note_slot_layout` for a non-pointer value is a no-op in every
///   layout state EXCEPT three, and reaching this block already PROVES all
///   three clear: [`ARRAY_PUSH_NUMERIC_CLEAN_I16`] widens the `nofwd`
///   integrity mask to cover them, so the array's half of the proof costs a
///   wider constant on an `and` that was being emitted anyway, and this block
///   has only the value left to test.
///
/// Gated on `value_is_numeric` at the call site, so a pointer-pushing loop
/// (`churn`, `tree`, `push_cls`) emits byte-identical IR to before rather than
/// paying the predicate for a test it always fails. That also keeps
/// `js_array_note_numeric_write` out of the picture: it is already statically
/// elided for exactly this class of value.
///
/// All of it runs before the store: the barrier, then the layout note. The
/// caller writes the slot and the length in the continuation.
fn emit_numeric_push_bookkeeping_pointer_tested(
    ctx: &mut FnCtx<'_>,
    arr_handle: &str,
    value_double: &str,
    value_bits_override: Option<&str>,
    layout_note_needed: bool,
    write_barrier_needed: bool,
) -> (String, String) {
    let (length, element_addr, value_bits) = {
        let blk = ctx.block();
        let (length, element_addr) = push_slot(blk, arr_handle);
        let value_bits = value_bits_override
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| blk.bitcast_double_to_i64(value_double));
        (length, element_addr, value_bits)
    };
    let bookkeeping_idx = ctx.new_block("apush.gc_bookkeeping");
    let done_idx = ctx.new_block("apush.gc_bookkeeping.done");
    let bookkeeping_label = ctx.block_label(bookkeeping_idx);
    let done_label = ctx.block_label(done_idx);
    {
        let blk = ctx.block();
        let may_carry_pointer = emit_may_carry_heap_pointer_check(blk, &value_bits);
        blk.cond_br(&may_carry_pointer, &bookkeeping_label, &done_label);
    }
    ctx.current_block = bookkeeping_idx;
    if write_barrier_needed {
        // `arr_handle` reached here through the `nofwd` header test, so it is a
        // live, non-forwarded GC array user pointer — the precondition for
        // reading its header byte. The generation test stays: this arm is
        // reached for real pointer children too.
        emit_write_barrier_slot_generation_tested(
            ctx,
            arr_handle,
            arr_handle,
            &element_addr,
            &value_bits,
            "apush",
        );
    }
    if layout_note_needed {
        emit_layout_note_slot_on_block(ctx.block(), arr_handle, &length, &value_bits);
    }
    ctx.block().br(&done_label);
    ctx.current_block = done_idx;
    (length, element_addr)
}

fn emit_array_handle_length(
    ctx: &mut FnCtx<'_>,
    array_handle: &str,
    value_discarded: bool,
) -> String {
    if value_discarded {
        return double_literal(0.0);
    }
    let len_i32 = crate::expr::array_length::emit_array_length_i32(ctx, array_handle);
    ctx.block().uitofp(I32, &len_i32, DOUBLE)
}

fn emit_array_box_length(ctx: &mut FnCtx<'_>, array_box: &str, value_discarded: bool) -> String {
    if value_discarded {
        return double_literal(0.0);
    }
    let blk = ctx.block();
    let array_handle = unbox_to_i64(blk, array_box);
    emit_array_handle_length(ctx, &array_handle, false)
}

/// Publish a (possibly reallocated) array head back into whichever storage
/// backs `array_id`.
///
/// Extracted verbatim from `Expr::ArrayPush`'s generic tail in #7634 so that
/// the spread arm and the spec-order arm share one copy: three sites emitting
/// the same five-way storage chain is three places for the #5459 fall-through
/// to be got wrong. The shared boxed writer returns before the capture-slot
/// store below. Replacing the box pointer in a capture with the array pointer
/// would make the next push treat the array as the box and lose write-back.
///
/// `what` names the caller for the "local not in scope" diagnostic.
pub(super) fn emit_push_writeback(
    ctx: &mut FnCtx<'_>,
    array_id: u32,
    new_box: &str,
    what: &str,
) -> Result<()> {
    // Boxed var takes priority: write through the box so every closure sharing
    // the box sees the new pointer.
    if crate::scope_env::access::write_back_boxed_local(ctx, array_id, new_box)? {
        return Ok(());
    }
    if let Some(&capture_idx) = ctx.closure_captures.get(&array_id) {
        let closure_ptr = super::current_closure_ptr_value(ctx, &format!("{what} captured"))?;
        let idx_str = capture_idx.to_string();
        let new_bits = ctx.block().bitcast_double_to_i64(new_box);
        ctx.block().call_void(
            "js_closure_set_capture_bits",
            &[(I64, &closure_ptr), (I32, &idx_str), (I64, &new_bits)],
        );
        // The runtime capture setter owns the precise slot barrier.
    } else if let Some(slot) = ctx.locals.get(&array_id).cloned() {
        ctx.block().store(DOUBLE, new_box, &slot);
    } else if let Some(global_name) = ctx.module_globals.get(&array_id).cloned() {
        let g_ref = format!("@{}", global_name);
        // GC_STORE_AUDIT(ROOT): module global array slot is a registered mutable GC root.
        emit_root_nanbox_store_on_block(ctx.block(), new_box, &g_ref);
    } else {
        return Err(anyhow!("{}({}): local not in scope", what, array_id));
    }
    Ok(())
}

/// Where an inline push tier's receiver binding lives. A slow arm that
/// replaced the head publishes the new one there; the inline store leaves the
/// head, and so the binding, alone.
enum PushReceiverHome {
    /// A stack slot of this function.
    Slot(String),
    /// A module-global root cell.
    Global(String),
    /// Any other binding (a box, a scope slot, a closure capture), written by
    /// [`emit_push_writeback`].
    Shared(u32),
    /// The spec-ordered push: the argument may have rebound `array_id`, so the
    /// head is published only where `still_bound` (an `i1` computed after the
    /// argument) holds.
    IfStillBound { array_id: u32, still_bound: String },
}

impl PushReceiverHome {
    fn resolve(ctx: &FnCtx<'_>, array_id: u32) -> Self {
        // A module global keeps its global storage even where the closure
        // analysis lists it as boxed (`scope_env::access`).
        let boxed =
            ctx.boxed_vars.contains(&array_id) && !ctx.module_globals.contains_key(&array_id);
        if boxed || ctx.closure_captures.contains_key(&array_id) {
            return Self::Shared(array_id);
        }
        if let Some(slot) = ctx.locals.get(&array_id) {
            return Self::Slot(slot.clone());
        }
        if let Some(name) = ctx.module_globals.get(&array_id) {
            return Self::Global(format!("@{}", name));
        }
        Self::Shared(array_id)
    }

    /// Publish `new_box`. May end the current block.
    fn store_head(&self, ctx: &mut FnCtx<'_>, new_box: &str) -> Result<()> {
        match self {
            Self::Slot(slot) => ctx.block().store(DOUBLE, new_box, slot),
            // GC_STORE_AUDIT(ROOT): module global array slot is a registered
            // mutable GC root.
            Self::Global(g_ref) => emit_root_nanbox_store_on_block(ctx.block(), new_box, g_ref),
            Self::Shared(array_id) => emit_push_writeback(ctx, *array_id, new_box, "ArrayPush")?,
            Self::IfStillBound {
                array_id,
                still_bound,
            } => {
                let wb_idx = ctx.new_block("apush.spec.writeback");
                let done_idx = ctx.new_block("apush.spec.done");
                let wb_label = ctx.block_label(wb_idx);
                let done_label = ctx.block_label(done_idx);
                ctx.block().cond_br(still_bound, &wb_label, &done_label);
                ctx.current_block = wb_idx;
                emit_push_writeback(ctx, *array_id, new_box, "ArrayPush")?;
                ctx.block().br(&done_label);
                ctx.current_block = done_idx;
            }
        }
        Ok(())
    }
}

/// What the static facts say about one append's value and receiver.
#[derive(Clone, Copy)]
struct AppendFacts {
    /// #7469: the receiver's element layout was declared all-pointer at its
    /// allocation site, and the value is a fresh heap allocation.
    declared_all_pointer: bool,
    layout_note_needed: bool,
    write_barrier_needed: bool,
    value_is_statically_numeric: bool,
    /// #7839: the bookkeeping calls sit behind one live test of the value.
    guarded_numeric_bookkeeping: bool,
    /// The receiver is typed a dense raw-f64 array and the value is only
    /// annotated a Number: a boxed word stored verbatim would break the
    /// layout, so the inline store also demands a value that is no NaN. Every
    /// tagged word is one.
    test_plain_number: bool,
}

fn lower_array_push_value(
    ctx: &mut FnCtx<'_>,
    value: &Expr,
    layout_note_needed: bool,
    write_barrier_needed: bool,
) -> Result<(String, Option<String>)> {
    if !layout_note_needed && !write_barrier_needed {
        return Ok((lower_expr(ctx, value)?, None));
    }

    let lowered = lower_expr_native(ctx, value, ExpectedNativeRep::JsValueBits)?;
    let value_bits = lowered.value.clone();
    let value_double = ctx.block().bitcast_i64_to_double(&value_bits);
    ctx.record_lowered_value_with_access_mode(
        "ArrayPush",
        None,
        "array_push.slot_value_bits",
        &lowered,
        AccessRecord {
            bounds_state: None,
            alias_state: None,
            access_mode: None,
            materialization_reason: None,
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec![
                format!("layout_note_needed={}", layout_note_needed as u8),
                format!("write_barrier_needed={}", write_barrier_needed as u8),
                "boxed_at=array_push_slot_or_runtime_helper_edge".to_string(),
            ],
        },
    );
    Ok((value_double, Some(value_bits)))
}

/// Does evaluating `arg` **rebind** `array_id` — assign the binding a different
/// array — rather than merely mutate the array it names?
///
/// Only a direct `LocalSet` / `Update` on that id, in this expression, can do
/// it without the binding also being reachable from other code. A closure
/// LITERAL inside the argument is answered `true` without looking inside:
/// `walk_expr_children` deliberately does not descend into a closure body, and
/// "a closure that assigns it is boxed, so [`push_receiver_is_rebindable`]'s
/// other clause catches it" is a second-order argument this predicate should
/// not rest on.
fn expr_rebinds_local(arg: &Expr, array_id: u32) -> bool {
    match arg {
        Expr::LocalSet(id, _) | Expr::Update { id, .. } => {
            if *id == array_id {
                return true;
            }
        }
        Expr::Closure { .. } => return true,
        _ => {}
    }
    let mut found = false;
    perry_hir::walker::walk_expr_children(arg, &mut |child| {
        found = found || expr_rebinds_local(child, array_id);
    });
    found
}

/// Is the receiver binding of `arr.push(arg)` reachable for **rebinding** while
/// `arg` is evaluated? (#7634)
///
/// ES2024 evaluates the `MemberExpression` `arr.push` to a Reference *before*
/// the argument list, so the push must land on the array `arr` named at that
/// moment. Perry lowers the argument first and reads the receiver afterwards,
/// which observes whatever `arg` left in the binding. That divergence is
/// **unobservable unless the binding can change**, and this predicate is the
/// as-if test: when it answers `false`, the two orders name the same array and
/// the historical lowering — with its inline fast tiers and its `Reuse` verdict
/// from `operand_protection` — is kept byte for byte.
///
/// It answers `true` in exactly three cases:
///
///  * `arg` rebinds the id itself ([`expr_rebinds_local`]);
///  * the binding is **boxed** — `collect_boxed_vars`' rule is "captured AND
///    mutated", so a boxed id is one some closure or the enclosing function
///    assigns. A captured-but-never-assigned array is not boxed and stays on
///    the fast path, which is why `items.forEach(x => rows.push(f(x)))` costs
///    nothing;
///  * the binding is a module global, which any function can assign.
///
/// The last two additionally require the argument to be able to reach a
/// collection point at all (`any_operand_may_collect`, the same window
/// predicate every rooting decision in this crate consults). `g.push(1)` on a
/// module global cannot rebind anything: there is no call to do it in.
pub(super) fn push_receiver_is_rebindable(ctx: &FnCtx<'_>, array_id: u32, arg: &Expr) -> bool {
    if expr_rebinds_local(arg, array_id) {
        return true;
    }
    let reachable_from_other_code =
        ctx.boxed_vars.contains(&array_id) || ctx.module_globals.contains_key(&array_id);
    reachable_from_other_code && rooting::any_operand_may_collect(ctx, std::iter::once(arg))
}

/// The spec-ordered push: receiver first, rooted across the argument.
///
/// Reached only when [`push_receiver_is_rebindable`] says the order is
/// observable, which is also exactly when the receiver acquires a rooting
/// window — the receiver is now live across arbitrary user code, so it is an
/// operand group rather than a post-argument load. The two are one change
/// (#7634's own framing) and `operand_protection` supplies the `Root`: a local
/// or a module global is deliberately NOT `Reload`-able, because re-deriving it
/// would observe the argument's assignment, which is the bug.
///
/// The append itself is the ordinary inline tier over the rooted receiver.
/// Its head write-back is guarded on the binding still naming the array that
/// was pushed onto ([`PushReceiverHome::IfStillBound`]): `a.push(f())` with
/// `f` setting `a = [9]` must not overwrite `[9]` with the grown `[1,2]`. Where
/// the store is skipped, aliases stay valid through the forwarding pointer the
/// growth installs (issue #233), exactly as they do for `const x = a;
/// a.push(1)`.
fn lower_array_push_spec_order(
    ctx: &mut FnCtx<'_>,
    array_id: u32,
    array_expr: &Expr,
    value: &Expr,
    facts: AppendFacts,
    value_discarded: bool,
) -> Result<String> {
    rooting::with_operands_rooted_across(
        ctx,
        std::slice::from_ref(&array_expr),
        std::slice::from_ref(&value),
        |ctx| {
            lower_array_push_value(
                ctx,
                value,
                facts.layout_note_needed,
                facts.write_barrier_needed,
            )
        },
        |ctx, vals, (v, v_bits)| {
            let recv_box = vals[0].clone();
            // The binding as it stands NOW. Equal to `recv_box` unless the
            // argument rebound it.
            let cur_box = lower_expr(ctx, array_expr)?;
            let blk = ctx.block();
            let recv_bits = blk.bitcast_double_to_i64(&recv_box);
            let cur_bits = blk.bitcast_double_to_i64(&cur_box);
            let still_bound = blk.icmp_eq(I64, &cur_bits, &recv_bits);
            let home = PushReceiverHome::IfStillBound {
                array_id,
                still_bound,
            };
            let receiver_test = push_receiver_needs_pointer_test(ctx, array_id);
            lower_inline_append(
                ctx,
                &home,
                &recv_box,
                (&v, v_bits.as_deref()),
                facts,
                AppendMode {
                    receiver_test,
                    owned: false,
                    value_discarded,
                },
            )
        },
    )
}

/// [`lower_array_push_spec_order`] for `arr.push(...src)`.
fn lower_array_push_spread_spec_order(
    ctx: &mut FnCtx<'_>,
    array_id: u32,
    array_expr: &Expr,
    source: &Expr,
    value_discarded: bool,
) -> Result<String> {
    rooting::with_operands_rooted(ctx, &[array_expr, source], |ctx, vals| {
        let recv_box = vals[0].clone();
        let src_box = vals[1].clone();
        let cur_box = lower_expr(ctx, array_expr)?;
        let blk = ctx.block();
        let recv_bits = blk.bitcast_double_to_i64(&recv_box);
        let cur_bits = blk.bitcast_double_to_i64(&cur_box);
        let still_bound = blk.icmp_eq(I64, &cur_bits, &recv_bits);
        let dst_handle = unbox_cell_or_zero(blk, &recv_box);
        let new_handle = blk.call(
            I64,
            "js_array_spread_append",
            &[(I64, &dst_handle), (DOUBLE, &src_box)],
        );
        let new_box = nanbox_pointer_inline(blk, &new_handle);

        let wb_idx = ctx.new_block("apushspread.spec.writeback");
        let done_idx = ctx.new_block("apushspread.spec.done");
        let wb_label = ctx.block_label(wb_idx);
        let done_label = ctx.block_label(done_idx);
        ctx.block().cond_br(&still_bound, &wb_label, &done_label);

        ctx.current_block = wb_idx;
        emit_push_writeback(ctx, array_id, &new_box, "ArrayPushSpread")?;
        ctx.block().br(&done_label);

        ctx.current_block = done_idx;
        Ok(emit_array_handle_length(ctx, &new_handle, value_discarded))
    })
}

/// Flags in the object's `GcHeader::_reserved` word any of which takes the
/// receiver off the plain-data-property path: `OBJ_FLAG_FROZEN` (0x01),
/// `OBJ_FLAG_SEALED` (0x02), `OBJ_FLAG_NO_EXTEND` (0x04) and
/// `OBJ_FLAG_HAS_DESCRIPTORS` (0x800). The field write-back below is a
/// repair, not a user store: on such a receiver it is skipped rather than
/// risk a throw or an accessor, and the field keeps working through the
/// forwarding stub as it always did.
const FIELD_WRITEBACK_BLOCKING_FLAGS_I16: &str = "2055";
const POINTER_TAG_HI16: &str = "32765"; // 0x7FFD
const HANDLE_BAND_TOP: &str = crate::expr::receiver_range::HANDLE_BAND_TOP_LITERAL;
const HANDLE_MASK_48: &str = "281474976710655"; // 0x0000_FFFF_FFFF_FFFF

/// `method_site::inline_tier_needs_pointer_test` for the push receiver
/// `array_id`: an owned local slot (born from a literal here, never rebound)
/// needs no test.
fn push_receiver_needs_pointer_test(ctx: &FnCtx<'_>, array_id: u32) -> bool {
    let owned = matches!(
        PushReceiverHome::resolve(ctx, array_id),
        PushReceiverHome::Slot(_)
    ) && ctx.loop_pushed_arrays.owned.contains(&array_id);
    crate::method_site::inline_tier_needs_pointer_test(ctx, array_id, owned, "push")
}

/// `Expr::ArrayPush`. When `field_writeback` names a class field (the
/// `perry-transform::field_push_local_bind` expansion of `this.f.push(v)`),
/// the append is followed by the field write-back the HIR cannot express:
/// the receiver local's HANDLE BITS are compared before and after the push
/// and, when they differ, `this.f` is re-pointed at the local. A JS-level
/// `!==` cannot do this — a growing append leaves the old head forwarding to
/// the new one and equality sees through forwarding (#8897), so the field
/// would keep the stub and every later `this.f.length` / `this.f[i]` would
/// take the dynamic property path.
pub(crate) fn lower(ctx: &mut FnCtx<'_>, expr: &Expr, value_discarded: bool) -> Result<String> {
    let Expr::ArrayPush {
        array_id,
        field_writeback: Some(field),
        ..
    } = expr
    else {
        return lower_inner(ctx, expr, value_discarded);
    };
    // The head BEFORE the append, ROOTED across it. The push evaluates the
    // argument and can collect, so the compare below must see the head where
    // the collector left it: bits taken before the push and compared after it
    // are a stale-register use (gc-root-dominance's curated budget counted
    // exactly this compare), and a copy of the loop around it copies the use.
    // Rooted, a collection that moves the array updates this slot, the local
    // and the field alike, so "unequal" means the append re-allocated and
    // nothing else.
    let before_box = lower_expr(ctx, &Expr::LocalGet(*array_id))?;
    rooting::with_rooted_group(ctx, 1, |ctx, group| {
        let before = group.adopt_emitted(ctx, Repr::Boxed, &before_box, true);
        let result = lower_inner(ctx, expr, value_discarded)?;
        emit_field_push_writeback(ctx, *array_id, field, group, before)?;
        Ok(result)
    })
}

/// The write-back half of [`lower`]: `if (bits(local) != before && this is
/// a plain object && bits(this.<field>) == before) this.<field> = local`, as
/// an ordinary `PropertySet` lowering (class-field IC, barrier and layout
/// note included) behind three inline tests, all off the hot path (the
/// first fails whenever the append did not re-allocate). The header test is
/// what makes the repair unobservable: it runs only on a `GC_TYPE_OBJECT`
/// receiver with none of [`FIELD_WRITEBACK_BLOCKING_FLAGS_I16`] set, i.e. a
/// plain data-property store. The field test is what makes it a REPAIR and
/// not a store: the receiver was read before the argument was evaluated
/// (`let __push_recv = this.f` precedes the push), so an argument that
/// assigns `this.f` itself — `this.f.push(this.reset())` — must win, and it
/// does, because the field then no longer holds the captured head. (A
/// collection that already rewrote the field to the moved array fails the
/// same test and skips a store that would have been redundant.)
///
/// `before` is the rooted pre-append head. It is re-read at each compare, so
/// no compare holds bits across a point that can collect (the field read in
/// `apush.field.still_held` can take the IC's slow path).
fn emit_field_push_writeback(
    ctx: &mut FnCtx<'_>,
    array_id: u32,
    field: &str,
    group: &rooting::RootedGroup<'_>,
    before: rooting::EmittedValue,
) -> Result<()> {
    let after_box = lower_expr(ctx, &Expr::LocalGet(array_id))?;
    let this_box = lower_expr(ctx, &Expr::This)?;
    let before_box = group.reread_emitted(ctx, before);

    let deref_idx = ctx.new_block("apush.field.deref");
    let field_idx = ctx.new_block("apush.field.still_held");
    let store_idx = ctx.new_block("apush.field.writeback");
    let done_idx = ctx.new_block("apush.field.done");
    let deref_label = ctx.block_label(deref_idx);
    let field_label = ctx.block_label(field_idx);
    let store_label = ctx.block_label(store_idx);
    let done_label = ctx.block_label(done_idx);

    {
        let blk = ctx.block();
        let after_bits = blk.bitcast_double_to_i64(&after_box);
        let before_bits = blk.bitcast_double_to_i64(&before_box);
        let same = blk.icmp_eq(I64, &after_bits, &before_bits);
        let this_bits = blk.bitcast_double_to_i64(&this_box);
        let tag = blk.lshr(I64, &this_bits, "48");
        let is_ptr = blk.icmp_eq(I64, &tag, POINTER_TAG_HI16);
        let handle = blk.and(I64, &this_bits, HANDLE_MASK_48);
        let above_band = blk.icmp_ugt(I64, &handle, HANDLE_BAND_TOP);
        let ptr_ok = blk.and(I1, &is_ptr, &above_band);
        let moved = blk.icmp_eq(I1, &same, "false");
        let deref = blk.and(I1, &moved, &ptr_ok);
        blk.cond_br(&deref, &deref_label, &done_label);
    }

    ctx.current_block = deref_idx;
    {
        let blk = ctx.block();
        let this_bits = blk.bitcast_double_to_i64(&this_box);
        let handle = blk.and(I64, &this_bits, HANDLE_MASK_48);
        let obj_ptr = blk.inttoptr(I64, &handle);
        // GcHeader precedes the object: obj_type @-8 (i8), _reserved @-6 (i16).
        let gtype_ptr = blk.gep(I8, &obj_ptr, &[(I64, "-8")]);
        let gtype = blk.load(I8, &gtype_ptr);
        let is_object = crate::target_layout::emit_object_has_meta_word(blk, I8, &gtype);
        let res_ptr = blk.gep(I8, &obj_ptr, &[(I64, "-6")]);
        let reserved = blk.load(I16, &res_ptr);
        let blocking = blk.and(I16, &reserved, FIELD_WRITEBACK_BLOCKING_FLAGS_I16);
        let plain = blk.icmp_eq(I16, &blocking, "0");
        let plain_object = blk.and(I1, &is_object, &plain);
        blk.cond_br(&plain_object, &field_label, &done_label);
    }

    ctx.current_block = field_idx;
    let field_box = lower_expr(
        ctx,
        &Expr::property_get_unsited(Box::new(Expr::This), field.to_string()),
    )?;
    let before_box = group.reread_emitted(ctx, before);
    {
        let blk = ctx.block();
        let field_bits = blk.bitcast_double_to_i64(&field_box);
        let before_bits = blk.bitcast_double_to_i64(&before_box);
        let still_held = blk.icmp_eq(I64, &field_bits, &before_bits);
        blk.cond_br(&still_held, &store_label, &done_label);
    }

    ctx.current_block = store_idx;
    lower_expr(
        ctx,
        &Expr::PropertySet {
            object: Box::new(Expr::This),
            property: field.to_string(),
            value: Box::new(Expr::LocalGet(array_id)),
            byte_offset: 0,
            byte_end: 0,
        },
    )?;
    ctx.block().br(&done_label);

    ctx.current_block = done_idx;
    Ok(())
}

/// How the append is emitted.
#[derive(Clone, Copy)]
pub(crate) struct AppendMode {
    pub(crate) receiver_test: bool,
    pub(crate) owned: bool,
    pub(crate) value_discarded: bool,
}

/// The inline append of `value` (its box, and its bits where the lowering
/// already has them) to the array behind `arr_box`:
///
/// ```text
/// if forwarded, or no plain live array: the complete runtime push
/// else if length < capacity:            store the element, length + 1
/// else:                                 grow, then the same store
/// ```
///
/// The runtime push repeats a classification (heap range, forwarding chain,
/// length and capacity sanity) that a plain array's own header answers in a
/// few loads. The head changes only in the slow arms, which publish the new
/// one to `home`.
///
/// `owned`: the receiver cannot be a forwarded stub (every growth stores the
/// new head back into its slot, and a collection reloads the slot), an Array
/// subclass, or carry a named layout (an own property, a descriptor, an own
/// `push`). Those probes are constants, and LLVM drops their loads. The
/// integrity/layout mask, the prototype admission and the room test still run.
fn lower_inline_append(
    ctx: &mut FnCtx<'_>,
    home: &PushReceiverHome,
    arr_box: &str,
    (v, v_bits): (&str, Option<&str>),
    facts: AppendFacts,
    AppendMode {
        receiver_test,
        owned,
        value_discarded,
    }: AppendMode,
) -> Result<String> {
    let AppendFacts {
        declared_all_pointer,
        layout_note_needed,
        write_barrier_needed,
        value_is_statically_numeric,
        guarded_numeric_bookkeeping,
        test_plain_number,
    } = facts;
    let apush_meta_offset = crate::target_layout::object_meta_slot_offset_bytes(
        ctx.target_triple,
        crate::target_layout::HeaderForm::Meta,
    )
    .to_string();
    let arr_handle = unbox_to_i64(ctx.block(), arr_box);
    // A receiver that is no heap pointer has no header to read: it
    // takes the forwarded arm, whose push entry sends it to the
    // ordinary `Get` + `Call` (`OwnPushJoin::with_receiver_test`).
    let pointer_miss_idx = receiver_test.then(|| {
        let hdr_idx = ctx.new_block("apush.recv.hdr");
        let miss_idx = ctx.new_cold_block("apush.recv.miss");
        let hdr_label = ctx.block_label(hdr_idx);
        let miss_label = ctx.block_label(miss_idx);
        super::array_push_own::emit_heap_pointer_branch(ctx, arr_box, &hdr_label, &miss_label);
        ctx.current_block = hdr_idx;
        miss_idx
    });

    // Issue #233: forwarded arrays must follow the
    // forwarding chain. Route through the runtime which
    // calls clean_arr_ptr_mut and writes into the live
    // head — the inline path's offset-0 length read would
    // otherwise pick up the lower 32 bits of the
    // forwarding pointer (garbage).
    //
    // #7574: the same load also has to prove the payload IS an array: `Expr::ArrayPush` is
    // folded from the receiver's DECLARED type, a hint, never a layout fact (CLAUDE.md,
    // *Known Limitations*). `const a: number[] = new MyArr()` is a `class X extends Array`
    // instance, a plain `ObjectHeader` whose `length` word reads `class_id`; an inline store
    // there lands over `ObjectHeader.keys_array`, a live GC child edge.
    //
    // A `GC_TYPE_OBJECT` receiver may still append inline, through the checked Array
    // in its `ObjectMeta.elements`. Any other non-`GC_TYPE_ARRAY` receiver goes to
    // `js_array_push_f64`, the slow arm forwarding already uses, which resolves an
    // array-like object receiver onto the spec-generic engine.
    //
    // #11021: the forwarded and realloc arms are where an own
    // `push` lands — the admission mask below tests
    // the array's named layout, where every own named property
    // lives — and both exit here with the method's return.
    let mut own = OwnPushJoin::with_receiver_test(ctx, arr_box, receiver_test);
    let fwd_idx = ctx.new_block("apush.fwd");
    // An elements-backed Array subclass (`ObjectMeta.elements`)
    // appends to its store: the payload is resolved here and the
    // ordinary room/flag tests and the inline store below run on
    // it, so `sub.push(v)` stops paying a runtime entry whose only
    // job is to follow one pointer.
    let elem_idx = ctx.new_block("apush.elements");
    let elem_meta_idx = ctx.new_block("apush.elements.meta");
    let elem_store_idx = ctx.new_block("apush.elements.store");
    let elem_check_idx = ctx.new_block("apush.elements.check");
    let nofwd_idx = ctx.new_block("apush.nofwd");
    let inbounds_idx = ctx.new_block("apush.inbounds");
    let realloc_idx = ctx.new_block("apush.realloc");
    let replaced_idx = ctx.new_block("apush.replaced");
    let merge_idx = ctx.new_block("apush.merge");

    let fwd_label = ctx.block_label(fwd_idx);
    let elem_label = ctx.block_label(elem_idx);
    let elem_meta_label = ctx.block_label(elem_meta_idx);
    let elem_store_label = ctx.block_label(elem_store_idx);
    let elem_check_label = ctx.block_label(elem_check_idx);
    let nofwd_label = ctx.block_label(nofwd_idx);
    let inbounds_label = ctx.block_label(inbounds_idx);
    let realloc_label = ctx.block_label(realloc_idx);
    let replaced_label = ctx.block_label(replaced_idx);
    let merge_label = ctx.block_label(merge_idx);
    // The heads the runtime pushes returned, with their blocks.
    let mut replaced: Vec<(String, String)> = Vec::with_capacity(2);

    let gc_type = {
        let blk = ctx.block();
        let gc_type_addr = blk.sub(I64, &arr_handle, "8");
        let gc_type_ptr = blk.inttoptr(I64, &gc_type_addr);
        let gc_type = blk.load(I8, &gc_type_ptr);
        let gc_flags_addr = blk.sub(I64, &arr_handle, "7");
        let gc_flags_ptr = blk.inttoptr(I64, &gc_flags_addr);
        let gc_flags = blk.load(I8, &gc_flags_ptr);
        let fwd_bits = blk.and(I8, &gc_flags, "128");
        let fwd_set = blk.icmp_ne(I8, &fwd_bits, "0");
        // A forwarded receiver keeps the runtime arm; a live
        // non-Array receiver gets the elements probe.
        let fwd_set = if owned { "false".to_string() } else { fwd_set };
        blk.cond_br(&fwd_set, &fwd_label, &elem_label);
        gc_type
    };
    if let Some(miss_idx) = pointer_miss_idx {
        ctx.current_block = miss_idx;
        ctx.block().br(&fwd_label);
    }

    // Every load below sits behind a branch that proved its address
    // is inside a live allocation: an Array receiver goes straight
    // to the inline store, only a GC_TYPE_OBJECT receiver reads its
    // meta slot, and `ObjectMeta.elements` (word 12) is read only
    // through a non-null meta pointer. A `select` that substituted
    // the receiver for a null meta pointer still loaded
    // `receiver + 96`, past the end of a small array allocated at
    // the end of a page (an access violation on Windows).
    ctx.current_block = elem_idx;
    {
        let blk = ctx.block();
        let array_receiver = if owned {
            "true".to_string()
        } else {
            crate::target_layout::emit_gc_type_is_array(blk, I8, &gc_type)
        };
        blk.cond_br(&array_receiver, &nofwd_label, &elem_meta_label);
    }
    let elem_probe_end = ctx.block_label(elem_idx);

    ctx.current_block = elem_meta_idx;
    let meta = {
        let blk = ctx.block();
        let is_object = blk.icmp_eq(I8, &gc_type, "2");
        let meta_addr = blk.add(I64, &arr_handle, &apush_meta_offset);
        blk.cond_br(&is_object, &elem_store_label, &fwd_label);
        meta_addr
    };

    ctx.current_block = elem_store_idx;
    let elem_load_idx = ctx.new_block("apush.elements.load");
    let elem_load_label = ctx.block_label(elem_load_idx);
    let meta = {
        let blk = ctx.block();
        let meta_slot = blk.inttoptr(I64, &meta);
        let meta = blk.load(I64, &meta_slot);
        let has_meta = blk.icmp_ne(I64, &meta, "0");
        blk.cond_br(&has_meta, &elem_load_label, &fwd_label);
        meta
    };

    ctx.current_block = elem_load_idx;
    let elem_store = {
        let blk = ctx.block();
        let meta_ptr = blk.inttoptr(I64, &meta);
        let store_slot = blk.gep(I64, &meta_ptr, &[(I64, "12")]);
        let store = blk.load(I64, &store_slot);
        let has_store = blk.icmp_ne(I64, &store, "0");
        // A plain object keeps its index keys in the same word. It is no
        // Array: its `push` is the ordinary property lookup of the runtime arm.
        let flags_offset = crate::runtime_abi::OBJECT_META_FLAGS_OFFSET.to_string();
        let flags_ptr = blk.gep(I8, &meta_ptr, &[(I64, &flags_offset)]);
        let flags = blk.load(I64, &flags_ptr);
        let plain_flag = perry_abi::object_meta_flags::OBJECT_META_FLAG_PLAIN_ELEMENTS.to_string();
        let plain_bits = blk.and(I64, &flags, &plain_flag);
        let array_store = blk.icmp_eq(I64, &plain_bits, "0");
        let ok = blk.and(I1, &has_store, &array_store);
        blk.cond_br(&ok, &elem_check_label, &fwd_label);
        store
    };

    ctx.current_block = elem_check_idx;
    {
        let blk = ctx.block();
        let has_store = blk.icmp_ne(I64, &elem_store, "0");
        let gc_type_addr = blk.sub(I64, &elem_store, "8");
        let gc_type_ptr = blk.inttoptr(I64, &gc_type_addr);
        let store_type = blk.load(I8, &gc_type_ptr);
        let store_is_array = crate::target_layout::emit_gc_type_is_array(blk, I8, &store_type);
        let gc_flags_addr = blk.sub(I64, &elem_store, "7");
        let gc_flags_ptr = blk.inttoptr(I64, &gc_flags_addr);
        let store_flags = blk.load(I8, &gc_flags_ptr);
        let store_fwd = blk.and(I8, &store_flags, "128");
        let store_live = blk.icmp_eq(I8, &store_fwd, "0");
        let mut ok = blk.and(I1, &has_store, &store_is_array);
        ok = blk.and(I1, &ok, &store_live);
        blk.cond_br(&ok, &nofwd_label, &fwd_label);
    }
    let elem_check_end = ctx.block_label(elem_check_idx);

    // FORWARDED branch: route through runtime.
    ctx.current_block = fwd_idx;
    let new_handle = own.emit_push(ctx, &arr_handle, v);
    {
        let blk = ctx.block();
        let new_box = nanbox_pointer_inline(blk, &new_handle);
        home.store_head(ctx, &new_box)?;
        let end = ctx.block().label.clone();
        ctx.block().br(&replaced_label);
        replaced.push((new_handle, end));
    }

    // No forwarding — check the integrity flags, then read
    // length & capacity and branch on capacity. inline_store on
    // length < capacity, slow call on full.
    //
    // A frozen / sealed / non-extensible array, or one carrying
    // per-index/`length` descriptors (in its named layout),
    // must NOT take the raw inline store: `push` performs
    // `Set(O,"length",…,true)`, so a frozen array or one whose
    // `length` was made non-writable must throw a **TypeError**
    // (test262 push/set-length-zero-array-is-frozen and
    // set-length-zero-array-length-is-non-writable), and a
    // descriptor-carrying array needs the descriptor-aware runtime
    // store. All of these route to `js_array_push_f64`, which
    // throws / handles them correctly. The integrity bits live in
    // the GcHeader `_reserved` u16 at `arr - 6` (obj_type u8 at -8,
    // gc_flags u8 at -7, `_reserved` u16 at -6): mask
    // FROZEN|SEALED|NO_EXTEND = 0x7, plus a null named layout.
    ctx.current_block = nofwd_idx;
    let payload = ctx.block().phi(
        I64,
        &[
            (&arr_handle, &elem_probe_end),
            (&elem_store, &elem_check_end),
        ],
    );
    let (live_object_flags, admitted) = {
        let blk = ctx.block();
        let flags_addr = blk.sub(I64, &payload, "6");
        let flags_ptr = blk.inttoptr(I64, &flags_addr);
        let obj_flags = blk.load(I16, &flags_ptr);
        let clean = if declared_all_pointer {
            // #7469 — the elided-bookkeeping admission test. Same
            // `_reserved` load, same one `and` + one `icmp` as the
            // integrity test it replaces, but it additionally
            // demands the array still carry the element-layout
            // declaration this push's elisions rest on. Bits, from
            // `gc/types.rs` + `gc/layout.rs` (GC_TYPE_ARRAY):
            //
            //   0x0007  FROZEN|SEALED|NO_EXTEND
            //           -> must be 0, exactly as below
            //   0x0080  GC_ARRAY_RAW_F64_LAYOUT   -> must be 0
            //   0x1000  GC_ARRAY_RAW_F64_HOLES    -> must be 0
            //   0x2000  GC_LAYOUT_ALL_POINTERS    -> must be 1
            //   0xC000  layout state              -> SIDE_MASK
            //
            // mask 0xF087 == 61575, expected 0xA000 == 40960.
            //
            // The two raw-f64 bits are what makes eliding
            // `js_array_note_numeric_write` sound: its whole body
            // is "clear the numeric layout when the value is not a
            // number", and with both bits already clear there is
            // nothing left for it to clear.
            //
            // `ALL_POINTERS | SIDE_MASK` is what makes eliding
            // `js_gc_note_slot_layout` sound: in that state the
            // collector visits every slot in `0..length`, so the
            // slot this push is about to write is scanned whether
            // or not a mask bit was ever recorded for it.
            //
            // Testing the LIVE header rather than trusting the
            // allocation-site declaration is deliberate. The
            // runtime can revoke it — `rebuild_array_layout`
            // (sort/splice) installs a precise mask,
            // `js_array_is_numeric_f64_layout` can re-publish a
            // still-empty array as RawF64 + POINTER_FREE — and an
            // elided pointer store into a POINTER_FREE array is a
            // stranded live child. Failing the test costs this push
            // the inline store (it takes `js_array_push_f64`, which
            // notes the slot); it can never cost correctness.
            let admitted_bits = blk.and(I16, &obj_flags, "61575");
            blk.icmp_eq(I16, &admitted_bits, "40960")
        } else if guarded_numeric_bookkeeping {
            // #7839 — the array's half of the guard, folded into the
            // integrity test rather than emitted as a second one:
            // same `and`, same `icmp`, a wider constant. Reaching
            // the inline store now additionally proves the three
            // `_reserved` states in which `js_gc_note_slot_layout`
            // does real work for a NON-pointer value, so the store's
            // guard has only the value left to test. See
            // `emit_numeric_push_bookkeeping_pointer_tested`.
            let admitted_bits = blk.and(I16, &obj_flags, ARRAY_PUSH_NUMERIC_CLEAN_I16);
            blk.icmp_eq(I16, &admitted_bits, "0")
        } else {
            // FROZEN(0x1)|SEALED(0x2)|NO_EXTEND(0x4).
            let integrity_bits = blk.and(I16, &obj_flags, "7");
            blk.icmp_eq(I16, &integrity_bits, "0")
        };
        // A sticky runtime byte records indexed properties on
        // Array/Object.prototype, and the array's own
        // `GC_ARRAY_CUSTOM_PROTO` bit a custom prototype (#10593).
        // Such a property can intercept push with an inherited
        // setter, so the raw append is valid only while the
        // receiver's prototype chain remains pristine.
        let prototype_clean =
            crate::expr::array_proto_guard::emit_array_method_admission(blk, &obj_flags);
        let mut clean = blk.and(I1, &clean, &prototype_clean);
        if test_plain_number {
            let plain_number = blk.fcmp("ord", v, v);
            clean = blk.and(I1, &clean, &plain_number);
        }
        // A non-writable `length`, an element descriptor or an own
        // `push` lives in the array's named layout (§6a).
        let clean = if owned {
            clean
        } else {
            let has_named =
                crate::expr::array_proto_guard::emit_array_has_named_layout(blk, &payload);
            let no_named = blk.xor(I1, &has_named, "true");
            blk.and(I1, &clean, &no_named)
        };
        (obj_flags, clean)
    };
    {
        let blk = ctx.block();
        let length = admitted_length_load(blk, &payload);
        let cap_addr = blk.add(I64, &payload, "4");
        let cap_ptr = blk.inttoptr(I64, &cap_addr);
        let capacity = blk.load(I32, &cap_ptr);
        let has_room = blk.icmp_ult(I32, &length, &capacity);
        // Take the inline store only when there is room AND no
        // integrity flag is set; otherwise fall to the runtime
        // (`js_array_push_f64` throws for frozen / non-writable
        // length and applies descriptors correctly).
        let inline_ok = blk.and(I1, &has_room, &admitted);
        blk.cond_br(&inline_ok, &inbounds_label, &realloc_label);
    }

    // Realloc: no room, or the admission failed. When only room
    // failed and the receiver is the array itself (not an Array
    // subclass's elements store, whose replacement would have to
    // be published into its meta), `js_array_grow_for_push` makes
    // room without collecting — in place when the array is the
    // last nursery birth — and the push continues into the same
    // inline store below with the grown head. A null (declined)
    // and every other arrival take the complete runtime push.
    ctx.current_block = realloc_idx;
    let full_idx = if grow_for_push_enabled() {
        let grow_idx = ctx.new_cold_block("apush.grow");
        let grown_idx = ctx.new_block("apush.grown");
        let full_idx = ctx.new_block("apush.full");
        let grow_label = ctx.block_label(grow_idx);
        let grown_label = ctx.block_label(grown_idx);
        let full_label = ctx.block_label(full_idx);
        {
            let blk = ctx.block();
            let own_store = blk.icmp_eq(I64, &payload, &arr_handle);
            let growable = blk.and(I1, &admitted, &own_store);
            blk.cond_br(&growable, &grow_label, &full_label);
        }
        ctx.current_block = grow_idx;
        let grown = {
            let blk = ctx.block();
            let grown = blk.call(I64, GROW_FOR_PUSH, &[(I64, &arr_handle)]);
            let declined = blk.icmp_eq(I64, &grown, "0");
            blk.cond_br(&declined, &full_label, &grown_label);
            grown
        };
        // The grown head re-enters the admission (`apush.nofwd`)
        // as a third incoming payload: it carries the copied
        // `_reserved` facts and now has room, so it lands in the
        // unchanged inline store below. Looping back keeps the
        // in-capacity path's IR exactly what it was.
        ctx.current_block = grown_idx;
        {
            let blk = ctx.block();
            let grown_box = nanbox_pointer_inline(blk, &grown);
            home.store_head(ctx, &grown_box)?;
            ctx.block().br(&nofwd_label);
        }
        let grown_end = ctx.block_label(ctx.current_block);
        let patched = ctx
            .func
            .block_mut(nofwd_idx)
            .expect("apush.nofwd exists")
            .add_phi_incoming(&payload, &grown, &grown_end);
        assert!(patched, "apush.nofwd opens with the payload phi");
        full_idx
    } else {
        realloc_idx
    };

    // Inline store: arr+8+length*8 = value, length++.
    ctx.current_block = inbounds_idx;
    //
    // Kind note, barrier, layout note, slot, length, in that order.
    // Every call comes before the first write, and the block that
    // writes the slot and the length holds none. The layout note
    // is the last call because it describes the array with the
    // pushed element in it.
    //
    // #7511: the barrier sits behind an inline live test of the
    // PARENT's generation.
    let dynamic_pointer_bookkeeping =
        !declared_all_pointer && !value_is_statically_numeric && layout_note_needed;
    let (length, element_addr) = if guarded_numeric_bookkeeping {
        emit_numeric_push_bookkeeping_pointer_tested(
            ctx,
            &payload,
            v,
            v_bits,
            layout_note_needed,
            write_barrier_needed,
        )
    } else if dynamic_pointer_bookkeeping {
        emit_dynamic_pointer_push_bookkeeping(
            ctx,
            &payload,
            v,
            v_bits,
            &live_object_flags,
            layout_note_needed,
            write_barrier_needed,
        )
    } else {
        let (length, element_addr) = push_slot(ctx.block(), &payload);
        // #7469: provably dead under `declared_all_pointer` — the
        // `nofwd` admission test proved both raw-f64 bits already
        // clear, and clearing them is this call's only effect.
        // A metadata-only numeric candidate has not established
        // the live value's kind. If this generic inline tier is
        // used (for an array without a static raw-f64 fact), let
        // the runtime note inspect every stored tag and revoke a
        // dynamically active numeric layout on strings, booleans,
        // undefined, and all other non-number values.
        let kind_note_needed = !value_is_statically_numeric && !declared_all_pointer;
        if write_barrier_needed || layout_note_needed || kind_note_needed {
            let value_bits = v_bits
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| ctx.block().bitcast_double_to_i64(v));
            if kind_note_needed {
                emit_array_numeric_write_note_on_block(ctx.block(), &payload, &value_bits);
            }
            if write_barrier_needed {
                // `payload` reached this block through the `nofwd`
                // header test, so it is a live, non-forwarded GC
                // array user pointer — the precondition for
                // reading its header byte.
                emit_write_barrier_slot_generation_tested(
                    ctx,
                    &payload,
                    &payload,
                    &element_addr,
                    &value_bits,
                    "apush",
                );
            }
            if layout_note_needed {
                emit_layout_note_slot_on_block(ctx.block(), &payload, &length, &value_bits);
            }
            if kind_note_needed || layout_note_needed {
                // The writes get a block without a call.
                let store_idx = ctx.new_block("apush.store");
                let store_label = ctx.block_label(store_idx);
                ctx.block().br(&store_label);
                ctx.current_block = store_idx;
            }
        }
        (length, element_addr)
    };
    {
        let blk = ctx.block();
        let element_ptr = blk.inttoptr(I64, &element_addr);
        // GC_STORE_AUDIT(BARRIERED): the generation-tested barrier
        // above, unless the value is no pointer by construction.
        blk.store(DOUBLE, v, &element_ptr);
    }
    {
        let blk = ctx.block();
        let new_length = blk.add(I32, &length, "1");
        let arr_ptr = blk.inttoptr(I64, &payload);
        // GC_STORE_AUDIT(POINTER_FREE): array length header update has no child pointer.
        blk.store(I32, &new_length, &arr_ptr);
        // The guard excluded a named layout, so no element
        // descriptor can sit at the frontier (EK §3.1).
        let pushed_bits = blk.bitcast_double_to_i64(v);
        ctx.note_ek_frontier(&payload, &length, &pushed_bits);
    }
    // The value of `push` is the new length. A discarded one is never
    // computed (`value_discarded` on `lower_inner`).
    let stored_length = if value_discarded {
        double_literal(0.0)
    } else {
        let blk = ctx.block();
        let new_length = blk.add(I32, &length, "1");
        blk.uitofp(I32, &new_length, DOUBLE)
    };
    let stored_end = ctx.block().label.clone();
    ctx.block().br(&merge_label);

    // Complete push: capacity exhausted and not grown above, or
    // the admission failed. Runtime allocates a bigger backing
    // block and installs the forwarding pointer; writeback the
    // new head to the local slot.
    ctx.current_block = full_idx;
    // Reached only through the header admission: a heap pointer.
    own.receiver_is_heap_pointer();
    let new_handle = own.emit_push(ctx, &arr_handle, v);
    {
        let blk = ctx.block();
        let new_box = nanbox_pointer_inline(blk, &new_handle);
        home.store_head(ctx, &new_box)?;
        let end = ctx.block().label.clone();
        ctx.block().br(&replaced_label);
        replaced.push((new_handle, end));
    }

    ctx.current_block = replaced_idx;
    let incoming: Vec<(&str, &str)> = replaced
        .iter()
        .map(|(head, end)| (head.as_str(), end.as_str()))
        .collect();
    let head = ctx.block().phi(I64, &incoming);
    let replaced_length = emit_array_handle_length(ctx, &head, value_discarded);
    let replaced_end = ctx.block().label.clone();
    ctx.block().br(&merge_label);

    ctx.current_block = merge_idx;
    let length = ctx.block().phi(
        DOUBLE,
        &[
            (&stored_length, &stored_end),
            (&replaced_length, &replaced_end),
        ],
    );
    Ok(own.finish(ctx, length))
}

fn lower_inner(ctx: &mut FnCtx<'_>, expr: &Expr, value_discarded: bool) -> Result<String> {
    match expr {
        Expr::ArrayPush {
            array_id, value, ..
        } => {
            // Resolve the array storage in priority order: closure
            // capture (slot in the closure header), local alloca slot,
            // module-level global. The realloc-pointer write-back must
            // go to whichever storage we read from.
            let array_expr = Expr::LocalGet(*array_id);
            // #7469: this local's element layout was declared all-pointer at
            // its allocation site (`collectors/all_pointer_arrays.rs` proved
            // every store into it is a push of a by-construction heap
            // pointer), and THIS pushed value is one of them. The inline store
            // below then needs neither the per-slot layout note nor the
            // numeric-write note — but only behind the header test in the
            // `nofwd` block, which re-validates the declaration at every single
            // push. Any push that fails it falls through to `js_array_push_f64`
            // and records the slot exactly as it always did.
            let declared_all_pointer = ctx.native_facts.declares_all_pointer_elements(*array_id)
                && crate::expr::expr_produces_fresh_heap_allocation(value);
            let layout_note_needed =
                !declared_all_pointer && array_store_needs_layout_note(ctx, &array_expr, value);
            let write_barrier_needed = array_store_needs_write_barrier(ctx, value);
            let value_is_statically_numeric = is_numeric_expr(ctx, value);
            let value_is_numeric = guarded_numeric_add_push_candidate(ctx, value);
            let require_numeric_layout =
                value_is_numeric && expr_has_numeric_pointer_free_array_layout(ctx, &array_expr);
            // #7839 — the inline append's GC-bookkeeping calls behind ONE
            // live test of the stored bits, exactly #7511's class-field shape.
            // See `emit_numeric_push_bookkeeping_pointer_tested` for why each call is
            // dead when the test says "no pointer, no watched layout state",
            // and why the gate is `value_is_numeric` rather than unconditional.
            let guarded_numeric_bookkeeping = value_is_numeric
                && !declared_all_pointer
                && (layout_note_needed || write_barrier_needed);
            // #7634: spec order (receiver Reference, then argument) is only
            // observable when the argument can rebind the receiver. When it
            // can, take the rooted spec-ordered arm; when it cannot — the hot
            // shape, `out.push(f(x))` over a plain local — the historical
            // argument-then-receiver order names the same array and every tier
            // below keeps the IR it has always emitted.
            let mut facts = AppendFacts {
                declared_all_pointer,
                layout_note_needed,
                write_barrier_needed,
                value_is_statically_numeric,
                guarded_numeric_bookkeeping,
                test_plain_number: require_numeric_layout
                    && !crate::type_analysis::expr_produces_canonical_raw_f64(ctx, value),
            };
            if push_receiver_is_rebindable(ctx, *array_id, value) {
                return lower_array_push_spec_order(
                    ctx,
                    *array_id,
                    &array_expr,
                    value,
                    facts,
                    value_discarded,
                );
            }
            let (v, v_bits) =
                lower_array_push_value(ctx, value, layout_note_needed, write_barrier_needed)?;
            let arr_box = lower_expr(ctx, &array_expr)?;
            // The tier was folded from the receiver's ANNOTATION: unless the
            // facts prove the site, every read of a header behind `arr_box`
            // and every runtime entry handed its address first tests that it
            // is a heap pointer at all.
            let receiver_test = push_receiver_needs_pointer_test(ctx, *array_id);

            // Repsel 4a.1 (#6904 recon): the guarded numeric push was an
            // INVERSION — 3 out-of-line calls (guard + unboxed push + length)
            // where the untyped tier below inlines the store. When feedback
            // emission is off and the pushed value is canonical-raw-f64 by
            // construction, the untyped inline tier is byte-identical for a
            // numeric-layout array: the bare `store double` writes canonical
            // bits (keeping the raw-f64 invariant with no canonicalization
            // call — `array_store_needs_layout_note` already skips the note
            // for exactly this array/value class), and every guard the
            // runtime tier checked (forwarded / integrity / descriptors /
            // capacity) is checked inline before the store. Non-canonical
            // numeric values (e.g. a read fallback's INT32-boxed bits) keep
            // the runtime-guarded tier: stored verbatim they would corrupt
            // the dense raw-f64 invariant.
            // Metadata-selected `+` is only a guarded candidate: a declared
            // number may hold a string, boolean, or any other JS value. Keep
            // that shape on the runtime numeric guard even when feedback
            // emission is disabled. A guard miss reaches `js_array_push_f64`,
            // which performs the generic store and revokes raw-f64 layout for
            // every non-number (including non-pointer tags).
            let inline_value_shape =
                crate::type_analysis::expr_produces_canonical_raw_f64(ctx, value);
            let keep_guarded_numeric_push =
                super::typed_feedback_emission_enabled() || !inline_value_shape;
            if require_numeric_layout && keep_guarded_numeric_push {
                let home = PushReceiverHome::resolve(ctx, *array_id);
                // The inline tier tests the value itself (`test_plain_number`) but
                // leaves no feedback record, so a feedback build keeps the
                // guard on a module global too.
                let guarded_home = match home {
                    PushReceiverHome::Slot(_) => true,
                    PushReceiverHome::Global(_) => super::typed_feedback_emission_enabled(),
                    _ => false,
                };
                if guarded_home {
                    let feedback_site_id = emit_typed_feedback_register_site(
                        ctx,
                        TypedFeedbackKind::ArrayElement,
                        "array.push",
                        TypedFeedbackContract::numeric_array_push(),
                    );
                    // #11021: the fallback is where an own `push` lands (the
                    // guard rejects a named layout), and exits here.
                    let mut own = OwnPushJoin::with_receiver_test(ctx, &arr_box, receiver_test);
                    let fast_idx = ctx.new_block("apush.numeric_fast");
                    let fallback_idx = ctx.new_cold_block("apush.numeric_fallback");
                    let merge_idx = ctx.new_block("apush.numeric_merge");
                    let fast_label = ctx.block_label(fast_idx);
                    let fallback_label = ctx.block_label(fallback_idx);
                    let merge_label = ctx.block_label(merge_idx);

                    let guard_ok = {
                        let blk = ctx.block();
                        let guard_i32 = blk.call(
                            I32,
                            "js_typed_feedback_numeric_array_push_guard",
                            &[(I64, &feedback_site_id), (DOUBLE, &arr_box), (DOUBLE, &v)],
                        );
                        blk.icmp_ne(I32, &guard_i32, "0")
                    };
                    ctx.block().cond_br(&guard_ok, &fast_label, &fallback_label);

                    ctx.current_block = fast_idx;
                    // The guard proved a live, unforwarded Array with room and
                    // a numeric layout. It does NOT prove that `push` is the
                    // builtin on it: it reads the named layout only for element
                    // descriptors and never the array's own `[[Prototype]]`
                    // bit, so an own `push` (data or accessor) or a prototype
                    // installed on this one array passed it. The same word
                    // test the inline tier's admission makes; a miss takes the
                    // fallback, whose entry resolves the method.
                    if method_tiers_enabled() {
                        let plain_idx = ctx.new_block("apush.numeric_plain");
                        let plain_label = ctx.block_label(plain_idx);
                        let blk = ctx.block();
                        let arr_handle = unbox_to_i64(blk, &arr_box);
                        let flags_addr = blk.sub(I64, &arr_handle, "6");
                        let flags_ptr = blk.inttoptr(I64, &flags_addr);
                        let obj_flags = blk.load(I16, &flags_ptr);
                        let default_proto =
                            crate::expr::array_proto_guard::emit_array_method_admission(
                                blk, &obj_flags,
                            );
                        let has_named = crate::expr::array_proto_guard::emit_array_has_named_layout(
                            blk,
                            &arr_handle,
                        );
                        let no_named = blk.xor(I1, &has_named, "true");
                        let plain = blk.and(I1, &default_proto, &no_named);
                        blk.cond_br(&plain, &plain_label, &fallback_label);
                        ctx.current_block = plain_idx;
                    }
                    {
                        let blk = ctx.block();
                        let arr_handle = unbox_to_i64(blk, &arr_box);
                        let new_handle = blk.call(
                            I64,
                            "js_array_numeric_push_f64_unboxed",
                            &[(I64, &arr_handle), (DOUBLE, &v)],
                        );
                        let new_box = nanbox_pointer_inline(blk, &new_handle);
                        home.store_head(ctx, &new_box)?;
                        ctx.block().br(&merge_label);
                    }
                    let pushed = LoweredValue {
                        semantic: SemanticKind::JsNumber,
                        rep: NativeRep::F64,
                        llvm_ty: DOUBLE,
                        value: v.clone(),
                    };
                    ctx.record_lowered_value_with_access_mode_and_facts(
                        "NumericArrayPush",
                        Some(*array_id),
                        "js_array_numeric_push_f64_unboxed",
                        &pushed,
                        FactsRecord {
                            bounds_state: Some(BoundsState::Guarded {
                                guard_id: "numeric_array_push_guard".to_string(),
                            }),
                            alias_state: None,
                            access_mode: Some(BufferAccessMode::CheckedNative),
                            materialization_reason: None,
                            scalar_conversion: None,
                            buffer_access: None,
                            extra_consumed_facts: vec![raw_f64_layout_fact(
                                Some(*array_id),
                                "consumed",
                                "numeric_array_push_guard",
                                None,
                            )],
                            extra_rejected_facts: Vec::new(),
                            emitted_inbounds: false,
                            emitted_noalias: false,
                            notes: Vec::new(),
                        },
                    );

                    ctx.current_block = fallback_idx;
                    let arr_handle = {
                        let blk = ctx.block();
                        crate::expr::emit_typed_feedback_record_call(
                            blk,
                            "js_typed_feedback_record_fallback_call",
                            &[(I64, &feedback_site_id)],
                        );
                        unbox_to_i64(blk, &arr_box)
                    };
                    let new_handle = own.emit_push(ctx, &arr_handle, &v);
                    {
                        let blk = ctx.block();
                        let new_box = nanbox_pointer_inline(blk, &new_handle);
                        home.store_head(ctx, &new_box)?;
                        ctx.block().br(&merge_label);
                    }
                    let fallback = LoweredValue {
                        semantic: SemanticKind::JsValue,
                        rep: NativeRep::JsValue,
                        llvm_ty: DOUBLE,
                        value: v.clone(),
                    };
                    ctx.record_lowered_value_with_access_mode_and_facts(
                        "NumericArrayPush",
                        Some(*array_id),
                        push_entry(),
                        &fallback,
                        FactsRecord {
                            bounds_state: Some(BoundsState::Unknown),
                            alias_state: None,
                            access_mode: Some(BufferAccessMode::DynamicFallback),
                            materialization_reason: Some(MaterializationReason::RuntimeApi),
                            scalar_conversion: None,
                            buffer_access: None,
                            extra_consumed_facts: Vec::new(),
                            extra_rejected_facts: vec![
                                raw_f64_layout_fact(
                                    Some(*array_id),
                                    "rejected",
                                    "numeric_array_push_guard",
                                    Some(MaterializationReason::RuntimeApi),
                                ),
                                raw_f64_layout_fact(
                                    Some(*array_id),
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

                    ctx.current_block = merge_idx;
                    // Skip the slot reload when discarded — it only feeds the
                    // length.
                    let length = if value_discarded {
                        double_literal(0.0)
                    } else {
                        let current_box = lower_expr(ctx, &array_expr)?;
                        emit_array_box_length(ctx, &current_box, false)
                    };
                    return Ok(own.finish(ctx, length));
                }
            }

            facts.test_plain_number = require_numeric_layout && !inline_value_shape;
            let home = PushReceiverHome::resolve(ctx, *array_id);
            // An owned local (`collectors::loop_pushed_arrays`) is the live
            // head of an ordinary array born from a literal in this function,
            // and nothing else holds it.
            let owned = matches!(home, PushReceiverHome::Slot(_))
                && ctx.loop_pushed_arrays.owned.contains(array_id);
            lower_inline_append(
                ctx,
                &home,
                &arr_box,
                (&v, v_bits.as_deref()),
                facts,
                AppendMode {
                    receiver_test,
                    owned,
                    value_discarded,
                },
            )
        }

        // `arr.push(...src)` — HIR variant carrying the destination
        // array's LocalId and the source expression (any iterable, in
        // practice an array or Set). Mirrors `Expr::ArrayPush` above:
        // load the destination from its slot, call the runtime's iterator-aware
        // `js_array_spread_append`, NaN-box the realloc-aware return pointer,
        // and write back to whichever storage backs `array_id`. Issue #248.
        Expr::ArrayPushSpread { array_id, source } => {
            let array_expr = Expr::LocalGet(*array_id);
            // #7634, same as `Expr::ArrayPush`: spec order is only observable
            // when the source can rebind the destination binding.
            if push_receiver_is_rebindable(ctx, *array_id, source) {
                return lower_array_push_spread_spec_order(
                    ctx,
                    *array_id,
                    &array_expr,
                    source,
                    value_discarded,
                );
            }
            // The operand pair, stated through the API instead of by statement
            // order. The window is EMPTY and stays empty: the only thing lowered
            // after `source` is the receiver, which is a slot read, so
            // `operand_protection` answers `Reuse` for both and this emits no
            // rooting IR at all. It is here so that a later edit which inserts a
            // lowering between the two is a change to a rooted group rather than
            // a silent reopening.
            rooting::with_operands_rooted(ctx, &[source.as_ref(), &array_expr], |ctx, vals| {
                let blk = ctx.block();
                let dst_handle = unbox_cell_or_zero(blk, &vals[1]);
                let new_handle = blk.call(
                    I64,
                    "js_array_spread_append",
                    &[(I64, &dst_handle), (DOUBLE, &vals[0])],
                );
                let new_box = nanbox_pointer_inline(blk, &new_handle);
                emit_push_writeback(ctx, *array_id, &new_box, "ArrayPushSpread")?;
                Ok(emit_array_handle_length(ctx, &new_handle, value_discarded))
            })
        }

        // -------- Closures (Phase D.1) --------
        // `function() { ... }` / `(x) => { ... }` — allocate a closure
        // object pointing at a pre-emitted function body, populate
        // capture slots, return the NaN-boxed pointer.
        //
        // The closure body is emitted as a top-level LLVM function
        // (`perry_closure_<modprefix>__<func_id>`) earlier in
        // `compile_module` via the `compile_closure` pass.
        _ => unreachable!("expr/mod.rs dispatched a variant not handled by this submodule"),
    }
}

/// #7634: the receiver-order gate, and the two IR shapes it selects between.
#[cfg(test)]
mod receiver_order_tests {
    use super::expr_rebinds_local;
    use perry_hir::types::Type;
    use perry_hir::{Expr, Function, Module as HirModule, Stmt};

    /// A one-function module whose body is `let a = []; a.push(<value>); return a;`.
    fn push_ir(value: Expr) -> String {
        let mut hir = HirModule::new("apush_receiver_order_test");
        hir.functions.push(Function {
            byte_offset: 0,
            id: 0,
            name: "pushes".to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: Type::Any,
            body: vec![
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 0,
                    name: "a".to_string(),
                    ty: Type::Any,
                    mutable: true,
                    init: Some(Expr::Array(Vec::new(), None)),
                },
                Stmt::Expr(Expr::ArrayPush {
                    array_id: 0,
                    value: Box::new(value),
                    field_writeback: None,
                }),
                Stmt::Return(Some(Expr::LocalGet(0)), 0),
            ],
            is_async: false,
            is_generator: false,
            is_strict: true,
            is_exported: false,
            captures: Vec::new(),
            decorators: Vec::new(),
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
        });
        let opts = crate::CompileOptions {
            emit_ir_only: true,
            ..Default::default()
        };
        let bytes = crate::compile_module(&hir, opts).expect("test module compiles");
        String::from_utf8(bytes).expect("LLVM IR is UTF-8")
    }

    /// An allocating argument that CANNOT reach the receiver's binding leaves
    /// the historical argument-then-receiver order in place: no spec-order
    /// blocks, and therefore none of the cost #7634 worried about.
    ///
    /// It asserts the ABSENCE of the spec-ordered arm rather than counting
    /// `js_gc_temp_root_push` call sites, and that is not a stylistic choice:
    /// `temp_root_push_double` lowers to a plain alloca `store` in alloca mode
    /// and to a stack-map index under statepoints, so a count reads zero on the
    /// default build and passes vacuously. The spec-ordered arm is the only
    /// thing in this lowering that roots the receiver, so its absence is the
    /// no-cost claim, stated in something the emitted IR always shows.
    ///
    /// It cannot pass vacuously in the other direction either: the same IR is
    /// required to still contain the push's own inline tier (`apush.nofwd`), so
    /// an empty or failed compile fails here rather than reporting "clean".
    #[test]
    fn an_unreachable_binding_keeps_the_historical_order_and_roots_nothing() {
        let ir = push_ir(Expr::Object(vec![("v".to_string(), Expr::Number(1.0))]));
        assert!(
            ir.contains("apush.nofwd"),
            "the push must still take its inline tier, or this test proves nothing:\n{ir}"
        );
        assert!(
            !ir.contains("apush.spec."),
            "a plain local nothing else can reach must NOT take the spec-ordered arm — and \
             the spec-ordered arm is the ONLY thing that roots the receiver, so its absence \
             is the no-cost claim:\n{ir}"
        );
    }

    /// An argument that assigns the receiver's own binding takes the
    /// spec-ordered arm: the receiver is lowered FIRST, rooted across the
    /// argument, and the realloc write-back is guarded on the binding still
    /// naming the array that was pushed onto.
    #[test]
    fn an_argument_that_rebinds_the_receiver_takes_the_spec_ordered_arm() {
        let ir = push_ir(Expr::Sequence(vec![
            Expr::LocalSet(0, Box::new(Expr::Array(vec![Expr::Number(9.0)], None))),
            Expr::Number(2.0),
        ]));
        assert!(
            ir.contains("apush.spec.writeback"),
            "the rebinding argument must take the spec-ordered arm:\n{ir}"
        );
        assert!(
            ir.contains("apush.spec.done"),
            "the spec-ordered arm must join back through its own merge block:\n{ir}"
        );
        // The guard is what stops the grown OLD array being published into a
        // binding the argument has already pointed somewhere else.
        let guard = ir
            .lines()
            .find(|l| l.contains("br i1") && l.contains("label %apush.spec.writeback"))
            .unwrap_or_else(|| panic!("no guarded write-back branch in:\n{ir}"));
        let cond = guard
            .split_whitespace()
            .nth(2)
            .and_then(|c| c.strip_suffix(','))
            .unwrap_or_else(|| panic!("cannot read the branch condition from {guard:?}"));
        let def = ir
            .lines()
            .find(|l| l.trim_start().starts_with(&format!("{cond} = ")))
            .unwrap_or_else(|| panic!("no definition of {cond} in:\n{ir}"));
        assert!(
            def.contains("icmp eq i64"),
            "the write-back must be guarded on the binding still holding the pushed array, \
             got {def:?}"
        );
    }

    /// The predicate itself: a write nested inside the argument counts, a write
    /// to a DIFFERENT local does not, and a closure literal is answered
    /// conservatively because `walk_expr_children` does not descend into one.
    #[test]
    fn rebinding_predicate_sees_nested_writes_only_for_the_right_local() {
        let nested = Expr::Binary {
            byte_offset: 0,
            op: perry_hir::BinaryOp::Add,
            left: Box::new(Expr::Number(1.0)),
            right: Box::new(Expr::LocalSet(7, Box::new(Expr::Number(2.0)))),
        };
        assert!(expr_rebinds_local(&nested, 7));
        assert!(!expr_rebinds_local(&nested, 8));
        assert!(expr_rebinds_local(
            &Expr::Update {
                id: 7,
                op: perry_hir::UpdateOp::Increment,
                prefix: false,
            },
            7
        ));
        assert!(!expr_rebinds_local(
            &Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::LocalGet(3)),
                args: vec![Expr::Number(1.0)],
                type_args: Vec::new(),
                byte_offset: 0,
                callee_text: None,
            },
            7
        ));
    }
}

#[cfg(test)]
mod parent_gate_tests {
    use perry_hir::types::Type;
    use perry_hir::{Expr, Function, Module as HirModule, Stmt};

    /// `const a = []; a.push({v: 1});` — a pointer-valued push into a local
    /// array, which is the shape whose barrier #7511 gates.
    fn pushing_ir() -> String {
        let mut hir = HirModule::new("apush_parent_gate_test");
        hir.functions.push(Function {
            byte_offset: 0,
            id: 0,
            name: "pushes".to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            return_type: Type::Any,
            body: vec![
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 0,
                    name: "a".to_string(),
                    ty: Type::Any,
                    mutable: true,
                    init: Some(Expr::Array(Vec::new(), None)),
                },
                Stmt::Expr(Expr::ArrayPush {
                    array_id: 0,
                    value: Box::new(Expr::Object(vec![("v".to_string(), Expr::Number(1.0))])),
                    field_writeback: None,
                }),
                Stmt::Return(Some(Expr::LocalGet(0)), 0),
            ],
            is_async: false,
            is_generator: false,
            is_strict: true,
            is_exported: false,
            captures: Vec::new(),
            decorators: Vec::new(),
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
        });
        let opts = crate::CompileOptions {
            emit_ir_only: true,
            ..Default::default()
        };
        let bytes = crate::compile_module(&hir, opts).expect("test module compiles");
        String::from_utf8(bytes).expect("LLVM IR is UTF-8")
    }

    fn assert_default_barrier_env_not_disabled() {
        assert!(
            !matches!(
                std::env::var("PERRY_WRITE_BARRIERS").as_deref(),
                Ok("0") | Ok("off") | Ok("false")
            ),
            "this test describes DEFAULT barrier emission; PERRY_WRITE_BARRIERS must be unset or on"
        );
    }

    /// Block labels carry a uniquing suffix (`apush.barrier.21:`), so collect
    /// the gated block's body by walking labels rather than by substring —
    /// `apush.barrier.done.22:` would otherwise match a `apush.barrier.` prefix
    /// test and silently hand back the WRONG block, which is exactly the block
    /// the store is supposed to be in.
    fn gated_barrier_block(ir: &str) -> String {
        let mut body = Vec::new();
        let mut inside = false;
        for line in ir.lines() {
            if let Some(label) = line.strip_suffix(':')
                && !label.starts_with(char::is_whitespace)
            {
                inside =
                    label.starts_with("apush.barrier.") && !label.starts_with("apush.barrier.done");
                continue;
            }
            if inside {
                body.push(line);
            }
        }
        assert!(
            !body.is_empty(),
            "no `apush.barrier.<n>` block in the emitted IR — the push did not take the \
             gated inline tier, so this test would be vacuous:\n{ir}"
        );
        body.join("\n")
    }

    /// The barrier call must sit in its own block, reached only through the
    /// parent-generation `cond_br`, and both clauses of the gate must be
    /// present.
    #[test]
    fn array_push_barrier_is_gated_on_the_parent_header() {
        assert_default_barrier_env_not_disabled();
        let ir = pushing_ir();
        assert!(
            ir.contains("js_write_barrier_slot"),
            "the pointer-valued push must still emit a barrier at all:\n{ir}"
        );
        let gated = gated_barrier_block(&ir);
        assert!(
            gated.contains("js_write_barrier_slot"),
            "the gated block must be the one holding the barrier call:\n{gated}"
        );
        // Count CALL sites only — the module's `declare` line names the symbol
        // too, and counting it would make this compare 2 against 1 forever.
        assert_eq!(
            ir.matches("call void @js_write_barrier_slot").count(),
            gated.matches("call void @js_write_barrier_slot").count(),
            "every array-push barrier must be inside the gate — an ungated one would be the \
             cost this ticket exists to remove:\n{ir}"
        );
        assert_gate_condition_is_both_clauses(&ir);
    }

    /// Follow the `cond_br`'s condition back to its definition and require it to
    /// be the `GC_FLAG_TENURED | GC_FLAG_ARENA` header test (R-YOUNG-ROOT: no cycle count).
    ///
    /// Checking only that the IR *contains* `and i8 …, 34` and the global's name
    /// is not enough, and this is not hypothetical: replacing the `or` with a
    /// constant-true left both of those substrings in place (the clauses are
    /// still computed, just no longer consulted) and the test stayed green while
    /// the gate had stopped gating. A branch that is always taken is precisely
    /// the failure this ticket's perf claim rests on not happening.
    fn assert_gate_condition_is_both_clauses(ir: &str) {
        let br = ir
            .lines()
            .find(|l| l.contains("br i1") && l.contains("label %apush.barrier."))
            .unwrap_or_else(|| panic!("no gated branch in the emitted IR:\n{ir}"));
        let cond = br
            .split_whitespace()
            .nth(2)
            .and_then(|c| c.strip_suffix(','))
            .unwrap_or_else(|| panic!("cannot read the branch condition from {br:?}"));
        let def = ir
            .lines()
            .find(|l| l.trim_start().starts_with(&format!("{cond} = ")))
            .unwrap_or_else(|| panic!("no definition of {cond} in:\n{ir}"));
        // R-YOUNG-ROOT (GCCONC slice 3): the condition is the header test
        // alone; a young parent owes no SATB log while a cycle marks.
        assert!(
            def.contains("icmp ne i8") && def.trim_end().ends_with(", 2"),
            "the gate's branch condition must be the parent's header-byte test \
             `gc_flags & (TENURED | ARENA) != ARENA`, not {def:?}"
        );
        assert!(
            ir.contains("and i8") && ir.contains(", 34"),
            "the header test must mask GC_FLAG_TENURED | GC_FLAG_ARENA (0x22):\n{ir}"
        );
        assert!(
            !ir.contains("@PERRY_INCREMENTAL_MARK_BARRIER_ACTIVE_COUNT"),
            "the gate still reads the cycle count:\n{ir}"
        );
    }

    /// The SLOT STORE is unconditional: it must NOT be inside the gated block.
    /// Only the bookkeeping moves.
    #[test]
    fn array_push_slot_store_stays_outside_the_gate() {
        assert_default_barrier_env_not_disabled();
        let ir = pushing_ir();
        let gated = gated_barrier_block(&ir);
        assert!(
            !gated.contains("store double"),
            "the element store must stay OUTSIDE the gate — a store that only happens when the \
             parent is tenured would drop the value entirely:\n{gated}"
        );
    }
}

#[cfg(test)]
#[path = "array_push_string_gate_tests.rs"]
mod string_gate_tests;
