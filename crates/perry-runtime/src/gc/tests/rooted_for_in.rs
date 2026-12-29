//! Enumeration retains its output and receiver across Proxy callbacks (#4644).

use super::super::*;
use super::support::*;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};

thread_local! {
    static COPIED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

extern "C" fn moving_own_keys(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    // One per collection that ran inside the callback (nothing is copied on the page heap).
    let _ = trace;
    COPIED.with(|count| count.set(count.get() + 1));
    crate::object::js_object_get_own_property_names(target.get_nanbox_f64())
}

fn object(scope: &RuntimeHandleScope) -> RuntimeHandle<'_> {
    scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0))
}

fn boxed(handle: RuntimeHandle<'_>) -> f64 {
    handle.with_const_ptr(|ptr: *const crate::object::ObjectHeader| {
        f64::from_bits(ptr_bits(ptr as usize))
    })
}

fn set(handle: RuntimeHandle<'_>, name: &str, value: f64) {
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    handle.with_mut_ptr(|ptr| crate::object::js_object_set_field_by_name(ptr, key, value));
}

fn run(inherited_proxy: bool, descriptor_trap: bool) {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc_register_mutable_root_scanner_with_source(
        scan_runtime_handle_roots_mut,
        MutableRootScannerSource::RuntimeHandles,
    );
    COPIED.with(|count| count.set(0));
    // This fixture constructs cached descriptor/JSON shapes across moving
    // collections. The isolation guard removes production's root registry;
    // restore the cache root and its weak metadata rewrites explicitly.
    // Long-lived canonical arrays used to conceal the missing registrations.
    gc_register_mutable_root_scanner(crate::object::scan_shape_cache_roots_mut);
    // The shape table's descriptors name those same young lists; its weak
    // rewrite must run too, or a descriptor keeps a moved list's old address.
    gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
    let scope = RuntimeHandleScope::new();
    let target = object(&scope);
    crate::object::js_object_set_prototype_of(
        boxed(target.dup()),
        f64::from_bits(crate::value::TAG_NULL),
    );
    for index in 0..14 {
        set(target.dup(), &format!("property_{index}"), index as f64);
    }
    let handler = object(&scope);
    let (name, function) = if descriptor_trap {
        (
            "getOwnPropertyDescriptor",
            crate::fn_info!(moving_descriptor, 2),
        )
    } else {
        ("ownKeys", crate::fn_info!(moving_own_keys, 1))
    };
    let callback = crate::closure::js_closure_alloc(function, 0);
    set(
        handler.dup(),
        name,
        f64::from_bits(ptr_bits(callback as usize)),
    );
    let proxy = scope.root_nanbox_f64(crate::proxy_hooks::proxy_new(
        boxed(target.dup()),
        boxed(handler),
    ));
    let receiver = object(&scope);
    if inherited_proxy {
        // These entries grow the result before reaching the Proxy prototype.
        for index in 0..10 {
            set(receiver.dup(), &format!("local_{index}"), index as f64);
        }
        crate::object::js_object_set_prototype_of(boxed(receiver.dup()), proxy.get_nanbox_f64());
    }
    let target_before = boxed(target.dup()).to_bits();
    let receiver_before = boxed(receiver.dup()).to_bits();
    let result = crate::object::js_for_in_keys_value(if inherited_proxy {
        boxed(receiver.dup())
    } else {
        proxy.get_nanbox_f64()
    });
    let result = scope.root_raw_const_ptr(result);
    assert!(
        COPIED.with(|count| count.get()) > 0,
        "the callback must collect inside the call"
    );
    assert!(
        crate::gc::kept_in_place(boxed(target).to_bits(), target_before),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(boxed(receiver).to_bits(), receiver_before),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let local_count = if inherited_proxy { 10 } else { 0 };
    assert_eq!(
        result.with_const_ptr(|array| crate::array::js_array_length(array)),
        local_count + 14
    );
    for index in 0..local_count + 14 {
        let expected = if index < local_count {
            format!("local_{index}")
        } else {
            format!("property_{}", index - local_count)
        };
        let value = result.with_const_ptr(|ptr| crate::array::js_array_get(ptr, index));
        unsafe {
            assert_string_bytes(
                (value.bits() & POINTER_MASK) as *const crate::StringHeader,
                expected.as_bytes(),
            );
        }
    }
}

#[test]
fn for_in_result_survives_own_keys_collection() {
    run(false, false);
}

#[test]
fn for_in_grown_result_and_receiver_survive_prototype_collection() {
    run(true, false);
}

extern "C" fn moving_descriptor(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
    key: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = scope.root_nanbox_f64(key);
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    // One per collection that ran inside the callback (nothing is copied on the page heap).
    let _ = trace;
    COPIED.with(|count| count.set(count.get() + 1));
    crate::object::js_object_get_own_property_descriptor(
        target.get_nanbox_f64(),
        key.get_nanbox_f64(),
    )
}

#[test]
fn descriptor_trap_collection_preserves_for_in_target_and_keys() {
    run(false, true);
}

extern "C" fn moving_value(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    // One per collection that ran inside the callback (nothing is copied on the page heap).
    let _ = trace;
    COPIED.with(|count| count.set(count.get() + 1));
    23.0
}

extern "C" fn descriptor_with_moving_field(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _target: f64,
    _key: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let result = object(&scope);
    for name in ["enumerable", "configurable", "writable"] {
        set(result.dup(), name, f64::from_bits(crate::value::TAG_TRUE));
    }
    let getter = crate::closure::js_closure_alloc(crate::fn_info!(moving_value, 0), 0);
    let descriptor = object(&scope);
    set(
        descriptor.dup(),
        "get",
        f64::from_bits(ptr_bits(getter as usize)),
    );
    let key = crate::string::js_string_from_bytes(b"value".as_ptr(), 5);
    crate::object::js_object_define_property(
        boxed(result.dup()),
        f64::from_bits(string_bits(key as usize)),
        boxed(descriptor),
    );
    boxed(result)
}

#[test]
fn descriptor_completion_reloads_after_field_getter_collection() {
    let restored_collections_before = crate::gc::collections_run();
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc_register_mutable_root_scanner_with_source(
        scan_runtime_handle_roots_mut,
        MutableRootScannerSource::RuntimeHandles,
    );
    COPIED.with(|count| count.set(0));
    // As in `run`: the isolation guard removes production's root registry,
    // and the descriptor object's keys are young canonical lists that the
    // getter's collection moves. Without the object-model rewrites the shape
    // table keeps naming their old addresses.
    gc_register_mutable_root_scanner(crate::object::scan_object_cache_roots_mut);
    gc_register_mutable_root_scanner(crate::object::scan_shape_cache_roots_mut);
    gc_register_mutable_root_scanner(crate::object::scan_transition_cache_roots_mut);
    gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
    let scope = RuntimeHandleScope::new();
    let target = object(&scope);
    set(target.dup(), "property_name", 7.0);
    let handler = object(&scope);
    let callback =
        crate::closure::js_closure_alloc(crate::fn_info!(descriptor_with_moving_field, 2), 0);
    set(
        handler.dup(),
        "getOwnPropertyDescriptor",
        f64::from_bits(ptr_bits(callback as usize)),
    );
    let proxy = scope.root_nanbox_f64(crate::proxy_hooks::proxy_new(
        boxed(target.dup()),
        boxed(handler),
    ));
    let key = crate::string::js_string_from_bytes(b"property_name".as_ptr(), 13);
    let before = boxed(target.dup()).to_bits();
    let result = crate::proxy::js_reflect_get_own_property_descriptor(
        proxy.get_nanbox_f64(),
        f64::from_bits(string_bits(key as usize)),
    );
    let result = scope.root_nanbox_f64(result);
    assert!(
        crate::gc::collections_run() > restored_collections_before,
        "page heap: the user code inside the call must run a collection"
    );
    assert!(
        crate::gc::kept_in_place(boxed(target).to_bits(), before),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    for (name, expected) in [
        ("value", 23.0),
        ("writable", f64::from_bits(crate::value::TAG_TRUE)),
        ("enumerable", f64::from_bits(crate::value::TAG_TRUE)),
        ("configurable", f64::from_bits(crate::value::TAG_TRUE)),
    ] {
        let value = unsafe {
            crate::value::js_get_property(
                result.get_nanbox_f64(),
                name.as_ptr() as i64,
                name.len() as i64,
            )
        };
        assert_eq!(
            value.to_bits(),
            expected.to_bits(),
            "descriptor field {name}"
        );
    }
}
