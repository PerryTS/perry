//! Each fixture proves the owner and its only payload edge existed during a
//! copying collection, then reads the rewritten payload after that collection.
use super::*;

const TEXT: &[u8] = b"layout-moving-child";
fn text() -> usize {
    crate::string::js_string_from_bytes(TEXT.as_ptr(), TEXT.len() as u32) as usize
}

fn move_root(owner: usize, minimum_copies: usize) -> usize {
    js_shadow_slot_set(0, ptr_bits(owner));
    let before = gc_collection_count();
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert!(
        gc_collection_count() > before,
        "the collection must have run"
    );
    assert!(
        trace.copying_nursery.copied_objects >= minimum_copies,
        "the live graph must be copied"
    );
    assert!(whole_heap_kinds::assert_whole_heap_kinds() > 0);
    let moved = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert!(
 crate::gc::kept_in_place(moved, owner),
 "page heap: the value must name the same cell after the call, and a collection must have reached it"
);
    moved
}

fn moved_text(bits: u64, before: usize) {
    let after = (bits & POINTER_MASK) as usize;
    assert_ne!(after, before, "the sole payload edge must be rewritten");
    unsafe { assert_string_bytes(after as *const crate::StringHeader, TEXT) };
}

fn array_case(kind: &str) {
    let _gc = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let child = text();
    let mut arr = if kind == "push" {
        crate::array::js_array_alloc(8)
    } else {
        crate::array::js_array_alloc_with_length(8)
    };
    let index = if kind == "sparse" { 6 } else { 1 };
    if kind == "push" {
        arr = crate::array::js_array_push_f64(arr, 1.5);
        arr = crate::array::js_array_push_f64(arr, f64::from_bits(string_bits(child)));
    } else {
        crate::array::js_array_set_f64(arr, index, f64::from_bits(string_bits(child)));
    }
    if kind == "growth" {
        let stub = arr;
        arr = crate::array::js_array_grow(arr, 128);
        assert_ne!(arr, stub);
        unsafe {
            assert_ne!(
                (*header_from_user_ptr(stub.cast())).gc_flags & GC_FLAG_FORWARDED,
                0
            );
        }
        // Root the forwarding stub, so the collector must follow the hop too.
        let moved = move_root(stub as usize, 2) as *mut crate::array::ArrayHeader;
        moved_text(
            crate::array::js_array_get_f64(moved, index).to_bits(),
            child,
        );
    } else {
        let moved = move_root(arr as usize, 2) as *mut crate::array::ArrayHeader;
        moved_text(
            crate::array::js_array_get_f64(moved, index).to_bits(),
            child,
        );
        if kind == "sparse" {
            unsafe {
                assert_eq!(
                    *crate::array::array_elements_ptr(moved),
                    crate::value::TAG_HOLE
                );
            }
        }
    }
}

#[test]
fn moving_push_built_mixed_array() {
    array_case("push");
}
#[test]
fn moving_holey_sparse_array() {
    array_case("sparse");
}

extern "C" fn callback(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    1.5
}
