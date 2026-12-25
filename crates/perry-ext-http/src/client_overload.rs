//! Client factory overload normalization for `http.request` /
//! `http.get` / `https.request` / `https.get` (#3226 / #3227 / #3228).
//!
//! Codegen packs every user argument into a single JS array
//! (`NA_VARARGS`); these helpers resolve `(url, options, callback)` by
//! value type so all Node overloads work: `(url[, cb])`,
//! `(options[, cb])`, and `(url, options[, cb])`. Extracted from
//! `lib.rs` to keep that file under the 2000-line lint cap.

use perry_ffi::{ArrayHeader, JsValue};

use super::{is_string_value, POINTER_TAG, PTR_MASK, TAG_UNDEFINED};

// ------------------------------------------------------------------
// Client factory overload normalization (#3226 / #3227 / #3228)
// ------------------------------------------------------------------

/// Resolved positional arguments for `request()` / `get()` after Node's
/// type-directed overload handling. Mirrors `parse_listen_args` in
/// `perry-ext-http`: codegen packs every user argument into a
/// single JS array (`NA_VARARGS`) and we resolve each slot by value
/// type so the callback is picked up wherever it floats.
pub(crate) struct ClientArgs {
    /// First string argument — the URL (`request(url, ...)` /
    /// `get(url, ...)`). `undefined` when the caller passed only an
    /// options object.
    pub(crate) url: f64,
    /// First object argument — the options bag (`request(options, ...)`
    /// or the options half of `request(url, options, ...)`). `undefined`
    /// when the caller passed only a URL.
    pub(crate) opts: f64,
    /// Raw `*const ClosureHeader` pointer for the response callback, or
    /// `0` when no function argument was supplied.
    pub(crate) callback: i64,
}

/// Normalize the JS-side `http.request(...)` / `http.get(...)` argument
/// array into `(url, options, callback)`. Accepts every Node overload:
/// `(url[, cb])`, `(options[, cb])`, and `(url, options[, cb])`. The
/// single function argument is the response callback regardless of
/// position; the first string is the URL; the first object is the
/// options bag.
///
/// # Safety
/// `args_array` must be `0`/null or a valid Perry-runtime `ArrayHeader`.
pub(crate) unsafe fn parse_client_args(args_array: i64) -> ClientArgs {
    unsafe {
        let mut out = ClientArgs {
            url: f64::from_bits(TAG_UNDEFINED),
            opts: f64::from_bits(TAG_UNDEFINED),
            callback: 0,
        };
        let arr_ptr = args_array as *const ArrayHeader;
        if arr_ptr.is_null() {
            return out;
        }
        // Codegen passes a clean raw pointer; reject a stray NaN-boxed value
        // rather than dereferencing tag bits as an address.
        if (args_array as u64) >> 48 != 0 {
            return out;
        }
        let len = (*arr_ptr).length as usize;
        for i in 0..len {
            let bits = perry_ffi::js_array_get(arr_ptr, i as u32).bits();
            // The response callback is the (single) function argument — match
            // it by value type, not position.
            if js_value_is_closure(bits as i64) != 0 {
                out.callback = (bits & PTR_MASK) as i64;
                continue;
            }
            let f = f64::from_bits(bits);
            let v = JsValue::from_bits(bits);
            if is_string_value(f) {
                if out.url.to_bits() == TAG_UNDEFINED {
                    out.url = f;
                }
            } else if !v.is_undefined() && !v.is_null() && v.is_pointer_or_raw() {
                // #3880: a `URL` *instance* is the URL argument, not the options
                // bag. Route it to the string-URL path via its href. Otherwise it
                // falls through to `parse_options_object`, which JSON-stringifies
                // the URL and throws `Converting circular structure to JSON` on the
                // URL's `searchParams` ↔ owner back-reference.
                // HIR varargs can carry heap objects either POINTER_TAG-boxed or
                // as their legacy bare pointer. The URL runtime probe deliberately
                // accepts only the boxed form, so normalize a raw pointer before
                // asking for `href` (#4975, `https.get(new URL(...))`).
                let url_value = if v.is_pointer() {
                    f
                } else {
                    f64::from_bits(POINTER_TAG | (bits & PTR_MASK))
                };
                let href = js_url_href_if_url(url_value);
                if is_string_value(href) {
                    if out.url.to_bits() == TAG_UNDEFINED {
                        out.url = href;
                    }
                } else if out.opts.to_bits() == TAG_UNDEFINED {
                    // First non-string, non-callback, non-URL pointer → options.
                    out.opts = f;
                }
            }
        }
        out
    }
}

/// The text of a `URL`, any other value as itself.
pub(crate) fn href_or_self(value: f64) -> f64 {
    let href = unsafe { js_url_href_if_url(value) };
    match is_string_value(href) {
        true => href,
        false => value,
    }
}

unsafe extern "C" {
    /// `crates/perry-runtime/src/closure/dynamic_props.rs::js_value_is_closure`.
    fn js_value_is_closure(value_bits: i64) -> i32;
    /// `crates/perry-runtime/src/url/url_class.rs::js_url_href_if_url` —
    /// returns the URL's `href` (NaN-boxed string) for a `URL` instance,
    /// else `undefined`. Used to route a `URL`-object request argument to
    /// the string-URL path instead of mis-parsing it as options (#3880).
    fn js_url_href_if_url(value: f64) -> f64;
}
