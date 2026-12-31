//! The producers of growing strings.

use super::*;
use crate::value::{GROWING_STRING_TAG, JSValue, SHORT_STRING_MAX_LEN, with_heap_ref_addr};

/// `PERRY_GROWING_STRINGS=1`: `+` and the slices answer in the growing form
/// wherever it can express the result, so an ordinary program or test suite
/// exercises every reader.
#[cfg(any(test, perry_gc_instruments))]
pub(super) fn switch_is_on() -> bool {
    use std::sync::OnceLock;
    static GROWING_STRINGS_ENABLED: OnceLock<bool> = OnceLock::new();
    *GROWING_STRINGS_ENABLED
        .get_or_init(|| std::env::var_os("PERRY_GROWING_STRINGS").is_some_and(|v| v == "1"))
        && !OFF.load(std::sync::atomic::Ordering::Relaxed)
}

const CELL_BYTES: usize = std::mem::size_of::<GrowingString>();

fn new_cell(utf16_len: u32, byte_len: u32, flags: u32) -> *mut GrowingString {
    let raw = crate::arena::arena_alloc_gc(CELL_BYTES, 8, crate::gc::GC_TYPE_GROWING_STRING);
    unsafe { init_cell(raw, utf16_len, byte_len, flags) }
}

unsafe fn init_cell(raw: *mut u8, utf16_len: u32, byte_len: u32, flags: u32) -> *mut GrowingString {
    let c = raw.cast::<GrowingString>();
    // GC_STORE_AUDIT(POINTER_FREE): the edge is null until `set_buffer`.
    c.write(GrowingString {
        utf16_len,
        byte_len,
        start: 0,
        flags,
        buffer: ptr::null_mut(),
    });
    c
}

fn boxed(c: *mut GrowingString) -> f64 {
    f64::from_bits(with_heap_ref_addr(GROWING_STRING_TAG, c as usize))
}

/// `(bytes, byte length, utf16 length, flags)` of any string value.
fn parts(value: f64, sso: &mut [u8; SHORT_STRING_MAX_LEN]) -> Option<(*const u8, u32, u32, u32)> {
    let bits = value.to_bits();
    unsafe {
        if is_growing_string_bits(bits) {
            let c = cell_of(bits);
            let data = string_data((*c).buffer).add((*c).start as usize);
            return Some((data, (*c).byte_len, (*c).utf16_len, text_flags(c)));
        }
        if crate::value::is_heap_string_bits(bits) {
            let h = JSValue::from_bits(bits).as_string_ptr();
            return Some((string_data(h), (*h).byte_len, (*h).utf16_len, (*h).flags));
        }
    }
    let (data, len, ascii) = str_bytes_ascii_from_jsvalue(value, sso)?;
    let (units, flags) = if ascii {
        (len, STRING_FLAG_WTF8_VALIDATED)
    } else {
        raw_string_metadata(data, len)
    };
    Some((data, len, units, flags))
}

/// Whether `bits` ends an open buffer.
fn ends_open_buffer(bits: u64) -> bool {
    unsafe {
        let c = cell_of(bits);
        let b = (*c).buffer;
        (*b).refcount == OPEN && (*c).start + (*c).byte_len == (*b).byte_len
    }
}

/// `l + r` where `l` is a growing string or carries all of [`STRING_APPENDS`].
/// `None` takes the ordinary path: a header of `l` is out, another value
/// continued its buffer, or [`append`] cannot express the result.
#[inline(never)]
pub(crate) fn append_long(l: f64, r: f64) -> Option<f64> {
    if is_growing_string_bits(l.to_bits()) {
        if !ends_open_buffer(l.to_bits()) {
            return None;
        }
    } else {
        let left = JSValue::from_bits(l.to_bits());
        if left.is_short_string() || !left.is_string() {
            return None;
        }
        let h = left.as_string_ptr().cast_mut();
        unsafe { (*h).flags &= !STRING_APPENDS };
        if OFF.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
    }
    append(l, r)
}

/// Room for an eighth more, so the copies stay a constant factor of the text
/// and little is wasted when nobody appends again. A short text gets up to a
/// quarter when the next piece, if as long as this one, needs it.
fn buffer_capacity(total: u32, piece: u32) -> u32 {
    total.saturating_add(piece.max(64).min(total / 4).max(total / 8).max(16))
}

/// `l + r` for two strings, written behind `l` when `l` ends an open buffer
/// with room. `None`: not two strings, an inline result, or a join that could
/// pair two surrogates.
pub(crate) fn append(l: f64, r: f64) -> Option<f64> {
    let (mut ls, mut rs) = ([0u8; SHORT_STRING_MAX_LEN], [0u8; SHORT_STRING_MAX_LEN]);
    let (ldata, llen, lunits, lflags) = parts(l, &mut ls)?;
    let (rdata, rlen, runits, rflags) = parts(r, &mut rs)?;
    if (lflags | rflags) & STRING_FLAG_HAS_LONE_SURROGATES != 0
        || rlen == 0
        || llen as usize + rlen as usize <= SHORT_STRING_MAX_LEN
    {
        return None;
    }
    check_string_length(lunits as usize + runits as usize);
    let total = llen.checked_add(rlen)?;
    let units = lunits + runits;
    let mut flags = lflags & rflags & STRING_FLAG_WTF8_VALIDATED;
    if !is_growing_string_bits(l.to_bits()) {
        flags |= UNUSED_BUFFER;
    }
    let has_room = is_growing_string_bits(l.to_bits())
        && ends_open_buffer(l.to_bits())
        && unsafe {
            let b = (*cell_of(l.to_bits())).buffer;
            (*b).capacity - (*b).byte_len >= rlen
        };
    let storage = if has_room {
        let old = cell_of(l.to_bits());
        Some(unsafe { ((*old).buffer, (*old).start) })
    } else {
        string_storage_alloc_no_collect(buffer_capacity(total, rlen)).map(|(b, to)| unsafe {
            init_string_header(b, 0, 0, buffer_capacity(total, rlen), OPEN, 0);
            ptr::copy_nonoverlapping(ldata, to, llen as usize);
            (b, 0)
        })
    };
    if let Some((buffer, start)) = storage {
        let raw = crate::arena::arena_alloc_gc_no_collect(
            CELL_BYTES,
            8,
            crate::gc::GC_TYPE_GROWING_STRING,
        );
        if !raw.is_null() {
            // Nothing moved, so `rdata` still holds.
            unsafe {
                let c = init_cell(raw, units, total, flags);
                write_tail(buffer, start, c, rdata, rlen, runits);
                if crate::gc::incremental_mark_barrier_globally_idle() {
                    // GC_STORE_AUDIT(INIT): the cell was born young just now,
                    // so no old-to-young edge appears.
                    (*c).buffer = buffer;
                    (*c).start = start;
                } else {
                    set_buffer(c, buffer, start);
                }
                return Some(boxed(c));
            }
        }
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let (l, r) = (scope.root_nanbox_f64(l), scope.root_nanbox_f64(r));
    let fresh = (!has_room).then(|| {
        let capacity = buffer_capacity(total, rlen);
        let (b, _) = string_storage_alloc(capacity);
        unsafe { init_string_header(b, 0, 0, capacity, OPEN, 0) };
        scope.root_string_ptr(b)
    });
    let c = new_cell(units, total, flags);
    // Nothing allocates below: every address is read again from its root.
    unsafe {
        let lbits = l.get_nanbox_u64();
        let (rdata, _) = str_bytes_from_jsvalue(r.get_nanbox_f64(), &mut rs)?;
        let (buffer, start) = match fresh {
            None => ((*cell_of(lbits)).buffer, (*cell_of(lbits)).start),
            Some(b) => {
                let (ldata, _) = str_bytes_from_jsvalue(f64::from_bits(lbits), &mut ls)?;
                b.with_mut_ptr(|b: *mut StringHeader| {
                    ptr::copy_nonoverlapping(ldata, string_data(b).cast_mut(), llen as usize);
                    (b, 0)
                })
            }
        };
        write_tail(buffer, start, c, rdata, rlen, runits);
        set_buffer(c, buffer, start);
    }
    Some(boxed(c))
}

/// Writes the last `rlen` bytes (`runits` code units) of `c` into `buffer`,
/// where `c` is to start at `start`. The header describes the whole buffer, for
/// [`lend`] and [`lend_from`].
#[inline(always)]
unsafe fn write_tail(
    buffer: *mut StringHeader,
    start: u32,
    c: *mut GrowingString,
    rdata: *const u8,
    rlen: u32,
    runits: u32,
) {
    let end = start + (*c).byte_len;
    let to = string_data(buffer).cast_mut().add((end - rlen) as usize);
    super::super::concat::copy_bytes_small(rdata, to, rlen as usize);
    (*buffer).byte_len = end;
    if start == 0 {
        (*buffer).utf16_len = (*c).utf16_len;
        (*buffer).flags = (*c).flags;
    } else {
        (*buffer).utf16_len += runits;
        (*buffer).flags &= (*c).flags;
    }
}

/// The code units of `s` from `from` on, for a program that takes a text apart
/// from the front. `cell_skip` is `None` when `s` is the string itself, and
/// where the string starts in `s` when `s` is the buffer of a cell. `None`:
/// an ordinary copy will do.
#[inline(always)]
pub(crate) fn rest(s: *const StringHeader, from: u32, cell_skip: Option<u32>) -> Option<f64> {
    if unsafe { (*s).byte_len } < min_rest_bytes() {
        return None;
    }
    long_rest(s, from, cell_skip)
}

#[inline(always)]
fn min_rest_bytes() -> u32 {
    #[cfg(any(test, perry_gc_instruments))]
    if switch_is_on() {
        return SHORT_STRING_MAX_LEN as u32 + 1;
    }
    MIN_REST_BYTES
}

#[inline(never)]
fn long_rest(s: *const StringHeader, from: u32, cell_skip: Option<u32>) -> Option<f64> {
    let (units, byte_len, capacity, flags) =
        unsafe { ((*s).utf16_len, (*s).byte_len, (*s).capacity, (*s).flags) };
    if flags & STRING_FLAG_HAS_LONE_SURROGATES != 0 {
        return None;
    }
    let ascii = is_ascii_string(s);
    let at = if ascii {
        from as usize
    } else {
        let bytes = unsafe { std::slice::from_raw_parts(string_data(s), byte_len as usize) };
        let at = slice_range::boundary_at(s, bytes, from as usize);
        if at.low {
            return None;
        }
        at.byte
    };
    let len = byte_len - at as u32;
    if len < min_rest_bytes() {
        return None;
    }
    let units = units - from;
    let proof = if ascii {
        STRING_FLAG_WTF8_VALIDATED
    } else {
        flags & STRING_FLAG_WTF8_VALIDATED
    };
    #[cfg(any(test, perry_gc_instruments))]
    if switch_is_on() && is_collected(s) {
        return Some(view_of(
            s,
            at as u32,
            len,
            units,
            proof,
            cell_skip.is_some(),
        ));
    }
    // A cell that starts inside its buffer is a rest already.
    let in_a_row = cell_skip.is_some_and(|skip| skip > 0) || flags & STRING_RESTS == STRING_RESTS;
    if in_a_row
        && len >= capacity.max(byte_len) / 2
        && !OFF.load(std::sync::atomic::Ordering::Relaxed)
        && is_collected(s)
    {
        return Some(view_of(
            s,
            at as u32,
            len,
            units,
            proof,
            cell_skip.is_some(),
        ));
    }
    let count = if in_a_row {
        STRING_RESTS
    } else {
        next_rest(flags)
    };
    let copy = string_copy_range(s, at, len, units, proof);
    // A new header takes only proofs about the text.
    unsafe { (*copy).flags |= count };
    Some(crate::value::js_nanbox_string(copy as i64))
}

/// Whether a reference keeps `s` alive: not so for storage of a native owner.
fn is_collected(s: *const StringHeader) -> bool {
    (unsafe { is_image_string(s) })
        || !matches!(
            crate::arena::classify_heap_space(s as usize),
            crate::arena::HeapSpace::Unknown
        )
}

/// The last `len` bytes of `s`, from byte `start` on, as a cell. `of_cell`:
/// `s` is the buffer of a cell, not a string whose header is out.
fn view_of(
    s: *const StringHeader,
    start: u32,
    len: u32,
    units: u32,
    flags: u32,
    of_cell: bool,
) -> f64 {
    let raw =
        crate::arena::arena_alloc_gc_no_collect(CELL_BYTES, 8, crate::gc::GC_TYPE_GROWING_STRING);
    let (s, c) = if raw.is_null() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let s = scope.root_string_ptr(s);
        let c = new_cell(units, len, flags);
        (s.with_const_ptr(|s: *const StringHeader| s), c)
    } else {
        (s, unsafe { init_cell(raw, units, len, flags) })
    };
    let s = s.cast_mut();
    unsafe {
        // The header of a flat string is out, so its bytes must never count as
        // open. The test comes first: a string of the program image is
        // read-only.
        if !of_cell && (*s).refcount == OPEN {
            (*s).refcount = 0;
        }
        set_buffer(c, s, start);
    }
    boxed(c)
}

#[cfg(test)]
pub(super) fn test_cell(b: *mut StringHeader, start: u32, len: u32, units: u32, flags: u32) -> f64 {
    view_of(b, start, len, units, flags, true)
}

/// The code units of `value` from `from` on as a cell, whatever the policy of
/// [`rest`] says. `None` unless `value` is ASCII and the rest is no inline string.
#[cfg(test)]
pub(crate) fn suffix(value: f64, from: u32) -> Option<f64> {
    let (_, len, ascii) = str_bytes_ascii_from_jsvalue(value, &mut [0; SHORT_STRING_MAX_LEN])?;
    let len = len.checked_sub(from)?;
    if !ascii || len as usize <= SHORT_STRING_MAX_LEN {
        return None;
    }
    let bits = value.to_bits();
    let (s, start, of_cell) = if is_growing_string_bits(bits) {
        unsafe {
            (
                (*cell_of(bits)).buffer.cast_const(),
                (*cell_of(bits)).start,
                true,
            )
        }
    } else {
        (JSValue::from_bits(bits).as_string_ptr(), 0, false)
    };
    Some(view_of(
        s,
        start + from,
        len,
        len,
        STRING_FLAG_WTF8_VALIDATED,
        of_cell,
    ))
}

/// A heap string in the growing form: a view into the middle of a buffer that
/// other bytes surround, so a reader that ignores `start` or the length fails.
#[cfg(any(test, perry_gc_instruments))]
pub(super) fn from_flat(value: f64) -> f64 {
    let v = JSValue::from_bits(value.to_bits());
    if !crate::value::is_heap_string_bits(v.bits()) {
        return value;
    }
    let (units, len, flags) = unsafe {
        let h = v.as_string_ptr();
        ((*h).utf16_len, (*h).byte_len, (*h).flags)
    };
    // An inline-sized string stays flat: `===` compares those as words.
    if len as usize <= SHORT_STRING_MAX_LEN {
        return value;
    }
    const PAD: u32 = 3;
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let capacity = len.saturating_mul(2).saturating_add(PAD);
    let (b, _) = string_storage_alloc(capacity);
    unsafe { init_string_header(b, PAD + units, PAD + len, capacity, OPEN, flags) };
    let b = scope.root_string_ptr(b);
    let c = new_cell(
        units,
        len,
        flags & (STRING_FLAG_WTF8_VALIDATED | STRING_FLAG_HAS_LONE_SURROGATES),
    );
    b.with_mut_ptr(|b: *mut StringHeader| unsafe {
        let h = JSValue::from_bits(value.get_nanbox_u64()).as_string_ptr();
        let to = string_data(b).cast_mut();
        ptr::write_bytes(to, b'~', PAD as usize);
        ptr::copy_nonoverlapping(string_data(h), to.add(PAD as usize), len as usize);
        set_buffer(c, b, PAD);
    });
    boxed(c)
}
