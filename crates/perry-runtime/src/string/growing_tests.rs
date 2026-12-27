use super::*;
use crate::value::{
    flat_string_bits, js_get_string_pointer_unified, js_is_truthy, js_jsvalue_equals,
    with_heap_ref_addr, JSValue, GROWING_STRING_TAG, STRING_TAG,
};

fn heap(text: &str) -> f64 {
    f64::from_bits(STRING_TAG | js_string_from_str(text) as u64)
}

fn text(v: f64) -> String {
    crate::value::string_word::with_string_value_bytes(v, |b| {
        String::from_utf8_lossy(b).into_owned()
    })
    .expect("a string value")
}

fn grown(parts: &[&str]) -> f64 {
    let mut v = heap(parts[0]);
    for part in &parts[1..] {
        v = append(v, heap(part)).expect("a growing string");
    }
    v
}

fn buffer_of(v: f64) -> *mut StringHeader {
    unsafe { (*cell_of(v.to_bits())).buffer }
}

/// Every 8-byte aligned address below 2^48 comes back, bit 47 included: the
/// heap of Linux AArch64 lies there.
#[test]
fn the_word_holds_a_full_48_bit_address() {
    for addr in [
        0x1000usize,
        0x1234_5678_9AB0,
        0x7FFF_FFFF_FFF8,
        0xE000_1234_5678,
    ] {
        let bits = with_heap_ref_addr(GROWING_STRING_TAG, addr);
        assert!(is_growing_string_bits(bits));
        assert_eq!(heap_ref_addr(bits), addr);
        let v = JSValue::from_bits(bits);
        assert!(v.is_any_string() && v.is_string());
        assert!(!v.is_short_string() && !v.is_number() && !v.is_pointer() && !v.is_bigint());
    }
}

#[test]
fn appends_share_one_buffer_and_older_values_keep_their_text() {
    let a = grown(&["first part ", "second "]);
    let b = append(a, heap("third ")).unwrap();
    let c = append(b, heap("4")).unwrap();
    assert_eq!(buffer_of(a), buffer_of(b));
    assert_eq!(buffer_of(b), buffer_of(c));
    assert_eq!(text(a), "first part second ");
    assert_eq!(text(b), "first part second third ");
    assert_eq!(text(c), "first part second third 4");
}

/// Only the value that ends the buffer may write behind it.
#[test]
fn a_second_append_to_the_same_value_does_not_change_the_first() {
    let a = grown(&["common start ", "of both "]);
    let left = append(a, heap("left")).unwrap();
    let right = append(a, heap("RIGHT")).unwrap();
    assert_ne!(buffer_of(left), buffer_of(right));
    assert_eq!(text(left), "common start of both left");
    assert_eq!(text(right), "common start of both RIGHT");
    assert_eq!(text(a), "common start of both ");
    assert_eq!(
        text(append(a, a).unwrap()),
        "common start of both common start of both "
    );
}

/// A reader that holds the bytes sees them unchanged while the buffer grows.
#[test]
fn bytes_a_reader_holds_stay_while_the_buffer_grows() {
    let _triggers = crate::gc::GcSuppressScope::new();
    let a = grown(&["0123456789", "abcdefghij"]);
    let (data, len, _) = view(a.to_bits()).unwrap();
    let held = unsafe { std::slice::from_raw_parts(data, len as usize) };
    let mut v = a;
    for _ in 0..50 {
        v = append(v, heap("more text")).unwrap();
    }
    assert_eq!(held, b"0123456789abcdefghij");
    assert_eq!(text(v).len(), 20 + 450);
}

#[test]
fn a_header_closes_the_buffer_and_stays_the_same() {
    let a = grown(&["some text ", "and more"]);
    let h = js_get_string_pointer_unified(a) as *const StringHeader;
    assert_eq!(h, buffer_of(a).cast_const());
    unsafe {
        assert_ne!((*h).refcount, OPEN);
        assert_eq!(((*h).utf16_len, (*h).byte_len), (18, 18));
    }
    let b = append(a, heap("!!")).unwrap();
    assert_ne!(buffer_of(b).cast_const(), h, "a header is out");
    unsafe { assert_eq!((*h).byte_len, 18) };
    assert_eq!(js_get_string_pointer_unified(a) as *const StringHeader, h);
    assert_eq!(text(b), "some text and more!!");
}

#[test]
fn a_header_of_a_range_is_a_copy_and_the_owner_keeps_growing() {
    let a = grown(&["some text ", "and more"]);
    let b = append(a, heap(" and the end")).unwrap();
    assert_eq!(
        text(f64::from_bits(flat_string_bits(a.to_bits()))),
        "some text and more"
    );
    assert_ne!(buffer_of(a), buffer_of(b));
    let c = append(b, heap(".")).unwrap();
    assert_eq!(
        buffer_of(b),
        buffer_of(c),
        "the owner did not lose its buffer"
    );
}

#[test]
fn a_view_of_the_rest_survives_appends_and_grows_too() {
    let a = grown(&["skip this: ", "the rest is here"]);
    let view = suffix(a, 11).unwrap();
    let longer = append(a, heap(" and longer")).unwrap();
    let own = append(view, heap(" OWN")).unwrap();
    assert_eq!(text(view), "the rest is here");
    assert_eq!(text(longer), "skip this: the rest is here and longer");
    assert_eq!(text(own), "the rest is here OWN");
    let flat = heap("a flat string of the heap");
    let rest = suffix(flat, 2).unwrap();
    let more = append(rest, heap("!")).unwrap();
    assert_eq!(text(flat), "a flat string of the heap");
    assert_eq!(text(more), "flat string of the heap!");
}

#[test]
fn texts_that_must_not_grow_take_the_ordinary_path() {
    assert!(append(heap("ab"), heap("c")).is_none(), "an inline result");
    assert!(append(heap("some text"), heap("")).is_none());
    assert!(append(1.0, heap("text")).is_none());
    let high = js_string_from_wtf8_bytes([0x61, 0xED, 0xA0, 0xBD].as_ptr(), 4);
    let high = f64::from_bits(STRING_TAG | high as u64);
    assert!(
        append(high, heap("text")).is_none(),
        "two halves could meet"
    );
    assert!(suffix(heap("caf\u{e9} con leche"), 4).is_none());
}

#[test]
fn lengths_count_utf16_units() {
    let a = grown(&["\u{1F600} caf\u{e9} ", "ma\u{f1}ana"]);
    assert_eq!(utf16_len(a.to_bits()), 14);
    assert_eq!(crate::value::js_value_length_property_f64(a), 14.0);
    let h = js_get_string_pointer_unified(a) as *const StringHeader;
    assert_eq!(unsafe { (*h).utf16_len }, 14);
}

#[test]
fn equality_and_truth_ask_for_the_text() {
    let a = grown(&["equal ", "texts"]);
    let b = grown(&["equal texts"[..3].as_ref(), "al texts"]);
    let other = grown(&["equal ", "TEXTS"]);
    for (l, r, want) in [
        (a, b, 1),
        (a, heap("equal texts"), 1),
        (heap("equal texts"), a, 1),
        (a, other, 0),
    ] {
        assert_eq!(js_jsvalue_equals(l, r), want);
        assert_eq!(js_string_equals_value(l, r), want);
    }
    assert_eq!(js_is_truthy(a), 1);
    assert_eq!(
        js_jsvalue_equals(
            a,
            f64::from_bits(JSValue::short_string_unchecked(b"equal").bits())
        ),
        0
    );
}

/// Map, Set and property keys are flat, so no buffer that grows is a key.
#[test]
fn a_key_is_flat_and_is_found_by_its_text() {
    let key = grown(&["a key of ", "some length"]);
    let map = crate::map::js_map_alloc(4);
    crate::map::js_map_set(map, key, 7.0);
    let longer = append(key, heap("!")).unwrap();
    assert_eq!(
        crate::map::js_map_get(map, heap("a key of some length")),
        7.0
    );
    assert_eq!(crate::map::js_map_get(map, key), 7.0);
    assert_eq!(crate::map::js_map_has(map, longer), 0);
    let set = crate::set::js_set_add(crate::set::js_set_alloc(4), longer);
    assert_eq!(
        crate::set::js_set_has(set, heap("a key of some length!")),
        1
    );

    let obj = crate::object::js_object_alloc(0, 0);
    let name = js_get_string_pointer_unified(key) as *const StringHeader;
    crate::object::js_object_set_field_by_name(obj, name, 3.0);
    let atom = js_string_from_str("a key of some length");
    let got = crate::object::js_object_get_field_by_name(obj, atom);
    assert_eq!(f64::from_bits(got.bits()), 3.0);
}

#[test]
fn json_and_a_clone_read_the_text() {
    let a = grown(&["quoted \" ", "text"]);
    let b = append(a, heap(" goes on")).unwrap();
    let json = unsafe { crate::json::js_json_stringify(a, 0) };
    assert_eq!(
        text(f64::from_bits(STRING_TAG | json as u64)),
        "\"quoted \\\" text\""
    );
    let cloned = crate::builtins::js_structured_clone(b);
    assert!(!is_growing_string_bits(cloned.to_bits()));
    assert_eq!(text(cloned), "quoted \" text goes on");
}

/// Each writer of `JSON.stringify` tells a growing string from an inline one in
/// the arm of the inline one: every shape of document has to reach that test.
/// `join`, `<` and `Set.prototype.has` decode only the flat forms at first.
#[test]
fn short_paths_repeat_themselves_for_a_growing_string() {
    let _no_gc = crate::gc::GcSuppressScope::new();
    let boxed = |p: usize| crate::value::js_nanbox_pointer(p as i64);
    let list = |items: &[f64]| {
        let empty = crate::array::js_array_alloc(items.len() as u32);
        let push = |l, &v| crate::array::js_array_push_f64(l, v);
        boxed(items.iter().fold(empty, push) as usize)
    };
    let record = |members: &[(&str, f64)]| {
        let object = crate::object::js_object_alloc(0, 0);
        for (name, value) in members {
            crate::object::js_object_set_field_by_name(object, js_string_from_str(name), *value);
        }
        boxed(object as usize)
    };
    let shapes = |s: f64| {
        let short = f64::from_bits(JSValue::short_string_unchecked(b"ab").bits());
        let flat = record(&[("a", s), ("b", 1.0), ("c", short)]);
        let mixed = record(&[("t", list(&[s, short])), ("n", flat), ("s", s), ("i", 2.0)]);
        [
            s,
            flat,
            mixed,
            list(&[s, short, 1.0]),
            list(&[flat, flat, flat]),
            list(&[mixed, mixed, s]),
            record(&[("n", record(&[("a", s)]))]),
        ]
    };
    let json = |v: f64| {
        let out = unsafe { crate::json::js_json_stringify(v, 0) };
        text(f64::from_bits(STRING_TAG | out as u64))
    };
    let (ordinary, growing) = (heap("some \" text"), || grown(&["some \"", " text"]));
    for (i, want) in shapes(ordinary).into_iter().enumerate() {
        let got = shapes(growing())[i];
        assert_eq!(json(got), json(want), "shape {i}");
    }

    let items = |s| (list(&[s, 1.0, s]).to_bits() & crate::value::POINTER_MASK) as *const _;
    let joined = |s| crate::array::js_array_join(items(s), std::ptr::null());
    let joined = |s| text(crate::value::js_nanbox_string(joined(s) as i64));
    assert_eq!(joined(growing()), joined(ordinary));
    for (other, want) in [("some", 1), ("some \" text", 0), ("t", -1)] {
        let got = crate::string::compare::js_string_compare_value(growing(), heap(other));
        assert_eq!(got.signum(), want, "{other}");
    }
    let set = crate::set::js_set_add(crate::set::js_set_alloc(4), ordinary);
    assert_eq!(crate::set::js_set_has(set, growing()), 1);
    assert_eq!(
        crate::set::js_set_has(set, grown(&["some \"", " texts"])),
        0
    );
}

/// What a native function or an external package asks for.
#[test]
fn native_code_gets_a_header() {
    let a = grown(&["for native ", "code"]);
    let h = crate::value::js_ffi_arg_ptr(a) as *const StringHeader;
    let bytes = unsafe { std::slice::from_raw_parts(string_data(h), (*h).byte_len as usize) };
    assert_eq!(bytes, b"for native code");
    assert_eq!(JSValue::from_bits(a.to_bits()).as_string_ptr(), h);
}

/// Readers that take "any tag except the inline one" for an address. The
/// payload is not the address of the cell, so each of them read a wild one.
#[test]
fn a_reader_that_masks_the_word_never_sees_it() {
    let a = grown(&["ab\u{f1}", "cdef"]);
    let chars = crate::array::js_array_from_value(a);
    assert_eq!(crate::array::js_array_length(chars), 7);
    assert_eq!(text(crate::array::js_array_get_f64(chars, 2)), "\u{f1}");
    let path = crate::path::value_args::path_arg_header(a);
    assert_eq!(
        path,
        js_get_string_pointer_unified(a) as *const StringHeader
    );
    assert!(crate::closure::extract_closure_ptr(a).is_null());
}

extern "C" fn grown_to_json(
    _: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
    _key: f64,
) -> f64 {
    grown(&["custom", ":nested"])
}

extern "C" fn grown_getter(
    _: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
) -> f64 {
    grown(&["from", " a getter"])
}

/// The writers take the bits that a `toJSON` or a getter returned as they come.
#[test]
fn json_writes_the_growing_result_of_user_code_as_text() {
    let _no_gc = crate::gc::GcSuppressScope::new();
    let object = |key: &[u8], value: f64| {
        let object = crate::object::js_object_alloc(0, 0);
        crate::object::js_object_set_field_by_name(
            object,
            crate::string::canonical_key(key),
            value,
        );
        crate::value::js_nanbox_pointer(object as i64)
    };
    let to_json = crate::closure::js_closure_alloc(crate::fn_info!(grown_to_json, 1), 0);
    let inner = object(b"toJSON", crate::value::js_nanbox_pointer(to_json as i64));
    let outer = object(b"nested", inner);
    let getter = crate::closure::js_closure_alloc(crate::fn_info!(grown_getter, 0), 0);
    crate::object::js_object_define_getter(
        outer,
        heap("read"),
        crate::value::js_nanbox_pointer(getter as i64),
    );
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let out = unsafe { crate::json::js_json_stringify_full(outer, undefined, undefined) };
    assert_eq!(
        text(f64::from_bits(out as u64)),
        "{\"nested\":\"custom:nested\",\"read\":\"from a getter\"}"
    );
}

/// The guarded loop reads each length out of the word or its header.
#[test]
fn a_string_window_with_a_growing_string_keeps_the_general_loop() {
    let _no_gc = crate::gc::GcSuppressScope::new();
    let window = |second: f64| {
        let list = crate::array::js_array_alloc(2);
        let list = crate::array::js_array_push_f64(list, heap("a heap string"));
        let list = crate::array::js_array_push_f64(list, second);
        crate::value::js_nanbox_pointer(list as i64)
    };
    let guard = crate::typed_feedback::js_string_array_range_loop_guard;
    assert_eq!(guard(window(heap("another one")), 0, 2), 1);
    assert_eq!(guard(window(grown(&["another", " one"])), 0, 2), 0);
}
