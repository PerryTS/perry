//! Cells that keep references outside their own words inside a full marking cycle
//! (`pheap::cmark::outside`, R-WORDS): a snapshot of AsyncLocalStorage and the state of an
//! async resource, whose stores lie in a Rust vector.
//!
//! The stores are old and named by the vector alone when the cycle starts. The cycle ends
//! by the marker's row, which reads no old cell again, so only the marker keeps them. Each
//! schedule is run with the marker stopped after every number of words: before, while and
//! after it has the cell. The sabotage words `outsidewords`, `forgetsilent` and `nolog` take
//! one protection away each and lose the stores.
use super::super::*;
use super::support::*;
use crate::async_context::{AsyncLocalStoragePayload, capture_context, clear_store, enter_with};
use crate::pheap::cmark;

/// Shadow slots: the old object that names the cell, and the one that gets the stores.
const KEEP: u32 = 0;
const STASH: u32 = 1;
const STORES: usize = 3;
/// More words than the marker has to read in a fixture.
const CUTS: usize = 40;

type Stores = [u64; STORES];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Snapshot,
    State,
}
const KINDS: [Kind; 2] = [Kind::Snapshot, Kind::State];

fn address(bits: u64) -> usize {
    (bits & POINTER_MASK) as usize
}
fn old_object(fields: u32) -> u64 {
    ptr_bits(unsafe { alloc_old_test_object(fields).0 } as usize)
}
fn put(slot: u32, field: u32, word: u64) {
    let owner = address(js_shadow_slot_get(slot)) as *mut crate::ObjectHeader;
    crate::object::js_object_set_field(owner, field, crate::JSValue::from_bits(word));
}
fn alive(stores: &Stores) -> usize {
    let is_cell = |bits: &&u64| crate::pheap::is_cell_start(address(**bits) - GC_HEADER_SIZE);
    stores.iter().filter(is_cell).count()
}

/// A cell of `kind` whose vector holds `stores`, one for each of so many storages.
fn cell(kind: Kind, stores: &Stores) -> u64 {
    let storages = [(); STORES].map(|()| AsyncLocalStoragePayload::default());
    for (storage, store) in storages.iter().zip(stores) {
        enter_with(storage.token(), f64::from_bits(*store));
    }
    let cell = match kind {
        Kind::Snapshot => {
            crate::async_context::alloc_snapshot_holder_in::<true>(capture_context()) as u64
        }
        Kind::State => {
            let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
            crate::async_hooks::init_scheduled_resource("TickObject", undefined, None).async_id
        }
    };
    for storage in &storages {
        clear_store(storage.token());
    }
    let expected = match kind {
        Kind::Snapshot => GC_TYPE_ASYNC_SNAPSHOT,
        Kind::State => GC_TYPE_ASYNC_RESOURCE_STATE,
    };
    let header = unsafe { header_from_user_ptr(cell as *const u8) };
    assert_eq!(unsafe { (*header).obj_type }, expected);
    ptr_bits(cell as usize)
}

/// The guards of one fixture with the cell in place, and its stores.
fn fixture(kind: Kind) -> (impl Sized, u64, Stores) {
    let guard = CopyingNurseryTestGuard::new(2);
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scan = ConservativeScanDisabledGuard::new();
    crate::async_hooks::reset_for_tests();
    crate::async_hooks::test_set_hooks_active(true);
    js_shadow_slot_set(KEEP, old_object(1));
    js_shadow_slot_set(STASH, crate::value::TAG_UNDEFINED);
    let stores = [(); STORES].map(|()| old_object(1));
    let cell = cell(kind, &stores);
    put(KEEP, 0, cell);
    ((scan, triggers, guard), cell, stores)
}

/// A cycle has started; the marker has read nothing yet, and reads only what a test steps:
/// in a heap this small the first birth would pay for the whole marking.
fn start(check: u8, sab: u32, sab2: u32) {
    cmark::configure(true, check, sab);
    cmark::sabotage2_in_tests(sab2);
    cmark::end_by_row_in_tests();
    assert!(cmark::request_start());
    let _ = gc_collect_minor();
    assert!(cmark::phase() == cmark::Phase::Marking, "the cycle started");
    cmark::births_pay_nothing_in_tests();
}
/// Bytes and cells the marker has read.
fn read() -> (usize, u64) {
    let (_, bytes, cells) = cmark::sums_in_tests();
    (bytes, cells)
}
fn end() {
    cmark::run_to_end(0);
    let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::Direct,
        steps_before: Some(GcStepSnapshot::current()),
    });
    pheap_cycle::finish_pending_sweep();
    assert!(cmark::phase() == cmark::Phase::Idle);
    cmark::configure(false, 0, 0);
    crate::async_hooks::test_set_hooks_active(false);
}

/// Nothing happens but the cycle.
fn held(kind: Kind, check: u8, sab2: u32) -> usize {
    let (_fixture, _, stores) = fixture(kind);
    start(check, 0, sab2);
    end();
    alive(&stores)
}

/// After `cut` words of marking the program moves the stores to an object born old in the
/// cycle, which the marker never reads, and the cell gives them up: the state forgets its
/// vector, the snapshot loses the slot that names it.
fn moved(kind: Kind, cut: usize, sab: u32, sab2: u32) -> usize {
    let (_fixture, cell, stores) = fixture(kind);
    start(0, sab, sab2);
    cmark::step_words(cut);
    let before = read();
    js_shadow_slot_set(STASH, old_object(STORES as u32));
    for (field, store) in stores.iter().enumerate() {
        put(STASH, field as u32, *store);
    }
    match kind {
        Kind::Snapshot => put(KEEP, 0, crate::value::TAG_UNDEFINED),
        Kind::State => crate::async_hooks::destroy_scheduled(address(cell) as u64),
    }
    assert_eq!(read(), before, "premise: the marker read while they moved");
    end();
    alive(&stores)
}

/// After `cut` words another cell of the kind, born in the cycle with a vector of its own,
/// takes the place of the first.
fn replaced(kind: Kind, cut: usize) -> usize {
    let (_fixture, _, stores) = fixture(kind);
    start(0, 0, 0);
    cmark::step_words(cut);
    let before = read();
    let next = cell(kind, &stores);
    put(KEEP, 0, next);
    assert_eq!(read(), before, "premise: the marker read meanwhile");
    end();
    alive(&stores)
}

#[test]
fn the_marker_reads_the_stores_outside_the_cell() {
    for kind in KINDS {
        assert_eq!(held(kind, 0, 0), STORES, "{kind:?}");
        assert_eq!(held(kind, 1, 0), STORES, "{kind:?}, the loop of the check");
    }
}
#[test]
fn a_marker_that_reads_only_words_loses_a_snapshot() {
    assert_eq!(held(Kind::Snapshot, 0, cmark::S2_OUTSIDEWORDS), 0);
}
#[test]
fn a_marker_that_reads_only_words_loses_a_resource_state() {
    assert_eq!(held(Kind::State, 0, cmark::S2_OUTSIDEWORDS), 0);
}
/// The premise of the schedules: the cuts stop the marker before it has read a cell, between
/// two cells, and when it has read all.
#[test]
fn the_cuts_stop_the_marker_before_between_and_after_the_cells() {
    for kind in KINDS {
        let at = |cut| {
            let (_fixture, _, _) = fixture(kind);
            start(0, 0, 0);
            let done = cmark::step_words(cut);
            let (_, cells) = read();
            end();
            (cells, done)
        };
        assert_eq!(at(0), (0, false), "{kind:?}");
        let (all, done) = at(CUTS - 1);
        assert!(done, "{kind:?}: {CUTS} cuts are too few");
        let between = (0..CUTS).filter(|&cut| (1..all).contains(&at(cut).0));
        assert!(between.count() > 0, "{kind:?}");
    }
}
#[test]
fn stores_moved_out_at_any_time_of_a_cycle_stay() {
    for kind in KINDS {
        for cut in 0..CUTS {
            assert_eq!(moved(kind, cut, 0, 0), STORES, "{kind:?}, cut {cut}");
        }
    }
}
#[test]
fn a_state_that_forgets_silently_loses_its_stores() {
    assert_eq!(moved(Kind::State, 0, 0, cmark::S2_FORGETSILENT), 0);
}
#[test]
fn a_snapshot_dropped_without_a_log_loses_its_stores() {
    assert_eq!(moved(Kind::Snapshot, 0, cmark::SAB_NOLOG, 0), 0);
}
#[test]
fn a_cell_born_in_the_cycle_keeps_the_stores_it_took_over() {
    for kind in KINDS {
        for cut in 0..CUTS {
            assert_eq!(replaced(kind, cut), STORES, "{kind:?}, cut {cut}");
        }
    }
}
