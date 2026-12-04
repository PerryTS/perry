//! `js_string_from_utf8_if_valid`: the decode fast path must build the same
//! header as `js_string_from_bytes`, refuse ill-formed input, and enforce
//! the length limit before allocating.

use super::*;

unsafe fn header_of(s: *mut StringHeader) -> (u32, u32, u32, Vec<u8>) {
    let len = (*s).byte_len as usize;
    let data = string_data(s);
    (
        (*s).utf16_len,
        (*s).byte_len,
        (*s).flags,
        std::slice::from_raw_parts(data, len).to_vec(),
    )
}

#[test]
fn well_formed_input_matches_js_string_from_bytes() {
    crate::gc::gc_suppress();
    let mut cases: Vec<Vec<u8>> = vec![
        Vec::new(),
        b"plain ascii".to_vec(),
        "Gipfelgl\u{fc}ck \u{20ac} \u{1F600} \u{4e2d}\u{6587}"
            .as_bytes()
            .to_vec(),
    ];
    // Longer than one SIMD chunk, with multi-byte characters across chunk edges.
    let mut long = String::new();
    for i in 0..200 {
        long.push_str(if i % 7 == 0 {
            "\u{e9}"
        } else if i % 11 == 0 {
            "\u{1F680}"
        } else {
            "ab"
        });
    }
    cases.push(long.into_bytes());
    for bytes in cases {
        let fast = js_string_from_utf8_if_valid(&bytes, usize::MAX)
            .expect("well-formed")
            .expect("under the limit");
        let generic = js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
        unsafe { assert_eq!(header_of(fast), header_of(generic)) };
    }
    crate::gc::gc_unsuppress();
}

#[test]
fn ill_formed_input_is_left_to_the_lossy_decoder() {
    let bad: [&[u8]; 6] = [
        b"\xff",
        b"abc\xc3",
        b"\xe0\x80\x80",
        b"\xed\xa0\x80",
        b"\xf4\x90\x80\x80",
        b"0123456789012345678901234567890123456789012345678901234567890123\x80",
    ];
    for bytes in bad {
        assert!(
            js_string_from_utf8_if_valid(bytes, usize::MAX).is_none(),
            "{bytes:?}"
        );
    }
}

#[test]
fn the_limit_counts_utf16_units() {
    // Three characters: two BMP (2 + 3 UTF-8 bytes) and one astral (4 bytes,
    // 2 units) = 4 UTF-16 units from 9 bytes.
    let text = "\u{e9}\u{20ac}\u{1F600}".as_bytes();
    assert!(matches!(
        js_string_from_utf8_if_valid(text, 3),
        Some(Err(()))
    ));
    crate::gc::gc_suppress();
    let s = js_string_from_utf8_if_valid(text, 4).unwrap().unwrap();
    unsafe { assert_eq!((*s).utf16_len, 4) };
    crate::gc::gc_unsuppress();
}
