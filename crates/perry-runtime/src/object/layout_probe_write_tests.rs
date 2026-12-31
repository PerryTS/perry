use super::super::*;
use super::perry_hole_fill_admits;

fn append_preserves_read_probe(warm: bool) {
    let _lock = crate::gc::global_side_table_test_lock();
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _ = crate::object::js_get_global_this();
    unsafe {
        let obj = crate::object::js_object_alloc(0, 0);
        crate::object::mark_object_plain_ordinary(obj);
        for i in 0..48 {
            let name = format!("storeProbe{warm}Field{i}");
            let key = crate::string::canonical_key(name.as_bytes());
            crate::object::js_object_set_field_by_name(obj, key, i as f64);
        }
        let predecessor = record_of(test_dir(), LayoutWord((*obj).parent_class_id));
        assert!(!predecessor.is_null());
        assert_eq!((*predecessor).logical_key_count, 48);
        assert_eq!((*predecessor).probe, 0, "the final layout is cold");
        let expected_probe = if warm { probe_word(predecessor) } else { 0 };
        if warm {
            assert_ne!(expected_probe, 0, "exercise an existing read index");
        }
        let key = crate::string::canonical_key(b"storeProbeAppendWitness");
        let owner = crate::value::js_nanbox_pointer(obj as i64);
        let boxed_key = crate::value::js_nanbox_string(key as i64);
        crate::proxy::js_put_value_set(owner, boxed_key, 91.0, owner, 1);
        assert_eq!(
            (*predecessor).probe,
            expected_probe,
            "adding a key must not derive the predecessor's read index"
        );
        assert_eq!(
            crate::object::js_object_get_field_by_name_f64(obj, key),
            91.0
        );
        assert!(crate::object::obj_value_has_own_key(owner, boxed_key));
        let successor = record_of(test_dir(), LayoutWord((*obj).parent_class_id));
        assert_eq!((*successor).logical_key_count, 49);
        assert_eq!(test_list_word(obj, 48), boxed_key.to_bits());
        for i in 0..48 {
            let name = format!("storeProbe{warm}Field{i}");
            let key = crate::string::canonical_key(name.as_bytes());
            assert_eq!(
                crate::object::js_object_get_field_by_name_f64(obj, key),
                i as f64
            );
            assert_eq!(
                test_list_word(obj, i),
                crate::value::js_nanbox_string(key as i64).to_bits()
            );
        }
    }
}

#[test]
fn cold_wide_append_does_not_derive_a_read_probe() {
    append_preserves_read_probe(false);
}

#[test]
fn warm_wide_append_preserves_the_existing_read_probe() {
    append_preserves_read_probe(true);
}

/// Each hole that an object of `desc`'s layout still names, after the keys of
/// `present` were written and `change` ran: the site's question
/// ([`perry_hole_fill_admits`]) and whether the store probe makes the store.
unsafe fn hole_answers(
    desc: *const crate::object::layout_desc::PerryLayoutDesc,
    keys: [*const crate::StringHeader; 4],
    present: u32,
    change: impl Fn(*mut ObjectHeader),
) -> Vec<(bool, bool)> {
    let dir = super::super::super::ordinary_dir_addr();
    let mut out = Vec::new();
    for key in keys {
        let obj = crate::object::layout_desc::perry_alloc_layout(desc);
        for (position, key) in keys.into_iter().enumerate() {
            if present & (1 << position) != 0 {
                crate::object::js_object_set_field_by_name(obj, key, position as f64);
            }
        }
        change(obj);
        let atom = crate::string::property_atom(key);
        let (bits, hash) = (
            STRING_TAG | atom as u64,
            crate::string::property_atom_hash(atom),
        );
        let r = record_of(dir, LayoutWord((*obj).parent_class_id));
        let Ok(position) = own_position(r, bits, hash) else {
            continue;
        };
        if value_at(obj, r, position).to_bits() != TAG_HOLE {
            continue;
        }
        let list = (*r).keys as usize as *const crate::array::ArrayHeader;
        let slot = crate::object::key_attrs::key_storage_slot(list, position);
        let asked = perry_hole_fill_admits(obj, r, slot) == 1;
        let stored = perry_probe_set(dir, POINTER_TAG | obj as u64, bits, hash, 9.0) == 1;
        out.push((asked, stored));
    }
    out
}

/// The site's leaf agrees with the store probe on every presence pattern of a
/// plain object, and admits nothing on an object that takes no plain add.
#[test]
fn the_site_fills_the_holes_the_store_probe_fills() {
    crate::gc::initialize_runtime_fixture();
    let _still = crate::gc::GcSuppressScope::new();
    let (descs, keys) = crate::object::runtime_layouts::hole_tests::hole_layouts();
    let (mut filled, mut refused) = (0, 0);
    for desc in descs {
        for present in 0..16 {
            unsafe {
                for (asked, stored) in hole_answers(desc, keys, present, |_| ()) {
                    assert_eq!(asked, stored, "{:#x} {present:#b}", (*desc).family);
                    filled += u32::from(asked);
                    refused += u32::from(!asked);
                }
                let closed = hole_answers(desc, keys, present, |obj| {
                    crate::object::js_object_prevent_extensions(crate::js_nanbox_pointer(
                        obj as i64,
                    ));
                });
                assert!(closed.iter().all(|a| *a == (false, false)), "{present:#b}");
                // A key past the layout moves the key order to the overflow.
                let ordered = hole_answers(desc, keys, present, |obj| {
                    let name = b"holes_past";
                    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
                    crate::object::js_object_set_field_by_name(obj, key, 1.0);
                });
                assert!(ordered.iter().all(|a| !a.0), "{present:#b}");
            }
        }
    }
    assert!(
        filled > 0 && refused > 0,
        "{filled} filled, {refused} refused"
    );
}
