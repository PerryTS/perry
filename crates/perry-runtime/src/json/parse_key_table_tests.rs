//! The JSON.parse hot-key table (`PARSE_KEY_RING`): identity, collisions,
//! and its tie to the owning `PARSE_KEY_CACHE`.

use super::*;

unsafe fn key_bytes_of(ptr: *const StringHeader) -> Vec<u8> {
    let len = (*ptr).byte_len as usize;
    let data = crate::string::string_data(ptr);
    std::slice::from_raw_parts(data, len).to_vec()
}

fn reset() {
    parse_scalar::clear_key_cache();
}

#[test]
fn identity_is_stable_when_keys_outnumber_one_probe_window() {
    crate::gc::gc_suppress();
    reset();
    // 27 keys visited in a fixed order, as in one product record.
    let keys: Vec<String> = (0..27).map(|i| format!("field_{i}")).collect();
    let first: Vec<_> = keys
        .iter()
        .map(|k| cached_parse_key_ptr(k.as_bytes()))
        .collect();
    for _round in 0..5 {
        for (k, &p) in keys.iter().zip(first.iter()) {
            assert_eq!(cached_parse_key_ptr(k.as_bytes()), p, "identity of {k}");
            let owned = PARSE_KEY_CACHE.with(|c| c.borrow().get(k.as_bytes()).copied());
            assert_eq!(owned, Some(p), "the table holds only cache-owned pointers");
        }
    }
    reset();
    crate::gc::gc_unsuppress();
}

#[test]
fn set_collisions_never_return_the_wrong_key() {
    crate::gc::gc_suppress();
    reset();
    // Same length and the same first and last eight bytes: one set.
    let a = b"prefix00Xsuffix00".to_vec();
    let b = b"prefix00Ysuffix00".to_vec();
    let c = b"prefix00Zsuffix00".to_vec();
    assert_eq!(parse_key_slot(&a), parse_key_slot(&b));
    assert_eq!(parse_key_slot(&a), parse_key_slot(&c));
    let pa = cached_parse_key_ptr(&a);
    let pb = cached_parse_key_ptr(&b);
    let pc = cached_parse_key_ptr(&c);
    assert!(pa != pb && pb != pc && pa != pc);
    for _ in 0..4 {
        for (k, p) in [(&a, pa), (&b, pb), (&c, pc)] {
            let got = cached_parse_key_ptr(k);
            assert_eq!(got, p);
            unsafe { assert_eq!(&key_bytes_of(got), k) };
        }
    }
    let shorts: [&[u8]; 6] = [b"", b"a", b"ab", b"abc", b"abcd", b"abcdefg"];
    let ptrs: Vec<_> = shorts.iter().map(|k| cached_parse_key_ptr(k)).collect();
    for (k, &p) in shorts.iter().zip(ptrs.iter()) {
        unsafe { assert_eq!(&key_bytes_of(p)[..], *k) };
        assert_eq!(cached_parse_key_ptr(k), p);
    }
    reset();
    crate::gc::gc_unsuppress();
}

#[test]
fn clearing_the_cache_clears_the_table() {
    crate::gc::gc_suppress();
    reset();
    let _ = cached_parse_key_ptr(b"alpha");
    assert_eq!(test_parse_key_ring_snapshot().len(), 1);
    reset();
    assert!(test_parse_key_ring_snapshot().is_empty());
    crate::gc::gc_unsuppress();
}

#[test]
fn a_record_s_keys_fit_their_sets() {
    let record = [
        "id",
        "kind",
        "path",
        "slug",
        "brand",
        "image",
        "alt",
        "url",
        "width",
        "height",
        "title",
        "badges",
        "priceTo",
        "currency",
        "available",
        "basePrice",
        "per",
        "unit",
        "amount",
        "content",
        "compareAt",
        "lowest30d",
        "priceFrom",
        "variantIds",
        "taxInclusive",
        "variantCount",
        "hasSellingPlans",
    ];
    let mut sets: Vec<usize> = record
        .iter()
        .map(|k| parse_key_slot(k.as_bytes()))
        .collect();
    sets.sort_unstable();
    for w in sets.windows(3) {
        assert!(
            !(w[0] == w[1] && w[1] == w[2]),
            "three keys share set {}",
            w[0]
        );
    }
}

fn shape_entries() -> usize {
    PARSE_SHAPE_CACHE.with(|cache| cache.borrow().len())
}

#[test]
fn long_keys_enter_neither_parse_cache_and_short_ones_after_them_do() {
    crate::gc::gc_suppress();
    reset();
    PARSE_SHAPE_CACHE.with(|cache| cache.borrow_mut().clear());
    let limit = crate::object::CACHED_KEY_MAX_BYTES as usize;
    let long = vec![b'n'; limit + 1];
    let first = cached_parse_key_ptr(&long);
    let second = cached_parse_key_ptr(&long);
    assert_ne!(first, second, "nothing keeps a long key");
    unsafe {
        assert_eq!(key_bytes_of(first), long);
        assert_eq!(key_bytes_of(second), long);
    }
    assert!(PARSE_KEY_CACHE.with(|c| c.borrow().is_empty()));
    assert!(test_parse_key_ring_snapshot().is_empty());
    for (key, bytes) in [(&long[..limit], limit), (&b"short"[..], 5)] {
        let ptr = cached_parse_key_ptr(key);
        assert_eq!(cached_parse_key_ptr(key), ptr, "a key of {bytes} bytes");
        unsafe { assert_eq!(key_bytes_of(ptr), key) };
        unsafe { parse_shape_keys_array(&[ptr]) };
    }
    assert_eq!(PARSE_KEY_CACHE.with(|c| c.borrow().len()), 2);
    assert_eq!(shape_entries(), 2);
    let short = cached_parse_key_ptr(b"short");
    unsafe { parse_shape_keys_array(&[short, first]) };
    assert_eq!(shape_entries(), 2, "one long key keeps a shape out");
    let mut packed = long.clone();
    packed.extend_from_slice(b"\0typed\0");
    let permanent = crate::arena::longlived_in_use_bytes();
    let hint =
        unsafe { parse_api::build_shape_hint(packed.as_ptr(), packed.len() as u32, 2) }.unwrap();
    unsafe { assert_eq!(key_bytes_of(hint.expected_keys[0]), long) };
    assert_eq!(hint.expected_keys[1], cached_parse_key_ptr(b"typed"));
    assert!(PARSE_KEY_CACHE.with(|c| !c.borrow().contains_key(&long[..])));
    let kept = crate::arena::longlived_in_use_bytes() - permanent;
    assert!(kept < limit, "a typed parse keeps {kept} permanent bytes");
    PARSE_SHAPE_CACHE.with(|cache| cache.borrow_mut().clear());
    reset();
    crate::gc::gc_unsuppress();
}

/// The parser finds a repeated key by its address, which a long key has anew
/// each time. Beyond eight fields the keys are in a vector instead.
#[test]
fn a_repeated_long_key_replaces_its_value() {
    let long = "n".repeat(crate::object::CACHED_KEY_MAX_BYTES as usize + 1);
    for between in [1usize, 12] {
        let short: Vec<String> = (0..between).map(|i| format!("\"s{i}\":{i}")).collect();
        let short = short.join(",");
        let source = format!("{{\"{long}\":1,{short},\"{long}\":2}}");
        let expected = format!("{{\"{long}\":2,{short}}}");
        crate::gc::gc_suppress();
        unsafe {
            let text = js_string_from_bytes(source.as_ptr(), source.len() as u32);
            let value = js_json_parse_result(text).unwrap();
            let output = js_json_stringify(f64::from_bits(value.bits()), 0);
            assert_eq!(key_bytes_of(output), expected.as_bytes());
        }
        crate::gc::gc_unsuppress();
    }
}
