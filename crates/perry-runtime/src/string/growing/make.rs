//! The producers of growing strings.

use super::*;
use crate::value::{GROWING_STRING_TAG, JSValue, SHORT_STRING_MAX_LEN, with_heap_ref_addr};

/// `PERRY_GROWING_STRINGS=1`: `+` and the slices answer in the growing form
/// wherever it can express the result, so an ordinary program or test suite
/// exercises every reader.
pub(super) fn switch_is_on() -> bool {
    use std::sync::OnceLock;
    static GROWING_STRINGS_ENABLED: OnceLock<bool> = OnceLock::new();
    *GROWING_STRINGS_ENABLED
        .get_or_init(|| std::env::var_os("PERRY_GROWING_STRINGS").is_some_and(|v| v == "1"))
}

fn new_cell(utf16_len: u32, byte_len: u32, flags: u32) -> *mut GrowingString {
    let c = crate::arena::arena_alloc_gc(
        std::mem::size_of::<GrowingString>(),
        8,
        crate::gc::GC_TYPE_GROWING_STRING,
    ) as *mut GrowingString;
    // GC_STORE_AUDIT(POINTER_FREE): the edge is null until `set_buffer`.
    unsafe {
        c.write(GrowingString {
            utf16_len,
            byte_len,
            start: 0,
            flags,
            buffer: ptr::null_mut(),
        });
    }
    c
}

fn boxed(c: *mut GrowingString) -> f64 {
    f64::from_bits(with_heap_ref_addr(GROWING_STRING_TAG, c as usize))
}

/// `(utf16 length, flags)` of any string value.
fn facts(value: f64, data: *const u8, len: u32, ascii: bool) -> (u32, u32) {
    let v = JSValue::from_bits(value.to_bits());
    if is_growing_string_bits(v.bits()) {
        let c = cell_of(v.bits());
        return unsafe { ((*c).utf16_len, (*c).flags) };
    }
    if ascii {
        return (len, STRING_FLAG_WTF8_VALIDATED);
    }
    if v.is_short_string() {
        return raw_string_metadata(data, len);
    }
    let h = v.as_string_ptr();
    unsafe { ((*h).utf16_len, (*h).flags) }
}

/// `l + r` for two strings, written behind `l` when `l` ends an open buffer
/// with room. `None`: not two strings, an inline result, or a join that could
/// pair two surrogates.
#[inline(never)]
pub(crate) fn append(l: f64, r: f64) -> Option<f64> {
    let (mut ls, mut rs) = ([0u8; SHORT_STRING_MAX_LEN], [0u8; SHORT_STRING_MAX_LEN]);
    let (ldata, llen, lascii) = str_bytes_ascii_from_jsvalue(l, &mut ls)?;
    let (rdata, rlen, rascii) = str_bytes_ascii_from_jsvalue(r, &mut rs)?;
    let (lunits, lflags) = facts(l, ldata, llen, lascii);
    let (runits, rflags) = facts(r, rdata, rlen, rascii);
    if (lflags | rflags) & STRING_FLAG_HAS_LONE_SURROGATES != 0
        || rlen == 0
        || llen as usize + rlen as usize <= SHORT_STRING_MAX_LEN
    {
        return None;
    }
    check_string_length(lunits as usize + runits as usize);
    let total = llen.checked_add(rlen)?;
    let flags = lflags & rflags & STRING_FLAG_WTF8_VALIDATED;
    let scope = crate::gc::RuntimeHandleScope::new();
    let (l, r) = (scope.root_nanbox_f64(l), scope.root_nanbox_f64(r));
    let has_room = is_growing_string_bits(l.get_nanbox_u64())
        && unsafe {
            let c = cell_of(l.get_nanbox_u64());
            let b = (*c).buffer;
            (*b).refcount == OPEN
                && (*c).start + llen == (*b).byte_len
                && (*b).capacity - (*b).byte_len >= rlen
        };
    let fresh = (!has_room).then(|| {
        let capacity = total.saturating_mul(2);
        let (b, _) = string_storage_alloc(capacity);
        unsafe { init_string_header(b, 0, 0, capacity, OPEN, 0) };
        scope.root_string_ptr(b)
    });
    let c = new_cell(lunits + runits, total, flags);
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
        let end = string_data(buffer).cast_mut().add((start + llen) as usize);
        ptr::copy_nonoverlapping(rdata, end, rlen as usize);
        (*buffer).byte_len = start + total;
        set_buffer(c, buffer, start);
    }
    Some(boxed(c))
}

/// The code units of `value` from `from` on, as a view of the same buffer.
/// `None` unless `value` is ASCII and the rest is no inline string.
pub(crate) fn suffix(value: f64, from: u32) -> Option<f64> {
    let (_, len, ascii) = str_bytes_ascii_from_jsvalue(value, &mut [0; SHORT_STRING_MAX_LEN])?;
    let rest = len.checked_sub(from)?;
    if !ascii || rest as usize <= SHORT_STRING_MAX_LEN {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let c = new_cell(rest, rest, STRING_FLAG_WTF8_VALIDATED);
    let bits = value.get_nanbox_u64();
    unsafe {
        if is_growing_string_bits(bits) {
            let old = cell_of(bits);
            set_buffer(c, (*old).buffer, (*old).start + from);
        } else {
            let h = JSValue::from_bits(bits).as_string_ptr().cast_mut();
            // This header is out, so its bytes must never count as open. The
            // test comes first: a string of the program image is read-only.
            if (*h).refcount == OPEN {
                (*h).refcount = 0;
            }
            set_buffer(c, h, from);
        }
    }
    Some(boxed(c))
}

/// A heap string in the growing form: a view into the middle of a buffer that
/// other bytes surround, so a reader that ignores `start` or the length fails.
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
    unsafe { init_string_header(b, 0, PAD + len, capacity, OPEN, 0) };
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
