//! Shape rows and the full marker (`pheap::cmark`): a row is followed from the live cells that
//! name it, and gets the carrier notes the prunes after the cycle read.
use super::*;

#[cold]
#[inline(never)]
pub(super) unsafe fn log_stamped_shape_keys_marking(id: u32) {
    let record = shape_record_of_receiver(id);
    // cmark: the table holds a row weakly, so a row found there becomes a
    // strong edge here, whatever found it. Its words go to the marker, and the
    // row is carried: the receiver may never be scanned in this cycle.
    if crate::pheap::cmark::marking() {
        note_full_trace_carrier(record);
        for_each_row_word(record, &mut |word| {
            crate::gc::gc_weak_read_shade(word);
        });
    } else if let Some(record) = record {
        crate::gc::satb_pre_store(record.keys_slot());
    }
}

/// R-ROW-ONCE, in one read: does the object at `user` name a row that was given to the
/// marker in this cycle and carries every note [`cmark_row_words`] makes for an old cell?
///
/// # Safety
/// `user` is a live object that is not forwarded.
#[inline(always)]
pub(crate) unsafe fn cmark_row_given(user: usize) -> bool {
    const NOTES: u8 =
        RECORD_FLAG_CARRIED_SEEN | RECORD_FLAG_OLD_CARRIER | RECORD_FLAG_OLD_CARRIER_SEEN;
    object_shape_record(user as *const crate::object::ObjectHeader)
        .is_some_and(|record| (*record.0.as_ptr()).flags() & NOTES == NOTES)
}

/// cmark: the row the live cell at `user` names, for the marker: the edges
/// and the notes `gc::layout_slot_visit` emits for that cell in a full trace.
/// Rows are no roots; a row with a carrier note is reported by
/// [`scan_shape_table_keys_mut`], in the starting collection as in a full.
///
/// # Safety
/// `user` is a live object, or an `ObjectMeta` cell when `ty` says so.
pub(crate) unsafe fn cmark_row_words(ty: u8, user: usize, notes: bool, visit: &mut dyn FnMut(u64)) {
    let record = if ty == crate::gc::GC_TYPE_OBJECT_META {
        let word = ((*(user as *const crate::object::ObjectMeta)).instance_birth >> 32) as u32;
        if word == 0 {
            return;
        }
        shape_record_for_word(LayoutWord(word))
    } else {
        object_shape_record(user as *const crate::object::ObjectHeader)
    };
    let Some(row) = record else {
        return;
    };
    // R-ROW-ONCE: the note is made where the words are given to the marker, and
    // no note is older than the cycle (the end of a full and an abandoned cycle
    // clear them). A word overwritten since was logged, and a word stored since
    // was reachable at t0 or names a cell born since.
    let given = notes && row.carried_in_full_trace();
    if notes {
        note_full_trace_carrier(record);
        if !old_generation_carrier_already_noted(record) && !crate::arena::pointer_in_nursery(user)
        {
            note_old_generation_carrier(record);
        }
    }
    if !given {
        first_row_words(record, visit);
    }
}
/// Out of line: most cells name a row that has been given.
#[cold]
#[inline(never)]
unsafe fn first_row_words(record: Option<ShapeRecordRef>, visit: &mut dyn FnMut(u64)) {
    for_each_row_word(record, visit);
}

unsafe fn for_each_row_word(record: Option<ShapeRecordRef>, visit: &mut dyn FnMut(u64)) {
    for slot in [
        crate::object::gc_shape_keys_edge_slot(record),
        crate::object::gc_shape_prototype_edge_slot(record, false),
        evaluation_holder_slot(record, false),
    ]
    .into_iter()
    .flatten()
    {
        visit(*slot);
    }
}

/// Check mode's class table: which row word of the object at `parent` names
/// `child` (both user pointers).
pub(crate) fn cmark_row_word_kind(parent: usize, child: usize) -> &'static str {
    const A: u64 = 0x0000_FFFF_FFFF_FFFF;
    unsafe {
        let record = object_shape_record(parent as *mut crate::object::ObjectHeader);
        let names = |slot: Option<*mut u64>| slot.is_some_and(|s| (*s & A) as usize == child);
        if names(crate::object::gc_shape_keys_edge_slot(record)) {
            "keys"
        } else if names(crate::object::gc_shape_prototype_edge_slot(record, true)) {
            "prototype"
        } else if names(evaluation_holder_slot(record, true)) {
            "holder"
        } else {
            "none"
        }
    }
}
