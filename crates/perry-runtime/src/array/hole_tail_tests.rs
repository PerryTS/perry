//! The `[length, capacity)` hole invariant and the array allocation ceiling.
//!
//! Emitted element reads bound an index by `capacity` and read a slot past
//! `length` as a hole, so every length decrease must leave `TAG_HOLE` in the
//! vacated slots (`array_truncate_length`). These tests read the raw slots and
//! run the collector's verifier (`gc::verify_array_hole_tails`), which is what
//! turns red when a shrinking path skips the write.

use super::header::array_has_raw_f64_layout_flag;
use super::*;

fn boxed_string(text: &str) -> f64 {
    let s = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    crate::value::js_nanbox_string(s as i64)
}

unsafe fn raw_slot(arr: *mut ArrayHeader, index: usize) -> u64 {
    *array_elements_ptr(clean_arr_ptr_mut(arr)).add(index)
}

fn assert_tail_is_holes(arr: *mut ArrayHeader, what: &str) {
    unsafe {
        let arr = clean_arr_ptr_mut(arr);
        for i in (*arr).length..(*arr).capacity {
            assert_eq!(
                raw_slot(arr, i as usize),
                crate::value::TAG_HOLE,
                "{what}: slot {i} past length {} is not a hole",
                (*arr).length
            );
        }
    }
    assert_eq!(
        crate::gc::verify_array_hole_tails(),
        None,
        "{what}: the collector's verifier found a non-hole slot past length"
    );
}

fn three_strings() -> *mut ArrayHeader {
    let mut arr = js_array_alloc(4);
    for text in ["alpha", "beta", "gamma"] {
        arr = js_array_push_f64(arr, boxed_string(text));
    }
    arr
}

#[test]
fn pop_leaves_a_hole_in_the_vacated_slot() {
    let arr = three_strings();
    let popped = js_array_pop_f64(arr);
    assert_ne!(popped.to_bits(), crate::value::TAG_HOLE);
    assert_eq!(js_array_length(arr), 2);
    assert_tail_is_holes(arr, "pop");
}

/// A pop, then `length++`, then a read of the re-exposed index: `undefined`,
/// never the popped value.
#[test]
fn pop_then_grow_reads_hole() {
    let arr = three_strings();
    js_array_pop_f64(arr);
    js_array_set_length(arr, 3.0);
    assert_eq!(
        js_array_get_f64(arr, 2).to_bits(),
        crate::value::TAG_UNDEFINED,
        "the popped element must not come back"
    );
}

#[test]
fn length_assignment_leaves_holes() {
    let arr = three_strings();
    js_array_set_length(arr, 1.0);
    assert_tail_is_holes(arr, "length = 1");
    let arr = three_strings();
    js_array_set_length(arr, 0.0);
    assert_tail_is_holes(arr, "length = 0");
}

#[test]
fn splice_that_shrinks_leaves_holes() {
    let arr = three_strings();
    // Returns the removed elements; the receiver comes back through out_arr.
    let mut receiver: *mut ArrayHeader = std::ptr::null_mut();
    let removed = js_array_splice(arr, 0, 2, std::ptr::null(), 0, &mut receiver);
    assert_eq!(js_array_length(removed), 2);
    let arr = receiver;
    assert_eq!(js_array_length(arr), 1);
    assert_tail_is_holes(arr, "splice(0, 2)");
}

#[test]
fn shift_leaves_holes() {
    let arr = three_strings();
    js_array_shift_f64(arr);
    assert_tail_is_holes(arr, "shift");
}

/// `GcHeader.size` is a `u32`: a backing store whose allocation does not fit
/// raises `RangeError: Invalid array length` before anything is reserved. Raise
/// the ceiling and this request reaches `gc_header_size_word`'s panic instead.
#[test]
fn capacity_past_the_size_ceiling_is_a_range_error() {
    // GcHeader + ArrayHeader (the element-kind word made the header 24 bytes).
    const OVERHEAD: u64 =
        (crate::gc::GC_HEADER_SIZE + std::mem::size_of::<super::ArrayHeader>()) as u64;
    const {
        assert!(
            super::alloc::ARRAY_MAX_CAPACITY as u64 * 8 + OVERHEAD <= u32::MAX as u64
                && (super::alloc::ARRAY_MAX_CAPACITY as u64 + 1) * 8 + OVERHEAD > u32::MAX as u64
        )
    };
    let outcome = crate::exception::catch_js_throw(|| {
        js_array_alloc(super::alloc::ARRAY_MAX_CAPACITY + 1) as usize
    });
    let thrown = outcome.expect_err("an allocation past the ceiling must throw");
    let err = (thrown.to_bits() & crate::value::POINTER_MASK) as *mut crate::error::ErrorHeader;
    let msg = crate::error::js_error_get_message(err);
    let text = unsafe { crate::object::has_own_helpers::str_from_string_header(msg) }
        .expect("the message is UTF-8")
        .to_string();
    assert_eq!(text, "Invalid array length");
}

/// Slots classified by a layout rebuild while `arr.length` drops to `to`.
fn slots_rescanned_truncating(arr: *mut ArrayHeader, to: u32) -> usize {
    super::header_gc_slots::test_reset_dense_move_layout_classified_slots();
    js_array_set_length(arr, f64::from(to));
    super::header_gc_slots::test_dense_move_layout_classified_slots()
}

fn built(len: u32, value: impl Fn(u32) -> f64) -> *mut ArrayHeader {
    let mut arr = js_array_alloc(len);
    for i in 0..len {
        arr = js_array_push_f64(arr, value(i));
    }
    arr
}

/// Removing a short suffix must not re-read the survivors, whatever they are,
/// and must leave the array as a `pop` loop would.
#[test]
fn short_truncation_does_not_rescan_survivors() {
    const N: u32 = 1000;
    let _no_gc = crate::gc::GcSuppressScope::new();
    let object =
        |_: u32| crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
    let hole = f64::from_bits(crate::value::TAG_HOLE);
    let cases: [(&str, &dyn Fn(u32) -> f64); 5] = [
        ("number", &|i| f64::from(i)),
        ("object", &object),
        ("string", &|i| boxed_string(&format!("s{i}"))),
        ("mixed", &|i| {
            if i % 2 == 0 {
                f64::from(i)
            } else {
                boxed_string("m")
            }
        }),
        ("holey", &|i| if i % 3 == 0 { hole } else { f64::from(i) }),
    ];
    for (what, value) in cases {
        let arr = built(N, value);
        let kept: Vec<u64> = (0..N - 3)
            .map(|i| unsafe { raw_slot(arr, i as usize) })
            .collect();
        assert_eq!(slots_rescanned_truncating(arr, N - 3), 0, "{what}");
        assert_eq!(js_array_length(arr), N - 3, "{what}");
        assert_tail_is_holes(arr, what);
        for (i, bits) in kept.iter().enumerate() {
            assert_eq!(unsafe { raw_slot(arr, i) }, *bits, "{what}: survivor {i}");
        }
        js_array_set_length(arr, f64::from(N));
        for i in N - 3..N {
            assert_eq!(
                js_array_get_f64(arr, i).to_bits(),
                crate::value::TAG_UNDEFINED,
                "{what}: regrown slot {i}"
            );
        }
    }
}

/// A truncation that removes at least as much as it keeps still rebuilds: it is
/// paid for by the removed slots and can recover a tighter layout.
#[test]
fn long_truncation_rebuilds_the_layout_from_the_survivors() {
    let _no_gc = crate::gc::GcSuppressScope::new();
    for keep in [0u32, 1, 4] {
        let arr = built(8, |i| {
            if i == 7 {
                boxed_string("p")
            } else {
                f64::from(i)
            }
        });
        assert!(!unsafe { array_has_raw_f64_layout_flag(arr) }, "premise");
        assert_eq!(slots_rescanned_truncating(arr, keep), keep as usize);
        assert!(unsafe { array_has_raw_f64_layout_flag(arr) }, "keep {keep}");
        assert_tail_is_holes(arr, "long truncation");
    }
}

/// The one thing a short truncation gives up: the numeric claim that a removed
/// pointer had retired stays retired, and the values read back unchanged.
#[test]
fn short_truncation_of_the_only_pointer_keeps_the_values() {
    let _no_gc = crate::gc::GcSuppressScope::new();
    let arr = built(8, |i| {
        if i == 7 {
            boxed_string("p")
        } else {
            f64::from(i)
        }
    });
    assert_eq!(slots_rescanned_truncating(arr, 7), 0);
    assert!(!unsafe { array_has_raw_f64_layout_flag(arr) });
    for i in 0..7 {
        assert_eq!(js_array_get_f64(arr, i), f64::from(i));
    }
    assert_tail_is_holes(arr, "only pointer truncated");
}
