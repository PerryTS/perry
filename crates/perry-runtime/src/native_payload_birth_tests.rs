use crate::gc::{self, RuntimeHandleScope};
use crate::native_payload::{self, NativePayloadFamily, PayloadPrototype};
use crate::object::ObjectHeader;
use std::cell::Cell;

fn no_methods(_: &mut PayloadPrototype) {}

static FAMILY: NativePayloadFamily = NativePayloadFamily {
    class_id: crate::native_class_ids::SQLITE_LIMITS,
    links_owner: false,
    name: "PayloadOnlyBirth",
    constructor_export: None,
    constructor_length: 0,
    install_prototype: no_methods,
};

crate::birth_memo!(static SITE);
crate::birth_memo!(static STATE_SITE);

fn shape(value: f64) -> u32 {
    let obj = crate::JSValue::from_bits(value.to_bits()).as_pointer::<ObjectHeader>();
    unsafe { crate::object::shapes::object_shape_stamp(obj) }.0
}

fn payload(value: f64) -> u32 {
    *unsafe { native_payload::payload_mut::<u32>(value, &FAMILY) }.unwrap()
}

#[test]
fn a_payload_only_birth_replays_its_recorded_shape_and_refuses_another_layout() {
    let _triggers = gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc::register_runtime_handle_root_scanner_for_tests();
    let _ = crate::object::js_get_global_this();
    let scope = RuntimeHandleScope::new();

    let first = scope.root_nanbox_f64(native_payload::alloc_memo(&FAMILY, 1u32, 0, &SITE));
    let recorded = SITE.with(Cell::get);
    assert_eq!(
        recorded as u32, 0,
        "a payload-only birth records no JS state"
    );
    let first_shape = shape(first.get_nanbox_f64());
    assert_eq!((recorded >> 32) as u32, first_shape);

    let replayed = native_payload::alloc_memo(&FAMILY, 2u32, 0, &SITE);
    let replayed = scope.root_nanbox_f64(replayed);
    assert_eq!(shape(replayed.get_nanbox_f64()), first_shape);
    assert_eq!(payload(replayed.get_nanbox_f64()), 2);
    assert_eq!(SITE.with(Cell::get), recorded);
    let plain = scope.root_nanbox_f64(native_payload::alloc(&FAMILY, 3u32, 0, &[]));
    assert_eq!(shape(plain.get_nanbox_f64()), first_shape);

    // Payload plus JS state is a two-slot instance: that record must not replay here.
    let state: &[(&[u8], f64)] = &[(b"state", 1.0)];
    native_payload::alloc_with_state(&FAMILY, 4u32, 0, &[], state, &[], &STATE_SITE);
    let other = STATE_SITE.with(Cell::get) >> 32 << 32;
    assert_ne!(other, recorded);
    SITE.with(|memo| memo.set(other));
    let rebuilt = scope.root_nanbox_f64(native_payload::alloc_memo(&FAMILY, 5u32, 0, &SITE));
    assert_eq!(shape(rebuilt.get_nanbox_f64()), first_shape);
    assert_eq!(payload(rebuilt.get_nanbox_f64()), 5);
    assert_eq!(SITE.with(Cell::get), recorded);
}
