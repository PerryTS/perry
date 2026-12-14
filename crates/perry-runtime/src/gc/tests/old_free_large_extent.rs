//! FEVACMAC1: the old-gen hole list never hands out bytes of a dedicated
//! large extent.
//!
//! The mark bitmap of an arena extent describes only its first
//! `region::ALIGN` unit (`MarkBits`). A large extent's one cell starts in that
//! unit, so its bit is in range; a small object placed further in is not: its
//! "bitmap word" is computed inside a later unit of the same extent, i.e. in
//! object bytes. When a dead multi-unit cell was listed as a hole, a copying
//! minor's promotion extent laid survivors across the whole extent, and their
//! mark set/clear flipped one bit per 64-byte cell in the survivors at the
//! start of each later unit: `minor_in_full_uaf.ts` with
//! `PERRY_GC_FORCE_EVACUATE=1` on macOS arm64 read `p.next` as
//! `0x7ffd01010fdb41c9` (bits 0 and 40 set) and faulted.

use super::super::*;
use super::support::*;

/// Three megabytes: more than one `region::ALIGN` unit on every target
/// (1 MiB on Apple, 2 MiB elsewhere), so the cell needs a dedicated extent.
const LARGE_PAYLOAD: usize = 3 * 1024 * 1024;

/// Kill a dedicated large old cell, rebuild the hole list as a sweep does,
/// and return the listed holes that lie inside the cell's extent.
fn holes_in_a_dead_large_extent() -> Vec<(usize, usize)> {
    let _isolation = copying_nursery_isolation_lock();
    clear_marks();
    old_free_reset_for_test();
    crate::arena::old_pages_begin_gc_cycle();

    let user = crate::arena::arena_alloc_gc_old(LARGE_PAYLOAD, 8, GC_TYPE_STRING) as usize;
    let (header, total) = old_test_header_and_size(user);
    assert!(
        crate::arena::is_large_storage(user),
        "premise: a multi-unit cell owns a dedicated large extent"
    );
    let start = header as usize;
    let end = start + total;
    let listed = {
        let _heap_change = crate::gc::heap_generation::HeapChange::begin(
            crate::gc::heap_generation::HeapChangeKind::Sweep,
        );
        // The cell dies the way a sweep kills an old object, and the rebuild
        // is asked to parse its block: on main a budgeted full's rebuild
        // listed such a cell (FEVACMAC1, 4 and 8 MiB holes), so the walk
        // itself must refuse it whatever its caller selects.
        unsafe { super::super::oldgen::invalidate_dead_old_arena_header(header, total) };
        super::super::old_free::old_free_rebuild_from_old_blocks(
            crate::arena::longlived_end(),
            |_| true,
        );
        old_free_listed_for_test()
    };
    let inside: Vec<_> = listed
        .into_iter()
        .filter(|&(hole, _)| hole >= start && hole < end)
        .collect();
    old_free_reset_for_test();
    clear_marks();
    inside
}

#[test]
fn a_dead_large_extent_lists_no_hole() {
    let inside = holes_in_a_dead_large_extent();
    assert!(
        inside.is_empty(),
        "a hole in a dedicated large extent hands out bytes past its first unit, \
         where no mark bit can describe them: {inside:x?}"
    );
}

/// Sabotage twin: with the large-extent skip turned off, the same fixture
/// lists the dead cell as one hole spanning several units, so the test above
/// is the one that sees the defect.
#[test]
fn sabotage_large_extent_holes_listed_again() {
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            crate::arena::LARGE_EXTENT_HOLES_SABOTAGED.with(|c| c.set(false));
        }
    }
    crate::arena::LARGE_EXTENT_HOLES_SABOTAGED.with(|c| c.set(true));
    let _restore = Restore;
    let inside = holes_in_a_dead_large_extent();
    assert_eq!(
        inside.len(),
        1,
        "the dead cell is listed whole: {inside:x?}"
    );
    assert!(
        inside[0].1 > 1024 * 1024,
        "the listed hole spans past the first unit: {inside:x?}"
    );
}
