//! Client factory overload normalization for `http.request` /
//! `http.get` / `https.request` / `https.get` (#3226 / #3227 / #3228).
//!
//! Codegen packs every user argument into a single JS array
//! (`NA_VARARGS`); these helpers resolve `(url, options, callback)` by
//! value type so all Node overloads work: `(url[, cb])`,
//! `(options[, cb])`, and `(url, options[, cb])`. Extracted from
//! `lib.rs` to keep that file under the 2000-line lint cap.

use perry_ffi::{ArrayHeader, JsValue};

use super::{PTR_MASK, TAG_UNDEFINED, is_string_value};

// ------------------------------------------------------------------
// Client factory overload normalization (#3226 / #3227 / #3228)
// ------------------------------------------------------------------

/// The arguments of `request()` / `get()` as Node sorts them, by position.
pub(crate) struct ClientArgs {
    /// The URL as text, `undefined` when the first argument is the options.
    pub(crate) url: f64,
    /// The options, `undefined` when there are none.
    pub(crate) opts: f64,
    /// The address of the response callback, or `0`.
    pub(crate) callback: i64,
    /// Why the callback is refused. Node reports it after the bad options.
    pub(crate) refusal: Option<String>,
}

/// Sorts the arguments: `(url[, cb])`, `(url, options[, cb])` or
/// `(options[, cb])`, where only text and a `URL` are a URL.
///
/// # Safety
/// `args_array` must be `0`/null or a valid Perry-runtime `ArrayHeader`.
pub(crate) unsafe fn parse_client_args(args_array: i64) -> ClientArgs {
    unsafe {
        let undefined = f64::from_bits(TAG_UNDEFINED);
        // A clean raw pointer: a NaN-boxed value is no array.
        let array = match (args_array as u64) >> 48 {
            0 => args_array as *const ArrayHeader,
            _ => std::ptr::null(),
        };
        let arg = |index: u32| match !array.is_null() && index < (*array).length {
            true => f64::from_bits(perry_ffi::js_array_get(array, index).bits()),
            false => undefined,
        };
        let scope = perry_ffi::TransientRootScope::enter();
        let second = scope.root_nanbox(arg(1));
        let third = scope.root_nanbox(arg(2));
        let first = scope.root_nanbox(arg(0));
        let url = href_or_self(first.get());
        let (url, opts, callback) = match is_string_value(url) {
            true if js_value_is_closure(second.get().to_bits() as i64) != 0 => {
                (url, undefined, second)
            }
            true => (url, second.get(), third),
            false => (undefined, first.get(), second),
        };
        let mut args = ClientArgs {
            url,
            opts: match JsValue::from_bits(opts.to_bits()).is_pointer() {
                true => opts,
                false => undefined,
            },
            callback: 0,
            refusal: None,
        };
        let callback = callback.get();
        if js_value_is_closure(callback.to_bits() as i64) != 0 {
            args.callback = (callback.to_bits() & PTR_MASK) as i64;
        } else if crate::server::response_payload::truthy(callback) {
            args.refusal = Some(format!(
                "The \"listener\" argument must be of type function. Received {}",
                crate::client_incoming_emitter::describe_received(callback)
            ));
        }
        args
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
