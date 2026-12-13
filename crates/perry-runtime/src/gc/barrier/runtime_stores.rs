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
        super::satb::satb_pre_store(slot_addr as *const u64);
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
    super::satb::satb_pre_store(slot_addr as *const u64);
    std::ptr::write(slot_addr as *mut u64, value_bits);
    runtime_write_barrier_resolved_slot(parent_user, slot_addr, value_bits);
}

/// [`runtime_store_gc_heap_word_slot`] for a slot that holds a machine pointer
/// (`*mut T`, `*const T`, `usize`) instead of an eight-byte value word.
///
/// The slot is `usize`-wide, so on ILP32 targets (wasm32) it is four bytes and
/// the four after it are another field or padding. The word-slot helper reads
/// and writes eight: the pre-store log takes the neighbour for the pointer's
/// high half and drops the edge, and the store zeroes the neighbour.
pub(crate) fn runtime_store_gc_ptr_slot(parent_user: usize, slot_addr: usize, value: usize) {
    unsafe {
        super::satb::satb_pre_store_ptr(slot_addr as *const usize);
        std::ptr::write(slot_addr as *mut usize, value);
    }
    runtime_write_barrier_gc_slot(parent_user, slot_addr, value as u64);
}

/// [`runtime_store_resolved_gc_heap_word_slot`] for a pointer-width slot; see
/// [`runtime_store_gc_ptr_slot`].
///
/// # Safety
/// As [`runtime_store_resolved_gc_heap_word_slot`].
#[inline]
pub(crate) unsafe fn runtime_store_resolved_gc_ptr_slot(
    parent_user: usize,
    slot_addr: usize,
    value: usize,
) {
    super::satb::satb_pre_store_ptr(slot_addr as *const usize);
    std::ptr::write(slot_addr as *mut usize, value);
    runtime_write_barrier_resolved_slot(parent_user, slot_addr, value as u64);
}

#[inline]
pub(crate) fn runtime_store_gc_jsvalue_slot(parent_user: usize, slot_addr: usize, value_bits: u64) {
    runtime_store_gc_heap_word_slot(parent_user, slot_addr, value_bits);
}

#[inline]
pub(crate) fn runtime_store_external_heap_word_slot(
    parent_user: usize,
    slot_addr: usize,
    value_bits: u64,
) {
    unsafe {
        super::satb::satb_pre_store(slot_addr as *const u64);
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
    runtime_store_external_heap_word_slot(parent_user, slot_addr, value_bits);
}

pub(crate) fn remembered_dirty_page_count() -> usize {
    EXTERNAL_DIRTY_SLOT_PAGES.with(|external| external.borrow().len())
}
