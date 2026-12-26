//! Position-taking searches: linear scans, and agreement with a UTF-16 model.

use super::*;

fn work_of(run: impl FnOnce()) -> usize {
    WORK.with(|work| work.set(0));
    run();
    WORK.with(|work| work.get())
}

fn encode(units: &[u16]) -> Vec<u8> {
    let mut out = Vec::new();
    for unit in char::decode_utf16(units.iter().copied()) {
        match unit {
            Ok(c) => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
            Err(e) => {
                char_ops::push_code_unit_wtf8(&mut out, e.unpaired_surrogate());
            }
        }
    }
    out
}

#[test]
fn scanning_a_non_ascii_document_is_linear() {
    for head in ["# Caf\u{e9}\n", "# \u{6f22}\u{1F600}\n"] {
        let text = format!(
            "{head}{}",
            "- [x] an ordinary ascii line here\n".repeat(2000)
        );
        let lines = 2001;
        let limit = 4 * text.len();
        let scope = crate::gc::RuntimeHandleScope::new();
        let doc = scope.root_string_ptr(js_string_from_str(&text));
        let newline = scope.root_string_ptr(js_string_from_str("\n"));
        let item = scope.root_string_ptr(js_string_from_str("- [x]"));
        let here = scope.root_string_ptr(js_string_from_str("here"));
        doc.with_const_ptr(|doc| {
            newline.with_const_ptr(|newline| {
                item.with_const_ptr(|item| {
                    here.with_const_ptr(|here| {
                        let forward = work_of(|| {
                            let (mut p, mut seen) = (0, 0);
                            loop {
                                let q = js_string_index_of_from(doc, newline, p);
                                if q < 0 {
                                    break;
                                }
                                let done = js_string_starts_with_at(doc, item, p);
                                assert_eq!(done, i32::from(seen > 0));
                                assert_eq!(js_string_ends_with_at(doc, here, q), done);
                                p = q + 1;
                                seen += 1;
                            }
                            assert_eq!(seen, lines);
                        });
                        assert!(forward <= limit, "forward scan: {forward} > {limit}");
                        let backward = work_of(|| {
                            let mut p = unsafe { (*doc).utf16_len } as f64;
                            let mut seen = 0;
                            loop {
                                let q = js_string_last_index_of_from(doc, newline, p, 1);
                                if q < 0 {
                                    break;
                                }
                                seen += 1;
                                if q == 0 {
                                    break;
                                }
                                p = f64::from(q - 1);
                            }
                            assert_eq!(seen, lines);
                        });
                        assert!(backward <= limit, "backward scan: {backward} > {limit}");
                    })
                })
            })
        });
    }
}

/// The byte offset `startsWith`/`endsWith` compare at: past both halves when
/// `idx` is the low half of a pair.
fn walked_offset(bytes: &[u8], idx: usize) -> usize {
    let (mut byte, mut units) = (0, 0);
    while byte < bytes.len() && units < idx {
        let (width, count, _) = wtf8_step(bytes, byte);
        byte = (byte + width).min(bytes.len());
        units += count;
    }
    byte
}

#[test]
fn every_position_and_needle_matches_the_model() {
    const A: u16 = b'a' as u16;
    // `x` is absent from every haystack.
    let alphabet = [A, 0xe9, 0x6f22, 0xd83d, 0xde00, 0xd800, 0xdc00, b'x' as u16];
    let well_formed: [&[u16]; 4] = [&[A], &[0xe9], &[0x6f22], &[0xd83d, 0xde00]];
    let lone: [&[u16]; 6] = [
        &[A],
        &[0xe9],
        &[0x6f22],
        &[0xd83d, 0xde00],
        &[0xd800],
        &[0xdc00],
    ];
    let mut seed = 0x9e37_79b9u32;
    let mut haystack = |pieces: &[&[u16]], count: usize| {
        let mut units = Vec::new();
        for _ in 0..count {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            units.extend_from_slice(pieces[seed as usize % pieces.len()]);
        }
        units
    };
    let haystacks = [
        haystack(&well_formed, 90),
        haystack(&lone, 90),
        haystack(&well_formed, 12),
        haystack(&[&[0xd83d, 0xde00]], 40),
    ];
    let mut needles: Vec<Vec<u16>> = vec![Vec::new()];
    for a in alphabet {
        needles.push(vec![a]);
        needles.extend(alphabet.map(|b| vec![a, b]));
    }
    needles.push(haystacks[0][40..52].to_vec());
    needles.push(haystacks[0][haystacks[0].len() - 5..].to_vec());

    for units in &haystacks {
        let bytes = encode(units);
        let len = units.len() as i32;
        let scope = crate::gc::RuntimeHandleScope::new();
        let hay = scope.root_string_ptr(js_string_from_wtf8_bytes(
            bytes.as_ptr(),
            bytes.len() as u32,
        ));
        for needle in &needles {
            let needle_bytes = encode(needle);
            let scope = crate::gc::RuntimeHandleScope::new();
            let n = scope.root_string_ptr(js_string_from_wtf8_bytes(
                needle_bytes.as_ptr(),
                needle_bytes.len() as u32,
            ));
            let matches = |i: usize| units[i..].starts_with(needle);
            for pos in -1..=len + 1 {
                let at = pos.clamp(0, len) as usize;
                let first = (at..=units.len()).find(|&i| matches(i));
                let last = (0..=at).rev().find(|&i| matches(i));
                let offset = walked_offset(&bytes, at);
                let starts = bytes[offset..].starts_with(&needle_bytes);
                let ends = bytes[..offset].ends_with(&needle_bytes);
                let got = hay.with_const_ptr(|hay| {
                    n.with_const_ptr(|n| {
                        (
                            js_string_index_of_from(hay, n, pos),
                            js_string_last_index_of_from(hay, n, f64::from(pos), 1),
                            js_string_starts_with_at(hay, n, pos) != 0,
                            js_string_ends_with_at(hay, n, pos) != 0,
                        )
                    })
                });
                let expected = (
                    first.map_or(-1, |i| i as i32),
                    last.map_or(-1, |i| i as i32),
                    starts,
                    ends,
                );
                assert_eq!(got, expected, "{units:04x?} {needle:04x?} at {pos}");
            }
        }
    }
}

#[test]
fn positions_follow_an_in_place_append() {
    let text = "\u{6f22}".repeat(100);
    let (s, data) = string_storage_alloc(text.len() as u32 + 8);
    unsafe {
        std::ptr::copy_nonoverlapping(text.as_ptr(), data, text.len());
        init_string_header(s, 100, text.len() as u32, text.len() as u32 + 8, 1, 0);
    }
    let needle = js_string_from_str("z");
    assert_eq!(js_string_index_of_from(s, needle, 50), -1);
    unsafe {
        std::ptr::copy_nonoverlapping("\u{1F600}z".as_ptr(), data.add(text.len()), 5);
        (*s).byte_len += 5;
        (*s).utf16_len += 3;
    }
    assert_eq!(js_string_index_of_from(s, needle, 101), 102);
    assert_eq!(js_string_starts_with_at(s, needle, 102), 1);
    assert_eq!(js_string_last_index_of(s, needle), 102);
}
