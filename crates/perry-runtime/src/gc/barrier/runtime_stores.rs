//! Runtime-side barriered store helpers, split from `barrier/mod.rs`
//! for the 2000-line file cap.

use super::*;

#[inline]
pub(crate) fn runtime_store_gc_heap_word_slot(
    parent_user: usize,
    slot_addr: usize,
    value_bits: u64,
) {
    unsafe {
        std::ptr::write(slot_addr as *mut u64, value_bits);
    }
    runtime_write_barrier_gc_slot(parent_user, slot_addr, value_bits);
}

/// Store into a slot of a live, non-forwarded GC object the caller holds
/// directly, and barrier it from the object's header: an arena object that is
/// not TENURED owes no remembered-set entry (Old => TENURED holds for every
/// arena object, born-old included), and with no incremental mark active the
/// child needs no shading. Tenured, malloc and image parents, and any active
/// mark, take the full barrier.
///
/// # Safety
/// `parent_user` must be a live, non-forwarded GC user pointer and `slot_addr`
/// a word inside it; no safepoint may intervene before the store.
#[inline]
pub(crate) unsafe fn runtime_store_resolved_gc_heap_word_slot(
    parent_user: usize,
    slot_addr: usize,
    value_bits: u64,
) {
    std::ptr::write(slot_addr as *mut u64, value_bits);
    runtime_write_barrier_resolved_slot(parent_user, slot_addr, value_bits);
}

#[inline]
pub(crate) fn runtime_store_gc_jsvalue_slot(parent_user: usize, slot_addr: usize, value_bits: u64) {
    // A JS value written into a heap slot is a second holder of a string: it
    // ends the sole-owner state `js_string_append` mutates in place.
    crate::string::addref_heap_string_bits(value_bits);
    runtime_store_gc_heap_word_slot(parent_user, slot_addr, value_bits);
}

#[inline]
pub(crate) fn runtime_store_external_heap_word_slot(
    parent_user: usize,
    slot_addr: usize,
    value_bits: u64,
) {
    unsafe {
        std::ptr::write(slot_addr as *mut u64, value_bits);
    }
    runtime_write_barrier_external_slot(parent_user, slot_addr, value_bits);
}

#[inline]
pub(crate) fn runtime_store_external_jsvalue_slot(
    parent_user: usize,
    slot_addr: usize,
    value_bits: u64,
) {
    // See `runtime_store_gc_jsvalue_slot`.
    crate::string::addref_heap_string_bits(value_bits);
    runtime_store_external_heap_word_slot(parent_user, slot_addr, value_bits);
}

pub(crate) fn remembered_dirty_page_count() -> usize {
    DIRTY_OLD_PAGES.with(|old| {
        let old = old.borrow();
        EXTERNAL_DIRTY_SLOT_PAGES.with(|external| {
            let external = external.borrow();
            old.len() + external.keys().filter(|page| !old.contains(page)).count()
        })
    })
}
