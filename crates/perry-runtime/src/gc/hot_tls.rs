//! The `gc` half of the #7469 hot-thread-local plumbing.
//!
//! Two kinds of function live here, one pair per thread-local:
//!
//! - `…_hot_addr()` — resolves the thread-local's address the ordinary way.
//!   Called once per thread by [`crate::tls_hot::fill`], which lives outside
//!   `gc` and so needs these re-exported at `pub(crate)`.
//! - `hot_…()` — reads the cached address back and casts it to the owning
//!   type. This is what the hot paths call instead of `KEY.with(…)`, and it is
//!   why a single `{v, w}` object literal no longer pays a `_tlv_get_addr`
//!   call per side table it touches.
//!
//! The casts are the reason the pairs sit together in one file: the cache
//! stores untyped `*mut u8` (so each owning module keeps its storage type
//! private), so a `hot_…()` paired with the wrong `…_hot_addr()` would hand
//! out a well-typed reference to the wrong object.
//! `tls_hot::tests::cached_addresses_match_thread_locals` asserts every pairing
//! and is the guard against exactly that.
//!
//! Split out of `barrier.rs` and `layout.rs` to stay under the repo's
//! 2000-line-per-file cap (`scripts/check/check_file_size.sh`).

use super::barrier::{
    GC_BIRTH_EXTRA_FLAGS, INCREMENTAL_MARK_BARRIER_MINOR_ONLY, INCREMENTAL_MARK_BARRIER_VALID_PTRS,
};
use super::malloc::{ARENA_FREE_LIST, ARENA_FREE_LIST_NONEMPTY};
use super::mark::ValidPointerSet;
use std::cell::{Cell, RefCell};

// --- gc::barrier ------------------------------------------------------------

/// Address of this thread's `GC_BIRTH_EXTRA_FLAGS`.
pub(crate) fn birth_extra_flags_hot_addr() -> *mut u8 {
    GC_BIRTH_EXTRA_FLAGS.with(|c| c as *const _ as *mut u8)
}

/// Address of this thread's `INCREMENTAL_MARK_BARRIER_VALID_PTRS`.
pub(crate) fn incremental_mark_valid_ptrs_hot_addr() -> *mut u8 {
    INCREMENTAL_MARK_BARRIER_VALID_PTRS.with(|c| c as *const _ as *mut u8)
}

/// Address of this thread's `INCREMENTAL_MARK_BARRIER_MINOR_ONLY`.
pub(crate) fn incremental_mark_minor_only_hot_addr() -> *mut u8 {
    INCREMENTAL_MARK_BARRIER_MINOR_ONLY.with(|c| c as *const _ as *mut u8)
}

/// `GC_BIRTH_EXTRA_FLAGS` without a TLS resolution.
#[inline(always)]
pub(super) fn hot_birth_extra_flags() -> &'static Cell<u8> {
    // SAFETY: paired with `birth_extra_flags_hot_addr` above.
    unsafe { &*(crate::tls_hot::hot().birth_extra_flags as *const Cell<u8>) }
}

/// `INCREMENTAL_MARK_BARRIER_VALID_PTRS` without a TLS resolution.
#[inline(always)]
pub(super) fn hot_incremental_mark_valid_ptrs() -> &'static Cell<*const ValidPointerSet> {
    // SAFETY: paired with `incremental_mark_valid_ptrs_hot_addr` above.
    unsafe {
        &*(crate::tls_hot::hot().incremental_mark_valid_ptrs as *const Cell<*const ValidPointerSet>)
    }
}

/// `INCREMENTAL_MARK_BARRIER_MINOR_ONLY` without a TLS resolution.
#[inline(always)]
pub(super) fn hot_incremental_mark_minor_only() -> &'static Cell<bool> {
    // SAFETY: paired with `incremental_mark_minor_only_hot_addr` above.
    unsafe { &*(crate::tls_hot::hot().incremental_mark_minor_only as *const Cell<bool>) }
}

// --- gc::malloc -------------------------------------------------------------

/// Address of this thread's `ARENA_FREE_LIST`.
pub(crate) fn arena_free_list_hot_addr() -> *mut u8 {
    ARENA_FREE_LIST.with(|f| f as *const _ as *mut u8)
}

/// Address of this thread's `ARENA_FREE_LIST_NONEMPTY`.
pub(crate) fn arena_free_list_nonempty_hot_addr() -> *mut u8 {
    ARENA_FREE_LIST_NONEMPTY.with(|f| f as *const _ as *mut u8)
}

/// `ARENA_FREE_LIST` without a TLS resolution.
#[inline(always)]
pub(crate) fn hot_arena_free_list() -> &'static RefCell<Vec<(*mut u8, usize)>> {
    // SAFETY: paired with `arena_free_list_hot_addr` above.
    unsafe { &*(crate::tls_hot::hot().arena_free_list as *const RefCell<Vec<(*mut u8, usize)>>) }
}

/// `ARENA_FREE_LIST_NONEMPTY` without a TLS resolution — the "is there anything
/// to reuse?" probe every `arena_alloc_gc` pays.
#[inline(always)]
pub(crate) fn hot_arena_free_list_nonempty() -> &'static Cell<bool> {
    // SAFETY: paired with `arena_free_list_nonempty_hot_addr` above.
    unsafe { &*(crate::tls_hot::hot().arena_free_list_nonempty as *const Cell<bool>) }
}
