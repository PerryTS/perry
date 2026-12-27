//! `URL` class FFI surface: constructors, getters, setters, static methods.
//!
//! A URL object holds its href and the component boundaries inside it
//! (`super::href`): constructing parses once, a getter slices href, a setter
//! re-parses href and applies the WHATWG setter.

use super::href::{self, Component, Setter};
use super::parse::throw_invalid_url;
use super::*;

// String(value) can call user code before href::set takes its own handle.
fn coerce_url_setter_value(url: *mut ObjectHeader, value: f64) -> (String, *mut ObjectHeader) {
    let scope = crate::gc::RuntimeHandleScope::new();
    scope
        .root_raw_mut_ptr(url)
        .across_mut(|| string_from_header(js_url_coerce_string(value)))
}

/// The text of a constructor argument (USVString: invalid sequences read as
/// U+FFFD). A null pointer reads as "".
fn arg_text(s: *mut crate::StringHeader) -> std::borrow::Cow<'static, str> {
    if s.is_null() {
        return std::borrow::Cow::Borrowed("");
    }
    unsafe {
        let len = (*s).byte_len as usize;
        let bytes = std::slice::from_raw_parts(crate::string::string_data(s), len);
        match std::str::from_utf8(bytes) {
            // The argument string outlives the parse, which allocates nothing
            // on the JS heap.
            Ok(text) => std::borrow::Cow::Borrowed(&*(text as *const str)),
            Err(_) => std::borrow::Cow::Owned(String::from_utf8_lossy(bytes).into_owned()),
        }
    }
}

/// The base argument: a null pointer is an omitted base
/// (`js_url_coerce_base` of `undefined`).
fn base_text(s: *mut crate::StringHeader) -> Option<std::borrow::Cow<'static, str>> {
    (!s.is_null()).then(|| arg_text(s))
}

/// `new URL(input)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_new(url_str: *mut crate::StringHeader) -> *mut ObjectHeader {
    let input = arg_text(url_str);
    match href::parse(&input, None) {
        Some(parsed) => href::new_url_object(&parsed),
        None => throw_invalid_url(&input, None),
    }
}

/// `new URL(input, base)`: the input is parsed once, against the parsed base.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_new_with_base(
    url_str: *mut crate::StringHeader,
    base_str: *mut crate::StringHeader,
) -> *mut ObjectHeader {
    let input = arg_text(url_str);
    let base = base_text(base_str);
    match href::parse(&input, base.as_deref()) {
        Some(parsed) => href::new_url_object(&parsed),
        None => throw_invalid_url(&input, base.as_deref()),
    }
}

/// `URL.canParse(input)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_can_parse(input: *mut crate::StringHeader) -> i32 {
    i32::from(href::parse(&arg_text(input), None).is_some())
}

/// `URL.canParse(input, base)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_can_parse_with_base(
    input: *mut crate::StringHeader,
    base: *mut crate::StringHeader,
) -> i32 {
    i32::from(href::parse(&arg_text(input), base_text(base).as_deref()).is_some())
}

/// `URL.parse(input)`: the URL, or null when it does not parse.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_parse(input: *mut crate::StringHeader) -> *mut ObjectHeader {
    href::parse(&arg_text(input), None).map_or(std::ptr::null_mut(), |p| href::new_url_object(&p))
}

/// `URL.parse(input, base)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_parse_with_base(
    input: *mut crate::StringHeader,
    base: *mut crate::StringHeader,
) -> *mut ObjectHeader {
    href::parse(&arg_text(input), base_text(base).as_deref())
        .map_or(std::ptr::null_mut(), |p| href::new_url_object(&p))
}

/// A component getter's value; "" for a null receiver. The getters are
/// written out one by one so the runtime ABI scan sees each export.
fn component(url: *mut ObjectHeader, component: Component) -> f64 {
    if url.is_null() {
        return create_string_f64("");
    }
    href::component_value(url, component)
}

/// `url.href`: sliced from href.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_get_href(url: *mut ObjectHeader) -> f64 {
    component(url, Component::Href)
}

/// `url.protocol`: sliced from href.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_get_protocol(url: *mut ObjectHeader) -> f64 {
    component(url, Component::Protocol)
}

/// `url.username`: sliced from href. The compiler puts the names of these
/// getters together (`try_lower_url_getter`), so a search for one finds no caller.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_get_username(url: *mut ObjectHeader) -> f64 {
    component(url, Component::Username)
}

/// `url.password`: sliced from href.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_get_password(url: *mut ObjectHeader) -> f64 {
    component(url, Component::Password)
}

/// `url.host`: sliced from href.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_get_host(url: *mut ObjectHeader) -> f64 {
    component(url, Component::Host)
}

/// `url.hostname`: sliced from href.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_get_hostname(url: *mut ObjectHeader) -> f64 {
    component(url, Component::Hostname)
}

/// `url.port`: sliced from href.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_get_port(url: *mut ObjectHeader) -> f64 {
    component(url, Component::Port)
}

/// `url.pathname`: sliced from href.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_get_pathname(url: *mut ObjectHeader) -> f64 {
    component(url, Component::Pathname)
}

/// `url.search`: sliced from href.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_get_search(url: *mut ObjectHeader) -> f64 {
    component(url, Component::Search)
}

/// `url.hash`: sliced from href.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_get_hash(url: *mut ObjectHeader) -> f64 {
    component(url, Component::Hash)
}

/// `url.origin`.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_get_origin(url: *mut ObjectHeader) -> f64 {
    if url.is_null() {
        return create_string_f64("");
    }
    href::origin_value(url)
}

/// `url.searchParams`: made on the first read, the same object after.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_get_search_params(url: *mut ObjectHeader) -> f64 {
    if url.is_null() {
        return create_string_f64("");
    }
    super::search_params::url_search_params(url)
}

/// `url.protocol = value`.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_set_protocol(url: *mut ObjectHeader, value: f64) {
    // WHATWG setter: a rejected value leaves the URL unchanged.
    if url.is_null() {
        return;
    }
    let (value, url) = coerce_url_setter_value(url, value);
    let _ = href::set(url, Setter::Protocol(&value));
}

/// `url.username = value`.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_set_username(url: *mut ObjectHeader, value: f64) {
    // WHATWG setter: a rejected value leaves the URL unchanged.
    if url.is_null() {
        return;
    }
    let (value, url) = coerce_url_setter_value(url, value);
    let _ = href::set(url, Setter::Username(&value));
}

/// `url.password = value`.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_set_password(url: *mut ObjectHeader, value: f64) {
    // WHATWG setter: a rejected value leaves the URL unchanged.
    if url.is_null() {
        return;
    }
    let (value, url) = coerce_url_setter_value(url, value);
    let _ = href::set(url, Setter::Password(&value));
}

/// `url.host = value`.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_set_host(url: *mut ObjectHeader, value: f64) {
    // WHATWG setter: a rejected value leaves the URL unchanged.
    if url.is_null() {
        return;
    }
    let (value, url) = coerce_url_setter_value(url, value);
    let _ = href::set(url, Setter::Host(&value));
}

/// `url.hostname = value`.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_set_hostname(url: *mut ObjectHeader, value: f64) {
    // WHATWG setter: a rejected value leaves the URL unchanged.
    if url.is_null() {
        return;
    }
    let (value, url) = coerce_url_setter_value(url, value);
    let _ = href::set(url, Setter::Hostname(&value));
}

/// `url.port = value`.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_set_port(url: *mut ObjectHeader, value: f64) {
    // WHATWG setter: a rejected value leaves the URL unchanged.
    if url.is_null() {
        return;
    }
    let (value, url) = coerce_url_setter_value(url, value);
    let _ = href::set(url, Setter::Port(&value));
}

/// `url.pathname = value`.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_set_pathname(url: *mut ObjectHeader, value: f64) {
    // WHATWG setter: a rejected value leaves the URL unchanged.
    if url.is_null() {
        return;
    }
    let (value, url) = coerce_url_setter_value(url, value);
    let _ = href::set(url, Setter::Pathname(&value));
}

/// `url.search = value`.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_set_search(url: *mut ObjectHeader, value: f64) {
    // WHATWG setter: a rejected value leaves the URL unchanged.
    if url.is_null() {
        return;
    }
    let (value, url) = coerce_url_setter_value(url, value);
    let _ = href::set(url, Setter::Search(&value));
}

/// `url.hash = value`.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_set_hash(url: *mut ObjectHeader, value: f64) {
    // WHATWG setter: a rejected value leaves the URL unchanged.
    if url.is_null() {
        return;
    }
    let (value, url) = coerce_url_setter_value(url, value);
    let _ = href::set(url, Setter::Hash(&value));
}

/// `url.href = value`: parse a full replacement URL or throw.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_set_href(url: *mut ObjectHeader, value: f64) {
    if url.is_null() {
        return;
    }
    let (value, url) = coerce_url_setter_value(url, value);
    if href::set(url, Setter::Href(&value)).is_err() {
        throw_invalid_url(&value, None);
    }
}

/// #3880: If `value` (a NaN-boxed JSValue) is a WHATWG `URL` instance,
/// return its `href` string (NaN-boxed); otherwise return `undefined`.
///
/// `perry-ext-http` uses this to route a `URL`-*object* first argument of
/// `http.request` / `http.get` to the string-URL path. Without it, the
/// overload parser treats the URL object as the options bag and
/// `parse_options_object` JSON-stringifies it — which throws
/// `Converting circular structure to JSON` on the URL's
/// `searchParams` ↔ owner back-reference.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_href_if_url(value: f64) -> f64 {
    // Undefined NaN-box (matches the canonical TAG_UNDEFINED).
    const UNDEFINED: f64 = f64::from_bits(0x7FFC_0000_0000_0001);
    match object_from_f64(value) {
        Some(obj) if is_url_object_shape(obj) => super::href::href_value(obj),
        _ => UNDEFINED,
    }
}

pub(crate) use crate::object::url_layout::is_url_object_shape;
