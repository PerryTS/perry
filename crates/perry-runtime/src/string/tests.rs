//! Unit tests for the string runtime.
//!
//! Moved verbatim from the pre-split monolithic `string.rs`.

use super::intern::{with_intern_table, INTERN_TABLE_MASK};
use super::*;

fn malloc_object_count_for_test() -> usize {
    crate::gc::MALLOC_STATE.with(|s| s.borrow().objects.len())
}

unsafe fn gc_header_for_string(s: *const StringHeader) -> *const crate::gc::GcHeader {
    unsafe { (s as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader }
}

fn fnv1a_for_test(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[test]
fn number_to_string_uses_ecmascript_tie_to_even() {
    let cases = [
        // The issue's exact tie, its adjacent doubles, and positive counterpart.
        (0xc0d9_2b80_21ff_ffff, "-25774.00207519531"),
        (0xc0d9_2b80_2200_0000, "-25774.002075195312"),
        (0xc0d9_2b80_2200_0001, "-25774.002075195316"),
        (0x40d9_2b80_2200_0000, "25774.002075195312"),
        // Further exact ties found by the issue's seeded differential sweep.
        (0xc03c_d941_0000_0000, "-28.848648071289062"),
        (0x40d1_4b6e_da00_0000, "17709.732055664062"),
        (0x40c1_b0ff_d400_0000, "9057.998657226562"),
    ];
    for (bits, expected) in cases {
        assert_eq!(js_format_f64(f64::from_bits(bits)), expected, "{bits:016x}");
    }
}

#[test]
fn number_to_string_preserves_special_values_and_notation_boundaries() {
    let cases = [
        (1e21, "1e+21"),
        (1e-7, "1e-7"),
        (1e20, "100000000000000000000"),
        (1e-6, "0.000001"),
        (f64::MAX, "1.7976931348623157e+308"),
        (f64::MIN_POSITIVE, "2.2250738585072014e-308"),
        (f64::from_bits(1), "5e-324"),
        (f64::EPSILON, "2.220446049250313e-16"),
        (999_999_999_999_999.0, "999999999999999"),
        (999_999_999_999_999.9, "999999999999999.9"),
        (1_000_000_000_000_000.0, "1000000000000000"),
        (1_000_000_000_000_000.1, "1000000000000000.1"),
        (-0.0, "0"),
        (f64::INFINITY, "Infinity"),
        (f64::NEG_INFINITY, "-Infinity"),
    ];
    for (value, expected) in cases {
        assert_eq!(js_format_f64(value), expected, "{:016x}", value.to_bits());
    }
    assert_eq!(js_format_f64(f64::NAN), "NaN");
}

#[test]
fn number_to_string_million_seeded_doubles_match_the_ecmascript_formatter() {
    let mut seed = 0x1234_5678_u32;
    let mut oracle = ryu_js::Buffer::new();
    for index in 0..1_000_000 {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let value = (seed as f64 / 4_294_967_296.0 - 0.5) * 1_000_000.0 / 7.0;
        assert_eq!(
            js_format_f64(value),
            oracle.format_finite(value),
            "seeded value {index}, bits {:016x}",
            value.to_bits()
        );
    }
}

/// The concat/`toString` paths format into a stack buffer instead of through
/// `js_format_f64`'s heap `String`; both must print every value identically.
#[test]
fn stack_number_formatting_matches_js_format_f64() {
    fn stack(value: f64) -> String {
        let mut buf = [0u8; 32];
        let len = super::concat::format_number_into(value, &mut buf);
        String::from_utf8(buf[..len].to_vec()).expect("ASCII")
    }
    let edges = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        7.0,
        999_999_999.0,
        1_000_000_000.0,
        4_294_967_295.0,
        4_294_967_296.0,
        -4_294_967_296.0,
        -2_147_483_648.0,
        999_999_999_999_999.0,
        -999_999_999_999_999.0,
        999_999_999_999_999.9,
        1e15,
        -1e15,
        1e21,
        1e-7,
        1e-6,
        0.5,
        -0.5,
        714_286.214_285_714_3,
        f64::MAX,
        -f64::MAX,
        f64::MIN_POSITIVE,
        f64::from_bits(1),
        f64::EPSILON,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ];
    for value in edges {
        assert_eq!(
            stack(value),
            js_format_f64(value),
            "{:016x}",
            value.to_bits()
        );
    }
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    for index in 0..200_000 {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        // Alternate raw bit patterns (every magnitude and subnormals) with
        // integral values across the i64 fast path's whole admitted range.
        let value = if index % 2 == 0 {
            f64::from_bits(seed)
        } else {
            ((seed >> 14) as i64 - (1i64 << 49)) as f64
        };
        assert_eq!(
            stack(value),
            js_format_f64(value),
            "index {index}, {:016x}",
            value.to_bits()
        );
    }
    let mut buf = [0u8; 32];
    for n in [
        0i64,
        9,
        -9,
        10,
        -10,
        i32::MIN as i64,
        u32::MAX as i64 + 1,
        -999_999_999_999_999,
    ] {
        let len = super::concat::fast_itoa_i64(n, &mut buf);
        assert_eq!(std::str::from_utf8(&buf[..len]).unwrap(), n.to_string());
    }
}

#[test]
fn test_string_create() {
    let data = b"hello";
    let s = js_string_from_bytes(data.as_ptr(), data.len() as u32);
    assert_eq!(js_string_length(s), 5);
}

#[test]
fn owned_string_bytes_copies_inline_and_spilled_payloads() {
    let short: &[u8] = b"short payload";
    let long = vec![b'x'; OwnedStringBytes::INLINE_CAPACITY + 1];
    for bytes in [short, long.as_slice()] {
        let header = js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
        let owned = unsafe { OwnedStringBytes::copy_from_header(header) };
        assert_eq!(owned.as_bytes(), bytes);
    }
}

#[test]
fn rooted_string_bytes_rereads_the_handle_slot() {
    let first = js_string_from_bytes(b"before".as_ptr(), 6);
    let second = js_string_from_bytes(b"after".as_ptr(), 5);
    let scope = crate::gc::RuntimeHandleScope::new();
    let handle = scope.root_string_ptr(first);

    assert!(unsafe { handle.with_string_bytes(|bytes| bytes == b"before") });
    handle.set_raw_const_ptr(second);
    assert!(unsafe { handle.with_string_bytes(|bytes| bytes == b"after") });
}

#[test]
fn test_string_concat() {
    let a = js_string_from_bytes(b"hello".as_ptr(), 5);
    let b = js_string_from_bytes(b" world".as_ptr(), 6);
    let c = js_string_concat(a, b);
    assert_eq!(js_string_length(c), 11);
    assert_eq!(string_as_str(c), "hello world");
}

#[test]
fn short_boxed_strings_use_sso_without_malloc_tracking() {
    let before = malloc_object_count_for_test();
    let value = js_string_new_sso(b"abc".as_ptr(), 3);
    let after = malloc_object_count_for_test();
    let js_value = crate::value::JSValue::from_bits(value.to_bits());

    assert!(js_value.is_short_string());
    assert_eq!(after, before);
}

#[test]
fn dispatch_id_resolver_accepts_raw_heap_and_sso_string_forms() {
    fn bytes_from(id: i64) -> Vec<u8> {
        let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let resolved = perry_string_ref_from_dispatch_id(id, &mut scratch).unwrap();
        unsafe { std::slice::from_raw_parts(resolved.ptr, resolved.len).to_vec() }
    }

    let raw = js_string_from_bytes(b"score".as_ptr(), 5);
    assert_eq!(bytes_from(raw as i64), b"score");

    let boxed_heap = crate::value::JSValue::string_ptr(raw).bits() as i64;
    assert_eq!(bytes_from(boxed_heap), b"score");

    let boxed_sso = crate::value::JSValue::try_short_string(b"id")
        .unwrap()
        .bits() as i64;
    assert_eq!(bytes_from(boxed_sso), b"id");
}

#[test]
fn dispatch_id_resolver_accepts_static_rodata_descriptor_form() {
    let bytes = b"publish";
    let descriptor = StaticDispatchString {
        byte_len: bytes.len() as u32,
        flags: 0,
        hash: 0xe2bf_e841_1c47_2768,
        bytes: bytes.as_ptr(),
    };
    let id = STATIC_DISPATCH_TAG
        | ((&descriptor as *const StaticDispatchString as u64) & crate::value::POINTER_MASK);
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let resolved = perry_string_ref_from_dispatch_id(id as i64, &mut scratch).unwrap();
    assert!(resolved.heap.is_null());
    assert_eq!(
        unsafe { std::slice::from_raw_parts(resolved.ptr, resolved.len) },
        bytes
    );
}

#[test]
fn static_dispatch_key_materialization_is_cached_per_thread() {
    let bytes = b"publish";
    let descriptor = StaticDispatchString {
        byte_len: bytes.len() as u32,
        flags: 0,
        hash: 0xe2bf_e841_1c47_2768,
        bytes: bytes.as_ptr(),
    };
    let id = STATIC_DISPATCH_TAG
        | ((&descriptor as *const StaticDispatchString as u64) & crate::value::POINTER_MASK);
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let key = perry_string_ref_from_dispatch_id(id as i64, &mut scratch).unwrap();
    let first = materialize_dispatch_key(key);
    let second = materialize_dispatch_key(key);
    assert!(!first.is_null());
    assert_eq!(first, second);
}

#[test]
fn image_dispatch_identity_survives_heap_changes_without_weak_entries() {
    let _guard = crate::gc::CopyingNurseryTestGuard::new(0);
    #[repr(C, align(8))]
    struct ImageString {
        gc: crate::gc::GcHeader,
        string: StringHeader,
        bytes: [u8; 8],
    }
    static IMAGE: ImageString = ImageString {
        gc: crate::gc::GcHeader {
            obj_type: crate::gc::GC_TYPE_STRING,
            gc_flags: crate::gc::GC_FLAG_MARKED
                | crate::gc::GC_FLAG_PINNED
                | crate::gc::GC_FLAG_INTERNED,
            _reserved: STRING_IMAGE_MARKER,
            size: 36,
        },
        string: StringHeader {
            utf16_len: 7,
            byte_len: 7,
            capacity: 7,
            refcount: 0,
            flags: STRING_FLAG_WTF8_VALIDATED,
        },
        bytes: *b"publish\0",
    };
    intern::test_clear_intern_table();
    let hash = fnv1a_for_test(b"publish");
    let descriptor = StaticDispatchString {
        byte_len: 7,
        flags: STATIC_DISPATCH_FLAG_IMAGE,
        hash,
        bytes: IMAGE.bytes.as_ptr(),
    };
    let id = STATIC_DISPATCH_TAG | &descriptor as *const _ as u64;
    let mut scratch = [0; crate::value::SHORT_STRING_MAX_LEN];
    let key = perry_string_ref_from_dispatch_id(id as i64, &mut scratch).unwrap();
    let expected = &IMAGE.string as *const StringHeader;
    assert_eq!(materialize_dispatch_key(key), expected);
    assert_eq!(js_string_intern(expected, hash), expected);
    assert_ne!(IMAGE.gc.gc_flags & crate::gc::GC_FLAG_INTERNED, 0);
    js_string_addref(expected as *mut StringHeader);
    #[cfg(feature = "regex-engine")]
    unsafe {
        mark_wtf8_validated(expected as *mut StringHeader)
    };
    {
        let _change = crate::gc::heap_generation::HeapChange::begin(
            crate::gc::heap_generation::HeapChangeKind::Sweep,
        );
        assert_eq!(materialize_dispatch_key(key), expected);
    }
    // Global slots are always scanned, including in this isolated runtime
    // test where the executable's scanner bootstrap has not run.
    let mut bits = crate::value::STRING_TAG | expected as u64;
    crate::gc::js_gc_register_global_root(&mut bits as *mut u64 as i64);
    crate::gc::js_gc_collect();
    assert_eq!(bits, crate::value::STRING_TAG | expected as u64);
    assert_eq!(materialize_dispatch_key(key), expected);
    assert_eq!(intern::test_intern_slot_ptr(hash), 0);
    assert_eq!(unsafe { header_str_checked(expected) }, Some("publish"));
}

#[test]
fn static_dispatch_key_materialization_preserves_wtf8_flag() {
    let bytes = b"\xED\xA0\x80";
    let descriptor = StaticDispatchString {
        byte_len: bytes.len() as u32,
        flags: STATIC_DISPATCH_FLAG_WTF8,
        hash: fnv1a_for_test(bytes),
        bytes: bytes.as_ptr(),
    };
    let id = STATIC_DISPATCH_TAG
        | ((&descriptor as *const StaticDispatchString as u64) & crate::value::POINTER_MASK);
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let key = perry_string_ref_from_dispatch_id(id as i64, &mut scratch).unwrap();
    let heap = materialize_dispatch_key(key);
    assert!(!heap.is_null());
    assert_ne!(
        unsafe { (*heap).flags } & STRING_FLAG_HAS_LONE_SURROGATES,
        0
    );
}

#[test]
fn small_and_medium_heap_strings_use_nursery_gc_pages() {
    let data = vec![b'x'; 1024];
    let before = malloc_object_count_for_test();
    let s = js_string_from_bytes(data.as_ptr(), data.len() as u32);
    let after = malloc_object_count_for_test();

    assert_eq!(after, before);
    assert_eq!(unsafe { (*s).byte_len }, data.len() as u32);
    assert_eq!(unsafe { (*s).flags }, STRING_FLAG_WTF8_VALIDATED);
    assert!(crate::arena::pointer_in_nursery(s as usize));
    assert!(!crate::arena::pointer_in_old_gen(s as usize));

    unsafe {
        let header = gc_header_for_string(s);
        assert_eq!((*header).obj_type, crate::gc::GC_TYPE_STRING);
        assert_ne!((*header).gc_flags & crate::gc::GC_FLAG_ARENA, 0);
        assert_eq!((*header).gc_flags & crate::gc::GC_FLAG_TENURED, 0);
    }
}

#[test]
fn large_heap_strings_use_young_nonmoving_storage_without_malloc_tracking() {
    let len = crate::gc::LARGE_OBJECT_THRESHOLD_BYTES + 1;
    let data = vec![b'L'; len];
    let before = malloc_object_count_for_test();
    let s = js_string_from_bytes(data.as_ptr(), data.len() as u32);
    let after = malloc_object_count_for_test();

    assert_eq!(after, before);
    assert_eq!(unsafe { (*s).byte_len }, len as u32);
    assert_eq!(unsafe { (*s).flags }, STRING_FLAG_WTF8_VALIDATED);
    assert!(!crate::arena::pointer_in_old_gen(s as usize));
    assert!(crate::arena::is_large_storage(s as usize));
    assert!(crate::arena::pointer_in_nursery(s as usize));
    assert_eq!(string_as_str(s), std::str::from_utf8(&data).unwrap());

    unsafe {
        let header = gc_header_for_string(s);
        assert_eq!((*header).obj_type, crate::gc::GC_TYPE_STRING);
        assert_ne!((*header).gc_flags & crate::gc::GC_FLAG_ARENA, 0);
        assert_eq!((*header).gc_flags & crate::gc::GC_FLAG_TENURED, 0);
    }
}

#[test]
fn weak_interned_strings_reuse_content_until_a_heap_change() {
    let key = b"gc-managed-intern-key";
    let hash = fnv1a_for_test(key);
    let slot = (hash as usize) & INTERN_TABLE_MASK;
    let old_entry = with_intern_table(|t| unsafe { (*t)[slot] });

    let first = js_string_from_bytes(key.as_ptr(), key.len() as u32);
    let canonical = js_string_intern(first, hash);
    let second = js_string_from_bytes(key.as_ptr(), key.len() as u32);
    let reinterned = js_string_intern(second, hash);

    assert_eq!(canonical, first);
    assert_eq!(reinterned, canonical);
    assert_eq!(js_string_equals(canonical, second), 1);

    unsafe {
        let header = gc_header_for_string(canonical);
        assert_ne!((*header).gc_flags & crate::gc::GC_FLAG_INTERNED, 0);
    }
    with_intern_table(|t| unsafe {
        (*t)[slot] = old_entry;
    });
}

#[test]
fn weak_intern_publication_waits_for_all_heap_changes_to_close() {
    use crate::gc::heap_generation::{HeapChange, HeapChangeKind};
    let bytes = b"weak-open-window";
    let hash = fnv1a_for_test(bytes);
    super::intern::test_clear_intern_table();
    let make = || js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    let first = js_string_intern(make(), hash);
    assert_eq!(super::intern::intern_lookup_bytes(bytes), Some(first));
    {
        let _outer = HeapChange::begin(HeapChangeKind::Sweep);
        assert!(super::intern::intern_lookup_bytes(bytes).is_none());
        let during = js_string_intern(make(), hash);
        assert_eq!(super::intern::test_intern_slot_ptr(hash), 0);
        {
            let _inner = HeapChange::begin(HeapChangeKind::Sweep);
            let second =
                super::intern::intern_prehashed_bytes(bytes.as_ptr(), bytes.len(), hash, false);
            assert_ne!(second, during);
            assert_eq!(super::intern::test_intern_slot_ptr(hash), 0);
        }
        js_string_intern(make(), hash);
        assert_eq!(super::intern::test_intern_slot_ptr(hash), 0);
    }
    let published = js_string_intern(make(), hash);
    assert_eq!(
        super::intern::test_intern_slot_ptr(hash),
        published as usize
    );
    assert_eq!(js_string_intern(make(), hash), published);
    super::intern::test_clear_intern_table();
}

#[test]
fn weak_intern_identity_survives_unrelated_realloc_but_not_string_realloc() {
    let _guard = crate::gc::CopyingNurseryTestGuard::new(0);
    let bytes = b"weak-resize-owner";
    let hash = fnv1a_for_test(bytes);
    super::intern::test_clear_intern_table();
    let first = js_string_intern(
        js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32),
        hash,
    );
    // Realloc a real tracked cell, rather than only opening an empty scope.
    let unrelated = crate::gc::gc_malloc(64, crate::gc::GC_TYPE_OBJECT);
    let _grown = crate::gc::gc_realloc(unrelated, 4096);
    assert_eq!(super::intern::intern_lookup_bytes(bytes), Some(first));
    // Build a real malloc-backed StringHeader and publish it weakly, then
    // force that exact allocation through the raw realloc boundary.
    let key = crate::gc::gc_malloc(
        std::mem::size_of::<StringHeader>() + bytes.len(),
        crate::gc::GC_TYPE_STRING,
    ) as *mut StringHeader;
    unsafe {
        init_string_header(
            key,
            bytes.len() as u32,
            bytes.len() as u32,
            bytes.len() as u32,
            0,
            STRING_FLAG_WTF8_VALIDATED,
        );
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), string_data(key) as *mut u8, bytes.len());
    }
    super::intern::test_clear_intern_table();
    assert_eq!(js_string_intern(key, hash), key);
    assert_eq!(
        super::intern::intern_lookup_bytes(bytes),
        Some(key as *const _)
    );
    let moved = crate::gc::gc_realloc(key.cast(), 1024 * 1024);
    assert!(!moved.is_null());
    assert!(super::intern::intern_lookup_bytes(bytes).is_none());
    super::intern::test_clear_intern_table();
}

#[test]
fn test_string_slice() {
    let s = js_string_from_bytes(b"hello world".as_ptr(), 11);
    let slice = js_string_slice(s, 0, 5);
    assert_eq!(string_as_str(slice), "hello");

    let slice2 = js_string_slice(s, 6, 11);
    assert_eq!(string_as_str(slice2), "world");
}

#[test]
fn test_string_index_of() {
    let s = js_string_from_bytes(b"hello world".as_ptr(), 11);
    let needle = js_string_from_bytes(b"world".as_ptr(), 5);
    assert_eq!(js_string_index_of(s, needle), 6);

    let not_found = js_string_from_bytes(b"xyz".as_ptr(), 3);
    assert_eq!(js_string_index_of(s, not_found), -1);
}

#[test]
fn test_string_last_index_of_from() {
    let s = js_string_from_bytes(b"abcabc".as_ptr(), 6);
    let c = js_string_from_bytes(b"c".as_ptr(), 1);
    // has_pos == 0 → search to the end (same as plain lastIndexOf).
    assert_eq!(js_string_last_index_of_from(s, c, 0.0, 0), 5);
    // Explicit position bounds the match start.
    assert_eq!(js_string_last_index_of_from(s, c, 3.0, 1), 2);
    assert_eq!(js_string_last_index_of_from(s, c, 0.0, 1), -1); // no 'c' at/before 0
    assert_eq!(js_string_last_index_of_from(s, c, 100.0, 1), 5); // clamp to end
    assert_eq!(js_string_last_index_of_from(s, c, -5.0, 1), -1); // negative → 0
                                                                 // Not found.
    let z = js_string_from_bytes(b"z".as_ptr(), 1);
    assert_eq!(js_string_last_index_of_from(s, z, 100.0, 1), -1);
    // Empty needle → min(position, length).
    let empty = js_string_from_bytes(b"".as_ptr(), 0);
    assert_eq!(js_string_last_index_of_from(s, empty, 2.0, 1), 2);
    assert_eq!(js_string_last_index_of_from(s, empty, 100.0, 1), 6);
}

#[test]
fn test_string_split() {
    use crate::array::{js_array_get_f64, js_array_length};

    let s = js_string_from_bytes(b"a,b,c".as_ptr(), 5);
    let delim = js_string_from_bytes(b",".as_ptr(), 1);
    let arr = js_string_split(s, delim);

    assert_eq!(js_array_length(arr), 3);
    // `split` produces a pointer-only result array. Its layout is recorded
    // once for the initialized prefix rather than through one side-table
    // update per string element.
    assert_eq!(
        crate::gc::test_layout_pointer_slot_count(arr as usize, 3),
        Some(3)
    );

    // Get the string pointers from the array and verify their contents
    // Note: split() stores NaN-boxed string pointers with STRING_TAG
    const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;

    unsafe {
        // Extract pointer from NaN-boxed value by masking off STRING_TAG
        let ptr0 = (js_array_get_f64(arr, 0).to_bits() & POINTER_MASK) as *const StringHeader;
        let ptr1 = (js_array_get_f64(arr, 1).to_bits() & POINTER_MASK) as *const StringHeader;
        let ptr2 = (js_array_get_f64(arr, 2).to_bits() & POINTER_MASK) as *const StringHeader;

        assert_eq!(string_as_str(ptr0), "a");
        assert_eq!(string_as_str(ptr1), "b");
        assert_eq!(string_as_str(ptr2), "c");
        // ASCII parts carry the encoding proof.
        assert_eq!((*ptr0).flags, STRING_FLAG_WTF8_VALIDATED);
        assert_eq!((*ptr1).flags, STRING_FLAG_WTF8_VALIDATED);
        assert_eq!((*ptr2).flags, STRING_FLAG_WTF8_VALIDATED);
    }

    // A later non-pointer write must conservatively drop the specialized
    // pointer-only layout instead of retaining stale pointer assumptions.
    crate::array::js_array_set_f64(arr, 1, 42.0);
    assert_eq!(
        crate::gc::test_layout_pointer_slot_count(arr as usize, 3),
        None
    );
}

#[test]
fn test_string_split_part_value() {
    let s = js_string_from_bytes(b"a,b,c".as_ptr(), 5);
    let delim = js_string_from_bytes(b",".as_ptr(), 1);
    let value = super::split::js_string_split_part_value(s, delim, 1);
    let ptr = (value.to_bits() & crate::value::POINTER_MASK) as *const StringHeader;
    assert_eq!(string_as_str(ptr), "b");
    assert_eq!(
        super::split::js_string_split_part_value(s, delim, 3).to_bits(),
        crate::value::TAG_UNDEFINED
    );
}

#[test]
fn test_string_split_part_utf16_length() {
    let ascii = js_string_from_bytes(b"a,bc,d".as_ptr(), 6);
    let comma = js_string_from_bytes(b",".as_ptr(), 1);
    assert_eq!(
        super::split::js_string_split_part_utf16_length(ascii, comma, 1),
        2.0
    );
    assert_eq!(
        super::split::js_string_split_part_utf16_length(ascii, comma, 3),
        0.0
    );
    let trailing = js_string_from_bytes(b"a,".as_ptr(), 2);
    assert_eq!(
        super::split::js_string_split_part_utf16_length(trailing, comma, 1),
        0.0
    );

    let unicode = js_string_from_str("a,😀,d");
    assert_eq!(
        super::split::js_string_split_part_utf16_length(unicode, comma, 1),
        2.0
    );

    let multi = js_string_from_bytes(b"a--bc".as_ptr(), 5);
    let double_dash = js_string_from_bytes(b"--".as_ptr(), 2);
    assert_eq!(
        super::split::js_string_split_part_utf16_length(multi, double_dash, 1),
        2.0
    );
}

#[test]
fn test_scalar_split_parts_derive_malformed_metadata_from_part_bytes() {
    let source_bytes = [0x80u8, b'|', 0xF0];
    let source = js_string_from_bytes(source_bytes.as_ptr(), source_bytes.len() as u32);
    let delimiter = js_string_from_bytes(b"|".as_ptr(), 1);

    assert_eq!(
        super::split::js_string_split_part_utf16_length(source, delimiter, 0),
        0.0
    );
    assert_eq!(
        super::split::js_string_split_part_utf16_length(source, delimiter, 1),
        2.0
    );

    let value = super::split::js_string_split_part_value(source, delimiter, 1);
    let part = crate::value::js_nanbox_get_pointer(value) as *const StringHeader;
    let bytes = unsafe { slice::from_raw_parts(string_data(part), (*part).byte_len as usize) };
    assert_eq!(bytes, &[0xF0]);
    assert_eq!(unsafe { (*part).utf16_len }, 2);
}

#[test]
fn test_scalar_split_part_value_preserves_lone_surrogate_flag() {
    let source_bytes = [0xEDu8, 0xA0, 0x80, b'|', b'A'];
    let source = js_string_from_wtf8_bytes(source_bytes.as_ptr(), source_bytes.len() as u32);
    let delimiter = js_string_from_bytes(b"|".as_ptr(), 1);

    let value = super::split::js_string_split_part_value(source, delimiter, 0);
    let part = crate::value::js_nanbox_get_pointer(value) as *const StringHeader;
    assert_eq!(
        unsafe { (*part).flags & STRING_FLAG_HAS_LONE_SURROGATES },
        STRING_FLAG_HAS_LONE_SURROGATES
    );
}

#[test]
fn test_uppercase_split_length_and_index_of_without_intermediate_string() {
    let dash = js_string_from_bytes(b"-".as_ptr(), 1);
    let ascii = js_string_from_bytes(b"item-9".as_ptr(), 6);
    let nine = js_string_from_bytes(b"9".as_ptr(), 1);
    assert_eq!(
        super::split::js_string_to_upper_case_split_part_utf16_length(ascii, dash, 1),
        1.0
    );
    assert_eq!(
        super::slice_ops::js_string_to_upper_case_index_of(ascii, nine),
        5
    );

    let unicode = js_string_from_str("straße-😀");
    let ss = js_string_from_bytes(b"SS".as_ptr(), 2);
    assert_eq!(
        super::split::js_string_to_upper_case_split_part_utf16_length(unicode, dash, 1),
        2.0
    );
    assert_eq!(
        super::slice_ops::js_string_to_upper_case_index_of(unicode, ss),
        4
    );

    let malformed_bytes = [b'a', b'-', 0xF0];
    let malformed = js_string_from_bytes(malformed_bytes.as_ptr(), malformed_bytes.len() as u32);
    assert_eq!(
        super::split::js_string_to_upper_case_split_part_utf16_length(malformed, dash, 1),
        2.0
    );
}

#[test]
fn test_string_append_inplace() {
    // First append: creates new string with 2x capacity and refcount=1
    let a = js_string_from_bytes(b"hello".as_ptr(), 5);
    let b = js_string_from_bytes(b" world".as_ptr(), 6);
    let result = js_string_append(a, b);
    assert_eq!(string_as_str(result), "hello world");
    assert_eq!(unsafe { (*result).refcount }, 1); // uniquely owned
    assert!(unsafe { (*result).capacity } >= 22); // 2x capacity

    // Second append: should reuse same allocation (in-place)
    let c = js_string_from_bytes(b"!".as_ptr(), 1);
    let result2 = js_string_append(result, c);
    assert_eq!(result2, result); // Same pointer — in-place append!
    assert_eq!(string_as_str(result2), "hello world!");
    assert_eq!(unsafe { (*result2).refcount }, 1); // still uniquely owned
}

#[test]
fn test_string_append_shared_no_inplace() {
    // Create a string via append (refcount=1)
    let a = js_string_from_bytes(b"hello".as_ptr(), 5);
    let b = js_string_from_bytes(b" ".as_ptr(), 1);
    let result = js_string_append(a, b);
    assert_eq!(unsafe { (*result).refcount }, 1);

    // Mark as shared (simulates `let y = x` in codegen)
    js_string_addref(result);
    assert_eq!(unsafe { (*result).refcount }, 0); // shared

    // Append should NOT be in-place — must allocate fresh
    let c = js_string_from_bytes(b"world".as_ptr(), 5);
    let result2 = js_string_append(result, c);
    assert_ne!(result2, result); // Different pointer — allocated fresh
    assert_eq!(string_as_str(result2), "hello world");
    assert_eq!(string_as_str(result), "hello "); // Original unchanged
}

#[test]
fn test_string_append_empty_reuses_only_shared_source() {
    let empty = js_string_from_bytes(b"".as_ptr(), 0);
    let shared = js_string_from_bytes(b"suffix".as_ptr(), 6);
    assert_eq!(unsafe { (*shared).refcount }, 0);

    let reused = js_string_append(empty, shared);
    assert_eq!(reused, shared);
    assert_eq!(unsafe { (*reused).refcount }, 0);

    // A later append must allocate instead of changing the aliased source.
    let bang = js_string_from_bytes(b"!".as_ptr(), 1);
    let grown = js_string_append(reused, bang);
    assert_ne!(grown, shared);
    assert_eq!(string_as_str(shared), "suffix");
    assert_eq!(string_as_str(grown), "suffix!");

    // A unique source cannot be reused: doing so would silently create a
    // second owner while leaving its in-place mutation permission intact.
    let a = js_string_from_bytes(b"a".as_ptr(), 1);
    let b = js_string_from_bytes(b"b".as_ptr(), 1);
    let unique = js_string_append(a, b);
    assert_eq!(unsafe { (*unique).refcount }, 1);
    let empty2 = js_string_from_bytes(b"".as_ptr(), 0);
    let copied = js_string_append(empty2, unique);
    assert_ne!(copied, unique);
    assert_eq!(string_as_str(copied), "ab");
    assert_eq!(string_as_str(unique), "ab");

    // The tag-checked codegen entry point applies the same ownership rule.
    let empty3 = js_string_from_bytes(b"".as_ptr(), 0);
    assert_eq!(js_string_append_known_heap(empty3, shared), shared);
    let empty4 = js_string_from_bytes(b"".as_ptr(), 0);
    let copied_known = js_string_append_known_heap(empty4, unique);
    assert_ne!(copied_known, unique);
    assert_eq!(string_as_str(copied_known), "ab");
}

#[test]
fn test_string_append_self() {
    // Self-append (s += s) must always allocate fresh
    let a = js_string_from_bytes(b"ab".as_ptr(), 2);
    let result = js_string_append(a, a);
    assert_eq!(string_as_str(result), "abab");
}

#[test]
fn test_string_append_loop() {
    // Simulate the common loop pattern: result = result + "x" repeated
    let mut result = js_string_from_bytes(b"".as_ptr(), 0);
    let x = js_string_from_bytes(b"x".as_ptr(), 1);
    let mut inplace_count = 0u32;
    for _ in 0..1000 {
        let old_ptr = result;
        result = js_string_append(result, x);
        if result == old_ptr {
            inplace_count += 1;
        }
    }
    assert_eq!(js_string_length(result), 1000);
    // Most appends should be in-place (only ~10 re-allocations for 1000 appends)
    assert!(
        inplace_count > 980,
        "Expected >980 in-place appends, got {}",
        inplace_count
    );
}

#[test]
fn string_append_chain_owns_one_result_and_reuses_capacity() {
    fn boxed(s: *mut StringHeader) -> f64 {
        f64::from_bits(crate::value::STRING_TAG | (s as u64 & crate::value::POINTER_MASK))
    }
    fn heap(text: &str) -> *mut StringHeader {
        js_string_from_bytes(text.as_ptr(), text.len() as u32)
    }

    let first_parts = [
        boxed(heap("")),
        boxed(heap("[")),
        boxed(heap("n")),
        boxed(heap("]")),
    ];
    let first = js_string_append_chain(first_parts.as_ptr(), first_parts.len() as i32);
    assert_eq!(string_as_str(first), "[n]");
    assert_eq!(unsafe { (*first).refcount }, 1);
    assert_eq!(unsafe { (*first).capacity }, 3);

    let second_parts = [
        boxed(first),
        boxed(heap("[")),
        boxed(heap("fib")),
        boxed(heap("]")),
    ];
    let second = js_string_append_chain(second_parts.as_ptr(), second_parts.len() as i32);
    assert_ne!(second, first);
    assert_eq!(string_as_str(second), "[n][fib]");
    assert_eq!(unsafe { (*second).refcount }, 1);
    assert!(unsafe { (*second).capacity } >= 32);

    let third_parts = [
        boxed(second),
        boxed(heap("[")),
        boxed(heap("x")),
        boxed(heap("]")),
    ];
    let third = js_string_append_chain(third_parts.as_ptr(), third_parts.len() as i32);
    assert_eq!(third, second);
    assert_eq!(string_as_str(third), "[n][fib][x]");
}

#[test]
fn string_append_chain_falls_back_for_overlap_and_dynamic_parts() {
    fn boxed(s: *mut StringHeader) -> f64 {
        f64::from_bits(crate::value::STRING_TAG | (s as u64 & crate::value::POINTER_MASK))
    }

    let value = js_string_from_bytes(b"ab".as_ptr(), 2);
    let overlap = [boxed(value), boxed(value)];
    let doubled = js_string_append_chain(overlap.as_ptr(), overlap.len() as i32);
    assert_ne!(doubled, value);
    assert_eq!(string_as_str(value), "ab");
    assert_eq!(string_as_str(doubled), "abab");

    let suffix = js_string_from_bytes(b"x".as_ptr(), 1);
    let dynamic = [42.0, boxed(suffix)];
    let joined = js_string_append_chain(dynamic.as_ptr(), dynamic.len() as i32);
    assert_eq!(string_as_str(joined), "42x");
}

// ── Repsel Phase 3a: js_string_compare_value ───────────────────────────────

#[test]
fn string_compare_value_heap_and_sso_mixes() {
    use super::compare::js_string_compare_value;
    let heap = |s: &str| {
        let p = js_string_from_bytes(s.as_ptr(), s.len() as u32);
        f64::from_bits(crate::value::JSValue::string_ptr(p).bits())
    };
    let sso = |s: &str| {
        f64::from_bits(
            crate::value::JSValue::try_short_string(s.as_bytes())
                .expect("<=5 bytes")
                .bits(),
        )
    };
    // heap × heap
    assert_eq!(js_string_compare_value(heap("abc"), heap("abd")), -1);
    assert_eq!(js_string_compare_value(heap("abc"), heap("abc")), 0);
    // SSO × SSO
    assert_eq!(js_string_compare_value(sso("ab"), sso("ac")), -1);
    assert_eq!(js_string_compare_value(sso("ab"), sso("ab")), 0);
    assert_eq!(js_string_compare_value(sso("b"), sso("a")), 1);
    // mixed representations, equal content
    assert_eq!(js_string_compare_value(sso("ok"), heap("ok")), 0);
    assert_eq!(js_string_compare_value(heap("ok"), sso("oz")), -1);
    // astral vs BMP: UTF-16 code-unit order, not code-point order
    assert_eq!(
        js_string_compare_value(heap("\u{1F600}"), heap("\u{FFFD}")),
        -1
    );
    // number operand coerces via its decimal string form (legacy unified
    // behavior this helper's arm replaces) — both orders and both string
    // representations, exercising the "allocating coercions complete before
    // any heap-payload view is taken" phase split (the number path calls
    // js_number_to_string, which allocates and may move the other operand's
    // heap string under evacuation).
    assert_eq!(js_string_compare_value(42.0, heap("42")), 0);
    assert_eq!(js_string_compare_value(heap("42"), 42.0), 0);
    assert_eq!(js_string_compare_value(42.0, heap("5")), -1);
    assert_eq!(js_string_compare_value(heap("5"), 42.0), 1);
    assert_eq!(js_string_compare_value(42.0, sso("42")), 0);
    assert_eq!(js_string_compare_value(sso("41"), 42.0), -1);
    assert_eq!(js_string_compare_value(1.5, 2.5), -1); // both numbers coerce
                                                       // non-string, non-number operands rank as invalid
    let undef = f64::from_bits(crate::value::JSValue::undefined().bits());
    assert_eq!(js_string_compare_value(undef, heap("x")), -1);
    assert_eq!(js_string_compare_value(heap("x"), undef), 1);
    assert_eq!(js_string_compare_value(undef, undef), 0);
}

// ── js_string_concat_box's non-string operand delegates ────────────────────

/// A `string`-declared operand that holds something else at runtime must get
/// the full dynamic `+`, not silently vanish.
///
/// Perry does not validate declared types at runtime, so the codegen's
/// static string proof (`is_definitely_string_expr`) is a claim about an
/// ANNOTATION. This helper used to treat an operand it could not decode as
/// the empty string, which made `"ab" + 42` render as `"ab"` — a silent wrong
/// answer, and the reason the concat fast path had to be withheld from every
/// declaration-based proof. Delegating instead is what lets the proof be a
/// performance decision that cannot change a program's output.
#[test]
fn concat_box_delegates_a_non_string_operand_to_the_dynamic_add() {
    let heap = |s: &str| {
        let p = js_string_from_bytes(s.as_ptr(), s.len() as u32);
        f64::from_bits(crate::value::JSValue::string_ptr(p).bits())
    };
    let text = |v: f64| {
        let p = crate::value::js_jsvalue_to_string(v);
        let bytes = unsafe { std::slice::from_raw_parts(string_data(p), (*p).byte_len as usize) };
        String::from_utf8(bytes.to_vec()).expect("ascii")
    };

    // string + number → concatenation with the number's decimal form.
    assert_eq!(text(js_string_concat_box(heap("ab"), 42.0)), "ab42");
    // number + string → same, other order.
    assert_eq!(text(js_string_concat_box(42.0, heap("ab"))), "42ab");
    // Both operands lying: `+` is then plain numeric addition, and the result
    // is a NUMBER, not a string. This is the arm the old `unwrap_or` answered
    // with the empty string.
    assert_eq!(js_string_concat_box(40.0, 2.0), 42.0);
    // An int32-tagged operand must decode to its value, not to its boxed bits.
    let int42 = f64::from(42);
    assert_eq!(text(js_string_concat_box(heap("n="), int42)), "n=42");
    // undefined / null keep their ToString forms.
    let undef = f64::from_bits(crate::value::JSValue::undefined().bits());
    assert_eq!(text(js_string_concat_box(heap("v:"), undef)), "v:undefined");

    // The all-strings path is untouched, including the SSO result encoding.
    let sso_result = js_string_concat_box(heap("a"), heap("b"));
    assert_eq!(text(sso_result), "ab");
    assert!(
        crate::value::JSValue::from_bits(sso_result.to_bits()).is_short_string(),
        "a 2-byte ASCII result must still be assembled inline as SSO"
    );
}

// ---------------------------------------------------------------- #7837

/// NaN-box a heap string, the way codegen's `nanbox_string_inline` does.
fn boxed_heap(s: &str) -> f64 {
    let h = js_string_from_bytes(s.as_ptr(), s.len() as u32);
    crate::value::js_nanbox_string(h as i64)
}

fn boxed_text(v: f64) -> String {
    let p = crate::value::js_jsvalue_to_string(v);
    string_as_str(p).to_string()
}

#[test]
fn string_add_value_picks_the_operator_from_the_bits() {
    // #7837 defect 1. `js_string_concat_value` takes an already-unboxed
    // `StringHeader*`, so it cannot tell a lie from a string; these two take
    // the NaN-box precisely so they can.
    unsafe {
        // A real string on the declared side concatenates, whatever the other
        // operand holds — including a heap string, an SSO string and a number.
        assert_eq!(
            boxed_text(js_string_add_value(boxed_heap("ab"), 5.0)),
            "ab5"
        );
        assert_eq!(
            boxed_text(js_value_add_string(5.0, boxed_heap("ab"))),
            "5ab"
        );
        let sso = js_string_new_sso(b"ab".as_ptr(), 2);
        assert_eq!(boxed_text(js_string_add_value(sso, 5.0)), "ab5");
        assert_eq!(boxed_text(js_value_add_string(5.0, sso)), "5ab");
        assert_eq!(
            boxed_text(js_string_add_value(boxed_heap("ab"), boxed_heap("cd"))),
            "abcd"
        );

        // A LIE on the declared side is a numeric add, not a concatenation:
        // `const s: string = (42 as any); s + 7` is 49 in Node, and was "427".
        assert_eq!(js_string_add_value(42.0, 7.0), 49.0);
        assert_eq!(js_value_add_string(7.0, 42.0), 49.0);
        // ...and still concatenates when the OTHER operand is a real string.
        assert_eq!(
            boxed_text(js_string_add_value(42.0, boxed_heap("x"))),
            "42x"
        );
        assert_eq!(
            boxed_text(js_value_add_string(boxed_heap("x"), 42.0)),
            "x42"
        );
    }
}

/// #7912: the unrooted `js_string_concat_chain` fast path.
///
/// The change it covers replaces ~2N transient-handle round trips per chain
/// with a proof: `string_storage_alloc_no_collect` returns `Some` only when
/// the nursery block that was already open could serve the request, and that
/// is the one arena path that precedes `gc_check_trigger`. These tests hold
/// both halves — that the answer is unchanged, and that the premise the
/// answer rests on is actually true at run time.
mod concat_chain_no_collect {
    use super::super::concat::CONCAT_CHAIN_NO_COLLECT_HITS;
    use super::*;

    fn hits() -> u64 {
        CONCAT_CHAIN_NO_COLLECT_HITS.with(|c| c.get())
    }

    fn heap(text: &str) -> f64 {
        let p = js_string_from_bytes(text.as_ptr(), text.len() as u32);
        f64::from_bits(crate::value::STRING_TAG | (p as u64 & 0x0000_FFFF_FFFF_FFFF))
    }

    fn chain(parts: &[f64]) -> *mut StringHeader {
        js_string_concat_chain(parts.as_ptr(), parts.len() as i32)
    }

    fn text(s: *mut StringHeader) -> String {
        string_as_str(s).to_string()
    }

    /// The exact shape a tree-walking interpreter's environment lookup emits:
    /// `seen = seen + "[" + names[i] + "]"`, four heap-string parts, run in a
    /// loop so the accumulator grows.
    #[test]
    fn four_heap_string_parts_take_the_unrooted_path_and_answer_correctly() {
        let before = hits();
        let mut acc = heap("");
        let mut expected = String::new();
        for name in ["n", "fib", "go", "cat"] {
            acc = {
                let joined = chain(&[acc, heap("["), heap(name), heap("]")]);
                expected = format!("{expected}[{name}]");
                assert_eq!(text(joined), expected);
                f64::from_bits(crate::value::STRING_TAG | (joined as u64 & 0x0000_FFFF_FFFF_FFFF))
            };
        }
        assert!(
            hits() >= before + 4,
            "every all-heap-string chain must take the unrooted path: {} -> {}",
            before,
            hits()
        );
    }

    /// The safety premise, asserted rather than assumed: a fast-path chain
    /// reaches ZERO allocation-point GC triggers. If it ever reached one, the
    /// raw part pointers read in the sizing loop could have been moved out
    /// from under the copy loop — which is precisely the bug the transient
    /// handles used to prevent.
    #[test]
    fn the_unrooted_path_reaches_no_collection_point() {
        // Warm the block so the very first allocation of the test is not the
        // one that installs a fresh one.
        let _ = chain(&[heap("warm"), heap("up")]);
        crate::arena::reset_gc_trigger_arena_probe();
        let triggers_before = crate::arena::gc_trigger_arena_calls();
        let hits_before = hits();

        let joined = chain(&[heap("a"), heap("bb"), heap("ccc")]);
        assert_eq!(text(joined), "abbccc");

        assert!(
            hits() > hits_before,
            "test premise: the chain must have taken the unrooted path"
        );
        assert_eq!(
            crate::arena::gc_trigger_arena_calls(),
            triggers_before,
            "the unrooted path must not reach an allocation-point collection"
        );
    }

    /// Unsupported conversions keep the rooted path. Numbers and inline
    /// strings now use the primitive no-collect contract instead.
    #[test]
    fn unsupported_primitive_parts_fall_back_to_the_rooted_path() {
        for (parts, want) in [
            (
                vec![heap("v="), f64::from_bits(crate::value::TAG_UNDEFINED)],
                "v=undefined",
            ),
            (
                vec![heap("v="), f64::from_bits(crate::value::TAG_NULL)],
                "v=null",
            ),
            (
                vec![heap("v="), f64::from_bits(crate::value::TAG_TRUE)],
                "v=true",
            ),
        ] {
            let before = hits();
            assert_eq!(text(chain(&parts)), want);
            assert_eq!(
                hits(),
                before,
                "a non-heap-string part must not take the unrooted path: {want}"
            );
        }
    }

    /// An EMPTY part contributes no bytes AND no flags — the rooted loop ORs
    /// `piece_flags` inside its `blen > 0` guard, and a fast path that
    /// diverged there would change WTF-8 behaviour silently rather than
    /// visibly.
    #[test]
    fn empty_parts_contribute_neither_bytes_nor_flags() {
        let empty = heap("");
        let joined = chain(&[empty, heap("a"), empty, heap("b"), empty]);
        assert_eq!(text(joined), "ab");
        unsafe {
            assert_eq!((*joined).byte_len, 2);
            assert_eq!((*joined).utf16_len, 2);
            assert_eq!((*joined).flags & STRING_FLAG_HAS_LONE_SURROGATES, 0);
        }
    }

    /// Multi-byte and surrogate handling survives the fast path: `utf16_len`
    /// is summed from the parts, and an adjacent high→low pair produced by
    /// the JOIN is still canonicalised to its astral form.
    #[test]
    fn utf16_length_and_surrogate_canonicalisation_survive_the_fast_path() {
        let joined = chain(&[heap("é"), heap("漢"), heap("ab")]);
        assert_eq!(text(joined), "é漢ab");
        unsafe {
            assert_eq!((*joined).utf16_len, 4);
            assert_eq!((*joined).byte_len, 2 + 3 + 2);
        }

        let high = js_string_from_char_code(0xD83D as f64);
        let low = js_string_from_char_code(0xDE00 as f64);
        let hi_box =
            f64::from_bits(crate::value::STRING_TAG | (high as u64 & 0x0000_FFFF_FFFF_FFFF));
        let lo_box =
            f64::from_bits(crate::value::STRING_TAG | (low as u64 & 0x0000_FFFF_FFFF_FFFF));
        let merged = chain(&[hi_box, lo_box]);
        assert_eq!(text(merged), "\u{1F600}");
        unsafe {
            assert_eq!((*merged).utf16_len, 2);
        }
    }

    /// The REAL fallback: not "a part was a number", but "the open nursery
    /// block could not serve the result". Driven on its own thread so filling
    /// the block cannot leak into the rest of the suite.
    ///
    /// This is the arm that used to be reachable only in production. It has to
    /// answer identically, because a refusal is not an event — nothing has
    /// collected at that point, so the rooted path re-reads its operands from
    /// the same `parts` array and gets the same pointers.
    #[test]
    fn a_full_block_falls_back_to_the_rooted_path_with_the_same_answer() {
        std::thread::spawn(|| {
            // Fill the open block through the same no-collect entry the concat
            // uses, so the very next chain is guaranteed to be refused.
            // Build the operands FIRST — `js_string_from_bytes` goes through
            // the COLLECTING entry and would install a fresh block, undoing
            // the fill.
            let parts = [
                heap("a"),
                42.0,
                js_string_new_sso(b"bb".as_ptr(), 2),
                heap("dddd"),
            ];

            // Now fill through the no-collect entry, which by construction
            // installs nothing and moves nothing, so `parts` stays valid.
            // Coarse-to-fine, because refusing a 4 KB request only proves
            // there is less than 4 KB left — and a 4-part chain of 10 bytes
            // fits in 40.
            let mut filled = false;
            for chunk in [crate::gc::LARGE_OBJECT_THRESHOLD_BYTES / 4, 256, 8] {
                let bound = 8 * 1024 * 1024 / chunk;
                filled = false;
                for _ in 0..bound {
                    if crate::arena::arena_alloc_gc_no_collect(chunk, 8, crate::gc::GC_TYPE_STRING)
                        .is_null()
                    {
                        filled = true;
                        break;
                    }
                }
                assert!(filled, "test premise: {chunk} B fill never refused");
            }
            assert!(filled, "test premise: the block must actually be full");

            let before = hits();
            let joined = chain(&parts);
            assert_eq!(text(joined), "a42bbdddd");
            assert_eq!(
                hits(),
                before,
                "with the block full the chain must have taken the ROOTED path"
            );
        })
        .join()
        .expect("full-block fallback test panicked");
    }

    /// The 4/8/32 scratch-size dispatch all route through the same fast path.
    #[test]
    fn every_scratch_size_class_takes_the_fast_path() {
        for n in [1usize, 2, 4, 5, 8, 9, 16, 32] {
            let parts: Vec<f64> = (0..n).map(|i| heap(&format!("{i}"))).collect();
            let want: String = (0..n).map(|i| i.to_string()).collect();
            let before = hits();
            assert_eq!(text(chain(&parts)), want, "n={n}");
            assert!(hits() > before, "n={n} must take the unrooted path");
        }
    }
}

/// The short-concat memo: `"prefix" + smallint` results are content-addressed,
/// so two evaluations producing the same bytes share one string object.
///
/// This asserts OBJECT IDENTITY, not equality. Equality would pass whether or
/// not the memo fires, which would make it a test that cannot fail — the whole
/// point is proving the allocation was skipped.
#[test]
fn concat_memo_returns_one_object_for_equal_results() {
    let _lock = crate::gc::global_side_table_test_lock();
    crate::string::concat::test_clear_concat_memo();

    crate::string::concat::test_reset_memo_governor();
    let prefix = crate::string::js_string_from_bytes(b"field_".as_ptr(), 6);
    // #9391's doorkeeper admits a result on its SECOND sighting, so the third
    // evaluation is the first that can share. That ordering is the point: a
    // result seen once never costs a rooted entry.
    let _first = crate::string::js_string_concat_value(prefix, 7.0);
    let second = crate::string::js_string_concat_value(prefix, 7.0);
    // A DIFFERENT prefix object with the same bytes must still reach the entry:
    // the memo is keyed on result content, not on operand identity.
    let other_prefix = crate::string::js_string_from_bytes(b"field_".as_ptr(), 6);
    assert_ne!(prefix as usize, other_prefix as usize);
    let third = crate::string::js_string_concat_value(other_prefix, 7.0);

    assert_eq!(
        second as usize, third as usize,
        "once admitted, equal concat results must share one memoized string"
    );
    let first = third;
    unsafe {
        assert_eq!((*first).byte_len, 7);
        // Shared, so the in-place `+=` append can never mutate it under a
        // second holder — the property that makes sharing sound at all.
        assert_eq!((*first).refcount, 0);
        let bytes = std::slice::from_raw_parts(crate::string::string_data(first), 7);
        assert_eq!(bytes, b"field_7");
    }
}

/// Distinct results must not alias, including across the memo's hash: a
/// collision has to degrade to a miss, never to a wrong string.
#[test]
fn concat_memo_never_aliases_distinct_results() {
    let _lock = crate::gc::global_side_table_test_lock();
    crate::string::concat::test_clear_concat_memo();

    let prefix = crate::string::js_string_from_bytes(b"field_".as_ptr(), 6);
    let mut seen: Vec<(usize, String)> = Vec::new();
    for n in 0..40u32 {
        let s = crate::string::js_string_concat_value(prefix, n as f64);
        let text = unsafe {
            let b =
                std::slice::from_raw_parts(crate::string::string_data(s), (*s).byte_len as usize);
            String::from_utf8_lossy(b).into_owned()
        };
        assert_eq!(text, format!("field_{n}"));
        for (other_ptr, other_text) in &seen {
            if *other_text != text {
                assert_ne!(
                    *other_ptr, s as usize,
                    "distinct results {other_text} and {text} must not share an object"
                );
            }
        }
        seen.push((s as usize, text));
    }
}

/// A non-ASCII prefix is excluded: its `utf16_len` differs from `byte_len`, so
/// a memoized result would carry the wrong `.length`.
#[test]
fn concat_memo_declines_non_ascii_prefixes() {
    let _lock = crate::gc::global_side_table_test_lock();
    crate::string::concat::test_clear_concat_memo();

    let prefix = crate::string::js_string_from_bytes("é_".as_bytes().as_ptr(), 3);
    let a = crate::string::js_string_concat_value(prefix, 1.0);
    let b = crate::string::js_string_concat_value(prefix, 1.0);
    assert_ne!(
        a as usize, b as usize,
        "a non-ASCII prefix must not be memoized"
    );
    unsafe {
        // "é_1" is 4 bytes but 3 UTF-16 units; the memo path would have
        // asserted byte_len == utf16_len.
        assert_eq!((*a).byte_len, 4);
        assert_eq!((*a).utf16_len, 3);
    }
}

// ── #6085-class regression: a header that LIES about being ASCII ──────────
//
// Perry heap-string payloads are not guaranteed valid UTF-8 (WTF-8 lone
// surrogates, `Buffer.toString` of arbitrary bytes, FFI blobs — #6085). The
// header's `utf16_len == byte_len` predicate is sound as a NEGATIVE filter
// (unequal ⟹ definitely not ASCII) but not as a positive one: a payload
// ending in a truncated multi-byte lead byte can coincide on equal lengths
// without being ASCII — `compute_utf16_len_wtf8` charges a truncated lead
// its full nominal unit count while the payload holds fewer bytes than that
// sequence declares. `[0xC3]` (a lone 2-byte lead) and `[0xF0, 0x41]` (a
// truncated 4-byte lead followed by an unrelated byte) both report
// `utf16_len == byte_len` while being non-ASCII — the exact pair
// `string/compare.rs`'s `cached_utf16_len_predicate_would_misclassify_these`
// pins for the same reason. (`[0x80]`, a bare continuation byte, is NOT in
// this class: `compute_utf16_len_wtf8` skips it as "continuation byte in
// lead position" without counting a unit, so it reports `utf16_len == 0 !=
// byte_len == 1` — the negative filter already catches it correctly, no
// scan needed.)
//
// I could not find a TypeScript-reachable path that constructs such a
// payload today: every raw-bytes-to-string channel that could plausibly
// carry attacker/arbitrary bytes — `Buffer.toString` (all seven encodings,
// `buffer/encode.rs`), `TextDecoder.decode` (`text.rs::decode_bytes`), and
// every `bun:ffi` string-returning path (`read_cstring_value`,
// `dlopen.rs`'s `CString`/`cstring` conversions) — validates via
// `str::from_utf8`/`from_utf8_lossy` (or is fed a Rust `&str`, valid by
// construction) before ever calling `js_string_from_bytes`; `#609` closed
// the same construction sites for a related UB hazard and the fix happens
// to guarantee well-formed output too. So these are Rust-level regression
// tests against `js_string_from_bytes` directly (the same technique
// `string/compare.rs`'s own corpus and `tests_guard_page.rs` use) rather
// than a gap test: `js_string_from_bytes` is a `pub extern "C"` entry point
// whose own contract must hold for any bytes, whether or not today's call
// graph happens to always validate first.

/// [`str_bytes_ascii_from_jsvalue`] must not trust the header's equal-lengths
/// coincidence — it must fall back to a real (word-at-a-time, always sound)
/// byte scan whenever the header is this ambiguous.
#[test]
fn ascii_probe_falls_back_to_a_scan_when_the_header_lies() {
    for bytes in [&[0xC3u8][..], &[0xF0u8, 0x41][..]] {
        let hdr = js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
        unsafe {
            assert_eq!(
                (*hdr).utf16_len,
                (*hdr).byte_len,
                "{bytes:?}: header must (wrongly) report equal lengths, \
                 or this test is not exercising the hazard"
            );
        }
        let value = f64::from_bits(crate::value::JSValue::string_ptr(hdr).bits());
        let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let (_ptr, len, ascii) = str_bytes_ascii_from_jsvalue(value, &mut scratch)
            .expect("a real string operand must decode");
        assert_eq!(len, bytes.len() as u32);
        assert!(!ascii, "{bytes:?} is not ASCII");
    }
}

/// The `"prefix" + i` memo probe ([`js_string_concat_value`]'s memoizable
/// gate) must not memoize off a header-lying prefix either: `prefix_u16 ==
/// prefix_blen` is a necessary pre-filter, not the ASCII predicate — the
/// `bytes_all_ascii` scan after it is what actually decides.
#[test]
fn concat_memo_declines_a_prefix_whose_header_lies_about_being_ascii() {
    let _lock = crate::gc::global_side_table_test_lock();
    crate::string::concat::test_clear_concat_memo();
    crate::string::concat::test_reset_memo_governor();

    let malformed: &[u8] = &[0xC3];
    let prefix = js_string_from_bytes(malformed.as_ptr(), malformed.len() as u32);
    unsafe {
        assert_eq!(
            (*prefix).utf16_len,
            (*prefix).byte_len,
            "premise: header must (wrongly) report equal lengths"
        );
    }
    // Same 3-call shape as `concat_memo_returns_one_object_for_equal_results`:
    // the doorkeeper admits a result only on its SECOND sighting, so a
    // 2-call probe cannot distinguish "declined outright" from "memoizable,
    // just not admitted yet" — the second and third calls are the pair that
    // would share identity if this prefix were (wrongly) memoized.
    let _first = crate::string::js_string_concat_value(prefix, 1.0);
    let second = crate::string::js_string_concat_value(prefix, 1.0);
    let third = crate::string::js_string_concat_value(prefix, 1.0);
    assert_ne!(
        second as usize, third as usize,
        "a header-lying malformed prefix must not be memoized"
    );
}

/// The observable divergence the (now-fixed) header-trick bug produced:
/// concatenating a malformed operand with an ordinary ASCII string, on
/// either side, must come out `isWellFormed() === false` — the same answer
/// [`js_string_concat`] (the general, always-scanning path) gives — instead
/// of silently taking the ASCII fast path and reporting well-formed.
#[test]
fn concat_box_reports_not_well_formed_for_a_malformed_operand_either_side() {
    let heap_bytes = |b: &[u8]| {
        let p = js_string_from_bytes(b.as_ptr(), b.len() as u32);
        f64::from_bits(crate::value::JSValue::string_ptr(p).bits())
    };
    let heap_str = |s: &str| heap_bytes(s.as_bytes());

    for malformed in [&[0xC3u8][..], &[0xF0u8, 0x41][..]] {
        for (l, r, order) in [
            (heap_bytes(malformed), heap_str("hello"), "malformed+ascii"),
            (heap_str("hello"), heap_bytes(malformed), "ascii+malformed"),
        ] {
            let result = js_string_concat_box(l, r);
            let jsval = crate::value::JSValue::from_bits(result.to_bits());
            assert!(
                jsval.is_string(),
                "{malformed:?} {order}: both operands are real strings, \
                 concat must not fall through to the dynamic-add arm"
            );
            let ptr = jsval.as_string_ptr();
            assert!(
                !ptr.is_null(),
                "{malformed:?} {order}: empty-string sentinel unexpected here"
            );
            let well_formed = crate::value::js_is_truthy(js_string_is_well_formed(ptr));
            assert_eq!(
                well_formed, 0,
                "{malformed:?} {order}: concat result must report isWellFormed() === false"
            );
        }
    }
}

/// #9391: the memo must stop PROBING when it stops paying.
///
/// `bench_gc_pressure` builds half a million distinct `"item_" + i` strings.
/// Before the governor the memo probed every one of them for six hits, and the
/// probe alone — buffer assembly plus hashing — cost the row 21 ms against
/// 12 ms with the memo compiled out.
///
/// This asserts the governor's DECISION, not a wall-clock number: a timing
/// test here would be noise-sensitive and would not say why it failed.
#[test]
fn concat_memo_governor_disables_itself_when_nothing_hits() {
    crate::string::concat::test_reset_memo_governor();
    assert!(
        crate::string::concat::test_memo_enabled(),
        "governor starts enabled"
    );

    // One full window of candidates, none of which hit.
    let window = crate::string::concat::test_memo_window();
    for _ in 0..window {
        crate::string::concat::test_memo_should_probe();
    }
    assert!(
        !crate::string::concat::test_memo_enabled(),
        "a window with no hits must turn the probe off"
    );
}

/// The other half: a workload that DOES hit keeps the memo on, so the governor
/// cannot silently disable the case the memo exists for
/// (`bench_object_property`, which hits 211,960 times out of 212,000).
#[test]
fn concat_memo_governor_stays_on_when_hits_are_frequent() {
    crate::string::concat::test_reset_memo_governor();
    let window = crate::string::concat::test_memo_window();
    for _ in 0..window {
        crate::string::concat::test_memo_should_probe();
        crate::string::concat::test_memo_note_hit();
    }
    assert!(
        crate::string::concat::test_memo_enabled(),
        "a window that hits every time must keep the probe on"
    );
}

/// And it recovers: a backoff always expires into a probation window, so a
/// program whose first phase misses and whose second phase hits is picked up
/// rather than left permanently disabled.
#[test]
fn concat_memo_governor_recovers_after_backoff() {
    crate::string::concat::test_reset_memo_governor();
    let window = crate::string::concat::test_memo_window();
    for _ in 0..window {
        crate::string::concat::test_memo_should_probe();
    }
    assert!(!crate::string::concat::test_memo_enabled());

    // Serving the backoff out must eventually re-enable. The exact number of
    // windows is a tuning detail; that it terminates is the contract.
    let mut windows = 0;
    while !crate::string::concat::test_memo_enabled() && windows < 8 {
        for _ in 0..window {
            crate::string::concat::test_memo_should_probe();
        }
        windows += 1;
    }
    assert!(
        crate::string::concat::test_memo_enabled(),
        "backoff must expire into a probation window, got stuck for {windows} windows"
    );
}

/// #9409: `split("")` cuts at UTF-16 CODE UNIT boundaries, so an astral
/// character yields TWO parts — a high and a low surrogate, each stored as
/// WTF-8 and flagged, exactly as `charAt` already returns them.
mod split_empty_delimiter_code_units {
    use super::*;

    fn parts(source: &str, limit: i32) -> Vec<Vec<u8>> {
        let scope = crate::gc::RuntimeHandleScope::new();
        let s = scope.root_string_ptr(js_string_from_bytes(source.as_ptr(), source.len() as u32));
        let empty = scope.root_string_ptr(js_string_from_bytes(b"".as_ptr(), 0));
        let arr = s.with_const_ptr::<StringHeader, _>(|s| {
            empty.with_const_ptr::<StringHeader, _>(|e| {
                crate::string::js_string_split_n(s, e, limit)
            })
        });
        // `split` stores NaN-boxed string pointers with STRING_TAG; the mask is
        // how the existing split tests read one back.
        const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
        unsafe {
            (0..crate::array::js_array_length(arr) as usize)
                .map(|i| {
                    let part = (crate::array::js_array_get_f64(arr, i as u32).to_bits()
                        & POINTER_MASK) as *const StringHeader;
                    std::slice::from_raw_parts(
                        crate::string::string_data(part),
                        (*part).byte_len as usize,
                    )
                    .to_vec()
                })
                .collect()
        }
    }

    fn flags_of(source: &str, index: usize) -> u32 {
        let scope = crate::gc::RuntimeHandleScope::new();
        let s = scope.root_string_ptr(js_string_from_bytes(source.as_ptr(), source.len() as u32));
        let empty = scope.root_string_ptr(js_string_from_bytes(b"".as_ptr(), 0));
        let arr = s.with_const_ptr::<StringHeader, _>(|s| {
            empty.with_const_ptr::<StringHeader, _>(|e| crate::string::js_string_split_n(s, e, -1))
        });
        const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
        unsafe {
            let part = (crate::array::js_array_get_f64(arr, index as u32).to_bits() & POINTER_MASK)
                as *const StringHeader;
            (*part).flags as u32
        }
    }

    #[test]
    fn an_astral_character_splits_into_its_two_surrogate_halves() {
        assert_eq!(
            parts("😀", -1),
            [vec![0xED, 0xA0, 0xBD], vec![0xED, 0xB8, 0x80]]
        );
        assert_eq!(
            parts("a😀b", -1),
            [
                b"a".to_vec(),
                vec![0xED, 0xA0, 0xBD],
                vec![0xED, 0xB8, 0x80],
                b"b".to_vec()
            ]
        );
    }

    /// Each half must carry `HAS_LONE_SURROGATES`, or `isWellFormed()` and
    /// `JSON.stringify` would treat a broken half as valid text.
    #[test]
    fn each_half_is_flagged_as_a_lone_surrogate() {
        assert_ne!(flags_of("😀", 0) & STRING_FLAG_HAS_LONE_SURROGATES, 0);
        assert_ne!(flags_of("😀", 1) & STRING_FLAG_HAS_LONE_SURROGATES, 0);
        // A BMP part is untouched by the change and stays unflagged.
        assert_eq!(flags_of("é", 0) & STRING_FLAG_HAS_LONE_SURROGATES, 0);
    }

    /// `limit` counts code units, so it can stop between the halves of one
    /// character — `"😀".split("", 1)` is a one-element array holding the lone
    /// high surrogate.
    #[test]
    fn limit_counts_code_units_and_may_cut_a_pair() {
        assert_eq!(parts("😀", 1), [vec![0xED, 0xA0, 0xBD]]);
        assert_eq!(
            parts("😀", 2),
            [vec![0xED, 0xA0, 0xBD], vec![0xED, 0xB8, 0x80]]
        );
        assert_eq!(parts("a😀b", 2), [b"a".to_vec(), vec![0xED, 0xA0, 0xBD]]);
        assert_eq!(parts("😀", 0).len(), 0);
    }

    /// BMP text, lone surrogates already in the payload, and the empty string
    /// keep their pre-#9409 answers: the change is confined to 4-byte
    /// sequences.
    #[test]
    fn non_astral_payloads_are_unchanged() {
        assert_eq!(
            parts("abc", -1),
            [b"a".to_vec(), b"b".to_vec(), b"c".to_vec()]
        );
        assert_eq!(
            parts("é漢", -1),
            ["é".as_bytes().to_vec(), "漢".as_bytes().to_vec()]
        );
        assert_eq!(parts("", -1).len(), 0);
    }

    fn scalar_part(source: &str, index: i32) -> Vec<u8> {
        const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
        let scope = crate::gc::RuntimeHandleScope::new();
        let s = scope.root_string_ptr(js_string_from_bytes(source.as_ptr(), source.len() as u32));
        let empty = scope.root_string_ptr(js_string_from_bytes(b"".as_ptr(), 0));
        let value = s.with_const_ptr::<StringHeader, _>(|s| {
            empty.with_const_ptr::<StringHeader, _>(|e| {
                crate::string::split::js_string_split_part_value(s, e, index)
            })
        });
        let part = (value.to_bits() & POINTER_MASK) as *const StringHeader;
        unsafe {
            std::slice::from_raw_parts(crate::string::string_data(part), (*part).byte_len as usize)
                .to_vec()
        }
    }

    fn scalar_part_len(source: &str, index: i32) -> f64 {
        let scope = crate::gc::RuntimeHandleScope::new();
        let s = scope.root_string_ptr(js_string_from_bytes(source.as_ptr(), source.len() as u32));
        let empty = scope.root_string_ptr(js_string_from_bytes(b"".as_ptr(), 0));
        s.with_const_ptr::<StringHeader, _>(|s| {
            empty.with_const_ptr::<StringHeader, _>(|e| {
                crate::string::split::js_string_split_part_utf16_length(s, e, index)
            })
        })
    }

    /// The two scalar-replacement fast paths answer `split("")[k]` and
    /// `split("")[k].length` WITHOUT building the array, so they need the same
    /// code-unit indexing or a scalar-replaced read would disagree with the
    /// array form of the identical expression.
    #[test]
    fn the_scalar_fast_paths_index_the_same_code_units() {
        assert_eq!(scalar_part("a\u{1F600}b", 0), b"a".to_vec());
        assert_eq!(scalar_part("a\u{1F600}b", 1), vec![0xED, 0xA0, 0xBD]);
        assert_eq!(scalar_part("a\u{1F600}b", 2), vec![0xED, 0xB8, 0x80]);
        assert_eq!(scalar_part("a\u{1F600}b", 3), b"b".to_vec());
        for index in 0..4 {
            assert_eq!(scalar_part_len("a\u{1F600}b", index), 1.0, "index {index}");
            assert_eq!(
                scalar_part("a\u{1F600}b", index),
                parts("a\u{1F600}b", -1)[index as usize],
                "index {index} must match the array form"
            );
        }
        assert_eq!(scalar_part_len("a\u{1F600}b", 4), 0.0);
    }

    /// A malformed payload (a `Buffer`/FFI slice cut mid-sequence) reports 0
    /// UTF-16 units for its stray lead byte. It still has to come back as its
    /// own part, or split/join would silently drop bytes — the #6085 guarantee.
    #[test]
    fn a_malformed_lead_byte_is_still_its_own_part() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let bytes = [0x80u8, b'|', 0xF0];
        let s = scope.root_string_ptr(js_string_from_wtf8_bytes(
            bytes.as_ptr(),
            bytes.len() as u32,
        ));
        let empty = scope.root_string_ptr(js_string_from_bytes(b"".as_ptr(), 0));
        let arr = s.with_const_ptr::<StringHeader, _>(|s| {
            empty.with_const_ptr::<StringHeader, _>(|e| crate::string::js_string_split_n(s, e, -1))
        });
        assert_eq!(crate::array::js_array_length(arr), 3);
    }
}

/// The canonical one-ASCII-character string table (`string::format`).
#[cfg(test)]
mod canonical_char_cache {
    use super::*;

    /// A one-ASCII-character string has exactly 128 possible contents, so
    /// `js_string_char_at` (and everything that funnels through it: `s[i]`,
    /// `charAt`, `[...s]`, the String-wrapper index installer) hands back the
    /// canonical per-thread header instead of minting one per read.
    ///
    /// The identity assertion is the whole point — it is what makes the
    /// allocation disappear — and it fails the moment the canonical table is
    /// bypassed. The `refcount == 0` assertion is the safety half: a shared
    /// header must never be eligible for the in-place append optimisation.
    #[test]
    fn ascii_char_at_returns_one_canonical_shared_header_per_byte() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let s = scope.root_string_ptr(js_string_from_bytes(b"abca".as_ptr(), 4));
        let (a0, b1, a3) = s.with_const_ptr::<StringHeader, _>(|s| {
            (
                js_string_char_at(s, 0),
                js_string_char_at(s, 1),
                js_string_char_at(s, 3),
            )
        });
        assert_eq!(a0, a3, "the same character must reuse the canonical header");
        assert_ne!(a0, b1, "different characters are different headers");
        unsafe {
            assert_eq!((*a0).byte_len, 1);
            assert_eq!((*a0).utf16_len, 1);
            let data = (a0 as *const u8).add(std::mem::size_of::<StringHeader>());
            assert_eq!(*data, b'a');
            assert_eq!(
                (*a0).refcount,
                0,
                "a shared header must be ineligible for the in-place append path"
            );
        }
        // A second string with the same character resolves to the same header:
        // the table is keyed by content, not by source string.
        let other = scope.root_string_ptr(js_string_from_bytes(b"za".as_ptr(), 2));
        let a_again = other.with_const_ptr::<StringHeader, _>(|o| js_string_char_at(o, 1));
        assert_eq!(a0, a_again);
    }

    /// Non-ASCII keeps the minting path (the canonical table is ASCII-only),
    /// and the value is still correct — the fast path must not answer for
    /// characters it does not represent.
    #[test]
    fn non_ascii_char_at_is_unaffected_by_the_canonical_table() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let s = scope.root_string_ptr(js_string_from_bytes("aé".as_ptr(), 3));
        let (c0, c1) = s.with_const_ptr::<StringHeader, _>(|s| {
            (js_string_char_at(s, 0), js_string_char_at(s, 1))
        });
        unsafe {
            assert_eq!((*c0).byte_len, 1);
            assert_eq!((*c1).byte_len, 2, "é is two UTF-8 bytes");
        }
    }
}

/// The canonical one-ASCII-character string table (`string::format`).
#[cfg(test)]
/// `header_str_checked` answers exactly like `from_utf8(..).ok()` — a pure
/// ASCII key without the scan, a non-ASCII scalar key by validation, and a
/// WTF-8 payload (lone surrogate) as `None`.
#[test]
fn header_str_checked_matches_from_utf8_on_every_payload_class() {
    let scope = crate::gc::RuntimeHandleScope::new();
    let ascii = scope.root_string_ptr(js_string_from_bytes(b"userName".as_ptr(), 8));
    let cjk = "名前";
    let scalar = scope.root_string_ptr(js_string_from_bytes(cjk.as_ptr(), cjk.len() as u32));
    let lone = [0xEDu8, 0xA0, 0x80, b'x'];
    let wtf8 = scope.root_string_ptr(js_string_from_wtf8_bytes(lone.as_ptr(), lone.len() as u32));
    let empty = scope.root_string_ptr(js_string_from_bytes(b"".as_ptr(), 0));
    for (root, expect) in [
        (&ascii, Some("userName")),
        (&scalar, Some(cjk)),
        (&wtf8, None),
        (&empty, Some("")),
    ] {
        let got = root.with_const_ptr::<StringHeader, _>(|s| unsafe { header_str_checked(s) });
        assert_eq!(got, expect);
        let via_std = root.with_const_ptr::<StringHeader, _>(|s| {
            std::str::from_utf8(string_as_bytes_for_test(s))
                .ok()
                .map(|s| s.to_string())
        });
        assert_eq!(got.map(|s| s.to_string()), via_std);
    }
}

fn string_as_bytes_for_test<'a>(s: *const StringHeader) -> &'a [u8] {
    unsafe { slice::from_raw_parts(string_data(s), (*s).byte_len as usize) }
}

/// ASCII fast path (#10090): `case_convert` must produce byte-identical
/// results to the pre-fast-path scalar decode loop for pure-ASCII input,
/// including empty strings, single characters, and input already in the
/// target case. `utf16_len` must equal `byte_len` and `flags` must be 0 —
/// an all-ASCII payload can never carry `STRING_FLAG_HAS_LONE_SURROGATES`.
#[test]
fn ascii_fast_path_basic_case_conversion() {
    for input in [
        "",
        "a",
        "A",
        "aBcD1234EfGh",
        "already lower",
        "ALREADY UPPER",
    ] {
        let s = js_string_from_bytes(input.as_ptr(), input.len() as u32);
        let lower = js_string_to_lower_case(s);
        let upper = js_string_to_upper_case(s);
        assert_eq!(string_as_str(lower), input.to_ascii_lowercase());
        assert_eq!(string_as_str(upper), input.to_ascii_uppercase());
        for out in [lower, upper] {
            unsafe {
                assert_eq!((*out).utf16_len, (*out).byte_len);
                assert_eq!((*out).flags, STRING_FLAG_WTF8_VALIDATED);
            }
        }
    }
}

/// A lone surrogate after an ASCII prefix must still take the scalar path:
/// `bytes.is_ascii()` is false (the WTF-8 encoding of a lone surrogate uses
/// bytes >= 0x80), so the ASCII fast path is not taken, the surrogate bytes
/// round-trip verbatim, and `STRING_FLAG_HAS_LONE_SURROGATES` survives.
#[test]
fn ascii_prefix_with_trailing_lone_surrogate_preserves_flag_and_bytes() {
    // "ABC" + WTF-8 lone high surrogate U+D800 (ED A0 80).
    let bytes = [b'A', b'B', b'C', 0xED, 0xA0, 0x80];
    let s = js_string_from_wtf8_bytes(bytes.as_ptr(), bytes.len() as u32);
    assert_ne!(unsafe { (*s).flags } & STRING_FLAG_HAS_LONE_SURROGATES, 0);
    assert!(!string_as_bytes_for_test(s).is_ascii());

    for (out, expect_ascii) in [
        (js_string_to_lower_case(s), [b'a', b'b', b'c']),
        (js_string_to_upper_case(s), [b'A', b'B', b'C']),
    ] {
        let out_bytes = string_as_bytes_for_test(out);
        assert_eq!(&out_bytes[..3], &expect_ascii);
        assert_eq!(&out_bytes[3..], &[0xED, 0xA0, 0x80]);
        assert_eq!(
            unsafe { (*out).flags } & STRING_FLAG_HAS_LONE_SURROGATES,
            STRING_FLAG_HAS_LONE_SURROGATES,
            "the lone surrogate must keep the result flagged"
        );
    }
}

/// Reusing formatted digits across the inline capacity miss must keep the
/// heap builder's bytes, UTF-16 length and surrogate/validation metadata.
#[test]
fn boxed_number_concat_matches_heap_builder_at_inline_boundary() {
    let prefixes: &[&[u8]] = &[
        b"",
        b"x",
        b"xy",
        b"xyz",
        b"wxyz",
        b"abcde",
        b"long-prefix-",
        "é".as_bytes(),
        "€".as_bytes(),
        &[0xED, 0xA0, 0xBD],
        &[0xC3],
    ];
    let values = [
        -0.0,
        0.0,
        1.0,
        999.0,
        9999.0,
        10000.0,
        999999999.0,
        1000000000.0,
        -1.0,
        0.5,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ];
    for &bytes in prefixes {
        for value in values {
            let scope = crate::gc::RuntimeHandleScope::new();
            let prefix = js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
            let root = scope.root_string_ptr(prefix);
            let expected = js_string_concat_value(root.get_raw_const_ptr(), value);
            let expected_bytes = unsafe {
                std::slice::from_raw_parts(string_data(expected), (*expected).byte_len as usize)
            }
            .to_vec();
            let expected_units = unsafe { (*expected).utf16_len };
            let expected_flags = unsafe { (*expected).flags };
            let actual = super::concat::js_string_concat_value_box(root.get_raw_const_ptr(), value);
            let inline = crate::value::JSValue::from_bits(actual.to_bits()).is_short_string();
            let actual = crate::value::js_jsvalue_to_string(actual);
            let actual_bytes = unsafe {
                std::slice::from_raw_parts(string_data(actual), (*actual).byte_len as usize)
            };
            assert_eq!(
                actual_bytes, expected_bytes,
                "prefix {bytes:?}, value {value}"
            );
            assert_eq!(unsafe { (*actual).utf16_len }, expected_units);
            // Converting an inline result to heap text can return a numeric
            // property atom. Those representation flags belong to conversion;
            // only a result built on the heap must retain the builder flags.
            if !inline {
                assert_eq!(unsafe { (*actual).flags }, expected_flags);
            }
        }
    }
}
