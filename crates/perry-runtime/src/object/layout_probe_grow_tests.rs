//! The static-key store site's add past inline capacity (`ADD_GROW`,
//! `perry_store_or_put` -> `store_grown`) and the computed-key store of an
//! ordinary object through `js_dyn_index_set_strict` (the keyed probe).
use super::*;

unsafe fn atom(name: &str) -> (u64, u64) {
    let hash = crate::object::key_bytes_hash(name.as_ptr(), name.len());
    let key = crate::string::js_string_pool_atom(name.as_ptr(), name.len() as u32, hash, 0);
    (crate::JSValue::string_ptr(key).bits(), hash)
}

unsafe fn plain(fields: u32) -> *mut ObjectHeader {
    let obj = crate::object::js_object_alloc(0, fields);
    crate::object::mark_object_plain_ordinary(obj);
    obj
}

unsafe fn own_keys(obj: *mut ObjectHeader) -> Vec<u64> {
    let keys = crate::object::js_object_keys(obj);
    (0..crate::array::js_array_length(keys))
        .map(|i| crate::array::js_array_get_f64(keys, i).to_bits())
        .collect()
}

/// An add whose published edge places the key past the receiver's inline
/// slots is the probe's `ADD_GROW` (nothing changed), and the store site makes
/// that same transition with the spill grown: the receiver ends on the
/// layout the publishing receiver reached with the same adds, the key order is the
/// order of the adds, and every value reads back.
#[test]
fn store_or_put_grows_the_spill_for_a_published_edge() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let dir = crate::object::shapes::ordinary_dir_addr();
        let small = plain(1);
        let cap = crate::object::object_inline_capacity(small) as usize;
        let keys: Vec<(u64, u64)> = (0..cap + 2)
            .map(|i| atom(&format!("nxput2_grow_key_{i}")))
            .collect();
        // A receiver born on the same layout publishes every edge of the
        // chain through the complete add (which grows its spill).
        let publisher = plain(1);
        for (i, (key, _)) in keys.iter().enumerate() {
            crate::object::js_object_set_field_by_name(
                publisher,
                (*key & POINTER_MASK) as *const crate::StringHeader,
                i as f64,
            );
        }
        let bits = crate::value::js_nanbox_pointer(small as i64).to_bits();
        for (i, (key, hash)) in keys.iter().enumerate().take(cap) {
            assert_eq!(
                perry_store_or_put(dir, bits, *key, *hash, i as f64, 1),
                i as f64
            );
        }
        let (key, hash) = keys[cap];
        let before = crate::object::shapes::object_shape_stamp(small);
        assert_eq!(
            perry_probe_set(dir, bits, key, hash, cap as f64),
            write::ADD_GROW,
            "the add past capacity is the grow verdict"
        );
        assert_eq!(
            crate::object::shapes::object_shape_stamp(small).0,
            before.0,
            "the grow verdict changed nothing"
        );
        for (i, (key, hash)) in keys.iter().enumerate().skip(cap) {
            assert_eq!(
                perry_store_or_put(dir, bits, *key, *hash, i as f64, 1),
                i as f64
            );
        }
        assert_eq!(
            crate::object::shapes::object_shape_stamp(small).0,
            crate::object::shapes::object_shape_stamp(publisher).0,
            "the grown receiver took the canonical transitions"
        );
        assert_eq!(own_keys(small), own_keys(publisher));
        for (i, (key, _)) in keys.iter().enumerate() {
            let got = crate::object::js_object_get_field_by_name(
                small,
                (*key & POINTER_MASK) as *const crate::StringHeader,
            );
            assert_eq!(f64::from_bits(got.bits()), i as f64);
        }
        // An overwrite of a spilled key is the probe's own store.
        let (key, hash) = keys[cap + 1];
        assert_eq!(perry_probe_set(dir, bits, key, hash, 42.0), 1);
        let got = crate::object::js_object_get_field_by_name(
            small,
            (key & POINTER_MASK) as *const crate::StringHeader,
        );
        assert_eq!(f64::from_bits(got.bits()), 42.0);
    }
}

/// A frozen receiver's add is no grow: the probe declines and the complete
/// sloppy `[[Set]]` rejects it silently.
#[test]
fn store_or_put_frozen_receiver_is_not_grown() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let dir = crate::object::shapes::ordinary_dir_addr();
        let obj = plain(1);
        let bits = crate::value::js_nanbox_pointer(obj as i64).to_bits();
        let (k0, h0) = atom("nxput2_frozen_k0");
        let (k1, h1) = atom("nxput2_frozen_k1");
        let (k2, h2) = atom("nxput2_frozen_k2");
        perry_store_or_put(dir, bits, k0, h0, 1.0, 0);
        perry_store_or_put(dir, bits, k1, h1, 2.0, 0);
        crate::object::js_object_freeze(f64::from_bits(bits));
        assert_ne!(perry_probe_set(dir, bits, k2, h2, 3.0), write::ADD_GROW);
        assert_eq!(perry_store_or_put(dir, bits, k2, h2, 3.0, 0), 3.0);
        assert_eq!(own_keys(obj), vec![k0, k1]);
    }
}

/// `obj[key] = v` with a string key on an ordinary object
/// (`js_dyn_index_set_strict`) is the keyed store: an absent key is appended
/// to the receiver's overflow (§3.3, no transition), an own key is stored in
/// place, the key order is the order of the adds.
#[test]
fn dyn_index_set_string_key_takes_the_keyed_store() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let obj = plain(4);
        let boxed = crate::value::js_nanbox_pointer(obj as i64);
        let keys = [
            atom("nxput2_meta_initURL"),
            atom("nxput2_meta_isRSC"),
            atom("nxput2_meta_match"),
        ];
        let before = (*obj).parent_class_id;
        for (i, (key, _)) in keys.iter().enumerate() {
            crate::value::js_dyn_index_set_strict(boxed, f64::from_bits(*key), i as f64, 1);
        }
        assert_ne!(
            (*obj).parent_class_id & crate::object::overflow::SHADOW_BIT,
            0,
            "computed-key adds go to the overflow"
        );
        assert_eq!(
            (*obj).parent_class_id & !crate::object::overflow::SHADOW_BIT,
            before & !crate::object::overflow::SHADOW_BIT,
            "no layout transition"
        );
        crate::value::js_dyn_index_set_strict(boxed, f64::from_bits(keys[1].0), 7.0, 1);
        assert_eq!(own_keys(obj), keys.iter().map(|k| k.0).collect::<Vec<_>>());
        for (i, want) in [0.0, 7.0, 2.0].iter().enumerate() {
            assert_eq!(
                crate::value::js_dyn_index_get(boxed, f64::from_bits(keys[i].0)),
                *want
            );
        }
    }
}
