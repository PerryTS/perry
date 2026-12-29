//! MINORPAUSE1 R3: a copying minor's promotions bump through whole old-gen
//! holes (the promotion extent) instead of taking a hole per object.
//!
//! The case it is for: a full has left the old generation fragmented (many
//! holes of every size), and the next nursery is nearly fully live, so the
//! minor evacuates it into those holes. Before R3 each promoted object took
//! the smallest listed hole that held it: a segregated-fit search, a chain pop
//! and a split per object, and consecutive survivors scattered over the heap.
//! Now the largest listed hole is taken whole and the survivors are laid out
//! in it back to back; the small holes stay listed.

use super::super::*;
use super::support::*;

const SMALL_PAYLOAD: usize = 40;
const YOUNG_PAYLOAD: usize = 1000;
const YOUNG_STRINGS: usize = 20;
/// 90% of the nursery's strings stay reachable.
const YOUNG_LIVE: usize = 18;
const MEDIUM_HOLES: usize = 16;
/// Each large hole takes this many survivors.
const LARGE_HOLE_STRINGS: usize = 11;

fn old_string(payload: usize) -> usize {
    crate::arena::arena_alloc_gc_old(payload, 8, GC_TYPE_STRING) as usize
}

fn total_of(user: usize) -> usize {
    unsafe { (*header_from_user_ptr(user as *const u8)).size as usize }
}

fn header_of(user: usize) -> usize {
    user - GC_HEADER_SIZE
}

/// Every listed hole is listed once, reads dead, and the byte counter is the
/// listed total.
fn listed_consistent() -> Vec<(usize, usize)> {
    let listed = old_free_listed_for_test();
    let mut seen = std::collections::HashSet::new();
    let mut bytes = 0usize;
    for &(user, size) in &listed {
        assert!(seen.insert(user), "hole {user:#x} is listed twice");
        let (header, header_size) = old_test_header_and_size(user);
        assert_eq!(
            unsafe { (*header).obj_type },
            0,
            "a listed hole must read dead"
        );
        assert_eq!(header_size, size, "a hole must sit on its own size's chain");
        bytes += size;
    }
    assert_eq!(
        old_free_bytes(),
        bytes,
        "the byte counter follows the chains"
    );
    listed
}
