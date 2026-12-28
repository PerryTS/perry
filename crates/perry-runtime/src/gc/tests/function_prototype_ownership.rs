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
    clear_marks();
    clear_mark_seeds();
    let valid = build_valid_pointer_set();
    crate::object::scan_class_side_table_roots_mut(&mut RuntimeRootVisitor::for_mark(&valid));
    unsafe {
        assert_eq!(
            crate::gc::mark_state::flags(header_from_user_ptr(addr as *const u8)) & GC_FLAG_MARKED,
            0,
            "a function prototype must not be a class registry root"
        );
    }
}
