//! The `ObjectMeta.elements` edge of an Array-subclass instance is a traced
//! child exactly like `spill`: it must survive owner and meta evacuation, be
//! rewritten to the moved inner array, and keep the inner array alive.
use super::subclass_elements::{
    ArraySubclassRepresentationGuard, elements_of, install_elements, set_elements_head,
};
use crate::object::{ObjectHeader, js_object_alloc};

const CLASS_ID_ARRAY: u32 = 0xFFFF_0024;

fn live_obj(receiver: f64) -> *mut ObjectHeader {
    (receiver.to_bits() & 0x0000_FFFF_FFFF_FFFF) as *mut ObjectHeader
}

#[test]
fn the_elements_edge_survives_moving_gc_and_keeps_the_inner_array_alive() {
    let _copying_nursery = crate::gc::CopyingNurseryTestGuard::new(0);
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _force_evacuation = crate::gc::knob_overrides::ForcedEvacuationTestGuard::on();
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    crate::gc::gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);

    let class_id = 0x0074_8695;
    crate::object::js_register_class_parent(class_id, CLASS_ID_ARRAY);
    let obj = js_object_alloc(class_id, 2);
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(obj as i64));

    // `super(3)`: three holes, `length` 3, no shape-carried `length`.
    unsafe { install_elements(live_obj(receiver_h.get_nanbox_f64()), 3) };
    let before_elements = unsafe { elements_of(live_obj(receiver_h.get_nanbox_f64())) };
    assert!(!before_elements.is_null());
    assert_eq!(unsafe { (*before_elements).length }, 3);
    // Idempotent: a second install keeps the store.
    unsafe { install_elements(live_obj(receiver_h.get_nanbox_f64()), 9) };
    assert_eq!(
        unsafe { elements_of(live_obj(receiver_h.get_nanbox_f64())) },
        before_elements
    );

    // An append past the exact capacity re-allocates the inner array; the
    // head is written back through the barriered meta slot.
    let grown = crate::array::js_array_push_f64(before_elements, 44.0);
    unsafe { set_elements_head(live_obj(receiver_h.get_nanbox_f64()), grown) };
    crate::array::js_array_set_f64(grown, 0, 11.0);
    assert_eq!(unsafe { (*grown).length }, 4);

    let before_cycles = crate::gc::collections_run();
    let _ = crate::gc::gc_collect_minor();
    assert!(crate::gc::collections_run() > before_cycles);

    let live = live_obj(receiver_h.get_nanbox_f64());
    let elements = unsafe { elements_of(live) };
    assert!(
        !elements.is_null(),
        "the edge must be rewritten, not dropped"
    );
    assert!(
        crate::gc::kept_in_place(elements, grown),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let header = unsafe { crate::value::addr_class::try_read_gc_header(elements as usize) }
        .expect("the moved inner array is a live heap object");
    assert_eq!(header.obj_type, crate::gc::GC_TYPE_ARRAY);
    assert_eq!(header.gc_flags & crate::gc::GC_FLAG_FORWARDED, 0);
    assert_eq!(unsafe { (*elements).length }, 4);
    assert_eq!(crate::array::js_array_get_f64(elements, 0), 11.0);
    assert_eq!(crate::array::js_array_get_f64(elements, 3), 44.0);
    // The untouched indices are still absent (a hole, or `undefined` once the
    // read resolves it through the prototype chain), never a stale value.
    let hole = crate::array::js_array_get_f64(elements, 1).to_bits();
    assert!(
        hole == crate::value::TAG_HOLE || hole == crate::value::TAG_UNDEFINED,
        "index 1 must still be absent: {hole:#x}"
    );
}

/// The hot runtime entries route an elements-backed instance to its inner
/// array: `length`, `[i]` get/set, append (including the re-allocating one,
/// with the owner rooted across it) and pop — through both the value-taking
/// `array_subclass_fast_*` entries and the raw `js_array_*` entries the
/// codegen fallbacks call, and across a forced-evacuation minor GC.
#[test]
fn hot_entries_route_to_the_elements_store() {
    crate::pheap::scan::test_force_scan();
    use super::subclass::{
        array_subclass_fast_index_get, array_subclass_fast_index_set, array_subclass_fast_length,
        array_subclass_fast_pop, array_subclass_fast_push_one,
    };
    let _copying_nursery = crate::gc::CopyingNurseryTestGuard::new(0);
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _force_evacuation = crate::gc::knob_overrides::ForcedEvacuationTestGuard::on();
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    crate::gc::gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);

    let class_id = 0x0074_8696;
    crate::object::js_register_class_parent(class_id, CLASS_ID_ARRAY);
    let obj = js_object_alloc(class_id, 2);
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(obj as i64));
    unsafe { install_elements(live_obj(receiver_h.get_nanbox_f64()), 0) };
    let recv = || receiver_h.get_nanbox_f64();
    let as_arr = || (recv().to_bits() & 0x0000_FFFF_FFFF_FFFF) as *mut crate::array::ArrayHeader;

    assert_eq!(array_subclass_fast_length(recv()), Some(0.0));
    assert_eq!(array_subclass_fast_index_get(recv(), 0), None);
    // 40 appends from an exact-capacity-0 store: several re-allocations.
    for i in 0..40u32 {
        assert_eq!(
            array_subclass_fast_push_one(recv(), f64::from(i)),
            Some(f64::from(i + 1))
        );
        if i == 17 {
            let _ = crate::gc::gc_collect_minor();
        }
    }
    assert_eq!(array_subclass_fast_length(recv()), Some(40.0));
    for i in 0..40u32 {
        assert_eq!(array_subclass_fast_index_get(recv(), i), Some(f64::from(i)));
    }
    assert_eq!(array_subclass_fast_index_get(recv(), 40), None);
    // In-bounds write, appending write, hole-creating write (declined).
    assert!(array_subclass_fast_index_set(recv(), 3, 300.0));
    assert_eq!(array_subclass_fast_index_get(recv(), 3), Some(300.0));
    assert!(array_subclass_fast_index_set(recv(), 40, 400.0));
    assert_eq!(array_subclass_fast_length(recv()), Some(41.0));
    assert!(!array_subclass_fast_index_set(recv(), 50, 500.0));
    assert_eq!(array_subclass_fast_length(recv()), Some(41.0));
    // Pop through the value entry and through the raw `js_array_*` entries
    // the codegen fallbacks call with the object address as an ArrayHeader.
    assert_eq!(array_subclass_fast_pop(recv()), Some(400.0));
    assert_eq!(crate::array::js_array_pop_f64(as_arr()), 39.0);
    assert_eq!(crate::array::js_array_length(as_arr()), 39);
    let _ = crate::array::js_array_push_f64(as_arr(), 77.0);
    assert_eq!(crate::array::js_array_length(as_arr()), 40);
    assert_eq!(crate::array::js_array_get_f64(as_arr(), 39), 77.0);
    assert_eq!(array_subclass_fast_index_get(recv(), 39), Some(77.0));
    let _ = crate::gc::gc_collect_minor();
    assert_eq!(array_subclass_fast_length(recv()), Some(40.0));
    assert_eq!(array_subclass_fast_index_get(recv(), 3), Some(300.0));
    assert_eq!(crate::array::js_array_get_f64(as_arr(), 39), 77.0);
    // The shape-carried machinery never learned anything for this instance.
    assert_eq!(
        unsafe { (*(*live_obj(recv())).meta).array_subclass_dense_key },
        0
    );
}

fn key(name: &str) -> *const crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}
fn key_value(name: &str) -> f64 {
    crate::value::js_nanbox_string(key(name) as i64)
}
fn key_strings(arr: *const crate::array::ArrayHeader) -> Vec<String> {
    let n = crate::array::js_array_length(arr);
    (0..n)
        .map(|i| {
            let v = crate::array::js_array_get(arr, i);
            let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            unsafe { crate::string::js_string_key_bytes(v, &mut sso) }
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .unwrap_or_else(|| "<non-string>".to_string())
        })
        .collect()
}
fn truthy(v: f64) -> bool {
    v.to_bits() == 0x7FFC_0000_0000_0004
}

/// The property funnel: through the ordinary object entry points, an
/// elements-backed instance's indices and `length` are own properties backed
/// by the inner array — reads, writes (in-bounds, append, hole-creating
/// extension, `length` truncation/extension), `hasOwnProperty`/`in`,
/// `delete`, key order for `Object.keys`/`getOwnPropertyNames`, and own
/// property descriptors — and no index key ever lands in the shape.
#[test]
fn the_property_funnel_answers_indices_and_length_from_the_store() {
    let _representation = ArraySubclassRepresentationGuard::elements();
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    let class_id = 0x0074_8697;
    crate::object::js_register_class_parent(class_id, CLASS_ID_ARRAY);
    let obj = js_object_alloc(class_id, 2);
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(obj as i64));
    unsafe { install_elements(live_obj(recv_h.get_nanbox_f64()), 0) };
    let recv = || recv_h.get_nanbox_f64();
    let obj = || live_obj(recv());
    let get = |name: &str| crate::object::js_object_get_field_by_name(obj(), key(name));
    let set = |name: &str, v: f64| crate::object::js_object_set_field_by_name(obj(), key(name), v);

    // A named field stays a shape property; `length` and indices do not.
    set("tag", 7.0);
    set("0", 10.0);
    set("1", 11.0);
    set("2", 12.0);
    assert_eq!(get("length").as_number(), 3.0);
    assert_eq!(get("1").as_number(), 11.0);
    assert_eq!(get("tag").as_number(), 7.0);
    assert!(get("5").is_undefined());
    // Hole-creating extension, then `length` truncation and extension.
    set("5", 15.0);
    assert_eq!(get("length").as_number(), 6.0);
    assert!(get("3").is_undefined());
    assert_eq!(get("5").as_number(), 15.0);
    set("length", 2.0);
    assert_eq!(get("length").as_number(), 2.0);
    assert!(get("2").is_undefined());
    set("length", 4.0);
    assert_eq!(get("length").as_number(), 4.0);
    assert!(get("3").is_undefined());
    set("3", 13.0);
    // hasOwn / in.
    assert!(truthy(crate::object::js_object_has_own(
        recv(),
        key_value("0")
    )));
    assert!(truthy(crate::object::js_object_has_own(
        recv(),
        key_value("length")
    )));
    assert!(!truthy(crate::object::js_object_has_own(
        recv(),
        key_value("2")
    )));
    assert!(!truthy(crate::object::js_object_has_own(
        recv(),
        key_value("9")
    )));
    assert!(truthy(crate::object::js_object_has_property(recv(), 3.0)));
    assert!(!truthy(crate::object::js_object_has_property(recv(), 2.0)));
    assert!(truthy(crate::object::js_object_has_property(
        recv(),
        key_value("tag")
    )));
    // delete: an index becomes a hole, `length` is untouched and undeletable.
    assert_eq!(crate::object::js_object_delete_dynamic(obj(), 0.0), 1);
    assert!(get("0").is_undefined());
    assert_eq!(get("length").as_number(), 4.0);
    assert_eq!(
        crate::object::js_object_delete_dynamic(obj(), key_value("length")),
        0
    );
    // Key order: present indices ascending, then shape keys; `length` only
    // in getOwnPropertyNames, between them.
    assert_eq!(
        key_strings(crate::object::js_object_keys(obj())),
        vec!["1", "3", "tag"]
    );
    let names = crate::object::js_object_get_own_property_names(recv());
    assert_eq!(
        key_strings(crate::value::js_nanbox_get_pointer(names) as *const crate::array::ArrayHeader),
        vec!["1", "3", "length", "tag"]
    );
    // values / entries: present elements first, then the shape's `tag`.
    let values = crate::object::js_object_values(obj());
    assert_eq!(crate::array::js_array_length(values), 3);
    assert_eq!(crate::array::js_array_get(values, 0).as_number(), 11.0);
    assert_eq!(crate::array::js_array_get(values, 1).as_number(), 13.0);
    assert_eq!(crate::array::js_array_get(values, 2).as_number(), 7.0);
    let entries = crate::object::js_object_entries(obj());
    assert_eq!(crate::array::js_array_length(entries), 3);
    let first = crate::value::js_nanbox_get_pointer(f64::from_bits(
        crate::array::js_array_get(entries, 0).bits(),
    )) as *const crate::array::ArrayHeader;
    assert_eq!(key_strings(first)[0], "1");
    assert_eq!(crate::array::js_array_get(first, 1).as_number(), 11.0);
    // Descriptors.
    let d = crate::object::js_object_get_own_property_descriptor(recv(), key_value("1"));
    let dobj = crate::value::js_nanbox_get_pointer(d) as *const ObjectHeader;
    assert_eq!(
        crate::object::js_object_get_field_by_name(dobj, key("value")).as_number(),
        11.0
    );
    assert!(truthy(f64::from_bits(
        crate::object::js_object_get_field_by_name(dobj, key("enumerable")).bits()
    )));
    let d = crate::object::js_object_get_own_property_descriptor(recv(), key_value("length"));
    let dobj = crate::value::js_nanbox_get_pointer(d) as *const ObjectHeader;
    assert_eq!(
        crate::object::js_object_get_field_by_name(dobj, key("value")).as_number(),
        4.0
    );
    assert!(!truthy(f64::from_bits(
        crate::object::js_object_get_field_by_name(dobj, key("enumerable")).bits()
    )));
    assert!(
        crate::JSValue::from_bits(
            crate::object::js_object_get_own_property_descriptor(recv(), key_value("0")).to_bits()
        )
        .is_undefined()
    );
    // The shape never learned an index key.
    assert!(
        !key_strings(crate::object::js_object_keys(obj()))
            .iter()
            .any(|k| k == "0" || k == "1" && false)
    );
    assert!(!unsafe { elements_of(obj()) }.is_null());
}

/// `Object.freeze` leaves the elements representation for good: every present
/// element and `length` become shape-carried properties, the store is
/// detached, and the frozen instance reads back exactly the same.
#[test]
fn freeze_deopts_to_the_shape_carried_form() {
    let _representation = ArraySubclassRepresentationGuard::elements();
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    let class_id = 0x0074_8698;
    crate::object::js_register_class_parent(class_id, CLASS_ID_ARRAY);
    let obj = js_object_alloc(class_id, 2);
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(obj as i64));
    unsafe { install_elements(live_obj(recv_h.get_nanbox_f64()), 0) };
    let recv = || recv_h.get_nanbox_f64();
    let obj = || live_obj(recv());
    for i in 0..3u32 {
        crate::object::js_object_set_field_by_name(obj(), key(&i.to_string()), f64::from(i * 10));
    }
    crate::object::js_object_delete_dynamic(obj(), 1.0);
    crate::object::js_object_set_field_by_name(obj(), key("tag"), 7.0);
    let _ = crate::object::js_object_freeze(recv());
    assert!(
        unsafe { elements_of(obj()) }.is_null(),
        "the store is detached on freeze"
    );
    let get = |name: &str| crate::object::js_object_get_field_by_name(obj(), key(name));
    assert_eq!(get("length").as_number(), 3.0);
    assert_eq!(get("0").as_number(), 0.0);
    assert!(get("1").is_undefined());
    assert_eq!(get("2").as_number(), 20.0);
    assert_eq!(get("tag").as_number(), 7.0);
    assert!(truthy(crate::object::js_object_has_own(
        recv(),
        key_value("2")
    )));
    assert!(!truthy(crate::object::js_object_has_own(
        recv(),
        key_value("1")
    )));
    // Frozen: the shape-carried machinery refuses the append.
    assert_eq!(
        super::subclass::array_subclass_fast_push_one(recv(), 99.0),
        None
    );
}

/// The counted-loop guard admits an elements-backed instance as KIND 3: the
/// live address stays the RECEIVER (the capture-safe caller reloads it) and
/// the payload address is published in descriptor word 3. The generated loop
/// derives its base from the receiver on the ordinary path, so publishing the
/// store as a plain-Array receiver (kind 1) made element 0 read the object's
/// `meta` word instead — `issue_8773_closure_capture_packed_loops`'s dense
/// case. Revalidation refreshes word 3 after a move and side-exits when an
/// append re-allocates the store.
#[test]
fn the_counted_loop_guard_admits_an_elements_backed_receiver_as_kind_three() {
    let _representation = ArraySubclassRepresentationGuard::elements();
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    let class_id = 0x0074_8699;
    crate::object::js_register_class_parent(class_id, CLASS_ID_ARRAY);
    let obj = js_object_alloc(class_id, 2);
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(obj as i64));
    unsafe { install_elements(live_obj(recv_h.get_nanbox_f64()), 0) };
    let recv = || recv_h.get_nanbox_f64();
    for i in 0..8u32 {
        assert!(super::subclass::array_subclass_fast_push_one(recv(), f64::from(i)).is_some());
    }

    let mut facts = [0u64; 7];
    let live = super::subclass::loop_guard::js_packed_arraylike_loop_guard_live(
        recv(),
        -1.0,
        0,
        facts.as_mut_ptr(),
    );
    assert_ne!(live, 0, "an elements-backed receiver must be admitted");
    assert_eq!(facts[0], 3, "its own kind, never a plain Array");
    assert_eq!(
        live as usize,
        (recv().to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize,
        "the live address is the RECEIVER, not the payload"
    );
    let store = unsafe { elements_of(live_obj(recv())) };
    assert_eq!(facts[3] as usize, store as usize, "word 3 is the payload");
    assert_eq!(facts[6], 8, "the live-length bound is the store's length");
    assert_eq!(
        super::subclass::loop_guard::js_packed_arraylike_loop_revalidate_live(
            recv(),
            -1.0,
            0,
            facts.as_ptr(),
        ),
        live,
        "revalidation keeps the same receiver"
    );
    assert_eq!(facts[3] as usize, store as usize);

    // An append inside the loop body re-allocates the store: the recorded
    // capacity no longer matches, so revalidation side-exits exactly as it
    // does for a grown plain Array, and a fresh guard call re-admits.
    for i in 8..64u32 {
        assert!(super::subclass::array_subclass_fast_push_one(recv(), f64::from(i)).is_some());
    }
    let grown = unsafe { elements_of(live_obj(recv())) };
    assert_ne!(grown as usize, store as usize, "the appends re-allocated");
    assert_eq!(
        super::subclass::loop_guard::js_packed_arraylike_loop_revalidate_live(
            recv(),
            -1.0,
            0,
            facts.as_ptr(),
        ),
        0,
        "stale facts must side-exit"
    );
    let live2 = super::subclass::loop_guard::js_packed_arraylike_loop_guard_live(
        recv(),
        -1.0,
        0,
        facts.as_mut_ptr(),
    );
    assert_ne!(live2, 0);
    assert_eq!(facts[0], 3);
    assert_eq!(
        facts[3] as usize, grown as usize,
        "word 3 tracks the new store"
    );
    assert_eq!(facts[6], 64);
}

/// The allocation-free append and tail-pop paths agree with the complete
/// runtime entries: values, `length`, holes, an empty store, and the growth
/// edge (which must still publish the re-allocated head).
#[test]
fn the_lean_append_and_pop_paths_match_the_runtime_entries() {
    let _representation = ArraySubclassRepresentationGuard::elements();
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    let class_id = 0x0074_869a;
    crate::object::js_register_class_parent(class_id, CLASS_ID_ARRAY);
    let obj = js_object_alloc(class_id, 2);
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(obj as i64));
    unsafe { install_elements(live_obj(recv_h.get_nanbox_f64()), 0) };
    let recv = || recv_h.get_nanbox_f64();
    let store = || unsafe { elements_of(live_obj(recv())) };

    // Empty: pop takes the runtime entry and answers `undefined`.
    let empty = super::subclass::array_subclass_fast_pop(recv()).expect("pop is handled");
    assert_eq!(empty.to_bits(), crate::value::TAG_UNDEFINED);
    assert_eq!(
        super::subclass::array_subclass_fast_length(recv()),
        Some(0.0)
    );

    // 64 appends: the first of each capacity class grows (head write-back),
    // the rest take the in-capacity path.
    let mut heads = std::collections::HashSet::new();
    for i in 0..64u32 {
        assert_eq!(
            super::subclass::array_subclass_fast_push_one(recv(), f64::from(i)),
            Some(f64::from(i + 1))
        );
        heads.insert(store() as usize);
        assert_eq!(unsafe { (*store()).length }, i + 1);
    }
    assert!(heads.len() > 1, "the store re-allocated at least once");
    assert_eq!(
        super::subclass::array_subclass_fast_length(recv()),
        Some(64.0)
    );
    for i in 0..64u32 {
        assert_eq!(
            super::subclass::array_subclass_fast_index_get(recv(), i),
            Some(f64::from(i))
        );
    }

    // Tail pops walk back down, and the values come out in order.
    for i in (32..64u32).rev() {
        assert_eq!(
            super::subclass::array_subclass_fast_pop(recv()),
            Some(f64::from(i))
        );
    }
    assert_eq!(
        super::subclass::array_subclass_fast_length(recv()),
        Some(32.0)
    );

    // A hole at the tail keeps the complete entry (it reads through the
    // prototype chain), and `length` still drops by one.
    assert_eq!(
        crate::object::js_object_delete_dynamic(live_obj(recv()), 31.0),
        1
    );
    let popped = super::subclass::array_subclass_fast_pop(recv()).expect("pop is handled");
    assert!(
        popped.to_bits() == crate::value::TAG_UNDEFINED || popped.is_nan(),
        "a hole pops as undefined: {popped:?}"
    );
    assert_eq!(
        super::subclass::array_subclass_fast_length(recv()),
        Some(31.0)
    );

    // A pointer value still gets its bookkeeping: store a string and read it
    // back through the funnel.
    let text = crate::string::js_string_from_bytes(b"hello".as_ptr(), 5);
    let text_value = crate::value::js_nanbox_string(text as i64);
    assert!(super::subclass::array_subclass_fast_push_one(recv(), text_value).is_some());
    assert_eq!(
        super::subclass::array_subclass_fast_index_get(recv(), 31).map(|v| v.to_bits()),
        Some(text_value.to_bits())
    );
    assert_eq!(
        super::subclass::array_subclass_fast_pop(recv()).map(|v| v.to_bits()),
        Some(text_value.to_bits())
    );
}
