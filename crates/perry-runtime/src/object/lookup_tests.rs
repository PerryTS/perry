//! Names an object lacks, as a program makes them at run time.
use super::*;
use crate::value::JSValue;

/// On a thread of its own: no other test has given its agent the names.
fn on_a_fresh_thread(body: impl FnOnce() + Send + 'static) {
    std::thread::spawn(body).join().expect("the test thread");
}

fn text(s: &str) -> u64 {
    match JSValue::try_short_string(s.as_bytes()) {
        Some(short) => short.bits(),
        None => heap(s),
    }
}

fn heap(s: &str) -> u64 {
    let p = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
    STRING_TAG | (p as u64 & POINTER_MASK)
}

/// What the walk says about `key` on `obj`: whether it is there, or `None`.
unsafe fn found(obj: *const ObjectHeader, key: u64) -> Option<bool> {
    let (bits, hash) = computed_key(key).or_else(|| computed::unnamed_text_key(key))?;
    match find(obj, Key { bits, hash }) {
        Own::Value(_) | Own::Pair(_) => Some(true),
        Own::Absent => Some(false),
        Own::Other => None,
    }
}

#[test]
fn a_name_that_no_object_has_is_proved_absent() {
    on_a_fresh_thread(|| unsafe {
        let obj = crate::object::js_object_alloc_plain(4);
        let first = JSValue::from_bits(heap("firstName"));
        crate::object::js_object_set_field_by_name(obj, first.as_string_ptr(), 1.0);
        let bits = POINTER_TAG | obj as u64;
        assert_eq!(found(obj, heap("firstName")), Some(true));
        for name in [
            "zq",
            "zqx",
            "neverSeen",
            "näme",
            "a name with spaces",
            "12345678901",
        ] {
            for key in [text(name), heap(name)] {
                assert!(computed_key(key).is_none(), "{name} has an atom already");
                assert_eq!(found(obj, key), Some(false), "read {name}");
                assert_eq!(probe_has(bits, key, false), 0, "in {name}");
                assert_eq!(probe_has(bits, key, true), 0, "own {name}");
            }
        }
        // Left to the complete operations: an index, and a private name's spelling.
        for name in ["12", "0", "#zq", "#neverSeen"] {
            for key in [text(name), heap(name)] {
                assert_eq!(found(obj, key), None, "read {name}");
                assert_eq!(probe_has(bits, key, false), -1, "in {name}");
            }
        }
        // `Object.prototype` has it, born or not.
        for key in [heap("toString"), heap("hasOwnProperty")] {
            assert_ne!(found(obj, key), Some(false));
            assert_ne!(probe_has(bits, key, false), 0);
        }
    });
}

#[test]
fn a_name_is_found_once_an_object_has_it() {
    on_a_fresh_thread(|| unsafe {
        let (obj, other) = (
            crate::object::js_object_alloc_plain(4),
            crate::object::js_object_alloc_plain(4),
        );
        for name in ["zq", "laterName"] {
            assert_eq!(found(obj, heap(name)), Some(false));
            for (at, holder) in [other, obj].into_iter().enumerate() {
                let key = JSValue::from_bits(heap(name));
                crate::object::js_object_set_field_by_name(holder, key.as_string_ptr(), 1.0);
                for key in [text(name), heap(name)] {
                    assert_eq!(found(obj, key), Some(at == 1), "{name}");
                    assert_eq!(found(other, key), Some(true), "{name}");
                    assert_eq!(probe_has(POINTER_TAG | obj as u64, key, false), at as i32);
                }
            }
        }
    });
}

/// A name the program spells and the same name made at run time are one key,
/// whatever its length and whichever of the two was stored first.
#[test]
fn a_spelled_name_and_a_late_one_are_one_key() {
    on_a_fresh_thread(|| unsafe {
        for name in
            [5, 64, 65, 98, 256, 257, 5000].map(|n| "aLongName".repeat(600)[..n].to_string())
        {
            let hash = crate::object::key_bytes_hash(name.as_ptr(), name.len());
            let (early, late) = (
                crate::object::js_object_alloc_plain(4),
                crate::object::js_object_alloc_plain(4),
            );
            let made = JSValue::from_bits(heap(&name));
            crate::object::js_object_set_field_by_name(late, made.as_string_ptr(), 1.0);
            let spelled =
                crate::string::js_string_pool_atom(name.as_ptr(), name.len() as u32, hash, 0);
            crate::object::js_object_set_field_by_name(early, spelled, 1.0);
            let site = STRING_TAG | spelled as u64;
            for obj in [early, late] {
                for key in [site, heap(&name)] {
                    assert_eq!(found(obj, key), Some(true), "{} bytes", name.len());
                    assert_eq!(probe_has(POINTER_TAG | obj as u64, key, true), 1);
                }
            }
        }
    });
}

/// The check every derived key list makes ([`derive_word`]) sees an atom that
/// its maker did not put in the table.
#[test]
#[should_panic(expected = "that the atom table does not name")]
fn a_listed_atom_without_a_table_entry_is_refused() {
    let atom = crate::string::test_untabled_atom(&"forgotten".repeat(11));
    unsafe {
        let hash = crate::string::property_atom_hash(atom);
        derive_word::assert_atom_is_tabled(STRING_TAG | atom as u64, hash);
    }
}
