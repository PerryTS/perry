//! A Set's scalar cursor history follows the Set, without a GC table.
use super::super::*;
use super::support::*;

#[test]
fn set_compaction_history_survives_owner_evacuation() {
    check_objtables_set_cursor();
}

fn check_objtables_set_cursor() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _scan = ConservativeScanDisabledGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _force = ForcedEvacuationTestGuard::on();
    let set = crate::set::js_set_alloc(16);
    for i in 0..8 {
        crate::set::js_set_add(set, i as f64);
    }
    let epoch = crate::set::set_compaction_epoch(set);
    crate::set::js_set_clear(set);
    crate::set::js_set_add(set, 9.0);
    crate::set::js_set_add(set, 10.0);
    js_shadow_slot_set(0, crate::value::JSValue::pointer(set.cast()).bits());
    let cycles = copying_minor_cycles();
    gc_collect_minor();
    assert!(copying_minor_cycles() > cycles);
    let moved = (js_shadow_slot_get(0) & crate::value::POINTER_MASK) as *mut crate::set::SetHeader;
    assert_ne!(moved, set);
    assert_eq!(
        unsafe { crate::set::set_cursor_next_raw(moved, 5, epoch) },
        Some(0)
    );
    // Negative control: lose the invariant and the resumed cursor skips all values.
    unsafe {
        crate::set::test_remove_compaction_history(moved);
    }
    assert_eq!(
        unsafe { crate::set::set_cursor_next_raw(moved, 5, epoch) },
        None
    );
    js_shadow_slot_set(0, 0);
}
