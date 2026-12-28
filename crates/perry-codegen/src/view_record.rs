//! Inline steps of a fused for-of record over the built-in iterator that
//! `entries()`, `keys()` or `values()` returned.
//!
//! The call is an ordinary one, and the record holds what it returned. For the
//! iterator of an Array, a `Map` or a `Set` whose captured `next` is the
//! built-in one, a step reads the next entry of what the iterator iterates and
//! advances the index in the iterator object, as `next` does: a `next()` that
//! the loop's body or a later statement calls on the same object goes on from
//! there. Everything else, exhaustion included, takes the record's dispatcher.

use perry_abi::{
    ARRAY_ITERATOR_CLASS_ID, ITERATOR_BACKING_SLOT, ITERATOR_CURSOR_SLOT, ITERATOR_EPOCH_SLOT,
    ITERATOR_KIND_ENTRIES, ITERATOR_KIND_KEYS, ITERATOR_KIND_VALUES, LAYOUT_SHADOW_BIT,
    MAP_ITERATOR_CLASS_ID, RECORD_ITERATOR_KIND_SHIFT, SET_ITERATOR_CLASS_ID,
};
use perry_hir::Expr;

use crate::array_record_stack::Record;
use crate::collection_record::{
    KIND_ARRAY, KIND_ITERATOR, Layout, MAP, Position, SET, Slots, StepEdge, live_entry, load_at,
    payload, undefined,
};
use crate::expr::FnCtx;
use crate::nanbox::{POINTER_MASK_I64, POINTER_TAG_TOP16_I64};
use crate::types::{DOUBLE, I1, I32, I64};

/// What the called method iterates, by its name.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum View {
    Entries,
    Keys,
    Values,
}

impl View {
    /// The view that `source` calls for. Only a hint: the value decides.
    pub(crate) fn called_by(source: &Expr) -> Option<Self> {
        let name = match source {
            Expr::ArrayEntries(_) => return Some(Self::Entries),
            Expr::ArrayKeys(_) => return Some(Self::Keys),
            Expr::ArrayValues(_) => return Some(Self::Values),
            Expr::Call { callee, args, .. } if args.is_empty() => match callee.as_ref() {
                Expr::PropertyGet { property, .. } => property.as_str(),
                _ => return None,
            },
            _ => return None,
        };
        match name {
            "entries" => Some(Self::Entries),
            "keys" => Some(Self::Keys),
            "values" => Some(Self::Values),
            _ => None,
        }
    }

    fn iterator_kind(self) -> i32 {
        match self {
            Self::Entries => ITERATOR_KIND_ENTRIES,
            Self::Keys => ITERATOR_KIND_KEYS,
            Self::Values => ITERATOR_KIND_VALUES,
        }
    }
}

/// Plain `i32` stack slots of a loop over a view.
#[derive(Clone)]
pub(crate) struct ViewSlots {
    pub(crate) view: View,
    /// 1: the record holds a built-in iterator of `view`.
    pub(crate) is_builtin: String,
    /// 1: the last step left an entry in the record's words, not a value.
    pub(crate) has_pair: String,
}

/// Classify what `enter` captured. Returns its verdict and its protocol bit.
pub(crate) fn lower_entry(
    ctx: &mut FnCtx<'_>,
    slots: &Slots,
    view: &ViewSlots,
    enter: impl FnOnce(&mut FnCtx<'_>) -> String,
) -> (String, String) {
    let verdict = enter(ctx);
    let blk = ctx.block();
    let protocol = blk.and(I32, &verdict, "1");
    let is_protocol = blk.icmp_ne(I32, &protocol, "0");
    let kind = blk.select(I1, &is_protocol, I32, KIND_ITERATOR, KIND_ARRAY);
    blk.store(I32, &kind, &slots.kind);
    let iterator_kind = blk.lshr(I32, &verdict, &RECORD_ITERATOR_KIND_SHIFT.to_string());
    let expected = (view.view.iterator_kind() + 1).to_string();
    let is_builtin = blk.icmp_eq(I32, &iterator_kind, &expected);
    let is_builtin = blk.zext(I1, &is_builtin, I32);
    blk.store(I32, &is_builtin, &view.is_builtin);
    blk.store(I32, "0", &view.has_pair);
    (verdict, protocol)
}

fn slot_offset(ctx: &FnCtx<'_>, slot: usize) -> String {
    let base = crate::target_layout::object_slot_base_bytes(
        ctx.target_triple,
        crate::target_layout::HeaderForm::Meta,
    );
    (base + 8 * slot as u64).to_string()
}

/// Inline step for a record in protocol mode. Branches to `cold` when the
/// record's dispatcher has to step, and to `merge` with the next value.
/// `unpaired`: the head of the loop takes the entry apart, so no pair is made.
pub(crate) fn lower_step(
    ctx: &mut FnCtx<'_>,
    r: &Record,
    view: &ViewSlots,
    is_builtin: &str,
    unpaired: bool,
    cold: &str,
    merge: &str,
) -> Vec<StepEdge> {
    let of_entries = view.view == View::Entries;
    if of_entries && !unpaired {
        ctx.block().br(cold);
        return Vec::new();
    }
    if of_entries {
        ctx.block().store(I32, "0", &view.has_pair);
    }
    let step_idx = ctx.new_block("view.step");
    let backing_idx = ctx.new_block("view.backing");
    let map_idx = ctx.new_block("view.map");
    let other_idx = ctx.new_block("view.other");
    let set_idx = ctx.new_block("view.set");
    let array_idx = of_entries.then(|| ctx.new_block("view.array"));
    let (step_label, backing_label, map_label, other_label, set_label) = (
        ctx.block_label(step_idx),
        ctx.block_label(backing_idx),
        ctx.block_label(map_idx),
        ctx.block_label(other_idx),
        ctx.block_label(set_idx),
    );
    ctx.block().cond_br(is_builtin, &step_label, cold);

    ctx.current_block = step_idx;
    let iterator = payload(ctx, r);
    let cursor_offset = slot_offset(ctx, ITERATOR_CURSOR_SLOT);
    let backing_offset = slot_offset(ctx, ITERATOR_BACKING_SLOT);
    let backing = load_at(ctx, &iterator, &backing_offset);
    let blk = ctx.block();
    // An exhausted iterator holds `undefined`.
    let bits = blk.bitcast_double_to_i64(&backing);
    let top16 = blk.lshr(I64, &bits, "48");
    let has_backing = blk.icmp_eq(I64, &top16, POINTER_TAG_TOP16_I64);
    blk.cond_br(&has_backing, &backing_label, cold);

    ctx.current_block = backing_idx;
    let index = load_at(ctx, &iterator, &cursor_offset);
    let blk = ctx.block();
    let handle = blk.and(I64, &bits, POINTER_MASK_I64);
    // The class id and, above it, the layout word: a clear shadow bit proves
    // that the slots still lie in the object.
    let head_ptr = blk.inttoptr(I64, &iterator);
    let head = blk.load(I64, &head_ptr);
    let mask = (u64::from(LAYOUT_SHADOW_BIT) << 32) | u64::from(u32::MAX);
    let class = blk.and(I64, &head, &mask.to_string());
    let is_map = blk.icmp_eq(I64, &class, &MAP_ITERATOR_CLASS_ID.to_string());
    blk.cond_br(&is_map, &map_label, &other_label);

    ctx.current_block = other_idx;
    let is_set = ctx
        .block()
        .icmp_eq(I64, &class, &SET_ITERATOR_CLASS_ID.to_string());
    let past_set = array_idx.map(|_| ctx.new_block("view.past_set"));
    let past_set_label = past_set.map_or_else(|| cold.to_string(), |idx| ctx.block_label(idx));
    ctx.block().cond_br(&is_set, &set_label, &past_set_label);

    let at = Iteration {
        iterator: &iterator,
        cursor_offset: &cursor_offset,
        index: &index,
        handle: &handle,
        cold,
        merge,
    };
    let mut steps = Vec::new();
    for (idx, layout) in [(map_idx, &MAP), (set_idx, &SET)] {
        ctx.current_block = idx;
        let (key, value) = next_entry(ctx, layout, &at);
        let edge = match view.view {
            View::Entries => at.yield_pair(ctx, r, view, &key, &value),
            View::Keys => at.yield_value(ctx, key),
            View::Values => at.yield_value(ctx, value),
        };
        steps.push(edge);
    }
    if let (Some(array_idx), Some(past_set)) = (array_idx, past_set) {
        ctx.current_block = past_set;
        let is_array = ctx
            .block()
            .icmp_eq(I64, &class, &ARRAY_ITERATOR_CLASS_ID.to_string());
        let array_label = ctx.block_label(array_idx);
        ctx.block().cond_br(&is_array, &array_label, cold);
        ctx.current_block = array_idx;
        let element = crate::expr::lower_live_element(ctx, &handle, &index, cold, cold);
        steps.push(at.yield_pair(ctx, r, view, &index, &element));
    }
    steps
}

/// The key and the value of the live entry at the iterator's index.
fn next_entry(ctx: &mut FnCtx<'_>, layout: &Layout, at: &Iteration<'_>) -> (String, String) {
    let epoch_offset = slot_offset(ctx, ITERATOR_EPOCH_SLOT);
    let epoch = load_at(ctx, at.iterator, &epoch_offset);
    let blk = ctx.block();
    let epoch = blk.fptoui(DOUBLE, &epoch, I32);
    let cursor = blk.fptoui(DOUBLE, at.index, I32);
    let position = Position {
        handle: at.handle,
        cursor: &cursor,
        epoch: &epoch,
        end: at.cold,
        slow: at.cold,
    };
    let (key, address) = live_entry(ctx, layout, &position);
    let value = match layout.value_offset {
        Some(offset) => load_at(ctx, &address, offset),
        None => key.clone(),
    };
    (key, value)
}

/// The registers of one inline step.
struct Iteration<'a> {
    iterator: &'a str,
    cursor_offset: &'a str,
    index: &'a str,
    handle: &'a str,
    cold: &'a str,
    merge: &'a str,
}

impl Iteration<'_> {
    fn yield_pair(
        &self,
        ctx: &mut FnCtx<'_>,
        r: &Record,
        view: &ViewSlots,
        key: &str,
        value: &str,
    ) -> StepEdge {
        let blk = ctx.block();
        blk.store_volatile(DOUBLE, key, &r.fields[5]);
        blk.store_volatile(DOUBLE, value, &r.fields[2]);
        blk.store(I32, "1", &view.has_pair);
        self.yield_value(ctx, undefined())
    }

    /// Advance the iterator object and leave with `value`.
    fn yield_value(&self, ctx: &mut FnCtx<'_>, value: String) -> StepEdge {
        let blk = ctx.block();
        let next = blk.fadd(self.index, "1.0");
        let address = blk.add(I64, self.iterator, self.cursor_offset);
        let pointer = blk.inttoptr(I64, &address);
        // A Number over a Number: no write barrier.
        blk.store(DOUBLE, &next, &pointer);
        let pred = blk.label.clone();
        blk.br(self.merge);
        StepEdge {
            value,
            ready: "true",
            pred,
        }
    }
}
