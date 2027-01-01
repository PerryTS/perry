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

/// What the marker asks of the row an object names, in one read: whether the row was given
/// to the marker in this cycle and carries every note [`cmark_row_words`] makes for an old
/// cell (R-ROW-ONCE), and the number of field slots of the object (R-SLOTS). An object
/// without a row has none, as for the exact trace.
///
/// # Safety
/// `user` is a live object that is not forwarded.
#[inline(always)]
pub(crate) unsafe fn cmark_object_row(user: usize) -> (bool, usize) {
    const NOTES: u8 =
        RECORD_FLAG_CARRIED_SEEN | RECORD_FLAG_OLD_CARRIER | RECORD_FLAG_OLD_CARRIER_SEEN;
    let object = user as *const crate::object::ObjectHeader;
    let Some(record) = object_shape_record(object) else {
        return (false, 0);
    };
    let row = &*record.0.as_ptr();
    let header = &*crate::gc::header_from_trusted_user_ptr(user as *const u8);
    let slots = if header._reserved & crate::gc::OBJ_FLAG_ARGUMENTS != 0 {
        arguments_slots(object, record)
    } else {
        row.live_inline_slot_count as usize
    };
    (row.flags() & NOTES == NOTES, slots)
}
#[cold]
#[inline(never)]
unsafe fn arguments_slots(
    object: *const crate::object::ObjectHeader,
    record: ShapeRecordRef,
) -> usize {
    crate::object::gc_field_slot_count(object, Some(record)).unwrap_or(0)
}

/// R-ROW-ONCE for a young cell, whose row needs no old carrier's notes: may the cell at
/// `header` name a row that was not given to the marker in this cycle? Only an object, a
/// function and an object-meta cell name one, and few functions have a row of their own.
/// `last`: the shape word of the object asked before; cells born in a row mostly share it,
/// and the caller gave its row to the marker if it was due.
///
/// # Safety
/// `header` is an allocated cell of this thread.
#[inline(always)]
pub(crate) unsafe fn cmark_young_row_due(header: usize, last: &mut u32) -> bool {
    let user = header + crate::gc::GC_HEADER_SIZE;
    let cell = &*crate::gc::header_from_trusted_user_ptr(user as *const u8);
    let ty = cell.obj_type;
    if cell.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
        return false;
    }
    let record = if crate::gc_type_is_object!(ty) {
        let object = user as *const crate::object::ObjectHeader;
        let word = crate::object::shapes::object_shape_stamp(object).0;
        if word == std::mem::replace(last, word) {
            return false;
        }
        object_shape_record(object)
    } else if ty == crate::gc::GC_TYPE_CLOSURE {
        closure_shape_record(user as *const crate::closure::ClosureHeader)
    } else {
        return ty == crate::gc::GC_TYPE_OBJECT_META;
    };
    record.is_some_and(|row| !row.carried_in_full_trace())
}

/// cmark: the row the live cell at `user` names, for the marker: the edges
/// and the notes `gc::layout_slot_visit` emits for that cell in a full trace.
/// Rows are no roots; a row with a carrier note is reported by
/// [`scan_shape_table_keys_mut`], in the starting collection as in a full.
///
/// # Safety
/// `user` is a live object, or a function or an `ObjectMeta` cell when `ty` says so.
pub(crate) unsafe fn cmark_row_words(ty: u8, user: usize, notes: bool, visit: &mut dyn FnMut(u64)) {
    let record = if ty == crate::gc::GC_TYPE_OBJECT_META {
        let word = ((*(user as *const crate::object::ObjectMeta)).instance_birth >> 32) as u32;
        if word == 0 {
            return;
        }
        shape_record_for_word(LayoutWord(word))
    } else if ty == crate::gc::GC_TYPE_CLOSURE {
        closure_shape_record(user as *const crate::closure::ClosureHeader)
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

/// The row check: what is wrong with the row the live object or function at `user` names? `stays` says
/// whether the cell a row word names is there after the collection.
///
/// # Safety
/// `user` is a live object or function that is not forwarded.
pub(crate) unsafe fn cmark_row_fault(user: usize, stays: &dyn Fn(u64) -> bool) -> Option<String> {
    let header = &*crate::gc::header_from_trusted_user_ptr(user as *const u8);
    let word = if header.obj_type == crate::gc::GC_TYPE_CLOSURE {
        let word = (*(user as *const crate::closure::ClosureHeader)).shape_id;
        if perry_abi::layouts::is_function_family_word(word.0) {
            return None;
        }
        word
    } else {
        crate::object::shapes::object_shape_stamp(user as *const _)
    };
    let Some(record) = shape_record_of_receiver(word.0) else {
        return is_layout_word(word.0 & !crate::codegen_abi::LAYOUT_SHADOW_BIT)
            .then(|| format!("row {:#x} is retired", word.0));
    };
    for (what, slot) in [
        ("keys", crate::object::gc_shape_keys_edge_slot(Some(record))),
        (
            "prototype",
            crate::object::gc_shape_prototype_edge_slot(Some(record), true),
        ),
        ("holder", evaluation_holder_slot(Some(record), true)),
    ] {
        if let Some(slot) = slot
            && !stays(*slot)
        {
            return Some(format!(
                "row {:#x}: its {what} {:#x} is dead",
                word.0, *slot
            ));
        }
    }
    None
}

/// Check mode's class table: which row word of the object or function at `parent` names
/// `child` (both user pointers).
pub(crate) fn cmark_row_word_kind(parent: usize, child: usize) -> &'static str {
    const A: u64 = 0x0000_FFFF_FFFF_FFFF;
    unsafe {
        let header = &*crate::gc::header_from_trusted_user_ptr(parent as *const u8);
        let record = if header.obj_type == crate::gc::GC_TYPE_CLOSURE {
            closure_shape_record(parent as *const crate::closure::ClosureHeader)
        } else {
            object_shape_record(parent as *const crate::object::ObjectHeader)
        };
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
