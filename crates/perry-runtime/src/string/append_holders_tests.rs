//! `js_string_append` grows only a refcount-1 string in place. A holder never
//! sees one: the compiled read of the append target that hands the string on
//! marks it held (codegen `demote_extracted_string_binding`), so the runtime
//! stores mark nothing.

use super::{
    StringHeader, js_string_append, js_string_append_short, js_string_from_bytes, string_data,
};

/// The growth arm's result: a fresh refcount-1 accumulator with spare capacity.
fn accumulator() -> *mut StringHeader {
    let a = js_string_from_bytes(b"a".as_ptr(), 1);
    let b = js_string_from_bytes(b"b".as_ptr(), 1);
    let acc = js_string_append(a, b);
    assert_eq!(
        unsafe { (*acc).refcount },
        1,
        "growth arm yields a sole owner"
    );
    assert!(unsafe { (*acc).capacity } > 8, "room to append in place");
    acc
}

fn text(s: *const StringHeader) -> Vec<u8> {
    unsafe { std::slice::from_raw_parts(string_data(s), (*s).byte_len as usize).to_vec() }
}

fn grow(acc: *mut StringHeader) -> *mut StringHeader {
    js_string_append(acc, js_string_from_bytes(b"cd".as_ptr(), 2))
}

#[test]
fn a_sole_owner_still_grows_in_place() {
    let acc = accumulator();
    let grown = grow(acc);
    assert_eq!(grown, acc, "no other holder: the fast append is kept");
    assert_eq!(text(grown), b"abcd");
}

/// `js_string_append_short` answers as the append with a flat header does:
/// every length, a full buffer, a held string, text that is not ASCII.
#[test]
fn a_short_word_appends_as_its_flat_string_does() {
    for piece in ["", "x", "cd", "efg", "hijk", "lmnop", "é", "a€b"] {
        let short = crate::value::JSValue::try_short_string(piece.as_bytes())
            .unwrap()
            .bits();
        let (mut fast, mut flat) = (accumulator(), accumulator());
        let mut expected = b"ab".to_vec();
        for round in 0..100 {
            let held = round % 7 == 3;
            if held {
                unsafe { (*fast).refcount = 0 };
            }
            let before = (fast, text(fast));
            fast = js_string_append_short(fast, short);
            flat = js_string_append(
                flat,
                js_string_from_bytes(piece.as_ptr(), piece.len() as u32),
            );
            expected.extend_from_slice(piece.as_bytes());
            assert_eq!(text(fast), expected, "{piece:?} round {round}");
            if held {
                assert_eq!(text(before.0), before.1, "a held string keeps its text");
            }
            let header = |s: *mut StringHeader| unsafe { ((*s).utf16_len, (*s).flags) };
            assert_eq!(header(fast), header(flat), "{piece:?} round {round}");
        }
    }
}
