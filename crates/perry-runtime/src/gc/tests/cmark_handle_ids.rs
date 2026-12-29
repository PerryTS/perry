//! Handle ids inside a full marking cycle (`pheap::cmark`).
//!
//! An id is a number; its provider releases the record when a full trace met
//! no word that names it. The trace that ends a cycle by the marker's row does
//! not read the old cells the marker has, so it must be told the ids the
//! marker and the starting collection met. With the sabotage word `noids` the
//! provider sees nothing and would release a record the program still holds.
use super::super::*;
use super::support::*;
use crate::pheap::cmark;
use std::cell::{Cell, RefCell};
use std::ffi::c_void;

/// Shadow slots: the old object that ends up with the id, and another place.
const KEEP: u32 = 0;
const OTHER: u32 = 1;
const ID: u64 = 7;
const BOXED: u64 = crate::value::HANDLE_TAG | ID;
const UNDEFINED: u64 = crate::value::TAG_UNDEFINED;

thread_local! {
    static SEEN: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    static ARMED: Cell<bool> = const { Cell::new(false) };
}
extern "C" fn phase(phase: u32) -> bool {
    if phase == 0 {
        SEEN.with(|seen| seen.borrow_mut().clear());
    }
    ARMED.with(Cell::get)
}
extern "C" fn observe(
    bits: u64,
    _mark: extern "C" fn(u64, *mut c_void),
    _ctx: *mut c_void,
) -> bool {
    SEEN.with(|seen| seen.borrow_mut().push(bits & POINTER_MASK));
    true
}

fn old_bits() -> u64 {
    ptr_bits(unsafe { alloc_old_test_object(1).0 } as usize)
}
fn store(slot: u32, word: u64) {
    let owner = (js_shadow_slot_get(slot) & POINTER_MASK) as *mut crate::ObjectHeader;
    crate::object::js_object_set_field(owner, 0, crate::JSValue::from_bits(word));
}

/// One cycle: `before` runs before its start, `open` right after it, `drained` once the marker has
/// scanned everything. Did the provider see the id in the trace that ended it?
fn seen(sab: u16, before: &dyn Fn(), open: &dyn Fn(), drained: &dyn Fn()) -> bool {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    perry_ffi_gc_register_pool_handle_trace(phase, observe);
    ARMED.with(|armed| armed.set(true));
    js_shadow_slot_set(KEEP, old_bits());
    before();
    cmark::configure(true, 0, sab);
    cmark::end_by_row_in_tests();
    assert!(cmark::request_start());
    let _ = gc_collect_minor();
    assert!(cmark::phase() == cmark::Phase::Marking, "the cycle started");
    open();
    cmark::run_to_end(0);
    drained();
    assert!(cmark::ends_by_row());
    let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
        kind: GcTriggerKind::Direct,
        steps_before: Some(GcStepSnapshot::current()),
    });
    pheap_cycle::finish_pending_sweep();
    cmark::configure(false, 0, 0);
    ARMED.with(|armed| armed.set(false));
    SEEN.with(|seen| seen.borrow().contains(&ID))
}
fn check(before: &dyn Fn(), open: &dyn Fn(), drained: &dyn Fn()) {
    assert!(
        seen(0, before, open, drained),
        "the provider missed a held id"
    );
    assert!(
        !seen(cmark::SAB_NOIDS, before, open, drained),
        "noids: the fixture does not depend on the marker's ids"
    );
}

#[test]
fn an_id_in_an_old_object_reaches_its_provider() {
    check(&|| store(KEEP, BOXED), &|| {}, &|| {});
}

#[test]
fn an_id_dropped_from_an_old_slot_reaches_its_provider() {
    check(
        &|| {
            js_shadow_slot_set(OTHER, old_bits());
            store(OTHER, BOXED);
        },
        // Before the marker reads the slot: only the log has the word.
        &|| store(OTHER, UNDEFINED),
        &|| store(KEEP, BOXED),
    );
}

#[test]
fn an_id_only_a_root_names_at_the_start_reaches_its_provider() {
    check(
        &|| js_shadow_slot_set(OTHER, BOXED),
        &|| js_shadow_slot_set(OTHER, UNDEFINED),
        &|| store(KEEP, BOXED),
    );
}

#[test]
fn an_id_in_a_young_object_at_the_start_reaches_its_provider() {
    check(
        &|| {
            let young = crate::object::js_object_alloc(0, 1);
            crate::object::js_object_set_field(young, 0, crate::JSValue::from_bits(BOXED));
            js_shadow_slot_set(OTHER, ptr_bits(young as usize));
        },
        &|| js_shadow_slot_set(OTHER, UNDEFINED),
        &|| store(KEEP, BOXED),
    );
}

#[test]
fn an_id_nobody_names_is_not_offered() {
    assert!(!seen(0, &|| {}, &|| {}, &|| {}));
}
