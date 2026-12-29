//! DYNP2 step 3 (ENUM PR1, PR2, PR3): the record's ENUM facts byte and the paths that
//! read it.
use super::*;

fn key(name: &[u8]) -> *mut crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

unsafe fn names(arr: *mut ArrayHeader) -> Vec<String> {
    (0..crate::array::js_array_length(arr))
        .map(|i| {
            let v = crate::array::js_array_get(arr, i);
            let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            String::from_utf8(
                crate::string::js_string_key_bytes(v, &mut sso)
                    .expect("a string key")
                    .to_vec(),
            )
            .unwrap()
        })
        .collect()
}

#[test]
fn enum_facts_are_minted_with_the_record_and_follow_attribute_changes() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        // A literal birth (an immutable key prefix); a key added one by one
        // stays on the dynamic list, which never carries ENUM facts.
        let packed = b"efk_a\0efk_b\0efk_c";
        let obj = crate::object::js_object_alloc_with_shape(
            0x0E4F_0001,
            3,
            packed.as_ptr(),
            packed.len() as u32,
        );
        for (i, n) in [&b"efk_a"[..], b"efk_b", b"efk_c"].iter().enumerate() {
            crate::object::js_object_set_field_by_name(obj, key(n), i as f64);
        }
        let record = crate::object::shapes::object_shape_record(obj).expect("a record");
        let facts = record.enum_facts();
        assert_eq!(
            facts & crate::object::shapes::shapes_store::EF_PLAIN,
            crate::object::shapes::shapes_store::EF_PLAIN,
            "three plain keys: {facts:#x}"
        );
        assert_ne!(
            facts & crate::object::shapes::shapes_store::EF_SLOTS,
            0,
            "{facts:#x}"
        );
        // The facts byte sits beside the family index and leaves it alone.
        assert_eq!(record.family_desc_index_plus_one(), 0);
        let plain = own_enumerable_keys(obj).expect("plain front path");
        assert_eq!(names(plain), ["efk_a", "efk_b", "efk_c"]);
        let (k0, fact, n) = keys_in_place(obj, record).expect("in place");
        assert_eq!(k0 as u64, record.keys());
        assert_eq!(n, 3);
        assert_eq!(fact as u32, (*obj).parent_class_id);
        // R4: key position `i` is inline slot `i` (EF_SLOTS, no accessor).
        assert_ne!(fact & FACT_SLOTS, 0);
        assert_eq!((fact >> 32) & (FACT_N_LIMIT - 1), 3);
        for i in 0..3u32 {
            assert_eq!(crate::layout_slot::slot_get(obj, i), f64::from(i).to_bits());
        }
        // A non-enumerable key publishes a new record with its own byte.
        crate::object::set_property_attrs(
            obj as usize,
            "efk_b".into(),
            crate::object::PropertyAttrs::new(true, false, true),
        );
        let record = crate::object::shapes::object_shape_record(obj).expect("a record");
        assert_eq!(
            record.enum_facts() & crate::object::shapes::shapes_store::EF_ALL_ENUM,
            0,
            "a non-enumerable key clears EF_ALL_ENUM"
        );
        assert!(keys_in_place(obj, record).is_none());
        let filtered = own_enumerable_keys(obj).expect("the attributed copy");
        assert_eq!(names(filtered), ["efk_a", "efk_c"]);
    }
}

/// Design risk (1): the in-place loop's liveness is one word compare, so a
/// layout word must never come back to an object while a loop holds it.
/// Delete a key mid-loop (the receiver moves off `W0`), collect fully so the
/// record of `W0` is pruned, mint many shapes (and re-add the key): the
/// receiver never carries `W0` again, so the loop's fact never answers a
/// stale key.
#[test]
fn a_pruned_loop_word_is_never_reissued_to_the_receiver() {
    let _guard = crate::gc::CopyingNurseryTestGuard::new(0);
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    unsafe {
        let scope = crate::gc::RuntimeHandleScope::new();
        let packed = b"efp_a\0efp_b\0efp_c";
        let obj = crate::object::js_object_alloc_with_shape(
            0x0E4F_0002,
            3,
            packed.as_ptr(),
            packed.len() as u32,
        );
        for (i, n) in [&b"efp_a"[..], b"efp_b", b"efp_c"].iter().enumerate() {
            crate::object::js_object_set_field_by_name(obj, key(n), i as f64);
        }
        let h = scope.root_raw_mut_ptr(obj);
        let record = crate::object::shapes::object_shape_record(obj).expect("a record");
        let (k0, fact, n) = keys_in_place(obj, record).expect("in place");
        assert_eq!(n, 3);
        let k0h = scope.root_raw_mut_ptr(k0);
        let w0 = fact as u32;
        let bits = |o: *mut ObjectHeader| JSValue::object_ptr(o as *mut u8).bits();
        let kb = JSValue::string_ptr(key(b"efp_b")).bits();
        assert!(key_live_by_fact(
            bits(h.with_mut_ptr(|o| o)),
            kb,
            1,
            fact as u64
        ));
        h.with_mut_ptr(|o| crate::object::js_object_delete_field(o, key(b"efp_b")));
        let check = |when: &str| {
            let o = h.with_mut_ptr(|o: *mut ObjectHeader| o);
            assert_ne!((*o).parent_class_id, w0, "{when}: W0 back on the receiver");
            for i in 0..3 {
                let kw = k0h.with_mut_ptr(|a: *mut ArrayHeader| crate::array::js_array_get(a, i));
                assert!(
                    !key_live_by_fact(bits(o), kw.bits(), i, fact as u64),
                    "{when}: key {i} answered live by a stale word"
                );
            }
        };
        check("after delete");
        crate::gc::js_gc_collect();
        crate::gc::js_gc_collect();
        check("after prune");
        for i in 0..400u32 {
            let other = crate::object::js_object_alloc(0, 4);
            let name = format!("efp_n{}", i % 50);
            crate::object::js_object_set_field_by_name(other, key(name.as_bytes()), 1.0);
            crate::object::js_object_set_field_by_name(other, key(b"efp_a"), 1.0);
            if i % 3 == 0 {
                crate::object::js_object_set_field_by_name(other, key(b"efp_c"), 1.0);
            }
        }
        h.with_mut_ptr(|o| crate::object::js_object_set_field_by_name(o, key(b"efp_b"), 7.0));
        check("after re-add");
        crate::gc::js_gc_collect();
        check("after second collection");
    }
}

/// ENUM PR2 (R3): a positional record with a non-enumerable key gives the
/// loop `K0` in place under a masked fact; the mask has the key's bit clear,
/// and the masked fact answers liveness as a layout fact (the word).
#[test]
fn a_non_enumerable_key_masks_the_in_place_keys() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let packed = b"efm_a\0efm_b\0efm_c";
        let obj = crate::object::js_object_alloc_with_shape(
            0x0E4F_0003,
            3,
            packed.as_ptr(),
            packed.len() as u32,
        );
        for (i, n) in [&b"efm_a"[..], b"efm_b", b"efm_c"].iter().enumerate() {
            crate::object::js_object_set_field_by_name(obj, key(n), i as f64);
        }
        crate::object::set_property_attrs(
            obj as usize,
            "efm_b".into(),
            crate::object::PropertyAttrs::new(true, false, true),
        );
        let record = crate::object::shapes::object_shape_record(obj).expect("a record");
        let facts = record.enum_facts();
        assert_ne!(
            facts & crate::object::shapes::shapes_store::EF_SLOTS,
            0,
            "{facts:#x}"
        );
        let mut mask: i64 = -7;
        let (k0, fact, n) = keys_in_place_masked(obj, record, &mut mask).expect("masked in place");
        assert_eq!(k0 as u64, record.keys());
        assert_eq!(n, 3);
        assert_ne!(fact & FACT_MASKED, 0);
        assert_ne!(
            fact & FACT_SLOTS,
            0,
            "a masked fact of a slot record reads by position"
        );
        assert!(!fact_is_table(fact));
        assert_eq!(
            mask & ((1 << MASK_OFFSET_SHIFT) - 1),
            0b101,
            "efm_b is not enumerable"
        );
        // The attributed list keeps its attribute slot before the elements.
        assert_ne!(mask >> MASK_OFFSET_SHIFT, 0);
        assert_eq!(fact as u32, (*obj).parent_class_id);
        let bits = JSValue::object_ptr(obj as *mut u8).bits();
        let kc = JSValue::string_ptr(key(b"efm_c")).bits();
        assert!(key_live_by_fact(bits, kc, 2, fact));
        // The snapshot copy (Object.keys) takes the positional rule.
        let (copy, sfact) = keys_of_record(obj, record).expect("positional copy");
        assert_eq!(names(copy), ["efm_a", "efm_c"]);
        assert_eq!(
            (sfact >> 32) & (FACT_N_LIMIT - 1),
            1,
            "prefix ends at efm_b"
        );
        // A delete moves the word: the masked fact no longer answers.
        crate::object::js_object_delete_field(obj, key(b"efm_c"));
        assert!(!key_live_by_fact(bits, kc, 2, fact));
    }
}

/// R4 reads `o[k]` from slot `i` with no test of the slot word: a slot of a
/// visited key holds the hole only after a delete, and a delete takes the
/// receiver off the fact's word for good (the first delete moves it; later
/// ones may keep the new word, never return to the fact's). 17 keys take
/// every delete lane: the tombstone publish and, at the last live key, the
/// stable-tombstone squeeze.
#[test]
fn a_delete_moves_the_word_of_a_slots_fact() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let names: Vec<String> = (0..17).map(|i| format!("ew{i}")).collect();
        let packed = names.join("\0");
        let obj = crate::object::js_object_alloc_with_shape(
            0x0E4F_0003,
            17,
            packed.as_ptr(),
            packed.len() as u32,
        );
        for (i, n) in names.iter().enumerate() {
            crate::object::js_object_set_field_by_name(obj, key(n.as_bytes()), i as f64);
        }
        let record = crate::object::shapes::object_shape_record(obj).expect("a record");
        let (_, fact, n) = keys_in_place(obj, record).expect("in place");
        assert_eq!(n, 17);
        assert_ne!(fact & FACT_SLOTS, 0);
        for n in &names {
            crate::object::js_object_delete_field(obj, key(n.as_bytes()));
            assert_ne!(
                (*obj).parent_class_id,
                fact as u32,
                "after delete {n} the receiver is on the fact's word"
            );
        }
    }
}

/// A loop masks the absent keys of a layout in place also when a key is not
/// stored in the slot of its position (#14976).
#[test]
fn absent_keys_of_permuted_slots_mask_the_in_place_keys() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        // Keys 0 and 2 can be absent; b and d are written first and in order.
        for present in [0b1010u32, 0b1011, 0b1110, 0b1111] {
            let obj = crate::object::runtime_layouts::hole_tests::permuted_object(present);
            let record = crate::object::shapes::object_shape_record(obj).expect("a record");
            let mut mask = -7i64;
            let (keys, fact, n) =
                keys_in_place_masked(obj, record, &mut mask).expect("masked in place");
            assert_eq!(keys as u64, record.keys(), "{present:#b}: not a copy");
            assert_ne!(fact & FACT_MASKED, 0);
            assert_eq!(n, 4);
            assert_eq!(mask & ((1 << MASK_OFFSET_SHIFT) - 1), i64::from(present));
        }
    }
}
