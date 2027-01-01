use super::spread::{
    js_object_literal_store, js_object_rest_keys, js_object_spread_fresh_leading,
    js_object_spread_keys,
};
use super::*;

unsafe fn object(entries: &[(&str, f64)]) -> f64 {
    let obj = js_object_alloc_plain(entries.len() as u32);
    for &(name, value) in entries {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        js_object_set_field_by_name(obj, key, value);
    }
    crate::value::js_nanbox_pointer(obj as i64)
}

unsafe fn receiver(value: f64) -> *mut ObjectHeader {
    crate::value::js_nanbox_get_pointer(value) as *mut ObjectHeader
}

unsafe fn get(value: f64, name: &str) -> f64 {
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    f64::from_bits(js_object_get_field_by_name(receiver(value), key).bits())
}

fn empty_prefix() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

#[test]
fn spread_tail_retains_the_confirmed_image_key_in_its_shape_owner() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    #[repr(C, align(8))]
    struct Image {
        gc: crate::gc::GcHeader,
        string: crate::StringHeader,
        bytes: [u8; 8],
        // The atom-hash trailer every program literal image carries.
        hash: u64,
    }
    static IMAGE: Image = Image {
        gc: crate::gc::GcHeader {
            obj_type: crate::gc::GC_TYPE_STRING,
            gc_flags: crate::gc::GC_FLAG_MARKED
                | crate::gc::GC_FLAG_PINNED
                | crate::gc::GC_FLAG_INTERNED,
            _reserved: 0x494d,
            size: crate::string::image_string_gc_size(6) as u32,
        },
        string: crate::StringHeader {
            utf16_len: 6,
            byte_len: 6,
            capacity: 6,
            refcount: 0,
            flags: crate::string::STRING_FLAG_WTF8_VALIDATED,
        },
        bytes: *b"xkey_1\0\0",
        hash: 0,
    };
    // The key must be longer than an inline short string: those are canonical
    // immediates in the shape owner and have no image spelling to retain.
    unsafe {
        let source = object(&[("xkey_1", 3.0), ("y", 5.0), ("z", 7.0)]);
        let result = js_object_spread_fresh_leading(empty_prefix(), source, 0);
        let id = shapes::object_shape_stamp(receiver(result));
        let record = shapes::shape_record_for_word(id).unwrap();
        let key = crate::JSValue::string_ptr(&IMAGE.string as *const _ as *mut _);
        assert_eq!(record.plain_own_identity_slot(key.bits()), None);
        js_object_literal_define(result, f64::from_bits(key.bits()), 9.0);
        assert_eq!(record.plain_own_identity_slot(key.bits()), Some(0));
        assert_eq!(shapes::object_shape_stamp(receiver(result)), id);
        assert_eq!(record.summary(), 0);
        assert_eq!(get(result, "xkey_1"), 9.0);
        assert_eq!(get(result, "y"), 5.0);
        assert_eq!(get(result, "z"), 7.0);
        assert_eq!(get(source, "xkey_1"), 3.0);
    }
}

#[test]
fn spread_birth_reuses_shape_and_keeps_all_values_inline() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let names: Vec<String> = (0..40).map(|i| format!("spread_{i}")).collect();
        let entries: Vec<(&str, f64)> = names
            .iter()
            .enumerate()
            .map(|(i, s)| (s.as_str(), i as f64))
            .collect();
        let source = object(&entries);
        let a = js_object_spread_fresh_leading(empty_prefix(), source, 0);
        let b = js_object_spread_fresh_leading(empty_prefix(), source, 0);
        assert_ne!(a.to_bits(), b.to_bits());
        assert_eq!(
            shapes::object_shape_stamp(receiver(a)),
            shapes::object_shape_stamp(receiver(b))
        );
        assert_eq!(object_live_slot_count(receiver(b)), 40);
        for &(name, value) in &entries {
            assert_eq!(get(b, name), value);
        }
        assert_eq!(
            shapes::shape_record_for_word(shapes::object_shape_stamp(receiver(b)))
                .unwrap()
                .summary(),
            0
        );
    }
}

#[test]
fn spread_prefix_overlap_keeps_order_and_overwrites_source_slots() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let prefix = object(&[("before", 1.0), ("shared", 2.0)]);
        let source = object(&[("shared", 3.0), ("after", 4.0)]);
        for _ in 0..2 {
            let result = js_object_spread_fresh(prefix, source, 0);
            assert_eq!(get(result, "before"), 1.0);
            assert_eq!(get(result, "shared"), 3.0);
            assert_eq!(get(result, "after"), 4.0);
            let keys = object_keys(receiver(result));
            assert_eq!(keys.count(), 3);
            for (slot, name) in ["before", "shared", "after"].iter().enumerate() {
                assert!(crate::string::js_string_key_matches_bytes(
                    keys.get(slot as u32),
                    name.as_bytes()
                ));
            }
        }
        assert_eq!(get(prefix, "shared"), 2.0);
    }
}

#[test]
fn spread_frozen_source_births_default_writable_attributes() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let source = object(&[("x", 3.0), ("y", 5.0)]);
        js_object_freeze(source);
        let result = js_object_spread_fresh_leading(empty_prefix(), source, 0);
        let record =
            shapes::shape_record_for_word(shapes::object_shape_stamp(receiver(result))).unwrap();
        assert_eq!(record.summary(), 0);
        let key = crate::string::js_string_from_bytes(b"x".as_ptr(), 1);
        js_object_set_field_by_name(receiver(result), key, 9.0);
        assert_eq!(get(result, "x"), 9.0);
        assert_eq!(get(source, "x"), 3.0);
    }
}

#[test]
fn spread_number_copy_refuses_a_generalized_source_shape() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let source = object(&[("number_copy_x", 3.0), ("number_copy_y", 5.0)]);
        let first = js_object_spread_fresh_leading(empty_prefix(), source, 0);
        let second = js_object_spread_fresh_leading(empty_prefix(), source, 0);
        let record =
            shapes::shape_record_for_word(shapes::object_shape_stamp(receiver(second))).unwrap();
        assert_eq!(field_rep::slot_rep(record.rep(), 0), field_rep::REP_F64);
        assert_eq!(get(second, "number_copy_x"), 3.0);
        let child = object(&[("value", 17.0)]);
        let key = crate::string::js_string_from_bytes(b"number_copy_x".as_ptr(), 13);
        js_object_set_field_by_name(receiver(source), key, child);
        let third = js_object_spread_fresh_leading(empty_prefix(), source, 0);
        assert_eq!(get(third, "number_copy_x").to_bits(), child.to_bits());
        assert_eq!(get(third, "number_copy_y"), 5.0);
        assert_eq!(get(first, "number_copy_x"), 3.0);
    }
}

unsafe fn has_meta(value: f64) -> bool {
    !(*crate::meta_slot_of!(crate::meta_obj_runtime_born!(receiver(value)))).is_null()
}

unsafe fn keyed(prefix: &str, n: usize) -> Vec<(String, f64)> {
    (0..n).map(|i| (format!("{prefix}{i}"), i as f64)).collect()
}

unsafe fn object_of(entries: &[(String, f64)]) -> f64 {
    let pairs: Vec<(&str, f64)> = entries.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    object(&pairs)
}

/// `{...src, x, y}`: the spread result is born with room for the two later
/// keys, so defining them fills inline slots and hangs no meta record (no
/// spill array) on the object. Cold birth first, then the learned edge.
#[test]
fn spread_with_later_keys_is_born_wide_enough_to_hold_them() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let entries = keyed("born_wide_", 5);
        for _ in 0..2 {
            let source = object_of(&entries);
            let result = js_object_spread_fresh_leading(empty_prefix(), source, 2);
            assert!(object_inline_capacity(receiver(result)) >= 7);
            for (i, name) in ["born_wide_x", "born_wide_y"].iter().enumerate() {
                let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
                js_object_set_field_by_name(receiver(result), key, 10.0 + i as f64);
            }
            assert!(!has_meta(result), "a later literal key spilled");
            assert_eq!(object_keys(receiver(result)).count(), 7);
            assert_eq!(get(result, "born_wide_4"), 4.0);
            assert_eq!(get(result, "born_wide_y"), 11.0);
        }
        // With a prefix: `{p, ...src, z}`.
        for _ in 0..2 {
            let prefix = object(&[("born_wide_p", 9.0)]);
            let source = object_of(&entries);
            let result = super::spread::js_object_spread_fresh(prefix, source, 1);
            assert!(object_inline_capacity(receiver(result)) >= 7);
            let key = crate::string::js_string_from_bytes(b"born_wide_z".as_ptr(), 11);
            js_object_set_field_by_name(receiver(result), key, 3.0);
            assert!(!has_meta(result), "a later literal key spilled");
            assert_eq!(get(result, "born_wide_p"), 9.0);
            assert_eq!(get(result, "born_wide_z"), 3.0);
        }
    }
}

/// `s = {...g, x}` then `v = {...g}; v.x = 7` (NXJSON1): both copies start on
/// `g`'s layout word, so the key-add edge `s` learns for `x` is the one `v`
/// takes. The edge names `x`'s slot inline only if every object of that word
/// has room for it: `v` reads `x` back, not the word past its allocation. The
/// same for a source whose last keys are spilled.
#[test]
fn spread_tail_room_is_part_of_the_copy_layout_bound() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let set = |value: f64, name: &str, v: f64| {
            js_object_set_field_by_name(receiver(value), key_ptr(name), v);
        };
        let inline_source = object_of(&keyed("room_inline_", 2));
        let spilled = js_object_alloc_plain(2);
        for i in 0..3 {
            let name = format!("room_spilled_{i}");
            js_object_set_field_by_name(spilled, key_ptr(&name), i as f64);
        }
        let spilled_source = crate::value::js_nanbox_pointer(spilled as i64);
        for (source, x) in [
            (inline_source, "room_inline_x"),
            (spilled_source, "room_spilled_x"),
        ] {
            let wide = js_object_spread_fresh_leading(empty_prefix(), source, 2);
            set(wide, x, 1.0);
            let narrow = js_object_spread_fresh_leading(empty_prefix(), source, 0);
            set(narrow, x, 7.0);
            for (copy, value) in [(wide, 1.0), (narrow, 7.0)] {
                let object = receiver(copy);
                assert!(object_live_slot_count(object) <= object_inline_capacity(object));
                assert_eq!(get(copy, x), value);
            }
        }
    }
}

/// `st = {...st, a: i, b: i}` in a loop (SPREADQ): the tail keys redefine
/// keys the source already has, so the room the result reserves for them is
/// still free on the next copy. The bound is `max(source bound, keys + tail)`:
/// the first copy mints the word with room for the tail, every later copy
/// reuses that word at the same width. A source wider than its keys plus the
/// tail keeps its width and its word (no shrink, no publish).
#[test]
fn self_spread_loop_keeps_one_bound_and_one_word() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let mut s = object_of(&keyed("self_loop_", 4));
        let mut step_one = None;
        for i in 0..1000 {
            s = js_object_spread_fresh_leading(empty_prefix(), s, 2);
            js_object_set_field_by_name(receiver(s), key_ptr("self_loop_0"), i as f64);
            js_object_set_field_by_name(receiver(s), key_ptr("self_loop_1"), -(i as f64));
            assert_eq!(object_inline_capacity(receiver(s)), 6, "step {i}");
            let word = shapes::object_shape_stamp(receiver(s));
            match step_one {
                None => step_one = Some(word),
                Some(first) => assert_eq!(word, first, "step {i} minted a new word"),
            }
        }
        assert_eq!(object_keys(receiver(s)).count(), 4);
        assert_eq!(get(s, "self_loop_0"), 999.0);
        assert_eq!(get(s, "self_loop_1"), -999.0);
        assert_eq!(get(s, "self_loop_3"), 3.0);
        // The wide source (bound 6, 4 keys) with tail 1: same width, same word.
        let narrow = js_object_spread_fresh_leading(empty_prefix(), s, 1);
        assert_eq!(object_inline_capacity(receiver(narrow)), 6);
        assert_eq!(
            shapes::object_shape_stamp(receiver(narrow)),
            shapes::object_shape_stamp(receiver(s))
        );
        js_object_set_field_by_name(receiver(narrow), key_ptr("self_loop_x"), 7.0);
        assert!(!has_meta(narrow), "the tail key spilled");
        assert_eq!(get(narrow, "self_loop_x"), 7.0);
        assert_eq!(get(narrow, "self_loop_2"), 2.0);
    }
}

/// `Object.assign({}, src)`: the fresh target is born at the source's key
/// count, so the copy spills nothing; a source the shape does not answer for
/// (a number) gets the empty literal's width and copies nothing.
#[test]
fn assign_into_a_fresh_target_is_born_with_the_source_width() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        for n in [1usize, 5, 8, 40] {
            let entries = keyed("assign_fresh_", n);
            let source = object_of(&entries);
            let result = super::assign::js_object_assign_fresh(source);
            assert!(object_inline_capacity(receiver(result)) as usize >= n);
            assert!(!has_meta(result), "the copy of {n} keys spilled");
            assert_eq!(object_keys(receiver(result)).count() as usize, n);
            for (k, v) in &entries {
                assert_eq!(get(result, k), *v);
            }
        }
        let result = super::assign::js_object_assign_fresh(7.0);
        assert_eq!(
            object_inline_capacity(receiver(result)) as usize,
            INLINE_SLOT_FLOOR
        );
        assert!(
            object_keys(receiver(result)).is_null() || object_keys(receiver(result)).count() == 0
        );
    }
}

/// `Object.assign({}, src)` of a plain source is the copy a spread makes: the
/// same layout, each value in the slot the source has it in. A source with
/// an own `__proto__` key keeps the stores one by one, which do not define it.
#[test]
fn assign_into_a_fresh_target_takes_the_layout_of_a_plain_source() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        for n in [1usize, 6, 40] {
            let entries = keyed("assign_layout_", n);
            let source = object_of(&entries);
            let copy = super::assign::js_object_assign_fresh(source);
            let spread = js_object_spread_fresh_leading(empty_prefix(), source, 0);
            assert_ne!(copy.to_bits(), source.to_bits());
            assert_eq!(
                shapes::object_shape_stamp(receiver(copy)),
                shapes::object_shape_stamp(receiver(spread)),
                "{n} keys"
            );
            js_object_set_field_by_name(receiver(copy), key_ptr("assign_layout_0"), 77.0);
            assert_eq!(get(source, "assign_layout_0"), entries[0].1);
        }
        let own = object(&[("a", 1.0)]);
        let proto = f64::from_bits(crate::JSValue::string_ptr(key_ptr("__proto__")).bits());
        assert!(
            crate::proxy::create_data_property(own, proto, 5.0),
            "premise: the key was defined"
        );
        assert_eq!(object_keys(receiver(own)).count(), 2, "premise: an own key");
        let copy = super::assign::js_object_assign_fresh(own);
        let keys = object_keys(receiver(copy));
        assert_eq!(keys.count(), 1, "the copy has no own `__proto__`");
        assert_eq!(get(copy, "a"), 1.0);
    }
}

/// Stores into a target that is there already: a present key keeps its place,
/// a new one follows in the order of the source, and the target may be the
/// source itself.
#[test]
fn assign_onto_a_plain_target_keeps_the_order_of_its_keys() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let target = object(&[("assign_b", 1.0), ("assign_z", 2.0)]);
        let source = object(&[("assign_a", 3.0), ("assign_z", 4.0), ("assign_c", 5.0)]);
        assert_eq!(
            js_object_assign_one(target, source).to_bits(),
            target.to_bits()
        );
        js_object_assign_one(target, target);
        let keys = object_keys(receiver(target));
        let mut short = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let names: Vec<Vec<u8>> = (0..keys.count())
            .map(|at| {
                crate::string::js_string_key_bytes(keys.get(at), &mut short)
                    .unwrap()
                    .to_vec()
            })
            .collect();
        assert_eq!(names, [b"assign_b", b"assign_z", b"assign_a", b"assign_c"]);
        for (name, value) in [("assign_b", 1.0), ("assign_z", 4.0), ("assign_a", 3.0)] {
            assert_eq!(get(target, name), value);
        }
        assert_eq!(get(source, "assign_z"), 4.0);
    }
}

unsafe fn key_of(name: &str) -> *const crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

/// A layout key with a runtime-internal name (`__perry_ctor_caps` written
/// by user code): the record's birth facts carry `ENUM_INTERNAL_KEY`, so the
/// same-layout copy refuses and the generic spread decides which keys the
/// result owns (enumeration's internal-name rule). The verbatim copy would
/// hand the result the source's own layout word, hidden key included,
/// without asking that rule.
#[test]
fn layout_internal_name_refuses_the_same_layout_copy() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let source = object(&[("a", 1.0), ("__perry_ctor_caps", 5.0), ("b", 2.0)]);
        let src = receiver(source);
        assert!(overflow::table(src).is_null());
        let record = shapes::shape_record_for_word(shapes::object_shape_stamp(src)).unwrap();
        assert_eq!(record.logical_key_count(), 3);
        assert_ne!(record.enum_bits() & key_attrs::ENUM_INTERNAL_KEY, 0);
        assert_eq!(get(source, "__perry_ctor_caps"), 5.0);
        let result = js_object_spread_fresh_leading(empty_prefix(), source, 0);
        assert_ne!(
            shapes::object_shape_stamp(receiver(result)),
            shapes::object_shape_stamp(src)
        );
        assert_eq!(get(result, "a"), 1.0);
        assert_eq!(get(result, "b"), 2.0);
    }
}

/// The table copy admits only plain enumerable string entries: a
/// non-enumerable table entry makes `plain_enumerable_strings` refuse, so
/// the spread result does not own it.
#[test]
fn table_non_enumerable_entry_refuses_the_table_copy() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let obj = js_object_alloc_plain(0);
        overflow::insert(obj, key_of("plain"), 1.0f64.to_bits(), 0);
        assert!(overflow::plain_enumerable_strings(overflow::table(obj)).is_some());
        overflow::insert(
            obj,
            key_of("hidden"),
            2.0f64.to_bits(),
            key_attrs::ENTRY_NON_ENUMERABLE,
        );
        assert!(overflow::plain_enumerable_strings(overflow::table(obj)).is_none());
        let source = crate::value::js_nanbox_pointer(obj as i64);
        let result = js_object_spread_fresh_leading(empty_prefix(), source, 0);
        assert_eq!(get(result, "plain"), 1.0);
        assert_eq!(get(result, "hidden").to_bits(), crate::value::TAG_UNDEFINED);
    }
}

unsafe fn hash_of(atom: *const crate::StringHeader) -> u64 {
    crate::string::property_atom_hash(atom)
}

/// The summary answer of `plain_enumerable_strings` (DYNKEYS R1) holds for a
/// table written only by the plain append, and each other writer takes it
/// away: the general insert ORs `TABLE_KEY_HIDDEN` (a runtime-internal name
/// is not the result's own key), an attribute write ORs its entry summary
/// (a non-enumerable entry is not copied).
#[test]
fn table_summary_answers_only_for_plain_appends() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let obj = js_object_alloc_plain(0);
        let t = overflow::home::reserve_in::<false>(obj as usize);
        for (i, name) in ["a", "b", "c"].into_iter().enumerate() {
            let atom = crate::string::property_atom(key_of(name));
            let key = crate::JSValue::string_ptr(atom as *mut _).bits();
            overflow::append_plain(t, key, hash_of(atom), (i as f64).to_bits());
        }
        assert_eq!((*t).summary & key_attrs::TABLE_KEY_HIDDEN, 0);
        assert_eq!(
            overflow::plain_enumerable_strings(t),
            Some((*t).fixed_prefix)
        );
        // An attribute write: the scan refuses the non-enumerable entry.
        overflow::set_entry_attrs(
            obj,
            t,
            (*t).fixed_prefix + 1,
            key_attrs::ENTRY_NON_ENUMERABLE,
        );
        assert!(overflow::plain_enumerable_strings(t).is_none());
        // The general insert of an internal name.
        let obj = js_object_alloc_plain(0);
        let t = overflow::home::reserve_in::<false>(obj as usize);
        let atom = crate::string::property_atom(key_of("a"));
        let key = crate::JSValue::string_ptr(atom as *mut _).bits();
        overflow::append_plain(t, key, hash_of(atom), 1.0f64.to_bits());
        assert!(overflow::plain_enumerable_strings(t).is_some());
        overflow::insert(obj, key_of("__perry_ctor_caps"), 2.0f64.to_bits(), 0);
        let t = overflow::table(obj);
        assert_ne!((*t).summary & key_attrs::TABLE_KEY_HIDDEN, 0);
        assert!(overflow::plain_enumerable_strings(t).is_none());
    }
}

/// A table past the hash-index threshold (capacity >= 8) is cloned with its
/// index: every key of the copy is found by lookup.
#[test]
fn table_copy_carries_the_hash_index() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let obj = js_object_alloc_plain(0);
        let names: Vec<String> = (0..24).map(|i| format!("hk{i}")).collect();
        for (i, n) in names.iter().enumerate() {
            overflow::insert(obj, key_of(n), (i as f64).to_bits(), 0);
        }
        let t = overflow::table(obj);
        assert!(!t.is_null() && (*t).index_capacity != 0);
        let source = crate::value::js_nanbox_pointer(obj as i64);
        let result = js_object_spread_fresh_leading(empty_prefix(), source, 0);
        let rt = overflow::table(receiver(result));
        assert!(!rt.is_null() && rt != t);
        for (i, n) in names.iter().enumerate() {
            assert_eq!(get(result, n), i as f64, "{n}");
        }
    }
}

#[test]
fn spread_of_a_non_extensible_source_is_extensible() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let source = object(&[("x", 7.0)]);
        js_object_prevent_extensions(source);
        let result = js_object_spread_fresh_leading(empty_prefix(), source, 0);
        let truthy = |v: f64| crate::value::js_is_truthy(v) != 0;
        assert!(!truthy(js_object_is_extensible(source)));
        assert!(truthy(js_object_is_extensible(result)));
        assert_eq!(get(result, "x"), 7.0);
    }
}

/// A source whose keys run past its inline slots (2 inline, 10 keys): every
/// value of the copy is inline, a heap value among them, and a store into the
/// copy leaves the source's spill untouched.
#[test]
fn spread_of_a_spilled_source_is_born_wide() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let names: Vec<String> = (0..10).map(|i| format!("spilled_{i}")).collect();
        let src = js_object_alloc_plain(2);
        for (i, name) in names.iter().enumerate() {
            let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            js_object_set_field_by_name(src, key, i as f64);
        }
        let text = crate::string::js_string_from_bytes(b"heap-value".as_ptr(), 10);
        let heap = f64::from_bits(crate::JSValue::string_ptr(text).bits());
        let key = crate::string::js_string_from_bytes(names[9].as_ptr(), names[9].len() as u32);
        js_object_set_field_by_name(src, key, heap);
        let source = crate::value::js_nanbox_pointer(src as i64);
        let record = shapes::shape_record_for_word(shapes::object_shape_stamp(src)).unwrap();
        assert!(record.logical_key_count() > record.live_inline_slot_count());
        let result = js_object_spread_fresh_leading(empty_prefix(), source, 0);
        assert!(!has_meta(result), "the copy spilled");
        for (i, name) in names.iter().enumerate().take(9) {
            assert_eq!(get(result, name), i as f64);
        }
        assert_eq!(get(result, &names[9]).to_bits(), heap.to_bits());
        let key = crate::string::js_string_from_bytes(names[5].as_ptr(), names[5].len() as u32);
        js_object_set_field_by_name(receiver(result), key, 55.0);
        assert_eq!(get(result, &names[5]), 55.0);
        assert_eq!(get(source, &names[5]), 5.0);
    }
}

thread_local! {
    static ACCESSOR_SOURCE: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
    static GETTER_CALLS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

unsafe fn closure_value(c: *mut crate::closure::ClosureHeader) -> f64 {
    crate::value::js_nanbox_pointer(c as i64)
}

unsafe fn define_getter(target: f64, name: &str, get: f64) {
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    crate::object::object_ops::js_object_define_get_accessor(
        target,
        f64::from_bits(crate::value::JSValue::string_ptr(key).bits()),
        get,
    );
}

unsafe fn key_names(value: f64) -> Vec<String> {
    let keys = object_keys(receiver(value));
    (0..keys.count())
        .map(|i| {
            let mut scratch = [0; crate::value::SHORT_STRING_MAX_LEN];
            String::from_utf8(
                crate::string::js_string_key_bytes(keys.get(i), &mut scratch)
                    .unwrap()
                    .to_vec(),
            )
            .unwrap()
        })
        .collect()
}

extern "C" fn seven(
    _c: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    GETTER_CALLS.with(|c| c.set(c.get() + 1));
    7.0
}

extern "C" fn delete_later(
    _c: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let source = ACCESSOR_SOURCE.with(|s| s.get());
    let name = "later";
    unsafe {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        js_object_delete_field(receiver(source), key);
    }
    1.0
}

#[test]
fn accessor_spread_calls_each_getter_once_and_births_data_keys_in_order() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let source = object(&[("first", 1.0)]);
        define_getter(
            source,
            "got",
            closure_value(crate::closure::js_closure_alloc(
                crate::fn_info!(seven, 0),
                0,
            )),
        );
        js_object_set_field_by_name(receiver(source), key_ptr("last"), 3.0);
        GETTER_CALLS.with(|c| c.set(0));
        let result = js_object_spread_fresh_leading(empty_prefix(), source, 1);
        assert_eq!(GETTER_CALLS.with(|c| c.get()), 1);
        assert_eq!(key_names(result), ["first", "got", "last"]);
        assert_eq!(get(result, "got"), 7.0);
        assert_eq!(get(result, "last"), 3.0);
        assert_eq!(
            shapes::shape_record_for_word(shapes::object_shape_stamp(receiver(result)))
                .unwrap()
                .summary(),
            0,
            "the result's keys are plain data"
        );
    }
}

#[test]
fn accessor_spread_skips_a_key_its_getter_deleted() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let source = object(&[("first", 1.0)]);
        define_getter(
            source,
            "deleter",
            closure_value(crate::closure::js_closure_alloc(
                crate::fn_info!(delete_later, 0),
                0,
            )),
        );
        js_object_set_field_by_name(receiver(source), key_ptr("later"), 2.0);
        js_object_set_field_by_name(receiver(source), key_ptr("end"), 4.0);
        ACCESSOR_SOURCE.with(|s| s.set(source));
        let result = js_object_spread_fresh_leading(empty_prefix(), source, 0);
        assert_eq!(key_names(result), ["first", "deleter", "end"]);
        assert_eq!(get(result, "end"), 4.0);
    }
}

unsafe fn key_ptr(name: &str) -> *mut crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

/// The step to a copy's layout is written on the source's shape once the
/// layout is there already, answers for its own prefix, tail and absent keys
/// only, and is written again when its target is gone, whatever layout came
/// after it.
#[test]
fn a_spread_step_names_a_live_layout() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let source = object(&[("step_a", 1.0), ("step_b", 2.0)]);
        let record = shapes::shape_record_for_word(shapes::object_shape_stamp(receiver(source)));
        let record = record.unwrap();
        let word = |value| shapes::object_shape_stamp(receiver(value));
        let target = |prefix, tail, absent| {
            let keys = shapes::SpreadKeys::room_for(tail);
            let step = shapes::SpreadStep {
                prefix,
                keys,
                absent,
            };
            record.spread_target(step).map(|(_, target)| target.layout)
        };
        let copy = |tail| js_object_spread_fresh_leading(empty_prefix(), source, tail);

        let first = word(copy(7));
        assert!(target(0, 7, 0).is_none(), "a layout made just now");
        assert_eq!(word(copy(7)), first);
        assert_eq!(target(0, 7, 0), Some(first));
        assert!(target(0, 6, 0).is_none());
        assert!(target(first.0, 7, 0).is_none());
        assert!(target(0, 7, 1).is_none());
        assert_eq!(word(copy(7)), first);

        shapes::retire_layout(first);
        // Takes the retired row where rows are reused.
        object(&[("step_other", 1.0)]);
        assert!(target(0, 7, 0).is_none(), "the target is gone");
        let again = copy(7);
        let second = word(again);
        assert_ne!(second, first, "a retired word is never stamped");
        assert_eq!(get(again, "step_a"), 1.0);
        assert_eq!(get(again, "step_b"), 2.0);
        assert_eq!(word(copy(7)), second);
        assert_eq!(target(0, 7, 0), Some(second));

        for tail in 20..400 {
            copy(tail);
            assert_eq!(get(copy(tail), "step_a"), 1.0);
        }
        assert!(target(0, 399, 0).is_some());
        assert_eq!(target(0, 7, 0), Some(second));
    }
}

unsafe fn own_names(value: f64) -> Vec<String> {
    let keys = crate::object::js_object_keys(receiver(value));
    let mut short = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    (0..crate::array::js_array_length(keys))
        .map(|i| {
            let name = crate::array::js_array_get(keys, i);
            let bytes = crate::string::js_string_key_bytes(name, &mut short).unwrap();
            String::from_utf8(bytes.to_vec()).unwrap()
        })
        .collect()
}

/// The constant of a spread with `before` and `after` keys around it. A
/// program's lives as long as the program, and so does its address.
fn constant(names: &'static str, before: usize, after: usize) -> &'static shapes::SpreadNames {
    Box::leak(Box::new(shapes::SpreadNames {
        names: names.as_ptr(),
        counts: (before << 16 | after << 24 | names.len() << 32) as u64,
    }))
}

/// `{ keys before, ...source, keys after }` with the values `before`, then
/// `after`, as a compiled literal makes it when the emitted copy declines.
unsafe fn literal(names: &'static str, before: &[f64], source: f64, after: &[f64]) -> f64 {
    let constant = constant(names, before.len(), after.len());
    let mut slots = 0;
    let undefined = empty_prefix();
    let result = js_object_spread_keys(undefined, source, constant, before.as_ptr(), &mut slots);
    let names = names.split_terminator('\0').skip(before.len());
    for (at, (name, &value)) in names.zip(after).enumerate() {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let key = crate::value::js_nanbox_string(key as i64);
        js_object_literal_store(result, key, value, (slots >> (8 * at)) as u32 & 0xff);
    }
    result
}

/// Rest objects of equal sources are one layout, which lacks the named keys
/// and keeps the order of the others, whether a row knew them or not.
#[test]
fn a_rest_object_has_one_layout_per_source_and_pattern() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let long = "a key of more than one short string";
        let source = object(&[("a", 1.0), (long, 2.0), ("b", 3.0), ("c", 4.0)]);
        let word = (*receiver(source)).shape_word();
        for (names, count, left) in [
            ("a\0b\0", 2, vec![(long, 2.0), ("c", 4.0)]),
            ("c\0absent\0", 2, vec![("a", 1.0), (long, 2.0), ("b", 3.0)]),
            (
                "a key of more than one short string\0",
                1,
                vec![("a", 1.0), ("b", 3.0), ("c", 4.0)],
            ),
        ] {
            let pattern = constant(names, 0, count);
            let made = [(); 3].map(|()| js_object_rest_keys(source, pattern));
            let layouts = made.map(|rest| (*receiver(rest)).shape_word());
            assert_eq!(layouts, [layouts[0]; 3], "{names:?}");
            assert_ne!(layouts[0], word);
            for rest in made {
                let keys = object_keys(receiver(rest));
                assert_eq!(keys.count() as usize, left.len());
                for (slot, &(name, value)) in left.iter().enumerate() {
                    let key = keys.get(slot as u32);
                    assert!(crate::string::js_string_key_matches_bytes(
                        key,
                        name.as_bytes()
                    ));
                    assert_eq!(get(rest, name), value);
                }
            }
        }
        assert_eq!((*receiver(source)).shape_word(), word);
        assert_eq!(get(source, "a"), 1.0);
    }
}

/// Where the layout of the source does not answer, the names of the pattern are
/// compared as they are: none becomes a string.
#[test]
fn a_rest_of_other_sources_makes_no_string_of_the_names() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let names = "a name that only this pattern has\0b\x001\0";
        let pattern = constant(names, 0, 3);
        let text = crate::string::js_string_from_bytes(b"four".as_ptr(), 4);
        let list = crate::array::js_array_alloc_with_length(3);
        for i in 0..3 {
            crate::array::js_array_set(list, i, crate::JSValue::number(f64::from(i)));
        }
        let accessor = object(&[("a", 1.0), ("b", 2.0)]);
        let getter = crate::closure::js_closure_alloc(crate::fn_info!(seven, 0), 0);
        define_getter(accessor, "got", closure_value(getter));
        for (source, left) in [
            (5.0, vec![]),
            (f64::from_bits(crate::value::TAG_TRUE), vec![]),
            (
                crate::value::js_nanbox_string(text as i64),
                vec!["0", "2", "3"],
            ),
            (crate::value::js_nanbox_pointer(list as i64), vec!["0", "2"]),
            (accessor, vec!["a", "got"]),
        ] {
            assert_eq!(own_names(js_object_rest_keys(source, pattern)), left);
        }
        let name = names.split('\0').next().unwrap().as_bytes();
        let hash = crate::object::key_bytes_hash(name.as_ptr(), name.len());
        assert!(crate::string::atom_lookup(name, hash).is_none());
    }
}

/// The keys of a literal keep the place of their first definition and the
/// value of the last, on one layout for equal sources.
#[test]
fn a_literal_is_born_with_the_keys_around_its_spread() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let source = object(&[("b", 2.0), ("c", 3.0)]);
        let mut layouts = Vec::new();
        for round in 0..3 {
            let of = f64::from(round);
            let names = "a\0b\0c\0d\0";
            let made = literal(names, &[1.0, of], source, &[30.0, 40.0]);
            assert_eq!(
                ["a", "b", "c", "d"].map(|name| get(made, name)),
                [1.0, 2.0, 30.0, 40.0],
                "round {round}"
            );
            assert_eq!(own_names(made), ["a", "b", "c", "d"]);
            layouts.push(shapes::object_shape_stamp(receiver(made)));
        }
        assert!(layouts.iter().all(|layout| *layout == layouts[0]));
        let null = f64::from_bits(crate::value::TAG_NULL);
        // The second time the agent knows the layout of the keys before.
        for first in [1.0, 5.0] {
            let made = literal("a\0d\0", &[first], null, &[4.0]);
            assert_eq!(own_names(made), ["a", "d"]);
            assert_eq!([get(made, "a"), get(made, "d")], [first, 4.0]);
        }
    }
}

/// A step keeps its target: the layout is there while only the source lives.
#[test]
fn a_collection_keeps_the_layout_a_live_source_steps_to() {
    let _lock = crate::gc::global_side_table_test_lock();
    crate::gc::initialize_runtime_fixture();
    let scope = crate::gc::RuntimeHandleScope::new();
    unsafe {
        let source = scope.root_nanbox_f64(object(&[("kept_a", 1.0), ("kept_b", 2.0)]));
        let copy = || literal("kept_c\0", &[], source.get_nanbox_f64(), &[3.0]);
        copy();
        let layout = shapes::object_shape_stamp(receiver(copy()));
        assert!(shapes::shape_record_for_word(layout).is_some());
        for _ in 0..3 {
            crate::gc::js_gc_collect();
        }
        assert!(
            shapes::shape_record_for_word(layout).is_some(),
            "the source's shape keeps it"
        );
        assert_eq!(shapes::object_shape_stamp(receiver(copy())), layout);
    }
}

/// A partial trace may miss the layout of a live source. It keeps no target
/// for the steps of that layout, so no row may name one until the next copy has
/// asked for it.
#[test]
fn a_partial_trace_leaves_no_row_onto_a_layout_that_may_go() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let source = object(&[("part_a", 1.0), ("part_b", 2.0)]);
        let word = |value| shapes::object_shape_stamp(receiver(value));
        // One place of the program: its first copy after the trace finds the step.
        let part_c = constant("part_c\0", 0, 1);
        let copy = || {
            let mut slots = 0;
            js_object_spread_keys(empty_prefix(), source, part_c, [].as_ptr(), &mut slots)
        };
        let warm = || {
            copy();
            copy();
            word(copy())
        };
        let target = warm();
        assert!(spread::remembers(target));
        super::test_clear_transition_cache_root();
        shapes::rotate_old_carrier_epoch_after_full_trace();
        shape_carriers::recompute_after_full_trace(false);
        assert!(
            !shapes::shape_word_survives_full_trace(target),
            "SUBJECT-LIVE CHECK: nothing keeps the target"
        );
        assert!(!spread::remembers(target));

        assert_eq!(word(copy()), target);
        assert!(spread::remembers(target));
        assert!(shapes::shape_word_survives_full_trace(target));

        shape_carriers::recompute_after_full_trace(false);
        shapes::retire_layout(target);
        let again = warm();
        assert_ne!(again, target, "a retired word is never stamped");
        assert!(spread::remembers(again) && !spread::remembers(target));
        assert_eq!(own_names(copy()), ["part_a", "part_b", "part_c"]);
    }
}

/// The source's values where some of its keys repeat a key before the spread
/// and one repeats a key after it.
#[test]
fn a_long_source_lands_around_the_keys_it_repeats() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let names: Vec<String> = (0..100).map(|at| format!("long_{at}")).collect();
        let entries: Vec<(&str, f64)> = names
            .iter()
            .map(|name| &**name)
            .zip((0..100u32).map(f64::from))
            .collect();
        let source = object(&entries);
        for _ in 0..3 {
            let made = literal(
                "long_99\0x\0long_50\0long_3\0y\0",
                &[-1.0, -2.0, -3.0],
                source,
                &[-4.0, -5.0],
            );
            let mut expected = vec!["long_99", "x", "long_50"];
            expected.extend(
                names
                    .iter()
                    .map(|name| &**name)
                    .filter(|name| !["long_99", "long_50"].contains(name)),
            );
            expected.push("y");
            assert_eq!(own_names(made), expected);
            for &(name, value) in &entries {
                assert_eq!(
                    get(made, name),
                    if name == "long_3" { -4.0 } else { value },
                    "{name}"
                );
            }
            assert_eq!([get(made, "x"), get(made, "y")], [-2.0, -5.0]);
        }
    }
}

/// A full collection drops the steps of a live source whose prefix layout died.
#[test]
fn a_collection_drops_the_steps_from_dead_prefixes() {
    let _lock = crate::gc::global_side_table_test_lock();
    crate::gc::initialize_runtime_fixture();
    let scope = crate::gc::RuntimeHandleScope::new();
    unsafe {
        let mut held = crate::gc::RootedSlice::new();
        let source = scope
            .root_nanbox_f64(object(&[("last_a", 1.0), ("last_b", 2.0)]))
            .held(&mut held);
        let word = shapes::object_shape_stamp(receiver(source.get_nanbox_f64()));
        let steps = || {
            let all = shapes::prefixed_spread_steps();
            let record = shapes::shape_record_for_word(word).unwrap();
            (all.len(), record.spread_step_count())
        };
        let before = steps();
        for round in 0..200 {
            let step = scope_step(&source, round);
            assert_eq!(get(step, "last_b"), 2.0, "{round}");
        }
        assert_eq!(steps().1, before.1 + 200);
        // The other owner of the prefix layouts: the edges that added their key.
        super::test_clear_transition_cache_root();
        for _ in 0..3 {
            crate::gc::js_gc_collect();
        }
        assert_eq!(steps(), before);
        assert!(shapes::shape_record_for_word(word).is_some());
    }
}

/// `{ ...{ own<round> }, ...source }`, twice: the second copy takes the step.
unsafe fn scope_step(source: &crate::gc::RuntimeHandle<'_>, round: u32) -> f64 {
    let _suppress = crate::gc::GcSuppressScope::new();
    let own = object(&[(format!("own{round}").as_str(), f64::from(round))]);
    js_object_spread_fresh(own, source.get_nanbox_f64(), 0);
    js_object_spread_fresh(own, source.get_nanbox_f64(), 0)
}

/// A birth that may owe a collection is refused unless the caller holds
/// collection off, which it does until the slots are written.
#[test]
fn a_result_leaves_the_open_block_only_while_collection_is_held_off() {
    use super::spread::{born_on, initialize_slack};
    let _lock = crate::gc::global_side_table_test_lock();
    crate::gc::initialize_runtime_fixture();
    let scope = crate::gc::RuntimeHandleScope::new();
    unsafe {
        let source = object(&[("wide_a", 1.0), ("wide_b", 2.0)]);
        // Too large for the open block, whatever is left of it.
        let wide = js_object_spread_fresh_leading(empty_prefix(), source, 20_000);
        let wide = scope.root_nanbox_f64(wide);
        let word = shapes::object_shape_stamp(receiver(wide.get_nanbox_f64()));
        let record = shapes::shape_record_for_word(word).unwrap();
        assert!(born_on(word, record).is_null());
        let _suppress = crate::gc::GcSuppressScope::new();
        let born = born_on(word, record);
        assert!(!born.is_null());
        initialize_slack(born, 0, record.live_inline_slot_count() as usize);
    }
}
