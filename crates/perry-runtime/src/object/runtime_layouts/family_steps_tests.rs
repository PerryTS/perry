//! The shapes a family object steps to after an out-of-order fill, and the
//! runtime fact check's walk over those steps (`shapes::family_steps_reach`,
//! F4): one test per step, and foreign objects it must refuse.
use super::*;
use crate::object::layout_desc::{perry_alloc_literal_layout, word_is_on_class_family};

const KEYS: [&StaticAtom; 4] = [&H_A, &H_B, &H_C, &H_D];

fn boxed(obj: *mut ObjectHeader) -> f64 {
    crate::js_nanbox_pointer(obj as i64)
}

/// Check mode on, and class `class` declared with the literal family.
fn check_mode(class: u32) {
    crate::gc::initialize_runtime_fixture();
    crate::layout_slot::set_verify();
    unsafe {
        crate::object::class_registry::declarations::js_register_class_declaration(
            class,
            &LITERAL_FAMILY_DECLARATION,
        )
    };
}

/// A family object with `keys` stored in that order, each its number in
/// `KEYS` (from 1).
unsafe fn filled<'s>(
    scope: &'s crate::gc::RuntimeHandleScope,
    keys: &[&StaticAtom],
) -> crate::gc::RuntimeHandle<'s> {
    let object = scope.root_raw_mut_ptr(perry_alloc_literal_layout(std::ptr::addr_of!(
        LITERAL_FAMILY
    )));
    for key in keys {
        fill(&object, key);
    }
    object
}

unsafe fn fill(object: &crate::gc::RuntimeHandle<'_>, key: &StaticAtom) {
    let value = KEYS.iter().position(|k| k.string == key.string).unwrap() + 1;
    object.with_mut_ptr(|obj| js_object_set_field_by_name(obj, key.string, value as f64));
}

unsafe fn add(object: &crate::gc::RuntimeHandle<'_>, name: &str, value: f64) {
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    object.with_mut_ptr(|obj| js_object_set_field_by_name(obj, key, value));
}

/// `object["0"] = 7` as an ordinary `[[Set]]`: a plain object's first index
/// key goes to its elements store (`true`), else the layout or the overflow
/// takes the key.
unsafe fn add_index(object: &crate::gc::RuntimeHandle<'_>) -> bool {
    let key = crate::string::js_string_from_bytes(b"0".as_ptr(), 1);
    let stored = object
        .with_mut_ptr(|obj| crate::array::plain_elements::set_by_name_admitting(obj, key, 7.0));
    if !stored {
        add(object, "0", 7.0);
    }
    stored
}

unsafe fn add_symbol(object: &crate::gc::RuntimeHandle<'_>) {
    let symbol = crate::symbol::js_symbol_new_empty();
    object.with_mut_ptr(|obj| {
        crate::symbol::js_object_set_symbol_property(boxed(obj), symbol, 8.0);
    });
}

/// The storage slot each of `KEYS` has in the record of `obj`.
unsafe fn key_slots(obj: *const ObjectHeader) -> [Option<u32>; 4] {
    let record = crate::object::shapes::object_shape_record(obj).expect("a shaped receiver");
    let keys = ObjectKeys::new(
        (record.keys() as usize as *const crate::ArrayHeader).cast_mut(),
        record.logical_key_count(),
    );
    KEYS.map(|key| {
        (0..keys.count())
            .find(|&p| {
                let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
                let mut want = [0u8; crate::value::SHORT_STRING_MAX_LEN];
                crate::string::js_string_key_bytes(keys.get(p), &mut sso)
                    == crate::string::js_string_key_bytes(
                        crate::JSValue::string_ptr(key.string.cast_mut()),
                        &mut want,
                    )
            })
            .map(|p| keys.storage_slot(p))
    })
}

unsafe fn slot_word(obj: *const ObjectHeader, slot: u32) -> u64 {
    let fields = (obj as *const u8).add(std::mem::size_of::<ObjectHeader>()) as *const u64;
    *fields.add(slot as usize)
}

/// `object` is off the family's own word, the walk reaches it, and the claim
/// is true: each family key has the slot it is born with, and the slot holds
/// the value of the key.
#[track_caller]
unsafe fn assert_reached(object: &crate::gc::RuntimeHandle<'_>, class: u32, what: &str) -> u32 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let born = filled(&scope, &[]);
    let (own, slots) =
        born.with_const_ptr(|obj: *const ObjectHeader| ((*obj).parent_class_id, key_slots(obj)));
    let word = object.with_const_ptr(|obj: *const ObjectHeader| {
        assert_eq!(key_slots(obj), slots, "{what}: every key keeps its slot");
        (*obj).parent_class_id
    });
    assert_ne!(word, own, "{what}: premise, off the family word");
    assert!(word_is_on_class_family(word, class), "{what}: reached");
    assert!(
        !word_is_on_class_family(word, class + 1),
        "{what}: a class without that declaration"
    );
    for (key, slot) in KEYS.iter().zip(slots) {
        object.with_mut_ptr(|obj: *mut ObjectHeader| {
            let stored = slot_word(obj, slot.expect("a family key"));
            let read = get(obj, key);
            if stored == crate::value::TAG_HOLE {
                assert_eq!(read, crate::value::TAG_UNDEFINED, "{what}: an absent key");
            } else {
                assert_eq!(read, stored, "{what}: the slot is the key's");
            }
        });
    }
    word
}

#[test]
fn an_index_key_moves_a_sibling_to_its_kind_twin() {
    const CLASS: u32 = 60_311;
    check_mode(CLASS);
    let scope = crate::gc::RuntimeHandleScope::new();
    unsafe {
        let object = filled(&scope, &[&H_B, &H_A]);
        let sibling = assert_reached(&object, CLASS, "b, a");
        assert!(add_index(&object), "premise: the elements store takes it");
        let twin = assert_reached(&object, CLASS, "b, a, 0");
        assert_ne!(twin, sibling, "premise: the index key changes the shape");
        fill(&object, &H_D);
        fill(&object, &H_C);
        assert_reached(&object, CLASS, "b, a, 0, d, c");
    }
}

/// An index key past the reach of the elements store is a key of the layout.
#[test]
fn an_index_key_of_the_layout_is_appended_to_a_sibling() {
    const CLASS: u32 = 60_325;
    check_mode(CLASS);
    let scope = crate::gc::RuntimeHandleScope::new();
    unsafe {
        let object = filled(&scope, &[&H_B, &H_A]);
        assert!(add_index(&object));
        add(&object, "4000000000", 7.0);
        assert_reached(&object, CLASS, "b, a, 0, 4000000000");
        fill(&object, &H_C);
        assert_reached(&object, CLASS, "b, a, 0, 4000000000, c");
    }
}

/// An index key on an object still on the family's own word: the word's kind
/// twin, and the layout's appended key once the elements store is left.
#[test]
fn an_index_key_on_an_in_order_object_stays_of_the_family() {
    const CLASS: u32 = 60_327;
    check_mode(CLASS);
    let scope = crate::gc::RuntimeHandleScope::new();
    unsafe {
        for keys in [&[][..], &[&H_A, &H_B], &KEYS] {
            let object = filled(&scope, keys);
            add_index(&object);
            object.with_const_ptr(|obj: *const ObjectHeader| {
                assert!(
                    word_is_on_class_family((*obj).parent_class_id, CLASS),
                    "{} keys, then an index key",
                    keys.len()
                );
            });
        }
    }
}

#[test]
fn a_symbol_is_appended_to_a_sibling_and_a_later_fill_follows_it() {
    const CLASS: u32 = 60_313;
    check_mode(CLASS);
    let scope = crate::gc::RuntimeHandleScope::new();
    unsafe {
        let object = filled(&scope, &[&H_B, &H_A]);
        let sibling = assert_reached(&object, CLASS, "b, a");
        add_symbol(&object);
        let appended = assert_reached(&object, CLASS, "b, a, symbol");
        assert_ne!(appended, sibling, "premise: the symbol changes the shape");
        fill(&object, &H_D);
        fill(&object, &H_C);
        assert_reached(&object, CLASS, "b, a, symbol, d, c");
    }
}

#[test]
fn a_prototype_mark_is_a_step_from_the_family_and_from_a_sibling() {
    const CLASS: u32 = 60_315;
    check_mode(CLASS);
    let scope = crate::gc::RuntimeHandleScope::new();
    unsafe {
        for (what, keys, index) in [
            ("in order", [&H_A, &H_B], false),
            ("out of order", [&H_B, &H_A], false),
            ("in order, index key", [&H_A, &H_B], true),
            ("out of order, index key", [&H_B, &H_A], true),
        ] {
            let object = filled(&scope, &keys);
            if index {
                add_index(&object);
            }
            let before = object.with_const_ptr(|obj: *const ObjectHeader| (*obj).parent_class_id);
            object.with_mut_ptr(|obj| crate::object::js_object_create(boxed(obj)));
            let marked = assert_reached(&object, CLASS, what);
            assert_ne!(marked, before, "{what}: premise, the mark restamps");
            fill(&object, &H_D);
            fill(&object, &H_C);
            add_symbol(&object);
            assert_reached(&object, CLASS, what);
        }
    }
}

/// The shapes between the family and a live object have no object of their
/// own; a full collection must not cut the walk.
#[test]
fn a_full_collection_keeps_the_steps_of_a_live_object() {
    crate::pheap::scan::test_force_scan();
    const CLASS: u32 = 60_317;
    check_mode(CLASS);
    let scope = crate::gc::RuntimeHandleScope::new();
    unsafe {
        let named = filled(&scope, &[&H_D, &H_C, &H_B, &H_A]);
        let mixed = filled(&scope, &[&H_C, &H_A]);
        add_index(&mixed);
        fill(&mixed, &H_D);
        add_symbol(&mixed);
        fill(&mixed, &H_B);
        for _ in 0..3 {
            crate::gc::js_gc_collect();
        }
        assert_reached(&named, CLASS, "d, c, b, a");
        assert_reached(&mixed, CLASS, "c, a, 0, d, symbol, b");
    }
}

/// An accessor over a family key beside an index key (the program whose reads
/// were wrong before a definition stored by key): no key changes its slot.
#[test]
fn an_accessor_beside_an_index_key_moves_no_slot() {
    const CLASS: u32 = 60_319;
    check_mode(CLASS);
    let scope = crate::gc::RuntimeHandleScope::new();
    unsafe {
        let object = filled(&scope, &[&H_B, &H_A, &H_C]);
        add_index(&object);
        let slots = object.with_const_ptr(|obj: *const ObjectHeader| key_slots(obj));
        let bag = scope.root_raw_mut_ptr(js_object_alloc_null_proto(0, 0));
        add(&bag, "get", f64::from_bits(crate::value::TAG_UNDEFINED));
        let receiver = object.with_mut_ptr(boxed);
        crate::object::js_object_define_property(
            receiver,
            crate::js_nanbox_string(H_B.string as i64),
            bag.with_mut_ptr(boxed),
        );
        object.with_mut_ptr(|obj: *mut ObjectHeader| {
            assert_eq!(key_slots(obj), slots);
            let value = |i: usize| slot_word(obj, slots[i].unwrap());
            assert_eq!(value(0), 1.0f64.to_bits(), "the slot of a");
            assert_ne!(value(1), 2.0f64.to_bits(), "the slot of b: the pair");
            assert_eq!(value(2), 3.0f64.to_bits(), "the slot of c");
            assert_eq!(value(3), crate::value::TAG_HOLE, "the slot of d");
            assert_eq!(get(obj, &H_A), 1.0f64.to_bits());
            assert_eq!(get(obj, &H_B), crate::value::TAG_UNDEFINED);
            assert_eq!(get(obj, &H_C), 3.0f64.to_bits());
        });
    }
}

/// Objects with the family's keys that are not of the family: one on a
/// sibling of a family with other slots, and one that got the keys one by
/// one. Each has an index key or a symbol too, the steps the walk takes by
/// comparing records.
unsafe fn foreign(scope: &crate::gc::RuntimeHandleScope) -> crate::gc::RootedSlice<'_> {
    let permuted = born(HOLEY_PERMUTED::desc(), scope);
    let plain = scope.root_raw_mut_ptr(js_object_alloc(0, 4));
    for object in [&permuted, &plain] {
        fill(object, &H_B);
        fill(object, &H_A);
        fill(object, &H_C);
        fill(object, &H_D);
        add_symbol(object);
        add_index(object);
    }
    [permuted, plain].into_iter().collect()
}

#[test]
fn a_foreign_object_with_the_same_keys_is_refused() {
    const CLASS: u32 = 60_321;
    check_mode(CLASS);
    let scope = crate::gc::RuntimeHandleScope::new();
    unsafe {
        // The family's own siblings exist, in the same order.
        let object = filled(&scope, &[&H_B, &H_A, &H_C, &H_D]);
        add_symbol(&object);
        assert_reached(&object, CLASS, "b, a, c, d, symbol");
        for (i, object) in foreign(&scope).iter().enumerate() {
            object.with_mut_ptr(|obj: *mut ObjectHeader| {
                assert!(
                    !word_is_on_class_family((*obj).parent_class_id, CLASS),
                    "foreign object {i}"
                );
                crate::object::js_object_create(boxed(obj));
            });
            object.with_const_ptr(|obj: *const ObjectHeader| {
                assert!(
                    !word_is_on_class_family((*obj).parent_class_id, CLASS),
                    "foreign object {i}, a prototype"
                );
            });
        }
    }
}

const CONTROL: &str = "PERRY_FAMILY_STEPS_TEST_CHILD";
const SITE: &str = r#"{"marker":"PERRY_FALSE_PROOF","key":"holes_a""#;

/// The body of the control below: a checked read of `holes_a` on an object of
/// the family's steps passes, the same read on a foreign object ends the
/// process.
#[test]
fn a_checked_read_child() {
    const CLASS: u32 = 60_323;
    let Ok(case) = std::env::var(CONTROL) else {
        return;
    };
    check_mode(CLASS);
    let scope = crate::gc::RuntimeHandleScope::new();
    unsafe {
        let object = filled(&scope, &[&H_B, &H_A, &H_C, &H_D]);
        add_index(&object);
        let slot = object.with_const_ptr(|obj: *const ObjectHeader| key_slots(obj))[0].unwrap();
        let read = |object: &crate::gc::RuntimeHandle<'_>| {
            object.with_mut_ptr(|obj: *mut ObjectHeader| {
                crate::wpfacts_check::zzz_perry_verify_facts_field(
                    boxed(obj),
                    f64::from_bits(slot_word(obj, slot)),
                    b"holes_a".as_ptr() as i64,
                    7,
                    [CLASS].as_ptr() as i64,
                    1,
                    slot as i32,
                    std::mem::size_of::<ObjectHeader>() as i32 + slot as i32 * 8,
                    -1,
                    0,
                    SITE.as_ptr() as i64,
                    SITE.len() as i64,
                )
            })
        };
        assert_eq!(read(&object), 0);
        eprintln!("family read passed");
        read(&foreign(&scope)[case.parse::<usize>().unwrap()]);
    }
    panic!("a foreign receiver must end the process");
}

#[test]
fn a_checked_read_of_a_foreign_object_stops_with_86() {
    for case in ["0", "1"] {
        // Observe the child directly, as `wpfacts_check::reporting_tests` does.
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "-Z",
                "unstable-options",
                "--force-run-in-process",
                "--exact",
                &format!(
                    "{}::a_checked_read_child",
                    module_path!().split_once("::").unwrap().1
                ),
                "--nocapture",
            ])
            .env(CONTROL, case)
            .env_remove("PERRY_CONTRACTS_REPORT")
            .env_remove("__RUST_TEST_INVOKE")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&child.stderr);
        assert_eq!(child.status.code(), Some(86), "{case}: {stderr}");
        assert!(stderr.contains("family read passed"), "{case}: {stderr}");
        assert!(stderr.contains("F4 receiver set"), "{case}: {stderr}");
    }
}
