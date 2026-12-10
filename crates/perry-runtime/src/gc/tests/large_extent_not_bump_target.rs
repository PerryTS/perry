//! A dedicated large extent is never the bump target of the old arena.
//!
//! An old birth larger than a block gets an extent of its own. The walkers,
//! the sweep and the young-large release treat that extent as the storage of
//! the one object born at its start, so a small object bumped into its slack
//! is invisible to them and is overwritten once the extent is reused. Dead
//! blocks keep the arena's current block mapped and emptied for reuse, so an
//! extent that had become current while its object lived came back as an
//! empty bump target after the object died.

use super::super::*;
use super::support::*;

const NUMBER: u64 = 0x4045_0000_0000_0000; // 42.0

/// Does `addr` lie inside a dedicated large extent of the old arena?
unsafe fn in_dedicated_large_extent(addr: usize) -> bool {
    crate::arena::OLD_ARENA.with(|arena| {
        (&*arena.get()).blocks.iter().any(|block| {
            !block.data.is_null()
                && !block.bump_target()
                && (block.data as usize..block.data as usize + block.size).contains(&addr)
        })
    })
}

#[test]
fn small_old_births_never_land_in_a_dead_large_extents_slack() {
    std::thread::spawn(|| unsafe {
        let _guard = CopyingNurseryTestGuard::new(0);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();

        // A live old object keeps an ordinary block occupied, so the reclaim
        // below has no empty ordinary block to move the bump target to.
        let (keeper, keeper_fields) = alloc_old_test_object(1);
        keeper_fields.write(NUMBER);
        let keeper_root = Box::into_raw(Box::new(ptr_bits(keeper as usize)));
        js_gc_register_global_root(keeper_root as i64);

        // An old birth larger than a block: a dedicated extent for one object.
        let big = crate::arena::arena_alloc_gc_old_born_tenured(
            crate::arena::BLOCK_SIZE + 4096,
            8,
            GC_TYPE_STRING,
        );
        big.write_bytes(0, crate::arena::BLOCK_SIZE + 4096);
        assert!(
            crate::arena::is_large_storage(big as usize),
            "premise: the birth has a dedicated large extent"
        );


        // The large object dies; the full collection reclaims dead old blocks.
        let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(
            GcTriggerKind::Direct,
        ));

        // Later small births must go to ordinary blocks. The sweep's holes in
        // the keeper's block absorb the first few; the rest bump.
        for i in 0..512u64 {
            let (small, small_fields) = alloc_old_test_object(1);
            small_fields.write(NUMBER);
            assert!(
                !in_dedicated_large_extent(small as usize),
                "small old birth {i} was bumped into a dedicated large extent"
            );
        }

        drop(Box::from_raw(keeper_root));
    })
    .join()
    .expect("large-extent fixture thread must not panic")
}
