//! `s.charCodeAt(i)` on a non-ASCII string through a caller-owned cursor
//! (#14973). Codegen keeps one cursor in a stack slot per string parameter
//! that the function never rebinds, so every read in that invocation names
//! the same string: a sequential scan decodes each code point once instead of
//! walking from byte 0 on every read, and a scan from the end walks back one
//! character at a time. The cursor holds byte and UTF-16
//! offsets only, never a pointer, so a collection that moves the string
//! leaves it valid.

use super::*;

/// The start of a character: its byte, and the UTF-16 index of its first unit.
#[derive(Clone, Copy, Default)]
pub(super) struct Place {
    pub(super) byte: u32,
    pub(super) unit: u32,
}

/// Codegen's `[5 x i32]` stack slot, zeroed at function entry.
///
/// Two places, so that a loop which reads a string at two points in turn (from
/// both ends, or at a fixed distance) walks a few characters for each read.
#[repr(C)]
#[derive(Default)]
pub struct Utf16Cursor {
    /// The payload length the places were taken from. A different length
    /// (including the zeroed slot's 0) restarts the scan.
    byte_len: u32,
    /// The character read last, and one read before it.
    last: Place,
    other: Place,
}

/// A read this near to the last one moves it. One further away keeps it as the
/// other place.
const NEAR: u32 = 8;
/// Units to walk at most. A read further from every known place asks the
/// string's index, so a string shorter than twice this gets none.
const FAR: u32 = 128;

/// The bytes of the character that starts with `lead`, in canonical WTF-8.
#[inline]
fn character_len(lead: u8) -> usize {
    match lead {
        0..=0x7f => 1,
        0x80..=0xdf => 2,
        0xe0..=0xef => 3,
        _ => 4,
    }
}

/// Walk back from `from` to the character that holds unit `idx`, which is not
/// after it. `bytes` is canonical WTF-8.
pub(super) fn walk_back(bytes: &[u8], from: Place, idx: usize) -> Place {
    let (mut byte, mut unit) = (from.byte as usize, from.unit as usize);
    while unit > idx && byte > 0 {
        byte -= 1;
        while byte > 0 && bytes[byte] & 0xC0 == 0x80 {
            byte -= 1;
        }
        unit = unit.saturating_sub(if bytes[byte] >= 0xF0 { 2 } else { 1 });
    }
    Place {
        byte: byte as u32,
        unit: unit as u32,
    }
}

/// The character that holds unit `idx`, from a place on either side of it.
/// `None` when the payload ends before it.
fn walk(bytes: &[u8], from: Place, idx: usize) -> Option<Place> {
    if from.unit as usize > idx {
        return Some(walk_back(bytes, from, idx));
    }
    let (mut byte, mut unit) = (from.byte as usize, from.unit as usize);
    while byte < bytes.len() {
        let length = character_len(bytes[byte]);
        let units = if length == 4 { 2 } else { 1 };
        if unit + units > idx {
            return Some(Place {
                byte: byte as u32,
                unit: unit as u32,
            });
        }
        byte += length;
        unit += units;
    }
    None
}

/// The character that holds unit `idx`, from the nearest known place: one of
/// `known`, the start or the end of the string.
fn locate(s: *const StringHeader, bytes: &[u8], known: &[Place], idx: usize) -> Option<Place> {
    let end = Place {
        byte: bytes.len() as u32,
        unit: unsafe { (*s).utf16_len },
    };
    let away = |place: &Place| place.unit.abs_diff(idx as u32);
    let mut from = Place::default();
    for place in known.iter().chain([&end]) {
        if away(place) < away(&from) {
            from = *place;
        }
    }
    if away(&from) > FAR {
        utf16_index::place_at(s, idx)
    } else {
        walk(bytes, from, idx)
    }
}

/// The UTF-16 code unit at `idx`, or `-1` when the payload has no unit there
/// (the caller then takes the complete `charCodeAt`).
///
/// Caller contract: `s` is a live heap string with validated WTF-8 and
/// `idx < utf16_len`; `cursor` was only ever passed with this same string.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_utf16_unit_at_cursor(
    s: *const StringHeader,
    idx: i32,
    cursor: *mut Utf16Cursor,
) -> i32 {
    if s.is_null() || cursor.is_null() || idx < 0 {
        return -1;
    }
    let idx = idx as usize;
    let byte_len = unsafe { (*s).byte_len };
    let bytes = unsafe { slice::from_raw_parts(string_data(s), byte_len as usize) };
    let cursor = unsafe { &mut *cursor };
    if cursor.byte_len != byte_len {
        *cursor = Utf16Cursor {
            byte_len,
            ..Utf16Cursor::default()
        };
    }
    // A forward scan asks for the unit after the last character. Its lead
    // byte alone says where that one starts, so the scan decodes each
    // character once. An astral one holds two units and takes the walk.
    let Place { byte, unit } = cursor.last;
    let (byte, unit) = (byte as usize, unit as usize);
    if idx == unit + 1 && byte < bytes.len() && bytes[byte] < 0xF0 {
        cursor.last = Place {
            byte: (byte + character_len(bytes[byte])) as u32,
            unit: idx as u32,
        };
    } else if idx != unit && !move_to(s, bytes, cursor, idx) {
        return -1;
    }
    let Place { byte, unit } = cursor.last;
    if byte as usize >= bytes.len() {
        return -1;
    }
    let (_, units, cp) = wtf8_step(bytes, byte as usize);
    utf16_index::code_unit(cp, units, idx == unit as usize) as i32
}

/// Make the character that holds unit `idx` the cursor's last one.
#[inline(never)]
fn move_to(s: *const StringHeader, bytes: &[u8], cursor: &mut Utf16Cursor, idx: usize) -> bool {
    let Some(place) = locate(s, bytes, &[cursor.last, cursor.other], idx) else {
        return false;
    };
    // Near to the last character the scan goes on. Anywhere else it is
    // another one, and the next read may be where this one was.
    if cursor.last.unit.abs_diff(idx as u32) > NEAR {
        cursor.other = cursor.last;
    }
    cursor.last = place;
    true
}

/// The UTF-16 code unit at `idx` in the low 16 bits, and above them the place
/// of the unit after it, for the integer copy of a loop (`int_lane_loop.rs`).
///
/// A place is a unit index and a byte: the start of the unit's character, or
/// for the second half of a pair the third of its four bytes. The caller's
/// place is `(unit, byte)`; the walk starts at the nearest known place.
///
/// Caller contract: `s` is a live heap string with canonical WTF-8,
/// `0 <= idx < utf16_len`, and the place came from this string or is `(0, 0)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_string_utf16_unit_from_place(
    s: *const StringHeader,
    idx: i64,
    unit: i64,
    byte: i64,
) -> i64 {
    let bytes = unsafe { slice::from_raw_parts(string_data(s), (*s).byte_len as usize) };
    let (idx, mut unit, mut byte) = (idx as usize, unit as u32, byte as u32);
    // Widened before the shift: on wasm32 a `usize` has only 32 bits.
    let pack = |next: usize, unit: u16| ((next as i64) << 16) | i64::from(unit);
    if bytes.get(byte as usize).is_some_and(|b| b & 0xC0 == 0x80) {
        byte -= 2;
        unit -= 1;
    }
    let Some(place) = locate(s, bytes, &[Place { byte, unit }], idx) else {
        debug_assert!(false, "the index is inside the string");
        return pack(bytes.len(), 0);
    };
    let (advance, units, cp) = wtf8_step(bytes, place.byte as usize);
    let first = idx == place.unit as usize;
    let next = place.byte as usize + if units == 2 && first { 2 } else { advance };
    pack(next, utf16_index::code_unit(cp, units, first))
}

#[cfg(test)]
#[path = "utf16_cursor_tests.rs"]
mod tests;
