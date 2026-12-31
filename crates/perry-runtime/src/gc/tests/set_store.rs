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
    assert_ne!(moved, set);
    assert_ne!(
        unsafe { crate::set::test_set_store_word(moved) },
        store,
        "the store moves too"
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

/// A minor collection follows every recorded slot of an old store, whatever
/// `used` says, so an element that leaves the extent leaves no reference behind.
fn dropped_slots_hold_no_reference(drop: fn(*mut crate::set::SetHeader, &[f64])) {
    const N: usize = 24;
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    js_shadow_slot_set(0, ptr_bits(crate::set::js_set_alloc(64) as usize));
    let current = || (js_shadow_slot_get(0) & POINTER_MASK) as *mut crate::set::SetHeader;
    for _ in 0..8 {
        let _ = gc_collect_minor();
    }
    let set = current();
    let store = unsafe { crate::set::test_set_store_word(set) };
    assert!(
        !crate::arena::pointer_in_nursery(store),
        "the store must be old"
    );
    let values: Vec<f64> = (0..N)
        .map(|_| f64::from_bits(string_bits(young_leaf())))
        .collect();
    for &value in &values {
        crate::set::js_set_add(set, value);
    }
    let (elements, _) = crate::set::test_set_side_allocation(set as usize).unwrap();
    let slots = || (0..N).map(|i| elements + i * 8);
    assert!(
        slots().all(crate::arena::remembered_slot_is_set),
        "each store of a young string must record its slot"
    );
    drop(set, &values);
    let extent = unsafe { (*set).used } as usize;
    assert!(extent < N, "the extent must shrink");
    for slot in slots().skip(extent) {
        assert_eq!(
            unsafe { *(slot as *const u64) },
            crate::value::TAG_HOLE,
            "a dropped slot must hold the hole"
        );
    }
    js_gc_collect();
    let _ = gc_collect_minor();
    assert_eq!(unsafe { (*current()).size } as usize, extent);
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

/// Growth retires the old store with an extent of 0. While anything keeps it
/// alive its recorded slots are still followed.
#[test]
fn growth_leaves_no_reference_in_the_retired_store() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let set = crate::set::js_set_alloc(4);
    js_shadow_slot_set(0, ptr_bits(set as usize));
    let (retired, capacity) = crate::set::test_set_side_allocation(set as usize).unwrap();
    for _ in 0..=capacity {
        crate::set::js_set_add(set, f64::from_bits(string_bits(young_leaf())));
    }
    let (current, _) = crate::set::test_set_side_allocation(set as usize).unwrap();
    assert_ne!(retired, current, "the store must grow");
    for i in 0..capacity {
        assert_eq!(
            unsafe { *((retired + i * 8) as *const u64) },
            crate::value::TAG_HOLE,
            "a retired slot must hold the hole"
        );
    }
}
