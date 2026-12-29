//! Copying-minor reclamation of young holders that own native memory.
//!
//! A Map or Set store, or an AsyncLocalStorage context snapshot holder, is an
//! ordinary young, movable GC object whose payload also owns native buffers.
//! The copying minor runs no per-object finalizer, so after the trace the
//! holders that died in from-space are found through the exact object-start
//! bitmap the blocks already carry (these kinds record their starts), and
//! their native buffers are released. No owner registry is consulted: the
//! bitmap is a fact of the block, and liveness is each holder's own
//! MARKED/FORWARDED state. A start whose holder was already released (an
//! earlier sweep, a growth that retired the store) finalizes as a no-op, and a
//! start reused by another kind is rejected by its type.
//!
//! Two per-thread booleans let programs without young holders skip the bitmap
//! scan. They summarize where holders may be; they never decide liveness.
use super::*;
use crate::gc::{GC_HEADER_SIZE, GcHeader};

thread_local! {
    /// A holder may sit in Eden or the active survivor half.
    static YOUNG_STORES_PRESENT: Cell<bool> = const { Cell::new(false) };
    /// The running copying minor moved a holder into the inactive survivor
    /// half; after the flip that half is from-space for the next minor.
    static YOUNG_STORES_SURVIVED: Cell<bool> = const { Cell::new(false) };
}

/// A holder was just allocated at `user`; note it when it was born young.
#[inline]
pub(crate) fn note_young_owned_store(user: *const u8) {
    // SAFETY: `user` is the payload of an allocation this thread just made.
    let header = unsafe { crate::value::addr_class::honest_header(user as usize) };
    if header.gc_flags & crate::gc::GC_FLAG_TENURED != 0 {
        return;
    }
    YOUNG_STORES_PRESENT.with(|present| present.set(true));
}
