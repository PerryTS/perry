//! #12531: the function property bag is the only owner of a default prototype.
use super::super::*;
use super::support::*;

extern "C" fn body(_: *const crate::closure::ClosureHeader, _: crate::closure::JsThis) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn function() -> f64 {
    crate::value::js_nanbox_pointer(
        crate::closure::js_closure_alloc(crate::fn_info!(body, 0), 0) as i64,
    )
}

fn prototype(func: f64) -> f64 {
    crate::object::js_function_prototype_value_for_read(func)
}

#[test]
fn default_prototype_is_not_a_class_side_table_root() {
    let _guard = GcTestIsolationGuard::with_realm_bootstrapped();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::object::test_clear_class_side_table_roots();
    let func = function();
    let proto = prototype(func);
    let addr = (proto.to_bits() & POINTER_MASK) as usize;
    assert_ne!(addr, 0, "premise: a default prototype was materialized");
    gc_register_mutable_root_scanner(crate::object::scan_class_side_table_roots_mut);
    full_collection_precise();
    assert_eq!(
        cell_generation(addr),
        None,
        "a function prototype must not be a class registry root: with the function \
         unrooted the full frees it"
    );
}

#[test]
fn live_function_alone_keeps_prototype_and_constructor_through_copying_and_full_gc() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
    let func = function();
    js_shadow_slot_set(0, func.to_bits());
    let proto = prototype(func);
    let closure = (func.to_bits() & POINTER_MASK) as *const crate::closure::ClosureHeader;
    let bag = unsafe { (*closure).props };
    assert!(!bag.is_null());
    let twin = young_leaf();
    let _ = gc_collect_minor();
    assert_eq!(
        cell_generation(twin),
        None,
        "the same collection frees an unrooted twin"
    );
    let moved_func = f64::from_bits(js_shadow_slot_get(0));
    assert!(
        crate::gc::kept_in_place(moved_func.to_bits(), func.to_bits()),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let moved_closure =
        (moved_func.to_bits() & POINTER_MASK) as *const crate::closure::ClosureHeader;
    assert!(
        crate::gc::kept_in_place(unsafe { (*moved_closure).props }, bag),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let moved_proto = prototype(moved_func);
    assert_ne!(moved_proto.to_bits(), crate::value::TAG_UNDEFINED);
    assert!(
        crate::gc::kept_in_place(moved_proto.to_bits(), proto.to_bits()),
        "page heap: the live function keeps its prototype cell"
    );
    // The prototype may be born old; identity is the refreshed slot, not a raw address.
    let key = crate::string::js_string_from_bytes(b"constructor".as_ptr(), 11);
    let ctor = crate::object::js_object_get_field_by_name(
        (moved_proto.to_bits() & POINTER_MASK) as *const crate::object::ObjectHeader,
        key,
    );
    assert_eq!(ctor.bits(), moved_func.to_bits());
    let _ =
        gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
    let live = f64::from_bits(js_shadow_slot_get(0));
    assert_eq!(prototype(live).to_bits(), moved_proto.to_bits());
    assert_ne!(proto.to_bits(), crate::value::TAG_UNDEFINED);
}
