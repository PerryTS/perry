//! Memory objects and links belong to the context's collecting bag.
use super::super::*;
use super::support::*;
#[test]
fn wasm_memory_binding_follows_moving_wrapper_and_is_collectible() {
    check();
}
fn check() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    crate::weakref::test_support::clear_weak_holders();
    let owner = crate::object::js_object_alloc(0, 0);
    let target = unsafe { alloc_old_test_object(0).0 };
    let target_value = f64::from_bits(ptr_bits(target as usize));
    let context = crate::wasm_instance_state::new(f64::from_bits(crate::value::TAG_UNDEFINED));
    crate::wasm_instance_state::attach(f64::from_bits(ptr_bits(owner as usize)), context);
    // Index 1 first: an export can reach a later memory before an earlier one.
    crate::wasm_instance_state::set_memory(context, 1, target_value);
    // A chain of links, with a cycle back to the owner's context.
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let table = crate::wasm_instance_state::new(undefined);
    let other = crate::wasm_instance_state::new(undefined);
    crate::wasm_instance_state::link(context, table);
    crate::wasm_instance_state::link(other, table);
    crate::wasm_instance_state::link(other, context);
    crate::wasm_instance_state::link(table, undefined);
    let weak = crate::weakref::js_weakref_new(target_value);
    js_shadow_slot_set(0, ptr_bits(owner as usize));
    js_shadow_slot_set(1, ptr_bits(weak as usize));
    let _ = gc_collect_minor();
    let moved = f64::from_bits(js_shadow_slot_get(0));
    assert!(
        crate::gc::kept_in_place(js_shadow_slot_get(0) & POINTER_MASK, owner as u64),
        "page heap: the child of the owner must be the same cell after the collection, and a collection must have reached it"
    );
    let context = crate::wasm_instance_state::from_owner(moved);
    let reached = crate::wasm_instance_state::reachable(vec![context, context]);
    assert_eq!(reached.len(), 3);
    for start in &reached {
        assert_eq!(crate::wasm_instance_state::reachable(vec![*start]).len(), 3);
    }
    assert_eq!(crate::wasm_instance_state::memory_count(context), 2);
    assert!(crate::wasm_instance_state::memory(context, 0).is_none());
    assert_eq!(
        crate::wasm_instance_state::memory(context, 1).map(f64::to_bits),
        Some(target_value.to_bits())
    );
    js_gc_collect();
    assert_eq!(
        crate::weakref::js_weakref_deref(f64::from_bits(js_shadow_slot_get(1))).to_bits(),
        target_value.to_bits(),
        "only the context bag retains this weak target"
    );
    let fresh = crate::wasm_instance_state::new(f64::from_bits(crate::value::TAG_UNDEFINED));
    assert!(crate::wasm_instance_state::memory(fresh, 0).is_none());
    js_shadow_slot_set(0, 0);
    js_gc_collect();
    assert_eq!(
        crate::weakref::js_weakref_deref(f64::from_bits(js_shadow_slot_get(1))).to_bits(),
        crate::value::TAG_UNDEFINED
    );
}
