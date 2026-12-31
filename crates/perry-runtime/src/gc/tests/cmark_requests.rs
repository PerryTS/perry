//! Who asks for a full while the full marker is on (`pheap::cmark`): the growth
//! of the old bytes starts a cycle and does not mark in the pause; a cycle whose
//! program enters code without write barriers proves nothing.
use super::super::*;
use super::support::*;
use crate::pheap::{cmark, test_collections};

const KEEP: u32 = 0;

/// The guards of one test, with an old object in place.
fn fixture() -> impl Sized {
    let guard = CopyingNurseryTestGuard::new(1);
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scan = ConservativeScanDisabledGuard::new();
    let old = unsafe { alloc_old_test_object(1).0 } as usize;
    js_shadow_slot_set(KEEP, ptr_bits(old));
    (scan, triggers, guard)
}
fn marker_on() {
    cmark::configure(true, 0, 0);
    cmark::end_by_row_in_tests();
}
fn old_reclaim() -> (u64, u64) {
    let (youngs, fulls) = test_collections();
    let _ = gc_collect_old_reclaim(GcTriggerSnapshot::capture(GcTriggerKind::OldGenBytes));
    let (youngs_after, fulls_after) = test_collections();
    (youngs_after - youngs, fulls_after - fulls)
}
fn young() -> (u64, u64) {
    let (youngs, fulls) = test_collections();
    let _ = gc_collect_minor_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::ArenaBytes));
    let (youngs_after, fulls_after) = test_collections();
    (youngs_after - youngs, fulls_after - fulls)
}

#[test]
fn an_old_reclaim_starts_a_cycle_and_ends_it_beside_the_young_requests() {
    let _guards = fixture();
    assert_eq!(old_reclaim(), (0, 1), "marker off: the full itself");
    marker_on();
    assert_eq!(old_reclaim(), (1, 0), "marker on: the young that starts it");
    assert!(cmark::phase() == cmark::Phase::Marking);
    assert!(cmark::is_the_old_reclaim());
    assert_eq!(old_reclaim(), (0, 0), "the open cycle is the reclaim");
    assert!(cmark::phase() == cmark::Phase::Marking);
    cmark::run_to_end(0);
    assert!(!cmark::is_the_old_reclaim(), "it is due now: the end");
    assert_eq!(young(), (1, 0), "a young request is a young collection");
    assert!(cmark::phase() == cmark::Phase::Done);
    assert_eq!(
        old_reclaim(),
        (1, 1),
        "a cycle that is done ends at the request, behind its young collection"
    );
    assert_eq!(cmark::end_young_cells(), 0);
    assert!(cmark::phase() == cmark::Phase::Idle);
    assert!(!cmark::is_the_old_reclaim());
}

/// External bytes advance the marker, although the page heap hands out nothing:
/// when they reach the limit of the open cycle, all of it is marked.
#[test]
fn external_births_mark_the_open_cycle() {
    let _guards = fixture();
    let keep = (js_shadow_slot_get(KEEP) & POINTER_MASK) as *mut crate::ObjectHeader;
    // A chain of old objects behind the rooted one.
    let mut next = 0;
    for _ in 0..2000 {
        let old = unsafe { alloc_old_test_object(1).0 };
        crate::object::js_object_set_field(old, 0, crate::JSValue::from_bits(next));
        next = ptr_bits(old as usize);
    }
    crate::object::js_object_set_field(keep, 0, crate::JSValue::from_bits(next));
    marker_on();
    assert_eq!(old_reclaim(), (1, 0));
    assert!(!cmark::step_words(8), "the chain is not marked yet");
    let (mut born, step) = (0, 1 << 10);
    while cmark::phase() == cmark::Phase::Marking {
        gc_note_external_side_alloc(step);
        born += step;
    }
    assert!(cmark::phase() == cmark::Phase::Done && !cmark::is_the_old_reclaim());
    assert_eq!(old_reclaim(), (1, 1), "the request that ends it");
    gc_note_external_side_free(born);
}

/// However far the old bytes grow during the marking, the reclaim leaves it to the
/// slices: finishing it at once would mark the rest of the heap in one stop.
#[test]
fn a_reclaim_asked_for_during_the_marking_finishes_nothing() {
    let _guards = fixture();
    marker_on();
    assert_eq!(old_reclaim(), (1, 0));
    policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(0));
    if cmark::phase() == cmark::Phase::Marking {
        assert!(cmark::is_the_old_reclaim());
        assert_eq!(old_reclaim(), (0, 0));
        assert!(cmark::phase() == cmark::Phase::Marking);
    }
}

/// A parked program's cycle: one page of words per step, and the end leaves the
/// sweep to later steps.
#[test]
fn a_park_drives_a_cycle_page_by_page() {
    use policy::park_marker;
    let _guards = fixture();
    marker_on();
    cmark::end_by_row_in_tests();
    let fulls = crate::pheap::test_collections().1;
    assert!(park_marker::open(GcTriggerKind::IdleReclaim));
    assert_eq!(
        crate::pheap::test_collections().1,
        fulls,
        "no full in the start"
    );
    let mut steps = 0;
    while park_marker::owes_work() {
        park_marker::step();
        steps += 1;
        assert!(steps < 1_000_000, "the park never ends");
    }
    assert!(steps > 2, "mark, end and sweep in {steps} steps");
    assert!(cmark::phase() == cmark::Phase::Idle && !crate::pheap::sweep::pending());
    assert_eq!(crate::pheap::test_collections().1, fulls + 1);
}

#[test]
fn code_without_write_barriers_drops_an_open_cycle() {
    let _guards = fixture();
    marker_on();
    assert_eq!(old_reclaim(), (1, 0));
    cmark::run_to_end(0);
    let cycles = cmark::stats().0;
    crate::gc::barrier::js_gc_write_barriers_omitted();
    assert_eq!(young(), (0, 1), "one exact full");
    assert_eq!(cmark::stats().0, cycles, "the cycle was dropped, not used");
    assert!(cmark::phase() == cmark::Phase::Idle);
}

/// R-START-AHEAD: the survivors of the last young collection take the old bytes
/// past the band. The collection that promotes them is the start of the cycle:
/// no second one runs over an empty window.
#[test]
fn nostartahead_takes_a_second_young_collection() {
    let youngs = |sab: u32| {
        let _guards = fixture();
        cmark::configure(true, 0, sab);
        cmark::end_by_row_in_tests();
        for slot in [0, 1] {
            let cell = crate::object::js_object_alloc(0, 4);
            js_shadow_slot_set(slot, ptr_bits(cell as usize));
        }
        assert_eq!(young().0, 1, "both survive");
        assert!(crate::pheap::survivor_bytes() != 0);
        while policy::cmark_old_bytes() < policy::old_reclaim_open_bytes(0) {
            unsafe { alloc_old_test_object(1 << 14) };
        }
        // The largest growth that is not due yet: the survivors make it due.
        let old = policy::cmark_old_bytes();
        let due =
            |grown: usize| cmark::start_due(grown, 0, policy::old_reclaim_open_bytes(old - grown));
        let (mut low, mut high) = (0, old);
        while high - low > 1 {
            let middle = (low + high) / 2;
            *(if due(middle) { &mut high } else { &mut low }) = middle;
        }
        assert!(low != 0 && !due(low) && due(high));
        policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(old - low));
        young();
        let started = cmark::phase() == cmark::Phase::Marking;
        // The next run of the fixture begins without a cycle.
        let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(
            GcTriggerKind::Direct,
        ));
        pheap_cycle::finish_pending_sweep();
        cmark::configure(false, 0, 0);
        started
    };
    assert!(youngs(0), "the promoting collection starts the cycle");
    assert!(!youngs(cmark::SAB_NOSTARTAHEAD), "the word changes nothing");
}

/// A chain of large old objects of `bytes` bytes in all, `keep`: behind the
/// rooted one.
fn large_old(bytes: usize, keep: bool) {
    let from = policy::cmark_old_bytes();
    let mut next = 0;
    while policy::cmark_old_bytes() - from < bytes {
        let old = unsafe { alloc_old_test_object(1 << 14).0 };
        crate::object::js_object_set_field(old, 0, crate::JSValue::from_bits(next));
        next = ptr_bits(old as usize);
    }
    if keep {
        let root = (js_shadow_slot_get(KEEP) & POINTER_MASK) as *mut crate::ObjectHeader;
        crate::object::js_object_set_field(root, 0, crate::JSValue::from_bits(next));
    }
}

/// Bytes that a young collection promotes are no growth that goes on during the
/// marking: they start no cycle before the full would be due. Births are.
#[test]
fn leadall_starts_a_cycle_ahead_of_the_full() {
    let on_time = |sab: u32| {
        let _guards = fixture();
        cmark::configure(true, 0, sab);
        large_old(4 << 20, true);
        let grown = policy::cmark_old_bytes();
        assert!(cmark::start_due(grown, 0, grown + 1), "births lead");
        let on_time = !cmark::start_due(grown, grown, grown + 1);
        cmark::configure(false, 0, 0);
        on_time
    };
    assert!(on_time(0), "promotions start it where the full is due");
    assert!(!on_time(cmark::SAB_LEADALL), "the word changes nothing");
}

/// R-PACE-ROOM: a third of the band is handed out and all is marked, however many
/// old bytes there are. External births, which are the growth itself.
#[test]
fn fullroom_leaves_the_cycle_open_past_its_room() {
    let within = |sab: u32| {
        let _guards = fixture();
        cmark::configure(true, 0, sab);
        cmark::end_by_row_in_tests();
        let band = policy::old_reclaim_open_bytes(0);
        large_old(band, true);
        policy::GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(0));
        let room = policy::cmark_band() / 3;
        assert_eq!(old_reclaim(), (1, 0));
        let (mut born, step) = (0, 1 << 12);
        while cmark::phase() == cmark::Phase::Marking {
            gc_note_external_side_alloc(step);
            born += step;
        }
        assert_eq!(old_reclaim(), (1, 1));
        gc_note_external_side_free(born);
        super::super::pheap_cycle::finish_pending_sweep();
        born <= room + step
    };
    assert!(within(0), "marked within its room");
    assert!(!within(cmark::SAB_FULLROOM), "the word changes nothing");
}

/// Large births over an unswept heap take the pages of the dead, not new ones.
#[test]
fn nobirthsweep_grows_the_heap_beside_its_dead() {
    let reused = |sab: u32| {
        let _guards = fixture();
        cmark::configure(true, 0, sab);
        cmark::end_by_row_in_tests();
        const BYTES: usize = 24 << 20;
        large_old(BYTES, false);
        assert_eq!(old_reclaim(), (1, 0));
        cmark::run_to_end(0);
        assert_eq!(old_reclaim(), (1, 1));
        assert!(crate::pheap::sweep::pending());
        let committed = crate::pheap::committed_bytes();
        large_old(BYTES / 2, false);
        let grown = crate::pheap::committed_bytes().saturating_sub(committed);
        super::super::pheap_cycle::finish_pending_sweep();
        grown < BYTES / 4
    };
    assert!(reused(0), "the dead runs are swept first");
    assert!(!reused(cmark::SAB_NOBIRTHSWEEP), "the word changes nothing");
}
