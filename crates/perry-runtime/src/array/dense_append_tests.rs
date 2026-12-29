//! The bulk append states what element-by-element pushes state.

use super::dense_append::{
    append_dense_run, append_if_plain, append_part, append_value, dense_spread_birth,
    js_array_literal_push, js_array_push_spread,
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

/// A copy of `values` whose layout is derived from its slots alone, by the
/// funnel of the bulk mutators.
unsafe fn derived(values: &[u64]) -> *mut ArrayHeader {
    let array = js_array_alloc_with_length(values.len() as u32);
    let elements = array_elements_ptr(array) as *mut u64;
    for (i, &bits) in values.iter().enumerate() {
        // GC_STORE_AUDIT(INIT): the elements of an array nothing else has seen.
        elements.add(i).write(bits);
    }
    rebuild_array_layout(array);
    array
}

/// The words and the claims of `copy` are those of [`derived`], and its dense
/// prefix is one it can prove.
unsafe fn assert_copy(copy: *const ArrayHeader, values: &[u64], label: &str) {
    let (words, claims, _) = state(copy);
    let (twin, derived_claims, _) = state(derived(values));
    assert_eq!((words, claims), (twin, derived_claims), "{label}");
    super::element_kind::ek_verify(copy);
}

#[test]
fn a_part_of_an_array_has_the_layout_of_its_own_slots() {
    let _no_move = crate::gc::GcSuppressScope::new();
    for run in &kinds() {
        unsafe {
            for prefix in [u32::MAX, 0] {
                let source = build(run, 0);
                (*source).ek_prefix = (*source).ek_prefix.min(prefix);
                let len = (*source).length as i32;
                for start in 0..=len {
                    for end in start..=len {
                        let part = js_array_slice(source, start, end);
                        let values = &words(source)[start as usize..end as usize];
                        assert_copy(part, values, &format!("{run:?} {start}..{end}"));
                    }
                }
            }
        }
    }
}

#[test]
fn a_part_keeps_the_dense_prefix_that_its_source_proves() {
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let source = build(&[object(), 1.0, object(), f64::from_bits(TAG_HOLE), 2.0], 0);
        assert_eq!((*source).ek_prefix, 3);
        assert_eq!((*js_array_slice(source, 1, 3)).ek_prefix, 2);
        assert_eq!((*js_array_slice(source, 1, 5)).ek_prefix, 2);
        assert_eq!((*js_array_slice(source, 3, 5)).ek_prefix, 0);
        assert_eq!((*js_array_slice(source, 4, 5)).ek_prefix, 1);
    }
}

#[test]
fn a_concat_has_the_layout_of_its_own_slots() {
    let _no_move = crate::gc::GcSuppressScope::new();
    let kinds = kinds();
    for a in &kinds {
        for b in &kinds {
            for single in [f64::NAN, string(), f64::from_bits(TAG_UNDEFINED)] {
                unsafe {
                    let (x, y) = (build(a, 0), build(b, 0));
                    let args = [
                        crate::value::js_nanbox_pointer(y as i64),
                        single,
                        crate::value::js_nanbox_pointer(x as i64),
                    ];
                    for count in 0..=3 {
                        let joined = js_array_concat_variadic(x, args.as_ptr(), count);
                        let mut values = words(x);
                        for &arg in &args[..count as usize] {
                            if arg.to_bits() == single.to_bits() {
                                values.push(arg.to_bits());
                            } else {
                                let part = (arg.to_bits() & crate::value::POINTER_MASK) as usize;
                                values.extend(words(part as *const ArrayHeader));
                            }
                        }
                        assert_copy(joined, &values, &format!("{a:?} {b:?} {single} {count}"));
                    }
                }
            }
        }
    }
}

#[test]
fn long_copies_state_the_same_and_leave_no_slack_unfilled() {
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        for value in [1.5, object(), f64::from_bits(TAG_NULL)] {
            let source = build(&vec![value; 5000], 0);
            let part = js_array_slice(source, 1, i32::MAX);
            assert_copy(part, &words(source)[1..], "part");
            assert_eq!((*part).ek_prefix, 4999);
            let args = [crate::value::js_nanbox_pointer(source as i64)];
            let joined = js_array_concat_variadic(part, args.as_ptr(), 1);
            assert_copy(
                joined,
                &[&words(source)[1..], &words(source)].concat(),
                "joined",
            );
            for copy in [part, joined] {
                let slack = array_elements_ptr(copy) as *const u64;
                for i in (*copy).length..(*copy).capacity {
                    assert_eq!(*slack.add(i as usize), TAG_HOLE);
                }
            }
        }
    }
}

/// An old destination remembers the young elements of each kind of append.
#[test]
fn an_old_array_that_takes_a_run_keeps_its_young_elements() {
    type Append = unsafe fn(*mut ArrayHeader, *const ArrayHeader);
    let appends: [Append; 3] = [
        |dest, source| unsafe { append_dense_run(dest, source, (*source).length) },
        |dest, source| unsafe { append_part(dest, source, 0, (*source).length) },
        |dest, source| unsafe {
            for word in words(source).into_iter().filter(|&word| word != TAG_HOLE) {
                append_value(dest, f64::from_bits(word));
            }
        },
    ];
    let sources: [fn(f64) -> Vec<f64>; 3] = [
        |child| vec![child],
        |child| vec![1.5, child],
        |child| vec![child, f64::from_bits(TAG_HOLE), 1.5],
    ];
    for append in appends {
        for source in sources {
            let _nursery = crate::gc::CopyingNurseryTestGuard::new(0);
            let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
            crate::gc::register_runtime_handle_root_scanner_for_tests();
            let bytes = array_byte_size(4);
            let kind = crate::gc::GC_TYPE_ARRAY;
            let old =
                crate::arena::arena_alloc_gc_old_born_tenured(bytes, 8, kind) as *mut ArrayHeader;
            unsafe {
                (*old).length = 0;
                (*old).capacity = 4;
                (*old).named = std::ptr::null_mut();
                (*old).ek_prefix = 0;
                (*old).ek_kind = 0;
                for i in 0..4 {
                    // GC_STORE_AUDIT(INIT): an unpublished array starts with holes.
                    array_elements_ptr(old).add(i).write(TAG_HOLE);
                }
                set_array_numeric_layout(old, NumericArrayLayout::RawF64);
                crate::gc::layout_init_pointer_free(old.cast());
                assert!(crate::arena::pointer_in_old_gen(old as usize));
                let child = js_array_push_f64(js_array_alloc(1), 42.0);
                let young = source(crate::value::js_nanbox_pointer(child as i64));
                let at = young.iter().position(|v| v.to_bits() >> 48 == 0x7FFD);
                append(old, build(&young, 0));
                let before = crate::gc::collections_run();
                crate::gc::gc_collect_minor();
                assert!(crate::gc::collections_run() > before);
                let word = words(old)[at.expect("one element is an array")];
                let kept = (word & crate::value::POINTER_MASK) as *const ArrayHeader;
                assert!(
                    crate::gc::kept_in_place(kept, child.cast_const()),
                    "page heap: the element must name the same cell, and a collection must have reached it"
                );
                assert_eq!(js_array_get_f64(kept, 0), 42.0);
            }
        }
    }
}

/// Only a plain array gives its slots to a copy: the rest answers through its
/// own reads.
#[test]
fn a_source_that_is_not_plain_is_read_by_its_own_rules() {
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let whole = |source: *mut ArrayHeader| {
            let argument = crate::value::js_nanbox_pointer(source as i64);
            [
                words(js_array_slice(source, 0, i32::MAX)),
                words(js_array_concat_variadic(source, std::ptr::null(), 0)),
                words(js_array_concat_variadic(js_array_alloc(0), &argument, 1)),
            ]
        };
        // A list that moved to grow is read at its present head.
        let (old, head) = moved(2);
        for copy in whole(old) {
            assert_eq!(copy, words(head));
        }
        // An array longer than its store keeps far elements by name.
        let far = js_array_set_f64_extend(build(&[1.0], 0), 5_000_000, 2.0);
        assert!((*far).length > (*far).capacity, "a sparse array");
        let part = js_array_slice(far, 4_999_999, i32::MAX);
        assert_eq!(words(part), [TAG_HOLE, 2.0f64.to_bits()]);
        // A plain object is an array-like for `slice`, one element of `concat`.
        let object = instance();
        let joined = js_array_concat_variadic(build(&[1.0], 0), &object, 1);
        assert_eq!(words(joined), [1.0f64.to_bits(), object.to_bits()]);
        let raw = (object.to_bits() & crate::value::POINTER_MASK) as *const ArrayHeader;
        assert_eq!((*js_array_slice(raw, 0, i32::MAX)).length, 0);
    }
}
