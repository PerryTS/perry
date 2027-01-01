//! A runtime handle and a shadow slot are roots of the page heap: each keeps a cell that nothing
//! else names. `PHEAP_SABOTAGE=nohandles` turns the first test red, `noshadow` the second.
use super::super::*;
use super::support::*;

const HIDE: usize = 0x5a5a_5a5a_5a5a;

#[inline(never)]
fn fresh_object() -> u64 {
    crate::value::POINTER_TAG | crate::object::js_object_alloc(0, 0) as u64
}

#[inline(never)]
fn hidden_addr(bits: u64) -> usize {
    (bits & crate::value::POINTER_MASK) as usize ^ HIDE
}

fn full_collection() {
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Manual));
}

#[test]
fn a_runtime_handle_is_the_only_root_of_its_cell() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _no_stack = ConservativeScanDisabledGuard::new();
    register_runtime_handle_root_scanner_for_tests();
    let scope = RuntimeHandleScope::new();
    let handle = scope.root_nanbox_f64(f64::from_bits(fresh_object()));
    let hidden = hidden_addr(handle.get_nanbox_f64().to_bits());
    assert!(
        matches!(
            crate::gc::cell_generation(hidden ^ HIDE),
            Some(crate::pheap::Gen::New)
        ),
        "premise: the cell is new before the collection"
    );
    let _ = gc_collect_minor();
    assert!(
        crate::gc::collection_reached(hidden ^ HIDE),
        "the young collection did not reach a cell only a runtime handle names"
    );
    full_collection();
    assert!(
        crate::gc::collection_reached(hidden ^ HIDE),
        "the full collection freed a cell only a runtime handle names"
    );
    assert_eq!(hidden_addr(handle.get_nanbox_f64().to_bits()), hidden);
}

#[test]
fn a_shadow_slot_is_the_only_root_of_its_cell() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _no_stack = ConservativeScanDisabledGuard::new();
    js_shadow_slot_set(0, fresh_object());
    let hidden = hidden_addr(js_shadow_slot_get(0));
    assert!(
        matches!(
            crate::gc::cell_generation(hidden ^ HIDE),
            Some(crate::pheap::Gen::New)
        ),
        "premise: the cell is new before the collection"
    );
    let _ = gc_collect_minor();
    assert!(
        crate::gc::collection_reached(hidden ^ HIDE),
        "the young collection did not reach a cell only a shadow slot names"
    );
    full_collection();
    assert!(
        crate::gc::collection_reached(hidden ^ HIDE),
        "the full collection freed a cell only a shadow slot names"
    );
    assert_eq!(hidden_addr(js_shadow_slot_get(0)), hidden);
}
