//! #7187 Phase A — lazy write-barrier arming.
//!
//! Kept in its own file rather than appended to `barrier.rs`, which is already
//! at the 2 000-line cap `scripts/check/check_file_size.sh` enforces.

use super::super::*;
use super::barrier::assert_heap_child_marked;
use super::support::*;

// ── #7187 Phase A: lazy barrier arming ─────────────────────────────────────
//
// Three tests, deliberately shaped as a liveness triad rather than as "nothing
// threw". CLAUDE.md's failure mode #4 — the gate runs but its subject never did
// — is the one that has cost this repo the most (`PERRY_GC_FORCE_EVACUATE` was
// inert for every `gc()`-driven test for months, #6942/#6946). So each test
// asserts that the mechanism it covers was actually exercised:
//
//   1. the unarmed barrier really skipped (the log is empty for a real edge),
//   2. the reconstruct really ran and really recovered that edge (census
//      counters, plus the child ends up marked through it),
//   3. suppressing the reconstruct really loses the edge — the sabotage arm,
//      without which (1) and (2) would both pass on a fixture that never
//      produced an old→young edge at all.

/// Opens the unarmed window for THIS TEST'S THREAD ONLY and closes it on drop.
/// A global disarm would reach every concurrently-running test — measured: two
/// `gc::tests::teardown` cases went red under the default parallel run before
/// the override became thread-local. And closing on drop matters even so,
/// because libtest may reuse the thread for a later test.
struct UnarmedWindowGuard;

impl UnarmedWindowGuard {
    fn open() -> Self {
        reset_barrier_arming_for_tests();
        Self
    }
}

impl Drop for UnarmedWindowGuard {
    fn drop(&mut self) {
        close_barrier_arming_window_for_tests();
    }
}

/// The fixture the whole lever is about, and the shape of the bug it must not
/// reintroduce: a **born-old** parent (`arena_alloc_gc_old`, exactly what
/// `arena_alloc_gc` does for anything over `LARGE_OBJECT_THRESHOLD_BYTES` —
/// `batch.ts`'s 40 000-element arrays) holding a **nursery** child, stored
/// while the barrier has never been armed. `note_array_slot_layout_only`'s
/// comment records the last time this went wrong: "155 edges, all born-old
/// array→young object; the store never hit any barrier".
unsafe fn born_old_parent_with_young_child() -> (usize, *mut u64, usize) {
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (old_obj, fields) = alloc_old_test_object(1);
    *fields = ptr_bits(young);
    js_write_barrier_slot(ptr_bits(old_obj as usize), fields as u64, ptr_bits(young));
    (old_obj as usize, fields, young)
}

#[test]
fn full_root_counts_arm_cold_stores_without_marking_dead_owners_children() {
    for suppress_reconstruct in [false, true] {
        let _guard = GcTestIsolationGuard::new();
        reset_remembered_set();
        clear_marks();
        let _window = UnarmedWindowGuard::open();
        let (_old, fields, young) = unsafe { born_old_parent_with_young_child() };
        let page = crate::arena::generation_page_for_addr(fields as usize);
        assert!(!old_page_has_recorded_slot(page));
        if suppress_reconstruct {
            // Negative control: announce arming without recovering the store.
            arm_barrier_for_tests();
        }
        let valid = build_valid_pointer_set();
        let mut state = barrier::RememberedSetRootMarkState::new_with_marking(false);
        assert!(state.step(&valid, 1));
        assert_eq!(state.stats().newly_marked, 0);
        assert!(barrier_remembering_armed());
        assert_eq!(old_page_has_recorded_slot(page), !suppress_reconstruct);
        assert_eq!(
            remembered_reconstruct_census().reconstructs,
            u64::from(!suppress_reconstruct)
        );
        unsafe {
            assert_eq!(
                crate::gc::mark_state::flags(header_from_user_ptr(young as *const u8))
                    & GC_FLAG_MARKED,
                0
            );
        }
        // A subsequent minor consumes the recovered page. The negative
        // control loses that child through the same production root scan.
        let stats = mark_remembered_set_roots(&valid);
        assert_eq!(stats.newly_marked > 0, !suppress_reconstruct);
        reset_remembered_set();
        clear_marks();
    }
}

#[test]
fn test_7187_unarmed_barrier_logs_nothing_and_first_snapshot_reconstructs() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();
    clear_marks();
    let _window = UnarmedWindowGuard::open();

    let (_old, fields, young) = unsafe { born_old_parent_with_young_child() };
    let slot_page = crate::arena::generation_page_for_addr(fields as usize);

    // (1) The subject was live: this is a genuine old→young edge, it went
    // through the real barrier entry point, and the barrier logged NOTHING.
    assert!(
        !barrier_remembering_armed(),
        "fixture must run inside the unarmed window"
    );
    assert_eq!(
        remembered_dirty_page_count(),
        0,
        "an unarmed barrier must not maintain the remembered set — that skip \
         IS the lever, and a non-zero count here means it never engaged"
    );
    assert!(
        !old_page_has_recorded_slot(slot_page),
        "the written slot's old page must be undirtied while unarmed"
    );
    assert_eq!(remembered_reconstruct_census().reconstructs, 0);

    // (2) The first read of the remembered set reconstructs what the barrier
    // did not log, and the collector finds the child through it.
    let valid_ptrs = build_valid_pointer_set();
    let stats = mark_remembered_set_roots(&valid_ptrs);

    let census = remembered_reconstruct_census();
    assert_eq!(
        census.reconstructs, 1,
        "the first remembered-set read must reconstruct exactly once"
    );
    assert!(
        census.recovered_old_pages >= 1,
        "the reconstruct recovered no old→young pages at all — it walked \
         nothing, or looked for the wrong thing"
    );
    assert!(
        old_page_has_recorded_slot(slot_page),
        "the reconstruct must cover the exact page the unarmed store skipped"
    );
    assert!(
        stats.newly_marked >= 1,
        "remembered-set root marking found no young children"
    );
    assert_heap_child_marked(young as *const u8, "young child of born-old parent");

    // (3) Arming went live: the next store is logged by the barrier itself,
    // with no reconstruct involved.
    assert!(
        barrier_remembering_armed(),
        "the first remembered-set read must arm the barrier"
    );
    reset_remembered_set();
    clear_marks();
    let young2 = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    unsafe {
        *fields = ptr_bits(young2);
    }
    js_write_barrier_slot(ptr_bits(_old), fields as u64, ptr_bits(young2));
    assert!(
        old_page_has_recorded_slot(slot_page),
        "once armed, the barrier must log the edge without a reconstruct"
    );
    assert_eq!(
        remembered_reconstruct_census().reconstructs,
        1,
        "arming must not re-run the reconstruct"
    );

    reset_remembered_set();
    clear_marks();
}

/// Sabotage arm. Same fixture, reconstruct suppressed — the edge must be LOST.
/// A version of the test above that passes with and without the reconstruct
/// would be testing nothing; this is what makes it testing something.
#[test]
fn test_7187_without_the_reconstruct_the_unarmed_edge_is_uncovered() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();
    clear_marks();
    let _window = UnarmedWindowGuard::open();

    let (_old, fields, young) = unsafe { born_old_parent_with_young_child() };
    let slot_page = crate::arena::generation_page_for_addr(fields as usize);
    assert_eq!(remembered_dirty_page_count(), 0);

    // Suppress the reconstruct by marking this thread as already-reconstructed
    // WITHOUT having reconstructed — the one thing the production path can
    // never do, and precisely the mistake a future refactor could make.
    arm_barrier_for_tests();

    let valid_ptrs = build_valid_pointer_set();
    let stats = mark_remembered_set_roots(&valid_ptrs);

    assert_eq!(
        remembered_reconstruct_census().reconstructs,
        0,
        "sabotage arm must actually suppress the reconstruct"
    );
    assert!(
        !old_page_has_recorded_slot(slot_page),
        "with the reconstruct suppressed the unarmed edge must stay uncovered \
         — if this page is dirty, something else is covering it and the \
         positive test above proves nothing"
    );
    assert_eq!(
        stats.newly_marked, 0,
        "no young child should be reachable through an empty remembered set"
    );
    unsafe {
        let child_header = header_from_user_ptr(young as *const u8);
        assert_eq!(
            u8::from(crate::gc::mark_state::is_marked(child_header)),
            0,
            "the young child must be UNMARKED without the reconstruct — this \
             is the sweep-a-live-object bug the reconstruct prevents"
        );
    }

    reset_remembered_set();
    clear_marks();
}

/// End-to-end through the real collection entry point rather than
/// `mark_remembered_set_roots` directly: a minor that begins in the unarmed
/// window must still see complete old→young coverage.
#[test]
fn test_7187_minor_in_the_unarmed_window_has_complete_old_young_coverage() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();
    clear_marks();
    let _window = UnarmedWindowGuard::open();

    let (_old, _fields, _young) = unsafe { born_old_parent_with_young_child() };
    assert_eq!(
        remembered_dirty_page_count(),
        0,
        "the minor must start from an EMPTY log for this to be a real test"
    );

    let _freed = gc_collect_minor();

    let census = remembered_reconstruct_census();
    assert_eq!(census.reconstructs, 1, "the minor must have reconstructed");
    assert!(census.recovered_old_pages >= 1);
    assert!(
        barrier_remembering_armed(),
        "a collection must leave the barrier armed"
    );
    let stats = verify_old_to_young_edges_covered();
    assert_eq!(
        stats.missing_edges, 0,
        "a minor started in the unarmed window left old→young edges uncovered"
    );

    reset_remembered_set();
    clear_marks();
}

// ── #11549: the arming walk skips wholly-nursery blocks ────────────────────
//
// The same triad shape. The positive test proves the skip ENGAGED (the walk
// visited fewer objects than the nursery alone holds) and that the edge is
// still recovered; the sabotage arm skips old blocks too and must lose the
// edge, which proves the positive test's recovery comes from the walk under
// test and not from some other coverage.

const ARMING_WALK_YOUNG_OBJECTS: usize = 4096;

/// The born-old fixture plus a young generation far larger than the old one.
fn arming_walk_fixture() -> (usize, Vec<usize>) {
    let (_old, fields, young) = unsafe { born_old_parent_with_young_child() };
    let mut keep = vec![young];
    for _ in 0..ARMING_WALK_YOUNG_OBJECTS {
        keep.push(crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize);
    }
    (
        crate::arena::generation_page_for_addr(fields as usize),
        keep,
    )
}

#[test]
fn test_11549_arming_walk_skips_nursery_blocks_and_recovers_the_edge() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();
    clear_marks();
    let _window = UnarmedWindowGuard::open();

    let (slot_page, young) = arming_walk_fixture();
    assert!(
        young.iter().all(|&addr| matches!(
            crate::arena::classify_heap_generation(addr),
            crate::arena::HeapGeneration::Nursery
        )),
        "the fixture's young objects must be nursery-resident for the skip to have a subject"
    );
    let valid_ptrs = build_valid_pointer_set();
    let _ = mark_remembered_set_roots(&valid_ptrs);

    let census = remembered_reconstruct_census();
    assert_eq!(census.reconstructs, 1);
    assert!(
        old_page_has_recorded_slot(slot_page),
        "skipping nursery blocks must not lose the born-old parent's edge"
    );
    assert!(
        census.objects_walked < ARMING_WALK_YOUNG_OBJECTS as u64,
        "the walk visited {} objects while the nursery alone holds {} — the \
         nursery-block skip did not engage",
        census.objects_walked,
        ARMING_WALK_YOUNG_OBJECTS
    );
    assert!(
        census.objects_walked >= 1,
        "the old parent must have been walked"
    );

    reset_remembered_set();
    clear_marks();
}

/// Sabotage arm: a skip that also drops OLD blocks must lose the edge.
#[test]
fn test_11549_arming_walk_that_skips_old_blocks_loses_the_edge() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();
    clear_marks();
    let _window = UnarmedWindowGuard::open();

    let (slot_page, _young) = arming_walk_fixture();
    let _sabotage = crate::gc::remembered::arming_walk_sabotage::Guard::arm();
    let valid_ptrs = build_valid_pointer_set();
    let _ = mark_remembered_set_roots(&valid_ptrs);

    let census = remembered_reconstruct_census();
    assert_eq!(census.reconstructs, 1, "the reconstruct must still run");
    assert_eq!(census.objects_walked, 0, "sabotage must skip every block");
    assert!(
        !old_page_has_recorded_slot(slot_page),
        "with every block skipped the edge must be uncovered — if the page is \
         dirty, something other than the walk covers it and the positive test \
         proves nothing"
    );

    reset_remembered_set();
    clear_marks();
}
