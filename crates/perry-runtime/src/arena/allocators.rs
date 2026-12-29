use super::*;

/// Allocate from the same Eden bump state used by generated code. Accounting
/// is flushed by the existing arena/GC checkpoints; only small allocations
/// may defer it because the large-allocation counter must retain its meaning.
#[inline(always)]
pub fn arena_alloc(size: usize, align: usize) -> *mut u8 {
    #[cfg(test)]
    crate::test_support::bootstrap_test_thread();
    let _ = align;
    paged_raw(size)
}

/// No TLS arena borrow, collector, or reservation is reachable on success.
/// Sampling retains the original runtime path so bytes are charged once and
/// retain their runtime object type rather than being sampled as class births.
#[inline(always)]
#[allow(dead_code)] // the block bump is bypassed
pub(super) fn try_inline_bump(size: usize, align: usize) -> *mut u8 {
    if size >= 16 * 1024 || align > 8 || !super::alloc_sample::runtime_bump_permitted() {
        return std::ptr::null_mut();
    }
    unsafe {
        let state = &mut *crate::arena::hot_inline_state();
        if state.data.is_null() {
            #[cfg(test)]
            crate::test_support::bootstrap_test_thread();
            return std::ptr::null_mut();
        }
        let Some(end) = state
            .offset
            .checked_add(size)
            .and_then(|n| n.checked_add(7))
        else {
            return std::ptr::null_mut();
        };
        let next = end & !7;
        if next > state.size {
            return std::ptr::null_mut();
        }
        let raw = state.data.add(state.offset);
        state.offset = next;
        raw
    }
}

/// R-ASSIST-QUANTUM: a slow-path entry is the open full's quantum trip when
/// the request crossed the inline limit (`limit`, capped at `offset + q` by
/// `allocation_limit`) while it still fits below the block's end: the block
/// has room, so `arena_cell_alloc` would not reach its refill
/// `gc_check_trigger`. A request past the block's end pays there instead.
#[inline]
#[allow(dead_code)] // the block bump is bypassed
pub(super) fn quantum_tripped(offset: usize, size: usize, limit: usize, bump_end: usize) -> bool {
    let next = offset.saturating_add(size).saturating_add(7) & !7;
    limit < bump_end && next > limit && next <= bump_end
}

#[cold]
#[inline(never)]
#[allow(dead_code)] // the block bump is bypassed
fn arena_alloc_slow(size: usize, align: usize) -> *mut u8 {
    #[cfg(test)]
    crate::test_support::bootstrap_test_thread();
    // #7469: both thread-locals come off the one cached hot-TLS base rather
    // than two `_tlv_get_addr` calls. The comment above about "two extra TLS
    // reads cost ~5-10ns" was measuring exactly that toll.
    unsafe {
        let inline_ptr = crate::arena::hot_inline_state();
        let arena_ptr = crate::arena::hot_arena();
        // Sync inline → block before allocating, if the inline
        // state has been initialized. Borrows are deliberately
        // short-lived: `arena_cell_alloc` runs the GC between two
        // disjoint borrows, and the collector mutates BOTH the arena
        // and `INLINE_STATE` (`Arena::resync_inline_to_current`). #7022.
        if !(*inline_ptr).data.is_null() {
            let offset = (*inline_ptr).offset;
            let arena = &mut *arena_ptr;
            let current = arena.current;
            arena.note_allocation(offset.saturating_sub(arena.blocks[current].offset), false);
            super::alloc_sample::note_inline_sync(arena.blocks[current].offset, offset);
            arena.blocks[current].offset = offset;
            if quantum_tripped(
                offset,
                size,
                super::alloc_sample::quantum_trip_limit(
                    (*inline_ptr).data as usize,
                    (*inline_ptr).size,
                ),
                arena.blocks[current].bump_end,
            ) {
                super::alloc_sample::quantum_trip_taken();
                crate::gc::gc_assist_quantum_trip();
            }
        }
        let ptr = crate::arena::arena_cell_alloc(arena_ptr, size, align);
        // Initialize/resync the existing state even for runtime-only callers.
        {
            let (data, offset, bump_end) = {
                let arena = &*arena_ptr;
                let block = &arena.blocks[arena.current];
                (block.data, block.offset, block.bump_end)
            };
            let inline = &mut *inline_ptr;
            inline.data = data;
            inline.offset = offset;
            inline.size = super::inline::allocation_limit(data, offset, bump_end);
        }
        ptr
    }
}

/// [`arena_alloc_gc`] with its **collection point removed**: the request is
/// served by bumping the nursery block that is already open, or the call
/// returns null. It never runs `gc_check_trigger()`, never reserves a fresh
/// block and never births into old-gen.
///
/// ★ The value here is not the handful of instructions saved on the slow
/// branch — it is the *guarantee*. A runtime helper holding raw heap pointers
/// it has not rooted can allocate through this and, on a non-null return,
/// KNOW that nothing moved: the only collection point on the arena path is
/// precisely the one this refuses to reach. That turns "root every operand
/// into the transient handle stack, then re-read every one of them
/// afterwards" into "read them once", for the overwhelmingly common case
/// where a 1 MB block has room.
///
/// On null the caller MUST fall back: root its operands, re-issue through
/// [`arena_alloc_gc`], and re-read the operands from their handles. Nothing
/// has collected at that point either — a null is a refusal, not an event —
/// so the operands are still readable where the caller last saw them.
///
/// Deliberately written out rather than sharing a body with `arena_alloc_gc`:
/// that function is `#[inline(always)]` into every allocation site in the
/// program (including user IR, through the bitcode-link path), and it is not
/// worth risking its codegen to save twenty lines here. The two divergences
/// are both refusals — an oversized request and a non-empty hot free list
/// both return null instead of being served — so this can only ever hand back
/// memory `arena_alloc_gc` would have handed back identically.
#[inline(always)]
pub(crate) fn arena_alloc_gc_no_collect(size: usize, align: usize, obj_type: u8) -> *mut u8 {
    #[cfg(test)]
    crate::test_support::bootstrap_test_thread();
    #[cfg(test)]
    if crate::gc::collect_at_birth_armed() {
        return std::ptr::null_mut();
    }
    let total = gc_padded_total_size(size, align);
    super::alloc_sample::note(total, obj_type);
    if crate::gc::is_large_object_total_size_for_type(total, obj_type) {
        return std::ptr::null_mut();
    }
    let finalize = hook_kind(obj_type);
    // Null only where a collection may be owed first.
    let raw = if total <= crate::pheap::MAX_SMALL_BYTES {
        small_no_collect(crate::pheap::class_of(total), finalize)
    } else if no_collect_declines() {
        std::ptr::null_mut()
    } else {
        crate::pheap::alloc_large(total, false, finalize)
    };
    if raw.is_null() {
        return raw;
    }
    unsafe { init_young_header(raw, total, obj_type) }
}

/// [`arena_alloc`] minus its collection point: serve the request from the
/// block that is already open, or return null.
///
/// The inline-state sync/resync mirrors `arena_alloc`'s, so a successful
/// allocation is indistinguishable from one taken through it. A refusal
/// leaves every offset exactly where it was, so the caller's fallback through
/// `arena_alloc` behaves as if this had never been called.
#[inline(always)]
#[allow(dead_code)] // the block bump is bypassed
fn arena_alloc_no_collect(size: usize, align: usize) -> *mut u8 {
    let raw = try_inline_bump(size, align);
    if !raw.is_null() {
        return raw;
    }
    arena_alloc_no_collect_slow(size, align)
}

// Keep block synchronization and the non-inline current-block attempt out
// of every no-collection caller's hot nursery bump. This retains the same
// allocation contract, accounting and sampling behavior on a refusal.
#[cold]
#[inline(never)]
#[allow(dead_code)] // the block bump is bypassed
fn arena_alloc_no_collect_slow(size: usize, align: usize) -> *mut u8 {
    unsafe {
        let inline_ptr = crate::arena::hot_inline_state();
        let arena_ptr = crate::arena::hot_arena();
        if !(*inline_ptr).data.is_null() {
            let offset = (*inline_ptr).offset;
            let arena = &mut *arena_ptr;
            let current = arena.current;
            arena.note_allocation(offset.saturating_sub(arena.blocks[current].offset), false);
            super::alloc_sample::note_inline_sync(arena.blocks[current].offset, offset);
            arena.blocks[current].offset = offset;
        }
        let Some(ptr) = crate::arena::arena_cell_try_alloc_current(arena_ptr, size, align) else {
            return std::ptr::null_mut();
        };
        {
            let (data, offset, bump_end) = {
                let arena = &*arena_ptr;
                let block = &arena.blocks[arena.current];
                (block.data, block.offset, block.bump_end)
            };
            let inline = &mut *inline_ptr;
            inline.data = data;
            inline.offset = offset;
            inline.size = super::inline::allocation_limit(data, offset, bump_end);
        }
        ptr
    }
}

/// Allocate from the longlived arena (issue #179). Unlike `arena_alloc`,
/// this never touches the inline allocator state — the longlived arena
/// is reserved for explicit-call allocations from cache builders
/// (`js_string_from_bytes_longlived`, `js_array_alloc_with_length_longlived`),
/// not hot-path `new ClassName()` bump allocations.
pub fn arena_alloc_longlived(size: usize, align: usize) -> *mut u8 {
    // The longlived generation folds into old.
    let _ = align;
    crate::pheap::alloc_old((size + 7) & !7, false)
}

/// Allocate a GcHeader-prefixed object from the longlived arena (issue #179).
/// Same header layout as `arena_alloc_gc` so every walker, tracer, and
/// NaN-boxed-pointer resolver works unchanged — these objects are simply
/// not subject to block reset, so their backing storage is stable for the
/// lifetime of the thread.
///
/// No free-list reuse: longlived objects are never swept individually
/// (the cache's root scanner keeps them marked), so there's nothing to
/// re-add to the free list.
pub fn arena_alloc_gc_longlived(size: usize, align: usize, obj_type: u8) -> *mut u8 {
    super::alloc_sample::note(gc_padded_total_size(size, align), obj_type);
    paged_old_birth(size, align, obj_type)
}

/// Allocate from the old-generation arena (gen-GC Phase B).
/// Reserved for objects PROMOTED
/// from the nursery (= the general `ARENA`) by Phase C's minor GC.
/// No caller in Phase B — the promotion path lands in Phase C.
/// Same layout as `arena_alloc_gc` so every walker/tracer/sweep
/// already covers it via the `arena_walk_*` family extensions
/// below.
///
/// Routes through a non-inline allocator path (no `INLINE_STATE`
/// touch) so codegen's hot bump-pointer loop on `new ClassName()`
/// stays exclusively pinned to the nursery.
pub fn arena_alloc_old(size: usize, align: usize) -> *mut u8 {
    let _ = align;
    crate::pheap::alloc_old((size + 7) & !7, false)
}

pub(crate) fn arena_alloc_old_excluding_pages(
    size: usize,
    align: usize,
    excluded_pages: &crate::fast_hash::PtrHashSet<usize>,
) -> *mut u8 {
    OLD_ARENA.with(|a| unsafe {
        let arena = &mut *a.get();
        arena.alloc_excluding_pages(size, align, excluded_pages)
    })
}

/// GcHeader-prefixed counterpart of `arena_alloc_old`. See
/// `arena_alloc_gc_longlived` for the same shape on the longlived
/// arena — only the backing region differs.
///
/// #7624: page registration is DEFERRED here (`defer_old_object_page_registration`
/// rather than `register_old_object_pages`). This is the per-object old-gen
/// birth path — since #7613's promote-on-first-copy it carries every promotion
/// a copying minor makes, ~113 MB per json_pipeline run — and eager
/// registration costs two `RefCell` borrows, two `Vec` allocations, and a
/// linear dedup scan that grows as the page fills. See the flush discipline in
/// `arena/page_meta/`.
///
/// Every old-generation birth is `GC_FLAG_TENURED` (Old => TENURED): the
/// barrier's parent gate (`gc::parent_flags_may_need_remembering`, mirrored by
/// codegen) reads an untenured arena header as young and remembers nothing
/// for it, so an untenured old parent would lose its young children at the
/// next minor whenever its page happened not to be dirty already.
pub fn arena_alloc_gc_old(size: usize, align: usize, obj_type: u8) -> *mut u8 {
    paged_old_birth(size, align, obj_type)
}

/// [`arena_alloc_gc_old`] for the copying minor's promotion of a live young
/// object: the deferred page registration also carries the object's live
/// (and pinned) page accounting, so the flush applies both per page run
/// instead of the move paying a page lookup of its own per object.
#[inline]
pub(crate) fn arena_alloc_gc_promoted(
    size: usize,
    align: usize,
    obj_type: u8,
    pinned: bool,
) -> *mut u8 {
    #[cfg(feature = "external-gc")]
    assert!(
        !crate::gc::host_active(),
        "standalone arena operation under external GC"
    );
    // MINORPAUSE1 R3: a promotion bumps through the minor's promotion extent
    // (whole listed holes) instead of taking a hole per object.
    arena_alloc_gc_old_registered(
        size,
        align,
        obj_type,
        crate::gc::old_free_take_promoted,
        |header, total| defer_promoted_old_object_page_registration(header, total, pinned),
    )
}

#[inline(always)]
#[allow(dead_code)] // the block bump is bypassed
fn arena_alloc_gc_old_registered(
    size: usize,
    align: usize,
    obj_type: u8,
    take_hole: impl FnOnce(usize) -> Option<usize>,
    register: impl FnOnce(usize, usize),
) -> *mut u8 {
    use crate::gc::{GC_FLAG_ARENA, GC_FLAG_TENURED, GC_HEADER_SIZE, GcHeader};

    // Same alignment-preservation rationale as `arena_alloc_gc`.
    let pad = align.max(8);
    let total = (GC_HEADER_SIZE + size + pad - 1) & !(pad - 1);
    // #7437: reuse a swept same-size hole before bumping — otherwise a
    // block with any live object never yields its dead bytes back and old
    // capacity only ever grows. Exact fit keeps `GcHeader::size` equal to
    // what per-object promotion accounting records for this allocation.
    if let Some(user_ptr) = take_hole(total) {
        OLD_ARENA.with(|a| unsafe { (&mut *a.get()).note_allocation(total, total >= 16 * 1024) });
        let raw = (user_ptr - GC_HEADER_SIZE) as *mut u8;
        unsafe {
            let header = raw as *mut GcHeader;
            (*header).obj_type = obj_type;
            (*header).gc_flags =
                GC_FLAG_ARENA | GC_FLAG_TENURED | crate::gc::gc_birth_extra_flags();
            (*header)._reserved = 0;
            (*header).size = crate::gc::gc_header_size_word(total);
            crate::gc::gc_note_cycle_birth(header);
        }
        record_arena_object_start(raw as usize, obj_type);
        register(raw as usize, total);
        return user_ptr as *mut u8;
    }
    let raw = arena_alloc_old(total, align);

    unsafe {
        let header = raw as *mut GcHeader;
        (*header).obj_type = obj_type;
        (*header).gc_flags = GC_FLAG_ARENA | GC_FLAG_TENURED | crate::gc::gc_birth_extra_flags();
        (*header)._reserved = 0;
        (*header).size = crate::gc::gc_header_size_word(total);
        crate::gc::gc_note_cycle_birth(header);
    }
    record_arena_object_start(raw as usize, obj_type);
    register(raw as usize, total);

    unsafe { raw.add(GC_HEADER_SIZE) }
}

/// O1 collecting-holder class: old from birth, never selected for relocation.
/// A full trace reclaims it through the same ordinary object sweeper.
pub(crate) fn arena_alloc_gc_collecting_holder(size: usize, align: usize, obj_type: u8) -> *mut u8 {
    // Old from birth and legal during a collection (`pheap::alloc_old`).
    paged_old_birth(size, align, obj_type)
}

/// A runtime-metadata birth with no ECMAScript creation realm: a canonical
/// key list (shared by every realm that builds the layout) or a shared RegExp
/// matcher data cell. A host receives the kind with
/// [`crate::gc::HOST_BIRTH_NO_REALM`] and records no realm, so a layout a
/// later document reuses never keeps the document that first built it alive.
/// Off host this is the ordinary birth (`tenured`: old from birth).
pub(crate) fn arena_alloc_gc_realmless(
    size: usize,
    align: usize,
    obj_type: u8,
    tenured: bool,
) -> *mut u8 {
    #[cfg(feature = "external-gc")]
    if let Some(payload) =
        crate::gc::host_allocate(size, align, obj_type | crate::gc::HOST_BIRTH_NO_REALM)
    {
        return payload;
    }
    if tenured {
        arena_alloc_gc_old_born_tenured(size, align, obj_type)
    } else {
        arena_alloc_gc(size, align, obj_type)
    }
}

/// The old-gen + born-tenured shape `arena_alloc_gc` hands a LARGE object, for
/// a caller that wants it on size-independent grounds.
///
/// #7539's `LazyArrayHeader` is the caller. At ~88 bytes it would be nursery-resident and
/// movable, so it asks for this shape explicitly; every caller outside `json_tape` relies
/// on the resulting header address being stable across allocations.
pub(crate) fn arena_alloc_gc_old_born_tenured(size: usize, align: usize, obj_type: u8) -> *mut u8 {
    super::alloc_sample::note(gc_padded_total_size(size, align), obj_type);
    arena_alloc_gc_old(size, align, obj_type)
}

/// #7624: registration stays EAGER here, unlike `arena_alloc_gc_old`. This is
/// old-page defrag's relocation allocator (`gc/oldgen.rs`'s
/// `evacuate_selected_old_pages_collecting`), which runs from INSIDE
/// `old_arena_walk_objects_on_pages`' callback — i.e. downstream of that
/// reader's own flush. Deferring would be sound (the walk snapshots its header
/// list before invoking the callback, and the flush discipline covers the
/// rest), but it buys nothing: defrag is a rare, per-cycle pass whose
/// per-object cost is dominated by the `copy_nonoverlapping` beside it, and
/// keeping it eager keeps the deferral's proof obligation to the one path that
/// measurably needs it.
pub(crate) fn arena_alloc_gc_old_excluding_pages(
    size: usize,
    align: usize,
    obj_type: u8,
    excluded_pages: &crate::fast_hash::PtrHashSet<usize>,
) -> *mut u8 {
    #[cfg(feature = "external-gc")]
    assert!(
        !crate::gc::host_active(),
        "standalone arena operation under external GC"
    );
    use crate::gc::{GC_FLAG_ARENA, GC_FLAG_TENURED, GC_HEADER_SIZE, GcHeader};

    let pad = align.max(8);
    let total = (GC_HEADER_SIZE + size + pad - 1) & !(pad - 1);
    // #7437: same hole reuse as `arena_alloc_gc_old`, but never into a page
    // this defrag pass is evacuating.
    if let Some(user_ptr) = crate::gc::old_free_take(total, Some(excluded_pages)) {
        OLD_ARENA.with(|a| unsafe { (&mut *a.get()).note_allocation(total, total >= 16 * 1024) });
        let raw = (user_ptr - GC_HEADER_SIZE) as *mut u8;
        unsafe {
            let header = raw as *mut GcHeader;
            (*header).obj_type = obj_type;
            (*header).gc_flags =
                GC_FLAG_ARENA | GC_FLAG_TENURED | crate::gc::gc_birth_extra_flags();
            (*header)._reserved = 0;
            (*header).size = crate::gc::gc_header_size_word(total);
            crate::gc::gc_note_cycle_birth(header);
        }
        record_arena_object_start(raw as usize, obj_type);
        register_old_object_pages(raw as usize, total);
        return user_ptr as *mut u8;
    }
    let raw = arena_alloc_old_excluding_pages(total, align, excluded_pages);

    unsafe {
        let header = raw as *mut GcHeader;
        (*header).obj_type = obj_type;
        (*header).gc_flags = GC_FLAG_ARENA | GC_FLAG_TENURED | crate::gc::gc_birth_extra_flags();
        (*header)._reserved = 0;
        (*header).size = crate::gc::gc_header_size_word(total);
        crate::gc::gc_note_cycle_birth(header);
    }
    record_arena_object_start(raw as usize, obj_type);
    register_old_object_pages(raw as usize, total);

    unsafe { raw.add(GC_HEADER_SIZE) }
}

/// LIFE I2 A: a no-collection attempt noted an object it then refused.
#[cfg(perry_gc_instruments)]
#[cold]
#[inline(never)]
fn life_refused(total: usize, obj_type: u8) {
    if super::alloc_life::on() {
        super::alloc_life::refused(total, obj_type);
    }
}

/// LIFE I2 A: a fresh old-generation or holder birth at `user`.
#[cfg(perry_gc_instruments)]
#[cold]
#[inline(never)]
fn life_old_birth(user: *mut u8, total: usize, obj_type: u8) {
    if super::alloc_life::on() && !user.is_null() {
        super::alloc_life::old_birth(user as usize - crate::gc::GC_HEADER_SIZE, total, obj_type);
    }
}

#[inline(always)]
fn gc_padded_total_size(size: usize, align: usize) -> usize {
    let pad = align.max(8);
    (crate::gc::GC_HEADER_SIZE + size + pad - 1) & !(pad - 1)
}

pub(crate) fn inactive_survivor_index() -> usize {
    ACTIVE_SURVIVOR.with(|active| 1 - active.get())
}

pub(crate) fn with_survivor_arena_mut<R>(idx: usize, f: impl FnOnce(&mut Arena) -> R) -> R {
    match idx {
        0 => SURVIVOR_ARENA_0.with(|a| unsafe { f(&mut *a.get()) }),
        1 => SURVIVOR_ARENA_1.with(|a| unsafe { f(&mut *a.get()) }),
        _ => unreachable!("invalid survivor arena index"),
    }
}

/// Raw-pointer counterpart of [`with_survivor_arena_mut`] for callers that must
/// not hold an `&mut Arena` across a GC trigger (#7022).
pub(crate) fn with_survivor_arena_cell<R>(idx: usize, f: impl FnOnce(*mut Arena) -> R) -> R {
    match idx {
        0 => SURVIVOR_ARENA_0.with(|a| f(a.get())),
        1 => SURVIVOR_ARENA_1.with(|a| f(a.get())),
        _ => unreachable!("invalid survivor arena index"),
    }
}

pub(crate) fn with_survivor_arena<R>(idx: usize, f: impl FnOnce(&Arena) -> R) -> R {
    match idx {
        0 => SURVIVOR_ARENA_0.with(|a| unsafe { f(&*a.get()) }),
        1 => SURVIVOR_ARENA_1.with(|a| unsafe { f(&*a.get()) }),
        _ => unreachable!("invalid survivor arena index"),
    }
}

/// Allocate into the inactive survivor semispace. The copying minor GC
/// resets this space before use and flips it active after from-space reset.
pub(crate) fn arena_alloc_gc_survivor(size: usize, align: usize, obj_type: u8) -> *mut u8 {
    #[cfg(feature = "external-gc")]
    assert!(
        !crate::gc::host_active(),
        "standalone arena operation under external GC"
    );
    use crate::gc::{GC_FLAG_ARENA, GC_HEADER_SIZE, GcHeader};

    let total = gc_padded_total_size(size, align);
    let idx = inactive_survivor_index();
    let raw = with_survivor_arena_cell(idx, |cell| unsafe {
        crate::arena::arena_cell_alloc(cell, total, align)
    });

    unsafe {
        let header = raw as *mut GcHeader;
        (*header).obj_type = obj_type;
        (*header).gc_flags = GC_FLAG_ARENA | crate::gc::gc_birth_extra_flags();
        (*header)._reserved = 0;
        (*header).size = total as u32;
        crate::gc::gc_note_cycle_birth(header);
    }
    record_arena_object_start(raw as usize, obj_type);

    unsafe { raw.add(GC_HEADER_SIZE) }
}

/// A large young birth with no collection point, for a caller holding raw
/// addresses (array growth from a young source). Null when the type is not
/// admitted or the backing would need a collection; the caller then takes its
/// rooted path. The young pressure is armed for the next precise poll.
pub(crate) fn arena_alloc_gc_large_young_no_collect(
    size: usize,
    align: usize,
    obj_type: u8,
) -> *mut u8 {
    let total = gc_padded_total_size(size, align);
    if !crate::gc::is_large_object_total_size_for_type(total, obj_type)
        || !crate::gc::young_large_storage_admits(obj_type)
    {
        return std::ptr::null_mut();
    }
    super::alloc_sample::note(total, obj_type);
    if no_collect_declines() {
        return std::ptr::null_mut();
    }
    let raw = paged_young(total, hook_kind(obj_type));
    unsafe { init_young_header(raw, total, obj_type) }
}

/// Allocate from arena with a GcHeader prepended.
/// Returns pointer to usable memory AFTER the GcHeader.
/// The object is NOT added to any tracking list — arena objects are discovered
/// by walking arena blocks linearly.
///
/// `#[inline(always)]` so the bitcode-link path can fully inline
/// this into user IR — the bump-pointer pattern is small enough
/// (~10 instructions on the fast path) that inlining is a clear win
/// and the slow path (free-list walk + new arena block) is gated
/// behind a cold branch.
#[inline(always)]
pub fn arena_alloc_gc(size: usize, align: usize, obj_type: u8) -> *mut u8 {
    #[cfg(test)]
    crate::test_support::bootstrap_test_thread();
    #[cfg(test)]
    crate::gc::birth_point(obj_type);
    let total = gc_padded_total_size(size, align);
    super::alloc_sample::note(total, obj_type);
    if total <= crate::pheap::MAX_SMALL_BYTES {
        let raw = small_collecting(crate::pheap::class_of(total), hook_kind(obj_type));
        return unsafe { init_young_header(raw, total, obj_type) };
    }
    arena_alloc_gc_slow(size, align, obj_type, total)
}

/// [`arena_alloc_gc`] for an ordinary object of `slots` slots whose idle
/// `GcHeader` image (`PerryLayoutDesc.gc_header_word`: type, arena flag, total
/// size) is already known. The size comes from the slot count the caller also
/// fills by; the image is read through the pointer on the fast arm only, so the
/// large and slow arms pay nothing for it.
///
/// `origin` is the JS caller's frame when the entry passed one: only the slow
/// arm, the one that can collect, offers it (`gc::roots::walk_origin`), so the
/// bump path stays as it was.
///
/// # Safety
/// `word` points at the descriptor's header image.
#[inline(always)]
pub(crate) unsafe fn arena_alloc_gc_object_word_offering(
    word: *const u64,
    slots: u32,
    origin: Option<crate::gc::WalkOrigin>,
) -> *mut u8 {
    use crate::gc::GC_TYPE_OBJECT;
    #[cfg(test)]
    crate::gc::birth_point(GC_TYPE_OBJECT);
    let size = crate::object::header::meta_form_alloc_bytes(slots as usize);
    let total = gc_padded_total_size(size, 8);
    debug_assert_eq!(total, (*word >> 32) as usize);
    super::alloc_sample::note(total, GC_TYPE_OBJECT);
    if total <= crate::pheap::MAX_SMALL_BYTES {
        #[cfg(test)]
        crate::test_support::bootstrap_test_thread();
        let raw = small_collecting(crate::pheap::class_of(total), hook_kind(GC_TYPE_OBJECT));
        // Read only here: the large arm never needs the image.
        return init_young_header_word(raw, *word, GC_TYPE_OBJECT);
    }
    match origin {
        Some(origin) => arena_alloc_gc_slow_offering(size, total, origin),
        None => arena_alloc_gc_slow(size, 8, GC_TYPE_OBJECT, total),
    }
}

/// The bump arm of [`arena_alloc_gc_object_word_offering`] alone: a young
/// `GC_TYPE_OBJECT` cell born on the idle header image `image` (its size word
/// is the padded total), or null where that arm refuses (a host collector, a
/// large size, pending free-list reuse, no open nursery block or no room in
/// it, sampling, black births). It never collects, so a caller may hold raw
/// pointers across it and take its own complete path on null.
///
/// # Safety
/// `image` is a `GC_TYPE_OBJECT` header image whose size word is
/// `gc_padded_total_size` of the cell the caller fills completely before its
/// next collection point.
#[inline(always)]
pub(crate) unsafe fn try_bump_young_object(image: u64) -> *mut u8 {
    use crate::gc::GC_TYPE_OBJECT;
    #[cfg(test)]
    if crate::gc::collect_at_birth_armed() {
        return std::ptr::null_mut();
    }
    let total = (image >> 32) as usize;
    if total > crate::pheap::MAX_SMALL_BYTES {
        return std::ptr::null_mut();
    }
    let raw = small_no_collect(crate::pheap::class_of(total), hook_kind(GC_TYPE_OBJECT));
    if raw.is_null() {
        return raw;
    }
    init_young_header_word(raw, image, GC_TYPE_OBJECT)
}

#[cold]
#[inline(never)]
unsafe fn arena_alloc_gc_slow_offering(
    size: usize,
    total: usize,
    origin: crate::gc::WalkOrigin,
) -> *mut u8 {
    let _offer = crate::gc::EntryWalkOrigin::enter(&origin);
    arena_alloc_gc_slow(size, 8, crate::gc::GC_TYPE_OBJECT, total)
}

#[cfg(test)]
thread_local! {
    /// Sabotage for the R-LARGE-BIRTH-LIVE fixture: a young-large extent born
    /// while a cycle marks loses its birth colour.
    pub(crate) static YOUNG_LARGE_BIRTH_COLOUR_SABOTAGED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// The current live birth color is read at the allocation, never cached
/// across a poll. Black births still seed the existing marking worklist,
/// and kinds requiring exact starts still update the R2 region bitmap.
#[inline(always)]
unsafe fn init_young_header(raw: *mut u8, total: usize, obj_type: u8) -> *mut u8 {
    use crate::gc::{GC_FLAG_ARENA, GC_HEADER_SIZE, GcHeader};
    let header = raw as *mut GcHeader;
    // GcHeader is exactly eight initialized bytes with no padding. Write its
    // native image as one aligned word, as generated class births do; an
    // aggregate write otherwise lowers to four separate stores on x86-64.
    let birth_flags = crate::gc::gc_birth_extra_flags();
    let image = std::mem::transmute::<GcHeader, u64>(GcHeader {
        obj_type,
        gc_flags: GC_FLAG_ARENA | birth_flags,
        _reserved: 0,
        size: total as u32,
    });
    // GC_STORE_AUDIT(POINTER_FREE): init_gc_header writes exactly8 bytes of GcHeader (type, flags, reserved, scalar size) as u64; immediately calls gc_note_cycle_birth then record_arena_object_start.
    raw.cast::<u64>().write(image);
    crate::gc::gc_note_cycle_birth_of(header, birth_flags);
    record_arena_object_start(raw as usize, obj_type);
    #[cfg(perry_gc_instruments)]
    super::alloc_sample::placed(raw, total, obj_type);
    raw.add(GC_HEADER_SIZE)
}

/// [`init_young_header`] from an idle image (`PerryLayoutDesc.gc_header_word`):
/// the live birth colour is ORed into the flags byte here, at the allocation.
#[inline(always)]
unsafe fn init_young_header_word(raw: *mut u8, idle_image: u64, obj_type: u8) -> *mut u8 {
    use crate::gc::{GC_HEADER_SIZE, GcHeader};
    let header = raw as *mut GcHeader;
    let birth_flags = crate::gc::gc_birth_extra_flags();
    let image = idle_image | (u64::from(birth_flags) << 8);
    // GC_STORE_AUDIT(POINTER_FREE): the same eight-byte GcHeader image as `init_young_header`.
    raw.cast::<u64>().write(image);
    crate::gc::gc_note_cycle_birth_of(header, birth_flags);
    record_arena_object_start(raw as usize, obj_type);
    #[cfg(perry_gc_instruments)]
    super::alloc_sample::placed(raw, (*header).size as usize, obj_type);
    raw.add(GC_HEADER_SIZE)
}

#[cold]
#[inline(never)]
fn arena_alloc_gc_slow(size: usize, align: usize, obj_type: u8, total: usize) -> *mut u8 {
    #[cfg(test)]
    crate::test_support::bootstrap_test_thread();
    // Size chooses storage independently of age, as before: a large object of
    // a kind the young large space does not admit is old from birth.
    if crate::gc::is_large_object_total_size_for_type(total, obj_type)
        && !crate::gc::json_wide_birth_permits(total, obj_type)
        && !crate::gc::young_large_storage_admits(obj_type)
    {
        return arena_alloc_gc_old(size, align, obj_type);
    }
    // A large birth is an allocation point of its own (as `young_large` was).
    refill_trigger();
    let raw = paged_young(total, hook_kind(obj_type));
    unsafe { init_young_header(raw, total, obj_type) }
}

/// Allocate an object of known size from the arena
/// Returns a properly aligned pointer
#[unsafe(no_mangle)]
pub extern "C" fn js_arena_alloc(size: u32) -> *mut u8 {
    arena_alloc(size as usize, 8)
}

// ===== Every arena cell is a page-heap cell (`crate::pheap`) =====

/// Does a dead object of this kind owe per-object work (a finalize hook)?
/// Such kinds live on FINALIZE pages (`pheap::state_of`).
#[inline(always)]
fn hook_kind(obj_type: u8) -> bool {
    crate::gc::GC_TYPE_PER_OBJECT_SWEEP_BITS[(obj_type >> 3) as usize] >> (obj_type & 7) & 1 != 0
}

/// THE ALLOCATION-POINT TRIGGER. A collecting entry
/// whose state needs a refill (and every large birth) asks main's trigger
/// ladder first (`gc::gc_check_trigger`), as the block allocator did when a
/// block was full. The ladder reads the page heap (`old_gen_in_use_bytes`).
#[inline(always)]
pub(super) fn small_collecting(class: u8, finalize: bool) -> *mut u8 {
    if crate::pheap::needs_page(class, finalize) {
        #[cfg(test)]
        if super::sabotage::skipping(super::sabotage::PAGE_TRIGGER) {
            return crate::pheap::alloc_small(class, finalize);
        }
        refill_trigger();
    }
    crate::pheap::alloc_small(class, finalize)
}

/// THE BIRTH THAT CANNOT COLLECT: served from the open run. New memory it
/// takes only while the trigger's published "nothing is due" holds; else it
/// declines (null) and the caller's collecting path asks the ladder
/// ([`small_collecting`]). A program loop whose only births come through here
/// (`new WeakMap()`, `new RegExp(s)`) would otherwise never collect.
#[inline(always)]
fn small_no_collect(class: u8, finalize: bool) -> *mut u8 {
    if crate::pheap::needs_page(class, finalize) && no_collect_declines() {
        return std::ptr::null_mut();
    }
    crate::pheap::try_alloc_small(class, finalize)
}

/// Must a birth that cannot collect leave new memory to one that can?
#[cold]
#[inline(never)]
fn no_collect_declines() -> bool {
    #[cfg(test)]
    if super::sabotage::skipping(super::sabotage::NO_COLLECT_DECLINES) {
        return false;
    }
    crate::pheap::young_due() || !crate::gc::birth_trigger_quiet()
}

/// A young birth that never declines new memory and never collects: it leaves
/// the trigger owed to the next collecting birth. For a caller that has asked
/// the trigger itself, or that may not collect and has no collecting path.
/// Null only for a large cell of a type without young large storage.
pub(crate) fn arena_alloc_gc_young_owing(size: usize, align: usize, obj_type: u8) -> *mut u8 {
    let total = gc_padded_total_size(size, align);
    if crate::gc::is_large_object_total_size_for_type(total, obj_type)
        && !crate::gc::young_large_storage_admits(obj_type)
    {
        return std::ptr::null_mut();
    }
    super::alloc_sample::note(total, obj_type);
    let finalize = hook_kind(obj_type);
    let raw = if total <= crate::pheap::MAX_SMALL_BYTES {
        let class = crate::pheap::class_of(total);
        if crate::pheap::needs_refill(class, finalize) {
            crate::pheap::owe_trigger();
        }
        crate::pheap::alloc_small(class, finalize)
    } else {
        crate::pheap::owe_trigger();
        crate::pheap::alloc_large(total, false, finalize)
    };
    unsafe { init_young_header(raw, total, obj_type) }
}

#[cold]
#[inline(never)]
fn refill_trigger() {
    crate::pheap::trigger_asked();
    crate::gc::gc_check_trigger();
}

/// A young cell of `total` bytes (header included, a multiple of 8),
/// uninitialised: its header address. Never collects.
#[inline(always)]
fn paged_young(total: usize, finalize: bool) -> *mut u8 {
    if total <= crate::pheap::MAX_SMALL_BYTES {
        crate::pheap::alloc_small(crate::pheap::class_of(total), finalize)
    } else {
        crate::pheap::alloc_large(total, false, finalize)
    }
}

/// A young cell of `size` bytes whose header the caller writes (generated
/// births through the shared state, `arena_alloc`).
#[inline(always)]
pub(super) fn paged_raw(size: usize) -> *mut u8 {
    paged_young((size + 7) & !7, false)
}

/// A cell that is old from birth, with its header (`ARENA | TENURED`): the
/// payload address.
fn paged_old_birth(size: usize, align: usize, obj_type: u8) -> *mut u8 {
    use crate::gc::{GC_FLAG_ARENA, GC_FLAG_TENURED, GC_HEADER_SIZE, GcHeader};
    #[cfg(test)]
    crate::test_support::bootstrap_test_thread();
    let total = gc_padded_total_size(size, align);
    let raw = crate::pheap::alloc_old(total, hook_kind(obj_type));
    unsafe {
        let header = raw as *mut GcHeader;
        (*header).obj_type = obj_type;
        (*header).gc_flags = GC_FLAG_ARENA | GC_FLAG_TENURED | crate::gc::gc_birth_extra_flags();
        (*header)._reserved = 0;
        (*header).size = crate::gc::gc_header_size_word(total);
        crate::gc::gc_note_cycle_birth(header);
        record_arena_object_start(raw as usize, obj_type);
        raw.add(GC_HEADER_SIZE)
    }
}
