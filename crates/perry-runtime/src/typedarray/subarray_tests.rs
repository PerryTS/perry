//! %TypedArray%.prototype.subarray: the view made in one step is the view the
//! steps of the specification make, and it builds no `ArrayBuffer` object.
use super::*;
use crate::typedarray_view::{js_typed_array_backing_buffer, js_typed_array_byte_offset};

fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// A program that takes views in a loop pays for each view only: the array
/// it takes them from keeps no property bag and no `ArrayBuffer` object.
#[test]
fn a_default_subarray_builds_no_array_buffer() {
    let _no_move = crate::gc::GcSuppressScope::new();
    for kind in [KIND_UINT8, KIND_INT16, KIND_FLOAT64] {
        let ta = typed_array_alloc(kind, 8);
        let view = js_typed_array_subarray(ta, 1, 2.0, 1, 5.0);
        assert_ne!(view, ta);
        unsafe {
            assert!(crate::buffer::store::bag(ta as usize).is_null());
            assert_eq!(element_length(view), 3);
        }
        assert_eq!(
            js_typed_array_byte_offset(view) as usize,
            2 * elem_size_for_kind(kind)
        );
        js_typed_array_set(view, 1, 7.0);
        assert_eq!(js_typed_array_get(ta, 3), 7.0);
        // Asked for, the buffer is one object for both.
        let buffer = js_typed_array_backing_buffer(view);
        assert_eq!(buffer, js_typed_array_backing_buffer(ta));
        // And a view taken after that is the same kind of view.
        let later = js_typed_array_subarray(ta, 1, 2.0, 1, 5.0);
        assert_eq!(js_typed_array_backing_buffer(later), buffer);
        assert_eq!(js_typed_array_get(later, 1), 7.0);
    }
}

#[test]
fn subarray_ranges_follow_the_relative_index_rules() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let ta = typed_array_alloc(KIND_INT32, 10);
    for i in 0..10 {
        js_typed_array_set(ta, i, i as f64);
    }
    let inner = js_typed_array_subarray(ta, 1, 2.0, 1, 9.0);
    let (nan, inf) = (f64::NAN, f64::INFINITY);
    for (begin, end, offset, len) in [
        (Some(0.0), Some(7.0), 2, 7),
        (Some(1.9), Some(-1.9), 3, 5),
        (Some(-3.0), None, 6, 3),
        (Some(-0.5), Some(1.0), 2, 1),
        (Some(-100.0), Some(100.0), 2, 7),
        (Some(-inf), Some(inf), 2, 7),
        (Some(nan), Some(nan), 2, 0),
        (Some(5.0), Some(2.0), 7, 0),
        (Some(inf), None, 9, 0),
        (Some(undefined()), Some(undefined()), 2, 7),
        (None, None, 2, 7),
    ] {
        let view = js_typed_array_subarray(
            inner,
            i32::from(begin.is_some()),
            begin.unwrap_or(0.0),
            i32::from(end.is_some()),
            end.unwrap_or(0.0),
        );
        let label = format!("{begin:?} {end:?}");
        assert_eq!(unsafe { element_length(view) }, len, "{label}");
        assert_eq!(js_typed_array_byte_offset(view), offset * 4, "{label}");
        if len > 0 {
            assert_eq!(js_typed_array_get(view, 0), offset as f64, "{label}");
        }
    }
}

/// The owner of such a view is no byte cell: its fields mean something else,
/// so the view of a view takes the long way.
#[test]
fn a_view_of_a_native_arena_is_not_made_in_one_step() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let owner = crate::native_arena::js_native_arena_alloc(32);
    let view =
        crate::native_arena::js_native_arena_view(owner as u64, KIND_UINT32 as i32, 4, 4) as usize;
    let cell = TypedArrayCell::admit(view).expect("a typed array");
    assert!(cell.is_native_view());
    assert!(crate::typedarray_view::default_subarray(&cell, Some(1.0), Some(2.0)).is_none());
}

/// An array whose memory is gone, shorter than the array says, or followed by
/// the array's length takes the steps of the specification.
#[test]
fn a_view_of_changed_memory_is_not_made_in_one_step() {
    use crate::typedarray_view::{default_subarray, default_subarray_bytes, js_typed_array_view};
    let _no_move = crate::gc::GcSuppressScope::new();
    let short = |ta: *mut TypedArrayHeader, begin: f64, end: Option<f64>| {
        let cell = TypedArrayCell::admit(ta as usize).expect("a typed array");
        let view = default_subarray(&cell, Some(begin), end).is_some();
        let bytes = default_subarray_bytes(&cell, Some(begin), end).is_some();
        (view, bytes)
    };
    let buffer = crate::buffer::alloc_resizable_array_buffer(16, 32) as usize;
    let boxed = crate::value::js_nanbox_pointer(buffer as i64);
    let fixed = js_typed_array_view(KIND_UINT8 as i32, boxed, 4.0, 8.0);
    let tracking = js_typed_array_view(KIND_UINT8 as i32, boxed, 4.0, undefined());
    assert_eq!(short(fixed, 1.0, None), (true, true));
    assert_eq!(short(tracking, 1.0, None), (false, false));
    assert_eq!(short(tracking, 1.0, Some(3.0)), (false, false));
    crate::buffer::array_buffer_resize(buffer, &[2.0]);
    assert_eq!(short(fixed, 0.0, Some(0.0)), (false, false));
    crate::buffer::array_buffer_resize(buffer, &[16.0]);
    assert_eq!(short(fixed, 1.0, None), (true, true));

    let plain = typed_array_alloc(KIND_UINT8, 8);
    let owner = js_typed_array_backing_buffer(plain) as usize;
    assert_eq!(short(plain, 1.0, None), (true, true));
    crate::buffer::detach_array_buffer(owner);
    assert_eq!(short(plain, 0.0, Some(0.0)), (false, false));
}

/// A dead view frees nothing outside the heap, and a cell that owns memory
/// still does.
#[test]
fn only_a_cell_with_foreign_bytes_has_something_to_release() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let owned = crate::buffer::buffer_alloc_owned(64, 64) as usize;
    assert!(crate::buffer::is_foreign_backed_buffer(owned));
    let inline = typed_array_alloc(KIND_UINT8, 8);
    let view = js_typed_array_subarray(inline, 1, 2.0, 0, 0.0);
    crate::buffer::finalize_collected_dead_buffer(view as usize);
    crate::buffer::finalize_collected_dead_buffer(inline as usize);
    crate::buffer::finalize_collected_dead_buffer(owned);
}
