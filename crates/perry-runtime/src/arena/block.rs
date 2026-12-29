use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Usable bytes of one block: one aligned region (2 MiB Linux, 1 MiB
/// elsewhere) less its in-band metadata (`region::META`).
pub(crate) const BLOCK_SIZE: usize = super::region::ALIGN - super::region::META;

/// The bump bound of a block of `size` usable bytes: the block itself, or
/// for an oversized extent its first region. Every header must lie in the
/// first region of its extent, where its in-band mark bitmap is
/// (`MarkBits::of`); a bump that ends by this bound starts nothing past it.
/// The one cell an oversized extent exists for is placed whole at offset 0
/// (`ArenaBlock::alloc`'s refusal branch), so it needs no larger bound.
#[inline]
pub(crate) const fn bump_end_for(size: usize) -> usize {
    if size < BLOCK_SIZE { size } else { BLOCK_SIZE }
}
pub(crate) const FRESH_GENERAL_BLOCK_MIN_USED_BYTES: usize = 256 * 1024;

/// Create a block of at least the given size (for oversized allocations)
#[inline]
fn block_size_for(min_size: usize) -> usize {
    if min_size <= BLOCK_SIZE {
        BLOCK_SIZE
    } else {
        // Whole regions, the in-band metadata included.
        use super::region::{ALIGN, META};
        (min_size + META).div_ceil(ALIGN) * ALIGN - META
    }
}

/// One raw block allocation. NEVER collects, so it is safe under an `&mut
/// Arena` borrow. `injectable` marks the single call site a test is allowed to
/// force a failure at (see [`force_next_block_alloc_failure`]) — the collection
/// that `reserve_arena_block` then runs allocates blocks of its own through the
/// non-injectable path, so the injected refusal cannot be consumed by the wrong
/// allocation.
// ---------------------------------------------------------------------------
// #7438: recycled-block pool.
//
// Block dealloc/realloc round-trips through the process allocator were the
// dominant term of tree.ts's scavenge-on peak RSS: every promoted-then-dropped
// cohort released its old-gen blocks and the next cohort's promotions landed
// in FRESH allocator segments, so the union of ever-dirtied pages grew with
// cumulative promotion volume (~230 MB resident for a ~35 MB live set) while
// a cap matrix showed the young-cap dial barely moves RSS at all (64/32/16 MB
// caps → 235/221/226 MB). Recycling released blocks bounds ever-dirtied pages
// at the CONCURRENT high-water instead.
//
// Blocks get one complete mutator interval to demonstrate reuse. Complete
// interior pages of blocks still pooled are then returned to the OS; contents
// are undefined on reuse, which every consumer tolerates
// (blocks are bump-filled from offset 0 and re-registered by the arena that
// adopts them). The pool is capped; overflow falls through to real dealloc,
// and thread teardown (`Arena::drop`) never pools.
// ---------------------------------------------------------------------------

/// Only empty, arena-owned payload pages may be advised while mapped.
///
/// Windows keeps them: an idle block is still registered as heap space, and
/// address classification reads a candidate header before it consults the
/// object-start bitmap. Advised pages read back on the other targets, but
/// decommitted pages fault. Windows decommits a block once it has left the
/// arena (the pool's reuse window), when no classification admits it.
pub(super) fn discard_empty_block_pages(block: &ArenaBlock) -> usize {
    debug_assert_eq!(block.offset, 0);
    #[cfg(windows)]
    {
        let _ = block;
        0
    }
    #[cfg(not(windows))]
    unsafe {
        release_block_pages(block.data, block.size)
    }
}

/// Apple blocks are whole tagged regions released as reusable; they are
/// reactivated in [`block_pool_take`] and [`Arena::set_current`]. Windows
/// blocks are whole reservations whose pages are decommitted; only pooled
/// blocks are released (see [`discard_empty_block_pages`]), and
/// [`block_pool_take`] commits them again. Other targets advise the interior
/// pages and need no reactivation.
unsafe fn release_block_pages(data: *mut u8, size: usize) -> usize {
    #[cfg(any(target_vendor = "apple", windows))]
    {
        super::region::release(data, size)
    }
    // The in-band metadata goes too: whoever reuses the block clears it.
    #[cfg(not(any(target_vendor = "apple", windows)))]
    {
        decommit::release(data.sub(super::region::META), size + super::region::META)
    }
}

struct PooledBlock {
    data: *mut u8,
    size: usize,
    /// Two publication boundaries leave one complete mutator interval to reuse it.
    reuse_window: u8,
}

/// Owns the pooled blocks, so that a thread exiting with a non-empty pool
/// releases them instead of leaking up to the process-wide pool cap.
///
/// The ownership has to live *here* rather than in a drain called from
/// `Arena::drop`: both are TLS destructors, their relative order is not
/// specified, and `LocalKey::with` panics once its own destructor has run —
/// so a drain could be skipped exactly when it is needed. A `Drop` on the
/// pool's own value is order-independent by construction.
///
/// Matters for `perry/thread`: `spawn`/`parallelMap` give every agent its own
/// arena and GC, so each exiting agent thread would otherwise strand its
/// pooled blocks — unbounded growth across repeated spawns, in the one change
/// whose purpose is lowering RSS.
struct BlockPool {
    blocks: Vec<PooledBlock>,
    drain_requested: bool,
}

impl Drop for BlockPool {
    fn drop(&mut self) {
        let bytes = self
            .blocks
            .iter()
            .map(|block| super::region::backing_len(block.size))
            .fold(0usize, usize::saturating_add);
        block_pool_process_bytes_sub(bytes);
        for block in &self.blocks {
            let (data, size) = (block.data, block.size);
            if data.is_null() || size == 0 {
                continue;
            }
            unsafe {
                // #4665, mirroring `Arena::drop`: test builds keep freed blocks
                // mapped so unit tests holding raw GC pointers across a
                // collection read stale bytes instead of faulting.
                if !cfg!(test) {
                    super::region::unmap(data, size);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// These three stay RAW, and not because nobody got to them: they are read from
// inside `ArenaCell::initialize`, which runs on `ARENA`'s first access — and `ARENA`
// is the FIRST provider `tls_hot::fill` resolves. Routing them through the hot
// cache closes a cycle that ends in a stack overflow at thread start:
//
//     HotKey::get -> hot() -> hot_uncached -> hot_via_tls
//       -> (temp_roots still null) fill()
//         -> arena_hot_addr() -> ARENA.with(..) -> ArenaCell::get
//           -> ARENA_TOTAL_BYTES / BLOCK_POOL{,_BYTES}.with(..)
//             -> HotKey::get -> hot() -> ... (temp_roots STILL null) ...
//
// `fill` writes `temp_roots` last precisely so a re-entrant reader cannot see a
// half-filled cache as ready — which makes the nesting re-run `fill`, and
// re-run `ARENA`'s initializer, without bound. It bites on any thread where
// the first `hot()` precedes the first arena touch, i.e. every freshly spawned
// one, and it fails as a crash rather than as a slow path.
//
// The rule this is an instance of: a declaration read from the dynamic extent
// of a `tls_hot::fill` provider cannot use `crate::perry_thread_local!`. Today
// `ARENA`'s first-use setup is the provider that reads these counters and
// the block pool, so this is the complete dependency set.
// ---------------------------------------------------------------------------
thread_local! {
    static BLOCK_POOL: RefCell<BlockPool> = const { RefCell::new(BlockPool {
        blocks: Vec::new(),
        drain_requested: false,
    }) };
    static BLOCK_POOL_BYTES: Cell<usize> = const { Cell::new(0) };
}

/// Process-wide cap on pooled bytes. It remains 64 MiB on unconstrained
/// desktop/server processes and scales to one eighth of a device/container
/// heap budget. A single global reservation closes the N-live-agents × 64 MiB
/// shape while retaining per-thread LIFO reuse.
///
/// The original 64 MiB choice was measured on
/// tree.ts (Mac mini M1, quiet): no pool -> 225 MB peak RSS; 64 MB pool ->
/// 190 MB; 128 MB pool -> 210 MB with lazy page release. Linux discards cold
/// interior pages after the reuse window. This cap bounds both reusable address
/// space and the temporary resident allowance for recently released blocks.
/// Boundary pages can stay resident. The pool holds only blocks actually released.
static BLOCK_POOL_PROCESS_BYTES: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)]
static BLOCK_POOL_EXPLICIT_DRAINED_BYTES: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct BlockPoolDrainStats {
    pub(crate) blocks: usize,
    pub(crate) bytes: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ArenaBlockRelease {
    Pooled,
    Deallocated,
}

fn block_pool_process_bytes_sub(bytes: usize) {
    if bytes == 0 {
        return;
    }
    BLOCK_POOL_PROCESS_BYTES
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
            current.checked_sub(bytes)
        })
        .unwrap_or_else(|current| {
            panic!("process block-pool byte accounting underflow: {current} < {bytes}")
        });
}

fn block_pool_process_try_reserve(size: usize) -> bool {
    block_pool_counter_try_reserve(&BLOCK_POOL_PROCESS_BYTES, size, block_pool_cap_bytes())
}

pub(super) fn block_pool_counter_try_reserve(
    counter: &AtomicUsize,
    size: usize,
    cap: usize,
) -> bool {
    counter
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
            current.checked_add(size).filter(|&next| next <= cap)
        })
        .is_ok()
}

fn block_pool_cap_bytes() -> usize {
    crate::gc::gc_block_pool_cap_bytes()
}

// Apple releases whole regions instead of interior pages.
#[path = "block/decommit.rs"]
mod decommit;
pub(crate) use decommit::release as discard_dead_payload_pages;

/// Offer a released block to the pool. Returns false (caller deallocs) when
/// the pool is full or the block is null.
pub(crate) fn block_pool_put(data: *mut u8, size: usize) -> bool {
    if data.is_null() || size == 0 {
        return false;
    }
    let cap = block_pool_cap_bytes();
    let charge = super::region::backing_len(size);
    if BLOCK_POOL_BYTES.with(Cell::get).saturating_add(charge) > cap
        || !block_pool_process_try_reserve(charge)
    {
        return false;
    }
    BLOCK_POOL.with(|p| {
        p.borrow_mut().blocks.push(PooledBlock {
            data,
            size,
            reuse_window: 2,
        });
    });
    BLOCK_POOL_BYTES.with(|c| c.set(c.get().saturating_add(charge)));
    true
}

// Inlined into each caller, as when it had a single caller: the dedicated
// leaf allocator must not take the ordinary refill's inlining from it.
#[inline(always)]
pub(super) fn block_pool_take(size: usize) -> Option<*mut u8> {
    let taken = BLOCK_POOL.with(|p| {
        let mut pool = p.borrow_mut();
        let idx = pool.blocks.iter().rposition(|block| block.size == size)?;
        let block = pool.blocks.swap_remove(idx);
        // A pooled block may have been released by its reuse window or as an
        // idle Eden block before it was pooled; reactivate on every handoff.
        unsafe { super::region::reuse(block.data, block.size) };
        // Its in-band marks are stale or, after a release, undefined.
        unsafe { super::MarkBits::of(block.data as usize).clear_block() };
        Some(block.data)
    })?;
    let charge = super::region::backing_len(size);
    BLOCK_POOL_BYTES.with(|c| c.set(c.get().saturating_sub(charge)));
    block_pool_process_bytes_sub(charge);
    Some(taken)
}

/// Let recently released blocks prove reuse before discarding their pages.
/// Called once at completed collection publication, on both copied and full
/// paths. A block returned during a collection remains warm through the next
/// complete mutator interval. If still unused at the following publication,
/// discard its complete interior pages once. Critical/idle drains remain
/// independent and can release the allocation without waiting for this window.
/// Returns kernel-accepted bytes for live-subject residency tests.
pub(crate) fn advance_block_pool_reuse_window() -> usize {
    BLOCK_POOL.with(|pool| {
        let mut released = 0usize;
        for block in &mut pool.borrow_mut().blocks {
            if block.reuse_window == 0 {
                continue;
            }
            block.reuse_window -= 1;
            if block.reuse_window == 0 {
                // Only empty owned bytes are eligible; allocator boundary
                // pages remain intact even after the reuse window expires.
                released =
                    released.saturating_add(unsafe { release_block_pages(block.data, block.size) });
            }
        }
        released
    })
}

/// Release an arena block through the one pool-or-deallocate funnel. The
/// disposition is returned so GC telemetry can distinguish idle mappings kept
/// for reuse from bytes actually handed to the allocator.
pub(crate) fn release_arena_block(data: *mut u8, size: usize) -> ArenaBlockRelease {
    if block_pool_put(data, size) {
        return ArenaBlockRelease::Pooled;
    }
    if !data.is_null() && size != 0 {
        unsafe {
            // #4665: test builds retain otherwise-freed mappings so stale raw
            // GC pointers remain readable. The production disposition is still
            // Deallocated; focused pool tests observe the explicit drain census.
            if !cfg!(test) {
                super::region::unmap(data, size);
            }
        }
    }
    ArenaBlockRelease::Deallocated
}

/// Drain the current thread's retained blocks through real allocator
/// deallocation in production. Logical removal is still performed under
/// `cfg(test)`; #4665 suppresses the final `dealloc` there.
pub(crate) fn drain_block_pool() -> BlockPoolDrainStats {
    let entries = BLOCK_POOL.with(|pool| std::mem::take(&mut pool.borrow_mut().blocks));
    let bytes = entries
        .iter()
        .map(|block| super::region::backing_len(block.size))
        .fold(0usize, usize::saturating_add);
    let tracked = BLOCK_POOL_BYTES.with(|cell| cell.replace(0));
    debug_assert_eq!(tracked, bytes, "thread block-pool byte accounting drifted");
    block_pool_process_bytes_sub(bytes);

    for block in &entries {
        let (data, size) = (block.data, block.size);
        if data.is_null() || size == 0 {
            continue;
        }
        unsafe {
            if !cfg!(test) {
                super::region::unmap(data, size);
            }
        }
    }
    #[cfg(test)]
    BLOCK_POOL_EXPLICIT_DRAINED_BYTES.fetch_add(bytes, Ordering::Relaxed);
    BlockPoolDrainStats {
        blocks: entries.len(),
        bytes,
    }
}

pub(crate) fn request_block_pool_drain() {
    BLOCK_POOL.with(|pool| pool.borrow_mut().drain_requested = true);
}

/// Called only from full-cycle publication. A critical-pressure request stays
/// sticky through unsafe/deferred periods and is retired after the owed full
/// collection has completed all arena reclamation. `None`: nobody requested
/// the drain, so nobody is owed the memory back now.
pub(crate) fn drain_block_pool_if_requested() -> Option<BlockPoolDrainStats> {
    let requested = BLOCK_POOL.with(|pool| {
        let mut pool = pool.borrow_mut();
        std::mem::replace(&mut pool.drain_requested, false)
    });
    requested.then(drain_block_pool)
}

#[cfg(test)]
pub(crate) fn block_pool_bytes_for_test() -> usize {
    BLOCK_POOL_BYTES.with(Cell::get)
}

#[cfg(test)]
pub(crate) fn block_pool_explicit_drained_bytes_for_test() -> usize {
    BLOCK_POOL_EXPLICIT_DRAINED_BYTES.load(Ordering::Relaxed)
}

fn try_alloc_block(
    min_size: usize,
    injectable: bool,
    generation: HeapGeneration,
) -> Option<ArenaBlock> {
    let size = block_size_for(min_size);
    #[cfg(test)]
    if injectable && FORCE_BLOCK_ALLOC_FAILURE.with(|f| f.replace(false)) {
        return None;
    }
    #[cfg(not(test))]
    let _ = injectable;
    let kind = super::region::kind_for(generation, size);
    if let Some(data) = block_pool_take(size) {
        unsafe { super::region::advise(data, size, kind) };
        return Some(ArenaBlock {
            extent_kind: kind,
            data,
            size,
            bump_end: crate::arena::bump_end_for(size),
            offset: 0,
            object_starts: new_object_start_bitmap(size),
            dead_cycles: 0,
            old_free_holes: false,
            pinned_summary: false,
            idle_pages_discarded: false,
        });
    }
    let data = unsafe { super::region::map(kind, size) };
    if data.is_null() {
        return None;
    }
    Some(ArenaBlock {
        extent_kind: kind,
        data,
        size,
        bump_end: crate::arena::bump_end_for(size),
        offset: 0,
        object_starts: new_object_start_bitmap(size),
        dead_cycles: 0,
        old_free_holes: false,
        pinned_summary: false,
        idle_pages_discarded: false,
    })
}

/// Arena allocations are at least 8-byte aligned. One bit per possible header
/// address therefore records exact object boundaries at 1/64 the block size.
pub(crate) const OBJECT_START_SHIFT: usize = 3;
const OBJECT_START_BYTES_PER_WORD: usize = 64 << OBJECT_START_SHIFT;

/// The block metadata: the exact object-start bitmap. The slot remembered set
/// is mapped only when the block becomes old (`arena::remembered_slots`).
pub(crate) fn new_object_start_bitmap(size: usize) -> super::BlockMeta {
    debug_assert_eq!(
        super::remembered_slots::bitmap_words(size),
        size.div_ceil(OBJECT_START_BYTES_PER_WORD)
    );
    super::BlockMeta::new(size)
}

/// Reserve a block, running one emergency full collection if the OS refuses
/// memory — idle-block release, pool draining, and the malloc sweep can return
/// real pages.
///
/// **NO `&mut Arena` BORROW MAY BE LIVE ACROSS THIS CALL (#7022).** The
/// emergency collection allocates into the arenas exactly like the
/// allocation-point trigger does, so it can grow `self.blocks` underneath a
/// borrow held by the frame that is extending the arena — the same aliasing
/// violation [`arena_cell_alloc`] exists to avoid, on the out-of-memory path.
/// `arena_cell_alloc` is the only caller; every `&mut self` path uses
/// [`alloc_block_no_gc`].
#[cfg(test)]
pub(crate) fn reserve_arena_block(min_size: usize) -> ArenaBlock {
    reserve_arena_block_for(min_size, HeapGeneration::Nursery)
}

fn reserve_arena_block_for(min_size: usize, generation: HeapGeneration) -> ArenaBlock {
    if let Some(block) = try_alloc_block(min_size, true, generation) {
        return block;
    }
    note_gc_trigger_arena_borrow_depth();
    crate::gc::gc_try_emergency_reclaim();
    if let Some(block) = try_alloc_block(min_size, false, generation) {
        return block;
    }
    panic!(
        "Failed to allocate arena block of {} bytes (heap exhausted after emergency GC)",
        block_size_for(min_size)
    );
}

/// Block allocation for the `&mut self` paths — `Arena::alloc`, the C4b
/// evacuation path's `alloc_excluding_pages`, and `arena_start_fresh_general_block`.
/// Deliberately does NOT run the emergency reclaim: those callers hold a live
/// arena borrow, and two of the three are already executing inside a collection,
/// where starting another one is precisely what must not happen. The mutator
/// allocation path — the one where heap exhaustion actually surfaces — keeps the
/// reclaim via [`reserve_arena_block`].
fn alloc_block_no_gc(min_size: usize, generation: HeapGeneration) -> ArenaBlock {
    try_alloc_block(min_size, false, generation).unwrap_or_else(|| {
        panic!(
            "Failed to allocate arena block of {} bytes (heap exhausted)",
            block_size_for(min_size)
        )
    })
}

/// A single arena block
pub(crate) struct ArenaBlock {
    /// Allocation class of this backing, preserved when blocks change generation.
    pub(crate) extent_kind: super::region::Kind,
    pub(crate) data: *mut u8,
    pub(crate) size: usize,
    pub(crate) offset: usize,
    /// Where bumping stops: `bump_end_for(size)`. Fixed for the block's life.
    pub(crate) bump_end: usize,
    /// Block metadata: exact GC-object header starts, one bit per 8-byte
    /// slot, and the slot remembered set while the block is old
    /// (`arena::remembered_slots`). The boxed allocation stays stable when
    /// this struct moves in a `Vec`; page metadata caches its raw pointer.
    pub(crate) object_starts: super::BlockMeta,
    /// Issue #73: number of consecutive GC cycles this block has been
    /// observed with zero live objects. Reset requires TWO consecutive
    /// dead observations so a block can't be reclaimed on the same
    /// cycle its last live pointer slipped off the conservative scan
    /// (e.g. LLVM dropped a `samples` handle from a caller-saved FP
    /// reg after the IndexSet store). On the next cycle either the
    /// scan finds the pointer (counter resets to 0) or the block is
    /// truly dead and resets.
    pub(crate) dead_cycles: u32,
    /// #11505 (old arena only): the last old-gen free-list rebuild listed a
    /// hole in this block. The list is threaded through the holes, so a
    /// block reset must unlink them before its bytes are reused; this bit
    /// lets every other reset skip the walk over all chains. Taking a hole
    /// leaves it set — it may over-approximate, never under-approximate.
    pub(crate) old_free_holes: bool,
    /// Some header in this block may carry `GC_FLAG_PINNED`. Set by the pin
    /// setters (`gc::pin_object` / `pin_object_non_young`, through
    /// [`note_pinned_arena_header`]); cleared by the pinned-root walk when a
    /// walk of the block finds no pinned header. The header bit is the
    /// authority: this only says which blocks the walk must visit, so it may
    /// over-approximate and must never under-approximate.
    pub(crate) pinned_summary: bool,
    /// Empty Eden payload pages were already discarded in this idle interval.
    /// Reuse is detected at reset, after synchronizing the bump pointer. This
    /// avoids an extra store in either inline or runtime allocation paths.
    /// Apple reactivates the pages in `Arena::set_current`.
    pub(crate) idle_pages_discarded: bool,
}

impl ArenaBlock {
    /// The initial block, built during `ArenaCell::initialize` before the
    /// arena has backing storage. Nothing may collect here.
    fn new(generation: HeapGeneration) -> Self {
        alloc_block_no_gc(BLOCK_SIZE, generation)
    }

    #[inline]
    pub(crate) fn object_starts_ptr(&self) -> *mut u64 {
        self.object_starts.starts_ptr()
    }

    /// The exact object-start words (without the remembered set).
    #[inline]
    pub(crate) fn object_start_words(&self) -> &[u64] {
        self.object_starts.starts()
    }

    /// May the bump allocator use this block? Never a tombstone, and never a
    /// dedicated large extent: its one cell owns the block, and a reset or a
    /// switch that treated it as an ordinary block would rewind its offset or
    /// pack small cells into its tail.
    #[inline]
    pub(crate) fn bump_target(&self) -> bool {
        !self.data.is_null() && self.extent_kind != super::region::Kind::LargeObject
    }

    /// Reactivate released pages before the block is handed out. Idle discard
    /// never touches the current block, and every bump target becomes current
    /// before any of its bytes are written (the slow arm's cycle-entry note,
    /// which writes first, reactivates it itself), so this is off the bump path. A
    /// large extent is written only while freshly installed, with no discard.
    #[inline]
    fn prepare_reuse(&mut self) {
        #[cfg(target_vendor = "apple")]
        if self.idle_pages_discarded {
            debug_assert!(!self.data.is_null(), "a tombstone carries discard state");
            unsafe { super::region::reuse(self.data, self.size) };
            self.idle_pages_discarded = false;
        }
    }

    #[inline]
    pub(crate) fn clear_object_starts(&mut self) {
        // Reset callers clear object starts before zeroing a used offset.
        // An already-empty reset must preserve the advice state; a used block
        // starts a new idle interval and may have faulted its pages back in.
        if self.offset != 0 {
            self.idle_pages_discarded = false;
        }
        // The block is emptied: its remembered slots go with its objects.
        let starts = self.object_starts_ptr();
        if starts.is_null() {
            return;
        }
        if let Some(bits) = unsafe {
            super::remembered_slots::RememberedBits::from_starts(self.data as usize, starts)
        } {
            unsafe { bits.clear_all() };
        }
        self.object_starts.starts_mut().fill(0);
        // Its marks and its mark-start offset go with them too.
        unsafe { super::MarkBits::of(self.data as usize).clear_block() };
    }

    /// Try to allocate within this block, respecting alignment
    #[inline]
    pub(crate) fn alloc(&mut self, size: usize, align: usize) -> Option<*mut u8> {
        // Always preserve at least 8-byte alignment between calls so
        // the codegen inline bump-allocator fast path
        // (`crates/perry-codegen/src/lower_call.rs`'s inline-keys
        // allocator) can safely advance `offset += total_size`
        // without re-aligning. Pre-fix, an odd-sized string
        // allocation (`StringHeader=20` + N-byte payload via
        // `arena_alloc_gc`) left `offset` misaligned; the next
        // inline `new ClassName()` inherited the misalignment, the
        // returned user_ptr had low bits set, `arena_walk_objects`
        // (which iterates at 8-aligned positions) skipped it,
        // `build_valid_pointer_set` never inserted it, and the GC
        // mark phase rejected it as "not in valid_ptrs". The
        // archetype's `componentData` Map went unmarked and got
        // swept; the freed entries buffer was reused for a new alloc;
        // the first f64 key drifted to a denormal (~1.086e-311).
        let pad = align.max(8);
        // Check arithmetic on the bump path explicitly. `allocation_start`
        // already uses checked_add for the excluded-pages slow path; this
        // mirrors that on the fast path so a hostile `size`/`align` pair
        // can never wrap and hand back an in-bounds pointer for an
        // out-of-bounds region.
        let aligned_offset = self.offset.checked_add(pad - 1)? & !(pad - 1);
        let bumped = aligned_offset.checked_add(size)?;
        if bumped > self.bump_end {
            return self.alloc_whole_extent(size);
        }
        // `bump_end <= BLOCK_SIZE`: no bumped header leaves the first region.
        debug_assert!(aligned_offset < BLOCK_SIZE);

        let ptr = unsafe { self.data.add(aligned_offset) };
        let next = bumped.checked_add(pad - 1)? & !(pad - 1);
        self.offset = next;
        crate::snap_census::birth(ptr, size);
        Some(ptr)
    }

    /// Turn this block into a tombstone: no extent, and a bump bound that
    /// fits nothing, so an allocation that reaches it refuses as before.
    #[inline]
    pub(crate) fn retire_extent(&mut self) {
        self.data = std::ptr::null_mut();
        self.size = 0;
        self.bump_end = 0;
        // No pages to reactivate: `prepare_reuse` must never advise a null extent.
        self.idle_pages_discarded = false;
    }

    /// The refusal branch of [`Self::alloc`]: a request past the bump bound
    /// fits only as the one cell of an empty extent large enough for it (an
    /// oversized block, or a dedicated large extent), placed at offset 0 —
    /// region-aligned, so every alignment the bump honours. Its header is the
    /// extent's first; what follows it starts nothing, since the offset is
    /// then past `bump_end`.
    #[cold]
    #[inline(never)]
    fn alloc_whole_extent(&mut self, size: usize) -> Option<*mut u8> {
        if self.offset != 0 || size > self.size {
            return None;
        }
        self.offset = size.checked_add(7)? & !7;
        crate::snap_census::birth(self.data, size);
        Some(self.data)
    }

    #[inline]
    fn allocation_start(&self, size: usize, align: usize) -> Option<usize> {
        if self.data.is_null() {
            return None;
        }
        let pad = align.max(8);
        let aligned_offset = (self.offset + pad - 1) & !(pad - 1);
        let bumped = aligned_offset.checked_add(size)?;
        // As in `alloc`: a bump up to `bump_end`, or the whole-extent cell.
        if bumped > self.bump_end && (self.offset != 0 || size > self.size) {
            return None;
        }
        (self.data as usize).checked_add(aligned_offset)
    }

    #[inline]
    pub(crate) fn alloc_excluding_pages(
        &mut self,
        size: usize,
        align: usize,
        excluded_pages: &crate::fast_hash::PtrHashSet<usize>,
    ) -> Option<*mut u8> {
        let start = self.allocation_start(size, align)?;
        if address_span_overlaps_pages(start, size, excluded_pages) {
            return None;
        }
        self.alloc(size, align)
    }
}

/// Thread-local arena allocator
///
/// When a thread exits (e.g., worker threads from `perry/thread`), the Drop
/// impl frees all arena blocks so memory isn't leaked.
pub(crate) struct Arena {
    pub(crate) blocks: Vec<ArenaBlock>,
    pub(crate) current: usize,
    pub(crate) generation: HeapGeneration,
    pub(crate) space: HeapSpace,
    pub(crate) allocated_bytes: usize,
    pub(crate) large_allocated_bytes: usize,
    /// Bytes in use across this arena's dedicated young leaf extents (exact:
    /// leaf birth adds, retire/promotion subtracts). Lives in the arena the
    /// trigger probes already hold, so a program with no leaf pays no extra
    /// thread-local resolution to learn that.
    pub(crate) young_large_bytes: usize,
}

/// The GC kinds whose payload owns native memory released at thread exit.
const OWNED_HOLDER_KIND_FIRST: u8 = crate::gc::GC_TYPE_ASYNC_SNAPSHOT;
const OWNED_HOLDER_KIND_LAST: u8 = crate::gc::GC_TYPE_ASYNC_RESOURCE_STATE;
const _: () = {
    let kinds = [
        crate::gc::GC_TYPE_SET_STORE,
        crate::gc::GC_TYPE_MAP_STORE,
        crate::gc::GC_TYPE_ASYNC_RESOURCE_STATE,
        crate::gc::GC_TYPE_ASYNC_SNAPSHOT,
    ];
    let mut i = 0;
    while i < kinds.len() {
        assert!(kinds[i] >= OWNED_HOLDER_KIND_FIRST && kinds[i] <= OWNED_HOLDER_KIND_LAST);
        assert!(crate::gc::gc_type_owes_per_object_sweep(kinds[i]));
        i += 1;
    }
    // No byte-cell kind sits below the holder range or inside it.
    let mut kind = 0u8;
    while kind <= OWNED_HOLDER_KIND_LAST {
        assert!(!crate::gc::is_byte_family_type(kind));
        kind += 1;
    }
    // Every byte kind that can own a backing has a finalize hook, so a walk
    // over the finalize pages meets every cell with thread-exit work.
    let mut kind = 0u8;
    while kind < u8::MAX {
        assert!(
            !crate::gc::is_byte_family_type(kind)
                || crate::gc::is_byte_view_type(kind)
                || crate::gc::gc_type_owes_per_object_sweep(kind)
        );
        kind += 1;
    }
};

impl Drop for Arena {
    fn drop(&mut self) {
        // Runtime-owned payloads can now be in the last unsynchronized Eden
        // burst. Materialize its high-water before the finalizer walks. This
        // POD const TLS has no destructor; do not resolve ARENA or the hot TLS
        // cache from inside ARENA's own destructor.
        if self.space == HeapSpace::NurseryEden {
            let _ = INLINE_STATE.try_with(|cell| unsafe {
                let state = &*cell.get();
                if let Some(block) = self.blocks.get_mut(self.current) {
                    if !state.data.is_null() && state.data == block.data {
                        block.offset = state.offset;
                    }
                }
            });
        }
        // #11319: entries of the process-global closure side tables keyed by
        // an owner in these blocks would outlive the memory they describe.
        // Test builds keep the blocks mapped (#4665 below) and make those
        // tables per-thread, so there is nothing to release there — and
        // touching a per-thread table from this TLS destructor could fault.
        if !cfg!(test) {
            let ranges: Vec<(usize, usize)> = self
                .blocks
                .iter()
                .filter(|block| !block.data.is_null())
                .map(|block| (block.data as usize, block.data as usize + block.size))
                .collect();
            // #11471: every other process-global table keyed by, or holding,
            // an address in these blocks (see `arena::thread_exit`).
            super::thread_exit::release_freed_ranges(&ranges);
        }
        if self.space == HeapSpace::NurseryEden {
            // This thread's cells live in the page heap.
            crate::pheap::for_each_finalize_cell(&mut |cell| unsafe {
                thread_exit_cell(cell.header.cast())
            });
            for (start, end) in crate::pheap::mapped_ranges() {
                crate::typedarray_hook_slots::invalidate_caches_in_range(start, end);
            }
            if !cfg!(test) {
                super::thread_exit::release_freed_ranges(&crate::pheap::mapped_ranges());
                crate::pheap::thread_exit();
            }
        }
        for block in &self.blocks {
            // Skip tombstoned slots (gen-GC Phase C4b-δ): C4b-δ
            // releases fully-idle nursery blocks through the pool/allocator
            // and leaves a `data = null, size = 0` tombstone in the
            // Vec to keep block-index semantics stable across GC
            // cycles. `dealloc(null, …)` is UB.
            if block.data.is_null() {
                continue;
            }
            super::walk::for_each_block_header(block, |header| unsafe { thread_exit_cell(header) });
            // #11463: a typed-array cache hit must not survive reuse of this
            // block as another thread's nursery (e.g. a fresh Promise). This
            // only touches atomics, so it is safe during TLS destruction.
            crate::typedarray_hook_slots::invalidate_caches_in_range(
                block.data as usize,
                block.data as usize + block.size,
            );
            unsafe {
                // #4665: in test builds keep freed blocks mapped (no munmap) so
                // unit tests holding raw GC pointers across a collection read stale
                // bytes instead of SIGSEGV-ing on an unmapped page.
                if !cfg!(test) {
                    super::region::unmap(block.data, block.size);
                }
            }
        }
    }
}

/// The thread-exit work a cell owes (byte cells, native-owning holders).
///
/// # Safety
/// `header` is the header of an initialised cell of the exiting thread.
unsafe fn thread_exit_cell(header: *mut crate::gc::GcHeader) {
    // Every kind with thread-exit work (byte cells, native-owning
    // holders) has an id at or above the first holder id, so an
    // ordinary object, array, string or closure leaves after one
    // compare.
    let kind = (*header).obj_type;
    if kind < OWNED_HOLDER_KIND_FIRST {
        return;
    }
    crate::buffer::drop_owned_backing_at_thread_exit(header);
    if kind > OWNED_HOLDER_KIND_LAST {
        return;
    }
    let user = header.cast::<u8>().add(crate::gc::GC_HEADER_SIZE);
    match kind {
        crate::gc::GC_TYPE_SET_STORE => crate::set::finalize_owned_store(user, false),
        crate::gc::GC_TYPE_MAP_STORE => crate::map::finalize_owned_store(user, false),
        crate::gc::GC_TYPE_ASYNC_RESOURCE_STATE => {
            crate::async_hook_slots::resource_state::finalize_at_thread_exit(user.cast())
        }
        crate::gc::GC_TYPE_ASYNC_SNAPSHOT => {
            crate::async_context::finalize_snapshot_holder(user.cast())
        }
        _ => {}
    }
}

/// Const-constructed arena storage. Initial blocks are installed inside the
/// value on its first access, so native TLS never needs an old-value drop.
pub(crate) struct ArenaCell(UnsafeCell<Arena>);

impl ArenaCell {
    const fn new(generation: HeapGeneration, space: HeapSpace) -> Self {
        Self(UnsafeCell::new(Arena {
            blocks: Vec::new(),
            current: 0,
            generation,
            space,
            allocated_bytes: 0,
            large_allocated_bytes: 0,
            young_large_bytes: 0,
        }))
    }

    #[inline]
    pub(crate) fn get(&self) -> *mut Arena {
        let ptr = self.0.get();
        // As with the former UnsafeCell, callers serialize access on this
        // thread. Setup uses only raw TLS providers, never the hot cache.
        unsafe {
            if (*ptr).blocks.is_empty() {
                Self::initialize(&mut *ptr);
            }
        }
        ptr
    }

    #[cold]
    fn initialize(arena: &mut Arena) {
        if arena.space == HeapSpace::NurseryEden {
            let initial = ArenaBlock::new(arena.generation);
            register_block_space_with_object_starts(
                initial.data as usize,
                initial.size,
                arena.generation,
                arena.space,
                initial.object_starts_ptr(),
            );
            ARENA_TOTAL_BYTES.with(|t| t.set(t.get() + initial.size));
            arena.blocks.reserve_exact(1);
            arena.blocks.push(initial);
        } else {
            // Same tombstone as the former new_lazy: walkers and allocation
            // slow paths keep their existing block-index semantics.
            arena.blocks.reserve_exact(1);
            arena.blocks.push(ArenaBlock {
                extent_kind: super::region::Kind::NurseryBlock,
                data: std::ptr::null_mut(),
                size: 0,
                bump_end: 0,
                offset: 0,
                object_starts: super::BlockMeta::default(),
                dead_cycles: 0,
                old_free_holes: false,
                pinned_summary: false,
                idle_pages_discarded: false,
            });
        }
    }
}

impl Arena {
    /// Monotonic mutator/collector allocation counters. Resetting or moving
    /// blocks never resets these; the pacer subtracts collector deltas per step.
    #[inline(always)]
    pub(crate) fn note_allocation(&mut self, bytes: usize, large: bool) {
        self.allocated_bytes = self.allocated_bytes.saturating_add(bytes);
        if large {
            self.large_allocated_bytes = self.large_allocated_bytes.saturating_add(bytes);
        }
    }

    /// Point allocation at `blocks[idx]`.
    ///
    /// Every move of `current` goes through here, because the cached young
    /// occupancy (`arena/from_space.rs`) assumes that between two reads only
    /// the current Eden block's offset changed unless the heap generation
    /// moved. The allocator's block switches happen outside any `HeapChange`
    /// scope, so they must retire that cache themselves; the cache key does not
    /// include the block index. Invalidating for every arena, not just Eden,
    /// keeps the rule free of a space test; a switch costs one thread-local
    /// store and happens once per block.
    #[inline]
    pub(crate) fn set_current(&mut self, idx: usize) {
        self.current = idx;
        self.blocks[idx].prepare_reuse();
        // #10698: the trigger watermark bounds the offset of the block that
        // WAS current against the bytes sealed in the others; neither holds
        // across a switch.
        crate::gc::trigger_watermark::retire_trigger_watermark();
    }

    /// Bump-allocate in `blocks[idx]`, delta-maintaining the cached
    /// old-gen in-use counter (see `OLD_GEN_IN_USE_BYTES`). Every
    /// successful offset advance of an old-arena block MUST go through
    /// here — a bypassed site silently skews the OldReclaim trigger.
    #[inline]
    fn try_block_alloc(&mut self, idx: usize, size: usize, align: usize) -> Option<*mut u8> {
        if matches!(
            self.blocks[idx].extent_kind,
            super::region::Kind::CollectingHolder
        ) {
            return None;
        }
        let before = self.blocks[idx].offset;
        if self.space == HeapSpace::NurseryEden
            && self.blocks[idx].bump_target()
            && self.blocks[idx].allocation_start(size, align).is_some()
        {
            // The cycle's TAMS is the block's top when the cycle first enters
            // it: record it before the cell goes in, not after. The note writes
            // the block's mark metadata, so released pages come back first,
            // and only for a block that takes the cell: the forward scan
            // passes blocks that refuse it, and they stay discarded.
            self.blocks[idx].prepare_reuse();
            super::inline::note_cycle_entry(self.blocks[idx].data, before);
        }
        let ptr = self.blocks[idx].alloc(size, align)?;
        self.note_allocation(self.blocks[idx].offset - before, size >= 16 * 1024);
        if self.generation == HeapGeneration::Old {
            old_gen_in_use_bytes_add(self.blocks[idx].offset - before);
        }
        Some(ptr)
    }

    pub(crate) fn try_alloc_collecting_holder(
        &mut self,
        size: usize,
        align: usize,
    ) -> Option<*mut u8> {
        let idx = self.blocks.iter().rposition(|b| {
            matches!(b.extent_kind, super::region::Kind::CollectingHolder)
                && !b.data.is_null()
                && ((b.offset + align - 1) & !(align - 1))
                    .checked_add(size)
                    .is_some_and(|n| n <= b.bump_end)
        })?;
        let before = self.blocks[idx].offset;
        let ptr = self.blocks[idx].alloc(size, align)?;
        let bytes = self.blocks[idx].offset - before;
        self.note_allocation(bytes, size >= 16 * 1024);
        old_gen_in_use_bytes_add(bytes);
        Some(ptr)
    }

    /// `try_block_alloc` twin for the page-excluding path.
    #[inline]
    fn try_block_alloc_excluding_pages(
        &mut self,
        idx: usize,
        size: usize,
        align: usize,
        excluded_pages: &crate::fast_hash::PtrHashSet<usize>,
    ) -> Option<*mut u8> {
        if matches!(
            self.blocks[idx].extent_kind,
            super::region::Kind::CollectingHolder
        ) {
            return None;
        }
        let before = self.blocks[idx].offset;
        let ptr = self.blocks[idx].alloc_excluding_pages(size, align, excluded_pages)?;
        self.note_allocation(self.blocks[idx].offset - before, size >= 16 * 1024);
        if self.generation == HeapGeneration::Old {
            old_gen_in_use_bytes_add(self.blocks[idx].offset - before);
        }
        Some(ptr)
    }

    #[inline]
    fn resync_inline_to_current(&self) {
        // `INLINE_STATE` mirrors ONLY the general nursery-Eden arena — the
        // one the codegen inline bump-allocator (`js_inline_arena_state`)
        // targets. The old-gen, survivor, and longlived arenas reuse this
        // same `Arena::alloc` body, whose block-reuse forward-scan
        // (`self.current = i`) calls back here. Without this guard, an
        // old-gen/survivor allocation that forward-scans to reuse a block
        // would repoint `INLINE_STATE` at a non-Eden block; the next Eden
        // `arena_alloc` then writes that foreign block's offset into the
        // real current Eden block, rewinding it and allocating fresh objects
        // over still-live ones (#1824: a large-JSON `await` allocation that
        // landed in old-gen clobbered a suspended async-step closure, whose
        // bytes were then read as a garbage function pointer → SIGSEGV on
        // resume; reproduced with `full_gc=0`, so no collection involved).
        if self.space != HeapSpace::NurseryEden {
            return;
        }
        INLINE_STATE.with(|s| unsafe {
            let inline = &mut *s.get();
            if !inline.data.is_null() {
                let block = &self.blocks[self.current];
                inline.data = block.data;
                inline.offset = block.offset;
                inline.size =
                    super::inline::allocation_limit(block.data, block.offset, block.bump_end);
            }
        });
    }

    /// Reserve **and** install a block. Never collects — see
    /// [`alloc_block_no_gc`] for why.
    pub(crate) fn install_fresh_block(&mut self, size: usize) -> usize {
        self.install_reserved_block(alloc_block_no_gc(size, self.generation))
    }

    /// Install a block that was reserved with no arena borrow live (#7022)
    /// and return its index.
    ///
    /// An ordinary block becomes the bump target. A dedicated large extent
    /// (an old birth larger than `BLOCK_SIZE`, see `region::kind_for`) never
    /// does: the walkers, the sweep and the young-large release treat it as
    /// the storage of the one object born at its start, so a small object
    /// bumped into its slack is invisible to them and is overwritten once
    /// that object's extent is reused. Its single object is allocated by
    /// index, and `current` stays on an ordinary block.
    pub(crate) fn install_reserved_block(&mut self, fresh: ArenaBlock) -> usize {
        let bump_target = fresh.bump_target();
        let fresh_size = fresh.size;
        let fresh_base = fresh.data as usize;
        register_block_space_with_object_starts(
            fresh_base,
            fresh_size,
            self.generation,
            self.space,
            fresh.object_starts_ptr(),
        );
        let mut tomb_idx: Option<usize> = None;
        for i in 0..self.blocks.len() {
            // A large extent must not take `current`'s slot either.
            if self.blocks[i].data.is_null() && (bump_target || i != self.current) {
                tomb_idx = Some(i);
                break;
            }
        }
        let new_idx = match tomb_idx {
            Some(i) => {
                self.blocks[i] = fresh;
                i
            }
            None => {
                self.blocks.push(fresh);
                self.blocks.len() - 1
            }
        };
        if bump_target {
            self.set_current(new_idx);
        }
        ARENA_TOTAL_BYTES.with(|t| t.set(t.get() + fresh_size));
        new_idx
    }

    fn alloc_fresh_block(&mut self, size: usize, align: usize) -> *mut u8 {
        let idx = self.install_fresh_block(size);
        self.try_block_alloc(idx, size, align)
            .expect("Fresh block should have space")
    }

    fn alloc_fresh_block_excluding_pages(
        &mut self,
        size: usize,
        align: usize,
        excluded_pages: &crate::fast_hash::PtrHashSet<usize>,
    ) -> *mut u8 {
        loop {
            let idx = self.install_fresh_block(size);
            if let Some(ptr) =
                self.try_block_alloc_excluding_pages(idx, size, align, excluded_pages)
            {
                return ptr;
            }
        }
    }

    /// Fast path only: bump within the current block. Never collects, never
    /// pushes a block — so it is safe to call under a short `&mut` borrow.
    #[inline]
    pub(crate) fn try_alloc_current(&mut self, size: usize, align: usize) -> Option<*mut u8> {
        self.try_block_alloc(self.current, size, align)
    }

    /// Everything `alloc` does *after* the GC trigger: retry the (possibly
    /// newly reset) current block, scan the other blocks, then install a fresh
    /// one. Split out of `alloc` for #7022 — see [`arena_cell_alloc`].
    #[inline]
    pub(crate) fn alloc_after_gc(&mut self, size: usize, align: usize) -> *mut u8 {
        if let Some(ptr) = self.try_alloc_after_gc(size, align) {
            return ptr;
        }
        // Still no room anywhere — need a fresh block. C4b-δ:
        // prefer reusing a tombstoned slot (a block released by
        // `arena_reset_empty_blocks` after staying idle past the
        // release threshold) over growing the Vec, so block_idx
        // semantics stay bounded even on workloads that churn
        // through nursery blocks.
        self.alloc_fresh_block(size, align)
    }

    /// The part of [`Self::alloc_after_gc`] that can be satisfied from blocks
    /// the arena already owns. Returns `None` when a fresh block is needed —
    /// which `arena_cell_alloc` reserves with no borrow live, because that
    /// reservation can collect (#7022).
    #[inline]
    pub(crate) fn try_alloc_after_gc(&mut self, size: usize, align: usize) -> Option<*mut u8> {
        // Retry the (possibly newly-reset) current block. arena.current
        // may have been changed by arena_reset_empty_blocks to point
        // at the lowest reset block.
        if let Some(ptr) = self.try_block_alloc(self.current, size, align) {
            return Some(ptr);
        }

        // Scan forward for any other block with space — the GC may
        // have reset blocks we haven't tried yet. Without this scan,
        // we'd push a fresh block on the very first overflow even
        // though blocks `current+1..n_blocks` are all empty.
        for i in 0..self.blocks.len() {
            // Dedicated large owners are never ordinary bump targets. The
            // current block is always installed by the ordinary allocator;
            // only this cold search can encounter a leaf-space block.
            if i == self.current || self.blocks[i].extent_kind == super::region::Kind::LargeObject {
                continue;
            }
            if let Some(ptr) = self.try_block_alloc(i, size, align) {
                self.set_current(i);
                // Resync inline state to the new current block.
                self.resync_inline_to_current();
                return Some(ptr);
            }
        }
        None
    }

    /// GC-free allocation. Used by paths that already run inside a collection
    /// (`alloc_excluding_pages`) and by the tests; the collecting entry point
    /// is [`arena_cell_alloc`].
    #[inline]
    pub(crate) fn alloc(&mut self, size: usize, align: usize) -> *mut u8 {
        if let Some(ptr) = self.try_alloc_current(size, align) {
            return ptr;
        }
        self.alloc_after_gc(size, align)
    }

    pub(crate) fn alloc_excluding_pages(
        &mut self,
        size: usize,
        align: usize,
        excluded_pages: &crate::fast_hash::PtrHashSet<usize>,
    ) -> *mut u8 {
        if excluded_pages.is_empty() {
            return self.alloc(size, align);
        }
        if let Some(ptr) =
            self.try_block_alloc_excluding_pages(self.current, size, align, excluded_pages)
        {
            return ptr;
        }
        for i in 0..self.blocks.len() {
            // Dedicated large owners are never ordinary bump targets. The
            // current block is always installed by the ordinary allocator;
            // only this cold search can encounter a leaf-space block.
            if i == self.current || self.blocks[i].extent_kind == super::region::Kind::LargeObject {
                continue;
            }
            if let Some(ptr) = self.try_block_alloc_excluding_pages(i, size, align, excluded_pages)
            {
                self.set_current(i);
                self.resync_inline_to_current();
                return ptr;
            }
        }
        self.alloc_fresh_block_excluding_pages(size, align, excluded_pages)
    }
}

/// Reserve collecting-holder backing outside an arena borrow. The class
/// lives on the existing block, and its objects use the normal old page index.
pub(crate) unsafe fn arena_cell_alloc_collecting_holder(
    arena: *mut Arena,
    size: usize,
    align: usize,
) -> *mut u8 {
    if let Some(ptr) = (*arena).try_alloc_collecting_holder(size, align) {
        return ptr;
    }
    let mut fresh = reserve_arena_block_for(size, HeapGeneration::Old);
    fresh.extent_kind = super::region::Kind::CollectingHolder;
    let previous = (*arena).current;
    (*arena).install_reserved_block(fresh);
    (*arena).set_current(previous);
    (*arena)
        .try_alloc_collecting_holder(size, align)
        .expect("fresh collecting-holder block")
}

/// Allocate from an arena that lives behind a thread-local `UnsafeCell`,
/// running the allocation-point GC trigger **between** two disjoint borrows.
///
/// # Why the borrow has to be split (#7022)
///
/// `gc_check_trigger()` can run a full mark-sweep or an evacuating minor, and
/// both of those *allocate into the arenas*: promotion and C4b evacuation call
/// `arena_alloc_gc_old`, the copying minor fills a survivor semispace, and
/// either may reach `install_fresh_block` → `self.blocks.push(..)`. When the
/// trigger was called from inside `Arena::alloc(&mut self, ..)`, that push ran
/// against the **same** `Arena` the caller was holding a live `&mut` to: a
/// `Vec` growth then frees the buffer the outer frame goes on to index
/// (`self.blocks[idx]`), and `&mut` carries `noalias`, so the outer frame is
/// also entitled to have cached `blocks.ptr`/`len` across the call. Measured on
/// the #7022 reproducer: `install_fresh_block gen=Old space=Old` fires while
/// `Arena::alloc` on the old arena holds the borrow, and `self.blocks`'s length
/// changes underneath it.
///
/// #7019 (default-on evacuating young-gen scavenge) is what made this latent
/// hazard live: before it, a collection triggered from an allocation point did
/// not itself allocate arena blocks anywhere near this often.
///
/// Taking a `*mut Arena` and re-deriving a short-lived `&mut` per statement
/// keeps the two borrows disjoint, so the collector may freely mutate the arena
/// while it runs.
///
/// # Safety
/// `arena` must be the `UnsafeCell` payload of a live thread-local `Arena` for
/// the current thread.
/// [`arena_cell_alloc`]'s FIRST step, and only that step: serve the request
/// from the block that is already open, or report that it cannot.
///
/// Everything past that step in `arena_cell_alloc` is either the
/// allocation-point collection (`gc_check_trigger`) or a block reservation
/// that can reach one, so a `Some` from here is the runtime's proof that
/// **no collection ran and therefore nothing moved**. That proof is what
/// [`super::arena_alloc_gc_no_collect`] sells to helpers holding raw heap
/// pointers they have not rooted.
///
/// Deliberately a copy of the two lines rather than a refactor of
/// `arena_cell_alloc` to call it: that function is `#[inline]`d into every
/// arena allocation in the program, and interposing a call there moved
/// `pipeline` by +5.5% retired instructions on a measured A/B while the
/// concatenation change it was supposed to be serving moved nothing there.
/// A shared allocation path is not the place to find out whether the
/// inliner agrees with you.
///
/// # Safety
/// Same as [`arena_cell_alloc`].
#[inline(always)]
pub(crate) unsafe fn arena_cell_try_alloc_current(
    arena: *mut Arena,
    size: usize,
    align: usize,
) -> Option<*mut u8> {
    let _borrow = ArenaBorrowGuard::new();
    (*arena).try_alloc_current(size, align)
}

#[inline]
pub(crate) unsafe fn arena_cell_alloc(arena: *mut Arena, size: usize, align: usize) -> *mut u8 {
    // Try current block first, under a borrow that ends with this statement.
    {
        let _borrow = ArenaBorrowGuard::new();
        if let Some(ptr) = (*arena).try_alloc_current(size, align) {
            return ptr;
        }
    }

    // Current block is full. Check the GC trigger first — if it fires and
    // reclaims at least one fully-empty block (via `arena_reset_empty_blocks`),
    // we may be able to reuse that block instead of pushing a new one.
    //
    // Threshold pressure is paid through bounded mutator-assist work. A
    // completed assist cycle may reset blocks before we retry; an incomplete
    // cycle leaves the debt active for later host or allocator steps.
    //
    // NO ARENA BORROW IS LIVE HERE. See the function docs.
    note_gc_trigger_arena_borrow_depth();
    crate::gc::gc_check_trigger();

    {
        let _borrow = ArenaBorrowGuard::new();
        if let Some(ptr) = (*arena).try_alloc_after_gc(size, align) {
            return ptr;
        }
    }

    // A fresh block is needed. `reserve_arena_block` runs an emergency full
    // collection when the OS refuses memory, and that collection allocates into
    // the arenas exactly like the trigger above — so it gets the same treatment:
    // NO ARENA BORROW IS LIVE HERE either. (CodeRabbit caught this second path
    // on the first cut of #7022, where the reservation still happened inside
    // `alloc_fresh_block` under the borrow.)
    let fresh = reserve_arena_block_for(size, (*arena).generation);

    let _borrow = ArenaBorrowGuard::new();
    let idx = (*arena).install_reserved_block(fresh);
    (*arena)
        .try_block_alloc(idx, size, align)
        .expect("freshly installed block should have space")
}

// ---------------------------------------------------------------------------
// #7022 invariant instrumentation: "no `&mut Arena` borrow is live while the
// allocation-point GC trigger runs".
//
// Compiled ONLY under `cfg(test)`, so production allocation pays nothing. The
// unit tests in `arena::tests` read `gc_trigger_arena_borrow_depth()` after
// forcing an arena allocation past its current block; a refactor that puts the
// trigger back inside the borrow makes them red.
// ---------------------------------------------------------------------------

#[cfg(test)]
thread_local! {
    /// One-shot: make the next *injectable* block allocation report failure, so
    /// a test can drive `reserve_arena_block`'s emergency-reclaim path without
    /// needing the OS to actually refuse memory.
    static FORCE_BLOCK_ALLOC_FAILURE: Cell<bool> = const { Cell::new(false) };
    /// Number of `&mut Arena` borrows currently live inside `arena_cell_alloc`.
    static ARENA_BORROW_DEPTH: Cell<u32> = const { Cell::new(0) };
    /// `ARENA_BORROW_DEPTH` sampled immediately before the most recent
    /// `gc_check_trigger()` call made from `arena_cell_alloc`, and how many
    /// such calls have been made.
    static GC_TRIGGER_BORROW_DEPTH: Cell<u32> = const { Cell::new(u32::MAX) };
    static GC_TRIGGER_CALLS: Cell<u32> = const { Cell::new(0) };
}

/// RAII marker for a live `&mut Arena` borrow (test builds only).
pub(crate) struct ArenaBorrowGuard;

impl ArenaBorrowGuard {
    #[inline(always)]
    fn new() -> Self {
        #[cfg(test)]
        ARENA_BORROW_DEPTH.with(|d| d.set(d.get() + 1));
        ArenaBorrowGuard
    }
}

impl Drop for ArenaBorrowGuard {
    #[inline(always)]
    fn drop(&mut self) {
        #[cfg(test)]
        ARENA_BORROW_DEPTH.with(|d| d.set(d.get().saturating_sub(1)));
    }
}

/// Fixtures and the R-RELEASE-FREE assertion: arena borrows open on this thread.
#[cfg(test)]
pub(crate) fn arena_borrow_depth() -> u32 {
    ARENA_BORROW_DEPTH.with(Cell::get)
}

#[inline(always)]
fn note_gc_trigger_arena_borrow_depth() {
    #[cfg(test)]
    {
        let depth = ARENA_BORROW_DEPTH.with(Cell::get);
        GC_TRIGGER_BORROW_DEPTH.with(|d| d.set(depth));
        GC_TRIGGER_CALLS.with(|c| c.set(c.get() + 1));
    }
}

/// Arena-borrow depth observed at the most recent allocation-point GC trigger,
/// or `u32::MAX` if no trigger has been reached yet on this thread.
#[cfg(test)]
pub(crate) fn gc_trigger_arena_borrow_depth() -> u32 {
    GC_TRIGGER_BORROW_DEPTH.with(Cell::get)
}

/// How many allocation-point GC triggers `arena_cell_alloc` has reached.
#[cfg(test)]
pub(crate) fn gc_trigger_arena_calls() -> u32 {
    GC_TRIGGER_CALLS.with(Cell::get)
}

/// Arm the one-shot block-allocation failure consumed by
/// `reserve_arena_block`'s first attempt.
#[cfg(test)]
pub(crate) fn force_next_block_alloc_failure() {
    FORCE_BLOCK_ALLOC_FAILURE.with(|f| f.set(true));
}

#[cfg(test)]
pub(crate) fn reset_gc_trigger_arena_probe() {
    FORCE_BLOCK_ALLOC_FAILURE.with(|f| f.set(false));
    GC_TRIGGER_BORROW_DEPTH.with(|d| d.set(u32::MAX));
    GC_TRIGGER_CALLS.with(|c| c.set(0));
}

thread_local! {

    /// Cached running sum of `block.size` across every arena (general,
    /// longlived, old-gen), so `arena_total_bytes()` need not walk every block.
    /// `gc_check_trigger()` calls it on every `gc_malloc`, and the total almost never changes
    /// (only on fresh-block alloc and tombstone release). Maintained via deltas
    /// at the four mutation sites (ArenaCell::initialize initial block, fresh
    /// alloc into a tombstone slot or the end, and release inside
    /// `arena_reset_empty_blocks`).
    pub(crate) static ARENA_TOTAL_BYTES: crate::gc::TriggerInput<usize> = const { crate::gc::TriggerInput::new(0) };
}
crate::perry_thread_local! {
    /// Cached running sum of `block.offset` across the old-gen arena —
    /// the delta-maintained twin of `ARENA_TOTAL_BYTES` above, same
    /// rationale: `gc_budgeted_due_trigger()` reads the old-gen in-use
    /// total on every `gc_check_trigger` (i.e. every `gc_malloc` and
    /// every nursery block fill), and recomputing it walked every
    /// old-arena block each time — a linear-in-old-gen tax on every
    /// malloc-class allocation once the old gen holds real data.
    /// Mutation sites (each MUST maintain the delta):
    ///   - `Arena::try_block_alloc` / `try_block_alloc_excluding_pages`
    ///     (the only offset-advance funnel for `Arena::alloc`,
    ///     `alloc_excluding_pages`, and the fresh-block paths),
    ///   - `reset_region_to_zero` (generation-aware, reset.rs),
    ///   - the old-arena reclaim family in reset.rs
    ///     (`old_arena_reclaim_dead_blocks`,
    ///     `old_arena_reclaim_selected_dead_blocks`,
    ///     `OldArenaReclaimDeadBlocksState::process_block`) which zero
    ///     old block offsets on sweep/defrag.
    /// Block install/release paths don't touch it: fresh blocks start
    /// at offset 0 and blocks are only released after their offset
    /// was already zeroed. `old_gen_in_use_bytes()` (stats.rs)
    /// debug-asserts this cache against the O(blocks) recompute so a
    /// missed mutation site fails tests instead of silently skewing
    /// the OldReclaim trigger.
    pub(crate) static OLD_GEN_IN_USE_BYTES: crate::gc::TriggerInput<usize> = const { crate::gc::TriggerInput::new(0) };

}

// `ARENA` and `INLINE_STATE` below stay raw: they are NAMED `HotTls` fields
// (`arena`, `inline_state`) whose addresses `tls_hot::fill` reads through the
// providers further down, and a named field is one dependent load cheaper
// than a claimed slot. Their neighbours in this block were never migrated.
thread_local! {
    pub(crate) static ARENA: ArenaCell =
        const { ArenaCell::new(HeapGeneration::Nursery, HeapSpace::NurseryEden) };
}

crate::perry_thread_local! {

    /// Segregated long-lived arena (issue #179). Holds objects that are
    /// intentionally pinned for the lifetime of the program by explicit
    /// root scanners — `PARSE_KEY_CACHE` interned strings, class/object
    /// shape-cache `keys_array`s + their string element pointers. Keeping
    /// these out of the general arena prevents block-persistence
    /// cascades: without segregation, those long-lived allocations
    /// co-locate with the first few iterations' fresh parse output in
    /// general-arena block 0, block-persist marks every adjacent dead
    /// iter-0 object live, those dead objects' field values anchor
    /// fresh-block objects, and the "live set" snowballs.
    ///
    /// Longlived blocks are never reset by `arena_reset_empty_blocks` /
    /// `arena_reset_all_blocks_to_zero`, and are never fed into the
    /// inline bump allocator (no `INLINE_STATE` entanglement). Walkers
    /// still traverse them so mark/trace reach cached objects; root
    /// scanners (`scan_parse_roots`, `scan_shape_cache_roots`,
    /// `scan_transition_cache_roots`) keep them marked.
    pub(crate) static LONGLIVED_ARENA: ArenaCell =
        const { ArenaCell::new(HeapGeneration::Longlived, HeapSpace::Longlived) };

    /// Copying nursery survivor semispaces. At most one is the active
    /// from-space at the start of a copying minor GC; the other is reset
    /// and used as to-space for fresh Eden survivors.
    pub(crate) static SURVIVOR_ARENA_0: ArenaCell =
        const { ArenaCell::new(HeapGeneration::Nursery, HeapSpace::Survivor0) };
    pub(crate) static SURVIVOR_ARENA_1: ArenaCell =
        const { ArenaCell::new(HeapGeneration::Nursery, HeapSpace::Survivor1) };
    pub(crate) static ACTIVE_SURVIVOR: Cell<usize> = const { Cell::new(0) };

    /// Generational-GC old-generation arena (gen-GC Phase B).
    /// Holds objects PROMOTED from
    /// the nursery (= the existing `ARENA`, treated as nursery in
    /// the gen-GC model). Empty in Phase B — Phase C's minor GC
    /// will populate it via the evacuation path. Same `Arena`
    /// shape as the others; same walker / tracer integration so
    /// every existing pass already covers it once `arena_walk_*`
    /// extends to a third region.
    ///
    /// Old-arena blocks are never reset by `arena_reset_empty_blocks`
    /// (same lifetime contract as longlived blocks from the nursery
    /// reset path), and never feed the inline bump allocator. Full
    /// mark-sweep can reclaim completely dead old blocks through the
    /// dedicated old-arena reset/release path.
    pub(crate) static OLD_ARENA: ArenaCell =
        const { ArenaCell::new(HeapGeneration::Old, HeapSpace::Old) };

}

/// Native TLS storage with the same scoped access interface as the old
/// const-initialized LocalKey. It has no destructor or lazy-init metadata.
#[repr(transparent)]
pub(crate) struct InlineStateCell(UnsafeCell<InlineArenaState>);

impl InlineStateCell {
    pub(crate) fn with<R>(&self, f: impl FnOnce(&UnsafeCell<InlineArenaState>) -> R) -> R {
        f(&self.0)
    }

    pub(crate) fn try_with<R>(
        &self,
        f: impl FnOnce(&UnsafeCell<InlineArenaState>) -> R,
    ) -> Result<R, std::thread::AccessError> {
        // Like the old const LocalKey without Drop, this storage remains
        // available throughout thread teardown.
        Ok(self.with(f))
    }
}

crate::cteval!(pure);
/// Inline allocator state — a cache of the current arena block's
/// `(data, offset, size)` tuple, exposed via a stable pointer so
/// codegen can emit inline bump-allocate IR without going through
/// any function call or `LocalKey::with` wrapper.
///
/// `#[repr(C)]` on `InlineArenaState` keeps the field offsets stable
/// (data=0, offset=8, size=16). The codegen reads/writes these fields
/// directly via fixed GEPs, so changing the struct layout would
/// silently break every emitted `new ClassName()`.
#[cfg_attr(not(windows), unsafe(no_mangle))]
#[thread_local]
pub(crate) static PERRY_INLINE_ARENA_STATE: InlineStateCell =
    InlineStateCell(UnsafeCell::new(InlineArenaState {
        data: std::ptr::null_mut(),
        offset: 0,
        size: 0,
    }));

pub(crate) use PERRY_INLINE_ARENA_STATE as INLINE_STATE;

// --- #7469 hot-TLS address providers. See `crate::tls_hot`. ---

/// Address of this thread's `ARENA`. Resolving it once and caching it is what
/// lets the allocation path stop paying `_tlv_get_addr` per access.
pub(crate) fn arena_hot_addr() -> *mut u8 {
    ARENA.with(|a| a.get() as *mut u8)
}

/// Address of this thread's `INLINE_STATE`. `js_inline_arena_state` already
/// hands this same pointer to generated code, so caching it here adds no new
/// exposure.
pub(crate) fn inline_state_hot_addr() -> *mut u8 {
    INLINE_STATE.with(|s| s.get() as *mut u8)
}

/// This thread's nursery arena, one cached load instead of a TLS resolution.
#[inline(always)]
pub(crate) fn hot_arena() -> *mut Arena {
    crate::tls_hot::hot().arena as *mut Arena
}

/// This thread's inline bump-allocator state, one cached load instead of a TLS
/// resolution.
#[inline(always)]
pub(crate) fn hot_inline_state() -> *mut InlineArenaState {
    crate::tls_hot::hot().inline_state as *mut InlineArenaState
}

/// Delta-maintenance for `OLD_GEN_IN_USE_BYTES` — see the thread-local's
/// doc comment for the full mutation-site inventory.
///
/// Out of line (#10698): the write retires the GC trigger watermark, which is
/// a call, and this is reached from `Arena::try_block_alloc`'s old-gen arm —
/// inlined into every Eden allocation. A call site there, even on the arm
/// Eden never takes, moved the Eden bump path's register allocation.
#[inline(never)]
pub(crate) fn old_gen_in_use_bytes_add(delta: usize) {
    if delta == 0 {
        return;
    }
    OLD_GEN_IN_USE_BYTES.with(|c| c.set(c.get().saturating_add(delta)));
}

#[inline]
pub(crate) fn old_gen_in_use_bytes_sub(delta: usize) {
    if delta == 0 {
        return;
    }
    OLD_GEN_IN_USE_BYTES.with(|c| c.set(c.get().saturating_sub(delta)));
}

/// Allocation bytes held in this thread's recycled-block pool. Interior pages
/// may be nonresident; this is retained address space, not an RSS reading.
/// `PERRY_GC_CENSUS` reads it; nothing else should.
pub(crate) fn block_pool_bytes() -> usize {
    BLOCK_POOL_BYTES.with(Cell::get)
}

#[cfg(test)]
#[path = "block/reuse_window_tests.rs"]
mod reuse_window_tests;

#[cfg(test)]
mod const_tls_tests {
    use super::*;

    #[test]
    fn const_arena_storage_installs_the_original_initial_block_on_first_access() {
        std::thread::spawn(|| {
            ARENA.with(|cell| unsafe {
                assert!((*cell.0.get()).blocks.is_empty());
                let arena = &*cell.get();
                assert_eq!(arena.blocks.len(), 1);
                assert_eq!(arena.blocks.capacity(), 1);
                assert!(!arena.blocks[0].data.is_null());
                assert_eq!(arena.blocks[0].size, BLOCK_SIZE);
                assert_eq!(arena.blocks[0].offset, 0);
                let data = arena.blocks[0].data;
                assert_eq!((&*cell.get()).blocks[0].data, data);
            });
            OLD_ARENA.with(|cell| unsafe {
                assert!((*cell.0.get()).blocks.is_empty());
                let arena = &*cell.get();
                assert_eq!(arena.blocks.len(), 1);
                assert_eq!(arena.blocks.capacity(), 1);
                assert!(arena.blocks[0].data.is_null());
                assert_eq!(arena.blocks[0].size, 0);
            });
        })
        .join()
        .expect("const-initialized arenas must still tear down cleanly");
    }
}
