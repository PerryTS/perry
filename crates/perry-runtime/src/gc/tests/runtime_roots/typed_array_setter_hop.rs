//! A store that walks past a typed array to an inherited setter, and a store
//! of a missing index on an arguments object, hold the value (and the
//! receiver and key) across a step that allocates: linking the view's lazy
//! prototype, interning the index key. Each test runs a copying minor exactly
//! there and asserts the stored value is the one at its live address.

use super::*;
use std::cell::Cell;

crate::perry_thread_local! {
    static SEEN: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

extern "C" fn recording_setter(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    SEEN.with(|seen| seen.set((this.bits(), value.to_bits())));
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

struct Guards {
    _nursery: CopyingNurseryTestGuard,
    _triggers: GcTriggerThresholdTestGuard,
}

fn guards() -> Guards {
    let guards = Guards {
        _nursery: CopyingNurseryTestGuard::new(0),
        _triggers: GcTriggerThresholdTestGuard::suppress_automatic_triggers(),
    };
    register_runtime_handle_root_scanner_for_tests();
    crate::gc::register_realm_prototype_scanners_for_tests();
    guards
}

/// Run `f` with `site` armed and assert the minor ran there.
fn collect_at<R>(site: &'static str, f: impl FnOnce() -> R) -> R {
    crate::gc::arm_collection_point(site);
    let before = crate::gc::collections_run();
    let result = f();
    assert!(
        crate::gc::collections_run() > before,
        "premise: the armed collection point {site} ran a copying minor"
    );
    result
}

fn object(scope: &RuntimeHandleScope) -> crate::gc::RuntimeHandle<'_> {
    scope.root_nanbox_u64(ptr_bits(crate::object::js_object_alloc(0, 0) as usize))
}

#[test]
fn a_setter_behind_a_view_gets_the_live_receiver_and_value() {
    let _guards = guards();
    let scope = RuntimeHandleScope::new();
    let proto = object(&scope);
    let setter = scope.root_nanbox_u64(ptr_bits(crate::closure::js_closure_alloc(
        crate::fn_info!(recording_setter, 1),
        0,
    ) as usize));
    crate::object::descriptor_state::set_accessor_descriptor(
        (proto.get_nanbox_u64() & POINTER_MASK) as usize,
        "named".to_string(),
        crate::object::descriptor_state::AccessorDescriptor {
            get: 0,
            set: setter.get_nanbox_u64(),
        },
    );
    let view = scope.root_nanbox_u64(ptr_bits(
        crate::typedarray::js_typed_array_new_empty(0, 2) as usize
    ));
    crate::object::js_object_set_prototype_of(view.get_nanbox_f64(), proto.get_nanbox_f64());
    let key = scope.root_nanbox_f64(test_string_value(b"named"));
    let (receiver, value) = (object(&scope), object(&scope));
    let before = (receiver.get_nanbox_u64(), value.get_nanbox_u64());

    let done = collect_at("typed_array.set_prototype", || {
        crate::object::property_ops::set_interceptor(
            view.get_nanbox_f64(),
            key.get_nanbox_f64(),
            value.get_nanbox_f64(),
            receiver.get_nanbox_f64(),
        )
    });

    let now = (receiver.get_nanbox_u64(), value.get_nanbox_u64());
    assert_eq!(done, Some(true), "premise: the inherited setter ran");
    assert!(
        crate::gc::kept_in_place(now.0, before.0),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(now.1, before.1),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(SEEN.with(Cell::get), now);
}

#[test]
fn an_owned_arguments_index_stores_the_live_value() {
    let _guards = guards();
    let scope = RuntimeHandleScope::new();
    let items = scope.root_nanbox_u64(ptr_bits(crate::array::js_array_alloc(0) as usize));
    let args = scope.root_nanbox_u64(ptr_bits(crate::object::js_arguments_object_alloc(
        items.get_nanbox_f64(),
        f64::from_bits(crate::value::TAG_UNDEFINED),
        1,
    ) as usize));
    // Seed an own key to exercise the descriptor path.
    let first = object(&scope);
    crate::proxy::js_put_value_set(
        args.get_nanbox_f64(),
        40.0,
        first.get_nanbox_f64(),
        args.get_nanbox_f64(),
        0,
    );
    let value = object(&scope);
    let before = value.get_nanbox_u64();

    let stored = collect_at("arguments.index_key", || unsafe {
        crate::object::arguments_object_set_index(
            (args.get_nanbox_u64() & POINTER_MASK) as *mut crate::object::ObjectHeader,
            40,
            value.get_nanbox_f64(),
            0,
        )
    });

    let kept = stored.expect("premise: the arguments object took the store");
    assert!(
        crate::gc::kept_in_place(value.get_nanbox_u64(), before),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(
        kept.to_bits(),
        value.get_nanbox_u64(),
        "the store gives the live value"
    );
    let read = crate::object::js_object_get_index_polymorphic(args.get_nanbox_u64() as i64, 40.0);
    assert_eq!(read.to_bits(), value.get_nanbox_u64());
}

fn new_arguments_index(dynamic: bool) {
    let _guards = guards();
    let scope = RuntimeHandleScope::new();
    let items = scope.root_nanbox_u64(ptr_bits(crate::array::js_array_alloc(0) as usize));
    let args = scope.root_nanbox_u64(ptr_bits(crate::object::js_arguments_object_alloc(
        items.get_nanbox_f64(),
        f64::from_bits(crate::value::TAG_UNDEFINED),
        1,
    ) as usize));
    let value = object(&scope);
    let before = (args.get_nanbox_u64(), value.get_nanbox_u64());
    let result = collect_at("arguments.index_key", || {
        if dynamic {
            Some(crate::value::js_dyn_index_set_strict(
                args.get_nanbox_f64(),
                41.0,
                value.get_nanbox_f64(),
                1,
            ))
        } else {
            crate::object::js_object_set_index_polymorphic(
                args.get_nanbox_u64() as i64,
                41.0,
                value.get_nanbox_f64(),
            );
            None
        }
    });
    assert!(
        crate::gc::kept_in_place(before.0, args.get_nanbox_u64()),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(before.1, value.get_nanbox_u64()),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    if let Some(result) = result {
        assert_eq!(result.to_bits(), value.get_nanbox_u64());
    }
    let stored = crate::object::js_object_get_index_polymorphic(args.get_nanbox_u64() as i64, 41.0);
    assert_eq!(stored.to_bits(), value.get_nanbox_u64());
}

#[test]
fn dynamic_store_creates_a_new_arguments_index_across_a_collection() {
    new_arguments_index(true);
}

#[test]
fn polymorphic_store_creates_a_new_arguments_index_across_a_collection() {
    new_arguments_index(false);
}

#[test]
fn bigint_element_store_returns_the_live_heap_string() {
    let _guards = guards();
    let scope = RuntimeHandleScope::new();
    for kind in [
        crate::typedarray::KIND_BIGINT64,
        crate::typedarray::KIND_BIGUINT64,
    ] {
        let view = scope.root_raw_mut_ptr(crate::typedarray::typed_array_alloc(kind, 1));
        let text = b"123456789012345";
        let rhs = scope.root_nanbox_f64(test_string_value(text));
        let before = (rhs.get_nanbox_u64() & POINTER_MASK) as usize;
        let result = collect_at("typed_array.element_converted", || {
            crate::typedarray_props::typed_array_store_number_key(
                view.get_raw_mut_ptr::<crate::typedarray::TypedArrayHeader>() as usize,
                0.0,
                rhs.get_nanbox_f64(),
            )
            .unwrap()
        });
        assert_moved_string_value(rhs.get_nanbox_f64(), before, text);
        assert_eq!(result.to_bits(), rhs.get_nanbox_u64());
    }
}

extern "C" fn collecting_named_setter(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    crate::gc::collection_point("array.named_setter");
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

#[test]
fn array_string_key_returns_the_live_non_array_receiver() {
    let _guards = guards();
    let scope = RuntimeHandleScope::new();
    let obj = object(&scope);
    let setter = scope.root_nanbox_u64(ptr_bits(crate::closure::js_closure_alloc(
        crate::fn_info!(collecting_named_setter, 1),
        0,
    ) as usize));
    let before = (obj.get_nanbox_u64() & POINTER_MASK) as usize;
    crate::object::descriptor_state::set_accessor_descriptor(
        before,
        "named".to_string(),
        crate::object::descriptor_state::AccessorDescriptor {
            get: 0,
            set: setter.get_nanbox_u64(),
        },
    );
    let key = scope.root_nanbox_f64(test_string_value(b"named"));
    let result = collect_at("array.named_setter", || {
        crate::array::js_array_set_string_key(
            before as *mut crate::array::ArrayHeader,
            (key.get_nanbox_u64() & POINTER_MASK) as *const crate::StringHeader,
            1.0,
        )
    });
    let after = (obj.get_nanbox_u64() & POINTER_MASK) as usize;
    assert!(
        crate::gc::kept_in_place(before, after),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(result as usize, after);
}
