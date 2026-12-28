//! Conservative words resolve exactly without a heap census: the candidates are
//! sorted and every arena block holding one is parsed once
//! (`mark::enclosing_arena_objects`).
//!
//! Every case plants a population on a fresh thread (so the arenas start
//! empty) and compares the resolver against an oracle derived from an
//! independent arena walk (`ArenaObjectCursor::next`) for every address of
//! every block, aligned and unaligned, up to 64 bytes past its bump offset.

use super::super::*;
use super::support::*;

fn run_isolated(test: fn()) {
    std::thread::spawn(move || {
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        test();
    })
    .join()
    .expect("start-bitmap test thread must not panic");
}

/// Plant a population that exercises the bitmap's edges: runs of minimal
/// objects (consecutive bits across word boundaries), objects of assorted and
/// odd sizes, a 600 KB object inside a 1 MB block (an interior pointer deep in
/// it floors across many zero words), an oversized block (sorted start list),
/// nursery leaves and nursery objects.
unsafe fn plant_population() -> Vec<usize> {
    let mut planted = Vec::new();
    for i in 0..9000usize {
        let payload = match i % 7 {
            0 | 1 | 2 => 0,
            3 => 8,
            4 => 13,
            5 => 40,
            _ => 200 + (i % 5) * 64,
        };
        planted.push(crate::arena::arena_alloc_gc_old(payload, 8, GC_TYPE_STRING) as usize);
    }
    planted.push(crate::arena::arena_alloc_gc_old(600 * 1024, 8, GC_TYPE_STRING) as usize);
    for _ in 0..200 {
        planted.push(crate::arena::arena_alloc_gc_old(24, 8, GC_TYPE_STRING) as usize);
    }
    planted.push(crate::arena::arena_alloc_gc_old(
        2 * crate::arena::BLOCK_SIZE + 4096,
        8,
        GC_TYPE_STRING,
    ) as usize);
    for _ in 0..3000 {
        planted.push(young_leaf());
        planted.push(alloc_nursery_test_object(3).0 as usize);
    }
    planted
}

/// `(user pointer, total size)` of every walkable arena object, ascending.
fn oracle_objects() -> Vec<(usize, usize)> {
    let mut cursor = crate::arena::ArenaObjectCursor::new(crate::arena::ArenaWalkOrder::Address);
    let mut objects = Vec::new();
    while let Some((header, _)) = cursor.next() {
        let size = unsafe { (*(header as *const GcHeader)).size as usize };
        objects.push((header as usize + GC_HEADER_SIZE, size));
    }
    objects
}

#[derive(Default, Debug)]
struct Comparison {
    queries: usize,
    mismatches: usize,
    hits: usize,
    /// A hit at least 4 KiB into its object: the resolver crossed a long run
    /// of payload to find the start.
    deep_hits: usize,
    oversized_blocks: usize,
}

fn compare_with_oracle(objects: &[(usize, usize)]) -> Comparison {
    let mut cmp = Comparison::default();
    let mut addrs = Vec::new();
    for block in crate::arena::arena_block_snapshots() {
        if block.size > crate::arena::BLOCK_SIZE {
            cmp.oversized_blocks += 1;
        }
        let mut addr = block.data;
        while addr < block.data + block.offset + 64 {
            addrs.push(addr);
            addr += 4;
        }
    }
    addrs.sort_unstable();
    addrs.dedup();
    let mut got = vec![0usize; addrs.len()];
    crate::gc::mark::enclosing_arena_objects(&addrs, &mut got);
    for (&addr, &got) in addrs.iter().zip(&got) {
        cmp.queries += 1;
        let floor = objects.partition_point(|&(u, _)| u <= addr);
        let expected = floor
            .checked_sub(1)
            .map(|i| objects[i])
            .filter(|&(u, size)| addr >= u && addr < u + size.saturating_sub(GC_HEADER_SIZE))
            .map_or(0, |(u, _)| u);
        if got != expected {
            cmp.mismatches += 1;
        }
        if got != 0 {
            cmp.hits += 1;
            if addr - got >= 4096 {
                cmp.deep_hits += 1;
            }
        }
    }
    cmp
}
