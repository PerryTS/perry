//! Values that cross a `--target web-runtime` `declare function` import.
//!
//! `perry-host.js` decodes numbers and tags from the raw word itself. It asks these
//! exports for what lives in linear memory, and copies it out before the next call.

use crate::value::{JSValue, SHORT_STRING_MAX_LEN};
use std::cell::RefCell;

thread_local! {
    static TEXT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn hold(bytes: &[u8]) -> u64 {
    TEXT.with_borrow_mut(|text| {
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

/// Room for a `length`-byte string the host is about to return.
#[unsafe(no_mangle)]
pub extern "C" fn perry_web_ffi_reserve(length: usize) -> *mut u8 {
    TEXT.with_borrow_mut(|text| {
        text.resize(length, 0);
        text.as_mut_ptr()
    })
}

/// The string value of the bytes written to [`perry_web_ffi_reserve`].
#[unsafe(no_mangle)]
pub extern "C" fn perry_web_ffi_string() -> u64 {
    TEXT.with_borrow(|text| {
        let string = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
        JSValue::string_ptr(string).bits()
    })
}
