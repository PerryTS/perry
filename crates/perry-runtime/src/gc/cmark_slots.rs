//! The slots of ONE cell as the marker of a cycle takes them (R-SLOTS, `pheap::cmark::slots`):
//! the descriptors of the exact trace, without the words of the shape row the cell names.
//! The marker gives a row once per cycle and leaves its notes itself (`cmark::follow_row`);
//! the walk of an object or a function would leave them a second time and hide that one is missing.

use super::layout_slot_visit::{
    visit_gc_layout_own_slots, visit_gc_rewrite_slots_to_sink, visit_meta_own_slots,
};
use super::*;
use crate::pheap::cmark::CellSink;

pub(crate) enum CellSlots {
    /// One slot: its address, and its word.
    One(usize, u64),
    /// A run of slots: the address of the first, and their number.
    Run(usize, usize),
    /// A run the layout says holds numbers. The exact trace reads it for handle ids only.
    Numbers(usize, usize),
}

/// The slots go to the one sink type by direct calls: a birth and a store barrier reach
/// this walk through a paced slice, and neither calls what is not known
/// (`scripts/gc_call_effects`).
///
/// # Safety
/// `header` is an allocated, initialized cell, on the thread that owns it: what a kind
/// keeps outside the cell is changed without a lock.
pub(crate) unsafe fn cmark_cell_slots(header: usize, sink: &mut CellSink<'_>) {
    let cell = header as *mut GcHeader;
    let user = header + GC_HEADER_SIZE;
    let ty = (*cell).obj_type;
    if (*cell).gc_flags & GC_FLAG_FORWARDED != 0 {
        return;
    }
    #[cfg(test)]
    if ty == crate::pheap::cmark::MODEL_CELL_TYPE {
        assert!(gc_type_info(ty).is_none(), "a type of the runtime");
        let words = ((*cell).size as usize - GC_HEADER_SIZE) / 8;
        return sink.take(CellSlots::Run(user, words));
    }
    if ty == GC_TYPE_OBJECT_META {
        let meta = user as *mut crate::object::ObjectMeta;
        return visit_meta_own_slots(meta, |slot| give(sink, slot));
    }
    if ty == GC_TYPE_CLOSURE {
        return visit_gc_layout_own_slots::<false, _>(cell, &mut |slot| give(sink, slot));
    }
    if !crate::gc_type_is_object!(ty) {
        return visit_gc_rewrite_slots_to_sink(cell, sink);
    }
    // Not `gc_child_slots`: under its verify switch that compares the stored lanes with the
    // shape, and a slice may meet a shape that is stamped before its value is stored.
    let object = user as *mut crate::object::ObjectHeader;
    let shape = crate::object::shapes::object_shape_record(object);
    let count = crate::object::gc_field_slot_count(object, shape).unwrap_or(0);
    let fields = (user + std::mem::size_of::<crate::object::ObjectHeader>()) as *mut u64;
    let payload = HeapSlotRange::new(fields, count);
    let mut slots = HeapChildSlotIterator::new_object(cell, None, payload, shape)
        .with_meta_slot(crate::object::gc_object_meta_slot(user));
    while let Some(slot) = slots.next_with::<false>() {
        if let HeapChildSlot::Child(slot, _) = slot {
            sink.take(CellSlots::One(slot as usize, *slot));
        }
    }
    sink.take(CellSlots::Numbers(fields as usize, count));
}

/// One descriptor for the sink. Out of line: the walk has a call of it for every slot.
#[inline(never)]
pub(super) fn give(sink: &mut CellSink<'_>, descriptor: GcMutableSlotDescriptor) {
    sink.take(match descriptor {
        // SAFETY: a slot of the live cell being walked.
        GcMutableSlotDescriptor::Slot(slot) => {
            CellSlots::One(slot.slot as usize, unsafe { slot.read() })
        }
        GcMutableSlotDescriptor::Range { range, .. } => {
            CellSlots::Run(range.slots() as usize, range.slot_count())
        }
        GcMutableSlotDescriptor::PointerFreeRange(range) => {
            CellSlots::Numbers(range.slots() as usize, range.slot_count())
        }
    })
}
