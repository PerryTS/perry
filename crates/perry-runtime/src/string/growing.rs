//! Growing strings: a string value that shows a byte range of a buffer another
//! value may still append to.
//!
//! This is a form of the VALUE, never of a header: the word is
//! `GROWING_STRING_TAG | cell >> 3`, and the cell names a range of an ordinary
//! string, its buffer. Every `*const StringHeader` still has its bytes behind
//! it. Code that needs a header asks for one (`JSValue::as_string_ptr`,
//! `js_get_string_pointer_unified`, `value::flat_string_bits`), which
//! [`flatten`]s the cell.
//!
//! An OPEN buffer (`refcount == OPEN`) is referenced by cells only, so no
//! header of it is out. Its `byte_len` counts the bytes some cell already
//! shows: only a cell that ends there may write behind it, and only there. No
//! byte a cell shows is ever written again, so the value cannot change under a
//! reader, whoever appends meanwhile. [`flatten`] closes the buffer.
//!
//! `+` makes this form at the fourth long append in a row ([`append_long`]):
//! the first three count in the flags of their results ([`STRING_APPENDS`]), so
//! a text built in a few steps pays for no cell and no room, and one that each
//! read closes waits longer. A program that links native code of a package makes
//! none ([`js_growing_strings_off`]).
//!
//! A program that takes a text apart from the front (`s = s.slice(n)`) gets it
//! too: after 63 rests in a row ([`STRING_RESTS`]), the rest is a cell that
//! starts inside the buffer of the string before it ([`rest`]). It ends where
//! the buffer ends, so a position in it is a position in the buffer
//! ([`lend_from`]). A rest shorter than half of the buffer is copied instead:
//! a string keeps at most twice its own bytes alive, and the copies of a whole
//! text add up to one more copy of it.
//!
//! Emitted code reads a character of a flat string in place and calls for one
//! of a cell. So a rest under [`MIN_REST_BYTES`] is a copy, and so is the rest
//! of a cell that was read unit by unit for longer than a copy takes
//! ([`UNIT_READ`]); that copy starts to count from zero.
//!
//! `PERRY_GROWING_STRINGS=1` in the instrumented archives makes it wherever it
//! can express a result. Set it while compiling too: emitted code asks for a
//! growing string where it compares a literal only from
//! `perry_abi::GROWING_STRING_MIN_BYTES` on.

use super::*;
use crate::value::{heap_ref_addr, is_growing_string_bits};

/// `utf16_len` stays at offset 0, as in [`StringHeader`].
#[repr(C)]
pub struct GrowingString {
    utf16_len: u32,
    byte_len: u32,
    start: u32,
    /// The `STRING_FLAG_*` facts of the range, and how many units were read one
    /// by one ([`UNIT_READ`]).
    flags: u32,
    buffer: *mut StringHeader,
}

/// The `refcount` of an open buffer.
const OPEN: u32 = 1;

/// The append count of a flat string that `+` built from a left side of at
/// least `GROWING_STRING_MIN_BYTES`. It starts at [`FIRST_APPEND`]; an append
/// to a full count starts a buffer and sets the count back, so `base + a`,
/// `base + b`, ... start one and not many.
pub(crate) const STRING_APPENDS: u32 = 31 << APPENDS_SHIFT;
/// Above the atom flags (bits 3 and 4) and below an atom's colour (from bit 16).
const APPENDS_SHIFT: u32 = 8;
const FIRST_APPEND: u32 = 29 << APPENDS_SHIFT;

/// How many times in a row a flat string is the copied rest of another. That
/// many copies take about as long as one loop over the characters of a cell
/// loses, so taking a header off a text and then reading the text gains and
/// loses nothing. A full count makes the next rest a cell; a rest that is read through a header, and
/// so copied after all, starts again at zero. The bits lie on both sides of
/// the append count, above the atom flags and below an atom's colour.
pub(crate) const STRING_RESTS: u32 = 7 << 13 | 7 << 5;
const ONE_REST: u32 = 1 << 5;

/// The count of the copied rest of a string with these `flags`.
#[inline(always)]
pub(crate) fn next_rest(flags: u32) -> u32 {
    if flags & STRING_RESTS == STRING_RESTS {
        return STRING_RESTS;
    }
    // The bits between the two parts are set, so a carry crosses them.
    ((flags | !STRING_RESTS) + ONE_REST) & STRING_RESTS
}

/// The shortest rest that is worth a cell: a shorter one is copied in less time
/// than the calls for a few of its characters take.
pub(crate) const MIN_REST_BYTES: u32 = 4096;

/// One unit read by its index, in the upper half of the flags of a cell.
const UNIT_READ: u32 = 1 << 16;
/// How many bytes a copy moves in the extra time of one such read.
const BYTES_PER_UNIT_READ: u32 = 64;

/// The facts of a cell about its text.
#[inline(always)]
unsafe fn text_flags(c: *const GrowingString) -> u32 {
    (*c).flags & (UNIT_READ - 1)
}

/// The count of a cell that started a buffer. A header that closes the buffer
/// before the next append carries it, and the string waits longer for the next
/// buffer: this one gained nothing.
const UNUSED_BUFFER: u32 = 1 << APPENDS_SHIFT;

/// The count of the result of an append to a string with these `flags`.
#[inline(always)]
pub(crate) fn next_append(flags: u32) -> u32 {
    match flags & STRING_APPENDS {
        0 => FIRST_APPEND,
        n => (n + (1 << APPENDS_SHIFT)).min(STRING_APPENDS),
    }
}

per_test_global! {
    static OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
}

/// The entry of a program that links native code of a package calls this
/// first. Such code may decode a value with a `perry-ffi` that does not know
/// this form, and gets values as arguments and results of functions, where the
/// runtime cannot replace them.
#[unsafe(no_mangle)]
pub extern "C" fn js_growing_strings_off() {
    OFF.store(true, std::sync::atomic::Ordering::Relaxed);
}

#[inline(always)]
fn cell_of(bits: u64) -> *mut GrowingString {
    debug_assert!(is_growing_string_bits(bits));
    heap_ref_addr(bits) as *mut GrowingString
}

/// The one traced edge of a cell.
///
/// # Safety
/// `user_ptr` is the payload of a `GC_TYPE_GROWING_STRING` allocation.
pub(crate) unsafe fn buffer_slot(user_ptr: *mut u8) -> *mut usize {
    std::ptr::addr_of_mut!((*user_ptr.cast::<GrowingString>()).buffer).cast()
}

/// `(bytes, byte length)` of a growing string; bit 32 of the length says that
/// the bytes are ASCII. The bytes are valid until the next allocation.
///
/// The answer is two words because those come back in registers. The shared
/// decoders are inlined into every reader of a string: an answer through memory
/// makes the readers keep the bytes of ordinary strings on the stack too.
#[cold]
#[inline(never)]
fn view_words(bits: u64) -> (*const u8, u64) {
    unsafe {
        let c = cell_of(bits);
        let data = string_data((*c).buffer).add((*c).start as usize);
        let len = (*c).byte_len;
        let ascii = (*c).utf16_len == len
            && ((*c).flags & STRING_FLAG_WTF8_VALIDATED != 0
                || std::slice::from_raw_parts(data, len as usize).is_ascii());
        (data, u64::from(len) | u64::from(ascii) << 32)
    }
}

/// `(bytes, byte length, is ASCII)` of a growing string, `None` of any other
/// word. The bytes are valid until the next allocation.
#[inline(always)]
pub(crate) fn view(bits: u64) -> Option<(*const u8, u32, bool)> {
    if !is_growing_string_bits(bits) {
        return None;
    }
    let (data, len) = view_words(bits);
    Some((data, len as u32, len >> 32 != 0))
}

/// The length JavaScript sees, without closing the buffer.
#[inline]
pub(crate) fn utf16_len(bits: u64) -> u32 {
    unsafe { (*cell_of(bits)).utf16_len }
}

/// `(utf16 length, flags)`, without closing the buffer.
#[inline]
pub(crate) fn facts(bits: u64) -> (u32, u32) {
    unsafe { ((*cell_of(bits)).utf16_len, text_flags(cell_of(bits))) }
}

unsafe fn set_buffer(c: *mut GrowingString, buffer: *mut StringHeader, start: u32) {
    let slot = std::ptr::addr_of_mut!((*c).buffer);
    crate::gc::satb_pre_store_ptr(slot as *const usize);
    // GC_STORE_AUDIT(BARRIERED): the cell's one traced edge; the barrier follows.
    slot.write(buffer);
    (*c).start = start;
    crate::gc::runtime_write_barrier_gc_slot(c as usize, slot as usize, buffer as u64);
}

/// The header of a growing string. The first call closes the buffer when this
/// string is all of it, or copies the range out; the cell keeps the result, so
/// a later call returns the same string. It never collects: callers hold other
/// raw pointers.
#[cold]
#[inline(never)]
pub(crate) fn flatten(bits: u64) -> *const StringHeader {
    unsafe {
        let c = cell_of(bits);
        let buffer = (*c).buffer;
        let (start, len) = ((*c).start, (*c).byte_len);
        if start == 0 && (*buffer).byte_len == len {
            // The test comes first: a string of the program image is read-only.
            if (*buffer).refcount == OPEN {
                (*buffer).refcount = 0;
                (*buffer).utf16_len = (*c).utf16_len;
                (*buffer).flags = text_flags(c);
            }
            return buffer;
        }
        let (flat, data) = string_storage_alloc_no_collect(len).unwrap_or_else(|| {
            // Declined for a collection this call may not run, or large.
            let size = std::mem::size_of::<StringHeader>() + len as usize;
            let total = size + crate::gc::GC_HEADER_SIZE;
            let string = crate::gc::GC_TYPE_STRING;
            let flat = if crate::gc::is_large_object_total_size_for_type(total, string) {
                crate::gc::malloc_flat_string_no_collect(size)
            } else {
                let flat = crate::arena::arena_alloc_gc_young_owing(size, 8, string);
                crate::string::zero_alignment_padding_tail(flat, size);
                flat
            };
            let flat = flat.cast::<StringHeader>();
            (flat, string_data(flat).cast_mut())
        });
        // The append checks the length before publishing the cell. Copying
        // its range preserves that length and must not enter the JS throw path.
        debug_assert!((*c).utf16_len as usize <= MAX_STRING_LENGTH);
        write_string_header(flat, (*c).utf16_len, len, len, 0, (*c).flags);
        ptr::copy_nonoverlapping(string_data(buffer).add(start as usize), data, len as usize);
        set_buffer(c, flat, 0);
        flat
    }
}

/// A header for a call that reads the text and neither keeps nor returns the
/// pointer: the buffer stays open when this string is all of it. The header
/// changes at the next append, so take it after every operand is evaluated.
#[cold]
#[inline(never)]
pub(crate) fn lend(bits: u64) -> *const StringHeader {
    unsafe {
        let c = cell_of(bits);
        if (*c).start == 0 && (*(*c).buffer).byte_len == (*c).byte_len {
            return (*c).buffer;
        }
    }
    flatten(bits)
}

/// The header under the contract of [`lend`] whose text ends with this string,
/// and how many code units come before it there. A string that starts inside
/// its buffer needs no copy, unlike with [`lend`].
#[cold]
#[inline(never)]
pub(crate) fn lend_from(bits: u64) -> (*const StringHeader, u32) {
    unsafe {
        let c = cell_of(bits);
        let b = (*c).buffer;
        if (*c).start + (*c).byte_len == (*b).byte_len {
            return (b, (*b).utf16_len - (*c).utf16_len);
        }
    }
    (flatten(bits), 0)
}

/// The receiver's or an operand's header under the contract of [`lend`].
#[unsafe(no_mangle)]
pub extern "C" fn js_string_lend_pointer(value: f64) -> i64 {
    let bits = value.to_bits();
    if is_growing_string_bits(bits) {
        return lend(bits) as i64;
    }
    crate::value::js_get_string_pointer_unified(value)
}

mod make;
pub(crate) mod read;
#[cfg(any(test, perry_gc_instruments))]
pub(crate) use make::append;
pub(crate) use make::append_long;
pub(super) use make::rest;
#[cfg(test)]
pub(crate) use make::suffix;

/// Hands a fresh result of `+` or of a slice out as a growing string when the
/// switch is on. In an ordinary build this is `value` and costs nothing.
#[inline(always)]
pub(crate) fn switched(value: f64) -> f64 {
    #[cfg(any(test, perry_gc_instruments))]
    if make::switch_is_on() {
        return make::from_flat(value);
    }
    value
}

/// `l + r` under the switch; `None` takes the ordinary path.
#[inline(always)]
pub(crate) fn switched_append(_l: f64, _r: f64) -> Option<f64> {
    #[cfg(any(test, perry_gc_instruments))]
    if make::switch_is_on() {
        return append(_l, _r);
    }
    None
}

#[cfg(test)]
#[path = "growing_tests.rs"]
mod tests;
