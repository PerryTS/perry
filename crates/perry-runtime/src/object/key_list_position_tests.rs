//! `key_list_position`: one lookup answers every name question about a key
//! list. From `KEYS_INDEX_THRESHOLD` keys on the list's own index answers it
//! at the same cost for every width, and the index is built from the hashes
//! the trie already holds.

use super::canonical_keys::{self, CanonicalKeys, SharedLayout};
use super::keys_lookup::{key_list_position, take_wide_list_walks};
use super::shapes::{KeysIndexVerdict, ShapeIndex, shape_slot_lookup_verdict};
use super::*;

fn key(name: &str) -> *mut crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

fn hash(name: &str) -> u64 {
    key_bytes_hash(name.as_ptr(), name.len())
}

unsafe fn find(keys: ObjectKeys, name: &str) -> Option<u32> {
    key_list_position(keys, keys.count(), 0, name.as_bytes(), hash(name))
}

/// The list of `names`, published whole, as `JSON.parse` publishes one.
unsafe fn whole(names: &[String]) -> CanonicalKeys {
    let _suppressed = crate::gc::GcSuppressScope::new();
    let mut arr = crate::array::js_array_alloc(names.len() as u32);
    for name in names {
        arr = crate::array::js_array_push(arr, JSValue::string_ptr(key(name)));
    }
    canonical_keys::canonicalize(&SharedLayout::shape_cache_entry(), arr, names.len() as u32)
}

/// The same list grown one key at a time, each with its attribute entry.
unsafe fn grown(names: &[(String, u8)]) -> CanonicalKeys {
    let _suppressed = crate::gc::GcSuppressScope::new();
    let proof = SharedLayout::shape_cache_entry();
    let mut keys = CanonicalKeys::EMPTY;
    for (name, entry) in names {
        keys = canonical_keys::extend_key_with_entry(&proof, keys, key(name), *entry);
    }
    keys
}

fn names(prefix: &str, n: usize) -> Vec<String> {
    (0..n).map(|i| format!("{prefix}/item-{i}")).collect()
}

fn fresh() {
    canonical_keys::reset_for_test();
    shapes::test_clear_shape_table();
    take_wide_list_walks();
}

/// Every width, hit and miss, with no list walked from the threshold on. A
/// lookup that compared a wide list's keys one by one fails here.
#[test]
fn a_wide_list_is_never_walked_for_a_name() {
    let _lock = crate::gc::global_side_table_test_lock();
    fresh();
    for n in [1usize, 31, 32, 33, 64, 500, 2500] {
        let names = names(&format!("klp_w{n}"), n);
        unsafe {
            let keys = whole(&names).view();
            for (i, name) in names.iter().enumerate() {
                assert_eq!(find(keys, name), Some(i as u32), "{name} of {n}");
            }
            for name in &names {
                assert_eq!(find(keys, &format!("{name}?")), None, "{name}? of {n}");
            }
            assert_eq!(find(keys, ""), None);
        }
    }
    assert_eq!(take_wide_list_walks(), 0);
}

/// The hashes read off the trie are the hashes of the texts, also where a
/// key's attribute word is folded into its edge.
#[test]
fn the_index_holds_the_text_hash_of_attributed_keys() {
    let _lock = crate::gc::global_side_table_test_lock();
    fresh();
    let names: Vec<(String, u8)> = names("klp_attr", 70)
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            let entry = match i % 7 {
                2 => key_attrs::ENTRY_ACCESSOR,
                4 => key_attrs::ENTRY_NON_WRITABLE,
                5 => key_attrs::ENTRY_NON_ENUMERABLE | key_attrs::ENTRY_NON_CONFIGURABLE,
                _ => 0,
            };
            (name, entry)
        })
        .collect();
    unsafe {
        let keys = grown(&names).view();
        assert!(!key_attrs::keys_attrs(keys.arr()).is_null(), "premise");
        for (i, (name, entry)) in names.iter().enumerate() {
            assert_eq!(find(keys, name), Some(i as u32), "{name}");
            let accessor = entry & key_attrs::ENTRY_ACCESSOR != 0;
            assert_eq!(
                key_attrs::keys_find_accessor_slot_resolved(keys, name.as_bytes()),
                accessor.then_some(i as u32),
                "{name} as an accessor"
            );
        }
        assert_eq!(find(keys, "klp_attr/none"), None);
        assert_eq!(
            key_attrs::keys_find_accessor_slot_resolved(keys, b"klp_attr/none"),
            None
        );
    }
    assert_eq!(take_wide_list_walks(), 0);
}

/// #10595: a name declared twice answers its most-derived (highest) position,
/// by the walk below the threshold and by the index above it.
#[test]
fn a_doubled_name_answers_its_highest_position() {
    let _lock = crate::gc::global_side_table_test_lock();
    fresh();
    for n in [20usize, 40, 300] {
        let mut names = names(&format!("klp_d{n}"), n);
        names[n - 6] = names[3].clone();
        names[n - 9] = names[3].clone();
        unsafe {
            let keys = whole(&names).view();
            assert_eq!(find(keys, &names[3]), Some(n as u32 - 6), "of {n}");
            assert_eq!(find(keys, &names[4]), Some(4));
        }
    }
}

/// A hole in the list names nothing and shifts nothing.
#[test]
fn a_hole_is_no_name() {
    let _lock = crate::gc::global_side_table_test_lock();
    fresh();
    let names = names("klp_h", 50);
    unsafe {
        let _suppressed = crate::gc::GcSuppressScope::new();
        let mut arr = crate::array::js_array_alloc(50);
        for (i, name) in names.iter().enumerate() {
            let word = if i % 10 == 3 {
                JSValue::from_bits(crate::value::TAG_HOLE)
            } else {
                JSValue::string_ptr(key(name))
            };
            arr = crate::array::js_array_push(arr, word);
        }
        let keys = canonical_keys::canonicalize(&SharedLayout::shape_cache_entry(), arr, 50).view();
        for (i, name) in names.iter().enumerate() {
            let expected = (i % 10 != 3).then_some(i as u32);
            assert_eq!(find(keys, name), expected, "{name}");
        }
    }
    assert_eq!(take_wide_list_walks(), 0);
}

/// A private field and a property of one text are two keys of one list.
#[test]
fn a_private_name_and_a_property_of_one_text_stay_apart() {
    let _lock = crate::gc::global_side_table_test_lock();
    fresh();
    for (private_at, public_at) in [(5usize, 41usize), (41, 5)] {
        let mut names: Vec<(String, u8)> = names(&format!("klp_p{private_at}"), 48)
            .into_iter()
            .map(|name| (name, 0))
            .collect();
        names[private_at] = ("#same".into(), key_attrs::PRIVATE_FIELD_ENTRY);
        names[public_at] = ("#same".into(), 0);
        unsafe {
            let keys = grown(&names).view();
            assert_eq!(
                keys_find_property_slot_by_bytes(keys, 48, b"#same"),
                Some(public_at as u32)
            );
            assert_eq!(
                keys_find_private_slot_by_bytes(keys, 48, b"#same"),
                Some(private_at as u32)
            );
            take_wide_list_walks();
            assert_eq!(
                keys_find_private_slot_by_bytes(keys, 48, names[7].0.as_bytes()),
                None
            );
        }
    }
}

/// Lists of one growth chain share a backing and one index; each answers for
/// its own keys only, whichever was asked first.
#[test]
fn a_longer_list_on_the_same_backing_does_not_answer_for_a_shorter_one() {
    let _lock = crate::gc::global_side_table_test_lock();
    for long_first in [false, true] {
        fresh();
        let names: Vec<(String, u8)> = names(&format!("klp_chain{long_first}"), 48)
            .into_iter()
            .map(|name| (name, 0))
            .collect();
        unsafe {
            let long = grown(&names);
            let short = canonical_keys::canonical_prefix(
                &SharedLayout::shape_cache_entry(),
                long.view(),
                47,
            );
            assert_eq!(short.as_ptr(), long.as_ptr(), "premise: one backing");
            let last = &names[47].0;
            if long_first {
                assert_eq!(find(long.view(), last), Some(47));
            }
            assert_eq!(find(short.view(), last), None);
            assert_eq!(find(short.view(), &names[46].0), Some(46));
            assert_eq!(find(long.view(), last), Some(47));
            assert_eq!(find(long.view(), &names[0].0), Some(0));
        }
        assert_eq!(take_wide_list_walks(), 0);
    }
}

/// A view carrying another list's node is not answered from that list. Debug
/// builds refuse such a view outright.
#[test]
#[cfg(not(debug_assertions))]
fn another_lists_node_never_answers() {
    let _lock = crate::gc::global_side_table_test_lock();
    fresh();
    let (a, b) = (names("klp_na", 40), names("klp_nb", 40));
    unsafe {
        let (list_a, list_b) = (whole(&a).view(), whole(&b).view());
        assert_eq!(find(list_b, &b[9]), Some(9));
        let crossed = ObjectKeys::with_node(list_a.arr(), 40, list_b.node());
        assert_eq!(find(crossed, &a[9]), Some(9));
        assert_eq!(find(crossed, &b[9]), None);
    }
}

/// Where the trie path ends early, the rest is hashed from the text.
#[test]
fn an_index_covers_what_its_path_does_not_name() {
    let _lock = crate::gc::global_side_table_test_lock();
    fresh();
    let names = names("klp_cut", 60);
    unsafe {
        let keys = whole(&names).view();
        for known in [0usize, 1, 25, 60] {
            let mut index = ShapeIndex::new();
            let hashes = names.iter().rev().take(known).map(|name| hash(name));
            index.cover(keys.arr(), 60, hashes);
            assert_eq!(index.covered(), 60);
            for (i, name) in names.iter().enumerate() {
                assert!(
                    index.names_slot(hash(name), i as u32),
                    "{name} with {known} known hashes"
                );
            }
        }
    }
}

/// An owned list that lost a key and gained another keeps no index of what it
/// was: absence is claimed only for the list as it is.
#[test]
fn an_owned_list_that_changed_is_indexed_again() {
    let _lock = crate::gc::global_side_table_test_lock();
    fresh();
    let names = names("klp_own", 41);
    unsafe {
        let _suppressed = crate::gc::GcSuppressScope::new();
        let mut arr = crate::array::js_array_alloc(48);
        for name in &names[..40] {
            arr = crate::array::js_array_push(arr, JSValue::string_ptr(key(name)));
        }
        let ask = |arr: *mut crate::ArrayHeader, name: &str| {
            let view = ObjectKeys::owned(arr);
            shape_slot_lookup_verdict(view, name.as_bytes(), hash(name), view.count(), true)
        };
        assert!(matches!(ask(arr, &names[39]), KeysIndexVerdict::Found(39)));
        // The last key goes, and another one takes its place.
        crate::array::js_array_set_length(arr, 39.0);
        assert!(!matches!(ask(arr, &names[39]), KeysIndexVerdict::Found(_)));
        assert_eq!(find(ObjectKeys::owned(arr), &names[39]), None);
        arr = crate::array::js_array_push(arr, JSValue::string_ptr(key(&names[40])));
        assert!(matches!(ask(arr, &names[40]), KeysIndexVerdict::Found(39)));
        assert!(matches!(ask(arr, &names[39]), KeysIndexVerdict::Absent));
        assert_eq!(find(ObjectKeys::owned(arr), &names[40]), Some(39));
    }
}

fn boxed(obj: *const ObjectHeader) -> f64 {
    f64::from_bits(crate::value::js_nanbox_pointer(obj as i64).to_bits())
}

fn boxed_key(name: &str) -> f64 {
    f64::from_bits(JSValue::string_ptr(key(name)).bits())
}

unsafe fn parsed(names: &[String]) -> *mut ObjectHeader {
    let members: Vec<String> = names
        .iter()
        .enumerate()
        .map(|(i, name)| format!("{name:?}:{i}"))
        .collect();
    let text = format!("{{{}}}", members.join(","));
    crate::json::js_json_parse(key(&text)).as_pointer::<ObjectHeader>() as *mut ObjectHeader
}

unsafe fn get(obj: *mut ObjectHeader, name: &str) -> Option<f64> {
    let value = js_object_get_field_by_name(obj, key(name));
    (!value.is_undefined()).then(|| value.to_number())
}

/// The operations of a program on a parsed object whose names are no
/// property names of the program: none of them walks its key list.
#[test]
fn no_operation_on_a_wide_parsed_object_walks_its_keys() {
    let _lock = crate::gc::global_side_table_test_lock();
    fresh();
    unsafe {
        let _suppressed = crate::gc::GcSuppressScope::new();
        let names = names("klp_ops", 200);
        let obj = parsed(&names);
        take_wide_list_walks();
        for i in [0usize, 77, 199] {
            assert_eq!(get(obj, &names[i]), Some(i as f64));
            assert_eq!(
                js_object_has_own(boxed(obj), boxed_key(&names[i])).to_bits(),
                crate::value::TAG_TRUE
            );
            let desc = js_object_get_own_property_descriptor(boxed(obj), boxed_key(&names[i]));
            assert!(JSValue::from_bits(desc.to_bits()).is_pointer());
        }
        for name in ["klp_ops/none", "klp_ops/item-200"] {
            assert_eq!(get(obj, name), None);
            assert_eq!(
                js_object_has_own(boxed(obj), boxed_key(name)).to_bits(),
                crate::value::TAG_FALSE
            );
            assert_eq!(js_object_delete_field(obj, key(name)), 1);
        }
        assert_eq!(take_wide_list_walks(), 0);
        assert_eq!(js_object_delete_field(obj, key(&names[5])), 1);
        js_object_set_field_by_name(obj, key(&names[5]), 55.0);
        assert_eq!(get(obj, &names[5]), Some(55.0));
        assert_eq!(get(obj, &names[6]), Some(6.0));
        assert_eq!(take_wide_list_walks(), 0);
    }
}

/// Reads, deletes and stores against a model, with collections between them:
/// before an index exists, while it answers, and after its keys moved.
#[test]
fn deletes_stores_and_collections_agree_with_a_model() {
    let _lock = crate::gc::global_side_table_test_lock();
    // The collections find the object through its handle only when the root
    // scanners are registered, as every program registers them at its start.
    // The realm is born with them, so the shape tables are not cleared below:
    // each seed has names of its own.
    crate::gc::initialize_runtime_fixture();
    // A minor moves only where the program says that it emits write barriers.
    crate::gc::js_gc_write_barriers_emitted(1);
    let _force = crate::gc::knob_overrides::ForcedEvacuationTestGuard::on();
    let mut moves = 0;
    for seed in 1u64..=12 {
        let scope = crate::gc::RuntimeHandleScope::new();
        let n = [33usize, 64, 180][seed as usize % 3];
        let mut pool = names(&format!("klp_m{seed}"), n + 12);
        let object = scope.root_raw_mut_ptr(unsafe { parsed(&pool[..n]) });
        let mut model: std::collections::HashMap<String, f64> = pool[..n]
            .iter()
            .enumerate()
            .map(|(i, name)| (name.clone(), i as f64))
            .collect();
        pool.push(format!("klp_m{seed}"));
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut next = |bound: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % bound as u64) as usize
        };
        let place = || {
            object.with_mut_ptr(|o: *mut ObjectHeader| unsafe {
                let header = crate::gc::header_from_trusted_user_ptr(o.cast());
                assert_eq!((*header).obj_type, crate::gc::GC_TYPE_OBJECT, "seed {seed}");
                o as usize
            })
        };
        for step in 0..400 {
            let before = place();
            let name = pool[next(pool.len())].clone();
            match next(12) {
                0 => {
                    crate::gc::gc_collect_minor();
                    moves += usize::from(place() != before);
                }
                1 if step % 5 == 0 => crate::gc::js_gc_collect(),
                2 => {
                    model.remove(&name);
                    let _suppressed = crate::gc::GcSuppressScope::new();
                    object.with_mut_ptr(|o: *mut ObjectHeader| {
                        js_object_delete_field(o, key(&name));
                    });
                }
                3 => {
                    model.insert(name.clone(), step as f64);
                    let _suppressed = crate::gc::GcSuppressScope::new();
                    object.with_mut_ptr(|o: *mut ObjectHeader| {
                        js_object_set_field_by_name(o, key(&name), step as f64);
                    });
                }
                _ => {
                    let _suppressed = crate::gc::GcSuppressScope::new();
                    let read = object.with_mut_ptr(|o: *mut ObjectHeader| unsafe { get(o, &name) });
                    assert_eq!(read, model.get(&name).copied(), "{name}, seed {seed}");
                }
            }
        }
    }
    crate::gc::js_gc_write_barriers_emitted(0);
    assert!(moves > 0, "no collection moved the object");
}

/// A name found on a prototype past a wide receiver, and one found nowhere.
#[test]
fn a_wide_receivers_miss_goes_on_to_its_prototype() {
    let _lock = crate::gc::global_side_table_test_lock();
    fresh();
    unsafe {
        let _suppressed = crate::gc::GcSuppressScope::new();
        let (own, inherited) = (names("klp_recv", 60), names("klp_proto", 60));
        let obj = parsed(&own);
        let proto = parsed(&inherited);
        js_object_set_prototype_of(boxed(obj), boxed(proto));
        assert_eq!(get(obj, &own[59]), Some(59.0));
        assert_eq!(get(obj, &inherited[42]), Some(42.0));
        assert_eq!(get(obj, "klp_proto/none"), None);
        js_object_set_field_by_name(obj, key(&inherited[42]), 7.0);
        assert_eq!(get(obj, &inherited[42]), Some(7.0));
        assert_eq!(get(proto, &inherited[42]), Some(42.0));
    }
}
