use super::*;
use crate::string::js_string_from_bytes;

#[test]
fn test_set_add_and_has() {
    let set = js_set_alloc(4);
    js_set_add(set, 1.0);
    js_set_add(set, 2.0);
    js_set_add(set, 3.0);

    assert_eq!(js_set_has(set, 1.0), 1);
    assert_eq!(js_set_has(set, 2.0), 1);
    assert_eq!(js_set_has(set, 3.0), 1);
    assert_eq!(js_set_has(set, 4.0), 0);
    assert_eq!(js_set_has(set, 0.0), 0);
}

#[test]
fn native_handles_are_set_identities_across_scan_and_hash_paths() {
    use crate::value::{POINTER_TAG, addr_class};
    let handles = [
        1,
        4095,
        4096,
        4097,
        8192,
        65535,
        addr_class::COMMON_HANDLE_BAND_END - 1,
        addr_class::FETCH_HANDLE_BAND_START,
        addr_class::FETCH_HANDLE_BAND_END,
        addr_class::HANDLE_BAND_MAX - 1,
    ];
    let set = js_set_alloc(4);
    for &handle in &handles {
        let value = f64::from_bits(POINTER_TAG | handle as u64);
        assert_eq!(js_set_has(set, value), 0);
        js_set_add(set, value);
        assert_eq!(js_set_has(set, value), 1);
    }
    assert_eq!(js_set_size(set), handles.len() as u32);
    for &handle in &handles {
        let value = f64::from_bits(POINTER_TAG | handle as u64);
        assert_eq!(js_set_has(set, value), 1);
        assert_eq!(js_set_has(set, handle as f64), 0);
        assert_eq!(js_set_delete(set, value), 1);
        assert_eq!(js_set_has(set, value), 0);
    }
    assert_eq!(js_set_size(set), 0);
}

// #2872: helper to pass a Set pointer as the NaN-boxed `other` argument.
fn as_other(set: *mut SetHeader) -> f64 {
    crate::value::js_nanbox_pointer(set as i64)
}

/// A Number whose bits equal a live Set's address is a Number, not that
/// Set: the algebra methods see no `other` (and read no header at it).
#[test]
fn set_algebra_other_is_decoded_by_its_tag() {
    let a = js_set_alloc(4);
    js_set_add(a, 1.0);
    let b = js_set_alloc(4);
    js_set_add(b, 2.0);
    let forged = f64::from_bits(b as u64);
    for number in [
        forged,
        f64::from_bits(0x1000_0000),
        -f64::from_bits(0x1000_0000),
    ] {
        assert!(crate::exception::catch_js_throw(|| js_set_union(a, number)).is_err());
    }
    let u = js_set_union(a, as_other(b));
    assert_eq!(js_set_size(u), 2);
}

fn collect(set: *const SetHeader) -> Vec<f64> {
    unsafe {
        let used = (*set).used as usize;
        (0..used)
            .map(|i| *(elements_ptr(set).add(i)))
            .filter(|v| v.to_bits() != SET_HOLE_VALUE_BITS)
            .collect()
    }
}

#[test]
fn small_set_scan_lane_agrees_with_the_side_table_on_every_value_shape() {
    let set = js_set_alloc(4);
    for value in 1..=4 {
        js_set_add(set, value as f64);
    }
    for value in 1..=4 {
        assert_eq!(js_set_has(set, value as f64), 1);
    }
    assert_eq!(js_set_has(set, 5.0), 0);
    assert_eq!(js_set_has(set, 2.5), 0);
    assert_eq!(js_set_has(set, -1.0), 0);
    // Zero, -0 and NaN are the side-table's (SameValueZero).
    js_set_add(set, -0.0);
    assert_eq!(js_set_has(set, 0.0), 1);
    js_set_add(set, f64::NAN);
    assert_eq!(js_set_has(set, f64::from_bits(0x7FF8_0000_0000_0001)), 1);
    // A tagged value never takes the scan.
    let boxed_true = f64::from_bits(crate::value::TAG_TRUE);
    js_set_add(set, boxed_true);
    assert_eq!(js_set_has(set, boxed_true), 1);
    assert_eq!(js_set_has(set, 1.0), 1);
    // Delete compacts, so the scan keeps seeing exactly the members.
    js_set_delete(set, 2.0);
    assert_eq!(js_set_has(set, 2.0), 0);
    assert_eq!(js_set_has(set, 3.0), 1);
    assert_eq!(js_set_has(set, 4.0), 1);
    // Re-adding a present number is a no-op for the size.
    let size = js_set_size(set);
    js_set_add(set, 3.0);
    assert_eq!(js_set_size(set), size);
    // Clearing an empty set is a no-op that leaves it usable; clearing a
    // populated one resets the side-table (the re-added value is found,
    // the removed ones are not).
    let empty = js_set_alloc(2);
    js_set_clear(empty);
    js_set_add(empty, 3.0);
    assert_eq!(js_set_has(empty, 3.0), 1);
    js_set_clear(set);
    assert_eq!(js_set_size(set), 0);
    assert_eq!(js_set_has(set, 1.0), 0);
    js_set_add(set, 1.0);
    assert_eq!(js_set_has(set, 1.0), 1);
    js_set_clear(set);
    // Restore the members the tail below expects (2 was deleted above).
    for value in [1.0, 3.0, 4.0] {
        js_set_add(set, value);
    }
    // Growing past the scan bound hands every lookup to the side-table.
    for value in 100..120 {
        js_set_add(set, value as f64);
    }
    for value in 100..120 {
        assert_eq!(js_set_has(set, value as f64), 1);
    }
    assert_eq!(js_set_has(set, 1.0), 1);
    assert_eq!(js_set_has(set, 2.0), 0);
    assert_eq!(js_set_has(set, 120.0), 0);
}

#[test]
fn test_set_union() {
    let a = js_set_alloc(4);
    js_set_add(a, 1.0);
    js_set_add(a, 2.0);
    let b = js_set_alloc(4);
    js_set_add(b, 2.0);
    js_set_add(b, 3.0);
    let u = js_set_union(a, as_other(b));
    assert_eq!(collect(u), vec![1.0, 2.0, 3.0]);
}

#[test]
fn test_set_intersection() {
    let a = js_set_alloc(4);
    js_set_add(a, 1.0);
    js_set_add(a, 2.0);
    let b = js_set_alloc(4);
    js_set_add(b, 2.0);
    js_set_add(b, 3.0);
    let r = js_set_intersection(a, as_other(b));
    assert_eq!(collect(r), vec![2.0]);
}

#[test]
fn test_set_difference() {
    let a = js_set_alloc(4);
    js_set_add(a, 1.0);
    js_set_add(a, 2.0);
    let b = js_set_alloc(4);
    js_set_add(b, 2.0);
    js_set_add(b, 3.0);
    let r = js_set_difference(a, as_other(b));
    assert_eq!(collect(r), vec![1.0]);
}

#[test]
fn test_set_symmetric_difference() {
    let a = js_set_alloc(4);
    js_set_add(a, 1.0);
    js_set_add(a, 2.0);
    let b = js_set_alloc(4);
    js_set_add(b, 2.0);
    js_set_add(b, 3.0);
    let r = js_set_symmetric_difference(a, as_other(b));
    // `a` leftovers (1) then `b` leftovers (3) — insertion order.
    assert_eq!(collect(r), vec![1.0, 3.0]);
}

#[test]
fn test_set_predicates() {
    let a = js_set_alloc(4);
    js_set_add(a, 1.0);
    js_set_add(a, 2.0);

    let superset = js_set_alloc(4);
    js_set_add(superset, 1.0);
    js_set_add(superset, 2.0);
    js_set_add(superset, 3.0);
    assert_eq!(js_set_is_subset_of(a, as_other(superset)), 1);
    assert_eq!(js_set_is_superset_of(a, as_other(superset)), 0);

    let one = js_set_alloc(4);
    js_set_add(one, 1.0);
    assert_eq!(js_set_is_superset_of(a, as_other(one)), 1);

    let disjoint = js_set_alloc(4);
    js_set_add(disjoint, 4.0);
    assert_eq!(js_set_is_disjoint_from(a, as_other(disjoint)), 1);
    assert_eq!(js_set_is_disjoint_from(a, as_other(superset)), 0);
}

#[test]
fn test_set_add_duplicate() {
    let set = js_set_alloc(4);
    js_set_add(set, 42.0);
    js_set_add(set, 42.0);
    js_set_add(set, 42.0);

    assert_eq!(js_set_size(set), 1);
}

#[test]
fn test_set_delete() {
    let set = js_set_alloc(4);
    js_set_add(set, 1.0);
    js_set_add(set, 2.0);
    js_set_add(set, 3.0);

    // Delete existing value
    assert_eq!(js_set_delete(set, 2.0), 1);
    assert_eq!(js_set_size(set), 2);
    assert_eq!(js_set_has(set, 2.0), 0);

    // Other values still present
    assert_eq!(js_set_has(set, 1.0), 1);
    assert_eq!(js_set_has(set, 3.0), 1);

    // Delete non-existing value
    assert_eq!(js_set_delete(set, 99.0), 0);
    assert_eq!(js_set_size(set), 2);
}

#[test]
fn test_set_clear() {
    let set = js_set_alloc(4);
    js_set_add(set, 1.0);
    js_set_add(set, 2.0);
    js_set_add(set, 3.0);

    js_set_clear(set);
    assert_eq!(js_set_size(set), 0);
    assert_eq!(js_set_has(set, 1.0), 0);
    assert_eq!(js_set_has(set, 2.0), 0);
    assert_eq!(js_set_has(set, 3.0), 0);
}

#[test]
fn test_set_size_tracking() {
    let set = js_set_alloc(4);
    assert_eq!(js_set_size(set), 0);

    js_set_add(set, 1.0);
    assert_eq!(js_set_size(set), 1);

    js_set_add(set, 2.0);
    assert_eq!(js_set_size(set), 2);

    // Duplicate doesn't increase size
    js_set_add(set, 1.0);
    assert_eq!(js_set_size(set), 2);

    js_set_delete(set, 1.0);
    assert_eq!(js_set_size(set), 1);
}

#[test]
fn test_set_grow_beyond_initial_capacity() {
    let set = js_set_alloc(2);
    // Add more elements than initial capacity
    for i in 0..20 {
        js_set_add(set, i as f64);
    }

    assert_eq!(js_set_size(set), 20);
    for i in 0..20 {
        assert_eq!(js_set_has(set, i as f64), 1, "should contain {}", i);
    }
    assert_eq!(js_set_has(set, 20.0), 0);
}

#[test]
fn test_set_string_values() {
    // Create two string headers with identical content at different addresses
    let s1 = js_string_from_bytes(b"hello".as_ptr(), 5);
    let s2 = js_string_from_bytes(b"hello".as_ptr(), 5);

    // Verify they are at different addresses
    assert_ne!(s1 as usize, s2 as usize);

    // NaN-box with STRING_TAG (0x7FFF)
    let val1 = f64::from_bits(0x7FFF_0000_0000_0000 | (s1 as u64 & 0x0000_FFFF_FFFF_FFFF));
    let val2 = f64::from_bits(0x7FFF_0000_0000_0000 | (s2 as u64 & 0x0000_FFFF_FFFF_FFFF));

    let set = js_set_alloc(4);
    js_set_add(set, val1);

    // Adding string with same content (different pointer) should be duplicate
    js_set_add(set, val2);
    assert_eq!(
        js_set_size(set),
        1,
        "strings with same content should be deduplicated"
    );

    // has() should find by content
    assert_eq!(js_set_has(set, val2), 1);
}

#[test]
fn test_set_string_specialized_helpers_use_content_keys() {
    let s1 = js_string_from_bytes(b"hello".as_ptr(), 5);
    let s2 = js_string_from_bytes(b"hello".as_ptr(), 5);
    assert_ne!(s1 as usize, s2 as usize);

    let set = js_set_alloc(4);
    js_set_add_string(set, s1);
    assert_eq!(js_set_size(set), 1);
    assert_eq!(js_set_has_string(set, s2), 1);

    js_set_add_string(set, s2);
    assert_eq!(
        js_set_size(set),
        1,
        "same-content string values should deduplicate"
    );

    assert_eq!(js_set_delete_string(set, s2), 1);
    assert_eq!(js_set_has_string(set, s1), 0);
}

#[test]
fn test_set_number_specialized_helpers_preserve_numeric_values_and_fallback() {
    let set = js_set_alloc(4);

    js_set_add_number(set, -0.0);
    assert_eq!(js_set_size(set), 1);
    assert_eq!(js_set_has_number(set, 0.0), 1);
    assert!(
        !test_set_index_contains(set, 0.0),
        "small numeric Sets should not allocate an index"
    );

    js_set_add_number(set, 0.0);
    assert_eq!(
        js_set_size(set),
        1,
        "-0 and +0 should deduplicate through the numeric helper"
    );
    assert_eq!(js_set_delete_number(set, -0.0), 1);
    assert_eq!(js_set_has_number(set, 0.0), 0);

    let string = js_string_from_bytes(b"fallback".as_ptr(), 8);
    let boxed_string =
        f64::from_bits(crate::value::STRING_TAG | (string as u64 & crate::value::POINTER_MASK));
    js_set_add_number(set, boxed_string);
    assert_eq!(
        js_set_has_number(set, boxed_string),
        1,
        "nonnumeric calls to the numeric helper should preserve generic fallback semantics"
    );
    assert_eq!(js_set_delete_number(set, boxed_string), 1);
    assert_eq!(js_set_has(set, boxed_string), 0);
}

#[test]
fn test_set_i32_specialized_helpers_use_number_keys() {
    let set = js_set_alloc(4);
    js_set_add_i32(set, 42);
    js_set_add_i32(set, 42);
    assert_eq!(js_set_size(set), 1);
    assert_eq!(js_set_has_i32(set, 42), 1);
    assert_eq!(js_set_has_i32(set, -7), 0);
    // A Number has one encoding: the stored entry is the raw double.
    let entries = js_set_to_array(set);
    assert_eq!(
        crate::array::js_array_get_f64(entries, 0).to_bits(),
        42.0f64.to_bits()
    );

    let boxed = 42.0f64;
    assert_eq!(js_set_has(set, boxed), 1);
    assert_eq!(js_set_delete_i32(set, 42), 1);
    assert_eq!(js_set_has(set, boxed), 0);
    assert_eq!(js_set_delete_i32(set, 42), 0);
}

#[test]
fn test_set_u32_specialized_helpers_use_number_keys() {
    let set = js_set_alloc(4);
    js_set_add_u32(set, u32::MAX);
    js_set_add_u32(set, u32::MAX);
    assert_eq!(js_set_size(set), 1);
    assert_eq!(js_set_has_u32(set, u32::MAX), 1);
    assert_eq!(js_set_has_u32(set, 7), 0);

    let boxed = u32::MAX as f64;
    assert_eq!(js_set_has(set, boxed), 1);
    assert_eq!(js_set_delete_u32(set, u32::MAX), 1);
    assert_eq!(js_set_has(set, boxed), 0);
    assert_eq!(js_set_delete_u32(set, u32::MAX), 0);
}

#[test]
fn test_set_f32_specialized_helpers_use_number_keys() {
    let set = js_set_alloc(4);
    js_set_add_f32(set, 1.5);
    js_set_add_f32(set, 1.5);
    assert_eq!(js_set_size(set), 1);
    assert_eq!(js_set_has_f32(set, 1.5), 1);
    assert_eq!(js_set_has_f32(set, -2.25), 0);

    let boxed = 1.5_f64;
    assert_eq!(js_set_has(set, boxed), 1);
    assert_eq!(js_set_delete_f32(set, 1.5), 1);
    assert_eq!(js_set_has(set, boxed), 0);
    assert_eq!(js_set_delete_f32(set, 1.5), 0);
}

#[test]
fn test_set_bool_specialized_helpers_use_boolean_keys() {
    let set = js_set_alloc(4);
    js_set_add_bool(set, 1);
    js_set_add_bool(set, 1);
    assert_eq!(js_set_size(set), 1);
    assert_eq!(js_set_has_bool(set, 1), 1);
    assert_eq!(js_set_has_bool(set, 0), 0);

    let boxed = f64::from_bits(crate::value::TAG_TRUE);
    assert_eq!(js_set_has(set, boxed), 1);
    assert_eq!(js_set_delete_bool(set, 1), 1);
    assert_eq!(js_set_has(set, boxed), 0);
    assert_eq!(js_set_delete_bool(set, 1), 0);
}

#[test]
fn test_set_mixed_number_values() {
    let set = js_set_alloc(4);

    // Various number values
    js_set_add(set, 0.0);
    js_set_add(set, -1.0);
    js_set_add(set, 3.25);
    js_set_add(set, f64::INFINITY);
    js_set_add(set, f64::NEG_INFINITY);

    assert_eq!(js_set_size(set), 5);
    assert_eq!(js_set_has(set, 0.0), 1);
    assert_eq!(js_set_has(set, -1.0), 1);
    assert_eq!(js_set_has(set, 3.25), 1);
    assert_eq!(js_set_has(set, f64::INFINITY), 1);
    assert_eq!(js_set_has(set, f64::NEG_INFINITY), 1);
}

#[test]
fn test_set_large() {
    let set = js_set_alloc(4);
    let n = 1000;

    for i in 0..n {
        js_set_add(set, i as f64);
    }
    assert_eq!(js_set_size(set), n);

    // Verify all values present
    for i in 0..n {
        assert_eq!(js_set_has(set, i as f64), 1, "should contain {}", i);
    }

    // Values outside range not present
    assert_eq!(js_set_has(set, n as f64), 0);
    assert_eq!(js_set_has(set, -1.0), 0);
}

#[test]
fn test_set_delete_and_re_add() {
    let set = js_set_alloc(4);
    js_set_add(set, 1.0);
    js_set_add(set, 2.0);
    js_set_add(set, 3.0);

    js_set_delete(set, 2.0);
    assert_eq!(js_set_has(set, 2.0), 0);

    // Re-add the deleted value
    js_set_add(set, 2.0);
    assert_eq!(js_set_has(set, 2.0), 1);
    assert_eq!(js_set_size(set), 3);
}

#[test]
fn test_set_to_array_roundtrip() {
    let set = js_set_alloc(4);
    js_set_add(set, 10.0);
    js_set_add(set, 20.0);
    js_set_add(set, 30.0);

    let arr = js_set_to_array(set);
    assert_eq!(crate::array::js_array_length(arr), 3);

    // Verify all values are in the array
    let mut found = [false; 3];
    for i in 0..3 {
        let val = crate::array::js_array_get_f64(arr, i);
        if val == 10.0 {
            found[0] = true;
        }
        if val == 20.0 {
            found[1] = true;
        }
        if val == 30.0 {
            found[2] = true;
        }
    }
    assert!(found.iter().all(|&f| f), "all values should be in array");
}

// --- String comparison tests (Phase 0D) ---

#[test]
fn test_strings_equal_same_content() {
    let s1 = js_string_from_bytes(b"test".as_ptr(), 4);
    let s2 = js_string_from_bytes(b"test".as_ptr(), 4);
    assert_ne!(s1 as usize, s2 as usize);
    assert!(unsafe { strings_equal(s1, s2) });
}

#[test]
fn test_strings_equal_different_length() {
    let s1 = js_string_from_bytes(b"hello".as_ptr(), 5);
    let s2 = js_string_from_bytes(b"hi".as_ptr(), 2);
    assert!(!unsafe { strings_equal(s1, s2) });
}

#[test]
fn test_strings_equal_same_pointer() {
    let s1 = js_string_from_bytes(b"hello".as_ptr(), 5);
    // Same pointer should be equal
    assert!(unsafe { strings_equal(s1, s1) });
}

#[test]
fn test_strings_equal_empty() {
    let s1 = js_string_from_bytes(std::ptr::null(), 0);
    let s2 = js_string_from_bytes(std::ptr::null(), 0);
    assert!(unsafe { strings_equal(s1, s2) });
}

#[test]
fn test_strings_equal_different_content() {
    let s1 = js_string_from_bytes(b"abc".as_ptr(), 3);
    let s2 = js_string_from_bytes(b"abd".as_ptr(), 3);
    assert!(!unsafe { strings_equal(s1, s2) });
}

#[test]
fn test_jsvalue_eq_numbers() {
    assert!(jsvalue_eq(1.0, 1.0));
    assert!(jsvalue_eq(0.0, 0.0));
    assert!(!jsvalue_eq(1.0, 2.0));
}

#[test]
fn test_jsvalue_eq_cross_tag_strings() {
    let s1 = js_string_from_bytes(b"hello".as_ptr(), 5);
    let s2 = js_string_from_bytes(b"hello".as_ptr(), 5);

    // STRING_TAG
    let val1 = f64::from_bits(0x7FFF_0000_0000_0000 | (s1 as u64 & 0x0000_FFFF_FFFF_FFFF));
    // POINTER_TAG (different tag, same content)
    let val2 = f64::from_bits(0x7FFD_0000_0000_0000 | (s2 as u64 & 0x0000_FFFF_FFFF_FFFF));

    assert!(
        jsvalue_eq(val1, val2),
        "cross-tag strings with same content should be equal"
    );
}

/// `gc_element_slot_range`'s defensive tripwire must reject an
/// `elements` word that is not a plausible heap address — a NaN-boxed
/// JSValue (top bits 0x7FFD), a low garbage address below the handle
/// band, and a handle-band id — while still accepting a genuine
/// system-allocator `elements` pointer. The previous `>> 47` cutoff
/// only caught the NaN-box signature and accepted low / handle-band
/// garbage; the unified `is_plausible_heap_addr` classifier closes
/// both gaps and is platform-correct.
#[test]
fn test_gc_element_slot_range_rejects_implausible_elements() {
    // Genuine Set: elements is a real system-allocator pointer.
    let set = js_set_alloc(4);
    js_set_add(set, 1.0);
    assert!(
        unsafe { gc_element_slot_range(set) }.is_some(),
        "genuine Set elements must yield a slot range"
    );

    // Build a stack SetHeader so we can control `elements` directly.
    let mut header = SetHeader {
        size: 1,
        capacity: 4,
        elements: std::ptr::null_mut(),
        meta: std::ptr::null_mut(),
        used: 1,
        compaction_epoch: 0,
        store: std::ptr::null_mut(),
        first_live: 0,
    };

    let cases: &[(&str, *mut f64)] = &[
        // NaN-boxed JSValue (POINTER_TAG 0x7FFD) — the fabricated-Map
        // signature that crashes on dereference.
        ("nan-box", 0x7FFD_0000_0000_1000u64 as *mut f64),
        // Low address below the handle band — the old `>> 47` check
        // accepted this (0 >> 47 == 0), letting the collector derive a
        // slot range from an unmapped / unrelated low address.
        ("low-addr", 0x4000u64 as *mut f64),
        // Handle-band id (within the band below HANDLE_BAND_MAX).
        ("handle-band", 0x80000u64 as *mut f64),
    ];

    for &(label, fake_elements) in cases {
        header.elements = fake_elements;
        let got = unsafe { gc_element_slot_range(&mut header as *mut SetHeader) };
        assert!(
            got.is_none(),
            "elements={label} must be rejected by the tripwire, got {got:?}"
        );
    }
}
