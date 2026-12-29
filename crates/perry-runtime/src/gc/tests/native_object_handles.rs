//! The handles of native objects (`crate::native_object`): one object has one
//! handle while the handle lives, and the table that ensures this never hands
//! out a handle that a collection is about to free.

use super::super::*;
use super::support::*;
use crate::native_object::{
    js_native_object_address, js_native_object_handle, replace_table, table_len,
};

const A: i64 = 11;
const B: i64 = 22;

fn clear_table() {
    replace_table(None);
}

/// The handle of an object at `address`, which nothing reads.
fn handle(address: i64, class: i64) -> u64 {
    js_native_object_handle(address, class, b"Item".as_ptr(), 4).to_bits()
}

fn cell(handle: u64) -> usize {
    (handle & POINTER_MASK) as usize
}

fn is_marked(handle: u64) -> bool {
    unsafe { crate::gc::mark_state::is_marked(header_from_user_ptr(cell(handle) as *const u8)) }
}

fn step_until_sweep(state: &mut GcCycleState) {
    for _ in 0..200_000 {
        if state.phase() == GcCyclePhase::Sweep {
            return;
        }
        state.step(GcWorkBudget::bounded(1));
    }
    panic!("the collection never reached the sweep");
}

fn finish(state: &mut GcCycleState) {
    for _ in 0..200_000 {
        if state.phase() == GcCyclePhase::Complete {
            return;
        }
        state.step(GcWorkBudget::bounded(1));
    }
    panic!("the collection did not end");
}

fn sliced_full() -> GcCycleState {
    let mut state = GcCycleState::new_full(GcTriggerSnapshot {
        kind: GcTriggerKind::Manual,
        steps_before: Some(GcStepSnapshot::current()),
    });
    state.set_progress_kind(GcProgressKind::NormalIncremental);
    state
}

/// Looks an object up between two slices of the sweep that frees its handle.
/// Reports whether it got that dying handle. `undo_prune` puts the table back
/// as it was before the sweep.
fn lookup_during_sweep(undo_prune: bool) -> bool {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    clear_table();
    let old = handle(0x1000, A);
    // The sweep starts with the newest cell, so these keep `old` for later.
    for at in 1..64 {
        handle(0x1000 + at * 16, A);
    }
    let mut state = sliced_full();
    step_until_sweep(&mut state);
    let before = replace_table(None);
    replace_table(before.clone());
    assert!(!is_marked(old), "premise: nothing holds the handle");
    for _ in 0..3 {
        state.step(GcWorkBudget::bounded(1));
    }
    assert_eq!(state.phase(), GcCyclePhase::Sweep, "premise: mid-sweep");
    assert!(
        malloc_user_ptr_tracked(cell(old) as *mut u8),
        "premise: the dead handle is not freed yet"
    );
    if undo_prune {
        replace_table(before);
    }
    let again = handle(0x1000, A);
    let got_dying = again == old;
    if got_dying {
        clear_table();
    }
    finish(&mut state);
    if !got_dying {
        assert!(malloc_user_ptr_tracked(cell(again) as *mut u8));
        assert_eq!(
            js_native_object_address(f64::from_bits(again), A, 0),
            0x1000
        );
    }
    clear_table();
    got_dying
}

#[test]
fn a_lookup_during_the_sweep_does_not_get_the_dying_handle() {
    assert!(!lookup_during_sweep(false));
}

#[test]
fn without_the_prune_that_lookup_gets_the_dying_handle() {
    assert!(lookup_during_sweep(true));
}

#[test]
fn a_lookup_after_the_last_root_scan_keeps_the_handle() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    clear_table();
    let old = handle(0x1000, A);
    let dropped = handle(0x2000, A);
    let mut state = sliced_full();
    step_until_sweep(&mut state);
    assert!(!is_marked(old), "premise: no root scan found the handle");
    assert_eq!(handle(0x1000, A), old);
    finish(&mut state);
    assert!(malloc_user_ptr_tracked(cell(old) as *mut u8));
    assert!(!malloc_user_ptr_tracked(cell(dropped) as *mut u8));
    assert_eq!(table_len(), 1);
    assert_eq!(handle(0x1000, A), old);
    clear_table();
}

#[test]
fn a_minor_that_frees_handles_takes_them_out_of_the_table() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    clear_table();
    let held = handle(0x1000, A);
    js_shadow_slot_set(0, held);
    let dropped = handle(0x2000, A);
    triggers.make_malloc_sweep_due();
    let trace = collect_minor_trace(GcTriggerKind::MallocCount);
    assert!(
        matches!(trace.collection_kind, GcCollectionKind::Full),
        "a due malloc sweep answers the minor request with a full"
    );
    assert!(!malloc_user_ptr_tracked(cell(dropped) as *mut u8));
    assert_eq!(table_len(), 1);
    assert_eq!(handle(0x1000, A), held);
    clear_table();
}

#[test]
fn a_struct_and_its_first_field_have_their_own_handles() {
    let _guard = CopyingNurseryTestGuard::new(2);
    clear_table();
    let outer = handle(0x1000, A);
    js_shadow_slot_set(0, outer);
    let inner = handle(0x1000, B);
    js_shadow_slot_set(1, inner);
    assert_ne!(outer, inner);
    for _ in 0..4 {
        assert_eq!(handle(0x1000, A), outer);
        assert_eq!(handle(0x1000, B), inner);
    }
    clear_table();
}

#[test]
fn a_disposed_handle_is_replaced() {
    let _guard = CopyingNurseryTestGuard::new(2);
    clear_table();
    let old = handle(0x1000, A);
    js_shadow_slot_set(0, old);
    crate::native_handle::js_native_handle_dispose(f64::from_bits(old));
    let new = handle(0x1000, A);
    js_shadow_slot_set(1, new);
    assert_ne!(new, old);
    assert_eq!(handle(0x1000, A), new);
    // The old cell dies later and must not take the new entry with it.
    js_shadow_slot_set(0, crate::value::TAG_UNDEFINED);
    let mut state = sliced_full();
    finish(&mut state);
    assert_eq!(handle(0x1000, A), new);
    clear_table();
}

#[test]
fn null_has_no_handle() {
    clear_table();
    assert_eq!(handle(0, A), crate::value::TAG_NULL);
    assert_eq!(table_len(), 0);
    let null = f64::from_bits(crate::value::TAG_NULL);
    assert_eq!(js_native_object_address(null, A, 1), 0);
}

#[test]
fn a_thread_can_end_with_handles_in_its_table() {
    std::thread::spawn(|| {
        for at in 1..100 {
            handle(at * 16, A);
        }
        assert_eq!(table_len(), 99);
    })
    .join()
    .expect("the thread ends");
}

/// Prints what the table costs; run by hand in a release build.
#[test]
#[ignore = "a measurement"]
fn cost_of_the_table() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    clear_table();
    const LIVE: i64 = 100_000;
    let start = std::time::Instant::now();
    for at in 1..=LIVE {
        std::hint::black_box(handle(at * 16, B));
    }
    let create = start.elapsed().as_nanos() as f64 / LIVE as f64;
    clear_table();
    let array = crate::array::js_array_alloc(LIVE as u32);
    let array = (1..=LIVE).fold(array, |array, at| {
        crate::array::js_array_push_f64(array, f64::from_bits(handle(at * 16, A)))
    });
    js_shadow_slot_set(0, ptr_bits(array as usize));
    let start = std::time::Instant::now();
    let mut sum = 0u64;
    for round in 0..100 {
        for at in 1..=LIVE {
            sum ^= handle(at * 16, A) ^ round;
        }
    }
    let lookup = start.elapsed().as_nanos() as f64 / (100 * LIVE) as f64;
    let full = || finish_at_once(&mut sliced_full());
    let minor = || {
        let trace = collect_minor_trace(GcTriggerKind::ArenaBytes);
        assert!(!trace.copying_nursery.malloc_sweep_due);
    };
    let collections: [(&str, &dyn Fn()); 2] = [("full", &full), ("minor", &minor)];
    for (name, collect) in collections {
        let mut best = [f64::MAX; 2];
        for _ in 0..30 {
            for (with_table, best) in best.iter_mut().enumerate() {
                let aside = (with_table == 0).then(|| replace_table(None));
                let start = std::time::Instant::now();
                collect();
                *best = best.min(start.elapsed().as_secs_f64() * 1e6);
                if let Some(table) = aside {
                    replace_table(table);
                }
            }
        }
        println!(
            "{name}: {:.0} us without the table, {:.0} us with it",
            best[0], best[1]
        );
    }
    assert_eq!(table_len(), LIVE as usize);
    println!("create {create:.1} ns, lookup {lookup:.1} ns ({sum})");
    clear_table();
}

fn finish_at_once(state: &mut GcCycleState) {
    while state.phase() != GcCyclePhase::Complete {
        state.step(GcWorkBudget::bounded(usize::MAX));
    }
}

/// The cells need this collector's allocator, so another one refuses them.
#[cfg(feature = "external-gc")]
#[test]
fn another_collector_refuses_native_objects() {
    std::thread::spawn(|| {
        crate::gc::install_test_host();
        assert_eq!(handle(0, A), crate::value::TAG_NULL);
        let caught = crate::exception::catch_js_throw(|| handle(0x1000, A));
        assert!(caught.is_err());
        assert_eq!(table_len(), 0);
    })
    .join()
    .expect("the thread ends");
}
