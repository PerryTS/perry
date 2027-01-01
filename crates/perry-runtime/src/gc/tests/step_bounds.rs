//! Records of a `FinalizationRegistry` across the steps of a full.
//!
//! The registry is one weak holder however many records it owns, so weak processing
//! walks the records with a cursor and may stop between two of them. Every collection
//! of the page heap runs its steps back to back, so no program runs between two of
//! them today; the cursor still belongs to the one full there is, and these tests run
//! it with small budgets and change the records between two steps.

use super::super::*;
use super::support::*;

extern "C" fn finreg_step_bounds_callback(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _held: f64,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Root a FinalizationRegistry in shadow slot 0 and give it `records`
/// registrations. Targets are deliberately unrooted: a registry whose records
/// all resolve is the cheap case, and the expensive one is what needs bounding.
fn rooted_registry_with_records(records: usize) {
    let cb = crate::closure::js_closure_alloc(crate::fn_info!(finreg_step_bounds_callback, 1), 0);
    let reg = crate::weakref::js_finreg_new(f64::from_bits(ptr_bits(cb as usize)));
    js_shadow_slot_set(0, ptr_bits(reg as usize));
    for _ in 0..records {
        add_one_registration();
    }
}

/// Register one more record against the slot-0 registry. Used both to build the
/// fixture and, mid-cycle, as the *mutator* restructuring the entries array
/// under a live record cursor.
fn add_one_registration() {
    let target = crate::object::js_object_alloc(0, 0);
    let reg_v = f64::from_bits(js_shadow_slot_get(0));
    let _ = crate::weakref::js_finreg_register(
        reg_v,
        f64::from_bits(ptr_bits(target as usize)),
        f64::from_bits(crate::value::TAG_TRUE),
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
}

/// A full in steps of `budget` units, `between` after each.
fn full_in_steps(budget: usize, mut between: impl FnMut()) {
    let mut state = GcCycleState::new_full(GcTriggerSnapshot::capture(GcTriggerKind::Manual));
    state.set_progress_kind(GcProgressKind::NormalIncremental);
    for _ in 0..200_000 {
        if state.step(GcWorkBudget::bounded(budget)).completed {
            let _ = state.take_outcome();
            return;
        }
        between();
    }
    panic!("the full did not end");
}

/// The correctness half. The mutator restructures the entries array between two
/// slices; the cursor must notice and restart rather than resume against
/// indices that now denote different records.
///
/// `js_finreg_register` changes the array's length (and usually its identity
/// word), which is exactly the signal the cursor validates against.
#[test]
fn mutating_the_entries_array_between_slices_restarts_the_cursor() {
    const RECORDS: usize = 32;
    let _guard = CopyingNurseryTestGuard::new(2);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::weakref::test_support::clear_weak_holders();
    // Process-wide counters: what this test adds to them.
    let scanned = instruments::weak_records_scanned();
    let restarts = instruments::weak_registry_restarts();

    rooted_registry_with_records(RECORDS);

    // Mutate once, as soon as the first record slice has been charged.
    let mut mutated = false;
    full_in_steps(1, || {
        if !mutated && instruments::weak_records_scanned() > scanned {
            mutated = true;
            add_one_registration();
        }
    });

    assert!(
        mutated,
        "the fixture never reached a record slice to mutate"
    );
    assert!(
        instruments::weak_registry_restarts() > restarts,
        "restructuring the entries array under a live cursor was not detected — \
         a resumed cursor would silently skip records, leaving weak slots \
         un-tombstoned"
    );
}

/// The hard bound on the restart loop. A mutator that restructures the array in
/// every window would restart the scan forever; past `MAX_REGISTRY_RESTARTS`
/// the registry is finished in one atomic pass and *charged as such*.
#[test]
fn relentless_mutation_falls_back_to_a_bounded_atomic_finish() {
    const RECORDS: usize = 32;
    let _guard = CopyingNurseryTestGuard::new(2);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::weakref::test_support::clear_weak_holders();
    // Process-wide counters: what this test adds to them.
    let scanned = instruments::weak_records_scanned();
    let restarts = instruments::weak_registry_restarts();
    let finishes = instruments::weak_registry_atomic_finishes();

    rooted_registry_with_records(RECORDS);

    // Restructure after EVERY step for as long as weak processing is running.
    full_in_steps(1, || {
        if instruments::weak_records_scanned() > scanned
            && instruments::weak_registry_atomic_finishes() == finishes
        {
            add_one_registration();
        }
    });

    assert!(
        instruments::weak_registry_restarts() > restarts,
        "the adversary never managed to invalidate a cursor"
    );
    assert!(
        instruments::weak_registry_atomic_finishes() > finishes,
        "a registry mutated in every window restarted forever instead of \
         falling back to the bounded atomic finish"
    );
}
