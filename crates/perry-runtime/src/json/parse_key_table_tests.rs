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
