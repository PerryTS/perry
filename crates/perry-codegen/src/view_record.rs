//! The source of a for-of loop over `x.entries()`, `x.keys()` or `x.values()`.
//!
//! The iterator that such a call returns belongs to the loop alone. When `x` is
//! a `Map`, a `Set` or an Array that has no member and no prototype of its own,
//! the method and every member that the loop reads from the iterator are the
//! built-in ones, which a program cannot replace (DEC 250). No iterator is made
//! then: the record holds `x`, and [`crate::collection_record`] steps it. For
//! every other `x` the call runs, and the record holds what it returned.
//!
//! What a method of the program returned may be a built-in iterator that the
//! program holds as well. A step then reads the next entry of what the iterator
//! iterates and advances the index in the iterator object, as `next` does: a
//! `next()` that the loop's body or a later statement calls on the same object
//! goes on from there. Everything else, exhaustion included, takes the record's
//! dispatcher.

use anyhow::Result;
use perry_abi::{
    ARRAY_ITERATOR_CLASS_ID, ITERATOR_BACKING_SLOT, ITERATOR_CURSOR_SLOT, ITERATOR_EPOCH_SLOT,
    ITERATOR_KIND_ENTRIES, ITERATOR_KIND_KEYS, ITERATOR_KIND_VALUES, LAYOUT_SHADOW_BIT,
    MAP_ITERATOR_CLASS_ID, SET_ITERATOR_CLASS_ID,
};
use perry_hir::Expr;

use crate::array_record_stack::Record;
use crate::collection_record::{
    Exits, KIND_ITERATOR, KIND_VIEWED_ARRAY, MAP, Position, SET, Slots, StepEdge, Takes,
    live_entry, load_at, payload, test_plain, yield_entry,
};
use crate::expr::array_proto_guard::emit_plain_array_method_branch;
use crate::expr::{FnCtx, lower_expr};
use crate::nanbox::{POINTER_MASK_I64, POINTER_TAG_TOP16_I64};
use crate::types::{DOUBLE, I16, I32, I64};

/// What the called method iterates, by its name.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum View {
    Entries,
    Keys,
    Values,
}

/// The `i32` slots of a loop over a view.
#[derive(Clone)]
pub(crate) struct ViewSlots {
    pub(crate) view: View,
    /// 1: the record holds a built-in iterator of `view`.
    pub(crate) is_builtin: String,
    /// 1: the last step left an entry in the record's words, not a value.
    pub(crate) has_pair: String,
}

impl View {
    pub(crate) fn iterator_kind(self) -> i32 {
        match self {
            Self::Entries => ITERATOR_KIND_ENTRIES,
            Self::Keys => ITERATOR_KIND_KEYS,
            Self::Values => ITERATOR_KIND_VALUES,
        }
    }

    /// The view that `source` calls for, and the receiver of the call. Only a
    /// hint: the receiver's value decides.
    pub(crate) fn called_by(source: &Expr) -> Option<(Self, &Expr)> {
        let (view, receiver) = match source {
            Expr::ArrayEntries(array) => (Self::Entries, array.as_ref()),
            Expr::ArrayKeys(array) => (Self::Keys, array.as_ref()),
            Expr::ArrayValues(array) => (Self::Values, array.as_ref()),
            Expr::Call { callee, args, .. } if args.is_empty() => {
                let Expr::PropertyGet {
                    object, property, ..
                } = callee.as_ref()
                else {
                    return None;
                };
                let view = match property.as_str() {
                    "entries" => Self::Entries,
                    "keys" => Self::Keys,
                    "values" => Self::Values,
                    _ => return None,
                };
                (view, object.as_ref())
            }
            _ => return None,
        };
        // The lowering of a call takes any other receiver (a class, a
        // namespace, a native module's object) apart by its form.
        let is_value = matches!(
            receiver,
            Expr::LocalGet(_)
                | Expr::This
                | Expr::PropertyGet { .. }
                | Expr::IndexGet { .. }
                | Expr::Call { .. }
                | Expr::MapGet { .. }
        );
        is_value.then_some((view, receiver))
    }
}

/// Lower `call`, a call of a [`View`] on `receiver`, into the record.
pub(crate) fn lower_source(
    ctx: &mut FnCtx<'_>,
    r: &Record,
    slots: &Slots,
    receiver: &Expr,
    call: &Expr,
) -> Result<()> {
    // A loop that holds an Array closes no iterator, so the program may write
    // none of the members that closing or stepping one reads.
    let takes_arrays = crate::expr::array_iteration_facts(&ctx.wpfacts) == 0
        && ctx.wpfacts.array_iterator_close_unwritten.get();
    let value = lower_expr(ctx, receiver)?;
    let array_idx = takes_arrays.then(|| ctx.new_block("view.source.array"));
    let call_idx = ctx.new_block("view.source.call");
    let done_idx = ctx.new_block("view.source.done");
    let call_label = ctx.block_label(call_idx);
    let done_label = ctx.block_label(done_idx);
    let other_label = array_idx.map_or_else(|| call_label.clone(), |idx| ctx.block_label(idx));

    let hold = |ctx: &mut FnCtx<'_>, kind: &str, value: &str| {
        let blk = ctx.block();
        blk.store(I32, kind, &slots.kind);
        blk.store_volatile(DOUBLE, value, &r.fields[0]);
        blk.br(&done_label);
    };

    let plain = test_plain(ctx, &value, &other_label, &call_label);
    hold(ctx, &plain.kind, &value);

    if let Some(array_idx) = array_idx {
        ctx.current_block = array_idx;
        let plain_idx = ctx.new_block("view.source.plain_array");
        let held_idx = ctx.new_block("view.source.held_array");
        let plain_label = ctx.block_label(plain_idx);
        let held_label = ctx.block_label(held_idx);
        emit_plain_array_method_branch(ctx, &value, &plain_label, &call_label);
        ctx.current_block = plain_idx;
        // An arguments object is an array that has none of the three methods.
        let blk = ctx.block();
        let reserved_addr = blk.sub(I64, &plain.handle, "6");
        let reserved_ptr = blk.inttoptr(I64, &reserved_addr);
        let reserved = blk.load(I16, &reserved_ptr);
        let bit = perry_abi::GC_ARRAY_ARGUMENTS_OBJECT.to_string();
        let bit = blk.and(I16, &reserved, &bit);
        let has_methods = blk.icmp_eq(I16, &bit, "0");
        blk.cond_br(&has_methods, &held_label, &call_label);
        ctx.current_block = held_idx;
        hold(ctx, KIND_VIEWED_ARRAY, &value);
    }

    ctx.current_block = call_idx;
    let called = if matches!(receiver, Expr::LocalGet(_) | Expr::This) {
        lower_expr(ctx, call)?
    } else {
        let key = receiver as *const Expr as usize;
        crate::rooting::with_materialized_receiver(ctx, key, &value, |ctx| lower_expr(ctx, call))?
    };
    hold(ctx, KIND_ITERATOR, &called);
    ctx.current_block = done_idx;
    Ok(())
}

fn slot_offset(ctx: &FnCtx<'_>, slot: usize) -> String {
    let base = crate::target_layout::object_slot_base_bytes(
        ctx.target_triple,
        crate::target_layout::HeaderForm::Meta,
    );
    (base + 8 * slot as u64).to_string()
}

/// One step of the iterator that a called method returned. Leaves for `cold`
/// when the record's dispatcher has to step.
pub(crate) fn lower_iterator_step(
    ctx: &mut FnCtx<'_>,
    r: &Record,
    is_builtin: &str,
    takes: Takes,
    cold: &str,
    exits: &Exits<'_>,
) -> Vec<StepEdge> {
    let object_idx = ctx.new_block("view.iterator");
    let backing_idx = ctx.new_block("view.backing");
    let (object_label, backing_label) = (ctx.block_label(object_idx), ctx.block_label(backing_idx));
    let blk = ctx.block();
    if let Some(has_pair) = exits.has_pair {
        blk.store(I32, "0", has_pair);
    }
    blk.cond_br(is_builtin, &object_label, cold);

    ctx.current_block = object_idx;
    let iterator = payload(ctx, r);
    let backing_offset = slot_offset(ctx, ITERATOR_BACKING_SLOT);
    let backing = load_at(ctx, &iterator, &backing_offset);
    let blk = ctx.block();
    // An exhausted iterator holds `undefined`.
    let bits = blk.bitcast_double_to_i64(&backing);
    let top16 = blk.lshr(I64, &bits, "48");
    let has_backing = blk.icmp_eq(I64, &top16, POINTER_TAG_TOP16_I64);
    blk.cond_br(&has_backing, &backing_label, cold);

    ctx.current_block = backing_idx;
    let cursor_offset = slot_offset(ctx, ITERATOR_CURSOR_SLOT);
    let index = load_at(ctx, &iterator, &cursor_offset);
    let blk = ctx.block();
    let handle = blk.and(I64, &bits, POINTER_MASK_I64);
    // The class id and, above it, the layout word: a clear shadow bit proves
    // that the slots still lie in the object.
    let head_ptr = blk.inttoptr(I64, &iterator);
    let head = blk.load(I64, &head_ptr);
    let mask = (u64::from(LAYOUT_SHADOW_BIT) << 32) | u64::from(u32::MAX);
    let class = blk.and(I64, &head, &mask.to_string());

    // The step of `next` is done: a Number over a Number needs no barrier.
    let advance = |ctx: &mut FnCtx<'_>| {
        let blk = ctx.block();
        let next = blk.fadd(&index, "1.0");
        let address = blk.add(I64, &iterator, &cursor_offset);
        let pointer = blk.inttoptr(I64, &address);
        blk.store(DOUBLE, &next, &pointer);
    };
    let mut steps = Vec::new();
    for class_id in [
        MAP_ITERATOR_CLASS_ID,
        SET_ITERATOR_CLASS_ID,
        ARRAY_ITERATOR_CLASS_ID,
    ] {
        let of_idx = ctx.new_block("view.of");
        let past_idx = ctx.new_block("view.past");
        let (of_label, past_label) = (ctx.block_label(of_idx), ctx.block_label(past_idx));
        let is_class = ctx.block().icmp_eq(I64, &class, &class_id.to_string());
        ctx.block().cond_br(&is_class, &of_label, &past_label);
        ctx.current_block = of_idx;
        let (key, value) = if class_id != ARRAY_ITERATOR_CLASS_ID {
            let epoch_offset = slot_offset(ctx, ITERATOR_EPOCH_SLOT);
            let epoch = load_at(ctx, &iterator, &epoch_offset);
            let blk = ctx.block();
            let at = Position {
                handle: &handle,
                cursor: &blk.fptoui(DOUBLE, &index, I32),
                epoch: &blk.fptoui(DOUBLE, &epoch, I32),
                end: cold,
                slow: cold,
            };
            if class_id == MAP_ITERATOR_CLASS_ID {
                let (key, address) = live_entry(ctx, &MAP, &at);
                (key, load_at(ctx, &address, "8"))
            } else {
                let (element, _) = live_entry(ctx, &SET, &at);
                (element.clone(), element)
            }
        } else if matches!(takes, Takes::Key) {
            crate::expr::lower_live_index(ctx, &handle, &index, cold, cold);
            (index.clone(), index.clone())
        } else {
            let element = crate::expr::lower_live_element(ctx, &handle, &index, cold, cold);
            (index.clone(), element)
        };
        advance(ctx);
        steps.extend(yield_entry(ctx, r, takes, (&key, &value), exits));
        ctx.current_block = past_idx;
    }
    ctx.block().br(cold);
    steps
}
