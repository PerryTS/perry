//! The carrier notes that keep a shape descriptor alive: a full trace that
//! visited a receiver, an external (compiler-owned) carrier, and a cache entry.
use super::{
    note_shape_carrier_candidate, ShapeDescriptor, ShapeRecord, ShapeRecordRef, ShapeSlab,
    RECORD_FLAG_CACHE_CARRIER, RECORD_FLAG_CARRIED_SEEN, RECORD_FLAG_EXTERNAL_CARRIER,
};

/// Note that a complete full trace visited a receiver carrying this shape.
/// Unlike the old-generation gate, this answers receiver liveness regardless
/// of generation and is consumed by post-trace descriptor retirement.
#[inline]
pub(crate) unsafe fn note_full_trace_carrier(record: Option<ShapeRecordRef>) {
    let Some(record) = record else {
        return;
    };
    (*record.0.as_ptr()).set(RECORD_FLAG_CARRIED_SEEN, true);
}

/// Drop the retention [`note_external_carrier_of_word`] gave shape `id`: the
/// declared instance layout of a family birth that unwound, whose prototype
/// nothing reaches. The next full trace retires the descriptor when no
/// receiver carried it.
#[inline]
pub(crate) unsafe fn release_external_carrier_of_word(id: u32) {
    if let Some(record) =
        ShapeSlab::agent_record_for_word_present(crate::codegen_abi::LayoutWord(id))
    {
        (*record).set(RECORD_FLAG_EXTERNAL_CARRIER, false);
    }
}

#[inline]
pub(crate) unsafe fn note_external_carrier_of_word(id: u32) {
    // The flag lives on the record: no descriptor is lifted to set it.
    if let Some(record) =
        ShapeSlab::agent_record_for_word_present(crate::codegen_abi::LayoutWord(id))
    {
        (*record).set(RECORD_FLAG_EXTERNAL_CARRIER, true);
    }
}

/// [`note_external_carrier_of_word`] for a descriptor already in hand.
pub(crate) unsafe fn note_external_shape_carrier(descriptor: Option<ShapeDescriptor>) {
    let Some(descriptor) = descriptor else {
        return;
    };
    if descriptor.record != 0 {
        (*(descriptor.record as *mut ShapeRecord)).set(RECORD_FLAG_EXTERNAL_CARRIER, true);
    }
}

/// Retain a descriptor while an agent-local optimization cache can reinstall
/// its ShapeId. Cache tables live with `RuntimeState`; the bit is recomputed
/// from live table occupancy after every full trace
/// (`array_tail_transition::recompute_cache_carriers_after_full_trace`), so a
/// descriptor whose last entry was evicted stops being rooted at the next full
/// trace — the same cadence as `old_carrier`.
/// [`note_cache_carrier`] for a live record handle.
#[inline]
pub(crate) unsafe fn note_cache_carrier_record(record: ShapeRecordRef) {
    let ptr = record.0.as_ptr();
    let newly_armed = !(*ptr).has(RECORD_FLAG_CACHE_CARRIER);
    // GC_STORE_AUDIT(POINTER_FREE): liveness bookkeeping bit, never a heap reference.
    (*ptr).set(RECORD_FLAG_CACHE_CARRIER, true);
    if newly_armed {
        note_shape_carrier_candidate((*ptr).keys);
    }
}

pub(crate) unsafe fn note_cache_carrier(descriptor: Option<ShapeDescriptor>) {
    let Some(descriptor) = descriptor else {
        return;
    };
    if descriptor.record == 0 {
        return;
    }
    let record = descriptor.record as *mut ShapeRecord;
    let newly_armed = !(*record).has(RECORD_FLAG_CACHE_CARRIER);
    // GC_STORE_AUDIT(POINTER_FREE): liveness bookkeeping bit, never a heap reference.
    (*record).set(RECORD_FLAG_CACHE_CARRIER, true);
    if newly_armed {
        note_shape_carrier_candidate(descriptor.keys);
    }
}
