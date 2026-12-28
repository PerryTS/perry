//! `GC_FLAG_PINNED` custody, and the young-pin latch the copying minor's
//! eligibility preflight is skipped on (#7645).
//!
//! # Why this module exists
//!
//! The copying minor traverses the young object graph **twice**: once in
//! `CopiedMinorEligibility::evaluate`'s preflight, to prove nothing reachable
//! is pinned, and again to copy. On `json_pipeline` the first traversal is
//! ~22% of the hot phase and produces no collection result at all.
//!
//! The preflight walk (`CopyingNurseryPreflight::drain`) answers exactly two
//! questions:
//!
//! 1. Is any transitively reachable `Eden`/`FromSurvivor` object
//!    `GC_FLAG_PINNED`? (`check_ptr_with_reason`)
//! 2. Was a non-arena candidate seen while the malloc registry was
//!    unavailable and non-empty at cycle start?
//!    (`classify_for_preflight`)
//!
//! (2) is already decidable in O(1) from `CopyingPointerSet`'s two fields.
//! (1) is O(live young graph) — but only because it *searches* for a fact that
//! can instead be *recorded at the moment it is created*. That is what this
//! module does: every write of `GC_FLAG_PINNED` goes through [`pin_object`],
//! which arms a process-wide monotone latch when (and only when) the pinned
//! object is in a space the copying minor would relocate.
//!
//! When the latch is clear, no object anywhere carries a young pin, so the
//! walk provably returns `None` and skipping it is observationally equivalent
//! (modulo the layout/malloc-lookup telemetry counters the walk incremented).
//! Note the direction: "no young pinned object exists at all" is *stronger*
//! than the walk's "no young pinned object is reachable", so the substitution
//! is conservative, not merely equal.
//!
//! # The safety argument, and what enforces it
//!
//! Skipping this guard is a use-after-move if it is ever wrong: `move_young`
//! relocates a pinned object exactly as it would any other (it only *preserves*
//! the bit, `copying.rs`), and the raw `usize` in `PENDING_THREAD_RESULTS` has
//! no scanner to rewrite. So the latch's completeness is load-bearing and is
//! enforced three ways, not asserted in prose:
//!
//! * **Statically, at every write site.** `scripts/gc_pin_sites.py` (run in
//!   `lint`) fails on any source line that sets the pinned bit outside
//!   [`pin_object`], and equally on an allowlist entry that no longer matches
//!   anything. It deliberately matches both the named-constant form
//!   (`gc_flags |= GC_FLAG_PINNED`) and the raw-byte form
//!   (`*gc_flags_ptr |= 0x04`), which a `grep GC_FLAG_PINNED` does not find.
//! * **Dynamically, at the moment it would matter.** `move_young` checks the
//!   pinned bit on the flags byte it has already loaded, and aborts if a
//!   *preflight-skipped* cycle is about to relocate a pinned object. That is
//!   the precise instant an incomplete latch becomes memory corruption, and it
//!   costs one `and` plus a never-taken branch.
//! * **In tests.** The copying suite's pinned-fallback tests plant their pins
//!   through [`pin_object`], so deleting the arming below turns them red
//!   rather than leaving them green on an unsound configuration.
//!
//! # Why the latch is monotone
//!
//! A decrementing counter would recover the fast path after a transient pin
//! (a settled `fetch` promise, say) but would add a *second* completeness
//! obligation of the same severity: every unpin site must also be complete, and a spurious or
//! double decrement is silently unsound in exactly the same use-after-move way. Monotone needs
//! one proof. A process that has ever pinned young pays the walk forever, which is
//! the conservative direction.
//!
//! Concretely, the pin sites that arm the latch in production are the
//! Eden-resident ones — `js_promise_new()` promises pinned for native
//! resolution (`perry-stdlib`'s `async_bridge`, i.e. fetch/zlib/ws/bcrypt),
//! `Atomics.waitAsync`, and the AppKit text reads. Programs that use them keep the
//! walk; compute- and JSON-shaped programs skip it.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::types::{GcHeader, GC_FLAG_ARENA, GC_FLAG_PINNED, GC_HEADER_SIZE};

crate::perry_thread_local! {
    static COPYING_WALK_PHASE: Cell<Option<&'static str>> =
        const { Cell::new(None) };
}

/// RAII label for the walk that is about to call into `move_young`.
///
/// The pin-latch abort prints this label next to the garbage header. On #7803/#7990
/// that header is *incoherent* (INTERNED on a Map, a 2 GiB nursery size), so
/// the interesting fact is which walk followed the stale slot. Set around
/// each mark/rewrite walk in `copying.rs`; read by
/// [`pinned_young_move_report`].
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

pub(super) fn copying_walk_phase() -> Option<&'static str> {
    COPYING_WALK_PHASE.with(|c| c.get())
}

/// The native stack-map slot the walker is currently visiting, so the
/// pin-latch abort can name the OWNING FRAME — the compiled function, its
/// statepoint record and the slot address — instead of only the walk phase.
///
/// §35's cut left exactly this gap: `mutable_root_slots/native_stack` says a
/// statepoint live bundle held the stale pointer, and the mutator backtrace
/// lists every candidate frame without saying which one. The walker resolves
/// all of it (`ResolvedRoot` in roots/stack_maps.rs) and then threw it away
/// one call before the latch.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NativeRootSlotContext {
    /// The frame's return address the record was matched on.
    pub(crate) ip: usize,
    /// Start of the compiled function owning the matched record.
    pub(crate) function_address: usize,
    /// The record's base register (29 = FP, 31 = SP on aarch64).
    pub(crate) dwarf_reg: u16,
    /// The record's frame offset from that base.
    pub(crate) offset: i32,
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

/// Best-effort symbol name for an address, via `dladdr` — same approach as
/// `eh_walker.rs`. `PERRY_KEEP_SYMBOLS=1` binaries resolve their own
/// `perry_closure_*` symbols; stripped ones print only the address.
#[cfg(unix)]
fn symbol_near(addr: usize) -> Option<String> {
    let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
    if unsafe { libc::dladdr(addr as *const libc::c_void, &mut info) } == 0
        || info.dli_sname.is_null()
    {
        return None;
    }
    let name = unsafe { std::ffi::CStr::from_ptr(info.dli_sname) };
    Some(name.to_string_lossy().into_owned())
}

#[cfg(not(unix))]
fn symbol_near(_addr: usize) -> Option<String> {
    None
}

/// Has any object in a space the copying minor relocates ever been pinned?
///
/// Monotone: set by [`pin_object`], never cleared outside tests. Cleared only
/// through [`test_reset_young_pin_latch`], which the copying-nursery test
/// isolation guard calls while holding the suite's global lock.
static YOUNG_PIN_EVER: AtomicBool = AtomicBool::new(false);

/// Copying minors that skipped both preflight walks. The live-subject counter
/// for any "the preflight is gone" verdict — a benchmark or gate that reports
/// a win without this being non-zero measured nothing (#7024/#7025).
static PREFLIGHT_SKIPS: AtomicU64 = AtomicU64::new(0);

/// Copying minors that ran the preflight walks.
static PREFLIGHT_WALKS: AtomicU64 = AtomicU64::new(0);

/// Set `GC_FLAG_PINNED` on `header`, arming the young-pin latch if this pin
/// constrains the copying minor.
///
/// **This is the only sanctioned way to set the bit.** See the module docs for
/// what rests on that and what enforces it.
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
    if pin_constrains_copying_minor(header) {
        // Release so a collector on another thread that observes the latch
        // also observes the flag write below it in program order.
        YOUNG_PIN_EVER.store(true, Ordering::Release);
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
/// Making [`pin_object`] conservative instead — arming the latch for any
/// `GC_FLAG_ARENA` object — would also remove the edge, but it would arm on
/// exactly the long-lived pins this variant serves (`format.rs` pins long-lived
/// strings), throwing away the preflight skip #7645 bought.
///
/// # Safety
///
/// As [`pin_object`], **plus** the caller must guarantee `header` is malloc
/// space, `Longlived`, or `Old`. Pinning a young-arena object through here
/// leaves the latch disarmed, and a copying minor will then relocate a pinned
/// object — memory corruption, not a missed optimisation. `debug_assert` catches
/// it in test builds, and the claim is checked for every real call site by
/// `pin_object_non_young_call_sites_are_never_young` in
/// `gc/tests/copying/latch.rs`; **add a case there when you add a caller.**
#[inline]
pub unsafe fn pin_object_non_young(header: *mut GcHeader) {
    if header.is_null() {
        return;
    }
    debug_assert!(
        !pin_constrains_copying_minor(header),
        "pin_object_non_young called on a young-arena object: the young-pin \
         latch stays disarmed and the copying minor will relocate it"
    );
    (*header).gc_flags |= GC_FLAG_PINNED;
    note_pinned_block(header);
    note_non_young_pin_root(header);
}

/// Test accessor for the young-pin predicate, so
/// `pin_object_non_young_call_sites_are_never_young` can assert the invariant
/// its callers rest on without duplicating the classification logic.
#[cfg(test)]
pub(crate) unsafe fn pin_constrains_copying_minor_for_tests(header: *mut GcHeader) -> bool {
    pin_constrains_copying_minor(header)
}

/// Clear `GC_FLAG_PINNED` on `header`. Does **not** disarm the latch — see the
/// module docs on why the latch is monotone.
///
/// # Safety
///
/// As [`pin_object`].
/// Pin the non-young object whose USER pointer is `user_ptr` (#9552).
///
/// The address arithmetic lives here, next to the flag it serves, so callers
/// that hold a `*mut Promise` (or any other user pointer) do not each grow a
/// bare `GcHeader` cast. Malloc-resident and old-arena objects only: the
/// young-pin latch is deliberately not consulted (see `pin_object_non_young`).
#[inline]
pub unsafe fn pin_user_ptr_non_young(user_ptr: *mut u8) {
    if user_ptr.is_null() {
        return;
    }
    pin_object_non_young(user_ptr.sub(GC_HEADER_SIZE) as *mut GcHeader);
}

/// Release the pin on the object whose USER pointer is `user_ptr` (#9552).
#[inline]
pub unsafe fn unpin_user_ptr(user_ptr: *mut u8) {
    if user_ptr.is_null() {
        return;
    }
    unpin_object(user_ptr.sub(GC_HEADER_SIZE) as *mut GcHeader);
}

#[inline]
pub unsafe fn unpin_object(header: *mut GcHeader) {
    if header.is_null() {
        return;
    }
    (*header).gc_flags &= !GC_FLAG_PINNED;
}

/// Would a pin on `header` be able to force `CopiedMinorFallbackReason::
/// PinnedYoung*`?
///
/// `CopyingNurseryPreflight::check_ptr_with_reason` trips only on
/// `CopyingPointerKind::Eden` / `FromSurvivor`, and `CopyingPointerSet::
/// classify_arena` reaches those kinds only for an address whose header sits
/// in `NurseryEden`/`Survivor0`/`Survivor1` of *this thread's* arena. So:
///
/// * A malloc-space object (no `GC_FLAG_ARENA`) is never `Eden`/`FromSurvivor`
///   and is never relocated by a copying minor. It cannot arm the latch —
///   which is what keeps `spawn`'s deliberately malloc-resident cross-thread
///   promise (`thread.rs`) from costing every later cycle a walk.
/// * `Longlived` and `Old` are likewise never relocated by a copying minor,
///   which is why the `SMALL_INT_CACHE` pins (`string/format.rs`, allocated
///   through `js_string_from_bytes_longlived`) are free.
/// * Anything else — the nursery spaces, and `Unknown`, which is what another
///   agent's arena classifies as from here — arms it.
///
/// Spaces never flow backwards (nothing in `Longlived`/`Old` re-enters the
/// nursery), so a decision taken at pin time stays valid for as long as the
/// pin does.
///
/// # Safety
///
/// As [`pin_object`].
#[inline]
unsafe fn pin_constrains_copying_minor(header: *mut GcHeader) -> bool {
    if (*header).gc_flags & GC_FLAG_ARENA == 0 {
        return false;
    }
    !matches!(
        crate::arena::classify_heap_space(header as usize),
        crate::arena::HeapSpace::Longlived | crate::arena::HeapSpace::Old
    )
}

/// Has a young pin ever been created? While this is false the eligibility
/// preflight's pin question is answered.
#[inline]
pub(super) fn young_pin_latch_armed() -> bool {
    YOUNG_PIN_EVER.load(Ordering::Acquire)
}

#[inline]
pub(super) fn note_preflight_skipped() {
    PREFLIGHT_SKIPS.fetch_add(1, Ordering::Relaxed);
}

#[inline]
pub(super) fn note_preflight_walked() {
    PREFLIGHT_WALKS.fetch_add(1, Ordering::Relaxed);
}

/// Copying minors that skipped both eligibility preflight walks.
pub fn copied_minor_preflight_skips() -> u64 {
    PREFLIGHT_SKIPS.load(Ordering::Relaxed)
}

/// Copying minors that ran the eligibility preflight walks.
pub fn copied_minor_preflight_walks() -> u64 {
    PREFLIGHT_WALKS.load(Ordering::Relaxed)
}

/// Clear the latch so a test starts from a known state. Callers must hold the
/// copying-nursery isolation lock; `reset_copying_nursery_runtime_test_state`
/// does.
#[cfg(test)]
pub(crate) fn test_reset_young_pin_latch() {
    YOUNG_PIN_EVER.store(false, Ordering::Release);
}

/// Human-readable name for a `GcHeader::obj_type`.
///
/// `types::gc_type_name` is `#[cfg(perry_diagnostics)]`, and this abort
/// has to print the same text in every build — a fault report that degrades
/// with the feature set is a fault report nobody can compare against.
fn gc_type_label(obj_type: u8) -> &'static str {
    super::types::gc_type_info(obj_type).map_or("unknown", |info| info.name)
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

#[cfg(test)]
mod report_tests {
    use super::*;
    use crate::gc::types::{
        GC_FLAG_ARENA, GC_FLAG_INTERNED, GC_FLAG_MARKED, GC_FLAG_PINNED, GC_FLAG_TENURED,
        GC_TYPE_MAP, GC_TYPE_STRING,
    };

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
    // EXPERIMENT B STEP III: the cell's page (or run) notes the pin, as the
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
