//! Arguments construction must preserve per-call state and trace shared keys.

use super::super::*;
use super::support::{CopyingNurseryTestGuard, GcTestIsolationGuard, ptr_bits};
use crate::object::*;
use crate::value::JSValue;

fn key(name: &str) -> *const crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

fn bundle(values: &[f64]) -> f64 {
    let mut array = crate::array::js_array_alloc(values.len() as u32);
    for &value in values {
        array = crate::array::js_array_push_f64(array, value);
    }
    crate::value::js_nanbox_pointer(array as i64)
}

fn arguments(values: &[f64], callee: f64, restricted: bool) -> *mut ObjectHeader {
    js_arguments_object_alloc(bundle(values), callee, restricted as i32)
}

/// A sloppy mapped object with room for `mapped_count` parameter aliases.
fn mapped_arguments(values: &[f64], callee: f64, mapped_count: u32) -> *mut ObjectHeader {
    js_arguments_object_alloc_mapped(bundle(values), callee, mapped_count)
}

fn get(obj: *const ObjectHeader, name: &str) -> JSValue {
    js_object_get_field_by_name(obj, key(name))
}

fn register_scanners() {}

#[test]
fn arguments_share_keys_but_keep_identity_values_and_descriptors_private() {
    let _guard = GcTestIsolationGuard::with_realm_bootstrapped();
    test_clear_arguments_object_roots();
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let first = arguments(&[1.0, 2.0, 3.0], undefined, false);
    let second = arguments(&[4.0, 5.0, 6.0], undefined, false);
    assert_ne!(first, second);
    // Birth is one allocation on the arguments layout: the element count and
    // the values are private to each object, the keys are shared.
    unsafe {
        let a = test_arguments_birth_word(first).unwrap();
        let b = test_arguments_birth_word(second).unwrap();
        assert_eq!((a.0, b.0), (3, 3));
        assert_eq!(a.1, (*first).shape_word());
        assert_eq!(b.1, (*second).shape_word());
    }
    unsafe {
        assert_eq!(object_keys(first).arr(), object_keys(second).arr());
    }
    // All-true indexed attributes are implicit, but reflection still exposes
    // the complete default descriptor. This also checks the optimization ran.
    assert!(get_property_attrs(first as usize, "0").is_none());
    let descriptor = unsafe { arguments_object_descriptor(first, key("0")) }.unwrap();
    let descriptor = crate::value::js_nanbox_get_pointer(descriptor) as *const ObjectHeader;
    assert_eq!(get(descriptor, "value").bits(), 1.0f64.to_bits());
    for name in ["writable", "enumerable", "configurable"] {
        assert_eq!(get(descriptor, name).bits(), crate::value::TAG_TRUE);
    }
    let length_attrs = get_property_attrs(first as usize, "length").unwrap();
    assert!(length_attrs.writable() && !length_attrs.enumerable() && length_attrs.configurable());
    let callee_attrs = get_property_attrs(first as usize, "callee").unwrap();
    assert!(callee_attrs.writable() && !callee_attrs.enumerable() && callee_attrs.configurable());
    assert_eq!(get(first, "length").bits(), 3.0f64.to_bits());

    js_object_set_field_by_name(first, key("0"), 8.0);
    assert_eq!(get(second, "0").bits(), 4.0f64.to_bits());
    set_property_attrs(
        first as usize,
        "0".into(),
        PropertyAttrs::new(false, false, false),
    );
    assert!(get_property_attrs(second as usize, "0").is_none());
    assert_eq!(js_object_delete_field(first, key("1")), 1);
    js_object_set_field_by_name(first, key("extra"), 9.0);
    assert!(get(first, "1").is_undefined());
    assert_eq!(get(second, "1").bits(), 5.0f64.to_bits());
    assert!(get(second, "extra").is_undefined());
    let third = arguments(&[10.0, 11.0, 12.0], undefined, false);
    assert_eq!(get(third, "1").bits(), 11.0f64.to_bits());
    assert!(get(third, "extra").is_undefined());
    unsafe {
        assert_eq!(object_keys(second).arr(), object_keys(third).arr());
        assert_ne!(object_keys(first).arr(), object_keys(second).arr());
    }
}

#[test]
fn arguments_bulk_construction_handles_empty_and_uncached_arities() {
    let _guard = GcTestIsolationGuard::with_realm_bootstrapped();
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    for len in [0, 1, 3, 64, 65, 100] {
        let values: Vec<f64> = (0..len).map(|i| i as f64 + 0.5).collect();
        let args = arguments(&values, undefined, true);
        assert_eq!(get(args, "length").bits(), (len as f64).to_bits());
        for (i, value) in values.iter().enumerate() {
            assert_eq!(get(args, &i.to_string()).bits(), value.to_bits());
        }
        assert!(get(args, &len.to_string()).is_undefined());
        let attrs = get_property_attrs(args as usize, "callee").unwrap();
        assert!(!attrs.writable() && !attrs.enumerable() && !attrs.configurable());
        let accessor = get_accessor_descriptor(args as usize, "callee").unwrap();
        assert_eq!(accessor.get, accessor.set);
        assert_ne!(accessor.get, 0);
    }
}

#[test]
fn arguments_shared_keys_survive_moving_gc_without_a_live_arguments_owner() {
    let _guard = CopyingNurseryTestGuard::new(0);
    register_scanners();
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let before = arguments(&[1.0, 2.0, 3.0], undefined, false);
    let before_keys = unsafe { object_keys(before).arr() };
    gc_collect_minor();
    let after = arguments(&[4.0, 5.0, 6.0], undefined, false);
    let after_keys = unsafe { object_keys(after).arr() };
    assert_eq!(
        before_keys, after_keys,
        "I3: the cached old keys must stay stationary"
    );
    assert_eq!(get(after, "0").bits(), 4.0f64.to_bits());
    assert_eq!(get(after, "length").bits(), 3.0f64.to_bits());
}

#[test]
fn restricted_callee_accessor_survives_moving_gc_without_descriptor_entries() {
    let _guard = CopyingNurseryTestGuard::new(1);
    register_scanners();
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let args = arguments(&[1.0], undefined, true);
    js_shadow_slot_set(0, ptr_bits(args as usize));
    gc_collect_minor();

    let moved = (js_shadow_slot_get(0) & POINTER_MASK) as *mut ObjectHeader;
    assert!(
        crate::gc::kept_in_place(moved, args),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let attrs = get_property_attrs(moved as usize, "callee").unwrap();
    assert!(!attrs.writable() && !attrs.enumerable() && !attrs.configurable());
    let accessor = get_accessor_descriptor(moved as usize, "callee").unwrap();
    assert_eq!(accessor.get, accessor.set);
    assert_ne!(accessor.get, 0);
}

#[test]
fn arguments_values_callee_and_mapping_survive_moving_gc() {
    let _guard = CopyingNurseryTestGuard::new(2);
    register_scanners();
    let child = js_object_alloc(0, 1);
    js_object_set_field(child, 0, JSValue::number(42.0));
    let child_value = crate::value::js_nanbox_pointer(child as i64);
    let text = crate::string::js_string_from_bytes(b"arguments payload".as_ptr(), 17);
    let text_value = crate::value::js_nanbox_string(text as i64);
    let args = mapped_arguments(&[child_value, text_value, 7.0], child_value, 3);
    assert_eq!(
        unsafe { test_arguments_birth_word(args) }.map(|w| w.0),
        Some(3),
        "mapped birth installs the meta record with the birth word"
    );
    let mapped = crate::r#box::js_box_alloc(8.0);
    js_arguments_object_map_index(args, 2, mapped);
    js_shadow_slot_set(0, ptr_bits(args as usize));
    js_shadow_slot_set(1, ptr_bits(mapped as usize));

    gc_collect_minor();

    let moved = (js_shadow_slot_get(0) & POINTER_MASK) as *mut ObjectHeader;
    assert!(
        crate::gc::kept_in_place(moved, args),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(is_arguments_object(moved));
    // The record moved with its owner and still carries the birth word.
    assert_eq!(
        unsafe { test_arguments_birth_word(moved) }.map(|w| w.0),
        Some(3)
    );
    let moved_child = get(moved, "0").as_pointer::<ObjectHeader>();
    assert!(
        crate::gc::kept_in_place(moved_child, child),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(
        js_object_get_field(moved_child, 0).bits(),
        42.0f64.to_bits()
    );
    assert_eq!(get(moved, "callee").bits(), get(moved, "0").bits());
    let moved_text = get(moved, "1");
    assert!(unsafe { crate::string::js_string_key_matches(moved_text, key("arguments payload")) });
    assert_eq!(get(moved, "2").bits(), 8.0f64.to_bits());
    js_object_set_field_by_name(moved, key("2"), 9.0);
    let moved_mapped = (js_shadow_slot_get(1) & POINTER_MASK) as *mut crate::r#box::Box;
    assert!(
        crate::gc::kept_in_place(moved_mapped, mapped),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(crate::r#box::js_box_get(moved_mapped), 9.0);
    assert_eq!(get(moved, "length").bits(), 3.0f64.to_bits());
    assert!(
        !get_property_attrs(moved as usize, "length")
            .unwrap()
            .enumerable()
    );
}

/// The mapped state is a meta-record child edge, so a copying minor
/// must move the alias array WITH its owner and rewrite the record's word —
/// there is no address-keyed table left to rekey. The mapped cells are
/// movable too (#11179), so the array's elements are rewritten with them. Removing the
/// meta record's `arguments` visit leaves the word naming from-space and turns the `assert_ne!` below red.
#[test]
fn arguments_mapping_survives_a_moving_collection() {
    let _guard = CopyingNurseryTestGuard::new(1);
    register_scanners();
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let args = mapped_arguments(&[1.0, 2.0], undefined, 2);
    let first = crate::r#box::js_box_alloc(1.0);
    let second = crate::r#box::js_box_alloc(2.0);
    js_arguments_object_map_index(args, 0, first);
    js_arguments_object_map_index(args, 1, second);
    let map_before = test_arguments_mapping_array(args).expect("a mapped object has a map");
    js_shadow_slot_set(0, ptr_bits(args as usize));

    gc_collect_minor();

    let moved = (js_shadow_slot_get(0) & POINTER_MASK) as *mut ObjectHeader;
    assert!(
        crate::gc::kept_in_place(moved, args),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let map_after = test_arguments_mapping_array(moved).expect("the mapped state must survive");
    assert!(
        crate::gc::kept_in_place(map_after, map_before),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    // The cells are movable arena objects reachable only through the mapping
    // array: the minor copies them and rewrites the array's elements.
    let first_moved = test_arguments_mapped_box(moved, 0).expect("index 0 stays mapped")
        as *mut crate::r#box::Box;
    let second_moved = test_arguments_mapped_box(moved, 1).expect("index 1 stays mapped")
        as *mut crate::r#box::Box;
    assert!(
        crate::gc::kept_in_place(first_moved, first),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(second_moved, second),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(crate::r#box::js_box_get(first_moved), 1.0);
    assert_eq!(crate::r#box::js_box_get(second_moved), 2.0);
    // Aliasing still runs both ways through the moved object and cells.
    js_object_set_field_by_name(moved, key("1"), 20.0);
    assert_eq!(crate::r#box::js_box_get(second_moved), 20.0);
    crate::r#box::js_box_set(first_moved, 10.0);
    assert_eq!(get(moved, "0").bits(), 10.0f64.to_bits());
}

/// CreateMappedArgumentsObject maps only the indices the call passed: a
/// parameter past the argument count never aliases the object, even once the
/// index is later defined on it. The old table mapped every parameter, so
/// `arguments[1] = 5` in `f(a, b)` called as `f(1)` read back `b`.
#[test]
fn only_passed_arguments_are_mapped() {
    let _guard = GcTestIsolationGuard::with_realm_bootstrapped();
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let args = mapped_arguments(&[1.0], undefined, 2);
    let a = crate::r#box::js_box_alloc(1.0);
    let b = crate::r#box::js_box_alloc(undefined);
    js_arguments_object_map_index(args, 0, a);
    js_arguments_object_map_index(args, 1, b);
    assert_eq!(test_arguments_mapped_box(args, 0), Some(a as usize));
    assert_eq!(
        test_arguments_mapped_box(args, 1),
        None,
        "index 1 was not passed, so it must not alias `b`"
    );
    js_object_set_field_by_name(args, key("1"), 5.0);
    assert_eq!(get(args, "1").bits(), 5.0f64.to_bits());
    assert!(crate::r#box::js_box_get(b).to_bits() == crate::value::TAG_UNDEFINED);
}

/// The private arguments identity, rather than the exotic-receiver flag, is what
/// makes an object an arguments object: `process.env` carries the same flag,
/// and every other object with a metadata record carries neither.
#[test]
fn only_the_private_identity_identifies_an_arguments_object() {
    let _guard = GcTestIsolationGuard::with_realm_bootstrapped();
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    // Arm the latch so the probe really reads the receiver.
    let args = arguments(&[1.0], undefined, true);
    assert!(is_arguments_object(args));
    let flagged = js_object_alloc(0, 1);
    unsafe { crate::object::proto_validity::mark_exotic_read_receiver(flagged as usize) };
    assert!(unsafe {
        crate::object::proto_validity::object_is_exotic_read_receiver(flagged as usize)
    });
    assert!(
        !is_arguments_object(flagged),
        "an exotic-flagged ordinary object is not an arguments object"
    );
    let with_meta = js_object_alloc(0, 1);
    assert!(
        !unsafe {
            object_meta_ensure(
                crate::meta_obj_runtime_born!(with_meta),
                crate::object::MetaReason::RuntimeHandle,
            )
        }
        .is_null()
    );
    assert!(!is_arguments_object(with_meta));
    // A restricted object is never mapped, whatever the prologue asks.
    let restricted = arguments(&[1.0], undefined, true);
    js_arguments_object_map_index(restricted, 0, crate::r#box::js_box_alloc(1.0));
    assert_eq!(test_arguments_mapped_box(restricted, 0), None);
    assert!(test_arguments_mapping_array(restricted).is_none());
}

/// The exotic flag is a SHAPE fact: marking moves the receiver to a shape
/// whose [[Prototype]] identity is its own, which no shape-keyed read memo
/// admits (`object::method_site::read_holder`), and a key added afterwards
/// keeps it.
#[test]
fn the_exotic_flag_moves_the_receiver_to_a_per_object_identity() {
    let _guard = GcTestIsolationGuard::with_realm_bootstrapped();
    let obj = js_object_alloc(0, 1);
    let before = unsafe { crate::object::shapes::object_shape_stamp(obj) };
    unsafe { crate::object::proto_validity::mark_exotic_read_receiver(obj as usize) };
    let after = unsafe { crate::object::shapes::object_shape_stamp(obj) };
    assert_ne!(before, after, "marking must move the receiver's ShapeId");
    assert_eq!(
        crate::object::shapes::shape_proto_id(after),
        Some(crate::object::shapes::PROTO_ID_PER_OBJECT),
        "the marked receiver's shape must carry a per-object identity"
    );
}

#[test]
fn unreachable_arguments_and_mapped_cell_cycle_is_reclaimed() {
    let _guard = CopyingNurseryTestGuard::new(1);
    register_scanners();
    let args = mapped_arguments(&[0.0], f64::from_bits(crate::value::TAG_UNDEFINED), 1);
    let cell = crate::r#box::js_box_alloc_bits(ptr_bits(args as usize) as i64);
    js_arguments_object_map_index(args, 0, cell);
    js_shadow_slot_set(0, ptr_bits(args as usize));
    gc_collect_minor();
    let moved_args = (js_shadow_slot_get(0) & POINTER_MASK) as *mut ObjectHeader;
    let moved_cell = test_arguments_mapped_box(moved_args, 0).unwrap();
    assert!(
        crate::gc::kept_in_place(moved_cell, cell as usize),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(
        crate::r#box::js_box_get_bits(moved_cell as *mut _) as u64,
        ptr_bits(moved_args as usize)
    );
    js_shadow_slot_set(0, crate::value::TAG_UNDEFINED);
    gc_collect_inner();
    let live = heap_objects();
    assert!(!live.contains(&(moved_args as usize)));
    assert!(!live.contains(&moved_cell));
}

/// #11179 review, finding 5, carried onto the #11506 layout: an OLD arguments
/// object's mapping array storing a YOUNG parameter cell must be remembered by
/// the store's barrier, or the next minor neither copies the cell nor rewrites
/// the element, which then keeps a from-space address (`arguments[i]` reads a
/// dead cell). The element is in the mapping array's own body, so the store
/// uses the in-body slot barrier with the ARRAY as parent.
///
/// The owner is old because it survived enough minors to be promoted — an
/// `arguments` object captured by a long-lived closure.
#[test]
fn old_arguments_owner_keeps_young_mapped_cell_across_copying_minor() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = super::support::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_scanners();
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let mut args = mapped_arguments(&[0.5; 8], undefined, 8);
    js_shadow_slot_set(0, ptr_bits(args as usize));
    for _ in 0..16 {
        let map = args as usize;
        let both_old = [args as usize, map as usize].iter().all(|addr| {
            matches!(
                crate::arena::classify_heap_generation(*addr),
                crate::arena::HeapGeneration::Old
            )
        });
        if both_old {
            break;
        }
        gc_collect_minor();
        args = (js_shadow_slot_get(0) & POINTER_MASK) as *mut ObjectHeader;
    }
    // The parameter map is the owner's own element words: no second object.
    let map = args as usize;
    assert!(
        [args as usize, map as usize].iter().all(|addr| matches!(
            crate::arena::classify_heap_generation(*addr),
            crate::arena::HeapGeneration::Old
        )),
        "fixture must start with an OLD owner and mapping array, or the barrier is never exercised"
    );
    let cell = crate::r#box::js_box_alloc(8.0);
    assert!(
        !matches!(
            crate::arena::classify_heap_generation(cell as usize),
            crate::arena::HeapGeneration::Old
        ),
        "fixture must start with a YOUNG cell"
    );
    js_arguments_object_map_index(args, 7, cell);
    // Only the owner is rooted (slot 0, above): the cell is reachable solely
    // through the owner's element word, exactly as a parameter cell whose frame has
    // returned.

    let trace = super::support::collect_minor_trace(GcTriggerKind::Direct);
    super::support::assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);

    let owner = (js_shadow_slot_get(0) & POINTER_MASK) as *mut ObjectHeader;
    assert_eq!(owner, args, "an old owner does not move in a minor");
    let moved_cell = test_arguments_mapped_box(owner, 7).unwrap();
    assert!(
        crate::gc::kept_in_place(moved_cell, cell as usize),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(heap_objects().contains(&moved_cell));
    assert_eq!(get(owner, "7").bits(), 8.0f64.to_bits());
    js_object_set_field_by_name(owner, key("7"), 9.0);
    assert_eq!(
        crate::r#box::js_box_get(moved_cell as *mut crate::r#box::Box),
        9.0
    );
    assert_eq!(get(owner, "7").bits(), 9.0f64.to_bits());
}

/// A define that moves element `i` to own key `i` (here a non-enumerable
/// data define) leaves the element word the hole: index `i` is then listed
/// once, with its key's attributes, and every read answers the key, never a
/// stale element word.
#[test]
fn a_define_that_moves_an_element_to_its_key_leaves_the_hole() {
    let _guard = GcTestIsolationGuard::with_realm_bootstrapped();
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let args = arguments(&[1.0, 2.0, 3.0], undefined, false);
    let descriptor = js_object_alloc_null_proto(0, 0);
    js_object_set_field_by_name(descriptor, key("value"), 7.0);
    js_object_set_field_by_name(
        descriptor,
        key("enumerable"),
        f64::from_bits(crate::value::TAG_FALSE),
    );
    js_object_define_property(
        crate::value::js_nanbox_pointer(args as i64),
        crate::value::js_nanbox_string(key("0") as i64),
        crate::value::js_nanbox_pointer(descriptor as i64),
    );
    assert_eq!(get(args, "0").bits(), 7.0f64.to_bits());
    let keys = js_object_keys(args);
    assert_eq!(
        crate::array::js_array_length(keys),
        2,
        "index 0 is non-enumerable now"
    );
    let names = js_object_get_own_property_names(crate::value::js_nanbox_pointer(args as i64));
    let names = crate::value::js_nanbox_get_pointer(names) as *const crate::array::ArrayHeader;
    let zeros = (0..crate::array::js_array_length(names))
        .filter(|&i| {
            let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            (unsafe {
                crate::string::js_string_key_bytes(crate::array::js_array_get(names, i), &mut sso)
            }) == Some(&b"0"[..])
        })
        .count();
    assert_eq!(zeros, 1, "index 0 is listed once");
}
