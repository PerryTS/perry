use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ArenaWalkOrder {
    BlockIndex,
    Address,
}

#[derive(Clone, Copy)]
struct ArenaWalkBlock {
    data: usize,
    offset: usize,
    size: usize,
    block_idx: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ArenaBlockSnapshot {
    pub(crate) data: usize,
    pub(crate) offset: usize,
    pub(crate) size: usize,
    /// The block is dedicated large storage (a young leaf extent in the
    /// general arena), a property of the block rather than of each object.
    pub(crate) large_storage: bool,
}

/// Resumable arena object walker used by the GC cycle state machine.
///
/// The cursor owns block base pointers and offsets gathered by
/// `ArenaObjectCursorBuilder`, then yields at most one walkable GC object per
/// `next()` call. It deliberately does not hold a borrow into any arena TLS
/// slot across calls.
pub(crate) struct ArenaObjectCursor {
    blocks: ArenaObjectCursorBlocks,
    current_block: Option<ArenaWalkBlock>,
    block_pos: usize,
    offset: usize,
    finished: bool,
    /// Global block indices this cursor never enters (#10182 block-granular
    /// sweep). Empty for every other walker.
    skip_blocks: Vec<bool>,
}

enum ArenaObjectCursorBlocks {
    BlockIndex(Vec<ArenaWalkBlock>),
    Address(std::collections::btree_map::IntoValues<usize, ArenaWalkBlock>),
}

pub(crate) struct ArenaObjectCursorBuilder {
    order: ArenaWalkOrder,
    blocks: Vec<ArenaWalkBlock>,
    address_blocks: std::collections::BTreeMap<usize, ArenaWalkBlock>,
    initialized: bool,
    region_lengths: [usize; ARENA_CURSOR_REGION_COUNT],
    region_bases: [usize; ARENA_CURSOR_REGION_COUNT],
    region: usize,
    block_pos: usize,
}

const ARENA_CURSOR_REGION_COUNT: usize = 5;
const ARENA_CURSOR_GENERAL: usize = 0;
const ARENA_CURSOR_SURVIVOR0: usize = 1;
const ARENA_CURSOR_SURVIVOR1: usize = 2;
const ARENA_CURSOR_LONGLIVED: usize = 3;
const ARENA_CURSOR_OLD: usize = 4;

impl ArenaObjectCursorBuilder {
    pub(crate) fn new(order: ArenaWalkOrder) -> Self {
        Self {
            order,
            blocks: Vec::new(),
            address_blocks: std::collections::BTreeMap::new(),
            initialized: false,
            region_lengths: [0; ARENA_CURSOR_REGION_COUNT],
            region_bases: [0; ARENA_CURSOR_REGION_COUNT],
            region: 0,
            block_pos: 0,
        }
    }

    pub(crate) fn step(&mut self, remaining: &mut usize) -> Option<ArenaObjectCursor> {
        if *remaining == 0 {
            return None;
        }
        if !self.initialized {
            self.initialize();
        }

        while *remaining > 0 && self.region < ARENA_CURSOR_REGION_COUNT {
            let region = self.region;
            let block_pos = self.block_pos;
            let block_idx = self.region_bases[region] + block_pos;

            self.block_pos += 1;
            *remaining -= 1;

            if let Some(block) = snapshot_cursor_block(region, block_pos, block_idx) {
                self.push_block(block);
            }

            while self.region < ARENA_CURSOR_REGION_COUNT
                && self.block_pos >= self.region_lengths[self.region]
            {
                self.region += 1;
                self.block_pos = 0;
            }
        }

        if self.region >= ARENA_CURSOR_REGION_COUNT {
            return Some(ArenaObjectCursor {
                blocks: self.finish_blocks(),
                current_block: None,
                block_pos: 0,
                offset: 0,
                finished: false,
                skip_blocks: Vec::new(),
            });
        }

        None
    }

    fn initialize(&mut self) {
        sync_inline_arena_state();

        let general_n = ARENA.with(|a| unsafe { (*a.get()).blocks.len() });
        let survivor0_n = SURVIVOR_ARENA_0.with(|a| unsafe { (*a.get()).blocks.len() });
        let survivor1_n = SURVIVOR_ARENA_1.with(|a| unsafe { (*a.get()).blocks.len() });
        let longlived_n = LONGLIVED_ARENA.with(|a| unsafe { (*a.get()).blocks.len() });
        let old_n = OLD_ARENA.with(|a| unsafe { (*a.get()).blocks.len() });

        self.region_lengths = [general_n, survivor0_n, survivor1_n, longlived_n, old_n];
        self.region_bases = [
            0,
            general_n,
            general_n + survivor0_n,
            general_n + survivor0_n + survivor1_n,
            general_n + survivor0_n + survivor1_n + longlived_n,
        ];
        self.initialized = true;

        while self.region < ARENA_CURSOR_REGION_COUNT && self.region_lengths[self.region] == 0 {
            self.region += 1;
        }
    }

    fn push_block(&mut self, block: ArenaWalkBlock) {
        match self.order {
            ArenaWalkOrder::BlockIndex => self.blocks.push(block),
            ArenaWalkOrder::Address => {
                self.address_blocks.insert(block.data, block);
            }
        }
    }

    fn finish_blocks(&mut self) -> ArenaObjectCursorBlocks {
        match self.order {
            ArenaWalkOrder::BlockIndex => {
                ArenaObjectCursorBlocks::BlockIndex(std::mem::take(&mut self.blocks))
            }
            ArenaWalkOrder::Address => ArenaObjectCursorBlocks::Address(
                std::mem::take(&mut self.address_blocks).into_values(),
            ),
        }
    }
}

fn snapshot_cursor_block(
    region: usize,
    block_pos: usize,
    block_idx: usize,
) -> Option<ArenaWalkBlock> {
    let block = match region {
        ARENA_CURSOR_GENERAL => ARENA.with(|arena| unsafe {
            let blocks = &(*arena.get()).blocks;
            blocks.get(block_pos).map(snapshot_block_fields)
        }),
        ARENA_CURSOR_SURVIVOR0 => SURVIVOR_ARENA_0.with(|arena| unsafe {
            let blocks = &(*arena.get()).blocks;
            blocks.get(block_pos).map(snapshot_block_fields)
        }),
        ARENA_CURSOR_SURVIVOR1 => SURVIVOR_ARENA_1.with(|arena| unsafe {
            let blocks = &(*arena.get()).blocks;
            blocks.get(block_pos).map(snapshot_block_fields)
        }),
        ARENA_CURSOR_LONGLIVED => LONGLIVED_ARENA.with(|arena| unsafe {
            let blocks = &(*arena.get()).blocks;
            blocks.get(block_pos).map(snapshot_block_fields)
        }),
        ARENA_CURSOR_OLD => OLD_ARENA.with(|arena| unsafe {
            let blocks = &(*arena.get()).blocks;
            blocks.get(block_pos).map(snapshot_block_fields)
        }),
        _ => None,
    }?;

    if block.data == 0 {
        return None;
    }

    Some(ArenaWalkBlock { block_idx, ..block })
}

fn snapshot_block_fields(block: &ArenaBlock) -> ArenaWalkBlock {
    ArenaWalkBlock {
        data: block.data as usize,
        offset: block.offset,
        size: block.size,
        block_idx: 0,
    }
}

impl ArenaObjectCursor {
    pub(crate) fn new(order: ArenaWalkOrder) -> Self {
        let mut builder = ArenaObjectCursorBuilder::new(order);
        let mut remaining = usize::MAX;
        builder
            .step(&mut remaining)
            .expect("unbounded arena cursor build must complete")
    }

    /// Keep blocks that can contain remembered parents. Generation, not arena
    /// ownership, is authoritative: a promoting block is already old while
    /// still in Eden or a survivor arena. Unknown/mixed ranges remain in the
    /// walk, and global block indices still match the full-cycle census.
    pub(crate) fn new_remembered_parents() -> Self {
        let mut cursor = Self::new(ArenaWalkOrder::BlockIndex);
        if let ArenaObjectCursorBlocks::BlockIndex(blocks) = &mut cursor.blocks {
            blocks.retain(|block| {
                !matches!(
                    uniform_heap_generation(block.data, block.data + block.offset),
                    Some(HeapGeneration::Nursery | HeapGeneration::Longlived)
                )
            });
        }
        cursor
    }

    pub(crate) fn next_budgeted(&mut self, remaining: &mut usize) -> Option<(*mut u8, usize)> {
        use crate::gc::GcHeader;

        while self.ensure_current_block() {
            let block = self
                .current_block
                .expect("current block exists after ensure_current_block");
            while self.offset < block.offset {
                let aligned = (self.offset + 7) & !7;
                if aligned >= block.offset {
                    break;
                }

                if *remaining == 0 {
                    return None;
                }
                *remaining -= 1;

                let header_ptr = (block.data + aligned) as *mut u8;
                let header = header_ptr as *const GcHeader;
                unsafe {
                    let total_size = (*header).size as usize;
                    if total_size == 0 || total_size > block.size {
                        break;
                    }
                    self.offset = aligned + total_size;
                    let obj_type = (*header).obj_type;
                    if crate::gc::gc_type_is_arena_walkable(obj_type) {
                        return Some((header_ptr, block.block_idx));
                    }
                }
            }

            self.current_block = None;
            self.offset = 0;
        }

        None
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.finished
    }

    /// Hand out the next whole block as `(global block index, data, offset,
    /// size)`, snapshotted exactly as `next_budgeted` would walk it, for a
    /// caller that parses the block itself (#10182). Honours `set_skip_blocks`.
    /// Only valid at a block boundary ([`Self::at_block_boundary`]); `None`
    /// once the cursor is exhausted.
    pub(crate) fn next_whole_block(&mut self) -> Option<(usize, usize, usize, usize)> {
        debug_assert!(self.at_block_boundary());
        if !self.ensure_current_block() {
            return None;
        }
        let block = self.current_block.take()?;
        self.offset = 0;
        Some((block.block_idx, block.data, block.offset, block.size))
    }

    /// No block has been entered by `next_budgeted` (the start of the walk, or
    /// the point right after a block was exhausted).
    pub(crate) fn at_block_boundary(&self) -> bool {
        self.current_block.is_none() && self.offset == 0
    }

    /// Never enter the blocks whose global index is set in `skip` (#10182).
    /// Must be installed before the first `next`; a block the cursor is
    /// already inside is not affected.
    pub(crate) fn set_skip_blocks(&mut self, skip: Vec<bool>) {
        self.skip_blocks = skip;
    }

    /// Never enter a snapshotted block for which `skip(data, end)` holds,
    /// where `[data, end)` is the block's allocated extent. Replaces any
    /// earlier skip set. Block-index order only; an address-ordered cursor is
    /// left as it is.
    pub(crate) fn skip_blocks_where(&mut self, mut skip: impl FnMut(usize, usize) -> bool) {
        let ArenaObjectCursorBlocks::BlockIndex(blocks) = &self.blocks else {
            return;
        };
        let Some(max_idx) = blocks.iter().map(|block| block.block_idx).max() else {
            return;
        };
        let mut set = vec![false; max_idx + 1];
        for block in blocks {
            set[block.block_idx] = skip(block.data, block.data + block.offset);
        }
        self.skip_blocks = set;
    }

    pub(crate) fn next(&mut self) -> Option<(*mut u8, usize)> {
        let mut remaining = usize::MAX;
        self.next_budgeted(&mut remaining)
    }

    fn ensure_current_block(&mut self) -> bool {
        if self.current_block.is_some() {
            return true;
        }
        loop {
            self.current_block = match &mut self.blocks {
                ArenaObjectCursorBlocks::BlockIndex(blocks) => {
                    let block = blocks.get(self.block_pos).copied();
                    if block.is_some() {
                        self.block_pos += 1;
                    }
                    block
                }
                ArenaObjectCursorBlocks::Address(blocks) => blocks.next(),
            };
            let Some(block) = self.current_block else {
                self.finished = true;
                return false;
            };
            if !self
                .skip_blocks
                .get(block.block_idx)
                .copied()
                .unwrap_or(false)
            {
                return true;
            }
            self.current_block = None;
        }
    }
}

/// GCCONC slice 3: drop every block's TAMS when a cycle ends. Only blocks the
/// inline bump entered while the cycle marked hold one; the read of word 0 of
/// every other block writes nothing.
///
/// R-YOUNG-CLEAN-END (TRIGFULL1): when the cycle held the young space outside
/// (`young_out`, a budgeted full), a young block also drops its mark bits: that
/// full's sweep never walked it, so no bit set in it during the cycle was
/// consumed, and a stale one would read "already traced" to the next full.
pub(crate) fn clear_cycle_tams(young_out: bool) {
    #[cfg(test)]
    let young_out = young_out && !YOUNG_CLEAN_END_SABOTAGED.with(std::cell::Cell::get);
    let clear = |arena: &Arena, young: bool| {
        for block in &arena.blocks {
            if block.data.is_null() {
                continue;
            }
            let bits = super::MarkBits::of(block.data as usize);
            if young && block_is_young(block) {
                unsafe { bits.clear_young_cycle() };
            } else {
                unsafe { bits.clear_tams() };
            }
        }
    };
    let _ = ARENA.try_with(|arena| unsafe { clear(&*arena.get(), young_out) });
    let _ = SURVIVOR_ARENA_0.try_with(|arena| unsafe { clear(&*arena.get(), young_out) });
    let _ = SURVIVOR_ARENA_1.try_with(|arena| unsafe { clear(&*arena.get(), young_out) });
    let _ = LONGLIVED_ARENA.try_with(|arena| unsafe { clear(&*arena.get(), false) });
    let _ = OLD_ARENA.try_with(|arena| unsafe { clear(&*arena.get(), false) });
}

/// R-BASELINE-MARKED (TRIGFULL1): the bytes at or above TAMS in every block
/// that is not young: what was bumped into an old block, or turned old as a
/// whole (an Eden block promoted in place, a retagged young-large extent),
/// after the open full's snapshot. Read at the full's publish, before
/// `clear_cycle_tams`. Young blocks hold their TAMS for R-YOUNG-OUT and are
/// not old bytes.
pub(crate) fn old_bytes_above_tams() -> usize {
    sync_inline_arena_state();
    let mut born = 0usize;
    let mut walk = |arena: &Arena| {
        for block in &arena.blocks {
            if block.data.is_null() || block_is_young(block) {
                continue;
            }
            let tams = unsafe { super::MarkBits::of(block.data as usize).tams() };
            let top = block.data as usize + block.offset;
            if tams != 0 && tams < top {
                born += top - tams;
            }
        }
    };
    ARENA.with(|arena| unsafe { walk(&*arena.get()) });
    SURVIVOR_ARENA_0.with(|arena| unsafe { walk(&*arena.get()) });
    SURVIVOR_ARENA_1.with(|arena| unsafe { walk(&*arena.get()) });
    LONGLIVED_ARENA.with(|arena| unsafe { walk(&*arena.get()) });
    OLD_ARENA.with(|arena| unsafe { walk(&*arena.get()) });
    born
}

#[cfg(test)]
thread_local! {
    /// Sabotage for the R-YOUNG-CLEAN-END fixture: a young-out cycle ends
    /// without dropping its young blocks' mark bits.
    pub(crate) static YOUNG_CLEAN_END_SABOTAGED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// Sabotage arm of the R-YOUNG-OUT fixtures: the young blocks drop the TAMS
/// `young_out_of_cycle` gave them, so the rest of the cycle judges young
/// objects by their mark bits.
#[cfg(test)]
pub(crate) fn young_judged_for_tests() {
    let judged = |arena: &Arena| {
        for block in &arena.blocks {
            if !block.data.is_null() && block_is_young(block) {
                unsafe { super::MarkBits::of(block.data as usize).clear_tams() };
            }
        }
    };
    ARENA.with(|arena| unsafe { judged(&*arena.get()) });
    SURVIVOR_ARENA_0.with(|arena| unsafe { judged(&*arena.get()) });
    SURVIVOR_ARENA_1.with(|arena| unsafe { judged(&*arena.get()) });
}

/// A block a copying minor judges: Eden, a survivor space or a young-large
/// extent (generation `Nursery` in the page metadata).
#[inline]
fn block_is_young(block: &ArenaBlock) -> bool {
    super::classify_heap_generation(block.data as usize) == HeapGeneration::Nursery
}

/// R-YOUNG-OUT (TRIGFULL1): in the snapshot pause of a budgeted full, every
/// young block (Eden, both survivor spaces, young-large extents) takes its
/// first object as its TAMS, so the young space reads live to the whole cycle
/// and the full neither marks, traces nor sweeps it. Old blocks and the
/// longlived arena stay inside the full. One word per young block.
pub(crate) fn young_out_of_cycle() {
    sync_inline_arena_state();
    let out = |arena: &Arena| {
        for block in &arena.blocks {
            if !block.data.is_null() && block_is_young(block) {
                unsafe { super::MarkBits::of(block.data as usize).young_out(block.data as usize) };
            }
        }
    };
    ARENA.with(|arena| unsafe { out(&*arena.get()) });
    SURVIVOR_ARENA_0.with(|arena| unsafe { out(&*arena.get()) });
    SURVIVOR_ARENA_1.with(|arena| unsafe { out(&*arena.get()) });
}

/// R-MINOR-IN-CYCLE (TRIGFULL1): a minor runs inside the open budgeted full.
/// Every young block drops the TAMS `young_out_of_cycle` gave it and every
/// mark bit (a birth below TAMS: a young-large extent, a survivor copy born
/// while the full marked), so the minor judges young objects by its own marks.
/// Returns the young blocks' bases: the minor may turn some of them old
/// ([`young_turned_old_live`]).
pub(crate) fn young_into_minor() -> Vec<usize> {
    sync_inline_arena_state();
    let mut bases = Vec::new();
    let mut lift = |arena: &Arena| {
        for block in &arena.blocks {
            if !block.data.is_null() && block_is_young(block) {
                unsafe { super::MarkBits::of(block.data as usize).clear_young_cycle() };
                bases.push(block.data as usize);
            }
        }
    };
    ARENA.with(|arena| unsafe { lift(&*arena.get()) });
    SURVIVOR_ARENA_0.with(|arena| unsafe { lift(&*arena.get()) });
    SURVIVOR_ARENA_1.with(|arena| unsafe { lift(&*arena.get()) });
    bases
}

/// R-ENTER-OLD-LIVE (TRIGFULL1): a block that was young when the minor began
/// and is old now (an Eden block promoted in place, a young-large extent
/// retagged old) is born after the open full's snapshot as a whole: TAMS at
/// its start, one word, no per-object work. Blocks the minor released are not
/// touched (their pages no longer classify as old).
pub(crate) fn young_turned_old_live(young_bases: &[usize]) {
    for &base in young_bases {
        if super::classify_heap_generation(base) == HeapGeneration::Old {
            unsafe { super::MarkBits::of(base).young_out(base) };
        }
    }
}

/// The arena extents allocated after `snapshots` were taken (a sweep's block
/// snapshot), read once the sweep has released its dead blocks: every block
/// the snapshot does not hold, a large extent whose snapshotted block the
/// sweep found dead (`live[i]` false: released, then reused from the block
/// pool by a later birth), and the bump growth of a live old-generation
/// block. Calls `visit` with each walkable header in them. A sweep whose
/// slices interleave with the mutator never reaches these headers through
/// its snapshotted cursor; they are all born after it.
///
/// Holes are not handed out while a sweep walks (`old_free_forget_until_rebuild`),
/// so a live old block grows only past its snapshotted bump offset. Eden and
/// survivor blocks may be reset and refilled by a copying minor, so only their
/// wholly new blocks are read.
pub(crate) fn for_each_header_born_after(
    snapshots: &[ArenaBlockSnapshot],
    live: &[bool],
    mut visit: impl FnMut(*mut crate::gc::GcHeader),
) {
    sync_inline_arena_state();
    let snapshotted: std::collections::HashMap<usize, (usize, bool)> = snapshots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.data != 0)
        .map(|(i, s)| (s.data, (s.offset, live.get(i).copied().unwrap_or(true))))
        .collect();
    let mut walk = |arena: &Arena, old_generation: bool| {
        for block in &arena.blocks {
            let data = block.data as usize;
            if data == 0 {
                continue;
            }
            let from = match snapshotted.get(&data) {
                None => 0,
                Some(&(_, false)) if block.extent_kind == super::region::Kind::LargeObject => 0,
                Some(&(offset, true)) if old_generation && block.offset > offset => offset,
                Some(_) => continue,
            };
            let mut cursor = from;
            while cursor < block.offset {
                let aligned = (cursor + 7) & !7;
                if aligned >= block.offset {
                    break;
                }
                let header = (data + aligned) as *mut crate::gc::GcHeader;
                // SAFETY: `aligned` is a header boundary of this live block:
                // its start, a snapshotted bump offset, or the end of the
                // previous header.
                let total_size = unsafe { (*header).size as usize };
                if total_size == 0 || total_size > block.size {
                    break;
                }
                cursor = aligned + total_size;
                if crate::gc::gc_type_is_arena_walkable(unsafe { (*header).obj_type }) {
                    visit(header);
                }
            }
        }
    };
    ARENA.with(|arena| unsafe { walk(&*arena.get(), false) });
    SURVIVOR_ARENA_0.with(|arena| unsafe { walk(&*arena.get(), false) });
    SURVIVOR_ARENA_1.with(|arena| unsafe { walk(&*arena.get(), false) });
    LONGLIVED_ARENA.with(|arena| unsafe { walk(&*arena.get(), true) });
    OLD_ARENA.with(|arena| unsafe { walk(&*arena.get(), true) });
}

pub(crate) fn arena_block_snapshots() -> Vec<ArenaBlockSnapshot> {
    sync_inline_arena_state();

    let mut snapshots = Vec::with_capacity(arena_block_count());
    let mut collect = |arena: &Arena| {
        snapshots.extend(arena.blocks.iter().map(|block| ArenaBlockSnapshot {
            data: block.data as usize,
            offset: block.offset,
            size: block.size,
            large_storage: block.extent_kind == super::region::Kind::LargeObject,
        }));
    };

    ARENA.with(|arena| unsafe { collect(&*arena.get()) });
    SURVIVOR_ARENA_0.with(|arena| unsafe { collect(&*arena.get()) });
    SURVIVOR_ARENA_1.with(|arena| unsafe { collect(&*arena.get()) });
    LONGLIVED_ARENA.with(|arena| unsafe { collect(&*arena.get()) });
    OLD_ARENA.with(|arena| unsafe { collect(&*arena.get()) });

    snapshots
}

/// Get total bytes reserved across all arena blocks (general + longlived
/// + old-gen). Reads the running sum maintained via deltas at the four
/// mutation sites — one TLS load instead of an O(blocks) walk on the
/// gc-trigger hot path.
#[inline]
pub fn arena_total_bytes() -> usize {
    // EXPERIMENT B STEP III: plus the page heap's mapped bytes.
    ARENA_TOTAL_BYTES.with(|t| t.get()) + crate::pheap::committed_bytes()
}

/// Get allocation high-water bytes (sum of `block.offset` across blocks).
///
/// This includes swept holes in partially-live blocks and is deliberately a
/// placement/fragmentation quantity, not live heap usage. Consumers that need
/// object occupancy (`heapUsed`, major-GC pacing) use
/// [`arena_live_allocated_bytes`](super::arena_live_allocated_bytes).
pub fn arena_in_use_bytes() -> usize {
    sync_inline_arena_state();
    // EXPERIMENT B STEP III: the page heap's bytes: old cells plus what the
    // allocation states were handed since the last collection.
    let mut used: usize = crate::pheap::old_bytes() + crate::pheap::young_bytes_since_gc();
    ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        for block in &arena.blocks {
            used += block.offset;
        }
    });
    LONGLIVED_ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        for block in &arena.blocks {
            used += block.offset;
        }
    });
    SURVIVOR_ARENA_0.with(|arena| {
        let arena = unsafe { &*arena.get() };
        for block in &arena.blocks {
            used += block.offset;
        }
    });
    SURVIVOR_ARENA_1.with(|arena| {
        let arena = unsafe { &*arena.get() };
        for block in &arena.blocks {
            used += block.offset;
        }
    });
    // Phase B: include old-gen in-use bytes.
    OLD_ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        for block in &arena.blocks {
            used += block.offset;
        }
    });
    used
}

#[derive(Clone, Copy, Default)]
pub(crate) struct ArenaRegionTelemetry {
    pub(crate) in_use_bytes: usize,
    pub(crate) reserved_bytes: usize,
    pub(crate) block_count: usize,
}

#[derive(Clone, Copy, Default)]
// diagnostics: built and read only under perry_diagnostics (the GC cycle-JSON trace)
#[cfg_attr(not(perry_diagnostics), allow(dead_code))]
pub(crate) struct ArenaTelemetrySnapshot {
    pub(crate) arena: ArenaRegionTelemetry,
    pub(crate) survivor0: ArenaRegionTelemetry,
    pub(crate) survivor1: ArenaRegionTelemetry,
    pub(crate) longlived: ArenaRegionTelemetry,
    pub(crate) old: ArenaRegionTelemetry,
    pub(crate) total_in_use_bytes: usize,
    pub(crate) total_live_allocated_bytes: usize,
    pub(crate) total_reserved_bytes: usize,
    pub(crate) total_block_count: usize,
}

#[derive(Clone, Copy, Default)]
pub struct ArenaResetStats {
    pub reset_blocks: usize,
    pub reusable_bytes: usize,
    /// Blocks removed from arena reservation accounting, whether retained in
    /// the recycled pool or actually returned to the allocator.
    pub removed_blocks: usize,
    pub removed_bytes: usize,
    /// Removed blocks retained as discarded, reusable mappings.
    pub pooled_blocks: usize,
    pub pooled_bytes: usize,
    /// Removed blocks actually handed to `dealloc` in production.
    pub deallocated_blocks: usize,
    pub deallocated_bytes: usize,
}

impl ArenaResetStats {
    pub(crate) fn record_block_release(&mut self, size: usize, release: ArenaBlockRelease) {
        self.removed_blocks = self.removed_blocks.saturating_add(1);
        self.removed_bytes = self.removed_bytes.saturating_add(size);
        match release {
            ArenaBlockRelease::Pooled => {
                self.pooled_blocks = self.pooled_blocks.saturating_add(1);
                self.pooled_bytes = self.pooled_bytes.saturating_add(size);
            }
            ArenaBlockRelease::Deallocated => {
                self.deallocated_blocks = self.deallocated_blocks.saturating_add(1);
                self.deallocated_bytes = self.deallocated_bytes.saturating_add(size);
            }
        }
    }
}

fn arena_region_telemetry(arena: &Arena) -> ArenaRegionTelemetry {
    ArenaRegionTelemetry {
        in_use_bytes: arena.blocks.iter().map(|b| b.offset).sum(),
        reserved_bytes: arena.blocks.iter().map(|b| b.size).sum(),
        block_count: arena.blocks.iter().filter(|b| !b.data.is_null()).count(),
    }
}

pub(crate) fn arena_telemetry_snapshot() -> ArenaTelemetrySnapshot {
    sync_inline_arena_state();
    let arena = ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        arena_region_telemetry(arena)
    });
    let longlived = LONGLIVED_ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        arena_region_telemetry(arena)
    });
    let survivor0 = SURVIVOR_ARENA_0.with(|arena| {
        let arena = unsafe { &*arena.get() };
        arena_region_telemetry(arena)
    });
    let survivor1 = SURVIVOR_ARENA_1.with(|arena| {
        let arena = unsafe { &*arena.get() };
        arena_region_telemetry(arena)
    });
    let old = OLD_ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        arena_region_telemetry(arena)
    });
    ArenaTelemetrySnapshot {
        arena,
        survivor0,
        survivor1,
        longlived,
        old,
        total_in_use_bytes: arena.in_use_bytes
            + survivor0.in_use_bytes
            + survivor1.in_use_bytes
            + longlived.in_use_bytes
            + old.in_use_bytes,
        total_live_allocated_bytes: arena_live_allocated_bytes(),
        total_reserved_bytes: arena.reserved_bytes
            + survivor0.reserved_bytes
            + survivor1.reserved_bytes
            + longlived.reserved_bytes
            + old.reserved_bytes,
        total_block_count: arena.block_count
            + survivor0.block_count
            + survivor1.block_count
            + longlived.block_count
            + old.block_count,
    }
}

/// Walk all GcHeader objects in arena blocks linearly (general arena +
/// longlived arena, in that order — block indices are global with
/// general blocks occupying `0..general_block_count()`).
/// Walk all GC objects across all 3 arenas in ascending data-pointer
/// (block-address) order. Used by `gc::build_valid_pointer_set` so the
/// resulting pointer stream is a single sorted run instead of K
/// (≈ block-count) interspersed sorted runs — the final `sort()` then
/// only has to in-place insertion-sort the small unsorted malloc tail
/// and run one O(N) merge, dropping driftsort's K-way-merge phase
/// (≈ 19 % of total runtime in ECS perf-comprehensive).
///
/// Sorting the (small) block list is microseconds (~200 entries on the
/// ECS bench); the saved sort work over 1.6 M user pointers is on the
/// order of N · log K cache-line-sized comparisons.
pub fn arena_walk_objects_addr_sorted(mut callback: impl FnMut(*mut u8)) {
    use crate::gc::GcHeader;

    sync_inline_arena_state();

    // Collect (data, block.offset, block.size) for every non-tombstone
    // block across all 3 arenas. Using usize for `data` so we can sort
    // by address; cast back to *mut u8 when walking.
    let mut blocks: Vec<(usize, usize, usize)> = Vec::new();
    let collect = |arena: &Arena, blocks: &mut Vec<(usize, usize, usize)>| {
        for b in &arena.blocks {
            if !b.data.is_null() {
                blocks.push((b.data as usize, b.offset, b.size));
            }
        }
    };
    ARENA.with(|a| unsafe { collect(&*a.get(), &mut blocks) });
    SURVIVOR_ARENA_0.with(|a| unsafe { collect(&*a.get(), &mut blocks) });
    SURVIVOR_ARENA_1.with(|a| unsafe { collect(&*a.get(), &mut blocks) });
    LONGLIVED_ARENA.with(|a| unsafe { collect(&*a.get(), &mut blocks) });
    OLD_ARENA.with(|a| unsafe { collect(&*a.get(), &mut blocks) });
    crate::cold_sort::sort_by_u64_key(&mut blocks, |&(d, _, _)| d as u64);

    for (data, block_offset, block_size) in blocks {
        let mut offset = 0usize;
        while offset < block_offset {
            let aligned = (offset + 7) & !7;
            if aligned >= block_offset {
                break;
            }
            let header_ptr = (data + aligned) as *mut u8;
            let header = header_ptr as *const GcHeader;
            unsafe {
                let total_size = (*header).size as usize;
                if total_size == 0 || total_size > block_size {
                    break;
                }
                let obj_type = (*header).obj_type;
                if crate::gc::gc_type_is_arena_walkable(obj_type) {
                    callback(header_ptr);
                }
                offset = aligned + total_size;
            }
        }
    }
}

/// Calls `callback` for each GcHeader pointer found.
/// Objects are discovered by their `size` field (hop from one to the next).
pub fn arena_walk_objects(mut callback: impl FnMut(*mut u8)) {
    use crate::gc::GcHeader;

    // EXPERIMENT B STEP III: every allocated page-heap cell with a written
    // header of a walkable kind (the old blocks below are empty).
    crate::pheap::for_each_cell(&mut |cell| unsafe {
        let header = cell.header as *const GcHeader;
        if *(cell.header as *const u64) != 0
            && crate::gc::gc_type_is_arena_walkable((*header).obj_type)
        {
            callback(cell.header);
        }
    });

    // Sync inline state's offset back to the underlying block first,
    // so the walk sees objects that the inline allocator has emitted
    // since the last non-inline alloc. Only the general ARENA has an
    // inline path; the longlived arena is always sync by construction.
    sync_inline_arena_state();

    let mut walk_region = |blocks: &[ArenaBlock]| {
        for block in blocks {
            let mut offset = 0usize;
            while offset < block.offset {
                // Align to 8 bytes (all our allocations are 8-byte aligned)
                let aligned = (offset + 7) & !7;
                if aligned >= block.offset {
                    break;
                }

                let header_ptr = unsafe { block.data.add(aligned) };
                let header = header_ptr as *const GcHeader;

                unsafe {
                    let total_size = (*header).size as usize;
                    if total_size == 0 || total_size > block.size {
                        // Invalid header — we've hit uninitialized or non-GC memory.
                        // This can happen because arena_alloc() (without GC) is still
                        // used for some allocations. Skip the rest of this block.
                        break;
                    }

                    // Only process if this looks like a valid GC object
                    let obj_type = (*header).obj_type;
                    if crate::gc::gc_type_is_arena_walkable(obj_type) {
                        callback(header_ptr);
                    }

                    offset = aligned + total_size;
                }
            }
        }
    };

    ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        walk_region(&arena.blocks);
    });
    SURVIVOR_ARENA_0.with(|arena| {
        let arena = unsafe { &*arena.get() };
        walk_region(&arena.blocks);
    });
    SURVIVOR_ARENA_1.with(|arena| {
        let arena = unsafe { &*arena.get() };
        walk_region(&arena.blocks);
    });
    LONGLIVED_ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        walk_region(&arena.blocks);
    });
    // Phase B: walk old-gen blocks too. Empty until Phase C
    // populates them, but the walk is already free in that case
    // (zero blocks → zero iterations).
    OLD_ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        walk_region(&arena.blocks);
    });
}

/// Count the objects the young generation currently holds — Eden plus the
/// ACTIVE survivor semispace, i.e. the copying collector's from-space — and
/// their total bytes, by hopping headers exactly as [`arena_walk_objects`]
/// does. Live and dead alike: this is an ALLOCATION census, not a liveness
/// one.
///
/// #8122: feeds `gc::tenuring::maybe_seed_object_census_from_allocation`,
/// the one-time seed of the nursery cap's object denomination BEFORE the
/// first copying minor has produced a survivor census. It reads only header
/// `size`/`obj_type` words and stops at the first implausible header the way
/// the general walk does, so it is safe at the block-allocation trigger point
/// where it runs (every prior allocation is complete there; the current one
/// has not been carved yet).
pub(crate) fn young_allocation_census() -> (usize, usize) {
    use crate::gc::GcHeader;

    sync_inline_arena_state();
    let mut bytes = 0usize;
    let mut objects = 0usize;
    let mut census_region = |blocks: &[ArenaBlock]| {
        for block in blocks {
            if block.extent_kind == super::region::Kind::LargeObject {
                continue;
            }
            let mut offset = 0usize;
            while offset < block.offset {
                let aligned = (offset + 7) & !7;
                if aligned >= block.offset {
                    break;
                }
                let header = unsafe { block.data.add(aligned) } as *const GcHeader;
                let (total_size, obj_type) =
                    unsafe { ((*header).size as usize, (*header).obj_type) };
                if total_size == 0 || total_size > block.size {
                    break;
                }
                if crate::gc::gc_type_is_arena_walkable(obj_type) {
                    bytes += total_size;
                    objects += 1;
                }
                offset = aligned + total_size;
            }
        }
    };
    ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        census_region(&arena.blocks);
    });
    let active = ACTIVE_SURVIVOR.with(|active| active.get());
    with_survivor_arena(active, |arena| census_region(&arena.blocks));
    (bytes, objects)
}

/// Every header of the snapshot's root region (GCCONC slice 3, R-YOUNG-ROOT):
/// the young space (the main arena's blocks and the active survivor space)
/// and the longlived arena, parsed as the allocator laid them out. The flag
/// says the header is in the longlived arena. The callback must not allocate
/// from these arenas (it runs while their block lists are borrowed).
pub(crate) fn for_each_young_region_header(
    mut callback: impl FnMut(*mut crate::gc::GcHeader, bool),
) {
    sync_inline_arena_state();
    let callback = &mut callback;
    ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        for block in &arena.blocks {
            for_each_block_header(block, |header| callback(header, false));
        }
    });
    let active = ACTIVE_SURVIVOR.with(|active| active.get());
    with_survivor_arena(active, |arena| {
        for block in &arena.blocks {
            for_each_block_header(block, |header| callback(header, false));
        }
    });
    LONGLIVED_ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        for block in &arena.blocks {
            for_each_block_header(block, |header| callback(header, true));
        }
    });
}

/// Bytes of objects flagged `GC_FLAG_TENURED` (and not forwarded) that still
/// sit in nursery blocks: the evacuation policy's stage-1 input for a
/// synchronous minor that may move (`evacuation_policy_initial_decision`).
/// Walks the nursery's blocks only, parsed as the allocator laid them out.
pub(crate) fn nursery_tenured_bytes() -> usize {
    use crate::gc::{GC_FLAG_FORWARDED, GC_FLAG_TENURED, GcHeader};

    sync_inline_arena_state();
    let mut bytes = 0usize;
    let mut walk = |blocks: &[ArenaBlock]| {
        for block in blocks {
            if block.offset == 0 || !super::pointer_in_nursery(block.data as usize) {
                continue;
            }
            for_each_block_header(block, |header: *mut GcHeader| unsafe {
                let flags = (*header).gc_flags;
                if flags & GC_FLAG_TENURED != 0 && flags & GC_FLAG_FORWARDED == 0 {
                    bytes += (*header).size as usize;
                }
            });
        }
    };
    ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        walk(&arena.blocks);
    });
    with_survivor_arena(0, |arena| walk(&arena.blocks));
    with_survivor_arena(1, |arena| walk(&arena.blocks));
    bytes
}

/// Walk only objects physically allocated in the old-generation arena.
/// Dirty-page remembered scanning uses this to process old-gen modbuf
/// pages without touching nursery or longlived blocks.
pub fn old_arena_walk_objects(mut callback: impl FnMut(*mut u8)) {
    use crate::gc::GcHeader;

    OLD_ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        for block in &arena.blocks {
            let mut offset = 0usize;
            while offset < block.offset {
                let aligned = (offset + 7) & !7;
                if aligned >= block.offset {
                    break;
                }

                let header_ptr = unsafe { block.data.add(aligned) };
                let header = header_ptr as *const GcHeader;

                unsafe {
                    let total_size = (*header).size as usize;
                    if total_size == 0 || total_size > block.size {
                        break;
                    }

                    let obj_type = (*header).obj_type;
                    if crate::gc::gc_type_is_arena_walkable(obj_type) {
                        callback(header_ptr);
                    }

                    offset = aligned + total_size;
                }
            }
        }
    });
}

/// Like `arena_walk_objects` but also passes the block's global index
/// alongside each header — used by the GC sweep to track per-block live
/// counts in a `Vec<bool>` (O(1) lookups) so it can reset fully-empty
/// blocks back to offset=0 in O(blocks) instead of O(objects).
///
/// Block indices are global across both arenas: `0..general_block_count()`
/// for the general arena, `general_block_count()..arena_block_count()`
/// for the longlived arena (issue #179).
pub fn arena_walk_objects_with_block_index(mut callback: impl FnMut(*mut u8, usize)) {
    sync_inline_arena_state();

    let general_n = ARENA.with(|a| unsafe { (*a.get()).blocks.len() });
    let survivor0_n = SURVIVOR_ARENA_0.with(|a| unsafe { (*a.get()).blocks.len() });
    let survivor1_n = SURVIVOR_ARENA_1.with(|a| unsafe { (*a.get()).blocks.len() });
    let mut walk_region = |blocks: &[ArenaBlock], base: usize| {
        for (i, block) in blocks.iter().enumerate() {
            let block_idx = base + i;
            for_each_block_header(block, |header| callback(header.cast(), block_idx));
        }
    };

    ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        walk_region(&arena.blocks, 0);
    });
    SURVIVOR_ARENA_0.with(|arena| {
        let arena = unsafe { &*arena.get() };
        walk_region(&arena.blocks, general_n);
    });
    SURVIVOR_ARENA_1.with(|arena| {
        let arena = unsafe { &*arena.get() };
        walk_region(&arena.blocks, general_n + survivor0_n);
    });
    let longlived_n = LONGLIVED_ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        walk_region(&arena.blocks, general_n + survivor0_n + survivor1_n);
        arena.blocks.len()
    });
    // Phase B: old-gen blocks. Indices begin at
    // `general_n + longlived_n` per the global block-index plan.
    OLD_ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        walk_region(
            &arena.blocks,
            general_n + survivor0_n + survivor1_n + longlived_n,
        );
    });
}

/// Like `arena_walk_objects_with_block_index` but filters whole blocks
/// up-front via `block_filter(block_idx) -> bool` — returning `false`
/// skips that block's entire object loop. This is O(n_blocks) vs
/// O(n_objects_in_skipped_blocks), which matters a lot when the GC
/// block-persistence pass has 3M dead objects spread across 27 blocks
/// it already knows have no live objects (issue #64 follow-up).
///
/// Block indices are global (general arena first, longlived after).
/// Every arena-walkable object header in `block`'s bump-allocated prefix, in
/// address order: the linear block iteration the walkers share. A header
/// address comes from `block.data` plus the sizes of the headers before it,
/// never from a value, and the walk stops at the first header whose size is 0
/// or exceeds the block.
pub(crate) fn for_each_block_header(
    block: &ArenaBlock,
    mut callback: impl FnMut(*mut crate::gc::GcHeader),
) {
    let mut offset = 0usize;
    while offset < block.offset {
        let aligned = (offset + 7) & !7;
        if aligned >= block.offset {
            break;
        }
        // SAFETY: `aligned < block.offset`, so this is a parseable header
        // inside the block's bump-allocated prefix.
        let header = unsafe { block.data.add(aligned) } as *mut crate::gc::GcHeader;
        let (total_size, obj_type) = unsafe { ((*header).size as usize, (*header).obj_type) };
        if total_size == 0 || total_size > block.size {
            break;
        }
        if crate::gc::gc_type_is_arena_walkable(obj_type) {
            callback(header);
        }
        offset = aligned + total_size;
    }
}

pub fn arena_walk_objects_filtered(
    mut block_filter: impl FnMut(usize) -> bool,
    mut callback: impl FnMut(*mut u8, usize),
) {
    sync_inline_arena_state();

    let general_n = ARENA.with(|a| unsafe { (*a.get()).blocks.len() });
    let survivor0_n = SURVIVOR_ARENA_0.with(|a| unsafe { (*a.get()).blocks.len() });
    let survivor1_n = SURVIVOR_ARENA_1.with(|a| unsafe { (*a.get()).blocks.len() });
    let walk_region = |blocks: &[ArenaBlock],
                       base: usize,
                       block_filter: &mut dyn FnMut(usize) -> bool,
                       callback: &mut dyn FnMut(*mut u8, usize)| {
        for (i, block) in blocks.iter().enumerate() {
            let block_idx = base + i;
            if !block_filter(block_idx) {
                continue;
            }
            for_each_block_header(block, |header| callback(header.cast(), block_idx));
        }
    };

    ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        walk_region(&arena.blocks, 0, &mut block_filter, &mut callback);
    });
    SURVIVOR_ARENA_0.with(|arena| {
        let arena = unsafe { &*arena.get() };
        walk_region(&arena.blocks, general_n, &mut block_filter, &mut callback);
    });
    SURVIVOR_ARENA_1.with(|arena| {
        let arena = unsafe { &*arena.get() };
        walk_region(
            &arena.blocks,
            general_n + survivor0_n,
            &mut block_filter,
            &mut callback,
        );
    });
    let longlived_n = LONGLIVED_ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        walk_region(
            &arena.blocks,
            general_n + survivor0_n + survivor1_n,
            &mut block_filter,
            &mut callback,
        );
        arena.blocks.len()
    });
    // Phase B: include old-gen blocks at indices
    // `general_n + longlived_n..` per the global block-index plan.
    OLD_ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        walk_region(
            &arena.blocks,
            general_n + survivor0_n + survivor1_n + longlived_n,
            &mut block_filter,
            &mut callback,
        );
    });
}

/// How many arena blocks are currently allocated across general +
/// longlived + old arenas. Used by the sweep to size its per-block
/// live-tracking `Vec<bool>` before walking objects. Block indices
/// are global: `0..general_block_count()` for nursery,
/// `..longlived_end()` for longlived, the rest for old-gen
/// (gen-GC Phase B).
pub fn arena_block_count() -> usize {
    let g = ARENA.with(|arena| unsafe { (*arena.get()).blocks.len() });
    let s0 = SURVIVOR_ARENA_0.with(|arena| unsafe { (*arena.get()).blocks.len() });
    let s1 = SURVIVOR_ARENA_1.with(|arena| unsafe { (*arena.get()).blocks.len() });
    let l = LONGLIVED_ARENA.with(|arena| unsafe { (*arena.get()).blocks.len() });
    let o = OLD_ARENA.with(|arena| unsafe { (*arena.get()).blocks.len() });
    g + s0 + s1 + l + o
}

/// Block-index range boundary: block indices `0..general_block_count()`
/// belong to the general arena (eligible for reset), the rest belong to
/// the longlived OR old-gen arenas and must never be reset (issue #179
/// for longlived, gen-GC Phase B for old-gen — both are non-reset
/// regions; only the nursery resets).
#[inline]
pub fn general_block_count() -> usize {
    ARENA.with(|arena| unsafe { (*arena.get()).blocks.len() })
}

/// Per-block `size` for the general (nursery-Eden) arena, indexed by
/// general block index (`0..general_block_count()`, tombstones report
/// size 0). Used by the evacuation policy to translate "this block's
/// reset is blocked only by movable candidates" into the block-granule
/// bytes a defrag would actually hand back.
pub(crate) fn general_block_sizes() -> Vec<usize> {
    ARENA.with(|arena| unsafe {
        (*arena.get())
            .blocks
            .iter()
            .map(|block| if block.data.is_null() { 0 } else { block.size })
            .collect()
    })
}

/// Whether a general-arena block is in the caller-saved-register safety
/// window used by `arena_reset_empty_blocks`.
#[inline]
pub(crate) fn general_block_in_recent_window(block_idx: usize) -> bool {
    ARENA.with(|arena| unsafe {
        let arena = &*arena.get();
        if block_idx >= arena.blocks.len() {
            return false;
        }
        let keep_low = arena.current.saturating_sub(4);
        block_idx >= keep_low && block_idx <= arena.current
    })
}

/// Boundary between longlived and old-gen blocks. Indices
/// `general_block_count()..longlived_end()` are longlived;
/// `longlived_end()..arena_block_count()` are old-gen (gen-GC Phase B).
#[inline]
pub fn longlived_end() -> usize {
    let g = ARENA.with(|arena| unsafe { (*arena.get()).blocks.len() });
    let s0 = SURVIVOR_ARENA_0.with(|arena| unsafe { (*arena.get()).blocks.len() });
    let s1 = SURVIVOR_ARENA_1.with(|arena| unsafe { (*arena.get()).blocks.len() });
    let l = LONGLIVED_ARENA.with(|arena| unsafe { (*arena.get()).blocks.len() });
    g + s0 + s1 + l
}

/// The global block index at which each arena after the general one starts.
///
/// FEVACMAC3, R-SNAPSHOT-INDEX: a sweep's `block_has_live` and block
/// snapshots are indexed by these bases as they were when it took its
/// snapshot (`arena_block_snapshots`), and every consumer of them names a
/// block the same way. The arenas before the old one only grow, and a
/// budgeted sweep spans mutator windows that grow them (an Eden block, a
/// young-large extent, a survivor block), so bases read again after the walk
/// name another block: old block `i` was judged by block `i + k`'s verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ArenaIndexBases {
    pub(crate) survivor0: usize,
    pub(crate) survivor1: usize,
    pub(crate) old: usize,
}

pub(crate) fn arena_index_bases() -> ArenaIndexBases {
    let g = ARENA.with(|arena| unsafe { (*arena.get()).blocks.len() });
    let s0 = SURVIVOR_ARENA_0.with(|arena| unsafe { (*arena.get()).blocks.len() });
    let s1 = SURVIVOR_ARENA_1.with(|arena| unsafe { (*arena.get()).blocks.len() });
    let l = LONGLIVED_ARENA.with(|arena| unsafe { (*arena.get()).blocks.len() });
    ArenaIndexBases {
        survivor0: g,
        survivor1: g + s0,
        old: g + s0 + s1 + l,
    }
}

#[cfg(test)]
thread_local! {
    /// Sabotage: list the dead cell of a dedicated large extent as a hole
    /// again (the FEVACMAC1 defect).
    pub(crate) static LARGE_EXTENT_HOLES_SABOTAGED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

#[inline(always)]
fn large_extent_lists_holes() -> bool {
    #[cfg(test)]
    return LARGE_EXTENT_HOLES_SABOTAGED.with(std::cell::Cell::get);
    #[cfg(not(test))]
    false
}

/// #7437: walk EVERY header in the selected old-gen blocks, including
/// invalidated dead ones (`obj_type == 0`), which the walkable-gated
/// walkers above deliberately skip. Stepping is by `GcHeader::size`, which
/// `invalidate_dead_old_arena_header` preserves exactly so holes remain
/// traversable. `block_filter` receives GLOBAL block indices, old block `i`
/// as `old_block_start + i`: the caller's base, which for a sweep is its
/// snapshot's (R-SNAPSHOT-INDEX, [`ArenaIndexBases`]).
///
/// #11505: this is the old-gen free-list rebuild's walk, and it keeps
/// `ArenaBlock::old_free_holes` in step with the list it rebuilds. The
/// callback returns whether it listed the header; a selected block's bit
/// becomes "listed at least one", and every block the filter skips is
/// cleared, because the rebuild has just emptied the list.
///
/// A run of adjacent invalidated cells reaches the callback as ONE hole: the
/// run's first header takes the run's size and the object starts recorded
/// inside it are cleared. Only holes reach the callback.
///
/// FEVACMAC1: a dedicated large extent (`Kind::LargeObject`) lists no hole.
/// Its one cell owns the whole extent, and the mark bitmap of an extent
/// describes only its first `region::ALIGN` unit (`MarkBits`): a small object
/// placed past that unit finds its "bitmap" in the first bytes of a later
/// unit, which are object bytes. Its mark set/clear then flips bits in the
/// objects there (macOS arm64: one bit per 64-byte promoted cell, a misaligned
/// pointer read back). A dead cell's extent is released whole by the block
/// cleanup instead of being handed out piecewise.
pub(crate) fn old_arena_walk_all_headers_listing_holes(
    old_block_start: usize,
    mut block_filter: impl FnMut(usize) -> bool,
    mut callback: impl FnMut(*mut u8, usize, bool) -> bool,
) {
    use crate::gc::GcHeader;
    OLD_ARENA.with(|arena| {
        let arena = unsafe { &mut *arena.get() };
        for (i, block) in arena.blocks.iter_mut().enumerate() {
            let block_idx = old_block_start + i;
            block.old_free_holes = false;
            if block.data.is_null() || !block_filter(block_idx) {
                continue;
            }
            if block.extent_kind == super::region::Kind::LargeObject && !large_extent_lists_holes()
            {
                continue;
            }
            let holder = matches!(block.extent_kind, super::region::Kind::CollectingHolder);
            let data = block.data;
            let mut listed = false;
            // Adjacent holes become one: `(offset, bytes)` of the run of
            // invalidated cells the walk is in.
            let mut run: Option<(usize, usize)> = None;
            let mut list_run = |(at, bytes): (usize, usize)| unsafe {
                let header = data.add(at) as *mut GcHeader;
                if (*header).size as usize != bytes {
                    (*header).size = bytes as u32;
                    super::page_meta::clear_arena_object_starts(header as usize, bytes);
                }
                callback(header as *mut u8, block_idx, holder)
            };
            let mut offset = 0usize;
            while offset < block.offset {
                let aligned = (offset + 7) & !7;
                if aligned >= block.offset {
                    break;
                }
                let header = unsafe { data.add(aligned) } as *const GcHeader;
                let (total_size, obj_type) =
                    unsafe { ((*header).size as usize, (*header).obj_type) };
                if total_size == 0 || total_size > block.size {
                    break;
                }
                if obj_type == 0 {
                    run = Some(match run {
                        Some((at, bytes)) if at + bytes == aligned => (at, bytes + total_size),
                        previous => {
                            if let Some(previous) = previous {
                                listed |= list_run(previous);
                            }
                            (aligned, total_size)
                        }
                    });
                } else if let Some(previous) = run.take() {
                    listed |= list_run(previous);
                }
                offset = aligned + total_size;
            }
            if let Some(previous) = run {
                listed |= list_run(previous);
            }
            block.old_free_holes = listed;
        }
    });
}

/// #11505 (tests): mark the old block holding `addr` as holding a listed hole,
/// for a hole listed outside a rebuild.
#[cfg(test)]
pub(crate) fn old_arena_note_listed_hole_for_test(addr: usize) {
    OLD_ARENA.with(|arena| {
        let arena = unsafe { &mut *arena.get() };
        let block = arena
            .blocks
            .iter_mut()
            .find(|block| {
                let base = block.data as usize;
                !block.data.is_null() && addr >= base && addr < base + block.size
            })
            .expect("a listed hole must lie in an old block");
        block.old_free_holes = true;
    });
}

/// #11505 (tests): the old block holding `addr`, as its GLOBAL block index and
/// its `old_free_holes` bit.
#[cfg(test)]
pub(crate) fn old_arena_block_for_test(addr: usize) -> Option<(usize, bool)> {
    let old_block_start = longlived_end();
    OLD_ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        arena
            .blocks
            .iter()
            .enumerate()
            .find(|(_, block)| {
                let base = block.data as usize;
                !block.data.is_null() && addr >= base && addr < base + block.size
            })
            .map(|(i, block)| (old_block_start + i, block.old_free_holes))
    })
}

/// `PERRY_GC_CENSUS` (gc/census.rs): per-space block accounting in walk
/// order (general, survivor0, survivor1, longlived, old), with the global
/// block-index range each space occupies.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ArenaSpaceCensus {
    pub(crate) name: &'static str,
    pub(crate) blocks: usize,
    pub(crate) tombstones: usize,
    pub(crate) capacity_bytes: usize,
    pub(crate) used_bytes: usize,
    pub(crate) object_starts_bytes: usize,
    pub(crate) block_index_start: usize,
    pub(crate) block_index_end: usize,
}

pub(crate) fn arena_space_census() -> [ArenaSpaceCensus; 5] {
    sync_inline_arena_state();
    let mut out = [ArenaSpaceCensus::default(); 5];
    let mut base = 0usize;
    let mut fill = |arena: &Arena, name: &'static str, slot: &mut ArenaSpaceCensus| {
        slot.name = name;
        slot.block_index_start = base;
        for b in &arena.blocks {
            if b.data.is_null() {
                slot.tombstones += 1;
            } else {
                slot.blocks += 1;
                slot.capacity_bytes += b.size;
                slot.used_bytes += b.offset;
            }
            slot.object_starts_bytes += b.object_starts.bytes();
        }
        base += arena.blocks.len();
        slot.block_index_end = base;
    };
    ARENA.with(|a| fill(unsafe { &*a.get() }, "nursery_eden", &mut out[0]));
    SURVIVOR_ARENA_0.with(|a| fill(unsafe { &*a.get() }, "survivor0", &mut out[1]));
    SURVIVOR_ARENA_1.with(|a| fill(unsafe { &*a.get() }, "survivor1", &mut out[2]));
    LONGLIVED_ARENA.with(|a| fill(unsafe { &*a.get() }, "longlived", &mut out[3]));
    OLD_ARENA.with(|a| fill(unsafe { &*a.get() }, "old", &mut out[4]));
    out
}
