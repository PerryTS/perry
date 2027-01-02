use super::*;

fn units_through_cursor(text: &str, order: &[usize]) -> Vec<i32> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let s = scope.root_string_ptr(js_string_from_str(text));
    let mut cursor = Utf16Cursor::default();
    s.with_const_ptr(|s_ptr: *const StringHeader| {
        order
            .iter()
            .map(|&i| js_string_utf16_unit_at_cursor(s_ptr, i as i32, &mut cursor))
            .collect()
    })
}

#[test]
fn every_order_reads_the_utf16_unit() {
    let text = "a é ü – 😀 z中";
    let expected: Vec<i32> = text.encode_utf16().map(i32::from).collect();
    let forward: Vec<usize> = (0..expected.len()).collect();
    assert_eq!(units_through_cursor(text, &forward), expected);
    let backward: Vec<usize> = (0..expected.len()).rev().collect();
    let mut reversed = expected.clone();
    reversed.reverse();
    assert_eq!(units_through_cursor(text, &backward), reversed);
    // Both halves of the astral character, a repeat and a backward jump.
    let mixed = [9, 8, 9, 10, 3, 3, 12, 0];
    let want: Vec<i32> = mixed.iter().map(|&i| expected[i]).collect();
    assert_eq!(units_through_cursor(text, &mixed), want);
}

#[test]
fn a_sequential_read_resumes_at_the_previous_code_point() {
    let text = "é".repeat(64);
    let scope = crate::gc::RuntimeHandleScope::new();
    let s = scope.root_string_ptr(js_string_from_str(&text));
    let mut cursor = Utf16Cursor::default();
    s.with_const_ptr(|s_ptr: *const StringHeader| {
        for i in 0..64 {
            assert_eq!(js_string_utf16_unit_at_cursor(s_ptr, i, &mut cursor), 0xe9);
            assert_eq!(
                (cursor.last.byte, cursor.last.unit),
                (2 * i as u32, i as u32)
            );
        }
    });
}

#[test]
fn a_changed_payload_length_or_a_missing_unit_restarts_or_declines() {
    let scope = crate::gc::RuntimeHandleScope::new();
    let s = scope.root_string_ptr(js_string_from_str("ééé"));
    let mut cursor = Utf16Cursor {
        byte_len: 99,
        last: Place { byte: 40, unit: 1 },
        ..Utf16Cursor::default()
    };
    s.with_const_ptr(|s_ptr: *const StringHeader| {
        assert_eq!(js_string_utf16_unit_at_cursor(s_ptr, 2, &mut cursor), 0xe9);
        assert_eq!(
            (cursor.byte_len, cursor.last.byte, cursor.last.unit),
            (6, 4, 2)
        );
        assert_eq!(js_string_utf16_unit_at_cursor(s_ptr, 3, &mut cursor), -1);
        assert_eq!(js_string_utf16_unit_at_cursor(s_ptr, -1, &mut cursor), -1);
    });
}

/// Runs of ASCII between longer sequences: the short step and the walk leave
/// the cursor at the same place, at the ends of a run too.
#[test]
fn ascii_runs_between_longer_sequences_read_every_unit() {
    let text = "ab中cd😀ef é\u{7f}\u{80}gh";
    let expected: Vec<i32> = text.encode_utf16().map(i32::from).collect();
    let all: Vec<usize> = (0..expected.len()).collect();
    assert_eq!(units_through_cursor(text, &all), expected);
    // Every pair of reads: a step, a repeat, a skip and a step back.
    for a in 0..expected.len() {
        for b in 0..expected.len() {
            let want = [expected[a], expected[b]];
            assert_eq!(units_through_cursor(text, &[a, b]), want, "{a} {b}");
        }
    }
    // One past the end is no unit, after an ASCII unit as well.
    let end = expected.len();
    assert_eq!(units_through_cursor(text, &[end - 1, end]), [104, -1]);
}

/// From every place to every index, over characters of one to four bytes and
/// lone halves: the unit, and a place that the next read can start from.
#[test]
fn a_place_leads_to_every_unit() {
    let mut text = "a\u{e9}\u{8fb2}\u{1f600}z\u{1f601}\u{7ff}\u{800}\u{1f602}"
        .as_bytes()
        .to_vec();
    let mut expected: Vec<i64> = std::str::from_utf8(&text)
        .unwrap()
        .encode_utf16()
        .map(i64::from)
        .collect();
    text.extend(b"\xed\xa0\xbdb\xed\xb8\x80");
    expected.extend([0xd83d, 0x62, 0xde00]);
    let scope = crate::gc::RuntimeHandleScope::new();
    let s = scope.root_string_ptr(js_string_from_wtf8_bytes(text.as_ptr(), text.len() as u32));
    s.with_const_ptr(|s: *const StringHeader| {
        let mut places = vec![(0, 0)];
        for i in 0..expected.len() as i64 {
            let (unit, byte) = places[i as usize];
            places.push((
                i + 1,
                js_string_utf16_unit_from_place(s, i, unit, byte) >> 16,
            ));
        }
        assert_eq!(
            places.last(),
            Some(&(expected.len() as i64, text.len() as i64))
        );
        for &(unit, byte) in &places {
            for (i, want) in expected.iter().enumerate() {
                let both = js_string_utf16_unit_from_place(s, i as i64, unit, byte);
                assert_eq!(
                    (both & 0xffff, both >> 16),
                    (*want, places[i + 1].1),
                    "{i} from {unit}"
                );
            }
        }
    });
}

/// A place past byte 65,535, where a pair ends and other characters follow.
/// `tests/integration/wasi/acceptance/string_units_past_64k.ts` reads the same
/// text on wasm32, where a byte offset has 32 bits.
#[test]
fn a_place_past_64_kib_keeps_all_its_bits() {
    let text = format!("{}\u{1f600}bcd\u{e9}", "a".repeat(70_000));
    let expected: Vec<i64> = text.encode_utf16().map(i64::from).collect();
    let scope = crate::gc::RuntimeHandleScope::new();
    let s = scope.root_string_ptr(js_string_from_str(&text));
    s.with_const_ptr(|s: *const StringHeader| {
        let (mut unit, mut byte) = (0, 0);
        for i in 69_990..expected.len() as i64 {
            let both = js_string_utf16_unit_from_place(s, i, unit, byte);
            assert_eq!(both & 0xffff, expected[i as usize], "{i}");
            (unit, byte) = (i + 1, both >> 16);
        }
        assert_eq!(byte, text.len() as i64);
    });
}

/// Characters of one to four bytes and lone halves, `repeats` times, and the
/// units. A pair of halves must not meet, or they would be one character.
fn wide_text(repeats: usize) -> (Vec<u8>, Vec<i32>) {
    let (mut bytes, mut units) = (Vec::new(), Vec::new());
    for _ in 0..repeats {
        let text = "ab\u{e9}\u{8fb2}\u{1f600}z\u{1f601}\u{7ff}\u{800}\u{10ffff}";
        bytes.extend_from_slice(text.as_bytes());
        units.extend(text.encode_utf16().map(i32::from));
        bytes.extend_from_slice(b"\xed\xa0\xbdb\xed\xb8\x80");
        units.extend([0xd83d, 0x62, 0xde00]);
    }
    (bytes, units)
}

/// The orders of the loops that walked from the start for every read, over a
/// short string, which has no index, and one of several checkpoints.
#[test]
fn reads_in_any_order_find_their_unit() {
    for repeats in [1, 3, 60] {
        let (text, units) = wide_text(repeats);
        let n = units.len();
        let orders: [Vec<usize>; 6] = [
            (0..n).rev().collect(),
            (0..n).flat_map(|i| [i, n - 1 - i]).collect(),
            (0..n).flat_map(|i| [i, (i + 50) % n]).collect(),
            (0..n)
                .flat_map(|i| [i, (i + n / 3) % n, (i + n / 2) % n])
                .collect(),
            (0..4 * n).map(|i| i * 7919 % n).collect(),
            (0..n).step_by(20).flat_map(|i| [i, n - 1 - i, i]).collect(),
        ];
        let scope = crate::gc::RuntimeHandleScope::new();
        let s = scope.root_string_ptr(js_string_from_wtf8_bytes(text.as_ptr(), text.len() as u32));
        s.with_const_ptr(|s: *const StringHeader| {
            for (which, order) in orders.iter().enumerate() {
                let mut cursor = Utf16Cursor::default();
                let (mut unit, mut byte) = (0, 0);
                for &i in order {
                    let read = js_string_utf16_unit_at_cursor(s, i as i32, &mut cursor);
                    assert_eq!(read, units[i], "order {which}, unit {i} of {n}");
                    let both = js_string_utf16_unit_from_place(s, i as i64, unit, byte);
                    assert_eq!(
                        both & 0xffff,
                        i64::from(units[i]),
                        "order {which}, unit {i}"
                    );
                    (unit, byte) = (i as i64 + 1, both >> 16);
                }
            }
        });
    }
}

/// A scan from the end and one from both ends need no index, whatever the
/// length; a read far from everything makes one.
#[test]
fn only_a_far_read_makes_an_index() {
    let (text, units) = wide_text(60);
    let n = units.len();
    let scope = crate::gc::RuntimeHandleScope::new();
    let s = scope.root_string_ptr(js_string_from_wtf8_bytes(text.as_ptr(), text.len() as u32));
    s.with_const_ptr(|s: *const StringHeader| {
        let indexed = || {
            let entries = test_utf16_index_entries();
            entries.iter().any(|&(owner, _)| owner == s as usize)
        };
        for order in [
            (0..n).rev().collect::<Vec<_>>(),
            (0..n).flat_map(|i| [i, n - 1 - i]).collect(),
        ] {
            let mut cursor = Utf16Cursor::default();
            for i in order {
                js_string_utf16_unit_at_cursor(s, i as i32, &mut cursor);
            }
            assert!(!indexed());
        }
        js_string_utf16_unit_at_cursor(s, n as i32 / 2, &mut Utf16Cursor::default());
        assert!(indexed());
    });
}
