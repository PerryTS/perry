//! `GC_FLAG_PINNED` custody.
//!
//! Every write of the flag goes through [`pin_object`] or one of its siblings
//! (`scripts/check/gc_pin_sites.py` fails on any other source line that sets
//! it): the flag alone keeps a cell, but the root scan finds a pinned cell only
//! through the summaries these functions write (see "A pinned object is a
//! root" below).

use std::cell::Cell;

use super::types::{GC_FLAG_ARENA, GC_FLAG_PINNED, GC_HEADER_SIZE, GcHeader};

crate::perry_thread_local! {
    static COPYING_WALK_PHASE: Cell<Option<&'static str>> =
        const { Cell::new(None) };
}

/// RAII label for a root walk: the diagnostics that name the holder of a cell
/// read it ([`copying_walk_phase`]).
pub(super) struct CopyingWalkPhaseGuard {
    prev: Option<&'static str>,
}

impl CopyingWalkPhaseGuard {
    pub(super) fn enter(name: &'static str) -> Self {
        let prev = COPYING_WALK_PHASE.with(|c| c.replace(Some(name)));
        Self { prev }
    }
}

impl Drop for CopyingWalkPhaseGuard {
    fn drop(&mut self) {
        COPYING_WALK_PHASE.with(|c| c.set(self.prev));
    }
}

#[cfg(any(test, perry_gc_instruments))]
pub(super) fn copying_walk_phase() -> Option<&'static str> {
    COPYING_WALK_PHASE.with(|c| c.get())
}

/// The native stack-map slot the walker is currently visiting: the compiled
/// function, its return address and the slot.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NativeRootSlotContext {
    /// The frame's return address the record was matched on.
    pub(crate) ip: usize,
    /// Start of the compiled function owning the matched record.
    pub(crate) function_address: usize,
    #[cfg_attr(not(perry_gc_instruments), allow(dead_code))]
    /// Resolved slot address (base register + offset).
    pub(crate) slot_addr: usize,
}

crate::perry_thread_local! {
    static NATIVE_ROOT_SLOT: Cell<Option<NativeRootSlotContext>> =
        const { Cell::new(None) };
}

/// Set around each native stack-map slot visit; cleared after. Two `Cell`
/// stores per slot, no allocation — the walk body already does strictly more
/// per slot than this.
#[inline]
pub(crate) fn set_native_root_slot_context(context: Option<NativeRootSlotContext>) {
    NATIVE_ROOT_SLOT.with(|c| c.set(context));
}

pub(crate) fn native_root_slot_context() -> Option<NativeRootSlotContext> {
    NATIVE_ROOT_SLOT.with(|c| c.get())
}

/// Set `GC_FLAG_PINNED` on `header`: the object is neither moved nor swept, and
/// it is a root.
///
/// **This is the only sanctioned way to set the bit.**
///
/// # Safety
///
/// `header` must point at a live `GcHeader` (i.e. `user_ptr - GC_HEADER_SIZE`
/// of a live allocation).
#[inline]
pub unsafe fn pin_object(header: *mut GcHeader) {
    if header.is_null() {
        return;
    }
    (*header).gc_flags |= GC_FLAG_PINNED;
    note_pinned_block(header);
    note_pin_root(header);
}

/// Set `GC_FLAG_PINNED` on an object the CALLER has already proven cannot be
/// young-arena resident, without consulting the space classifier.
///
/// # Why this exists, and why it is not merely an optimisation
///
/// [`pin_object`] reaches `crate::arena::classify_heap_space`, and that edge is
/// load-bearing for a reason that has nothing to do with the GC: the
/// `perry-ext-*` crates link a **feature-stripped** runtime through
/// `perry-ffi`'s `runtime-link` and are built with `-Wl,-dead_strip`.
/// Calling it from `thread.rs` / `string/format.rs` keeps a reference chain alive that
/// the stripper otherwise removes, and five ext crates then stop linking with
/// `Undefined symbols: _js_blob_new, _js_fetch_with_options,
/// _js_fetch_notify_signal_aborted` (#7650). `cargo-test` scopes per-PR runs to the
/// changed crates' reverse-dependency closure and the FULL workspace is
/// tag/nightly-only, so no per-PR gate could have seen it.
///
/// # Safety
///
/// As [`pin_object`], **plus** the caller must guarantee `header` is malloc
/// space, `Longlived`, or `Old`: the pin of a tenured cell is placed by the
/// next full root scan, so a young cell pinned through here is no root for the
/// young collections before it. `debug_assert` catches it in test builds, and
/// `gc/tests/pin_sites.rs` checks every real call site; **add a case there when
/// you add a caller.**
#[inline]
pub unsafe fn pin_object_non_young(header: *mut GcHeader) {
    if header.is_null() {
        return;
    }
    debug_assert!(
        !pin_is_of_young_cell(header),
        "pin_object_non_young called on a young arena object: no young \
         collection finds this pin"
    );
    (*header).gc_flags |= GC_FLAG_PINNED;
    note_pinned_block(header);
    note_non_young_pin_root(header);
}

/// Pin the non-young object whose USER pointer is `user_ptr` (#9552).
///
/// The address arithmetic lives here, next to the flag it serves, so callers
/// that hold a `*mut Promise` (or any other user pointer) do not each grow a
/// bare `GcHeader` cast. Malloc-resident and old-arena objects only: the
/// arena is deliberately not consulted (see `pin_object_non_young`).
#[inline]
pub unsafe fn pin_user_ptr_non_young(user_ptr: *mut u8) {
    if user_ptr.is_null() {
        return;
    }
    pin_object_non_young(user_ptr.sub(GC_HEADER_SIZE) as *mut GcHeader);
}

/// Release the pin on the object whose USER pointer is `user_ptr` (#9552).
///
/// # Safety
/// `user_ptr` must be null or the user pointer of a live object.
#[inline]
pub unsafe fn unpin_user_ptr(user_ptr: *mut u8) {
    if user_ptr.is_null() {
        return;
    }
    unpin_object(user_ptr.sub(GC_HEADER_SIZE) as *mut GcHeader);
}

/// # Safety
/// `header` must be the header of a live object.
#[inline]
pub unsafe fn unpin_object(header: *mut GcHeader) {
    if header.is_null() {
        return;
    }
    (*header).gc_flags &= !GC_FLAG_PINNED;
}

/// Is `header` an arena cell that may be young? `Unknown` is what the arena of
/// another agent classifies as from here.
///
/// # Safety
///
/// As [`pin_object`].
#[inline]
pub(super) unsafe fn pin_is_of_young_cell(header: *mut GcHeader) -> bool {
    if (*header).gc_flags & GC_FLAG_ARENA == 0 {
        return false;
    }
    !matches!(
        crate::arena::classify_heap_space(header as usize),
        crate::arena::HeapSpace::Longlived | crate::arena::HeapSpace::Old
    )
}

/// `extern "C"` form of [`pin_object`] taking the **user** pointer, for crates
/// that reach the runtime through FFI declarations rather than a Rust
/// dependency edge (`perry-ui-macos`).
///
/// # Safety
///
/// `user_ptr` must be a live allocation preceded by an 8-byte `GcHeader`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_gc_pin_user_ptr(user_ptr: *mut u8) {
    if user_ptr.is_null() {
        return;
    }
    pin_object(user_ptr.sub(super::types::GC_HEADER_SIZE) as *mut GcHeader);
}

// ---------------------------------------------------------------------------
// A pinned object is a root.
//
// A pin means exactly two things to the collector: the object is not moved
// and it is not swept. It does NOT mean "already marked": the pin's holder is
// an external reference the collector cannot see, so the object is a root and
// is marked and traced like any other — otherwise a child reachable only
// through it (a promise's reaction closure, an object's key list) is freed
// while the pinned parent lives on (the cross-thread promise use-after-free).
//
// The header bit is the authority. What the root scan needs is only where to
// look, and the heap already has a walkable home for every pinnable object:
//
// * arena objects: their block. `ArenaBlock::pinned_summary` says the block
//   may hold one (`arena/pinned.rs`);
// * `gc_malloc` objects: the malloc registry the sweep already walks.
//   `MALLOC_PIN_SUMMARY` bounds how many it holds.
//
// Both summaries are set here, next to the header bit, and nowhere else.
// Leaf objects are not noted: a leaf has no child slot, so its pin keeps it
// live (no sweep) and there is nothing to trace through it. That is what
// keeps the long-lived small-int and ASCII string caches' pins free.
//
// `pin_object_non_young` must stay as light as #7655 made it: it is reached
// from code the feature-stripped `perry-ext-*` links keep, so it must not
// reference the arena (#7650). A tenured arena pin made through it only sets
// `TENURED_PIN_UNPLACED`, a leaf thread-local; the next full root scan walks
// every tenured block once, which sets the block summaries and clears the bit.
// ---------------------------------------------------------------------------

crate::perry_thread_local! {
    /// An upper bound of the pinned, non-leaf headers in this thread's malloc
    /// registry: each pin adds one, and a walk sets it to what it found. The
    /// walk stops once it has found that many.
    static MALLOC_PIN_SUMMARY: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// A non-leaf `Longlived`/`Old` arena object of this thread was pinned
    /// through `pin_object_non_young`, and its block summary is not set yet.
    static TENURED_PIN_UNPLACED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Does a pin of `header` need a summary? A leaf has no child to trace.
///
/// # Safety
///
/// As [`pin_object`].
#[inline]
unsafe fn pin_needs_root_note(header: *mut GcHeader) -> bool {
    super::types::gc_type_rewrite_descriptor_kind((*header).obj_type)
        != super::types::GcRewriteDescriptorKind::Leaf
}

/// A pinned object is kept by the sweep whether or not it was marked, so its
/// block can no longer be reclaimed whole from its marks alone.
///
/// # Safety
/// As [`pin_object`].
#[inline]
unsafe fn note_pinned_block(header: *mut GcHeader) {
    // The cell's page (or run) notes the pin, as the
    // block's summary did; the full collection's pinned-root scan finds every
    // pinned cell there, leaves included, and marks it.
    if (*header).gc_flags & GC_FLAG_ARENA != 0 {
        crate::pheap::note_pinned(header as *mut u8);
    }
}

/// Note `header` (just pinned) in the summary of the space that holds it.
///
/// # Safety
///
/// As [`pin_object`].
#[inline]
unsafe fn note_pin_root(header: *mut GcHeader) {
    if !pin_needs_root_note(header) {
        return;
    }
    if (*header).gc_flags & GC_FLAG_ARENA == 0
        || !crate::arena::note_pinned_arena_header(header as usize)
    {
        MALLOC_PIN_SUMMARY.with(|s| s.set(s.get() + 1));
    }
}

/// [`note_pin_root`] for [`pin_object_non_young`], without the arena: a
/// non-young arena object is tenured, and its block is found by the next full
/// root scan instead of here.
///
/// # Safety
///
/// As [`pin_object_non_young`].
#[inline]
unsafe fn note_non_young_pin_root(header: *mut GcHeader) {
    if !pin_needs_root_note(header) {
        return;
    }
    if (*header).gc_flags & GC_FLAG_ARENA == 0 {
        MALLOC_PIN_SUMMARY.with(|s| s.set(s.get() + 1));
    } else {
        TENURED_PIN_UNPLACED.with(|s| s.set(true));
    }
}

/// The pinned non-leaf headers of this thread, found through the summaries.
/// Clears a summary whose walk found nothing.
pub(super) fn collect_pinned_root_headers(include_tenured: bool) -> Vec<*mut GcHeader> {
    let mut out = Vec::new();
    // A minor does not act on tenured objects, so an unplaced tenured pin
    // waits for the next pass that does.
    let place_tenured = include_tenured && TENURED_PIN_UNPLACED.with(|s| s.replace(false));
    crate::arena::collect_pinned_arena_headers(include_tenured, place_tenured, &mut out);
    let bound = MALLOC_PIN_SUMMARY.with(|s| s.get());
    if bound != 0 {
        let mut found = 0;
        super::malloc::MALLOC_STATE.with(|state| {
            for &header in state.borrow().objects.iter() {
                // SAFETY: every non-null registry entry is a live gc_malloc
                // header until the sweep frees and removes it.
                if !header.is_null()
                    && unsafe {
                        (*header).gc_flags & GC_FLAG_PINNED != 0 && pin_needs_root_note(header)
                    }
                {
                    out.push(header);
                    found += 1;
                    if found == bound {
                        break;
                    }
                }
            }
        });
        MALLOC_PIN_SUMMARY.with(|s| s.set(found));
    }
    out
}

/// Root scanner: every pinned object is a root, visited in each marking pass
/// and fix-up pass. A pinned object never moves, so its own slot rewrite is a
/// no-op, but the rewrite passes fix up the children it holds through it.
pub(crate) fn scan_pinned_object_roots_mut(visitor: &mut super::RuntimeRootVisitor<'_>) {
    #[cfg(test)]
    if pinned_mark_sabotage::skipping_pinned_roots() {
        return;
    }
    for header in collect_pinned_root_headers(!visitor.young_scope()) {
        // SAFETY: a pinned header's user pointer follows its 8-byte header.
        let mut user = unsafe { (header as *mut u8).add(GC_HEADER_SIZE) };
        visitor.visit_raw_mut_ptr_slot(&mut user);
    }
}

/// Does a mark entry treat this pinned header as already marked? Never: a pin
/// is not a mark. Only the test-only sabotage arm (A) restores the old,
/// broken short-circuit, so the tests can prove they fail without the fix.
#[inline(always)]
pub(crate) fn pinned_counts_as_marked(flags: u8) -> bool {
    #[cfg(test)]
    {
        flags & GC_FLAG_PINNED != 0 && pinned_mark_sabotage::treating_pinned_as_marked()
    }
    #[cfg(not(test))]
    {
        let _ = flags;
        false
    }
}

#[cfg(test)]
pub(crate) mod pinned_mark_sabotage {
    use std::cell::Cell;

    thread_local! {
        static PINNED_AS_MARKED: Cell<bool> = const { Cell::new(false) };
        static SKIP_PINNED_ROOTS: Cell<bool> = const { Cell::new(false) };
    }

    pub(crate) fn treating_pinned_as_marked() -> bool {
        PINNED_AS_MARKED.with(|c| c.get())
    }

    pub(crate) fn skipping_pinned_roots() -> bool {
        SKIP_PINNED_ROOTS.with(|c| c.get())
    }

    /// Sabotage arm: (A) `pinned_as_marked` makes every mark entry treat a
    /// pinned header as marked again; (B) `skip_roots` drops the pinned-root
    /// scan. Restores both on drop.
    pub(crate) struct Guard;

    impl Guard {
        pub(crate) fn new(pinned_as_marked: bool, skip_roots: bool) -> Self {
            PINNED_AS_MARKED.with(|c| c.set(pinned_as_marked));
            SKIP_PINNED_ROOTS.with(|c| c.set(skip_roots));
            Guard
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            PINNED_AS_MARKED.with(|c| c.set(false));
            SKIP_PINNED_ROOTS.with(|c| c.set(false));
        }
    }
}
