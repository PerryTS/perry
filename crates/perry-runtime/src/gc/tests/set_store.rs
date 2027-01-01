//! Set storage follows ordinary heap edges, including moving owners and death.
use super::super::*;
use super::support::*;

#[test]
fn set_owned_store_retains_values_after_moving_owner() {
    owned_edge();
}

fn owned_edge() {
    let _guard = CopyingNurseryTestGuard::new(3);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    crate::weakref::test_support::clear_weak_holders();
    let set = crate::set::js_set_alloc(4);
    let value = unsafe { alloc_old_test_object(0).0 };
    crate::set::js_set_add(set, f64::from_bits(ptr_bits(value as usize)));
    let weak = crate::weakref::js_weakref_new(f64::from_bits(ptr_bits(value as usize)));
    js_shadow_slot_set(0, ptr_bits(set as usize));
    js_shadow_slot_set(1, ptr_bits(weak as usize));
    let store = unsafe { crate::set::test_set_store_word(set) };
    assert!(
        crate::arena::pointer_in_nursery(store),
        "stores are born young"
    );
    assert!(gc_type_is_movable(GC_TYPE_SET_STORE));
    let _ = gc_collect_minor();
    let moved = (js_shadow_slot_get(0) & POINTER_MASK) as *mut crate::set::SetHeader;
    assert!(
        crate::gc::kept_in_place(moved, set),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(unsafe { crate::set::test_set_store_word(moved) }, store),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::set::is_registered_set(moved as usize));
    js_gc_collect();
    let retained = crate::weakref::js_weakref_deref(f64::from_bits(js_shadow_slot_get(1)));
    assert_ne!(
        retained.to_bits(),
        crate::value::TAG_UNDEFINED,
        "only Set-to-store-to-value edges retain this weak target"
    );
    let moved = (js_shadow_slot_get(0) & POINTER_MASK) as *mut crate::set::SetHeader;
    assert_eq!(crate::set::js_set_has(moved, retained), 1);
    let fresh = crate::set::js_set_alloc(4);
    assert_eq!(crate::set::js_set_has(fresh, retained), 0);
    js_shadow_slot_set(0, 0);
    js_gc_collect();
    assert_eq!(
        crate::weakref::js_weakref_deref(f64::from_bits(js_shadow_slot_get(1))).to_bits(),
        crate::value::TAG_UNDEFINED,
        "no registry retains a dead Set"
    );
}

/// An element that leaves the extent of an old store leaves no reference in the
/// slot it had: the room past `used` names no cell.
fn dropped_slots_hold_no_reference(drop: fn(*mut crate::set::SetHeader, &[f64])) {
    const N: usize = 24;
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    js_shadow_slot_set(0, ptr_bits(crate::set::js_set_alloc(64) as usize));
    for _ in 0..8 {
        let _ = gc_collect_minor();
    }
    let set = (js_shadow_slot_get(0) & POINTER_MASK) as *mut crate::set::SetHeader;
    let store = unsafe { crate::set::test_set_store_word(set) };
    assert!(
        crate::pheap::is_old((store - GC_HEADER_SIZE) as *mut u8),
        "the store must be old"
    );
    let values: Vec<f64> = (0..N)
        .map(|_| f64::from_bits(string_bits(young_leaf())))
        .collect();
    for &value in &values {
        crate::set::js_set_add(set, value);
    }
    let (elements, _) = crate::set::test_set_side_allocation(set as usize).unwrap();
    drop(set, &values);
    let extent = unsafe { (*set).used } as usize;
    assert!(extent < N, "the extent must shrink");
    for i in extent..N {
        assert_eq!(
            unsafe { *((elements + i * 8) as *const u64) },
            crate::value::TAG_UNDEFINED,
            "a dropped slot must name no cell"
        );
    }
    js_gc_collect();
    let _ = gc_collect_minor();
    assert_eq!(unsafe { (*set).size } as usize, extent);
}

#[test]
fn clear_leaves_no_reference_past_the_extent() {
    dropped_slots_hold_no_reference(|set, _| crate::set::js_set_clear(set));
}

#[test]
fn compaction_leaves_no_reference_past_the_extent() {
    dropped_slots_hold_no_reference(|set, values| {
        for &value in &values[..20] {
            assert_eq!(crate::set::js_set_delete(set, value), 1);
        }
        unsafe { crate::set::compact_if_holey_set(set) };
    });
}
