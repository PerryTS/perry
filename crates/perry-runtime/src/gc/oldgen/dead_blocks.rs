//! Reclaiming wholly dead blocks without visiting their objects
//! (`ArenaSweepObjectsState::skip_dead_blocks`): the live-subject counters and
//! the sabotage switches the sweep tests arm.

use super::*;

/// Sabotage switches for the sweep tests: each one breaks exactly one fact the
/// sweep rests on, so a test can show its own assertion fails when that fact
/// is not maintained. Test builds only.
#[cfg(test)]
pub(crate) mod sabotage {
    use std::cell::Cell;

    /// The dead-block reclaim ignores the block fact "an object here owes
    /// per-object sweep work" (`MarkBits::sweeps_per_object`).
    pub(crate) const FORGET_PER_OBJECT_SWEEP: u8 = 1;
    /// The sweep never applies its per-page accounting tally before a page-index
    /// flush or a step end (it is applied only at page changes).
    pub(crate) const FORGET_PAGE_TALLY_ORDER: u8 = 8;
    /// A dead old header is invalidated without first expanding the described
    /// promoted run of its page.
    pub(crate) const FORGET_RUN_EXPANSION: u8 = 16;
    /// The whole-block sweep's fast path keeps objects without recording that
    /// their block holds a live object.
    pub(crate) const FORGET_WHOLE_BLOCK_LIVE: u8 = 64;
    /// The hole rebuild and the block cleanup after a sweep's walk name blocks
    /// by the arena bases current then, not by its snapshot's
    /// (R-SNAPSHOT-INDEX, FEVACMAC3).
    pub(crate) const CURRENT_INDEX_BASES: u8 = 32;

    thread_local! {
        static SABOTAGE: Cell<u8> = const { Cell::new(0) };
    }

    pub(crate) fn get() -> u8 {
        SABOTAGE.with(Cell::get)
    }

    /// Arms `bits` until the guard drops.
    pub(crate) struct Guard(u8);

    impl Guard {
        pub(crate) fn arm(bits: u8) -> Self {
            let previous = SABOTAGE.with(|s| s.replace(bits));
            Self(previous)
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            SABOTAGE.with(|s| s.set(self.0));
        }
    }
}

/// Record live old blocks one sweep's hole-list rebuild did not parse because
/// they provably hold no invalidated header (live-subject counter).
pub(crate) fn note_hole_rebuild_blocks_skipped(blocks: u64) {
    GC_STATS.with(|stats| {
        let mut stats = stats.borrow_mut();
        stats.hole_rebuild_blocks_skipped =
            stats.hole_rebuild_blocks_skipped.saturating_add(blocks);
    });
}

/// Record the blocks one sweep reclaimed whole, and their bump bytes.
pub(crate) fn note_dead_blocks_reclaimed(blocks: u64, bytes: u64) {
    GC_STATS.with(|stats| {
        let mut stats = stats.borrow_mut();
        stats.dead_blocks_reclaimed = stats.dead_blocks_reclaimed.saturating_add(blocks);
        stats.dead_block_bytes_reclaimed = stats.dead_block_bytes_reclaimed.saturating_add(bytes);
    });
}

/// Blocks this thread's sweeps reclaimed whole, since thread start.
#[cfg(test)]
pub(crate) fn dead_blocks_reclaimed() -> u64 {
    GC_STATS.with(|stats| stats.borrow().dead_blocks_reclaimed)
}

#[cfg(test)]
thread_local! {
    static LAST_RECLAIMED: std::cell::RefCell<Vec<usize>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The usable starts of the blocks the last sweep of this thread reclaimed
/// whole.
#[cfg(test)]
pub(crate) fn last_reclaimed_block_bases() -> Vec<usize> {
    LAST_RECLAIMED.with(|last| last.borrow().clone())
}

/// Test builds: every block reclaimed whole holds no object the trace reached
/// and none that owes per-object work, by parsing it. Every full collection of
/// the test suite runs this, so a birth, pin or forwarding path that misses
/// its block fact fails the suite. A sabotaged run only records the blocks.
#[cfg(test)]
pub(crate) unsafe fn check_reclaimed_blocks(
    snapshots: &[crate::arena::ArenaBlockSnapshot],
    skip: &[bool],
    sabotaged: bool,
) {
    let mut bases = Vec::new();
    for (block_idx, snapshot) in snapshots.iter().enumerate() {
        if !skip.get(block_idx).copied().unwrap_or(false) {
            continue;
        }
        bases.push(snapshot.data);
        if sabotaged {
            continue;
        }
        let marks = Some(crate::arena::MarkBits::of(snapshot.data));
        let mut cursor = 0usize;
        while cursor < snapshot.offset {
            let aligned = (cursor + 7) & !7;
            if aligned >= snapshot.offset {
                break;
            }
            let header = (snapshot.data + aligned) as *const GcHeader;
            let total_size = (*header).size as usize;
            if total_size == 0 || total_size > snapshot.size {
                break;
            }
            cursor = aligned + total_size;
            let obj_type = (*header).obj_type;
            if !crate::gc::gc_type_is_arena_walkable(obj_type) {
                continue;
            }
            let flags = crate::gc::mark_state::flags_in(marks, header);
            assert!(
                flags & (GC_FLAG_MARKED | GC_FLAG_PINNED | GC_FLAG_FORWARDED) == 0
                    && flags & GC_FLAG_ARENA != 0
                    && !crate::gc::gc_type_sweeps_per_object(obj_type),
                "block {block_idx} reclaimed whole holds header {header:p} (type {obj_type}, \
                 flags {flags:#x}) that is live or owes per-object sweep work"
            );
        }
    }
    LAST_RECLAIMED.with(|last| *last.borrow_mut() = bases);
}
