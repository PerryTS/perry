//! FAM-SLOT (R-DEL-HOLE): an object that keeps fixed slots
//! (`layout_desc::keeps_fixed_slots`: a family object, or one on a fill-last
//! sibling of its family) is declined by each of the three positional delete
//! lanes by that test. Its delete writes the hole into the key's own slot,
//! every other key keeps its slot and value, and the object is still told as
//! its family's (the runtime fact check's F4) with its overflow table.
use super::*;
use crate::object::delete_rest::js_object_delete_field;
use crate::object::layout_desc::{
    debug_assert_fixed_slots, keeps_fixed_slots, object_keeps_fixed_slots,
    perry_alloc_literal_layout, word_is_on_class_family,
};
use crate::object::shapes::shapes_last_key_rollback::{NamedDelete, try_delete_named_step};

/// The storage slot and slot word of each layout position of `obj`.
unsafe fn slots(obj: *const ObjectHeader) -> Vec<(u32, u64)> {
    let record = crate::object::shapes::object_shape_record(obj).expect("a shaped receiver");
    let keys = ObjectKeys::new(
        (record.keys() as usize as *const crate::ArrayHeader).cast_mut(),
        record.logical_key_count(),
    );
    let fields = (obj as *const u8).add(std::mem::size_of::<ObjectHeader>()) as *const u64;
    (0..keys.count())
        .map(|p| {
            let slot = keys.storage_slot(p);
            (slot, *fields.add(slot as usize))
        })
        .collect()
}

unsafe fn literal(class: u32) -> *mut ObjectHeader {
    crate::object::class_registry::declarations::js_register_class_declaration(
        class,
        &LITERAL_FAMILY_DECLARATION,
    );
    perry_alloc_literal_layout(std::ptr::addr_of!(LITERAL_FAMILY))
}

/// Each lane on `obj`, which keeps fixed slots: declined, nothing changed.
unsafe fn assert_lanes_decline(obj: *mut ObjectHeader) {
    assert!(object_keeps_fixed_slots(obj));
    let word = (*obj).parent_class_id;
    let before = slots(obj);
    // Lane 1, the named shape step: a middle key (the slot move) and the
    // last key (the rollback).
    for key in [&H_B, &H_D] {
        assert!(matches!(
            try_delete_named_step(obj, key.string as _),
            NamedDelete::Declined
        ));
    }
    // Lane 2, the last-added key's rollback, at each position.
    for slot in 0..before.len() as u32 {
        assert_eq!(
            crate::object::delete_last_key::try_delete_last_added_key_at(obj, slot),
            None
        );
    }
    // Lane 3, the stable tombstone lane: admitted by the object's flag.
    let gc = crate::gc::header_from_trusted_user_ptr(obj.cast()).cast_mut();
    let flags = (*gc)._reserved;
    (*gc)._reserved = flags | crate::gc::OBJ_FLAG_STABLE_TOMBSTONES;
    let short = crate::JSValue::try_short_string(b"b").expect("a short key");
    assert_eq!(
        crate::object::delete_rest::try_delete_stable_sso(obj, short),
        None
    );
    (*gc)._reserved = flags;
    assert_eq!((*obj).parent_class_id, word);
    assert_eq!(slots(obj), before);
}

#[test]
fn the_positional_delete_lanes_decline_a_family_object() {
    const CLASS: u32 = 60_303;
    crate::gc::initialize_runtime_fixture();
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let obj = literal(CLASS);
        for (key, value) in [(&H_A, 1.0), (&H_B, 2.0), (&H_C, 3.0), (&H_D, 4.0)] {
            js_object_set_field_by_name(obj, key.string as _, value);
        }
        let own = (*obj).parent_class_id;
        assert!(crate::object::layout_desc::is_family_object(obj));
        assert_lanes_decline(obj);

        // The delete itself: the hole in the key's own slot, every other slot
        // as it was, and the object is its family's with its overflow table.
        let before = slots(obj);
        assert_eq!(js_object_delete_field(obj, H_B.string as _), 1);
        let after = slots(obj);
        assert_eq!(after.len(), before.len(), "the layout keeps its keys");
        for (p, (b, a)) in before.iter().zip(&after).enumerate() {
            assert_eq!(a.0, b.0, "position {p} keeps its slot");
            if p == 1 {
                assert_eq!(a.1, crate::value::TAG_HOLE, "the deleted key's slot");
            } else {
                assert_eq!(a.1, b.1, "position {p} keeps its value");
            }
        }
        assert!(crate::object::overflow::has_overflow(obj));
        assert_ne!((*obj).parent_class_id, own, "the install shadows the word");
        assert!(word_is_on_class_family((*obj).parent_class_id, CLASS));
        assert!(!word_is_on_class_family((*obj).parent_class_id, CLASS + 1));
        assert_eq!(get(obj, &H_B), crate::value::TAG_UNDEFINED);
        assert_eq!(get(obj, &H_C), 3.0f64.to_bits());
        debug_assert_fixed_slots(obj);

        // A second delete (the last key) and a re-add: the key meets its own
        // slot again.
        assert_eq!(js_object_delete_field(obj, H_D.string as _), 1);
        js_object_set_field_by_name(obj, H_B.string as _, 9.0);
        let again = slots(obj);
        assert_eq!(again[1], (before[1].0, 9.0f64.to_bits()));
        assert_eq!(again[3], (before[3].0, crate::value::TAG_HOLE));
        assert_eq!(again[0], before[0]);
        assert_eq!(again[2], before[2]);
        assert!(word_is_on_class_family((*obj).parent_class_id, CLASS));
        debug_assert_fixed_slots(obj);
    }
}

#[test]
fn the_positional_delete_lanes_decline_a_fill_last_sibling() {
    const CLASS: u32 = 60_304;
    crate::gc::initialize_runtime_fixture();
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let obj = literal(CLASS);
        let own = (*obj).parent_class_id;
        // d past the holes, then b, a, c with a later key present: fill-last
        // steps off the family word.
        for (key, value) in [(&H_D, 4.0), (&H_B, 2.0), (&H_A, 1.0), (&H_C, 3.0)] {
            js_object_set_field_by_name(obj, key.string as _, value);
        }
        let sibling = (*obj).parent_class_id;
        assert_ne!(sibling, own);
        assert!(!crate::object::overflow::has_overflow(obj));
        assert!(
            !crate::object::layout_desc::is_family_object(obj),
            "premise: a sibling names no family descriptor"
        );
        assert!(word_is_on_class_family(sibling, CLASS));
        assert_lanes_decline(obj);

        let value_of = |obj: *mut ObjectHeader| [&H_A, &H_B, &H_C, &H_D].map(|k| get(obj, k));
        assert_eq!(value_of(obj), [1.0f64, 2.0, 3.0, 4.0].map(f64::to_bits));
        let slot_of_value = |obj: *mut ObjectHeader, v: f64| {
            slots(obj).iter().find(|s| s.1 == v.to_bits()).map(|s| s.0)
        };
        let (a, c, d) = (
            slot_of_value(obj, 1.0),
            slot_of_value(obj, 3.0),
            slot_of_value(obj, 4.0),
        );
        let b = slot_of_value(obj, 2.0).expect("b is present");
        assert_eq!(js_object_delete_field(obj, H_B.string as _), 1);
        assert!(crate::object::overflow::has_overflow(obj));
        assert!(word_is_on_class_family((*obj).parent_class_id, CLASS));
        assert_eq!(
            value_of(obj),
            [
                1.0f64.to_bits(),
                crate::value::TAG_UNDEFINED,
                3.0f64.to_bits(),
                4.0f64.to_bits()
            ]
        );
        assert_eq!(
            (
                slot_of_value(obj, 1.0),
                slot_of_value(obj, 3.0),
                slot_of_value(obj, 4.0)
            ),
            (a, c, d),
            "every other key keeps its slot"
        );
        assert!(slots(obj).contains(&(b, crate::value::TAG_HOLE)));
        debug_assert_fixed_slots(obj);
    }
}

#[test]
fn a_layout_without_optional_keys_keeps_no_fixed_slots() {
    crate::gc::initialize_runtime_fixture();
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let solid = crate::object::layout_desc::perry_alloc_layout(SOLID::desc());
        assert!(!object_keeps_fixed_slots(solid));
        let key = |name: &str| {
            crate::string::intern_ascii_literal(name.as_bytes()) as *mut crate::StringHeader
        };
        let names = ["dlane_a", "dlane_b", "dlane_c"];
        let plain = crate::object::js_object_alloc_null_proto(0, names.len() as u32);
        for (i, name) in names.iter().enumerate() {
            js_object_set_field_by_name(plain, key(name), i as f64 + 1.0);
        }
        let record = crate::object::shapes::object_shape_record(plain).unwrap();
        assert!(!keeps_fixed_slots(record));
        // The positional regime: the step compacts.
        assert!(matches!(
            try_delete_named_step(plain, key("dlane_a")),
            NamedDelete::Done(1)
        ));
        assert_eq!(js_object_get_field_by_name_f64(plain, key("dlane_b")), 2.0);
        assert_eq!(js_object_get_field_by_name_f64(plain, key("dlane_c")), 3.0);
    }
}

/// The verifier's class test (`perry_wpfacts_is_class_object`) follows a
/// literal family's object through a delete, a fill-last sibling and off the
/// family, and refuses another class.
#[test]
fn the_fact_check_knows_a_literal_family_object_with_class_id_0() {
    use crate::object::class_registry::declarations as classes;
    const CLASS: u32 = 60_305;
    /// Another class whose objects carry class id 0.
    const OTHER: u32 = 60_307;
    static OTHER_DECLARATION: classes::ClassDeclaration = classes::ClassDeclaration {
        instance_layout: std::ptr::addr_of!(LITERAL_OPTIONAL),
        ..classes::ClassDeclaration::native(&[])
    };
    use crate::wpfacts_check::perry_wpfacts_is_class_object;
    crate::gc::initialize_runtime_fixture();
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let is = |obj: *mut ObjectHeader, class: u32| {
            let value = f64::from_bits(crate::JSValue::pointer(obj.cast()).bits());
            perry_wpfacts_is_class_object(value, class as i32)
        };
        classes::js_register_class_declaration(OTHER, &OTHER_DECLARATION);
        let deleted = literal(CLASS);
        js_object_set_field_by_name(deleted, H_B.string as _, 2.0);
        assert_eq!((*deleted).class_id, 0);
        assert_eq!((is(deleted, CLASS), is(deleted, CLASS + 1)), (1, 0));
        assert_eq!(js_object_delete_field(deleted, H_B.string as _), 1);
        assert_eq!((is(deleted, CLASS), is(deleted, CLASS + 1)), (1, 0));
        assert_eq!(is(deleted, OTHER), 0);

        let sibling = literal(CLASS);
        for (key, value) in [(&H_D, 4.0), (&H_B, 2.0), (&H_A, 1.0), (&H_C, 3.0)] {
            js_object_set_field_by_name(sibling, key.string as _, value);
        }
        assert_eq!((is(sibling, CLASS), is(sibling, CLASS + 1)), (1, 0));
        assert_eq!(is(sibling, OTHER), 0);

        // An object that names no class: any literal-family class, no other.
        let plain = crate::object::js_object_alloc(0, 1);
        assert_eq!((is(plain, CLASS), is(plain, CLASS + 1)), (1, 0));
        assert_eq!(is(plain, OTHER), 1);
        assert_eq!(perry_wpfacts_is_class_object(1.0, CLASS as i32), 0);
    }
}

/// A record of a constant table whose class has a fixed layout is born on it,
/// with its values in the first slots: a delete moves no other key.
#[test]
fn a_table_record_is_born_on_its_fixed_layout() {
    use crate::array::literal_descriptor::{LiteralShape, js_value_from_literal_descriptor};
    const CLASS: u32 = 60_307;
    let scope = crate::gc::RuntimeHandleScope::new();
    unsafe {
        // Registers the class; the object itself is not used.
        let _ = scope.root_raw_mut_ptr(literal(CLASS));
        let shape = LiteralShape::on_layout(std::ptr::addr_of!(LITERAL_FAMILY), 2);
        let mut bytes = vec![7, 0, 0, 0, 0];
        for value in [1.0_f64, 2.0] {
            bytes.push(0);
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let value = js_value_from_literal_descriptor(bytes.as_ptr(), bytes.len() as u32, &shape, 1);
        let object = crate::JSValue::from_bits(value.to_bits()).as_pointer::<ObjectHeader>();
        assert!(object_keeps_fixed_slots(object));
        let born = slots(object);
        let at = |list: &[(u32, u64)], slot: u32| list.iter().find(|s| s.0 == slot).unwrap().1;
        assert_eq!(at(&born, 0), 1.0_f64.to_bits());
        assert_eq!(at(&born, 1), 2.0_f64.to_bits());
        assert!(
            born.iter()
                .all(|&(slot, word)| slot < 2 || word == crate::value::TAG_HOLE)
        );
        assert_eq!(
            js_object_delete_field(object.cast_mut(), H_A.string as _),
            1
        );
        let after = slots(object);
        assert_eq!(at(&after, 0), crate::value::TAG_HOLE);
        assert_eq!(at(&after, 1), 2.0_f64.to_bits());
    }
}
