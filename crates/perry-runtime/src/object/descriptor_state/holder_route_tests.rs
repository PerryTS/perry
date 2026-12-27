//! Routing must refuse internal GC cells without creating native handle roots.
use super::*;

/// Release builds return the refusal; debug builds also diagnose the bad
/// caller with a panic, observed from a child process (every test build is
/// `panic = "abort"`), whose hook reports whether a native bag was created.
#[track_caller]
fn refuses(owner: usize, refusal: impl FnOnce() -> bool) -> bool {
    if !cfg!(debug_assertions) {
        return refusal();
    }
    let (_, bag) = crate::test_support::expect_child_panic_then("", refusal, move || {
        let bag = super::super::handle_expando::handle_property_bag(owner as i64);
        format!("native_bag={}", !bag.is_null())
    });
    bag == "native_bag=false"
}

fn assert_refused(owner: usize) {
    assert!(
        refuses(owner, || HolderEdit::new(owner).is_none()),
        "install admitted an internal cell"
    );
    assert!(
        refuses(owner, || unsafe {
            descriptor_route(owner).target.test_holder().is_null()
        }),
        "query admitted an internal cell"
    );
    assert!(
        super::super::handle_expando::handle_property_bag(owner as i64).is_null(),
        "refusal must not create an address-keyed native root"
    );
}

#[test]
fn descriptor_holder_refusal_never_roots_internal_gc_cells() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let capture = crate::r#box::js_box_alloc(1.0) as usize;
    let native =
        crate::native_handle::js_native_handle_new_borrowed(0, 1, 1, 0, std::ptr::null(), 0);
    let map = crate::weakref::js_weakmap_new();
    let key = crate::object::js_object_alloc(0, 0);
    crate::weakref::js_weakmap_set(
        crate::value::js_nanbox_pointer(map as i64),
        crate::value::js_nanbox_pointer(key as i64),
        2.0,
    );
    let weak = unsafe { crate::weakref::storage::owned_storage(map) } as usize;
    assert_ne!(weak, 0, "the internal storage must exist");
    for owner in [
        capture,
        weak,
        crate::value::js_nanbox_get_pointer(native) as usize,
    ] {
        assert_refused(owner);
    }
}

/// The kind a stale intrinsic address turned into in the promise-combinator
/// window (a string reused the from-space `Object.prototype`), and the other
/// cells that hold a primitive. None of them is a property holder: routing
/// refuses them, and the Object predicate every define consults says no, so
/// a JS define on one throws before it can reach the refusal.
#[test]
fn descriptor_holder_refusal_covers_primitive_cells() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let string = crate::string::js_string_from_bytes(b"plain".as_ptr(), 5) as usize;
    // A fresh symbol has a dedicated primitive GC kind.
    let symbol_value = unsafe { crate::symbol::js_symbol_new_empty() };
    let symbol = crate::value::js_nanbox_get_pointer(symbol_value) as usize;
    let bigint = crate::bigint::js_bigint_from_i64(3) as usize;
    for (kind, owner) in [
        (crate::gc::GC_TYPE_STRING, string),
        (crate::gc::GC_TYPE_SYMBOL, symbol),
        (crate::gc::GC_TYPE_BIGINT, bigint),
    ] {
        let header = unsafe { crate::value::addr_class::try_read_tracked_gc_header(owner) }
            .expect("premise: a tracked GC cell");
        assert_eq!(
            unsafe { (*header.as_ptr()).obj_type },
            kind,
            "premise: the cell kind"
        );
        assert_refused(owner);
        let value = crate::value::js_nanbox_pointer(owner as i64);
        assert!(
            !unsafe { crate::object::object_ops::value_is_object_like(value) },
            "a primitive cell of kind {kind} must not pass as an Object"
        );
    }
    // Symbols as JS holds them, fresh and persistent (`Symbol.for` and the
    // well-known ones live outside the GC heap), are not Objects either.
    let registered = unsafe {
        crate::symbol::js_symbol_for(crate::value::js_nanbox_string(
            crate::string::js_string_from_bytes(b"lane12201".as_ptr(), 9) as i64,
        ))
    };
    for value in [
        symbol_value,
        registered,
        crate::symbol::js_symbol_well_known_iterator(),
    ] {
        assert!(!unsafe { crate::object::object_ops::value_is_object_like(value) });
    }
}

#[test]
fn descriptor_holder_refusal_reads_ignore_a_native_registry_collision() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let capture = crate::r#box::js_box_alloc(1.0) as usize;
    // An allocator-owned capture is not an admitted native payload.
    assert!(super::super::handle_expando::handle_property_bag(capture as i64).is_null());
    let refused = refuses(capture, || unsafe {
        descriptor_route(capture).target.test_holder().is_null()
    });
    super::super::handle_expando::handle_expando_clear(capture as i64);
    assert!(refused, "query used an address-keyed native bag");
}

#[test]
fn forwarded_object_descriptor_holder_resolves_reads_and_writes() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let alias = crate::object::js_object_alloc(0, 0);
        let middle = crate::object::js_object_alloc(0, 0);
        let live = crate::object::js_object_alloc(0, 0);
        let alias_header = crate::gc::header_from_trusted_user_ptr(alias.cast()).cast_mut();
        let middle_header = crate::gc::header_from_trusted_user_ptr(middle.cast()).cast_mut();
        let alias_flags = (*alias_header).gc_flags;
        let middle_flags = (*middle_header).gc_flags;
        let alias_payload = *alias.cast::<u64>();
        let middle_payload = *middle.cast::<u64>();
        crate::gc::set_forwarding_address(alias_header, middle.cast());
        crate::gc::set_forwarding_address(middle_header, live.cast());
        set_property_attrs(
            alias as usize,
            "x".into(),
            PropertyAttrs::new(false, true, true),
        );
        for owner in [alias, middle, live] {
            let bag = descriptor_route(owner as usize).target.test_holder();
            assert_eq!(bag, live as *const ObjectHeader);
            assert!(!get_property_attrs(owner as usize, "x").unwrap().writable());
            assert!(super::super::handle_expando::handle_property_bag(owner as i64).is_null());
        }
        let edit = HolderEdit::new(alias as usize).expect("alias normalizes to live holder");
        assert!(
            matches!(edit.target, super::holder_edit::KeyTarget::Object(o) if o as usize == live as usize)
        );
        drop(edit);
        *alias.cast::<u64>() = alias_payload;
        *middle.cast::<u64>() = middle_payload;
        (*alias_header).gc_flags = alias_flags;
        (*middle_header).gc_flags = middle_flags;
    }
}

#[test]
fn native_payload_descriptor_holder_uses_its_record() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let native = super::super::handle_expando::test_support::TestNativeOwner::new();
    let handle = native.handle();
    super::super::handle_expando::handle_expando_set(handle, "lane12201", 42.0);
    set_property_attrs(
        handle as usize,
        "lane12201".into(),
        PropertyAttrs::new(false, true, true),
    );
    assert_eq!(
        super::super::handle_expando::handle_expando_data_get(handle, "lane12201"),
        Some(42.0)
    );
    assert!(
        !get_property_attrs(handle as usize, "lane12201")
            .unwrap()
            .writable()
    );
    super::super::handle_expando::handle_expando_clear(handle);
    assert!(
        matches!(unsafe { super::owner_key_target(handle as usize) }, super::KeyTarget::Object(o) if o.is_null()),
        "release drops the holder edge"
    );
}

#[test]
fn lazy_array_descriptor_holder_is_the_materialized_arrays_bag() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let input = b"[1,2,3]";
    let text = crate::string::js_string_from_bytes(input.as_ptr(), input.len() as u32);
    let lazy = crate::json_tape::with_built_tape(input, |tape| unsafe {
        crate::json_tape::alloc_lazy_array(tape, 0, 3, text)
    })
    .expect("valid array tape");
    unsafe {
        let before = descriptor_route(lazy as usize).target.test_holder();
        assert!(before.is_null());
        assert!(
            crate::json_tape::is_lazy_array(lazy),
            "reads must not materialize"
        );
        set_property_attrs(
            lazy as usize,
            "tag".into(),
            PropertyAttrs::new(false, true, true),
        );
        assert!(
            !crate::json_tape::is_lazy_array(lazy),
            "installs normalize to an ordinary array"
        );
        let bag = descriptor_route(lazy as usize).target.test_holder();
        assert_eq!(
            bag,
            crate::array::array_property_bag(lazy as *mut crate::array::ArrayHeader)
                as *const ObjectHeader
        );
        assert!(!get_property_attrs(lazy as usize, "tag").unwrap().writable());
        assert!(super::super::handle_expando::handle_property_bag(lazy as i64).is_null());
    }
}

#[test]
fn frozen_array_descriptor_route_uses_the_live_header_after_growth() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let alias = crate::array::js_array_alloc(1);
        let mut live = alias;
        for i in 0..48 {
            live = crate::array::js_array_set_f64_extend(live, i, i as f64);
        }
        assert_ne!(alias, live, "premise: growth left a forwarding alias");
        let route = descriptor_route(alias as usize);
        assert!(
            route.integrity_array.is_null(),
            "ordinary arrays skip integrity"
        );
        assert!(!owner_may_have_descriptor_entries(alias as usize, false));
        crate::object::js_object_freeze(crate::value::js_nanbox_pointer(live as i64));
        for owner in [alias, live] {
            let route = descriptor_route(owner as usize);
            assert_eq!(route.integrity_array, live as *const ArrayHeader);
            assert!(owner_may_have_descriptor_entries(owner as usize, false));
            assert!(!owner_may_have_descriptor_entries(owner as usize, true));
            let index = get_property_attrs(owner as usize, "0").unwrap();
            assert!(!index.writable() && index.enumerable() && !index.configurable());
            let length = get_property_attrs(owner as usize, "length").unwrap();
            assert!(!length.writable() && !length.enumerable() && !length.configurable());
            assert!(get_property_attrs(owner as usize, "absent").is_none());
        }
    }
}
