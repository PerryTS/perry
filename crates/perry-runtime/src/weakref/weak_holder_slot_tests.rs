//! A WeakRef and a FinalizationRegistry keep their state in KEY-LESS internal
//! slots (ECMA-262 26.1.3 [[WeakRefTarget]], 26.2.3 [[CleanupCallback]] /
//! [[Cells]]): they own no property, so keys, JSON and ToPrimitive see an
//! ordinary object with no own keys, while deref, register and the GC weak
//! slot still reach the state.

use super::*;
use crate::value::js_nanbox_pointer;

fn text(value: f64) -> String {
    crate::validators::received::read_js_string_pub(value)
}

fn string_value(s: *mut crate::StringHeader) -> f64 {
    crate::value::js_nanbox_string(s as i64)
}

fn key(name: &str) -> *mut crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

unsafe fn own_key_count(obj: *mut ObjectHeader) -> u32 {
    js_array_length(crate::object::js_object_keys(obj))
}

unsafe fn own_names(obj: *mut ObjectHeader) -> String {
    let names = crate::object::js_object_get_own_property_names(js_nanbox_pointer(obj as i64));
    text(string_value(crate::json::js_json_stringify(names, 0)))
}

#[test]
fn weakref_owns_no_property_and_derefs_its_slot() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _ = crate::state::state();
    let scope = crate::gc::RuntimeHandleScope::new();
    unsafe {
        let target = scope.root_nanbox_f64(js_nanbox_pointer(
            crate::object::js_object_alloc(0, 0) as i64
        ));
        let wr = scope.root_raw_mut_ptr(js_weakref_new(target.get_nanbox_f64()));
        let wr_value = || js_nanbox_pointer(wr.get_raw_mut_ptr::<ObjectHeader>() as i64);

        assert_eq!(own_key_count(wr.get_raw_mut_ptr()), 0);
        assert_eq!(own_names(wr.get_raw_mut_ptr()), "[]");
        assert_eq!(
            text(string_value(crate::json::js_json_stringify(wr_value(), 0))),
            "{}"
        );
        assert!(
            js_object_get_field_by_name_value(wr.get_raw_mut_ptr(), "__perry_wr_target")
                .is_undefined()
        );
        assert_eq!(
            js_weakref_deref(wr_value()).to_bits(),
            target.get_nanbox_u64()
        );

        // A program property is the only own key and takes the next slot; the
        // internal slot keeps the target.
        crate::object::js_object_set_field_by_name(wr.get_raw_mut_ptr(), key("extra"), 1.0);
        assert_eq!(own_names(wr.get_raw_mut_ptr()), "[\"extra\"]");
        assert_eq!(
            text(string_value(crate::json::js_json_stringify(wr_value(), 0))),
            "{\"extra\":1}"
        );
        assert_eq!(
            js_weakref_deref(wr_value()).to_bits(),
            target.get_nanbox_u64()
        );
        assert_eq!(
            object_field_bits(wr.get_raw_mut_ptr(), WEAKREF_TARGET_FIELD),
            target.get_nanbox_u64()
        );
    }
}

#[test]
fn finalization_registry_owns_no_property_and_keeps_its_cells() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _ = crate::state::state();
    let scope = crate::gc::RuntimeHandleScope::new();
    unsafe {
        extern "C" fn cleanup(
            _: *const crate::closure::ClosureHeader,
            _: crate::closure::JsThis,
            _: f64,
        ) -> f64 {
            f64::from_bits(TAG_UNDEFINED)
        }
        let closure = crate::closure::js_closure_alloc(crate::fn_info!(cleanup, 1), 0);
        let callback = scope.root_nanbox_f64(js_nanbox_pointer(closure as i64));
        let registry = scope.root_raw_mut_ptr(js_finreg_new(callback.get_nanbox_f64()));
        let registry_value =
            || js_nanbox_pointer(registry.get_raw_mut_ptr::<ObjectHeader>() as i64);
        assert_eq!(own_key_count(registry.get_raw_mut_ptr()), 0);
        assert_eq!(own_names(registry.get_raw_mut_ptr()), "[]");
        assert_eq!(
            text(string_value(crate::json::js_json_stringify(
                registry_value(),
                0
            ))),
            "{}"
        );
        for name in [
            "__perry_fr_callback",
            "__perry_fr_entries",
            "callback",
            "entries",
        ] {
            assert!(
                js_object_get_field_by_name_value(registry.get_raw_mut_ptr(), name).is_undefined()
            );
        }

        let target = scope.root_nanbox_f64(js_nanbox_pointer(
            crate::object::js_object_alloc(0, 0) as i64
        ));
        let token = scope.root_nanbox_f64(js_nanbox_pointer(
            crate::object::js_object_alloc(0, 0) as i64
        ));
        js_finreg_register(
            registry_value(),
            target.get_nanbox_f64(),
            7.0,
            token.get_nanbox_f64(),
        );
        assert_eq!(
            js_array_length(finreg_entries_array(registry.get_raw_mut_ptr())),
            1
        );
        assert_eq!(own_key_count(registry.get_raw_mut_ptr()), 0);
        assert_eq!(
            js_finreg_unregister(registry_value(), token.get_nanbox_f64()).to_bits(),
            TAG_TRUE
        );
        assert_eq!(
            js_array_length(finreg_entries_array(registry.get_raw_mut_ptr())),
            0
        );
        assert_eq!(
            js_finreg_unregister(registry_value(), token.get_nanbox_f64()).to_bits(),
            TAG_FALSE
        );
    }
}

fn js_object_get_field_by_name_value(obj: *mut ObjectHeader, name: &str) -> JSValue {
    crate::object::js_object_get_field_by_name(obj, key(name))
}

#[test]
fn weak_holders_inherit_from_their_realm_prototype() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _ = crate::state::state();
    let scope = crate::gc::RuntimeHandleScope::new();
    extern "C" fn cleanup(
        _: *const crate::closure::ClosureHeader,
        _: crate::closure::JsThis,
        _: f64,
    ) -> f64 {
        f64::from_bits(TAG_UNDEFINED)
    }
    let target = scope.root_nanbox_f64(js_nanbox_pointer(
        crate::object::js_object_alloc(0, 0) as i64
    ));
    let wr = scope.root_nanbox_f64(js_nanbox_pointer(
        js_weakref_new(target.get_nanbox_f64()) as i64
    ));
    let closure = crate::closure::js_closure_alloc(crate::fn_info!(cleanup, 1), 0);
    let callback = scope.root_nanbox_f64(js_nanbox_pointer(closure as i64));
    let fr = scope.root_nanbox_f64(js_nanbox_pointer(
        js_finreg_new(callback.get_nanbox_f64()) as i64
    ));
    for (name, value, class_id) in [
        ("WeakRef", &wr, CLASS_ID_WEAKREF),
        ("FinalizationRegistry", &fr, CLASS_ID_FINALIZATION_REGISTRY),
    ] {
        // `x instanceof WeakRef` by class id: OrdinaryHasInstance on the binding.
        assert_eq!(
            crate::object::js_instanceof(value.get_nanbox_f64(), class_id).to_bits(),
            TAG_TRUE,
            "{name} instanceof"
        );
        // [[Prototype]] is the realm's intrinsic prototype ...
        assert_eq!(
            crate::object::js_object_get_prototype_of(value.get_nanbox_f64()).to_bits(),
            crate::object::builtin_prototype_value(name).to_bits(),
            "{name}"
        );
        // ... so [[Get]] reaches the inherited Object.prototype.toString that
        // [[HasProperty]] reports, and OrdinaryToPrimitive calls it.
        let obj = js_nanbox_get_pointer(value.get_nanbox_f64()) as *mut ObjectHeader;
        let to_string = js_object_get_field_by_name_value(obj, "toString");
        assert!(
            crate::collection_iter::is_callable(f64::from_bits(to_string.bits())),
            "{name}.toString"
        );
        let text = text(string_value(crate::value::js_jsvalue_to_string(
            value.get_nanbox_f64(),
        )));
        assert_eq!(text, format!("[object {name}]"));
    }
}

/// WEAKIMG1: the standalone collector holds an image cell weakly exactly as
/// any object: admitted, and a full collection neither clears the WeakRef
/// nor drops the WeakMap / WeakSet entry.
#[test]
fn image_cell_weak_target_survives_a_standalone_full_collection() {
    crate::pheap::scan::test_force_scan();
    let _lock = crate::gc::global_side_table_test_lock();
    let _ = crate::state::state();
    let scope = crate::gc::RuntimeHandleScope::new();
    let image = crate::value::addr_class::realm::weak_target_fixture();
    assert!(is_valid_weak_target(image));
    let wr = scope.root_raw_mut_ptr(js_weakref_new(image));
    let map = scope.root_raw_mut_ptr(js_weakmap_new());
    let set = scope.root_raw_mut_ptr(js_weakset_new());
    let boxed = |h: &crate::gc::RuntimeHandle<'_>| {
        js_nanbox_pointer(h.get_raw_mut_ptr::<ObjectHeader>() as i64)
    };
    js_weakmap_set(boxed(&map), image, 5.0);
    js_weakset_add(boxed(&set), image);
    crate::gc::js_gc_collect();
    crate::gc::js_gc_collect();
    assert_eq!(js_weakref_deref(boxed(&wr)).to_bits(), image.to_bits());
    assert_eq!(js_weakmap_get(boxed(&map), image), 5.0);
    assert_eq!(
        js_weakset_has(boxed(&set), image).to_bits(),
        crate::value::TAG_TRUE
    );
}
