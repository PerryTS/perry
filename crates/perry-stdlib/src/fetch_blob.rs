//! Issue #1211: `node:buffer` Blob/File constructors + object-URL
//! registry.  Split out of `fetch.rs` to keep that file under the
//! 2,000-line lint gate.
//!
//! Hand-offs into `fetch.rs`:
//!   - `BLOB_REGISTRY`/`alloc_blob`/`BlobData` (storage + record shape)
//!   - `handle_id` / `handle_to_f64` (handle <-> NaN-boxed f64)
//!   - `string_from_header` (`*StringHeader` → `Option<String>`)
//!   - `TAG_UNDEFINED` constant
//!     All exposed as `pub(crate)` in fetch.rs so this module can build on
//!     the same registry without re-implementing the ABI.

use std::collections::HashMap;
use std::sync::Mutex;

use perry_runtime::string::{StringHeader, js_string_from_bytes};
const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;

use crate::fetch::{
    BLOB_REGISTRY, BlobData, TAG_UNDEFINED, alloc_blob, blob_bytes_clone, handle_id, handle_to_f64,
    string_from_header,
};

// Object URLs: `URL.createObjectURL(blob)` returns a
// `blob:nodedata:<uuid-shaped-id>` URL and `URL.revokeObjectURL(url)` removes it.
// `resolveObjectURL(url)` returns a new Blob of the same bytes (or undefined
// after revoke).  The registry is process-global; entries live until
// `revokeObjectURL` clears them.
//
// Every id in this table is a strong root: Fetch handle ids are recycled once a
// full trace finds them unreachable (`fetch::lifecycle`), and in Node a Blob
// stays alive for as long as an object URL names it. The collector locks this
// table during a full trace, so no site may allocate while holding it.
static OBJECT_URL_REGISTRY: std::sync::LazyLock<Mutex<HashMap<String, usize>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_OBJECT_URL_ID: std::sync::LazyLock<Mutex<u64>> =
    std::sync::LazyLock::new(|| Mutex::new(1));

/// Blob ids some unrevoked object URL still names (see the table's doc).
pub(crate) fn object_url_blob_ids() -> std::collections::HashSet<usize> {
    OBJECT_URL_REGISTRY
        .lock()
        .unwrap()
        .values()
        .copied()
        .collect()
}

/// Does an unrevoked object URL name blob `id`?
pub(crate) fn object_url_names_blob(id: usize) -> bool {
    let urls = OBJECT_URL_REGISTRY.lock().unwrap();
    urls.values().any(|&blob| blob == id)
}

fn throw_invalid_object_url_blob(value: f64) -> ! {
    let message = format!(
        "The \"obj\" argument must be an instance of Blob. Received {}",
        perry_runtime::fs::validate::describe_received(value)
    );
    perry_runtime::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

fn object_url_uuid(n: u64) -> String {
    let group1 = (n >> 32) as u32;
    let group2 = ((n >> 16) & 0xFFFF) as u16;
    let group3 = 0x4000u16 | (n as u16 & 0x0FFF);
    let group4 = 0x8000u16 | ((n >> 12) as u16 & 0x3FFF);
    let group5 = n & 0x0000_FFFF_FFFF_FFFF;
    format!("{group1:08x}-{group2:04x}-{group3:04x}-{group4:04x}-{group5:012x}")
}

/// A copy of a blob of `fs.openAsBlob` or of a `Bun.file`, which are objects of
/// the runtime and not in [`BLOB_REGISTRY`]. Throws the read error of its file.
fn object_blob(value: f64) -> Option<BlobData> {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let rooted = scope.root_nanbox_f64(value);
    let error = match perry_runtime::node_submodules::blob::object_blob_contents(value) {
        Some(Ok((body, content_type))) => return Some(BlobData::blob(body, content_type)),
        Some(Err(error)) => error,
        None => {
            let file = perry_runtime::bun_compat::bun_file_body(rooted.get_nanbox_f64())?;
            match file.bytes {
                Ok(bytes) => {
                    let mut blob = BlobData::blob(bytes, file.mime.to_string());
                    blob.file_name = Some(file.path);
                    return Some(blob);
                }
                Err(errno) => perry_runtime::bun_compat::bun_file_read_error(&file.path, errno),
            }
        }
    };
    perry_runtime::exception::throw_open(error)
}

/// `value`, or a registry copy of it when it is an [`object_blob`].
pub(crate) fn registry_blob(value: f64) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let rooted = scope.root_nanbox_f64(value);
    match object_blob(value) {
        Some(blob) => handle_to_f64(alloc_blob(blob)),
        None => rooted.get_nanbox_f64(),
    }
}

/// Walk the `parts` argument of `new Blob([...])` / `new File([...], name)`.
///
/// Per the WHATWG Blob spec, `parts` is iterated at the TOP level only.
/// Each element is then coerced by [`append_one_blob_part`]: BufferSource
/// (Buffer/Uint8Array/ArrayBuffer) and Blob/File handles contribute their
/// raw bytes, and EVERY other value — including nested arrays, numbers,
/// booleans, null, undefined, and objects — is run through `ToString`
/// (USVString) and UTF-8 encoded. So `new Blob([["a","b"]])` produces
/// `"a,b"` (array `ToString`), not the recursive-flatten `"ab"`.
unsafe fn append_blob_parts(parts: f64, out: &mut Vec<u8>, native_endings: bool) {
    let bits = parts.to_bits();
    let top16 = bits >> 48;
    if top16 == 0x7FFD {
        let addr = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
        // A real heap pointer (array) lives above the synthetic handle band;
        // handle-band ids (blobs/headers/… start at 0x40000) must NOT be read
        // as an ArrayHeader or we dereference a fake pointer.
        if perry_runtime::value::addr_class::is_above_handle_band(addr)
            && !perry_runtime::buffer::is_registered_buffer(addr)
        {
            let arr_ptr = addr as *const perry_runtime::array::ArrayHeader;
            if !arr_ptr.is_null() {
                let gc_header = (arr_ptr as *const u8).sub(perry_runtime::gc::GC_HEADER_SIZE)
                    as *const perry_runtime::gc::GcHeader;
                let obj_type = (*gc_header).obj_type;
                if perry_runtime::gc_type_is_array!(obj_type)
                    || obj_type == perry_runtime::gc::GC_TYPE_LAZY_ARRAY
                {
                    let scope = perry_runtime::gc::RuntimeHandleScope::new();
                    let rooted = scope.root_nanbox_f64(parts);
                    let len = perry_runtime::array::js_array_length(arr_ptr);
                    for i in 0..len {
                        // Reading a part can collect and move the array.
                        let arr_ptr = (rooted.get_nanbox_f64().to_bits() & 0x0000_FFFF_FFFF_FFFF)
                            as *const perry_runtime::array::ArrayHeader;
                        let elem = perry_runtime::array::js_array_get(arr_ptr, i);
                        append_one_blob_part(f64::from_bits(elem.bits()), out, native_endings);
                    }
                    return;
                }
            }
        }
    }
}

/// Coerce ONE Blob part. Recognized binary shapes contribute raw bytes;
/// anything else is stringified via `ToString` and UTF-8 encoded. Does
/// NOT recurse into nested arrays (those stringify like any other value).
unsafe fn append_one_blob_part(part: f64, out: &mut Vec<u8>, native_endings: bool) {
    if let Some(text) = perry_runtime::validators::key_string(part) {
        out.extend_from_slice(text.as_bytes());
        return;
    }
    let bits = part.to_bits();
    let top16 = bits >> 48;
    // A Blob subclass instance keeps its native handle in its backing.
    let native = perry_runtime::object::js_fetch_unwrap_handle(part);
    if (top16 == (perry_runtime::value::HANDLE_TAG >> 48) || native.to_bits() != bits)
        && let Some(body) = blob_bytes_clone(handle_id(native))
    {
        out.extend_from_slice(&body);
        return;
    }
    if top16 == 0x7FFD {
        let addr = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
        // BufferHeader (Buffer / Uint8Array / ArrayBuffer)?
        if perry_runtime::buffer::is_registered_buffer(addr) {
            perry_runtime::buffer::bytes::no_gc(|scope| {
                if let Ok(bytes) = perry_runtime::buffer::bytes::bytes(part, scope) {
                    out.extend_from_slice(bytes);
                }
            });
            return;
        }
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let rooted = scope.root_nanbox_f64(part);
    if let Some(blob) = object_blob(part) {
        out.extend_from_slice(&blob.body);
        return;
    }
    let part = rooted.get_nanbox_f64();
    // Everything else (strings, numbers, booleans, null, undefined, plain
    // objects, nested arrays): ToString → UTF-8. `js_jsvalue_to_string`
    // handles array comma-join, object `toString`, number/bool/null
    // formatting identically to JS `String(x)`.
    // "native" endings (node `getSource`): its line breaks become the
    // platform's; bytes and Blob parts are kept as they are.
    let str_ptr = perry_runtime::value::js_jsvalue_to_string(part) as *const StringHeader;
    if let Some(s) = string_from_header(str_ptr) {
        if native_endings {
            let s = perry_runtime::object::blob_options::blob_native_line_endings(&s);
            out.extend_from_slice(s.as_bytes());
        } else {
            out.extend_from_slice(s.as_bytes());
        }
    }
}

/// Normalize a Blob/File `type` per the WHATWG Blob spec: if every
/// character is in the printable ASCII range U+0020–U+007E it is
/// lowercased; otherwise the type is treated as the empty string.
pub(crate) fn normalize_blob_type(raw: &str) -> String {
    if raw.bytes().all(|b| (0x20..=0x7E).contains(&b)) {
        raw.to_ascii_lowercase()
    } else {
        String::new()
    }
}

/// `ToNumber(value)` for the File `lastModified` option. Numbers and
/// int32s pass through; strings are parsed per JS `Number(string)`
/// (trim, empty -> 0, unparsable -> NaN); booleans/null map to 0/1/0;
/// undefined and other objects -> NaN.
unsafe fn blob_to_number(value: f64) -> f64 {
    let bits = value.to_bits();
    // Heap or inline SSO string (#11519)?
    if let Some(n) =
        perry_runtime::string::with_string_value_bytes(value, |b| match std::str::from_utf8(b) {
            Ok(s) if s.trim().is_empty() => 0.0,
            Ok(s) => s.trim().parse::<f64>().unwrap_or(f64::NAN),
            Err(_) => f64::NAN,
        })
    {
        return n;
    }
    // SSO / non-string: materialize via ToString then parse only if it was
    // a string-like value; otherwise use the numeric coercion of the value.
    let jsval = perry_runtime::value::JSValue::from_bits(bits);
    if jsval.is_short_string() {
        let str_ptr = perry_runtime::value::js_jsvalue_to_string(value) as *const StringHeader;
        if let Some(s) = string_from_header(str_ptr) {
            let t = s.trim();
            if t.is_empty() {
                return 0.0;
            }
            return t.parse::<f64>().unwrap_or(f64::NAN);
        }
    }
    jsval.to_number()
}

/// Coerce a `type`/`name` option that arrives NaN-boxed as f64 into a
/// Rust `String` via `ToString` (USVString). Undefined becomes "".
unsafe fn blob_string_option(value: f64) -> String {
    if value.to_bits() == TAG_UNDEFINED {
        return String::new();
    }
    let str_ptr = perry_runtime::value::js_jsvalue_to_string(value) as *const StringHeader;
    string_from_header(str_ptr).unwrap_or_default()
}

/// `new Blob(parts, { endings, type })` — allocate a Blob handle from the
/// flattened bytes of `parts`. Uses the same handle representation and
/// prototype as `response.blob()`. `endings_native` is the checked
/// `endings` option (`js_blob_options_endings`): true for "native".
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_blob_new(
    parts: f64,
    content_type: f64,
    endings_native: f64,
) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let content_type = scope.root_nanbox_f64(content_type);
    let parts = perry_runtime::object::blob_options::js_blob_parts_sequence(parts);
    let mut body: Vec<u8> = Vec::new();
    append_blob_parts(parts, &mut body, endings_native.to_bits() == TAG_TRUE);
    let type_str = normalize_blob_type(&blob_string_option(content_type.get_nanbox_f64()));
    handle_to_f64(alloc_blob(BlobData::blob(body, type_str)))
}

/// Build a Blob handle from raw bytes supplied by the SEA asset registry.
/// This keeps SEA blobs in the same registry as `new Blob()` and
/// `URL.createObjectURL()`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_blob_from_raw_bytes_v1(
    bytes: *const u8,
    bytes_len: usize,
    content_type: *const u8,
    content_type_len: usize,
) -> f64 {
    let body = if bytes_len == 0 {
        Vec::new()
    } else if bytes.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    } else {
        std::slice::from_raw_parts(bytes, bytes_len).to_vec()
    };
    let raw_type = if content_type_len == 0 || content_type.is_null() {
        String::new()
    } else {
        String::from_utf8_lossy(std::slice::from_raw_parts(content_type, content_type_len))
            .into_owned()
    };
    handle_to_f64(alloc_blob(BlobData::blob(
        body,
        normalize_blob_type(&raw_type),
    )))
}

/// `new File(parts, name, { endings, type, lastModified })` — same registry as
/// Blob, with `name` / `last_modified_ms` populated so
/// the instance's own reads find them. The
/// returned handle is both `instanceof File` and `instanceof Blob` (same
/// registry, distinguished by file metadata). File.prototype inherits the
/// operations installed on Blob.prototype.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_file_new(
    parts: f64,
    name: f64,
    content_type: f64,
    last_modified: f64,
    endings_native: f64,
) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let name = scope.root_nanbox_f64(name);
    let content_type = scope.root_nanbox_f64(content_type);
    let last_modified = scope.root_nanbox_f64(last_modified);
    let parts = perry_runtime::object::blob_options::js_blob_parts_sequence(parts);
    let mut body: Vec<u8> = Vec::new();
    append_blob_parts(parts, &mut body, endings_native.to_bits() == TAG_TRUE);
    // node's order: `type`, then `lastModified`, then `name` (ToString,
    // so a numeric name like `new File(parts, 123)` becomes `"123"`).
    let type_str = normalize_blob_type(&blob_string_option(content_type.get_nanbox_f64()));
    // The codegen passes a bare `f64::NAN` sentinel when the
    // `lastModified` option is ABSENT (use `Date.now()`). A present
    // option arrives NaN-boxed (string/number/bool/etc.) and is coerced
    // via `ToNumber` — distinct bit pattern from the sentinel.
    let lm = if last_modified.get_nanbox_f64().to_bits() == f64::NAN.to_bits() {
        // Cheap stamp: wall clock in ms.  Same source the codegen
        // uses for `Date.now()` so two consecutive `new File()` calls
        // produce a monotonic-ish sequence.
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as f64)
            .unwrap_or(0.0)
    } else {
        blob_to_number(last_modified.get_nanbox_f64())
    };
    let name_str = blob_string_option(name.get_nanbox_f64());
    let data = BlobData {
        props: 0,
        body,
        content_type: type_str,
        file_name: Some(name_str),
        last_modified_ms: Some(lm),
    };
    handle_to_f64(alloc_blob(data))
}

/// `URL.createObjectURL(blob)` — register the Blob handle under a
/// fresh `blob:nodedata:<uuid-shaped-id>` URL and return the URL string.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_url_create_object_url(blob_handle: f64) -> *mut StringHeader {
    let blob_handle = registry_blob(blob_handle);
    let id = handle_id(blob_handle);
    if id == 0 || !BLOB_REGISTRY.lock().unwrap().contains_key(&id) {
        throw_invalid_object_url_blob(blob_handle);
    }
    let url = {
        let mut counter = NEXT_OBJECT_URL_ID.lock().unwrap();
        let n = *counter;
        *counter += 1;
        // Node's published shape is UUID-based. Keep deterministic
        // monotonic identity while matching the visible UUID layout.
        format!("blob:nodedata:{}", object_url_uuid(n))
    };
    OBJECT_URL_REGISTRY.lock().unwrap().insert(url.clone(), id);
    js_string_from_bytes(url.as_ptr(), url.len() as u32)
}

/// `URL.revokeObjectURL(url)` — drop the registry entry, if any.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_url_revoke_object_url(url: f64) {
    let bits = perry_runtime::value::flat_string_bits(url.to_bits());
    if !perry_runtime::value::is_heap_string_bits(bits) {
        return;
    }
    let p = (bits & 0x0000_FFFF_FFFF_FFFF) as *const StringHeader;
    let s = match string_from_header(p) {
        Some(s) => s,
        None => return,
    };
    OBJECT_URL_REGISTRY.lock().unwrap().remove(&s);
}

/// The Blob handle id an unrevoked object URL names, as node's
/// `resolveObjectURL` finds it: node parses the URL and splits its pathname at
/// ':' into `nodedata` and the id, so a query or fragment is not part of the
/// lookup. `fetch()` of a `blob:` URL resolves through the same lookup.
pub(crate) fn object_url_blob_id(url: &str) -> Option<usize> {
    let path = url.strip_prefix("blob:")?;
    let path = path.split(['?', '#']).next().unwrap_or("");
    let mut parts = path.split(':');
    let (Some("nodedata"), Some(id), None) = (parts.next(), parts.next(), parts.next()) else {
        return None;
    };
    let key = format!("blob:nodedata:{id}");
    OBJECT_URL_REGISTRY.lock().unwrap().get(&key).copied()
}

/// `import { resolveObjectURL } from "node:buffer"` (node lib/internal/blob.js
/// `resolveObjectURL`): `url` goes through ToString (`${url}`, so a program
/// `toString` runs), then a `blob:nodedata:<id>` URL whose id is registered
/// gives a NEW Blob of the registered bytes and type each call; anything else
/// (a revoked or unknown id, another scheme) gives `undefined`. The new Blob
/// shares no identity and no own properties with the registered one.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_buffer_resolve_object_url(url: f64) -> f64 {
    let str_ptr = perry_runtime::value::js_jsvalue_to_string(url) as *const StringHeader;
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let Some(s) = string_from_header(str_ptr) else {
        return undefined;
    };
    let id = object_url_blob_id(&s);
    // The id is rooted until revoke, so it cannot have been recycled; check the
    // kind anyway rather than copy whatever handle now owns the number.
    let data = id.and_then(|id| {
        BLOB_REGISTRY
            .lock()
            .unwrap()
            .get(&id)
            .map(|b| BlobData::blob(b.body.clone(), b.content_type.clone()))
    });
    match data {
        Some(data) => handle_to_f64(alloc_blob(data)),
        None => undefined,
    }
}
