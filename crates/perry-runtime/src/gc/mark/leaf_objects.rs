//! A marked object that holds no reference is not queued.

use super::super::*;
use super::FieldWord;
use crate::object::shapes;

/// Would the scan of `header`, a page-heap cell this trace has just marked,
/// find nothing that is not already discharged? The caller has excluded
/// forwarding stubs and an active handle observer. The collection that ends a
/// marking cycle queues every cell: the carried notes are the marker's there and
/// say nothing about its own marks. A young collection that starts a cycle or runs
/// inside one (R-LEAF-IN-CYCLE) hands the marker two things of a cell it scans
/// (`cmark::young_scanned`): the words of its shape row, given already when the
/// row is carried and else given here, and the cell itself when it is a weak
/// holder, which is queued. The row must not wait for a first carrier to be
/// scanned: the elements of an array are all marked before one of them is.
///
/// The scan of an object follows these edges and makes these notes
/// (`visit_object_layout_slots`):
/// * payload slots: read here, except the lanes the record proves scalar;
/// * meta word: must be null;
/// * evaluation holder: named by boxed extras only, which are refused. A meta
///   record's birth shape is noted as carried without following its holder,
///   so the carried note does not answer for this edge;
/// * keys array and prototype, full trace: the first carrier of the shape is
///   queued and follows both. The carried note is set only by a walk that
///   follows both, or here, on the carrier that is queued;
/// * keys array, young trace: must be old or outside the arenas, where a young
///   collection frees nothing;
/// * prototype, young trace: a root of its own while the word names a young
///   object (`scan_shape_prototype_words_mut`);
/// * the note of an old carrier: made here when the cell is old after this
///   collection. It also keeps the keys array for later young collections.
#[inline(always)]
pub(super) unsafe fn owes_no_scan(
    facts: &crate::pheap::EdgeFacts,
    header: *mut GcHeader,
    stays_young: bool,
) -> bool {
    if facts.judge
        || !crate::gc_type_is_object!((*header).obj_type)
        || (*header)._reserved & OBJ_FLAG_ARGUMENTS != 0
    {
        return false;
    }
    let obj = (header as *mut u8).add(GC_HEADER_SIZE) as *mut crate::object::ObjectHeader;
    if crate::object::gc_object_meta_slot(obj as usize).is_some() {
        return false;
    }
    let Some(record) = shapes::object_shape_record(obj) else {
        return false;
    };
    let Some(mut lanes) = record.lanes_to_read() else {
        return false;
    };
    #[cfg(test)]
    if sabotage::armed(sabotage::SLOTS) {
        lanes = 0;
    }
    let slots = (obj as *const u8)
        .add(std::mem::size_of::<crate::object::ObjectHeader>())
        .cast::<u64>();
    while lanes != 0 {
        if FieldWord::decode(*slots.add(lanes.trailing_zeros() as usize / 2)).is_some() {
            return false;
        }
        lanes &= lanes - 1;
    }
    if facts.marker_open() {
        if crate::weakref::is_weak_holder_header(header)
            && !crate::pheap::cmark::sabotaged(crate::pheap::cmark::SAB_NOLEAFHOLDER)
        {
            return false;
        }
        if !record.carried_in_full_trace() {
            facts.give_row(header as usize);
        }
    }
    shape_discharged(facts, record, stays_young)
}

#[inline(always)]
unsafe fn shape_discharged(
    facts: &crate::pheap::EdgeFacts,
    record: shapes::ShapeRecordRef,
    stays_young: bool,
) -> bool {
    if facts.full() {
        #[cfg(test)]
        if sabotage::armed(sabotage::CARRIER) {
            return true;
        }
        if !record.carried_in_full_trace() {
            if full_trace::full_trace_active() {
                shapes::note_full_trace_carrier(Some(record));
            }
            return false;
        }
    } else if facts.young() {
        let keys = record.keys() as usize;
        #[cfg(test)]
        let keys = if sabotage::armed(sabotage::YOUNG_KEYS) {
            0
        } else {
            keys
        };
        if keys != 0 {
            let flags = (*header_from_user_ptr(keys as *const u8)).gc_flags;
            if flags & (GC_FLAG_ARENA | GC_FLAG_TENURED) == GC_FLAG_ARENA {
                return false;
            }
        }
        #[cfg(any(test, debug_assertions))]
        if let Some(word) = record.prototype_slot(false) {
            assert!(
                shapes::prototype_word_rooted_by_minor(word),
                "an unscanned object names a young prototype that is no root"
            );
        }
        if stays_young {
            return true;
        }
    } else {
        return false;
    }
    #[cfg(test)]
    if sabotage::armed(sabotage::NOTE) {
        return true;
    }
    if !shapes::old_generation_carrier_already_noted(Some(record)) {
        shapes::note_old_generation_carrier(Some(record));
    }
    true
}

/// One condition of [`owes_no_scan`] dropped. Test builds only.
#[cfg(test)]
pub(crate) mod sabotage {
    use std::cell::Cell;

    /// The payload words are not read.
    pub(crate) const SLOTS: u8 = 1;
    /// A full trace takes the shape's edges as discharged by nobody.
    pub(crate) const CARRIER: u8 = 2;
    /// A young trace does not ask the age of the keys array.
    pub(crate) const YOUNG_KEYS: u8 = 4;
    /// No old-carrier note.
    pub(crate) const NOTE: u8 = 8;

    thread_local! {
        static ARMED: Cell<u8> = const { Cell::new(0) };
    }

    #[inline]
    pub(crate) fn armed(what: u8) -> bool {
        ARMED.with(Cell::get) & what != 0
    }

    pub(crate) fn set(what: u8) {
        ARMED.with(|armed| armed.set(what));
    }
}
