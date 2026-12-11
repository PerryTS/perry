use super::*;

/// Fast path for the common case where the entire arena is empty
/// after GC (every object dead). Resets every block's offset to 0,
/// clears the free list, sets `current = 0`, and resyncs the inline
/// state. Avoids the per-block tracking HashMap that
/// `arena_reset_empty_blocks` needs.
///
/// This is what makes tight `new ClassName()` loops competitive with
/// V8: when the workload allocates short-lived class instances and
/// nothing escapes, GC observes that all 700k+ objects from the
/// previous burst are dead and reclaims the entire arena in O(1).
pub fn arena_reset_all_blocks_to_zero() {
    let _heap_change = crate::gc::heap_generation::HeapChange::begin(
        crate::gc::heap_generation::HeapChangeKind::Sweep,
    );
    // Only the general arena is reset (issue #179). The longlived arena
    // holds cached data that must not be reclaimed.
    ARENA.with(|arena| unsafe {
        let arena = &mut *arena.get();
        for block in arena.blocks.iter_mut() {
            if block.extent_kind == super::region::Kind::LargeObject {
                continue;
            }
            block.clear_object_starts();
            block.offset = 0;
        }
        if !arena.blocks.iter().any(ArenaBlock::bump_target) {
            arena.install_fresh_block(BLOCK_SIZE);
        }
        let first = arena
            .blocks
            .iter()
            .position(ArenaBlock::bump_target)
            .unwrap_or(0);
        arena.set_current(first);
        // Free list is now invalid (all entries point into reset blocks).
        crate::gc::ARENA_FREE_LIST.with(|fl| fl.borrow_mut().clear());
        crate::gc::ARENA_FREE_LIST_NONEMPTY.with(|c| c.set(false));
        // Resync inline state to the bump block (offset 0, full size).
        INLINE_STATE.with(|s| {
            let inline = &mut *s.get();
            if !inline.data.is_null() {
                let block = &arena.blocks[arena.current];
                inline.data = block.data;
                inline.offset = 0;
                inline.size = super::inline::allocation_limit(block.data, 0, block.bump_end);
            }
        });
    });
}

/// Is layout-neutral from-space poisoning on? Parsed BY VALUE (#7993).
fn poison_fromspace_enabled() -> bool {
    use std::sync::OnceLock;
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *crate::once_init::get_or_init(&ENABLED, || {
        matches!(
            std::env::var("PERRY_GC_POISON_FROMSPACE").ok().as_deref(),
            Some("1") | Some("on") | Some("true")
        )
    })
}

/// Scribble every live byte of a retiring region with the quarantine's poison
/// word, IN PLACE — no detach, no hold, no `mprotect`, so the blocks recycle
/// into Eden exactly as they would have.
///
/// Only `[0, offset)` is touched: beyond the bump pointer there was never an
/// object, and writing there would dirty pages the allocator has not faulted
/// in yet, which would be a layout change of its own.
fn poison_region_in_place(arena: &mut Arena) {
    for block in arena.blocks.iter_mut() {
        if !block.bump_target() || block.offset == 0 {
            continue;
        }
        // SAFETY: `[data, data+offset)` is this block's allocated span, owned
        // by the arena and dead at this point in the flip.
        unsafe {
            let words = block.offset / 8;
            let p = block.data as *mut u64;
            for i in 0..words {
                // GC_STORE_AUDIT(POINTER_FREE): this dead from-space span
                // receives non-pointer diagnostic poison.
                p.add(i)
                    .write(crate::arena::quarantine::QUARANTINE_POISON_WORD);
            }
            let tail = block.offset % 8;
            let base = block.data as *mut u8;
            for i in 0..tail {
                // GC_STORE_AUDIT(POINTER_FREE): trailing dead bytes repeat
                // the non-pointer poison pattern.
                base.add(words * 8 + i).write(
                    (crate::arena::quarantine::QUARANTINE_POISON_WORD >> (8 * (i % 8))) as u8,
                );
            }
        }
    }
}

/// What a from-space reset does with each block's idle-cycle count.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DeadCycles {
    /// Survivor semispaces: start every block's count afresh.
    Clear,
    /// Eden: [`release_idle_eden_blocks`] has just counted this collection,
    /// and the reset must not erase what it counted.
    Keep,
}

fn reset_region_to_zero(arena: &mut Arena, dead_cycles: DeadCycles) -> (usize, usize) {
    crate::gc::heap_generation::debug_assert_heap_change_open();
    let mut reset_blocks = 0usize;
    let mut reusable_bytes = 0usize;
    for block in arena.blocks.iter_mut() {
        if block.data.is_null() || block.extent_kind == super::region::Kind::LargeObject {
            continue;
        }
        if block.offset != 0 {
            reset_blocks += 1;
            reusable_bytes = reusable_bytes.saturating_add(block.offset);
        }
        block.clear_object_starts();
        block.offset = 0;
        if dead_cycles == DeadCycles::Clear {
            block.dead_cycles = 0;
        }
    }
    // Delta-maintain the cached old-gen in-use counter. Only Eden and
    // the survivor semispaces are reset through here today, but this
    // takes any `&mut Arena` — keep the counter honest if an old-gen
    // caller ever appears.
    if arena.generation == HeapGeneration::Old {
        old_gen_in_use_bytes_sub(reusable_bytes);
    }
    // Slot 0 may hold a dedicated large extent; `point_eden_at_first_mapped_block`
    // still covers an all-tombstone prefix.
    let first = arena
        .blocks
        .iter()
        .position(ArenaBlock::bump_target)
        .unwrap_or(0);
    arena.set_current(first);
    (reset_blocks, reusable_bytes)
}

/// Reset the inactive survivor semispace before a copying minor starts.
pub(crate) fn copying_prepare_to_space() -> usize {
    let idx = inactive_survivor_index();
    with_survivor_arena_mut(idx, |arena| reset_region_to_zero(arena, DeadCycles::Clear)).0
}

/// Bytes currently allocated in the active survivor from-space.
pub(crate) fn copying_active_survivor_in_use_bytes() -> usize {
    let active = ACTIVE_SURVIVOR.with(|active| active.get());
    with_survivor_arena(active, |arena| {
        arena.blocks.iter().map(|b| b.offset).sum::<usize>()
    })
}

/// Bytes currently allocated in Eden plus the active survivor from-space.
/// O(1) between layout changes; see `arena/from_space.rs`.
pub(crate) use super::from_space::copying_from_space_in_use_bytes;

/// #7901: is `block_idx` inside the copying collector's from-space (Eden plus
/// the ACTIVE survivor semispace)? The inactive semispace is to-space and is
/// empty at sweep time, so it deliberately does not count.
#[inline]
pub(crate) fn block_in_copying_from_space(
    block_idx: usize,
    general_n: usize,
    active_survivor: &std::ops::Range<usize>,
) -> bool {
    block_idx < general_n || active_survivor.contains(&block_idx)
}

/// Global block indices of both survivor arenas (the region between the
/// general arena and the longlived arena).
pub(crate) fn survivor_block_index_range() -> std::ops::Range<usize> {
    let general_n = ARENA.with(|a| unsafe { (*a.get()).blocks.len() });
    let survivor0_n = SURVIVOR_ARENA_0.with(|a| unsafe { (*a.get()).blocks.len() });
    let survivor1_n = SURVIVOR_ARENA_1.with(|a| unsafe { (*a.get()).blocks.len() });
    general_n..general_n + survivor0_n + survivor1_n
}

pub(crate) fn active_survivor_block_index_range() -> std::ops::Range<usize> {
    let general_n = ARENA.with(|a| unsafe { (*a.get()).blocks.len() });
    let survivor0_n = SURVIVOR_ARENA_0.with(|a| unsafe { (*a.get()).blocks.len() });
    let survivor1_n = SURVIVOR_ARENA_1.with(|a| unsafe { (*a.get()).blocks.len() });
    match ACTIVE_SURVIVOR.with(|active| active.get()) {
        0 => general_n..general_n + survivor0_n,
        1 => general_n + survivor0_n..general_n + survivor0_n + survivor1_n,
        _ => general_n..general_n,
    }
}

/// Reset Eden and the active survivor from-space, then flip the survivor
/// roles so the to-space populated by the copying collector becomes active.
///
/// **This is the single site `PERRY_GC_PROTECT_FROMSPACE` gates** (#7154
/// tooling). With the knob on, the from-space blocks are quarantined instead of
/// recycled, so a stale pointer faults immediately; with it off — the default —
/// the branch below is not taken and this function behaves exactly as it always
/// has. No other reclaim path (the non-moving minor's `arena_reset_empty_blocks`,
/// the full mark-sweep, old-gen defrag) is affected by that knob.
pub(crate) fn copying_reset_from_spaces_and_flip() -> ArenaResetStats {
    crate::gc::heap_generation::debug_assert_heap_change_open();
    if protect_fromspace_enabled() {
        return copying_quarantine_from_spaces_and_flip();
    }
    // #7803: LAYOUT-NEUTRAL from-space poisoning, behind
    // `PERRY_GC_POISON_FROMSPACE=1`.
    //
    // Note what this function does NOT do: `reset_region_to_zero` resets
    // `block.offset`, it does not zero the bytes. Retired from-space therefore
    // keeps the dead objects intact until new allocations bump over them, and
    // THAT is why every existing instrument suppresses #7803:
    //
    //   unprotected  pages recycle into Eden, new objects overwrite the dead
    //                ones, and a stale pointer reads A DIFFERENT OBJECT ->
    //                property miss -> `undefined`. The failure.
    //   quarantined  pages are held out of Eden, nothing overwrites them, a
    //                stale pointer reads its own dead object, still intact,
    //                and the program is CORRECT. The suppression.
    //
    // So the quarantine does not fail to catch the bug by bad luck; it hides
    // it by construction, and `--debug-symbols` hides it for the same family
    // of reasons (a different layout reuses different bytes). Both of the
    // interventions that make #7803 vanish are LAYOUT interventions, while
    // four separate rooting fixes left it untouched.
    //
    // This mode changes no layout at all — same pages, same order, same
    // addresses, recycled at the same moment — and only scribbles the retired
    // bytes first. A stale read then finds the poison word rather than a
    // plausible object, which turns "wrong answer, cycles later, somewhere
    // else" into a value that names itself at the point of use
    // (`obj_type == QUARANTINE_POISON_OBJ_TYPE`).
    let poison = poison_fromspace_enabled();
    sync_inline_arena_state();
    let mut reset_blocks = 0usize;
    let mut reusable_bytes = 0usize;
    let mut released = ArenaResetStats::default();
    ARENA.with(|arena| unsafe {
        let arena = &mut *arena.get();
        if poison {
            poison_region_in_place(arena);
        }
        // #11736: before the reset erases which blocks the mutator touched.
        released = release_idle_eden_blocks(arena);
        let (blocks, bytes) = reset_region_to_zero(arena, DeadCycles::Keep);
        reset_blocks += blocks;
        reusable_bytes = reusable_bytes.saturating_add(bytes);
        point_eden_at_first_mapped_block(arena);
        crate::gc::ARENA_FREE_LIST.with(|fl| fl.borrow_mut().clear());
        crate::gc::ARENA_FREE_LIST_NONEMPTY.with(|c| c.set(false));
        INLINE_STATE.with(|s| {
            let inline = &mut *s.get();
            if !inline.data.is_null() {
                let block = &arena.blocks[arena.current];
                inline.data = block.data;
                inline.offset = block.offset;
                inline.size =
                    super::inline::allocation_limit(block.data, block.offset, block.bump_end);
            }
        });
    });

    let active = ACTIVE_SURVIVOR.with(|active| active.get());
    if poison {
        with_survivor_arena_mut(active, |a| {
            poison_region_in_place(a);
            (0usize, 0usize)
        });
    }
    let (blocks, bytes) = with_survivor_arena_mut(active, |arena| {
        reset_region_to_zero(arena, DeadCycles::Clear)
    });
    reset_blocks += blocks;
    reusable_bytes = reusable_bytes.saturating_add(bytes);
    ACTIVE_SURVIVOR.with(|active_cell| active_cell.set(1 - active));

    ArenaResetStats {
        reset_blocks,
        reusable_bytes,
        ..released
    }
}

/// Discard empty Eden pages before collector scratch reaches its high-water.
/// The existing idle count must precede this collection: nonmoving reset sets
/// it after resetting, so doing this in that reset would skip the reuse interval.
/// Advice keeps mappings, bitmaps, age and allocator accounting unchanged.
/// Call once at collection entry, never at each budgeted slice.
pub(crate) fn discard_previously_idle_eden_pages() -> usize {
    sync_inline_arena_state();
    ARENA.with(|cell| unsafe {
        let arena = &mut *cell.get();
        let current = arena.current;
        let keep_low = current.saturating_sub(4);
        let mut released = 0;
        for (i, block) in arena.blocks.iter_mut().enumerate() {
            if !block.data.is_null()
                && block.offset == 0
                && block.dead_cycles != 0
                && !block.idle_pages_discarded
                && !(keep_low..=current).contains(&i)
            {
                let bytes = super::block::discard_empty_block_pages(block);
                // Failed advice can retry; successful advice needs no second
                // syscall until a used block resets again.
                block.idle_pages_discarded = bytes != 0;
                released += bytes;
            }
        }
        released
    })
}

/// #11736: age Eden's blocks for a moving minor by the rule the non-moving
/// reclaim ages them, and release the ones idle for
/// [`GENERAL_DEALLOC_DEAD_CYCLES`] consecutive collections.
///
/// Without this the layout a collection leaves behind depended on which
/// collector ran. The non-moving reclaim releases an Eden block that two
/// collections in a row found empty; the moving minor's from-space reset
/// zeroed every count and kept every block. The whole-arena trigger re-arms
/// from `arena_total_bytes()`, so the same heap re-armed a block's worth higher
/// for every idle block the moving minor kept: 62 MB on TypeScript, where the
/// first collection after a full was a coin flip between the two collectors.
///
/// The count is of collections that found the block **idle** — not allocated
/// into since the previous collection, `offset == 0` on entry. A block the
/// mutator filled this cycle is the moving minor's working nursery: its count
/// starts over, so a steady copying workload, which fills the same blocks
/// every cycle, never releases or re-maps any of them. The window
/// `current-4..=current` is kept for the same reason the non-moving reclaim
/// keeps it: those are the blocks allocation is about to use again.
///
/// Must run before the reset, which is what erases `offset`. A released block
/// leaves the tombstone every walker already skips, through the same
/// pool-or-deallocate funnel and the same `ARENA_TOTAL_BYTES` delta as the
/// non-moving reclaim. The caller drops Eden's free list wholesale, so no
/// entry can point into a released block.
pub(super) fn release_idle_eden_blocks(arena: &mut Arena) -> ArenaResetStats {
    crate::gc::heap_generation::debug_assert_heap_change_open();
    debug_assert!(
        matches!(arena.space, HeapSpace::NurseryEden),
        "only Eden's idle blocks are aged by the moving minor"
    );
    let current = arena.current;
    let keep_low = current.saturating_sub(4);
    let mut stats = ArenaResetStats::default();
    for (i, block) in arena.blocks.iter_mut().enumerate() {
        if block.data.is_null() || block.extent_kind == super::region::Kind::LargeObject {
            continue;
        }
        if (keep_low..=current).contains(&i) || block.offset != 0 {
            block.dead_cycles = 0;
            continue;
        }
        block.dead_cycles = block.dead_cycles.saturating_add(1);
        if block.dead_cycles < GENERAL_DEALLOC_DEAD_CYCLES {
            continue;
        }
        let size = block.size;
        unregister_block_generation(block.data as usize, size);
        let release = release_arena_block(block.data, size);
        ARENA_TOTAL_BYTES.with(|total| total.set(total.get().saturating_sub(size)));
        stats.record_block_release(size, release);
        block.retire_extent();
        block.object_starts = super::BlockMeta::default();
        block.offset = 0;
        block.dead_cycles = 0;
    }
    if stats.removed_blocks > 0 && crate::gc::diagnostic_hooks::enabled() {
        eprintln!(
            "[gc-block-release] moving_minor removed {} idle Eden blocks ({} bytes): pooled={} bytes, deallocated={} bytes",
            stats.removed_blocks, stats.removed_bytes, stats.pooled_bytes, stats.deallocated_bytes
        );
    }
    stats
}

/// After a whole-Eden reset, point allocation at the first block that is still
/// mapped. `reset_region_to_zero` points it at slot 0, which a release may have
/// tombstoned; allocating there would map a fresh block while empty ones sit
/// behind it.
pub(super) fn point_eden_at_first_mapped_block(arena: &mut Arena) {
    if arena.blocks[arena.current].bump_target() {
        return;
    }
    match arena.blocks.iter().position(ArenaBlock::bump_target) {
        Some(first) => arena.set_current(first),
        // Only large extents remain mapped: never bump inside one.
        None if arena.blocks.iter().any(|block| !block.data.is_null()) => {
            arena.install_fresh_block(BLOCK_SIZE);
        }
        None => {}
    }
}

/// Reset arena blocks that have zero live objects after a GC sweep.
/// `live_block_data_ptrs` is the set of `block.data` pointers that
/// the sweep observed at least one live (marked or pinned) object in.
/// Any other block — i.e. one with `offset > 0` but no live objects —
/// is reclaimed by setting `offset = 0`. Free-list entries pointing
/// into the reset blocks are filtered out so the next allocation
/// doesn't hand back a stale slot in a region the inline allocator
/// is about to overwrite.
///
/// This is the load-bearing optimization that makes the inline bump
/// allocator perform competitively with V8 on tight `new` loops:
/// without it, every iteration page-faults through fresh memory once
/// the working set crosses ~64MB; with it, GC reclaims empty blocks
/// in place and the inline allocator keeps reusing the same ~8MB
/// arena block forever.
pub fn arena_reset_empty_blocks(block_has_live: &[bool]) -> ArenaResetStats {
    crate::gc::heap_generation::debug_assert_heap_change_open();
    let n_live = block_has_live.iter().filter(|&&b| b).count();
    let n_total = block_has_live.len();
    // Issue #179: only reset general-arena blocks. Longlived-arena blocks
    // (global indices >= general arena block count) are never reclaimed;
    // they hold cached data whose addresses we've handed out to
    // root-tracked caches.
    ARENA.with(|arena| unsafe {
        let arena = &mut *arena.get();
        let mut reset_block_ranges: Vec<(usize, usize, usize)> = Vec::new();
        // Issue #73: never reset the current block or the four blocks
        // immediately before it. Those are the most recent allocation
        // targets — they contain freshly-allocated objects whose
        // handles LLVM may still be holding in caller-saved registers
        // that the conservative scan didn't capture. Resetting them
        // overwrites those handles' backing stores on the very next
        // allocation and the rest of the program reads garbage.
        // Older blocks are safer: allocations there happened multiple
        // GC cycles ago and any still-live handle would have been
        // re-loaded from a stack slot by now.
        let current = arena.current;
        let keep_low = current.saturating_sub(4);
        for (i, block) in arena.blocks.iter_mut().enumerate() {
            // Tombstoned slot (gen-GC Phase C4b-δ): block was
            // deallocated on a prior cycle. Nothing to reset.
            if block.data.is_null() || block.extent_kind == super::region::Kind::LargeObject {
                continue;
            }
            let live = block_has_live.get(i).copied().unwrap_or(false);
            if block.offset == 0 {
                // Already empty before this cycle's sweep — let the
                // dealloc-candidate loop below decide whether to
                // increment `dead_cycles` (offset==0 + outside
                // recent window ⇒ candidate). Don't write dead_cycles
                // here: the dealloc loop is the single source of
                // truth and clearing here would defeat its accumulation.
                continue;
            }
            if live {
                // Live this cycle — dealloc loop sees offset != 0
                // (post-reset still nonzero) and resets dead_cycles=0.
                continue;
            }
            // Recent block — skip this cycle's reset decision.
            // The `keep_low..=current` window matches
            // `BLOCK_PERSIST_WINDOW` on the GC side: these are the
            // blocks where LLVM caller-saved registers might still
            // hold a freshly-allocated handle the conservative scan
            // couldn't capture (issues #43 / #44). Resetting them
            // overwrites those handles' backing stores on the very
            // next allocation.
            if i >= keep_low && i <= current {
                continue;
            }
            // Issue #179: reset OLD observed-dead blocks immediately.
            // The two-cycle grace that used to live here (issue #73)
            // was a blanket safety margin, but for blocks outside the
            // `keep_low..=current` window the register-miss risk has
            // already closed — any allocation whose handle was in a
            // caller-saved reg has been re-loaded from a stable slot
            // (or the register has been repurposed and the handle is
            // gone entirely) by the time 1+ GC cycles have passed.
            // Holding these blocks for an extra cycle just delayed
            // RSS reclaim by a full GC step on memory-pressured
            // workloads like `bench_json_roundtrip`, where the first
            // time a middle block surfaces as dead is often the last
            // time GC fires before the benchmark ends (total bytes
            // allocated ÷ adaptive step ≈ 3-4 cycles). Recent blocks
            // (`keep_low..=current`) still get the full "never reset"
            // protection above, which is where the scan-miss risk
            // actually lives.
            reset_block_ranges.push((block.data as usize, block.size, block.offset));
            block.clear_object_starts();
            block.offset = 0;
            // Don't write dead_cycles — the dealloc-candidate loop
            // below sees offset==0 + outside-recent-window and
            // increments accordingly. Just-reset blocks therefore
            // start their dead-cycle countdown from this cycle.
        }
        if !reset_block_ranges.is_empty() {
            // Filter the free list: remove entries pointing into any
            // reset block. The bump allocator will overwrite those
            // slots, so the free list must not hand them back.
            crate::gc::ARENA_FREE_LIST.with(|fl| {
                let mut fl = fl.borrow_mut();
                fl.retain(|&(ptr, _)| {
                    let p = ptr as usize;
                    !reset_block_ranges
                        .iter()
                        .any(|&(base, size, _)| p >= base && p < base + size)
                });
                if fl.is_empty() {
                    crate::gc::ARENA_FREE_LIST_NONEMPTY.with(|c| c.set(false));
                }
            });
        }

        // Gen-GC Phase C4b-δ: release fully-idle blocks from arena
        // accounting. A block becomes a release candidate when:
        //   - it's not the current allocator target
        //   - it's outside the `keep_low..=current` register-miss
        //     window (already excluded from reset above for the
        //     same reason — the conservative-scan caller-saved-reg
        //     risk),
        //   - its offset is zero (no active allocations — either
        //     reset this cycle or never used since the prior reset),
        //   - it's not already a tombstone.
        // Each candidate's `dead_cycles` increments per cycle; once
        // it reaches `DEALLOC_DEAD_CYCLES`, we offer the underlying
        // allocation to the bounded recycled pool (or call `dealloc`
        // when the pool refuses it) and leave a null/zero tombstone in the Vec
        // so block-index semantics stay stable for the rest of the
        // GC cycle. Future allocations preferentially reuse
        // tombstoned slots (`Arena::alloc`'s slow path) before
        // pushing new entries onto the Vec, so the index space
        // stays bounded even on workloads that churn nursery blocks.
        //
        // Threshold tuning: 2 cycles. A block resets on cycle N
        // (`dead_cycles=1` after this loop), and on cycle N+1 either
        // gets reused (offset > 0, dead_cycles back to 0) or stays
        // idle (`dead_cycles=2` ⇒ release). Two cycles is the
        // minimum that gives the bump allocator one cycle to reuse
        // a freshly-reset block before declaring it truly idle —
        // catches the `bench_json_roundtrip` case (only 2-3 GCs
        // per run) while still letting tight allocation loops keep
        // hot blocks alive across consecutive resets.
        const DEALLOC_DEAD_CYCLES: u32 = 2;
        let mut removed_ranges: Vec<(usize, usize)> = Vec::new();
        let mut release_stats = ArenaResetStats::default();
        for (i, block) in arena.blocks.iter_mut().enumerate() {
            if block.data.is_null() || block.extent_kind == super::region::Kind::LargeObject {
                continue;
            }
            if i == current {
                block.dead_cycles = 0;
                continue;
            }
            if i >= keep_low && i <= current {
                block.dead_cycles = 0;
                continue;
            }
            if block.offset != 0 {
                block.dead_cycles = 0;
                continue;
            }
            block.dead_cycles += 1;
            if block.dead_cycles >= DEALLOC_DEAD_CYCLES {
                let base = block.data as usize;
                let size = block.size;
                unregister_block_generation(base, size);
                removed_ranges.push((base, size));
                let release = release_arena_block(block.data, block.size);
                release_stats.record_block_release(size, release);
                ARENA_TOTAL_BYTES.with(|t| t.set(t.get().saturating_sub(block.size)));
                block.retire_extent();
                block.object_starts = super::BlockMeta::default();
                block.offset = 0;
                block.dead_cycles = 0;
            }
        }
        let reset_blocks = reset_block_ranges.len();
        let reusable_bytes: usize = reset_block_ranges
            .iter()
            .filter(|&&(base, _, _)| {
                !removed_ranges
                    .iter()
                    .any(|&(removed_base, _)| removed_base == base)
            })
            .map(|&(_, _, used)| used)
            .sum();
        let stats = ArenaResetStats {
            reset_blocks,
            reusable_bytes,
            ..release_stats
        };

        if !removed_ranges.is_empty() {
            // Drop free-list entries pointing into removed blocks — whether
            // pooled or unmapped, they no longer belong to this arena.
            crate::gc::ARENA_FREE_LIST.with(|fl| {
                let mut fl = fl.borrow_mut();
                fl.retain(|&(ptr, _)| {
                    let p = ptr as usize;
                    !removed_ranges
                        .iter()
                        .any(|&(base, size)| p >= base && p < base + size)
                });
                if fl.is_empty() {
                    crate::gc::ARENA_FREE_LIST_NONEMPTY.with(|c| c.set(false));
                }
            });
            if crate::gc::diagnostic_hooks::enabled() {
                eprintln!(
                    "[gc-block-release] removed {} blocks ({} bytes): pooled={} bytes, deallocated={} bytes",
                    stats.removed_blocks,
                    stats.removed_bytes,
                    stats.pooled_bytes,
                    stats.deallocated_bytes
                );
            }
        }

        if reset_block_ranges.is_empty() && removed_ranges.is_empty() {
            stats
        } else {
            // Walk back the `current` index to the first reset block —
            // i.e., one with `offset == 0`. Skip tombstones (data.is_null())
            // — the inline allocator can't bump from a released slot.
            // If we just picked the first block with any free space we'd
            // land on the live block that still has 80 bytes left at the
            // end (not enough for a 96-byte class instance), and the next
            // alloc would push a fresh block. The reset blocks are the
            // whole point of this routine — make sure we actually use one.
            let mut new_current = arena.current;
            for (i, block) in arena.blocks.iter().enumerate() {
                if !block.data.is_null() && block.offset == 0 {
                    new_current = i;
                    break;
                }
            }
            // If `new_current` ended up pointing at a tombstone (the only
            // remaining offset==0 entries are released slots), keep
            // `arena.current` where it was — the next `Arena::alloc` slow
            // path will tombstone-reuse a slot and update `current` then.
            if !arena.blocks[new_current].data.is_null() {
                arena.set_current(new_current);
            }
            let _ = (n_live, n_total);
            INLINE_STATE.with(|s| {
                let inline = &mut *s.get();
                if !inline.data.is_null() {
                    let block = &arena.blocks[arena.current];
                    if !block.data.is_null() {
                        inline.data = block.data;
                        inline.offset = block.offset;
                        inline.size = super::inline::allocation_limit(block.data, block.offset, block.bump_end);
                    }
                }
            });
            stats
        }
    })
}

const GENERAL_DEALLOC_DEAD_CYCLES: u32 = 2;

fn filter_free_list_ranges(ranges: &[(usize, usize)]) {
    crate::gc::heap_generation::debug_assert_heap_change_open();
    if ranges.is_empty() {
        return;
    }
    crate::gc::ARENA_FREE_LIST.with(|fl| {
        let mut fl = fl.borrow_mut();
        fl.retain(|&(ptr, _)| {
            let p = ptr as usize;
            !ranges
                .iter()
                .any(|&(base, size)| p >= base && p < base.saturating_add(size))
        });
        if fl.is_empty() {
            crate::gc::ARENA_FREE_LIST_NONEMPTY.with(|c| c.set(false));
        }
    });
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum GeneralResetSubphase {
    Reset,
    Deallocate,
    Finish,
    Done,
}

/// Why a general-arena block was not released this cycle. Empty eden capacity
/// is the largest single piece of arena slack on the compiled claude-code TUI
/// (51-56 blocks holding 1-9 MB of objects), and `PERRY_GC_DIAG=1` could say
/// only that the blocks were still there. One counter per guard says which
/// guard is actually holding them.
#[derive(Clone, Copy, Default)]
struct GeneralDeallocDiag {
    examined: usize,
    no_snapshot: usize,
    snapshot_moved: usize,
    keep_window: usize,
    has_live: usize,
    in_use: usize,
    aging: usize,
    released: usize,
}

enum DeallocReject {
    NoSnapshot,
    SnapshotMoved,
    KeepWindow,
    HasLive,
    InUse,
    Aging,
}

pub(crate) struct ArenaResetEmptyBlocksState {
    block_has_live: Vec<bool>,
    snapshots: Vec<ArenaBlockSnapshot>,
    subphase: GeneralResetSubphase,
    cursor: usize,
    changed: bool,
    reset_ranges: Vec<(usize, usize, usize)>,
    removed_ranges: Vec<(usize, usize)>,
    stats: ArenaResetStats,
    diag: GeneralDeallocDiag,
}

impl ArenaResetEmptyBlocksState {
    pub(crate) fn new(block_has_live: &[bool], snapshots: &[ArenaBlockSnapshot]) -> Self {
        Self {
            block_has_live: block_has_live.to_vec(),
            snapshots: snapshots.to_vec(),
            subphase: GeneralResetSubphase::Reset,
            cursor: 0,
            changed: false,
            reset_ranges: Vec::new(),
            removed_ranges: Vec::new(),
            stats: ArenaResetStats::default(),
            diag: GeneralDeallocDiag::default(),
        }
    }

    pub(crate) fn step(&mut self, budget: usize) -> bool {
        let mut remaining = budget;
        let mut free_list_ranges = Vec::new();

        while remaining > 0 {
            match self.subphase {
                GeneralResetSubphase::Reset => {
                    let general_n = ARENA.with(|arena| unsafe { (*arena.get()).blocks.len() });
                    if self.cursor >= general_n {
                        self.cursor = 0;
                        self.subphase = GeneralResetSubphase::Deallocate;
                        continue;
                    }
                    if let Some((base, size, used)) = self.process_reset_block(self.cursor) {
                        self.reset_ranges.push((base, size, used));
                        free_list_ranges.push((base, size));
                    }
                    self.cursor += 1;
                    remaining -= 1;
                }
                GeneralResetSubphase::Deallocate => {
                    let general_n = ARENA.with(|arena| unsafe { (*arena.get()).blocks.len() });
                    if self.cursor >= general_n {
                        self.cursor = 0;
                        self.subphase = GeneralResetSubphase::Finish;
                        continue;
                    }
                    if let Some((base, size, release)) = self.process_dealloc_block(self.cursor) {
                        self.removed_ranges.push((base, size));
                        self.stats.record_block_release(size, release);
                        free_list_ranges.push((base, size));
                    }
                    self.cursor += 1;
                    remaining -= 1;
                }
                GeneralResetSubphase::Finish => {
                    self.finish();
                    self.subphase = GeneralResetSubphase::Done;
                    break;
                }
                GeneralResetSubphase::Done => break,
            }
        }

        filter_free_list_ranges(&free_list_ranges);
        self.subphase == GeneralResetSubphase::Done
    }

    pub(crate) fn stats(&self) -> ArenaResetStats {
        self.stats
    }

    fn process_reset_block(&mut self, block_idx: usize) -> Option<(usize, usize, usize)> {
        crate::gc::heap_generation::debug_assert_heap_change_open();
        let snapshot = self.snapshots.get(block_idx).copied().unwrap_or_default();
        if snapshot.data == 0 {
            return None;
        }

        ARENA.with(|arena| unsafe {
            let arena = &mut *arena.get();
            let current = arena.current;
            let keep_low = current.saturating_sub(4);
            let block = arena.blocks.get_mut(block_idx)?;
            if block.extent_kind == super::region::Kind::LargeObject
                || block.data.is_null()
                || block.data as usize != snapshot.data
                || block.size != snapshot.size
                || block.offset != snapshot.offset
            {
                return None;
            }
            if block.offset == 0
                || self.block_has_live.get(block_idx).copied().unwrap_or(false)
                || (block_idx >= keep_low && block_idx <= current)
            {
                return None;
            }

            let base = block.data as usize;
            let size = block.size;
            let used = block.offset;
            block.clear_object_starts();
            block.offset = 0;
            self.changed = true;
            Some((base, size, used))
        })
    }

    fn process_dealloc_block(
        &mut self,
        block_idx: usize,
    ) -> Option<(usize, usize, ArenaBlockRelease)> {
        self.diag.examined += 1;
        let outcome = self.dealloc_block_inner(block_idx);
        match &outcome {
            Ok(_) => self.diag.released += 1,
            Err(DeallocReject::NoSnapshot) => self.diag.no_snapshot += 1,
            Err(DeallocReject::SnapshotMoved) => self.diag.snapshot_moved += 1,
            Err(DeallocReject::KeepWindow) => self.diag.keep_window += 1,
            Err(DeallocReject::HasLive) => self.diag.has_live += 1,
            Err(DeallocReject::InUse) => self.diag.in_use += 1,
            Err(DeallocReject::Aging) => self.diag.aging += 1,
        }
        outcome.ok()
    }

    fn dealloc_block_inner(
        &mut self,
        block_idx: usize,
    ) -> Result<(usize, usize, ArenaBlockRelease), DeallocReject> {
        crate::gc::heap_generation::debug_assert_heap_change_open();
        let snapshot = self.snapshots.get(block_idx).copied().unwrap_or_default();
        if snapshot.data == 0 {
            return Err(DeallocReject::NoSnapshot);
        }

        ARENA.with(|arena| unsafe {
            let arena = &mut *arena.get();
            let current = arena.current;
            let keep_low = current.saturating_sub(4);
            let Some(block) = arena.blocks.get_mut(block_idx) else {
                return Err(DeallocReject::NoSnapshot);
            };
            if block.data.is_null()
                || block.data as usize != snapshot.data
                || block.size != snapshot.size
            {
                return Err(DeallocReject::SnapshotMoved);
            }
            if block_idx == current || (block_idx >= keep_low && block_idx <= current) {
                block.dead_cycles = 0;
                return Err(DeallocReject::KeepWindow);
            }
            if self.block_has_live.get(block_idx).copied().unwrap_or(false) {
                block.dead_cycles = 0;
                return Err(DeallocReject::HasLive);
            }
            if block.offset != 0 {
                block.dead_cycles = 0;
                return Err(DeallocReject::InUse);
            }

            block.dead_cycles = block.dead_cycles.saturating_add(1);
            if block.dead_cycles < GENERAL_DEALLOC_DEAD_CYCLES {
                return Err(DeallocReject::Aging);
            }

            let base = block.data as usize;
            let size = block.size;
            unregister_block_generation(base, size);
            let release = release_arena_block(block.data, block.size);
            ARENA_TOTAL_BYTES.with(|total| total.set(total.get().saturating_sub(size)));
            block.retire_extent();
            block.object_starts = super::BlockMeta::default();
            block.offset = 0;
            block.dead_cycles = 0;
            self.changed = true;
            Ok((base, size, release))
        })
    }

    fn finish(&mut self) {
        let reusable_bytes: usize = self
            .reset_ranges
            .iter()
            .filter(|&&(base, _, _)| {
                !self
                    .removed_ranges
                    .iter()
                    .any(|&(removed_base, _)| removed_base == base)
            })
            .map(|&(_, _, used)| used)
            .sum();

        self.stats = ArenaResetStats {
            reset_blocks: self.reset_ranges.len(),
            reusable_bytes,
            ..self.stats
        };

        if crate::gc::diagnostic_hooks::enabled() && self.diag.examined > 0 {
            let d = self.diag;
            eprintln!(
                "[gc-general-reclaim] examined={} released={} rejected: no_snapshot={} \
                 snapshot_moved={} keep_window={} has_live={} in_use={} aging={}",
                d.examined,
                d.released,
                d.no_snapshot,
                d.snapshot_moved,
                d.keep_window,
                d.has_live,
                d.in_use,
                d.aging,
            );
        }
        if !self.changed {
            return;
        }

        // #11842: a budgeted sweep reaches this step after mutator windows, in
        // which codegen's inline allocator bumped its own copy of the current
        // block's offset. Store that offset into the block before `current`
        // moves below, or what it placed there since the last store lies past
        // the block's recorded fill, and the block's next fill overwrites it.
        super::sync_inline_arena_state();
        ARENA.with(|arena| unsafe {
            let arena = &mut *arena.get();
            let mut new_current = arena.current;
            for (i, block) in arena.blocks.iter().enumerate() {
                if !block.data.is_null() && block.offset == 0 {
                    new_current = i;
                    break;
                }
            }
            if arena
                .blocks
                .get(new_current)
                .map(|block| !block.data.is_null())
                .unwrap_or(false)
            {
                arena.set_current(new_current);
            }
            INLINE_STATE.with(|s| {
                let inline = &mut *s.get();
                if !inline.data.is_null() {
                    if let Some(block) = arena.blocks.get(arena.current) {
                        if !block.data.is_null() {
                            inline.data = block.data;
                            inline.offset = block.offset;
                            inline.size = super::inline::allocation_limit(
                                block.data,
                                block.offset,
                                block.bump_end,
                            );
                        }
                    }
                }
            });
        });
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RegionReclaimSubphase {
    Reclaim,
    Finish,
    Done,
}

struct SurvivorArenaReclaimState {
    arena_idx: usize,
    block_start: usize,
    block_has_live: Vec<bool>,
    snapshots: Vec<ArenaBlockSnapshot>,
    cursor: usize,
    subphase: RegionReclaimSubphase,
    changed: bool,
    stats: ArenaResetStats,
}

impl SurvivorArenaReclaimState {
    fn new(
        arena_idx: usize,
        block_start: usize,
        block_has_live: &[bool],
        snapshots: &[ArenaBlockSnapshot],
    ) -> Self {
        Self {
            arena_idx,
            block_start,
            block_has_live: block_has_live.to_vec(),
            snapshots: snapshots.to_vec(),
            cursor: 0,
            subphase: RegionReclaimSubphase::Reclaim,
            changed: false,
            stats: ArenaResetStats::default(),
        }
    }

    fn step(&mut self, budget: usize) -> bool {
        let mut remaining = budget;
        while remaining > 0 {
            match self.subphase {
                RegionReclaimSubphase::Reclaim => {
                    let block_count =
                        with_survivor_arena(self.arena_idx, |arena| arena.blocks.len());
                    if self.cursor >= block_count {
                        self.subphase = RegionReclaimSubphase::Finish;
                        continue;
                    }
                    self.process_block(self.cursor);
                    self.cursor += 1;
                    remaining -= 1;
                }
                RegionReclaimSubphase::Finish => {
                    self.finish();
                    self.subphase = RegionReclaimSubphase::Done;
                    break;
                }
                RegionReclaimSubphase::Done => break,
            }
        }
        self.subphase == RegionReclaimSubphase::Done
    }

    fn process_block(&mut self, local_idx: usize) {
        crate::gc::heap_generation::debug_assert_heap_change_open();
        let global_idx = self.block_start + local_idx;
        let snapshot = self.snapshots.get(global_idx).copied().unwrap_or_default();
        if snapshot.data == 0 {
            return;
        }

        with_survivor_arena_mut(self.arena_idx, |arena| {
            let keep_idx = arena
                .blocks
                .get(arena.current)
                .filter(|block| !block.data.is_null())
                .map(|_| arena.current)
                .or_else(|| {
                    arena
                        .blocks
                        .iter()
                        .enumerate()
                        .find(|(_, block)| !block.data.is_null())
                        .map(|(i, _)| i)
                });
            let Some(block) = arena.blocks.get_mut(local_idx) else {
                return;
            };
            if block.data.is_null()
                || block.data as usize != snapshot.data
                || block.size != snapshot.size
                || block.offset != snapshot.offset
            {
                return;
            }
            if self
                .block_has_live
                .get(global_idx)
                .copied()
                .unwrap_or(false)
            {
                block.dead_cycles = 0;
                return;
            }

            let used = block.offset;
            if used != 0 {
                self.stats.reset_blocks = self.stats.reset_blocks.saturating_add(1);
            }
            block.clear_object_starts();
            block.offset = 0;
            block.dead_cycles = 0;
            self.changed = true;

            if Some(local_idx) == keep_idx {
                self.stats.reusable_bytes = self.stats.reusable_bytes.saturating_add(used);
                return;
            }

            let base = block.data as usize;
            let size = block.size;
            unregister_block_generation(base, size);
            let release = release_arena_block(block.data, block.size);
            ARENA_TOTAL_BYTES.with(|total| total.set(total.get().saturating_sub(size)));
            block.retire_extent();
            block.object_starts = super::BlockMeta::default();
            block.offset = 0;
            block.dead_cycles = 0;
            self.stats.record_block_release(size, release);
        });
    }

    fn finish(&mut self) {
        if !self.changed {
            return;
        }
        with_survivor_arena_mut(self.arena_idx, |arena| {
            if let Some((idx, _)) = arena
                .blocks
                .iter()
                .enumerate()
                .find(|(_, block)| !block.data.is_null() && block.offset == 0)
            {
                arena.set_current(idx);
            } else if arena
                .blocks
                .get(arena.current)
                .map(|block| block.data.is_null())
                .unwrap_or(true)
            {
                if let Some((idx, _)) = arena
                    .blocks
                    .iter()
                    .enumerate()
                    .find(|(_, block)| !block.data.is_null())
                {
                    arena.set_current(idx);
                }
            }
        });
    }
}

pub(crate) struct SurvivorArenaReclaimDeadBlocksState {
    state0: SurvivorArenaReclaimState,
    state1: SurvivorArenaReclaimState,
    active: usize,
    stats: ArenaResetStats,
}

impl SurvivorArenaReclaimDeadBlocksState {
    /// `bases`: the region bases `snapshots` was taken with (R-SNAPSHOT-INDEX).
    pub(crate) fn new(
        block_has_live: &[bool],
        snapshots: &[ArenaBlockSnapshot],
        bases: super::ArenaIndexBases,
    ) -> Self {
        Self {
            state0: SurvivorArenaReclaimState::new(0, bases.survivor0, block_has_live, snapshots),
            state1: SurvivorArenaReclaimState::new(
                1,
                bases.survivor1,
                block_has_live,
                snapshots,
            ),
            active: 0,
            stats: ArenaResetStats::default(),
        }
    }

    pub(crate) fn step(&mut self, budget: usize) -> bool {
        if budget == 0 {
            return false;
        }
        match self.active {
            0 => {
                let before = self.state0.stats;
                let finished = self.state0.step(budget);
                self.stats = self.add_delta(self.stats, before, self.state0.stats);
                if finished {
                    self.active = 1;
                }
                false
            }
            1 => {
                let before = self.state1.stats;
                let finished = self.state1.step(budget);
                self.stats = self.add_delta(self.stats, before, self.state1.stats);
                if finished {
                    self.active = 2;
                    return true;
                }
                false
            }
            _ => true,
        }
    }

    pub(crate) fn stats(&self) -> ArenaResetStats {
        self.stats
    }

    fn add_delta(
        &self,
        mut total: ArenaResetStats,
        before: ArenaResetStats,
        after: ArenaResetStats,
    ) -> ArenaResetStats {
        total.reset_blocks = total
            .reset_blocks
            .saturating_add(after.reset_blocks.saturating_sub(before.reset_blocks));
        total.reusable_bytes = total
            .reusable_bytes
            .saturating_add(after.reusable_bytes.saturating_sub(before.reusable_bytes));
        total.deallocated_blocks = total.deallocated_blocks.saturating_add(
            after
                .deallocated_blocks
                .saturating_sub(before.deallocated_blocks),
        );
        total.deallocated_bytes = total.deallocated_bytes.saturating_add(
            after
                .deallocated_bytes
                .saturating_sub(before.deallocated_bytes),
        );
        total.removed_blocks = total
            .removed_blocks
            .saturating_add(after.removed_blocks.saturating_sub(before.removed_blocks));
        total.removed_bytes = total
            .removed_bytes
            .saturating_add(after.removed_bytes.saturating_sub(before.removed_bytes));
        total.pooled_blocks = total
            .pooled_blocks
            .saturating_add(after.pooled_blocks.saturating_sub(before.pooled_blocks));
        total.pooled_bytes = total
            .pooled_bytes
            .saturating_add(after.pooled_bytes.saturating_sub(before.pooled_bytes));
        total
    }
}

/// #9772: a compaction that evacuates pages and then releases nothing is
/// indistinguishable, from the outside, from one that had nothing to do. These
/// count why each TARGETED old block survived its reclaim, so an unproductive
/// pass names its own obstacle instead of costing a pause silently.
#[derive(Clone, Copy, Default)]
struct OldReclaimDiag {
    targeted: usize,
    no_snapshot: usize,
    snapshot_moved: usize,
    has_live: usize,
    released: usize,
    released_bytes: usize,
}

pub(crate) struct OldArenaReclaimDeadBlocksState {
    block_has_live: Vec<bool>,
    snapshots: Vec<ArenaBlockSnapshot>,
    /// R-SNAPSHOT-INDEX: the old arena's base in `snapshots`.
    old_block_start: usize,
    selected_old_blocks: Option<crate::fast_hash::PtrHashSet<usize>>,
    cursor: usize,
    subphase: RegionReclaimSubphase,
    changed: bool,
    stats: ArenaResetStats,
    diag: OldReclaimDiag,
    targeted_mode: bool,
}

impl OldArenaReclaimDeadBlocksState {
    pub(crate) fn new_full(
        block_has_live: &[bool],
        snapshots: &[ArenaBlockSnapshot],
        old_block_start: usize,
    ) -> Self {
        Self::new(block_has_live, snapshots, None, old_block_start)
    }

    pub(crate) fn new_selected(
        block_has_live: &[bool],
        snapshots: &[ArenaBlockSnapshot],
        selected_old_blocks: &crate::fast_hash::PtrHashSet<usize>,
        old_block_start: usize,
    ) -> Self {
        Self::new(
            block_has_live,
            snapshots,
            Some(selected_old_blocks.clone()),
            old_block_start,
        )
    }

    fn new(
        block_has_live: &[bool],
        snapshots: &[ArenaBlockSnapshot],
        selected_old_blocks: Option<crate::fast_hash::PtrHashSet<usize>>,
        old_block_start: usize,
    ) -> Self {
        Self {
            block_has_live: block_has_live.to_vec(),
            snapshots: snapshots.to_vec(),
            old_block_start,
            targeted_mode: selected_old_blocks.is_some(),
            selected_old_blocks,
            cursor: 0,
            subphase: RegionReclaimSubphase::Reclaim,
            changed: false,
            stats: ArenaResetStats::default(),
            diag: OldReclaimDiag::default(),
        }
    }

    pub(crate) fn step(&mut self, budget: usize) -> bool {
        let mut remaining = budget;
        while remaining > 0 {
            match self.subphase {
                RegionReclaimSubphase::Reclaim => {
                    let block_count =
                        OLD_ARENA.with(|arena| unsafe { (*arena.get()).blocks.len() });
                    if self.cursor >= block_count {
                        self.subphase = RegionReclaimSubphase::Finish;
                        continue;
                    }
                    self.process_block(self.cursor);
                    self.cursor += 1;
                    remaining -= 1;
                }
                RegionReclaimSubphase::Finish => {
                    self.finish();
                    if crate::gc::diagnostic_hooks::enabled() && self.targeted_mode {
                        let d = self.diag;
                        eprintln!(
                            "[gc-old-block-reclaim] targeted={} released={} released_bytes={} \
                             kept: has_live={} snapshot_moved={} no_snapshot={} \
                             pooled_bytes={} deallocated_bytes={}",
                            d.targeted,
                            d.released,
                            d.released_bytes,
                            d.has_live,
                            d.snapshot_moved,
                            d.no_snapshot,
                            self.stats.pooled_bytes,
                            self.stats.deallocated_bytes,
                        );
                    }
                    OLD_GEN_RECLAIM_REUSABLE_BYTES
                        .with(|bytes| bytes.set(self.stats.reusable_bytes));
                    OLD_GEN_RECLAIM_POOLED_BYTES.with(|bytes| bytes.set(self.stats.pooled_bytes));
                    OLD_GEN_RECLAIM_RETURNED_BYTES
                        .with(|bytes| bytes.set(self.stats.deallocated_bytes));
                    self.subphase = RegionReclaimSubphase::Done;
                    break;
                }
                RegionReclaimSubphase::Done => break,
            }
        }
        self.subphase == RegionReclaimSubphase::Done
    }

    pub(crate) fn stats(&self) -> ArenaResetStats {
        self.stats
    }

    fn process_block(&mut self, local_idx: usize) {
        crate::gc::heap_generation::debug_assert_heap_change_open();
        let block_idx = self.old_block_start + local_idx;
        if self
            .selected_old_blocks
            .as_ref()
            .is_some_and(|selected| !selected.contains(&block_idx))
        {
            return;
        }

        self.diag.targeted += 1;
        let snapshot = self.snapshots.get(block_idx).copied().unwrap_or_default();
        if snapshot.data == 0 {
            self.diag.no_snapshot += 1;
            return;
        }

        let diag = &mut self.diag;
        let block_has_live = &self.block_has_live;
        let changed = &mut self.changed;
        let stats = &mut self.stats;
        OLD_ARENA.with(|arena| unsafe {
            let arena = &mut *arena.get();
            let original_current = arena.current;
            let Some(block) = arena.blocks.get_mut(local_idx) else {
                diag.no_snapshot += 1;
                return;
            };
            if block.data.is_null()
                || block.data as usize != snapshot.data
                || block.size != snapshot.size
                || block.offset != snapshot.offset
            {
                diag.snapshot_moved += 1;
                return;
            }
            if block_has_live.get(block_idx).copied().unwrap_or(false) {
                diag.has_live += 1;
                block.dead_cycles = 0;
                return;
            }
            diag.released += 1;
            diag.released_bytes += block.size;

            let base = block.data as usize;
            let size = block.size;
            let used = block.offset;
            let first_page = generation_page_for_addr(base);
            let last_page = generation_page_for_addr(base + size - 1);
            unregister_old_block_range(first_page, last_page);
            // #7437: this block's bytes are being recycled; any swept hole
            // recorded inside it must not be handed out again. #11505: the
            // list is threaded through those holes, so they are unlinked
            // here, before anything reuses or releases the bytes. Only a
            // block the last rebuild listed a hole in can hold one.
            if std::mem::take(&mut block.old_free_holes) {
                crate::gc::old_free_filter_range(base, size);
            }

            if used != 0 {
                stats.reset_blocks = stats.reset_blocks.saturating_add(1);
            }
            block.clear_object_starts();
            block.offset = 0;
            block.dead_cycles = 0;
            old_gen_in_use_bytes_sub(used);
            *changed = true;

            if local_idx == original_current {
                stats.reusable_bytes = stats.reusable_bytes.saturating_add(used);
                return;
            }

            unregister_block_generation(base, size);
            let release = release_arena_block(block.data, block.size);
            ARENA_TOTAL_BYTES.with(|total| total.set(total.get().saturating_sub(size)));
            block.retire_extent();
            block.object_starts = super::BlockMeta::default();
            block.offset = 0;
            block.dead_cycles = 0;
            stats.record_block_release(size, release);
        });
    }

    fn finish(&mut self) {
        if !self.changed {
            return;
        }
        OLD_ARENA.with(|arena| unsafe {
            let arena = &mut *arena.get();
            if let Some((idx, _)) = arena.blocks.iter().enumerate().find(|(_, block)| {
                !block.data.is_null()
                    && block.offset == 0
                    && block.extent_kind != super::region::Kind::LargeObject
            }) {
                arena.set_current(idx);
            } else if arena
                .blocks
                .get(arena.current)
                .map(|block| block.data.is_null())
                .unwrap_or(true)
            {
                if let Some((idx, _)) = arena.blocks.iter().enumerate().find(|(_, block)| {
                    !block.data.is_null() && block.extent_kind != super::region::Kind::LargeObject
                }) {
                    arena.set_current(idx);
                }
            }
        });
    }
}

pub(crate) fn old_arena_reclaim_dead_blocks(block_has_live: &[bool]) -> ArenaResetStats {
    crate::gc::heap_generation::debug_assert_heap_change_open();
    let old_block_start = longlived_end();
    let stats = OLD_ARENA.with(|arena| unsafe {
        let arena = &mut *arena.get();
        let original_current = arena.current;
        let mut stats = ArenaResetStats::default();
        let mut changed = false;

        for (i, block) in arena.blocks.iter_mut().enumerate() {
            if block.data.is_null() {
                continue;
            }

            let block_idx = old_block_start + i;
            if block_has_live.get(block_idx).copied().unwrap_or(false) {
                block.dead_cycles = 0;
                continue;
            }

            let base = block.data as usize;
            let size = block.size;
            let used = block.offset;
            let first_page = generation_page_for_addr(base);
            let last_page = generation_page_for_addr(base + size - 1);
            unregister_old_block_range(first_page, last_page);
            // #7437: this block's bytes are being recycled; any swept hole
            // recorded inside it must not be handed out again. #11505: the
            // list is threaded through those holes, so they are unlinked
            // here, before anything reuses or releases the bytes. Only a
            // block the last rebuild listed a hole in can hold one.
            if std::mem::take(&mut block.old_free_holes) {
                crate::gc::old_free_filter_range(base, size);
            }

            if used != 0 {
                stats.reset_blocks = stats.reset_blocks.saturating_add(1);
            }
            block.clear_object_starts();
            block.offset = 0;
            block.dead_cycles = 0;
            old_gen_in_use_bytes_sub(used);
            changed = true;

            // Keep the current old allocation target mapped and reusable.
            // Arena::alloc assumes `current` points at a non-tombstone block.
            if i == original_current {
                stats.reusable_bytes = stats.reusable_bytes.saturating_add(used);
                continue;
            }

            unregister_block_generation(base, size);
            let release = release_arena_block(block.data, block.size);
            ARENA_TOTAL_BYTES.with(|total| total.set(total.get().saturating_sub(size)));
            block.retire_extent();
            block.object_starts = super::BlockMeta::default();
            block.offset = 0;
            block.dead_cycles = 0;
            stats.record_block_release(size, release);
        }

        if changed {
            if let Some((idx, _)) = arena.blocks.iter().enumerate().find(|(_, block)| {
                !block.data.is_null()
                    && block.offset == 0
                    && block.extent_kind != super::region::Kind::LargeObject
            }) {
                arena.set_current(idx);
            } else if arena
                .blocks
                .get(arena.current)
                .map(|block| block.data.is_null())
                .unwrap_or(true)
            {
                if let Some((idx, _)) = arena.blocks.iter().enumerate().find(|(_, block)| {
                    !block.data.is_null() && block.extent_kind != super::region::Kind::LargeObject
                }) {
                    arena.set_current(idx);
                }
            }
        }

        stats
    });

    OLD_GEN_RECLAIM_REUSABLE_BYTES.with(|bytes| bytes.set(stats.reusable_bytes));
    OLD_GEN_RECLAIM_POOLED_BYTES.with(|bytes| bytes.set(stats.pooled_bytes));
    OLD_GEN_RECLAIM_RETURNED_BYTES.with(|bytes| bytes.set(stats.deallocated_bytes));
    stats
}

pub(crate) fn old_arena_reclaim_selected_dead_blocks(
    block_has_live: &[bool],
    selected_old_blocks: &crate::fast_hash::PtrHashSet<usize>,
) -> ArenaResetStats {
    crate::gc::heap_generation::debug_assert_heap_change_open();
    if selected_old_blocks.is_empty() {
        return ArenaResetStats::default();
    }

    let old_block_start = longlived_end();
    let stats = OLD_ARENA.with(|arena| unsafe {
        let arena = &mut *arena.get();
        let original_current = arena.current;
        let mut stats = ArenaResetStats::default();
        let mut changed = false;

        for (i, block) in arena.blocks.iter_mut().enumerate() {
            if block.data.is_null() {
                continue;
            }

            let block_idx = old_block_start + i;
            if !selected_old_blocks.contains(&block_idx) {
                continue;
            }
            if block_has_live.get(block_idx).copied().unwrap_or(false) {
                block.dead_cycles = 0;
                continue;
            }

            let base = block.data as usize;
            let size = block.size;
            let used = block.offset;
            let first_page = generation_page_for_addr(base);
            let last_page = generation_page_for_addr(base + size - 1);
            unregister_old_block_range(first_page, last_page);
            // #7437: this block's bytes are being recycled; any swept hole
            // recorded inside it must not be handed out again. #11505: the
            // list is threaded through those holes, so they are unlinked
            // here, before anything reuses or releases the bytes. Only a
            // block the last rebuild listed a hole in can hold one.
            if std::mem::take(&mut block.old_free_holes) {
                crate::gc::old_free_filter_range(base, size);
            }

            if used != 0 {
                stats.reset_blocks = stats.reset_blocks.saturating_add(1);
            }
            block.clear_object_starts();
            block.offset = 0;
            block.dead_cycles = 0;
            old_gen_in_use_bytes_sub(used);
            changed = true;

            if i == original_current {
                stats.reusable_bytes = stats.reusable_bytes.saturating_add(used);
                continue;
            }

            unregister_block_generation(base, size);
            let release = release_arena_block(block.data, block.size);
            ARENA_TOTAL_BYTES.with(|total| total.set(total.get().saturating_sub(size)));
            block.retire_extent();
            block.object_starts = super::BlockMeta::default();
            block.offset = 0;
            block.dead_cycles = 0;
            stats.record_block_release(size, release);
        }

        if changed {
            if let Some((idx, _)) = arena.blocks.iter().enumerate().find(|(_, block)| {
                !block.data.is_null()
                    && block.offset == 0
                    && block.extent_kind != super::region::Kind::LargeObject
            }) {
                arena.set_current(idx);
            } else if arena
                .blocks
                .get(arena.current)
                .map(|block| block.data.is_null())
                .unwrap_or(true)
            {
                if let Some((idx, _)) = arena.blocks.iter().enumerate().find(|(_, block)| {
                    !block.data.is_null() && block.extent_kind != super::region::Kind::LargeObject
                }) {
                    arena.set_current(idx);
                }
            }
        }

        stats
    });

    OLD_GEN_RECLAIM_REUSABLE_BYTES.with(|bytes| bytes.set(stats.reusable_bytes));
    OLD_GEN_RECLAIM_POOLED_BYTES.with(|bytes| bytes.set(stats.pooled_bytes));
    OLD_GEN_RECLAIM_RETURNED_BYTES.with(|bytes| bytes.set(stats.deallocated_bytes));
    stats
}

fn reclaim_dead_survivor_arena_blocks(
    arena_idx: usize,
    block_start: usize,
    block_has_live: &[bool],
) -> ArenaResetStats {
    crate::gc::heap_generation::debug_assert_heap_change_open();
    with_survivor_arena_mut(arena_idx, |arena| {
        let keep_idx = arena
            .blocks
            .get(arena.current)
            .filter(|block| !block.data.is_null())
            .map(|_| arena.current)
            .or_else(|| {
                arena
                    .blocks
                    .iter()
                    .enumerate()
                    .find(|(_, block)| {
                        !block.data.is_null()
                            && block.extent_kind != super::region::Kind::LargeObject
                    })
                    .map(|(i, _)| i)
            });
        let mut stats = ArenaResetStats::default();
        let mut changed = false;

        for (i, block) in arena.blocks.iter_mut().enumerate() {
            if block.data.is_null() {
                continue;
            }

            let block_idx = block_start + i;
            if block_has_live.get(block_idx).copied().unwrap_or(false) {
                block.dead_cycles = 0;
                continue;
            }

            let used = block.offset;
            if used != 0 {
                stats.reset_blocks = stats.reset_blocks.saturating_add(1);
            }
            block.clear_object_starts();
            block.offset = 0;
            block.dead_cycles = 0;
            changed = true;

            // Keep one allocation target per survivor semispace mapped so
            // Arena::alloc never observes a tombstoned current block.
            if Some(i) == keep_idx {
                stats.reusable_bytes = stats.reusable_bytes.saturating_add(used);
                continue;
            }

            let base = block.data as usize;
            let size = block.size;
            unregister_block_generation(base, size);
            let release = release_arena_block(block.data, block.size);
            ARENA_TOTAL_BYTES.with(|total| total.set(total.get().saturating_sub(size)));
            block.retire_extent();
            block.object_starts = super::BlockMeta::default();
            block.offset = 0;
            block.dead_cycles = 0;
            stats.record_block_release(size, release);
        }

        if changed {
            if let Some((idx, _)) = arena.blocks.iter().enumerate().find(|(_, block)| {
                !block.data.is_null()
                    && block.offset == 0
                    && block.extent_kind != super::region::Kind::LargeObject
            }) {
                arena.set_current(idx);
            } else if arena
                .blocks
                .get(arena.current)
                .map(|block| block.data.is_null())
                .unwrap_or(true)
            {
                if let Some((idx, _)) = arena.blocks.iter().enumerate().find(|(_, block)| {
                    !block.data.is_null() && block.extent_kind != super::region::Kind::LargeObject
                }) {
                    arena.set_current(idx);
                }
            }
        }

        stats
    })
}

pub(crate) fn survivor_arena_reclaim_dead_blocks(block_has_live: &[bool]) -> ArenaResetStats {
    let general_n = ARENA.with(|a| unsafe { (*a.get()).blocks.len() });
    let survivor0_n = SURVIVOR_ARENA_0.with(|a| unsafe { (*a.get()).blocks.len() });
    let stats0 = reclaim_dead_survivor_arena_blocks(0, general_n, block_has_live);
    let stats1 = reclaim_dead_survivor_arena_blocks(1, general_n + survivor0_n, block_has_live);
    ArenaResetStats {
        reset_blocks: stats0.reset_blocks.saturating_add(stats1.reset_blocks),
        reusable_bytes: stats0.reusable_bytes.saturating_add(stats1.reusable_bytes),
        removed_blocks: stats0.removed_blocks.saturating_add(stats1.removed_blocks),
        removed_bytes: stats0.removed_bytes.saturating_add(stats1.removed_bytes),
        pooled_blocks: stats0.pooled_blocks.saturating_add(stats1.pooled_blocks),
        pooled_bytes: stats0.pooled_bytes.saturating_add(stats1.pooled_bytes),
        deallocated_blocks: stats0
            .deallocated_blocks
            .saturating_add(stats1.deallocated_blocks),
        deallocated_bytes: stats0
            .deallocated_bytes
            .saturating_add(stats1.deallocated_bytes),
    }
}
