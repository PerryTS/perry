//! The bulk append states what element-by-element pushes state.

use super::dense_append::{
    append_dense_run, append_if_plain, dense_spread_birth, js_array_literal_push,
    js_array_push_spread,
};
use super::*;
use crate::gc::{
    GC_ARRAY_ELEMENT_SHAPE, GC_ARRAY_RAW_F64_HOLES, GC_ARRAY_RAW_F64_LAYOUT,
    GC_LAYOUT_ALL_POINTERS, GC_LAYOUT_POINTER_FREE, GC_LAYOUT_STATE_MASK,
};
use crate::value::{TAG_HOLE, TAG_NULL, TAG_UNDEFINED};

const CLAIMS: u16 = GC_ARRAY_RAW_F64_LAYOUT
    | GC_ARRAY_RAW_F64_HOLES
    | GC_ARRAY_ELEMENT_SHAPE
    | GC_LAYOUT_ALL_POINTERS
    | GC_LAYOUT_STATE_MASK;

fn object() -> f64 {
    crate::value::js_nanbox_pointer(js_array_alloc(0) as i64)
}

/// An object of the one class that [`kinds`] builds a shape-proven array from.
fn instance() -> f64 {
    crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0x0007_4811, 2) as i64)
}

fn string() -> f64 {
    let text = "a string on the heap";
    let string = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    crate::value::js_nanbox_string(string as i64)
}

fn kinds() -> Vec<Vec<f64>> {
    let (hole, null) = (f64::from_bits(TAG_HOLE), f64::from_bits(TAG_NULL));
    let int32 = f64::from_bits(0x7FFE_0000_0000_0007);
    vec![
        vec![],
        vec![1.0, -0.0, f64::NAN],
        vec![object(), object()],
        vec![1.0, object()],
        vec![object(), 1.0],
        vec![null, 2.0],
        vec![null, int32],
        vec![string(), string()],
        vec![1.0, null, string()],
        vec![1.0, hole, 3.0],
        vec![object(), hole],
        vec![instance(), instance()],
    ]
}

fn build(values: &[f64], room: u32) -> *mut ArrayHeader {
    let mut array = js_array_alloc(values.len() as u32 + room);
    for &value in values {
        array = if value.to_bits() == TAG_HOLE {
            js_array_push_hole(array)
        } else {
            js_array_push_f64(array, value)
        };
    }
    // The proofs that a loop over the array asks for.
    unsafe { rebuild_array_numeric_raw_f64_allow_holes(array) };
    js_array_ensure_element_shape(array);
    array
}

#[test]
fn the_kinds_cover_the_claims_a_run_can_break() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let claims = kinds().iter().fold(0, |all, values| {
        all | unsafe { array_object_flags_resolved(build(values, 0)) }
    });
    assert_eq!(claims & CLAIMS, CLAIMS);
}

unsafe fn words(array: *const ArrayHeader) -> Vec<u64> {
    let elements = array_elements_ptr(array) as *const u64;
    (0..(*array).length as usize)
        .map(|i| *elements.add(i))
        .collect()
}

unsafe fn state(array: *const ArrayHeader) -> (Vec<u64>, u16, u32) {
    let claims = array_object_flags_resolved(array) & CLAIMS;
    (words(array), claims, (*array).ek_prefix)
}

#[test]
fn a_run_leaves_the_state_of_as_many_pushes() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let kinds = kinds();
    for start in &kinds {
        for run in &kinds {
            unsafe {
                let source = build(run, 0);
                let bulk = build(start, run.len() as u32);
                append_dense_run(bulk, source, (*source).length);
                let read: Vec<f64> = run
                    .iter()
                    .map(|v| match v.to_bits() {
                        TAG_HOLE => f64::from_bits(TAG_UNDEFINED),
                        _ => *v,
                    })
                    .collect();
                let mut pushed = build(start, run.len() as u32);
                for value in read {
                    pushed = js_array_push_f64(pushed, value);
                }
                assert_eq!(state(bulk), state(pushed), "{start:?} then {run:?}");
            }
        }
    }
}

#[test]
fn a_run_that_outgrows_the_array_follows_its_elements() {
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let source = build(&[2.0; 40], 0);
        let grown = append_if_plain(build(&[1.0], 0), source).expect("a plain array");
        assert_eq!(
            words(grown),
            [vec![1.0f64.to_bits()], words(source)].concat()
        );
    }
}

#[test]
fn a_birth_from_a_spread_is_the_append_to_an_empty_array() {
    let _no_move = crate::gc::GcSuppressScope::new();
    for run in &kinds() {
        unsafe {
            let source = build(run, 0);
            let born = dense_spread_birth(source, 3);
            let twin = js_array_alloc((*source).length + 3);
            append_dense_run(twin, source, (*source).length);
            assert_eq!(state(born), state(twin), "{run:?}");
            assert!((*born).capacity >= (*born).length + 3);
            let slack = array_elements_ptr(born) as *const u64;
            for i in (*born).length..(*born).capacity {
                assert_eq!(*slack.add(i as usize), TAG_HOLE);
            }
        }
    }
}

#[test]
fn a_birth_copies_every_length() {
    let _no_move = crate::gc::GcSuppressScope::new();
    for n in 0..20 {
        let values: Vec<f64> = (0..n).map(|i| f64::from(i) + 0.5).collect();
        let born = dense_spread_birth(build(&values, 0), 1);
        let bits: Vec<u64> = values.iter().map(|v| v.to_bits()).collect();
        unsafe { assert_eq!(words(born), bits) };
    }
}

#[test]
fn a_literal_push_leaves_the_state_of_a_push() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let kinds = kinds();
    // A number may also arrive as a tagged int32.
    let int32 = f64::from_bits(0x7FFE_0000_0000_0007);
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let values = [1.5, -0.0, f64::NAN, int32, undefined, object(), instance()];
    for start in &kinds {
        for value in values {
            for room in [0, 1] {
                unsafe {
                    let literal = js_array_literal_push(build(start, room), value);
                    let pushed = js_array_push_f64(build(start, room), value);
                    assert_eq!(state(literal), state(pushed), "{start:?} then {value:?}");
                }
            }
        }
    }
}

#[test]
fn a_run_of_numbers_or_objects_notes_no_slot() {
    let _no_move = crate::gc::GcSuppressScope::new();
    for run in [vec![1.0; 50], (0..50).map(|_| object()).collect()] {
        let source = build(&run, 0);
        let before = crate::object::TEST_LAYOUT_NOTE_SLOT_CALLS.with(std::cell::Cell::get);
        let born = dense_spread_birth(source, 1);
        let after = crate::object::TEST_LAYOUT_NOTE_SLOT_CALLS.with(std::cell::Cell::get);
        assert_eq!(after, before);
        let claims = unsafe { array_object_flags_resolved(born) } & CLAIMS;
        let numbers = GC_LAYOUT_POINTER_FREE | GC_ARRAY_RAW_F64_LAYOUT;
        assert_eq!(claims == numbers, run[0] == 1.0);
        assert_eq!(claims & GC_LAYOUT_ALL_POINTERS != 0, run[0] != 1.0);
    }
}

#[test]
fn a_pushed_spread_that_grows_the_list_leaves_the_state_of_as_many_pushes() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let kinds = kinds();
    for start in &kinds {
        for run in &kinds {
            unsafe {
                let source = crate::value::js_nanbox_pointer(build(run, 0) as i64);
                let bulk = js_array_push_spread(build(start, 0), source);
                let mut pushed = build(start, 0);
                for &value in run {
                    let hole = value.to_bits() == TAG_HOLE;
                    let value = if hole {
                        f64::from_bits(TAG_UNDEFINED)
                    } else {
                        value
                    };
                    pushed = js_array_push_f64(pushed, value);
                }
                assert_eq!(state(bulk), state(pushed), "{start:?} then {run:?}");
            }
        }
    }
}

/// The head a list had before it moved to grow `moves` times, and its present one.
fn moved(moves: u32) -> (*mut ArrayHeader, *mut ArrayHeader) {
    let old = build(&[1.0], 0);
    let mut head = old;
    for _ in 0..moves {
        // The newest array of the nursery would grow where it stands.
        js_array_alloc(0);
        let before = head;
        while std::ptr::eq(head, before) {
            head = js_array_push_f64(head, 1.0);
        }
    }
    (old, head)
}

#[test]
fn a_list_is_appended_to_through_the_head_it_moved_from() {
    let _no_move = crate::gc::GcSuppressScope::new();
    for moves in [1, 2] {
        unsafe {
            let (old, head) = moved(moves);
            let source = build(&[2.0, 3.0], 0);
            let expected = [words(head), words(source)].concat();
            let after = append_if_plain(old, source).expect("a plain list takes the run");
            assert_eq!(words(after), expected);
            assert_eq!(words(clean_arr_ptr(old)), expected);
        }
    }
}

#[test]
fn a_moved_list_appends_itself() {
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let (old, head) = moved(1);
        let expected = words(head).repeat(2);
        assert!(append_if_plain(old, head).is_none());
        let after = js_array_push_spread(old, crate::value::js_nanbox_pointer(old as i64));
        assert_eq!(words(after), expected);
    }
}

#[test]
fn a_moved_list_that_is_frozen_throws() {
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let (old, head) = moved(1);
        let before = words(head);
        let header = head.cast::<u8>().sub(crate::gc::GC_HEADER_SIZE);
        (*header.cast::<crate::gc::GcHeader>())._reserved |= crate::gc::OBJ_FLAG_FROZEN;
        let source = crate::value::js_nanbox_pointer(build(&[2.0], 0) as i64);
        let thrown = crate::exception::catch_js_throw(|| js_array_push_spread(old, source));
        assert!(thrown.is_err());
        assert_eq!(words(head), before);
    }
}

#[test]
fn an_array_that_is_not_plain_declines_the_run() {
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let source = build(&[1.0, 2.0], 0);
        assert!(append_if_plain(source, source).is_none());
        for flag in [
            crate::gc::OBJ_FLAG_FROZEN,
            crate::gc::OBJ_FLAG_SEALED,
            crate::gc::OBJ_FLAG_NO_EXTEND,
        ] {
            let list = build(&[7.0], 4);
            let header = list.cast::<u8>().sub(crate::gc::GC_HEADER_SIZE);
            (*header.cast::<crate::gc::GcHeader>())._reserved |= flag;
            assert!(append_if_plain(list, source).is_none());
            assert_eq!(words(list), [7.0f64.to_bits()]);
        }
    }
}
