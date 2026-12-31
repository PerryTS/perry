use super::*;
use crate::value::{
    GROWING_STRING_TAG, JSValue, STRING_TAG, flat_string_bits, js_get_string_pointer_unified,
    js_is_truthy, js_jsvalue_equals, with_heap_ref_addr,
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
    let short = JSValue::try_short_string(b"ab").unwrap();
    assert!(append_long(f64::from_bits(short.bits()), heap("longer")).is_none());
    assert!(append_long(1.0, heap("text")).is_none());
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

#[test]
fn enumeration_reads_a_growing_index_without_closing_its_buffer() {
    use crate::object::key_attrs::{ENUM_ANY, ENUM_INDEX_KEY, key_enum_bits};
    let index = suffix(heap("prefix123456"), 6).unwrap();
    let buffer = buffer_of(index);
    assert_eq!(js_is_truthy(index), 1);
    let bits = unsafe { key_enum_bits(index.to_bits(), 0) };
    assert_eq!(bits, ENUM_ANY | ENUM_INDEX_KEY);
    assert_eq!(buffer_of(index), buffer);
}

#[test]
fn a_large_native_range_keeps_its_tracked_header() {
    let len = crate::gc::large_object_threshold_for_type(crate::gc::GC_TYPE_STRING) + 1;
    let payload = "x".repeat(len);
    let range = suffix(heap(&format!("skip{payload}")), 4).unwrap();
    let address = crate::value::js_ffi_arg_ptr(range);
    assert_eq!(address, buffer_of(range) as i64);
    let header = unsafe {
        crate::value::addr_class::try_read_tracked_gc_header_of_type(
            address as usize,
            crate::gc::GC_TYPE_STRING,
        )
    };
    assert!(header.is_some());
    assert_eq!(text(range), payload);
    assert_eq!(crate::value::js_ffi_arg_ptr(range), address);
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

fn long(n: usize) -> f64 {
    heap(&"x".repeat(n))
}

fn plus(l: f64, r: f64) -> f64 {
    js_string_concat_box(l, r)
}

fn is_growing(v: f64) -> bool {
    is_growing_string_bits(v.to_bits())
}

/// A flat string of `n` bytes after three long appends: the next one starts a
/// buffer.
fn appended(n: usize) -> f64 {
    let v = ["x", "y", "z"]
        .iter()
        .fold(long(n - 3), |v, p| plus(v, heap(p)));
    assert!(!is_growing(v), "a few appends leave no spare room");
    v
}

/// The emitted `===` with a shorter literal and the `__proto__` check never ask
/// for the form, so `+` must not make it below the limit.
#[test]
fn plus_makes_the_form_at_the_fourth_append_past_the_limit() {
    let min = perry_abi::GROWING_STRING_MIN_BYTES;
    let v = plus(appended(min + 3), heap("b"));
    assert!(is_growing(v));
    assert_eq!(text(v).len(), min + 4);

    let v = plus(appended(min + 2), heap("b"));
    assert!(!is_growing(v), "the left side of the first was short");
    assert!(is_growing(plus(v, heap("c"))));
}

#[test]
fn many_appends_to_one_base_start_one_buffer() {
    // The same for a flat base and for one that is growing itself.
    for base in [appended(300), plus(appended(300), heap("base"))] {
        let len = text(base).len();
        assert!(is_growing(plus(base, heap("0"))));
        for i in 1..4 {
            let v = plus(base, heap(&i.to_string()));
            assert!(!is_growing(v));
            assert_eq!(text(v), format!("{}{i}", text(base)));
            assert_eq!(text(v).len(), len + 1);
        }
    }
}

/// A program that appends once between two reads that take a header must not
/// pay for a buffer at every fourth append.
#[test]
fn a_buffer_closed_before_it_helped_delays_the_next() {
    let appends_until_growing = |mut v: f64| {
        (1..100)
            .find(|_| {
                v = plus(v, heap("m"));
                is_growing(v)
            })
            .unwrap()
    };
    let unused = plus(appended(300), heap("a"));
    let closed = f64::from_bits(crate::value::flat_string_bits(unused.to_bits()));
    assert_eq!(appends_until_growing(closed), 31);

    let used = plus(plus(appended(300), heap("a")), heap("b"));
    let closed = f64::from_bits(crate::value::flat_string_bits(used.to_bits()));
    assert_eq!(appends_until_growing(closed), 4);
}

#[test]
fn a_number_and_an_empty_string_keep_the_buffer() {
    let v = plus(appended(300), heap("ab"));
    let add = |l, r| unsafe { crate::value::js_dynamic_string_or_number_add(l, r) };
    let longer = add(add(v, 7.0), 1.5);
    assert_eq!(buffer_of(longer), buffer_of(v));
    assert!(text(longer).ends_with("ab71.5"));
    assert_eq!(plus(longer, heap("")).to_bits(), longer.to_bits());
}

/// A read that keeps no header leaves the buffer open; an older value of the
/// same buffer gets a copy and its own text.
#[test]
fn a_lent_header_does_not_close_the_buffer() {
    let old = plus(plus(appended(300), heap("\u{f1}")), heap("b"));
    let v = plus(old, heap("cd"));
    let h = js_string_lend_pointer(v) as *const StringHeader;
    assert_eq!(h, buffer_of(v).cast_const());
    unsafe {
        assert_eq!((*h).utf16_len, 304);
        assert_eq!(((*h).byte_len, (*h).refcount), (305, OPEN));
        assert_eq!(js_string_char_code_at(h, 300), 0xf1 as f64);
    }
    let short = js_string_lend_pointer(old) as *const StringHeader;
    unsafe { assert_eq!((*short).utf16_len, 302) };
    assert_eq!(buffer_of(plus(v, heap("e"))), buffer_of(v));
}

#[test]
fn spare_room_is_at_most_a_quarter_of_the_text() {
    let mut v = appended(300);
    for _ in 0..2000 {
        v = plus(v, heap("some more text"));
        let b = buffer_of(v);
        unsafe { assert!((*b).capacity - (*b).byte_len <= (*b).byte_len / 4) };
    }
}

#[test]
fn a_program_that_turned_the_form_off_makes_none() {
    js_growing_strings_off();
    let mut v = long(300);
    for _ in 0..10 {
        v = plus(v, heap("more"));
        assert!(!is_growing(v));
    }
    assert_eq!(text(v).len(), 340);
}

fn rest_of(v: f64, from: i32) -> f64 {
    if is_growing(v) {
        read::slice(v, from, i32::MAX, false)
    } else {
        js_string_slice_value(
            js_string_lend_pointer(v) as *const StringHeader,
            from,
            i32::MAX,
        )
    }
}

/// `s = s.slice(n)`: 63 copies, then cells, and a copy again when the rest
/// is less than half of what the buffer holds.
#[test]
fn rests_in_a_row_share_a_buffer_of_at_most_twice_their_size() {
    for unit in ["abcdefghij", "ab\u{e9}d\u{754c}\u{1F600}hij"] {
        let whole: Vec<u16> = unit.repeat(2000).encode_utf16().collect();
        // Never inside a surrogate pair.
        let step = unit.encode_utf16().count();
        let mut v = heap(&unit.repeat(2000));
        let (mut at, mut copies, mut cells) = (0, 0, 0);
        while at + step < whole.len() {
            let before = is_growing(v).then(|| buffer_of(v));
            v = rest_of(v, step as i32);
            at += step;
            let want = String::from_utf16(&whole[at..]).unwrap();
            assert_eq!(text(v), want);
            if !is_growing(v) {
                copies += 1;
                continue;
            }
            cells += 1;
            assert!(want.len() >= MIN_REST_BYTES as usize);
            let b = buffer_of(v);
            assert!(unsafe { (*b).capacity } as usize <= 2 * want.len() + 1);
            assert_eq!(utf16_len(v.to_bits()) as usize, whole.len() - at);
            if before.is_some_and(|before| before != b) {
                copies += 1;
            }
        }
        assert!(cells > 1400, "{cells}");
        // 63 to start, one per halving, and the short end.
        let most = 63 + 5 + MIN_REST_BYTES as usize / unit.len() + 2;
        assert!(copies < most, "{copies}");
    }
}

#[test]
fn one_rest_of_a_long_text_does_not_keep_it() {
    let base = long(4000);
    for from in 1..20 {
        assert!(!is_growing(rest_of(base, from)));
    }
}

/// The `n`th rest of one unit, each cut from the one before.
fn rest_after(mut v: f64, n: usize) -> f64 {
    for _ in 0..n {
        v = rest_of(v, 1);
    }
    v
}

#[test]
fn trims_count_as_rests() {
    use crate::object::builtin_proto_entries::js_string_b_trimStart0 as trim_start;
    let mut v = heap(&" x".repeat(4000));
    for _ in 0..31 {
        v = rest_of(unsafe { trim_start(v) }, 1);
        assert!(!is_growing(v));
    }
    v = rest_of(unsafe { trim_start(v) }, 1);
    assert!(is_growing(v), "62 rests, a trim, and this one");
    v = unsafe { trim_start(v) };
    assert!(is_growing(v) && text(v).starts_with('x'));
}

#[test]
fn a_rest_that_was_copied_for_a_header_counts_again() {
    let v = rest_after(long(9000), 64);
    assert!(is_growing(v));
    assert_eq!(
        js_get_string_pointer_unified(v),
        js_get_string_pointer_unified(v)
    );
    let v = rest_after(v, 63);
    assert!(!is_growing(v));
    assert!(is_growing(rest_of(v, 1)));
}

/// A program that looks at most characters by their index gets flat strings.
#[test]
fn a_rest_read_unit_by_unit_counts_again() {
    use crate::object::builtin_proto_entries::js_string_b_charCodeAt1 as code_at;
    let read = |v: f64, n: u32| {
        for i in 0..n {
            assert_eq!(unsafe { code_at(v, f64::from(i)) }, f64::from(b'x'));
        }
    };
    let v = rest_after(long(9000), 64);
    read(v, 20);
    assert!(is_growing(rest_of(v, 1)), "a few reads change nothing");
    read(v, 130);
    let v = rest_of(v, 9);
    assert!(!is_growing(v));
    let v = rest_after(v, 63);
    assert!(!is_growing(v));
    assert!(is_growing(rest_of(v, 1)));
}

/// The count of reads is no fact about the text, and it does not run over.
#[test]
fn the_count_of_reads_stays_in_the_cell() {
    let v = grown(&["some text ", "and more"]);
    for i in 0..70_000u32 {
        assert_eq!(read::ascii_unit(v, i % 4), Some(b"some"[i as usize % 4]));
    }
    let counted = unsafe { (*cell_of(v.to_bits())).flags } >> 16;
    assert_eq!(counted, u32::from(u16::MAX));
    assert_eq!(facts(v.to_bits()).1 >> 16, 0);
    let more = append(v, heap("!")).unwrap();
    assert!(!read::mostly_by_units(more.to_bits()));
    let h = js_get_string_pointer_unified(more) as *const StringHeader;
    assert_eq!(unsafe { (*h).flags } >> 16, 0);
}

#[test]
fn a_rest_that_grows_is_still_read_in_place() {
    let mut a = appended(3000);
    for _ in 0..2 {
        a = plus(a, heap("\u{e9}nd"));
    }
    let view = suffix_of_cell(a, 100);
    let own = append(view, heap("t\u{e4}il")).expect("room behind the buffer");
    assert_eq!(buffer_of(own), buffer_of(a));
    let units = utf16_len(own.to_bits()) as i32;
    assert_eq!(lend_from(own.to_bits()), (buffer_of(own).cast_const(), 100));
    let needle = js_string_from_str("t\u{e4}il");
    assert_eq!(read::index_of(own, needle, 0), units - 4);
    assert_eq!(read::ends_with(own, needle, i32::MAX), 1);
    assert_eq!(text(read::slice(own, -4, i32::MAX, false)), "t\u{e4}il");
}

/// The rest of a growing string, as a cell that starts at unit `from`.
fn suffix_of_cell(v: f64, from: i32) -> f64 {
    let rest = rest_of(v, from);
    if is_growing(rest) {
        return rest;
    }
    // The first rests in a row are copies; make the cell itself.
    unsafe {
        let c = cell_of(v.to_bits());
        make::test_cell(
            (*c).buffer,
            from as u32,
            (*c).byte_len - from as u32,
            (*c).utf16_len - from as u32,
            (*c).flags,
        )
    }
}

/// Every method that reads a rest in place answers as it does for a flat copy.
#[test]
fn a_rest_reads_as_a_flat_string_does() {
    use crate::object::builtin_proto_entries as e;
    let _no_move = crate::gc::GcSuppressScope::new();
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    for unit in ["ab, cd ", "a\u{e9}, \u{1F600}\u{754c} "] {
        let body = format!("  {}\u{a0} ", unit.repeat(60));
        let flat = heap(&body);
        let whole = heap(&format!("{unit}{body}"));
        let h = JSValue::from_bits(whole.to_bits()).as_string_ptr();
        let flags = unsafe { (*h).flags };
        let units = body.encode_utf16().count() as u32;
        let cell = || {
            make::test_cell(
                h.cast_mut(),
                unit.len() as u32,
                body.len() as u32,
                units,
                flags,
            )
        };
        let same = |what: &str, f: &dyn Fn(f64) -> f64| {
            let (want, view) = (f(flat), cell());
            let got = f(view);
            assert_eq!(buffer_of(view).cast_const(), h, "{what} copied the rest");
            match (string_text(want), string_text(got)) {
                (None, None) => assert_eq!(want.to_bits(), got.to_bits(), "{what} of {unit}"),
                (want, got) => assert_eq!(want, got, "{what} of {unit}"),
            }
        };
        let n = f64::from(units);
        let places = [
            0.0,
            1.0,
            5.0,
            6.0,
            7.0,
            -1.0,
            -3.0,
            n - 1.0,
            n,
            n + 5.0,
            f64::NAN,
            f64::INFINITY,
        ];
        let needles = [
            unit,
            "a",
            ",",
            " ",
            "zz",
            "",
            "\u{1F600}",
            unit.trim_start_matches('a'),
        ];
        unsafe {
            same("trim", &|s| e::js_string_b_trim0(s));
            same("trimStart", &|s| e::js_string_b_trimStart0(s));
            same("trimEnd", &|s| e::js_string_b_trimEnd0(s));
            for a in places {
                same("charAt", &|s| e::js_string_b_charAt1(s, a));
                same("charCodeAt", &|s| e::js_string_b_charCodeAt1(s, a));
                same("codePointAt", &|s| e::js_string_b_codePointAt1(s, a));
                same("at", &|s| e::js_string_b_at1(s, a));
                same("slice", &|s| e::js_string_b_slice1(s, a));
                same("substring", &|s| e::js_string_b_substring1(s, a));
                same("substr", &|s| e::js_string_b_substr1(s, a));
                for b in places.into_iter().chain([undefined]) {
                    same("slice", &|s| e::js_string_b_slice2(s, a, b));
                    same("substring", &|s| e::js_string_b_substring2(s, a, b));
                    same("substr", &|s| e::js_string_b_substr2(s, a, b));
                }
                for needle in needles.map(heap) {
                    same("indexOf", &|s| e::js_string_b_indexOf2(s, needle, a));
                    same("lastIndexOf", &|s| {
                        e::js_string_b_lastIndexOf2(s, needle, a)
                    });
                    same("includes", &|s| e::js_string_b_includes2(s, needle, a));
                    same("startsWith", &|s| e::js_string_b_startsWith2(s, needle, a));
                    same("endsWith", &|s| e::js_string_b_endsWith2(s, needle, a));
                }
            }
            // Past the end the prototype is asked, with a flat receiver.
            for a in [0.0, 1.0, 6.0, n - 1.0] {
                same("index", &|s| js_string_index_get_boxed(s, a));
                same("index", &|s| {
                    char_ops::property_get::js_string_index_get_number(s, a)
                });
            }
            for needle in needles.map(heap) {
                same("indexOf", &|s| e::js_string_b_indexOf1(s, needle));
                same("lastIndexOf", &|s| e::js_string_b_lastIndexOf1(s, needle));
                same("startsWith", &|s| e::js_string_b_startsWith1(s, needle));
                same("endsWith", &|s| e::js_string_b_endsWith1(s, needle));
            }
        }
    }
}

fn string_text(v: f64) -> Option<Vec<u8>> {
    crate::value::string_word::with_string_value_bytes(v, <[u8]>::to_vec)
}

/// An atom is compared by address and has its hash behind the text, so a plain
/// string that looks like one loses the property it names.
#[test]
fn an_append_count_never_looks_like_an_atom() {
    let is_atom = |v: f64| unsafe {
        is_property_atom(crate::value::js_get_string_pointer_unified(v) as *const StringHeader)
    };
    let mut v = long(300);
    for _ in 0..40 {
        v = plus(v, heap("p"));
        assert!(!is_atom(v));
    }
}
