//! Temporal owns its expando bag through a traced metadata edge.
use super::*;

#[cfg(feature = "temporal")]
#[test]
fn temporal_expando_bag_moves_with_its_native_owner() {
    check_objtables_temporal();
}

#[cfg(feature = "temporal")]
fn check_objtables_temporal() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _scan = ConservativeScanDisabledGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _force = ForcedEvacuationTestGuard::on();
    let date =
        temporal_rs::PlainDate::try_new(2026, 10, 11, temporal_rs::Calendar::default()).unwrap();
    let owner =
        crate::temporal::alloc_temporal_cell(crate::temporal::TemporalValue::PlainDate(date));
    let addr = (owner.to_bits() & POINTER_MASK) as usize;
    let text = crate::string::js_string_from_bytes(b"temporal-child".as_ptr(), 14);
    crate::object::exotic_expando::test_define_exotic_property(
        addr,
        "tag",
        crate::value::JSValue::string_ptr(text).bits(),
    );
    js_shadow_slot_set(0, owner.to_bits());
    let cycles = crate::gc::collections_run();
    gc_collect_minor();
    assert!(crate::gc::collections_run() > cycles);
    let moved = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert!(
        crate::gc::kept_in_place(addr, moved),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::temporal::is_temporal_cell_addr(moved));
    let bag = unsafe { crate::object::cell_expando_get(moved).unwrap() };
    let key = crate::string::js_string_from_bytes(b"tag".as_ptr(), 3);
    let child = crate::object::js_object_get_field_by_name(bag, key);
    let string = crate::value::js_get_string_pointer_unified(f64::from_bits(child.bits()))
        as *const crate::string::StringHeader;
    assert!(
        crate::gc::kept_in_place(string, text.cast_const()),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(
        unsafe {
            std::slice::from_raw_parts(
                crate::string::string_data(string),
                (*string).byte_len as usize,
            )
        },
        b"temporal-child"
    );
    // Negative control: severing the owner edge removes its property storage.
    unsafe {
        (*(moved as *mut crate::temporal::TemporalCell)).meta = std::ptr::null_mut();
    }
    assert!(unsafe { crate::object::cell_expando_get(moved).is_none() });
    js_shadow_slot_set(0, 0);
}
