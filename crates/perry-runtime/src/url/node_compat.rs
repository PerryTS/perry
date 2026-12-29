//! Node.js URL-module compatibility helpers — `fileURLToPath`,
//! `pathToFileURL`, `domainToASCII`, `urlToHttpOptions`, legacy
//! `url.format` / `url.parse` / `url.resolve`.

use super::*;

use super::search_params::url_decode;

const QUERYSTRING_ESCAPE_HEX: &[u8; 16] = b"0123456789ABCDEF";

fn legacy_querystring_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        match b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => out.push(b as char),
            _ => {
                out.push('%');
                out.push(QUERYSTRING_ESCAPE_HEX[(b >> 4) as usize] as char);
                out.push(QUERYSTRING_ESCAPE_HEX[(b & 0x0F) as usize] as char);
            }
        }
    }
    out
}

fn throw_url_format_invalid_arg() -> ! {
    let msg = b"The \"urlObject\" argument must be of type object or string.";
    let msg_ptr = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::node_submodules::register_error_code_pub(msg_ptr, "ERR_INVALID_ARG_TYPE");
    crate::exception::throw_core(crate::error::CoreError::type_error(msg_ptr))
}

fn throw_url_type_error_with_code(message: &str, code: &'static str) -> ! {
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(msg, code);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

fn url_received(value: f64) -> String {
    if crate::buffer::js_buffer_is_buffer(value.to_bits() as i64) == 1 {
        return "an instance of Buffer".to_string();
    }
    if unsafe { crate::symbol::js_is_symbol(value) != 0 } {
        let ptr = unsafe { crate::symbol::js_symbol_to_string(value) } as *const StringHeader;
        return format!(
            "type symbol ({})",
            string_from_header(ptr as *mut StringHeader)
        );
    }
    crate::fs::validate::describe_received(value)
}

fn throw_invalid_url_arg(value: f64, url_instance_allowed: bool) -> ! {
    let expected = if url_instance_allowed {
        "string or an instance of URL"
    } else {
        "string"
    };
    let message = format!(
        "The \"path\" argument must be of type {expected}. Received {}",
        url_received(value)
    );
    throw_url_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

fn throw_invalid_legacy_url_arg(value: f64) -> ! {
    let message = format!(
        "The \"url\" argument must be of type string. Received {}",
        url_received(value)
    );
    throw_url_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

/// Read the `windows` option from a `{ windows }` options argument (#2975).
/// Node's `fileURLToPath`/`pathToFileURL` default this to the PLATFORM
/// (`options?.windows ?? isWindows`): a missing options argument, a missing
/// `windows` property, or an explicit `null`/`undefined` all fall back to
/// `cfg!(windows)`; any other value wins by truthiness (`{ windows: false }`
/// forces POSIX even on Windows, `{ windows: 1 }` forces win32 anywhere).
fn options_windows_flag(options: f64) -> bool {
    match object_from_f64(options) {
        Some(opts) => {
            let windows = object_prop_f64(opts, "windows");
            let jv = crate::value::JSValue::from_bits(windows.to_bits());
            if jv.is_undefined() || jv.is_null() {
                cfg!(windows)
            } else {
                crate::value::js_is_truthy(windows) != 0
            }
        }
        None => cfg!(windows),
    }
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Percent-decode a POSIX file-URL pathname to its raw byte sequence. Bytes
/// are returned verbatim (no UTF-8 validation) so `fileURLToPathBuffer` can
/// preserve paths whose decoded bytes are not valid UTF-8. Mirrors Node's
/// `getPathFromURLPosix`: an encoded `/` (`%2f`/`%2F`) is rejected, but an
/// encoded `\` is decoded through as an ordinary byte.
fn decode_file_url_pathname_bytes_posix(pathname: &str) -> Vec<u8> {
    let bytes = pathname.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if bytes[i + 1] == b'2' && (bytes[i + 2] | 0x20) == b'f' {
                throw_url_type_error_with_code(
                    "File URL path must not include encoded / characters",
                    "ERR_INVALID_FILE_URL_PATH",
                );
            }
            if let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

/// Percent-decode a Windows file-URL pathname to raw bytes, converting `/`
/// separators to `\`. Mirrors Node's `getPathFromURLWin32`: encoded `/`
/// (`%2f`) AND encoded `\` (`%5c`) are both rejected; the rest decodes through.
fn decode_file_url_pathname_bytes_win32(pathname: &str) -> Vec<u8> {
    let bytes = pathname.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let h1 = bytes[i + 1];
            let h2 = bytes[i + 2] | 0x20; // lowercase the second hex digit
            if (h1 == b'2' && h2 == b'f') || (h1 == b'5' && h2 == b'c') {
                throw_url_type_error_with_code(
                    "File URL path must not include encoded \\ or / characters",
                    "ERR_INVALID_FILE_URL_PATH",
                );
            }
            if let (Some(hi), Some(lo)) = (hex_nibble(h1), hex_nibble(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        // Convert forward slashes to backslashes as Node does pre-decode.
        out.push(if bytes[i] == b'/' { b'\\' } else { bytes[i] });
        i += 1;
    }
    out
}

/// Shared `file:` URL → path parsing for both `fileURLToPath` (UTF-8 string)
/// and `fileURLToPathBuffer` (raw bytes). Returns the decoded path bytes,
/// throwing the same scheme/host/encoded-slash errors as Node. When `windows`
/// is true, applies Node's Win32 conversion (UNC hosts, drive-letter
/// validation, `/`→`\`, encoded-`\` rejection) instead of the POSIX path
/// (which still rejects non-empty/non-localhost hosts on darwin). #2975
pub(crate) fn file_url_to_path_bytes(url_f64: f64, windows: bool) -> Vec<u8> {
    let url_string = if is_js_string_value(url_f64) {
        string_from_js_value(url_f64)
    } else if let Some(obj) = object_from_f64(url_f64) {
        if !is_url_object_shape(obj) {
            throw_invalid_url_arg(url_f64, true);
        }
        object_prop_string(obj, "href")
    } else {
        throw_invalid_url_arg(url_f64, true);
    };

    let Some(after_scheme) = url_string.strip_prefix("file:") else {
        throw_url_type_error_with_code("The URL must be of scheme file", "ERR_INVALID_URL_SCHEME");
    };

    // Compatibility for objects compiled before Perry normalized Windows
    // verbatim paths in import.meta.url. Those objects contain
    // `file:////?/C:/...`; normalize the Win32 `\\?\` decoration before URL
    // query parsing sees its question mark.
    let normalized_after_scheme;
    let after_scheme = if windows {
        let slash_trimmed = after_scheme.trim_start_matches('/');
        if let Some(rest) = slash_trimmed.strip_prefix("?/") {
            normalized_after_scheme = format!("///{rest}");
            normalized_after_scheme.as_str()
        } else {
            after_scheme
        }
    } else {
        after_scheme
    };

    let (host, pathname) = if let Some(authority_and_path) = after_scheme.strip_prefix("//") {
        let path_start = authority_and_path
            .find('/')
            .unwrap_or(authority_and_path.len());
        (
            &authority_and_path[..path_start],
            &authority_and_path[path_start..],
        )
    } else {
        ("", after_scheme)
    };
    let pathname = pathname.split(['?', '#']).next().unwrap_or_default();

    if cfg!(windows) && host.is_empty() && crate::embedded::is_virtual_path(pathname) {
        return decode_file_url_pathname_bytes_posix(pathname);
    }
    if windows {
        // Win32: a non-empty/non-localhost host is a UNC share `\\host\path`.
        let mut decoded = decode_file_url_pathname_bytes_win32(pathname);
        if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
            let mut out = b"\\\\".to_vec();
            out.extend_from_slice(host.as_bytes());
            out.extend_from_slice(&decoded);
            return out;
        }
        // No host: pathname must be `/<drive-letter>:...`. Node validates the
        // decoded form: position 1 is an ASCII letter, position 2 is `:`.
        let letter = decoded.get(1).copied().unwrap_or(0) | 0x20;
        let sep = decoded.get(2).copied().unwrap_or(0);
        if !letter.is_ascii_lowercase() || sep != b':' {
            throw_url_type_error_with_code(
                "File URL path must be absolute",
                "ERR_INVALID_FILE_URL_PATH",
            );
        }
        // Strip the leading `\` (was `/`) so `\C:\x` → `C:\x`.
        decoded.remove(0);
        decoded
    } else {
        if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
            throw_url_type_error_with_code(
                &format!(
                    "File URL host must be \"localhost\" or empty on {}",
                    crate::process::node_platform_name()
                ),
                "ERR_INVALID_FILE_URL_HOST",
            );
        }
        decode_file_url_pathname_bytes_posix(pathname)
    }
}

/// This system's file URL decoder for fs PathLike URL objects. This intentionally
/// routes through the same parser as `fileURLToPath()`, so encoded separators
/// and host/scheme errors surface with Node-compatible codes.
pub(crate) fn file_url_to_path_string(url_f64: f64) -> String {
    String::from_utf8_lossy(&file_url_to_path_bytes(url_f64, cfg!(windows))).into_owned()
}

/// Convert a file:// URL to a filesystem path
/// Strips the "file://" prefix and percent-decodes the result
/// js_url_file_url_to_path(url_f64: f64, options_f64: f64) -> f64 (NaN-boxed string)
#[unsafe(no_mangle)]
pub extern "C" fn js_url_file_url_to_path(url_f64: f64, options_f64: f64) -> f64 {
    let windows = options_windows_flag(options_f64);
    let decoded = String::from_utf8_lossy(&file_url_to_path_bytes(url_f64, windows)).into_owned();
    create_string_f64(&decoded)
}

/// `url.fileURLToPathBuffer(url[, options])` (#2541) — the Buffer-returning
/// counterpart to `fileURLToPath`. Returns the decoded path's raw bytes as a
/// `Buffer`, preserving percent-encoded sequences that are not valid UTF-8
/// (where the string form would lossily substitute U+FFFD). Same scheme/host
/// validation as `fileURLToPath`.
/// js_url_file_url_to_path_buffer(url_f64: f64, options_f64: f64) -> f64 (NaN-boxed Buffer ptr)
#[unsafe(no_mangle)]
pub extern "C" fn js_url_file_url_to_path_buffer(url_f64: f64, options_f64: f64) -> f64 {
    let windows = options_windows_flag(options_f64);
    let bytes = file_url_to_path_bytes(url_f64, windows);
    crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::Buffer, &bytes)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_url_path_to_file_url(path_f64: f64, options_f64: f64) -> f64 {
    if !is_js_string_value(path_f64) {
        throw_invalid_url_arg(path_f64, false);
    }
    let path = get_string_content(path_f64);
    let windows = options_windows_flag(options_f64);

    let href = path_to_file_url_string(&path, windows);
    match super::href::parse(&href, None) {
        Some(parsed) => {
            crate::value::js_nanbox_pointer(super::href::new_url_object(&parsed) as i64)
        }
        None => super::parse::throw_invalid_url(&href, None),
    }
}

/// `url.domainToASCII(domain)` (#3059). Node Web-IDL-stringifies the argument
/// (`String(domain)`; a Symbol throws TypeError) and runs the full WHATWG host
/// parser, so a numeric / IPv4-shorthand domain canonicalizes to a dotted-quad
/// IPv4 address (`123` → `"0.0.0.123"`, `0x7f.1` → `"127.0.0.1"`) rather than
/// being treated as a literal label. Unparsable hosts yield `""`.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_domain_to_ascii(input_f64: f64) -> f64 {
    let input = string_from_header(js_url_coerce_string(input_f64));
    if input.chars().any(|c| c.is_ascii_whitespace()) || domain_has_forbidden_char(&input) {
        return create_string_f64("");
    }
    // `whatwg_canonicalize_host` runs IDNA *and* the WHATWG numeric/IPv4 host
    // parser, matching Node's `domainToASCII` exactly (IDN → punycode, numeric
    // → IPv4, invalid → None → ""). It supersedes the bare `idna::domain_to_ascii`.
    let out = whatwg_canonicalize_host(&input).unwrap_or_default();
    create_string_f64(&out)
}

/// `url.domainToUnicode(domain)` (#3059). Mirrors `domainToASCII`'s coercion
/// and WHATWG host parsing, but returns the Unicode IDN form. For numeric /
/// IPv4-shorthand hosts Node returns the canonical IPv4 address (`123` →
/// `"0.0.0.123"`); for registrable hostnames it returns the decoded Unicode
/// (`xn--mnchen-3ya.de` → `münchen.de`); invalid hosts yield `""`.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_domain_to_unicode(input_f64: f64) -> f64 {
    let input = string_from_header(js_url_coerce_string(input_f64));
    if input.chars().any(|c| c.is_ascii_whitespace()) || domain_has_forbidden_char(&input) {
        return create_string_f64("");
    }
    let out = match whatwg_canonicalize_host(&input) {
        // Out-of-range / unparsable host → "" (matches Node).
        None => String::new(),
        // Numeric / IPv4-shorthand → canonical IPv4 address (Node yields the IP).
        Some(canon) if is_ipv4_host(&canon) => canon,
        // Registrable hostname → Unicode IDN form. IDNA must run on the
        // CANONICALIZED host, not the raw input: `/`, `?`, `#` and `\` terminate
        // the host, so `domainToUnicode("a/b")` is `"a"`. Feeding the raw input to
        // `domain_to_unicode` skipped that truncation and echoed `"a/b"` back.
        // Without the URL engine there is no IDNA: return the canonical host
        // unchanged, as a build without `url-engine` does.
        Some(canon) => super::idna_domain_to_unicode(&canon).unwrap_or(canon),
    };
    create_string_f64(&out)
}

/// WHATWG forbidden host code points that make `domainToASCII` /
/// `domainToUnicode` reject the input outright (Node returns `""`). Note `/`,
/// `?`, `#` and `\` are NOT here — those merely TERMINATE the host, so the prefix
/// is returned. A bracketed IPv6 literal legitimately contains `:`/`[`/`]` and is
/// exempt. Without this, `whatwg_canonicalize_host("a@b")` treated `a@` as
/// userinfo and yielded `"b"` where Node yields `""`.
fn domain_has_forbidden_char(input: &str) -> bool {
    if legacy_is_ipv6_hostname(input) {
        return false;
    }
    input.contains('@')
}

fn null_f64() -> f64 {
    f64::from_bits(crate::value::TAG_NULL)
}

fn bool_f64(value: bool) -> f64 {
    f64::from_bits(if value {
        crate::value::TAG_TRUE
    } else {
        crate::value::TAG_FALSE
    })
}

/// `url.urlToHttpOptions(url)` (#2976). Mirrors Node's shape exactly:
///
/// ```js
/// const options = {
///   __proto__: null,
///   ...url,                 // copy user-added enumerable own props first
///   protocol, hostname, hash, search, pathname,
///   path: `${pathname}${search}`, href,
/// };
/// if (port !== '') options.port = Number(port);
/// if (username || password) options.auth = `${decode(username)}:${decode(password)}`;
/// ```
///
/// Node throws `ERR_INVALID_ARG_TYPE` for non-object input rather than
/// returning an empty object. `auth` is percent-decoded; `port` is numeric.
#[unsafe(no_mangle)]
pub extern "C" fn js_url_to_http_options(url_f64: f64) -> f64 {
    let Some(obj) = object_from_f64(url_f64) else {
        // Node: `if (url == null || typeof url !== 'object')` → ERR_INVALID_ARG_TYPE.
        let message = format!(
            "The \"url\" argument must be of type object. Received {}",
            url_received(url_f64)
        );
        throw_url_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    };

    // Standard URL component names. In Node these live on the URL prototype as
    // getters, so the `...url` spread copies only *user-added* own props. Perry
    // stores them as own fields, so we must skip them when replicating the
    // spread — otherwise we'd duplicate them (out of order) ahead of the fixed set.
    const URL_OWN: &[&str] = &[
        "href",
        "protocol",
        "host",
        "hostname",
        "port",
        "pathname",
        "search",
        "hash",
        "origin",
        "searchParams",
        "username",
        "password",
    ];

    let protocol = object_prop_string(obj, "protocol");
    let hostname = object_prop_string(obj, "hostname");
    let hash = object_prop_string(obj, "hash");
    let search = object_prop_string(obj, "search");
    let pathname = object_prop_string(obj, "pathname");
    let port_s = object_prop_string(obj, "port");
    let href = object_prop_string(obj, "href");
    let username = object_prop_string(obj, "username");
    let password = object_prop_string(obj, "password");
    let path = format!("{}{}", pathname, search);

    let obj_out = js_object_alloc(0, 0);

    // 1) Copy user-added enumerable own props (`...url`) first, in insertion
    //    order, skipping the standard URL component names.
    let keys = crate::object::js_object_keys(obj as *const ObjectHeader);
    let len = unsafe { (*keys).length };
    for i in 0..len {
        let key_f = crate::array::js_array_get_f64(keys, i);
        let key = get_string_content(key_f);
        if URL_OWN.contains(&key.as_str()) {
            continue;
        }
        let val = object_prop_f64(obj, &key);
        let key_ptr = js_string_from_bytes(key.as_ptr(), key.len() as u32);
        crate::object::js_object_set_field_by_name(obj_out, key_ptr, val);
    }

    // 2) Fixed fields, in Node's order.
    set_named(obj_out, "protocol", create_string_f64(&protocol));
    set_named(obj_out, "hostname", create_string_f64(&hostname));
    set_named(obj_out, "hash", create_string_f64(&hash));
    set_named(obj_out, "search", create_string_f64(&search));
    set_named(obj_out, "pathname", create_string_f64(&pathname));
    set_named(obj_out, "path", create_string_f64(&path));
    set_named(obj_out, "href", create_string_f64(&href));

    // 3) Optional numeric `port` when non-empty.
    if !port_s.is_empty()
        && let Ok(p) = port_s.parse::<u32>()
    {
        set_named(obj_out, "port", p as f64);
    }

    // 4) Optional decoded `auth` when userinfo present. Node uses
    //    `decodeURIComponent` on each half (`u%20ser` → `u ser`, `p%40w` → `p@w`).
    if !username.is_empty() || !password.is_empty() {
        let auth = format!("{}:{}", url_decode(&username), url_decode(&password));
        set_named(obj_out, "auth", create_string_f64(&auth));
    }

    crate::value::js_nanbox_pointer(obj_out as i64)
}

/// Set an own property by name on a dynamically-grown object (no fixed key
/// array). Used by `urlToHttpOptions` where the field set is variable.
fn set_named(obj: *mut ObjectHeader, key: &str, value: f64) {
    let key_ptr = js_string_from_bytes(key.as_ptr(), key.len() as u32);
    crate::object::js_object_set_field_by_name(obj, key_ptr, value);
}

/// Node's `Url.prototype.format` on a plain object: its `href` is not read.
fn legacy_format_from_object(value: f64) -> String {
    let scope = crate::gc::RuntimeHandleScope::new();
    let root = scope.root_nanbox_f64(value);
    let raw = |key: &str| {
        object_from_f64(root.get_nanbox_f64())
            .map_or(f64::from_bits(crate::value::TAG_UNDEFINED), |o| {
                object_prop_f64(o, key)
            })
    };
    // Node concatenates the values, so a number (`port: 8`) counts too.
    let some = |key: &str| {
        let value = raw(key);
        if crate::value::js_is_truthy(value) == 0 {
            return None;
        }
        let text = crate::value::js_jsvalue_to_string(value);
        Some(get_string_content(crate::value::js_nanbox_string(
            text as i64,
        )))
    };
    let mut search = some("search");
    if search.is_none() {
        search = Some(legacy_stringify_query(raw("query"))).filter(|query| !query.is_empty());
    }
    legacy_url_format_impl(&LegacyUrl {
        protocol: some("protocol"),
        slashes: Some(crate::value::js_is_truthy(raw("slashes")) != 0),
        auth: some("auth"),
        host: some("host"),
        port: some("port"),
        hostname: some("hostname"),
        hash: some("hash"),
        search,
        query: None,
        pathname: some("pathname"),
    })
}

/// querystring's `stringifyPrimitive`: an object, null or NaN gives "".
fn legacy_query_primitive(value: f64) -> String {
    let primitive = crate::value::JSValue::from_bits(value.to_bits());
    let kept = primitive.is_any_string()
        || primitive.is_bool()
        || primitive.is_bigint()
        || (primitive.is_number() && primitive.to_number().is_finite());
    if !kept {
        return String::new();
    }
    let text = crate::value::js_jsvalue_to_string(value);
    get_string_content(crate::value::js_nanbox_string(text as i64))
}

/// `querystring.stringify` of an object `query`; any other value gives "".
fn legacy_stringify_query(query: f64) -> String {
    let scope = crate::gc::RuntimeHandleScope::new();
    let query = scope.root_nanbox_f64(query);
    let object = || object_from_f64(query.get_nanbox_f64());
    let Some(first) = object() else {
        return String::new();
    };
    let keys = scope.root_raw_mut_ptr(crate::object::js_object_keys(first as *const ObjectHeader));
    let mut parts = Vec::new();
    let len = keys.with_mut_ptr(|keys: *mut ArrayHeader| crate::array::js_array_length(keys));
    for i in 0..len {
        let key = get_string_content(
            keys.with_mut_ptr(|keys: *mut ArrayHeader| crate::array::js_array_get_f64(keys, i)),
        );
        let Some(object) = object() else { break };
        let value = scope.root_nanbox_f64(object_prop_f64(object, &key));
        let name = legacy_querystring_escape(&key);
        let mut push = |value: f64| {
            parts.push(format!(
                "{name}={}",
                legacy_querystring_escape(&legacy_query_primitive(value))
            ));
        };
        if crate::value::js_is_truthy(crate::array::js_array_is_array(value.get_nanbox_f64())) == 0
        {
            push(value.get_nanbox_f64());
            continue;
        }
        let item = |index: u32| {
            object_from_f64(value.get_nanbox_f64())
                .map(|array| array as *mut ArrayHeader)
                // The header of an array that has grown is stale: only the
                // accessor follows it to the present one.
                .filter(|&array| index < crate::array::js_array_length(array))
                .map(|array| crate::array::js_array_get_f64(array, index))
        };
        for index in 0.. {
            let Some(element) = item(index) else { break };
            push(element);
        }
    }
    parts.join("&")
}

#[unsafe(no_mangle)]
pub extern "C" fn js_url_format(value: f64, options: f64) -> f64 {
    let Some(obj) = object_from_f64(value) else {
        let js_value = crate::value::JSValue::from_bits(value.to_bits());
        if js_value.is_any_string() {
            let ptr =
                crate::value::js_get_string_pointer_unified(value) as *mut crate::StringHeader;
            // Node's `url.format(str)` is `Url.parse(str).format()` — it NORMALIZES
            // rather than echoing the input, so `format("http://example.com?")` is
            // `"http://example.com/?"` (note the added root path).
            let s = string_from_header(ptr);
            let parsed = legacy_url_parse_impl(&s, false);
            return create_string_f64(&legacy_url_format_impl(&parsed));
        }
        throw_url_format_invalid_arg();
    };
    // Only a WHATWG `URL` formats from its `href`, and only it reads `options`.
    if !is_url_object_shape(obj) {
        return create_string_f64(&legacy_format_from_object(value));
    }
    let mut href = object_prop_string(obj, "href");
    if let Some(opts) = object_from_f64(options) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let opts = scope.root_raw_mut_ptr(opts);
        // An option that is undefined or null keeps its default; any other
        // value counts by its truth.
        let option = |name: &str, default: bool| {
            let value = opts.with_mut_ptr(|opts: *mut ObjectHeader| object_prop_f64(opts, name));
            let kind = crate::value::JSValue::from_bits(value.to_bits());
            match kind.is_undefined() || kind.is_null() {
                true => default,
                false => crate::value::js_is_truthy(value) != 0,
            }
        };
        let shown = UrlParts {
            fragment: option("fragment", true),
            unicode: option("unicode", false),
            search: option("search", true),
            auth: option("auth", true),
        };
        href = format_whatwg_href(&href, &shown);
    }
    create_string_f64(&href)
}

/// The options of `url.format(URL, options)`.
struct UrlParts {
    fragment: bool,
    unicode: bool,
    search: bool,
    auth: bool,
}

/// `href`, a serialized WHATWG URL, with only the parts `shown` keeps.
fn format_whatwg_href(href: &str, shown: &UrlParts) -> String {
    let (rest, fragment) = href.split_at(href.find('#').unwrap_or(href.len()));
    let (rest, search) = rest.split_at(rest.find('?').unwrap_or(rest.len()));
    let mut out = String::with_capacity(href.len());
    // Only `//` right after the scheme starts an authority.
    match rest.split_once(':') {
        Some((scheme, after)) if after.starts_with("//") => {
            let (authority, path) =
                after[2..].split_at(after[2..].find('/').unwrap_or(after.len() - 2));
            let (auth, host) = authority.split_at(authority.rfind('@').map_or(0, |at| at + 1));
            out.push_str(scheme);
            out.push_str("://");
            if shown.auth {
                out.push_str(auth);
            }
            // The `:` inside the brackets of an IPv6 host is no port.
            let port = host.rfind(':').filter(|&at| !host[at..].contains(']'));
            let (name, port) = host.split_at(port.unwrap_or(host.len()));
            match shown
                .unicode
                .then(|| idna_domain_to_unicode(name))
                .flatten()
            {
                Some(name) if !host.starts_with('[') => out.push_str(&name),
                _ => out.push_str(name),
            }
            out.push_str(port);
            out.push_str(path);
        }
        _ => out.push_str(rest),
    }
    if shown.search {
        out.push_str(search);
    }
    if shown.fragment {
        out.push_str(fragment);
    }
    out
}

const LEGACY_URL_KEYS: [&str; 12] = [
    "protocol", "slashes", "auth", "host", "port", "hostname", "hash", "search", "query",
    "pathname", "path", "href",
];

fn create_legacy_url_object(values: [f64; 12]) -> *mut ObjectHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value_handles = scope.root_nanbox_f64_slice(&values);
    let obj_handle = scope.root_raw_mut_ptr(js_object_alloc(0, LEGACY_URL_KEYS.len() as u32));
    let keys_handle = scope.root_raw_mut_ptr(js_array_alloc(LEGACY_URL_KEYS.len() as u32));
    for (index, key) in LEGACY_URL_KEYS.iter().enumerate() {
        let keys = keys_handle.get_raw_mut_ptr::<crate::array::ArrayHeader>();
        keys_handle.set_raw_mut_ptr(js_array_push_f64(keys, create_string_f64(key)));
        js_object_set_field_f64(
            obj_handle.get_raw_mut_ptr::<ObjectHeader>(),
            index as u32,
            value_handles[index].get_nanbox_f64(),
        );
    }
    let obj = obj_handle.get_raw_mut_ptr::<ObjectHeader>();
    let keys = keys_handle.get_raw_mut_ptr::<crate::array::ArrayHeader>();
    js_object_set_keys(obj, keys);
    obj
}

#[unsafe(no_mangle)]
pub extern "C" fn js_url_legacy_url_new() -> f64 {
    let obj = create_legacy_url_object([
        null_f64(),
        null_f64(),
        null_f64(),
        null_f64(),
        null_f64(),
        null_f64(),
        null_f64(),
        null_f64(),
        null_f64(),
        null_f64(),
        null_f64(),
        null_f64(),
    ]);
    crate::value::js_nanbox_pointer(obj as i64)
}

/// The `query` of `url.parse(s, true)`: node lib/url.js `Url.prototype.parse`
/// calls `querystring.parse(this.query)` (lib/querystring.js), whose result
/// is made with `{ __proto__: null }`. A key seen once holds its decoded
/// String; a repeated key holds an Array of its Strings in order. No query
/// gives the empty object.
fn legacy_query_object(raw: Option<&str>) -> f64 {
    let mut pairs: Vec<(String, Vec<String>)> = Vec::new();
    for part in raw.unwrap_or("").split('&').filter(|p| !p.is_empty()) {
        let (k, v) = part.split_once('=').unwrap_or((part, ""));
        let (k, v) = (url_decode(k), url_decode(v));
        match pairs.iter_mut().find(|(key, _)| *key == k) {
            Some((_, values)) => values.push(v),
            None => pairs.push((k, vec![v])),
        }
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let mut handles = crate::gc::RootedSlice::with_capacity(pairs.len());
    for (_, values) in &pairs {
        let value = if let [one] = &values[..] {
            create_string_f64(one)
        } else {
            let array = scope.root_raw_mut_ptr(js_array_alloc(values.len() as u32));
            for v in values {
                let s = create_string_f64(v);
                let next = array.with_mut_ptr(|a| js_array_push_f64(a, s));
                array.set_raw_mut_ptr(next);
            }
            array.with_const_ptr(|p: *const crate::array::ArrayHeader| {
                crate::value::js_nanbox_pointer(p as i64)
            })
        };
        handles.push(scope.root_nanbox_f64(value));
    }
    let keys: Vec<_> = pairs.iter().map(|(k, _)| k.as_ptr()).collect();
    let lengths: Vec<_> = pairs.iter().map(|(k, _)| k.len()).collect();
    let values: Vec<f64> = handles.iter().map(|h| h.get_nanbox_f64()).collect();
    // SAFETY: one entry per distinct key; the values are rooted above.
    let obj = unsafe {
        crate::object::js_object_alloc_null_proto_entries(
            keys.as_ptr(),
            lengths.as_ptr(),
            values.as_ptr(),
            pairs.len() as u32,
        )
    };
    crate::value::js_nanbox_pointer(obj as i64)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_url_legacy_parse(
    input: f64,
    parse_query_string: f64,
    slashes_denote_host: f64,
) -> f64 {
    if !is_js_string_value(input) {
        throw_invalid_legacy_url_arg(input);
    }
    let s = get_string_content(input);
    let parse_qs = crate::value::js_is_truthy(parse_query_string) != 0;
    let u = legacy_url_parse_impl(&s, crate::value::js_is_truthy(slashes_denote_host) != 0);
    let href = legacy_url_format_impl(&u);

    // `query` is the raw string by default; with `parseQueryString` it is ALWAYS
    // an object (an empty one when there is no search), and `search` is nulled.
    let (search_value, query_value) = if parse_qs {
        (
            opt_string_f64(u.search.clone()),
            legacy_query_object(u.query.as_deref()),
        )
    } else {
        (
            opt_string_f64(u.search.clone()),
            opt_string_f64(u.query.clone()),
        )
    };

    // `path` is pathname + search, and is null only when both are absent.
    let path_value = if u.pathname.is_some() || u.search.is_some() {
        create_string_f64(&format!(
            "{}{}",
            u.pathname.as_deref().unwrap_or(""),
            u.search.as_deref().unwrap_or("")
        ))
    } else {
        null_f64()
    };

    let obj = create_legacy_url_object([
        opt_string_f64(u.protocol.clone()),
        match u.slashes {
            Some(true) => bool_f64(true),
            _ => null_f64(),
        },
        opt_string_f64(u.auth.clone()),
        opt_string_f64(u.host.clone()),
        opt_string_f64(u.port.clone()),
        opt_string_f64(u.hostname.clone()),
        opt_string_f64(u.hash.clone()),
        search_value,
        query_value,
        opt_string_f64(u.pathname.clone()),
        path_value,
        create_string_f64(&href),
    ]);
    crate::value::js_nanbox_pointer(obj as i64)
}

/// `Some("")` is a legitimate value (`file:///a` has `host === ""`), so the
/// empty string is preserved rather than collapsed to null.
fn opt_string_f64(v: Option<String>) -> f64 {
    match v {
        Some(s) => create_string_f64(&s),
        None => null_f64(),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_url_legacy_resolve(from: f64, to: f64) -> f64 {
    if !is_js_string_value(from) {
        throw_invalid_legacy_url_arg(from);
    }
    if !is_js_string_value(to) {
        throw_invalid_legacy_url_arg(to);
    }
    let from_s = get_string_content(from);
    let to_s = get_string_content(to);
    create_string_f64(&legacy_url_resolve_impl(&from_s, &to_s))
}

/// Node's legacy `url.resolve`: `from` need not be absolute, so `parse_url`
/// (which models absolute WHATWG URLs) cannot answer it — `("/a/b", "../c")`
/// came back as `///c`. This is a port of `Url.prototype.resolveObject`'s
/// segment walk: the base's scheme/authority are kept, the relative path
/// replaces the base's last segment, and dot segments are resolved with the
/// `up` counter that lets a relative base climb above its own root
/// (`("a/b", "../../c")` is `../c`) while an absolute one cannot.
fn legacy_url_resolve_impl(from: &str, to: &str) -> String {
    let base = legacy_url_parse_impl(from, false);
    if to.is_empty() {
        return legacy_url_format_impl(&base);
    }
    let rel = legacy_url_parse_impl(to, true);
    // An absolute or protocol-relative target replaces everything but the base
    // protocol.
    if rel.protocol.is_some() {
        return legacy_url_format_impl(&rel);
    }
    if rel.slashes == Some(true) {
        let mut out = rel;
        out.protocol = base.protocol.clone();
        return legacy_url_format_impl(&out);
    }

    let mut out = LegacyUrl {
        protocol: base.protocol.clone(),
        slashes: base.slashes,
        auth: base.auth.clone(),
        host: base.host.clone(),
        port: base.port.clone(),
        hostname: base.hostname.clone(),
        // Node starts the result as a copy of the base, so a `#hash`-only
        // reference keeps the base query; the branches below overwrite it.
        hash: rel.hash.clone(),
        search: base.search.clone(),
        query: base.query.clone(),
        pathname: None,
    };

    let base_path = base.pathname.clone().unwrap_or_default();
    let rel_path = rel.pathname.clone().unwrap_or_default();
    let mut src = legacy_split_segments(&base_path);
    let rel_segs = legacy_split_segments(&rel_path);

    let is_source_abs = base_path.starts_with('/');
    let is_rel_abs = rel.host.is_some() || rel_path.starts_with('/');
    let mut must_end_abs =
        is_rel_abs || is_source_abs || (base.host.is_some() && !rel_path.is_empty());

    if is_rel_abs {
        if let Some(host) = rel.host.clone() {
            if base.host.as_deref() != Some(host.as_str()) {
                out.auth = None;
            }
            out.host = Some(host);
            out.port = rel.port.clone();
        }
        if let Some(hostname) = rel.hostname.clone() {
            if base.hostname.as_deref() != Some(hostname.as_str()) {
                out.auth = None;
            }
            out.hostname = Some(hostname);
        }
        src = rel_segs;
        out.search = rel.search.clone();
        out.query = rel.query.clone();
    } else if !rel_segs.is_empty() {
        src.pop();
        src.extend(rel_segs);
        out.search = rel.search.clone();
        out.query = rel.query.clone();
    } else if rel.search.is_some() {
        // `?q` alone keeps the base path verbatim.
        out.pathname = Some(base_path);
        out.search = rel.search.clone();
        out.query = rel.query.clone();
        return legacy_url_format_impl(&out);
    }

    if src.is_empty() {
        return legacy_url_format_impl(&out);
    }

    let last = src.last().cloned().unwrap_or_default();
    let has_trailing_slash = ((base.host.is_some() || rel.host.is_some() || src.len() > 1)
        && (last == "." || last == ".."))
        || last.is_empty();

    let mut up = 0usize;
    let mut i = src.len();
    while i > 0 {
        i -= 1;
        match src[i].as_str() {
            "." => {
                src.remove(i);
            }
            ".." => {
                src.remove(i);
                up += 1;
            }
            _ if up > 0 => {
                src.remove(i);
                up -= 1;
            }
            _ => {}
        }
    }
    if !must_end_abs {
        while up > 0 {
            src.insert(0, "..".to_string());
            up -= 1;
        }
    }
    if must_end_abs
        && src
            .first()
            .is_some_and(|s| !s.is_empty() && !s.starts_with('/'))
    {
        src.insert(0, String::new());
    }
    if has_trailing_slash && !src.join("/").ends_with('/') {
        src.push(String::new());
    }
    let is_absolute = src
        .first()
        .is_some_and(|s| s.is_empty() || s.starts_with('/'));
    must_end_abs = must_end_abs || (base.host.is_some() && !src.is_empty());
    if must_end_abs && !is_absolute {
        src.insert(0, String::new());
    }
    if !src.is_empty() {
        out.pathname = Some(src.join("/"));
    }
    legacy_url_format_impl(&out)
}

fn legacy_split_segments(path: &str) -> Vec<String> {
    if path.is_empty() {
        Vec::new()
    } else {
        path.split('/').map(str::to_string).collect()
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_url_legacy_resolve_object(from: f64, to: f64) -> f64 {
    let resolved = js_url_legacy_resolve(from, to);
    js_url_legacy_parse(resolved, bool_f64(false), bool_f64(false))
}

// ===========================================================================
// Legacy `url.parse` / `url.format` — a faithful port of Node's `lib/url.js`
// (`Url.prototype.parse` / `Url.prototype.format`). See #6375.
//
// The previous implementation was a hand-rolled approximation layered on the
// generic `parse_url()` helper. It computed the wrong thing structurally rather
// than being a few edge cases off: a plain relative path had its first segment
// stolen as a hostname (`parse("a/b/c").host === "a"`), there were no
// hostless/slashed protocol tables (so `mailto:` grew no auth/host and `file:`
// no empty-string host), IPv6 brackets were never stripped from `hostname`,
// `pathname` was invented as `"/"` for a bare query/hash, and `href` was just
// the input string rather than the result of `format()`.
// ===========================================================================

/// Protocols that never have a hostname.
fn legacy_is_hostless_protocol(p: &str) -> bool {
    matches!(p, "javascript" | "javascript:")
}

/// Protocols that always carry a `//`.
fn legacy_is_slashed_protocol(p: &str) -> bool {
    matches!(
        p,
        "http"
            | "http:"
            | "https"
            | "https:"
            | "ftp"
            | "ftp:"
            | "gopher"
            | "gopher:"
            | "file"
            | "file:"
            | "ws"
            | "ws:"
            | "wss"
            | "wss:"
    )
}

/// Node's `unsafeProtocol` — these skip `autoEscapeStr`.
fn legacy_is_unsafe_protocol(p: &str) -> bool {
    matches!(p, "javascript" | "javascript:")
}

#[derive(Default, Clone)]
pub(crate) struct LegacyUrl {
    pub protocol: Option<String>,
    pub slashes: Option<bool>,
    pub auth: Option<String>,
    pub host: Option<String>,
    pub port: Option<String>,
    pub hostname: Option<String>,
    pub hash: Option<String>,
    pub search: Option<String>,
    pub query: Option<String>,
    pub pathname: Option<String>,
}

/// `protocolPattern = /^[a-z0-9.+-]+:/i`
fn legacy_match_protocol(rest: &str) -> Option<String> {
    let b = rest.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as char;
        if c.is_ascii_alphanumeric() || c == '.' || c == '+' || c == '-' {
            i += 1;
        } else {
            break;
        }
    }
    if i > 0 && i < b.len() && b[i] == b':' {
        Some(rest[..=i].to_string())
    } else {
        None
    }
}

/// `hostPattern = /^\/\/[^@/]+@[^@/]+/` — a PREFIX match, not a full match. It
/// only requires one or more non-`@`/`/` chars, an `@`, then at least one more
/// non-`@`/`/` char; anything may follow. (Requiring the tail to be free of `/`
/// wrongly rejected `//user:pass@example.com:8000/foo`, so its authority was
/// never parsed.)
fn legacy_host_pattern(rest: &str) -> bool {
    let Some(after) = rest.strip_prefix("//") else {
        return false;
    };
    let mut user_len = 0usize;
    let mut at: Option<usize> = None;
    for (i, c) in after.char_indices() {
        if c == '@' {
            at = Some(i);
            break;
        }
        if c == '/' {
            return false;
        }
        user_len += 1;
    }
    let Some(at) = at.filter(|_| user_len > 0) else {
        return false;
    };
    matches!(after[at + 1..].chars().next(), Some(c) if c != '@' && c != '/')
}

/// `simplePathPattern = /^(\/\/?(?!\/)[^?\s]*)(\?[^\s]*)?$/`
fn legacy_simple_path(rest: &str) -> Option<(String, Option<String>)> {
    let b = rest.as_bytes();
    if b.is_empty() || b[0] != b'/' {
        return None;
    }
    // `\/\/?(?!\/)` — one or two slashes, never three.
    if b.len() >= 3 && b[1] == b'/' && b[2] == b'/' {
        return None;
    }
    let (p, s) = match rest.find('?') {
        Some(i) => (&rest[..i], Some(rest[i..].to_string())),
        None => (rest, None),
    };
    if p.chars().any(char::is_whitespace) {
        return None;
    }
    if s.as_deref()
        .is_some_and(|v| v.chars().any(char::is_whitespace))
    {
        return None;
    }
    Some((p.to_string(), s))
}

/// Node's `autoEscapeStr` — percent-escape the chars that are never allowed to
/// appear literally in the post-host remainder.
fn legacy_auto_escape(rest: &str) -> String {
    let mut out = String::with_capacity(rest.len());
    for c in rest.chars() {
        match c {
            '\t' => out.push_str("%09"),
            '\n' => out.push_str("%0A"),
            '\r' => out.push_str("%0D"),
            ' ' => out.push_str("%20"),
            '"' => out.push_str("%22"),
            '\'' => out.push_str("%27"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            '\\' => out.push_str("%5C"),
            '^' => out.push_str("%5E"),
            '`' => out.push_str("%60"),
            '{' => out.push_str("%7B"),
            '|' => out.push_str("%7C"),
            '}' => out.push_str("%7D"),
            _ => out.push(c),
        }
    }
    out
}

fn legacy_is_ipv6_hostname(h: &str) -> bool {
    let b = h.as_bytes();
    b.len() >= 2 && b[0] == b'[' && b[b.len() - 1] == b']'
}

/// Node's `parseHost()`: split a trailing `:port` off `host`.
fn legacy_split_port(host: &str) -> (String, Option<String>) {
    // `portPattern = /:[0-9]*$/`
    if let Some(idx) = host.rfind(':') {
        let tail = &host[idx + 1..];
        if tail.chars().all(|c| c.is_ascii_digit()) {
            // A `:` inside an unbracketed IPv6 literal is not a port separator,
            // but Node's regex is applied to `host` as-is; `[::1]:8080` has its
            // colon after the `]`, so this is safe.
            if !(legacy_is_ipv6_hostname(host)) {
                let port = if tail.is_empty() {
                    None
                } else {
                    Some(tail.to_string())
                };
                return (host[..idx].to_string(), port);
            }
        }
    }
    (host.to_string(), None)
}

/// Node's `Url.prototype.parse`.
pub(crate) fn legacy_url_parse_impl(url: &str, slashes_denote_host: bool) -> LegacyUrl {
    let mut u = LegacyUrl::default();
    let chars: Vec<char> = url.chars().collect();

    // One pass: trim surrounding whitespace, fold backslashes to forward slashes
    // (only before the first `?`/`#`), and note whether an `@` / `#` appears.
    let (mut has_hash, mut has_at) = (false, false);
    let (mut start, mut end): (Option<usize>, Option<usize>) = (None, None);
    let mut rest = String::new();
    let mut last_pos = 0usize;
    let (mut in_ws, mut split) = (false, false);
    for (i, &c) in chars.iter().enumerate() {
        let code = c as u32;
        let is_ws = code < 33 || code == 0x00A0 || code == 0xFEFF;
        if start.is_none() {
            if is_ws {
                continue;
            }
            last_pos = i;
            start = Some(i);
        } else if in_ws {
            if !is_ws {
                end = None;
                in_ws = false;
            }
        } else if is_ws {
            end = Some(i);
            in_ws = true;
        }
        if !split {
            match c {
                '@' => has_at = true,
                '#' => {
                    has_hash = true;
                    split = true;
                }
                '?' => split = true,
                '\\' => {
                    if i > last_pos {
                        rest.extend(chars[last_pos..i].iter());
                    }
                    rest.push('/');
                    last_pos = i + 1;
                }
                _ => {}
            }
        } else if !has_hash && c == '#' {
            has_hash = true;
        }
    }
    if let Some(s) = start {
        if last_pos == s {
            rest = match end {
                None => chars[s..].iter().collect(),
                Some(e) => chars[s..e].iter().collect(),
            };
        } else {
            match end {
                None if last_pos < chars.len() => rest.extend(chars[last_pos..].iter()),
                Some(e) if last_pos < e => rest.extend(chars[last_pos..e].iter()),
                _ => {}
            }
        }
    }

    // Fast path: a simple path plus an optional query, no `#` and no `@`.
    if !slashes_denote_host
        && !has_hash
        && !has_at
        && let Some((pathname, search)) = legacy_simple_path(&rest)
    {
        u.pathname = Some(pathname);
        if let Some(s) = search {
            u.query = Some(s[1..].to_string());
            u.search = Some(s);
        }
        return u;
    }

    let proto = legacy_match_protocol(&rest);
    let lower_proto = proto.as_ref().map(|p| p.to_lowercase()).unwrap_or_default();
    if let Some(p) = &proto {
        u.protocol = Some(lower_proto.clone());
        rest = rest[p.len()..].to_string();
    }

    // `user@server` is ALWAYS a hostname, and `//foo/bar` resolves to host=foo —
    // but a bare relative path (`a/b/c`) must NOT have its first segment taken as
    // an authority, which is what the old implementation did.
    let mut slashes = false;
    if slashes_denote_host || proto.is_some() || legacy_host_pattern(&rest) {
        slashes = rest.starts_with("//");
        if slashes && !legacy_is_hostless_protocol(&lower_proto) {
            rest = rest[2..].to_string();
            u.slashes = Some(true);
        }
    }

    if !legacy_is_hostless_protocol(&lower_proto)
        && (slashes || (proto.is_some() && !legacy_is_slashed_protocol(&lower_proto)))
    {
        // The first `/`, `?` or `#` ends the host. A `@` moves the auth boundary
        // (and clears any earlier non-host char), so `http://a@b@c/` is auth=`a@b`.
        let rb: Vec<char> = rest.chars().collect();
        let (mut host_end, mut at_sign, mut non_host): (
            Option<usize>,
            Option<usize>,
            Option<usize>,
        ) = (None, None, None);
        for (i, &c) in rb.iter().enumerate() {
            match c {
                '\t' | '\n' | '\r' | ' ' | '"' | '%' | '\'' | ';' | '<' | '>' | '\\' | '^'
                | '`' | '{' | '|' | '}' => {
                    if non_host.is_none() {
                        non_host = Some(i);
                    }
                }
                '#' | '/' | '?' => {
                    if non_host.is_none() {
                        non_host = Some(i);
                    }
                    host_end = Some(i);
                }
                '@' => {
                    at_sign = Some(i);
                    non_host = None;
                }
                _ => {}
            }
            if host_end.is_some() {
                break;
            }
        }
        let mut s = 0usize;
        if let Some(at) = at_sign {
            let raw: String = rb[..at].iter().collect();
            u.auth = Some(url_decode(&raw));
            s = at + 1;
        }
        let host_str: String = match non_host {
            None => {
                let h: String = rb[s..].iter().collect();
                rest = String::new();
                h
            }
            Some(nh) => {
                let h: String = rb[s..nh].iter().collect();
                rest = rb[nh..].iter().collect();
                h
            }
        };

        let (hostname, port) = legacy_split_port(&host_str);
        u.port = port;
        let mut hostname = if hostname.len() > 255 {
            String::new()
        } else {
            // Hostnames are always lower case.
            hostname.to_lowercase()
        };
        let ipv6 = legacy_is_ipv6_hostname(&hostname);

        // `host` retains the brackets and the port; `hostname` keeps neither.
        let p = u.port.as_ref().map(|p| format!(":{p}")).unwrap_or_default();
        u.host = Some(format!("{hostname}{p}"));
        if ipv6 {
            hostname = hostname[1..hostname.len() - 1].to_string();
            if !rest.starts_with('/') {
                rest.insert(0, '/');
            }
        }
        u.hostname = Some(hostname);
    }

    if !legacy_is_unsafe_protocol(&lower_proto) {
        rest = legacy_auto_escape(&rest);
    }

    let rb: Vec<char> = rest.chars().collect();
    let (mut question, mut hash_idx): (Option<usize>, Option<usize>) = (None, None);
    for (i, &c) in rb.iter().enumerate() {
        if c == '#' {
            u.hash = Some(rb[i..].iter().collect());
            hash_idx = Some(i);
            break;
        } else if c == '?' && question.is_none() {
            question = Some(i);
        }
    }
    if let Some(q) = question {
        let e = hash_idx.unwrap_or(rb.len());
        u.search = Some(rb[q..e].iter().collect());
        u.query = Some(rb[q + 1..e].iter().collect());
    }
    let use_q = question.is_some() && (hash_idx.is_none() || question < hash_idx);
    match if use_q { question } else { hash_idx } {
        // No `?`/`#` at all — everything left is the pathname.
        None => {
            if !rb.is_empty() {
                u.pathname = Some(rb.iter().collect());
            }
        }
        // A leading `?`/`#` means there IS no pathname (Node leaves it null).
        Some(0) => {}
        Some(f) => u.pathname = Some(rb[..f].iter().collect()),
    }
    // Only a slashed protocol with a real host gets an implied root pathname.
    if legacy_is_slashed_protocol(&lower_proto)
        && u.hostname.as_deref().is_some_and(|h| !h.is_empty())
        && u.pathname.is_none()
    {
        u.pathname = Some("/".to_string());
    }
    u
}

/// Node's `Url.prototype.format`. `href` is THIS, not the raw input string.
pub(crate) fn legacy_url_format_impl(u: &LegacyUrl) -> String {
    let mut auth = u.auth.clone().unwrap_or_default();
    if !auth.is_empty() {
        auth = legacy_escape_auth(&auth);
        auth.push('@');
    }
    let mut protocol = u.protocol.clone().unwrap_or_default();
    let mut pathname = u.pathname.clone().unwrap_or_default();
    let mut hash = u.hash.clone().unwrap_or_default();
    let mut search = u.search.clone().unwrap_or_default();

    let mut host = String::new();
    if let Some(h) = u.host.as_deref().filter(|h| !h.is_empty()) {
        host = format!("{auth}{h}");
    } else if let Some(hn) = u.hostname.as_deref().filter(|h| !h.is_empty()) {
        // A bare IPv6 hostname has to be re-wrapped in brackets.
        let shown = if hn.contains(':') && !legacy_is_ipv6_hostname(hn) {
            format!("[{hn}]")
        } else {
            hn.to_string()
        };
        host = format!("{auth}{shown}");
        if let Some(p) = &u.port {
            host.push(':');
            host.push_str(p);
        }
    }

    if !protocol.is_empty() && !protocol.ends_with(':') {
        protocol.push(':');
    }
    pathname = pathname.replace('#', "%23").replace('?', "%3F");

    // Only the slashed protocols get the `//` — not `mailto:`, `xmpp:`, … unless
    // they had one to begin with.
    if u.slashes == Some(true) || legacy_is_slashed_protocol(&protocol) {
        if u.slashes == Some(true) || !host.is_empty() {
            if !pathname.is_empty() && !pathname.starts_with('/') {
                pathname.insert(0, '/');
            }
            host = format!("//{host}");
        } else if protocol.starts_with("file") {
            host = "//".to_string();
        }
    }

    search = search.replace('#', "%23");
    if !hash.is_empty() && !hash.starts_with('#') {
        hash.insert(0, '#');
    }
    if !search.is_empty() && !search.starts_with('?') {
        search.insert(0, '?');
    }
    format!("{protocol}{host}{pathname}{search}{hash}")
}

/// Node's `noEscapeAuth` set: everything outside it is percent-encoded when the
/// auth section is formatted. An `@` is NOT in the set, so
/// `format(parse("http://a@b@c/"))` is `"http://a%40b@c/"` — the auth is `a@b`
/// but the `@` inside it must be escaped or the href would re-parse differently.
fn legacy_escape_auth(auth: &str) -> String {
    let mut out = String::with_capacity(auth.len());
    for c in auth.chars() {
        let safe = c.is_ascii_alphanumeric()
            || matches!(
                c,
                '-' | '.'
                    | '_'
                    | '~'
                    | '!'
                    | '$'
                    | '&'
                    | '\''
                    | '('
                    | ')'
                    | '*'
                    | '+'
                    | ','
                    | ';'
                    | '='
                    | ':'
            );
        if safe {
            out.push(c);
        } else {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).as_bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        }
    }
    out
}

pub(crate) use crate::module_require::file_url_text::{
    is_js_string_value, path_to_file_url_string, string_from_js_value,
};

#[cfg(test)]
mod tests {
    use crate::module_require::file_url_text::resolve_path_to_file_url_posix;

    fn cwd() -> String {
        crate::path::posix_cwd().trim_end_matches('/').to_string()
    }

    #[test]
    fn path_to_file_url_posix_preserves_relative_trailing_slash() {
        // The expectation reads `current_dir()` here and the resolver reads
        // it again internally — a parallel test that temporarily changes the
        // PROCESS-global cwd (typed_feedback's CurrentDirGuard) can land
        // between the two (#6965). Hold the crate-wide cwd lock.
        let _cwd_lock = crate::test_support::process_cwd_test_lock();
        let cwd = cwd();
        let parent = crate::path::resolve_posix_str("..");

        assert_eq!(
            resolve_path_to_file_url_posix("relative/"),
            format!("{cwd}/relative/")
        );
        assert_eq!(
            resolve_path_to_file_url_posix("relative//"),
            format!("{cwd}/relative/")
        );
        assert_eq!(resolve_path_to_file_url_posix("./"), format!("{cwd}/"));
        // The parent can be the filesystem root, which already ends in '/'.
        assert_eq!(
            resolve_path_to_file_url_posix("../"),
            format!("{}/", parent.trim_end_matches('/'))
        );
    }

    #[test]
    fn path_to_file_url_posix_does_not_add_slash_without_input_slash() {
        // See path_to_file_url_posix_preserves_relative_trailing_slash: the
        // two `current_dir()` reads must not straddle a parallel cwd change
        // (#6965).
        let _cwd_lock = crate::test_support::process_cwd_test_lock();
        let cwd = cwd();

        assert_eq!(
            resolve_path_to_file_url_posix("relative/."),
            format!("{cwd}/relative")
        );
        assert_eq!(resolve_path_to_file_url_posix(""), cwd);
    }

    fn str_f64(text: &str) -> f64 {
        let ptr = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
        f64::from_bits(crate::value::JSValue::string_ptr(ptr).bits())
    }

    #[test]
    fn windows_flag_defaults_to_platform() {
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        assert_eq!(super::options_windows_flag(undefined), cfg!(windows));
        // Non-object options behave like a missing options argument.
        assert_eq!(super::options_windows_flag(3.0), cfg!(windows));
    }

    #[test]
    fn explicit_windows_option_wins_over_platform() {
        let obj = crate::object::js_object_alloc(0, 1);
        let key = crate::string::js_string_from_bytes("windows".as_ptr(), 7);
        let obj_f64 = f64::from_bits(crate::value::JSValue::pointer(obj as *const u8).bits());

        crate::object::js_object_set_field_by_name(
            obj,
            key,
            f64::from_bits(crate::value::TAG_FALSE),
        );
        assert!(!super::options_windows_flag(obj_f64));

        crate::object::js_object_set_field_by_name(
            obj,
            key,
            f64::from_bits(crate::value::TAG_TRUE),
        );
        assert!(super::options_windows_flag(obj_f64));

        // `{ windows: undefined }` / `{ windows: null }` fall back to the
        // platform, matching Node's `options?.windows ?? isWindows`.
        crate::object::js_object_set_field_by_name(
            obj,
            key,
            f64::from_bits(crate::value::TAG_UNDEFINED),
        );
        assert_eq!(super::options_windows_flag(obj_f64), cfg!(windows));
        crate::object::js_object_set_field_by_name(
            obj,
            key,
            f64::from_bits(crate::value::TAG_NULL),
        );
        assert_eq!(super::options_windows_flag(obj_f64), cfg!(windows));
    }

    #[cfg(windows)]
    #[test]
    fn file_url_conversions_default_to_win32_on_windows() {
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);

        let path = super::js_url_file_url_to_path(str_f64("file:///C:/tmp/x.txt"), undefined);
        assert_eq!(super::string_from_js_value(path), "C:\\tmp\\x.txt");

        let out = super::js_url_path_to_file_url(str_f64("C:\\tmp\\x.txt"), undefined);
        let obj = crate::url::object_from_f64(out).expect("URL object");
        assert_eq!(
            crate::url::object_prop_string(obj, "href"),
            "file:///C:/tmp/x.txt"
        );

        // Relative inputs resolve against the cwd (Node uses
        // `path.win32.resolve` before building the URL).
        let out = super::js_url_path_to_file_url(str_f64("x.txt"), undefined);
        let obj = crate::url::object_from_f64(out).expect("URL object");
        let href = crate::url::object_prop_string(obj, "href");
        let drive = std::env::current_dir().expect("cwd").to_string_lossy()[..2].to_string();
        assert!(
            href.starts_with(&format!("file:///{drive}/")),
            "href {href:?} does not start with the cwd drive"
        );
        assert!(href.ends_with("/x.txt"), "href {href:?}");
    }

    #[cfg(windows)]
    #[test]
    fn legacy_verbatim_import_meta_url_decodes_as_drive_path() {
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        let path =
            super::js_url_file_url_to_path(str_f64("file:////?/C:/project/bundle.mjs"), undefined);
        assert_eq!(super::string_from_js_value(path), "C:\\project\\bundle.mjs");
    }

    #[cfg(not(windows))]
    #[test]
    fn file_url_conversions_default_to_posix_elsewhere() {
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);

        let path = super::js_url_file_url_to_path(str_f64("file:///tmp/x.txt"), undefined);
        assert_eq!(super::string_from_js_value(path), "/tmp/x.txt");
    }
}
