//! Object-literal `super[key]` roots its lexical home and original receiver
//! across a key coercion that can run user code and move the nursery.

use super::support::*;
use crate::gc::{GcTriggerKind, gc_register_mutable_root_scanner};
use std::sync::atomic::{AtomicUsize, Ordering};

per_test_global! {
    static SUPER_GET_COPIED_OBJECTS: AtomicUsize = AtomicUsize::new(0);
}

extern "C" fn moving_key_to_string(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _hint: f64,
) -> f64 {
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    SUPER_GET_COPIED_OBJECTS.fetch_add(trace.copying_nursery.copied_objects, Ordering::Relaxed);
    f64::from_bits(crate::value::JSValue::short_string_unchecked(b"value").bits())
}

extern "C" fn getter_reads_receiver_tag(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let receiver = crate::value::JSValue::from_bits(this.as_f64().to_bits())
        .as_pointer::<crate::object::ObjectHeader>();
    let tag = crate::string::canonical_key(b"tag");
    f64::from_bits(crate::object::js_object_get_field_by_name(receiver, tag).bits())
}

fn object_value() -> f64 {
    crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64)
}

fn address(value: f64) -> usize {
    (value.to_bits() & crate::value::POINTER_MASK) as usize
}
