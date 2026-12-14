//! Values that cross a `--target web-runtime` `declare function` import.
//!
//! `perry-host.js` decodes numbers and tags from the raw word itself. It asks these
//! exports for what lives in linear memory, and copies it out before the next call.

use crate::value::{JSValue, SHORT_STRING_MAX_LEN};
use std::cell::RefCell;

crate::perry_thread_local! {
    static TEXT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn hold(bytes: &[u8]) -> u64 {
    TEXT.with(|text| {
        let mut text = text.borrow_mut();
        text.clear();
        text.extend_from_slice(bytes);
        (text.as_ptr() as u64) << 32 | text.len() as u64
    })
}

/// The UTF-8 of a string, or the JSON of an object or array, as `address << 32 | length`.
///
/// # Safety
/// `bits` must be a live value of this program.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_web_ffi_text(bits: u64) -> u64 {
    let value = f64::from_bits(bits);
    let mut scratch = [0; SHORT_STRING_MAX_LEN];
    if let Some((data, len)) = crate::string::str_bytes_from_jsvalue(value, &mut scratch) {
        if data.is_null() {
            return 0;
        }
        return hold(std::slice::from_raw_parts(data, len as usize));
    }
    // The host already holds the words of the later arguments, so nothing may move.
    crate::gc::gc_suppress();
    let json = crate::json::js_json_stringify(value, 0);
    let held = if json.is_null() {
        0
    } else {
        let data = (json as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        hold(std::slice::from_raw_parts(data, (*json).byte_len as usize))
    };
    crate::gc::gc_unsuppress();
    held
}

/// The argument count of a spread call, whose arguments arrive as one array.
///
/// # Safety
/// `array` must be a live array of this program.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_web_ffi_count(array: u64) -> u32 {
    crate::array::js_array_length(argument_array(array))
}

/// One argument of a spread call.
///
/// # Safety
/// `array` must be a live array of this program.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_web_ffi_element(array: u64, index: u32) -> u64 {
    crate::array::js_array_get_f64(argument_array(array), index).to_bits()
}

fn argument_array(bits: u64) -> *const crate::array::ArrayHeader {
    crate::value::js_nanbox_get_pointer(f64::from_bits(bits)) as *const crate::array::ArrayHeader
}

/// Room for a `length`-byte string the host is about to return.
#[unsafe(no_mangle)]
pub extern "C" fn perry_web_ffi_reserve(length: usize) -> *mut u8 {
    TEXT.with(|text| {
        let mut text = text.borrow_mut();
        text.resize(length, 0);
        text.as_mut_ptr()
    })
}

/// The string value of the bytes written to [`perry_web_ffi_reserve`].
#[unsafe(no_mangle)]
pub extern "C" fn perry_web_ffi_string() -> u64 {
    TEXT.with(|text| {
        let text = text.borrow();
        let string = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
        JSValue::string_ptr(string).bits()
    })
}

/// Throws into the program what a host function threw: the error of class `kind`
/// (an `ERROR_KIND_*`) with `value` as its message, or `value` itself when negative.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn perry_web_ffi_throw(kind: i32, value: u64) -> ! {
    let mut value = f64::from_bits(value);
    if kind >= 0 {
        let error = crate::error::js_error_new_kind_from_value(kind as u32, value);
        value = f64::from_bits(JSValue::pointer(error.cast()).bits());
    }
    crate::exception::throw_program_value(value)
}
