//! `String.prototype.split` at any result size: the result is born young (a
//! large one in young large storage), so its parts are born young too and a
//! dropped split dies at one minor instead of being held by an old result.

use super::super::*;
use super::support::*;

/// Parts whose result array crosses the pointer-bearing large cutoff
/// (`LARGE_POINTER_BEARING_OBJECT_THRESHOLD_BYTES`), with margin.
const LARGE_RESULT_PARTS: usize = (LARGE_POINTER_BEARING_OBJECT_THRESHOLD_BYTES / 8) * 2 + 17;

fn expected_part(i: usize) -> String {
    format!("w{i:x}")
}

/// `"w0 w1 w2 …"` with `parts` parts, as a heap string.
fn split_source(parts: usize) -> *mut crate::StringHeader {
    let mut text = String::new();
    for i in 0..parts {
        if i > 0 {
            text.push(' ');
        }
        text.push_str(&expected_part(i));
    }
    crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32)
}

fn split_on_space(source: *mut crate::StringHeader) -> *mut crate::array::ArrayHeader {
    let space = crate::string::js_string_from_bytes(b" ".as_ptr(), 1);
    crate::string::js_string_split(source, space)
}

unsafe fn part_ptr(arr: *const crate::array::ArrayHeader, i: usize) -> *const crate::StringHeader {
    let elements = crate::array::array_elements_ptr(arr) as *const u64;
    (*elements.add(i) & POINTER_MASK) as *const crate::StringHeader
}

/// Every part of the split rooted in shadow slot `slot` still reads back.
fn assert_parts_intact(slot: u32, parts: usize) {
    let arr = (js_shadow_slot_get(slot) & POINTER_MASK) as *const crate::array::ArrayHeader;
    unsafe {
        assert_eq!((*arr).length as usize, parts);
        for i in 0..parts {
            assert_string_bytes(part_ptr(arr, i), expected_part(i).as_bytes());
        }
    }
}

fn is_young(addr: usize) -> bool {
    matches!(
        crate::arena::classify_heap_generation(addr),
        crate::arena::HeapGeneration::Nursery
    )
}

#[test]
fn split_into_large_result_births_young_parts_and_one_minor_frees_them() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();

    let source = split_source(LARGE_RESULT_PARTS);
    js_shadow_slot_set(1, string_bits(source as usize));
    let arr = split_on_space(source);
    js_shadow_slot_set(0, ptr_bits(arr as usize));
    assert!(
        is_young(arr as usize) && crate::arena::is_large_storage(arr as usize),
        "premise: the large result is young large storage"
    );
    unsafe {
        for i in 0..LARGE_RESULT_PARTS {
            assert!(
                is_young(part_ptr(arr, i) as usize),
                "part {i} is born young"
            );
        }
    }
    assert_eq!(
        remembered_set_size(),
        0,
        "young stores into a young result remember nothing"
    );

    // Kept: one minor promotes the result at its address with its parts.
    let _ = collect_minor_trace(GcTriggerKind::Direct);
    assert_eq!(
        (js_shadow_slot_get(0) & POINTER_MASK) as usize,
        arr as usize
    );
    assert_parts_intact(0, LARGE_RESULT_PARTS);
    js_shadow_slot_set(1, 0);
    js_gc_collect();
    assert_parts_intact(0, LARGE_RESULT_PARTS);

    // Dropped: a fresh large split and all its parts die at one minor.
    let source = split_source(LARGE_RESULT_PARTS);
    let dropped = split_on_space(source) as usize;
    let _ = collect_minor_trace(GcTriggerKind::Direct);
    assert_eq!(
        crate::arena::classify_heap_space(dropped),
        crate::arena::HeapSpace::Unknown
    );
    js_shadow_slot_set(0, 0);
}

#[test]
fn split_into_young_result_keeps_young_parts() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();

    let source = split_source(64);
    let arr = split_on_space(source);
    assert!(
        crate::arena::pointer_in_nursery(arr as usize),
        "premise: a 64-part result is born young"
    );
    unsafe {
        for i in 0..64 {
            let part = part_ptr(arr, i) as usize;
            assert!(
                crate::arena::pointer_in_nursery(part),
                "part {i} of a young result stays young"
            );
            assert_string_bytes(
                part as *const crate::StringHeader,
                expected_part(i).as_bytes(),
            );
        }
    }
}

