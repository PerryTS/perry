//! Bun globals shim pack (#6560): `Bun.stringWidth`, `Bun.file`, `Bun.write`,
//! `Bun.stdin` / `Bun.stdout` / `Bun.stderr`, `Bun.hash`, plus the `"bun"`
//! module's `pathToFileURL` / `fileURLToPath` aliases (wired in codegen to the
//! `node:url` implementations).
//!
//! Design notes:
//! - `Bun.file(path)` returns a plain heap object whose async methods
//!   (`text` / `json` / `arrayBuffer` / `exists`) are closure-valued
//!   properties capturing the path, so calls dispatch through the ordinary
//!   dynamic property-call path with no per-class codegen support (same shape
//!   as `readline/promises` interfaces in `node_submodules/fs_promises.rs`).
//!   I/O is performed synchronously at call time and surfaced through an
//!   already-settled Promise (the `fs.promises` shims do the same).
//! - `.size` / `.type` are data properties computed at `Bun.file()` time
//!   (Bun stats lazily on access; a fresh handle — the common pattern —
//!   observes identical values).
//! - `Bun.stdin` builds a fresh BunFile-like object per property read
//!   (identity is not preserved across reads; `Bun.stdin.text()` — the
//!   driver-app usage — is unaffected).
//! - `Bun.hash` is Zig-std Wyhash (see `wyhash.rs`) returning a BigInt, so
//!   `.toString(16)` cache keys match bun-run installs.

mod ant;
#[cfg(feature = "bun-cli-utils")]
mod cli_utils;
mod cli_utils_hooks;
#[cfg(not(feature = "bun-cli-utils"))]
mod cli_utils_stub;
mod glob;
mod jsc;
mod platform;
mod plugin;
mod self_global;
mod sleep;
mod spawn;
mod string_width;
mod width_tables;
mod wyhash;

use crate::closure::{
    js_closure_alloc, js_closure_get_capture_f64, js_closure_set_capture_f64, ClosureHeader,
    JsFunctionInfo,
};
use crate::node_submodules::fs_promises::string_header_to_string;
use crate::object::{
    js_object_alloc, js_object_get_field_by_name_f64, js_object_set_field_by_name,
};
use crate::string::{js_string_from_bytes, StringHeader};
use crate::value::{js_jsvalue_to_string, JSValue};
use std::io::Write;

pub use ant::{js_bun_ant_get_peer_pid, js_bun_ant_get_peer_uid, js_bun_ant_memory_pressure_level};
#[cfg(feature = "bun-cli-utils")]
pub use cli_utils::*;
// The members the always-live runtime reaches go through slots the
// `bun-cli-utils` install fills; see `cli_utils_hooks`.
#[cfg(feature = "bun-cli-utils")]
pub(crate) use cli_utils_hooks::install as install_cli_utils;
pub(crate) use cli_utils_hooks::toml_parse_result;
pub use cli_utils_hooks::{
    decorate_bun_hash, js_bun_jsonl, js_bun_semver, js_bun_toml, js_bun_yaml,
};
#[cfg(not(feature = "bun-cli-utils"))]
pub use cli_utils_stub::*;
pub use glob::js_bun_glob_new;
pub use jsc::js_bun_jsc_heap_stats;
pub use platform::{js_bun_platform_enabled, js_set_bun_platform};
pub use plugin::{decorate_bun_plugin, js_bun_plugin};
pub use sleep::{js_bun_sleep, js_bun_sleep_sync};
pub use spawn::{js_bun_spawn, js_bun_terminal_new};
pub use string_width::bun_string_width;
pub use wyhash::wyhash;

const BUN_FILE_PATH_KEY: &[u8] = b"__perryBunFilePath";
const BUN_STD_FD_KEY: &[u8] = b"__perryBunStdFd";

// ---------------------------------------------------------------------------
// Small value helpers (same shapes as node_submodules/fs_promises.rs)
// ---------------------------------------------------------------------------

fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn bool_value(value: bool) -> f64 {
    f64::from_bits(JSValue::bool(value).bits())
}

fn boxed_str(bytes: &[u8]) -> f64 {
    let ptr = js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}
use crate::builtin_value_support::key_ptr;

fn promise_value(value: f64) -> f64 {
    let promise = crate::promise::js_promise_new();
    crate::promise::js_promise_resolve(promise, value);
    f64::from_bits(JSValue::pointer(promise as *const u8).bits())
}

fn promise_rejected(reason: f64) -> f64 {
    let promise = crate::promise::js_promise_rejected(reason);
    f64::from_bits(JSValue::pointer(promise as *const u8).bits())
}

fn value_to_string(value: f64) -> String {
    string_header_to_string(js_jsvalue_to_string(value) as *const StringHeader)
}

fn is_undefined_or_null(value: f64) -> bool {
    let js = JSValue::from_bits(value.to_bits());
    js.is_undefined() || js.is_null()
}

fn is_string_value(value: f64) -> bool {
    let js = JSValue::from_bits(value.to_bits());
    js.is_string() || js.is_short_string()
}

fn bun_path_from_value(value: f64) -> Result<String, crate::error::CoreError> {
    if let Some(path) =
        unsafe { crate::fs::decode_path_value(value).and_then(crate::fs::FsPath::into_utf8) }
    {
        return Ok(path);
    }
    let message = b"Expected file path string, Uint8Array, or file: URL";
    let message = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    let error = crate::error::CoreError::type_error(message);
    Err(error)
}

fn heap_ptr_from_value(value: f64) -> Option<usize> {
    let js = JSValue::from_bits(value.to_bits());
    if !js.is_pointer() {
        return None;
    }
    let addr = js.as_pointer::<u8>() as usize;
    // Reject the whole small-handle band, not just a hand-rolled floor: a
    // fetch/zlib/proxy handle id sits in [0x10000, HANDLE_BAND_MAX) and would be
    // dereferenced as an ObjectHeader here, segfaulting on Linux (#6279).
    if crate::value::addr_class::is_handle_band(addr) {
        None
    } else {
        Some(addr)
    }
}

fn object_field(value: f64, key: &[u8]) -> Option<f64> {
    let obj = heap_ptr_from_value(value)? as *const crate::object::ObjectHeader;
    let field = js_object_get_field_by_name_f64(obj, key_ptr(key));
    if JSValue::from_bits(field.to_bits()).is_undefined() {
        None
    } else {
        Some(field)
    }
}

fn set_field(obj: *mut crate::object::ObjectHeader, key: &[u8], value: f64) {
    js_object_set_field_by_name(obj, key_ptr(key), value);
}

/// A method closure over `info`'s body capturing `capture` in slot 0.
fn bound_method(info: *const JsFunctionInfo, capture: f64) -> f64 {
    let closure = js_closure_alloc(info, 1);
    js_closure_set_capture_f64(closure, 0, capture);
    f64::from_bits(JSValue::pointer(closure as *const u8).bits())
}

fn captured(closure: *const ClosureHeader) -> f64 {
    js_closure_get_capture_f64(closure, 0)
}

extern "C" fn bun_file_brand(_closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    undefined()
}

/// The one record a brand closure carries. Its address, not its code address
/// (which a linker may fold with another trivial body), is the identity.
fn bun_file_brand_info() -> *const JsFunctionInfo {
    crate::fn_info!(bun_file_brand, 0; with_declared(0))
}

/// The value stored under `BUN_FILE_PATH_KEY` / `BUN_STD_FD_KEY`: a closure
/// only this module makes, capturing the path or descriptor. A bare string or
/// number there would let parsed JSON name any file or descriptor.
fn bun_file_brand_value(payload: f64) -> f64 {
    bound_method(bun_file_brand_info(), payload)
}

fn branded_payload(value: f64, key: &[u8]) -> Option<f64> {
    let brand = heap_ptr_from_value(object_field(value, key)?)? as *const ClosureHeader;
    std::ptr::eq(crate::closure::get_valid_info(brand), bun_file_brand_info())
        .then(|| captured(brand))
}

/// The path of a `Bun.file(...)` value, `None` for any other value.
fn bun_file_path(value: f64) -> Option<String> {
    branded_payload(value, BUN_FILE_PATH_KEY).map(value_to_string)
}

/// The descriptor of `Bun.stdin` / `Bun.stdout` / `Bun.stderr`.
fn bun_std_fd(value: f64) -> Option<i32> {
    branded_payload(value, BUN_STD_FD_KEY).map(|fd| fd as i32)
}

/// Bytes for a hash/write payload: string → UTF-8 bytes, TypedArray /
/// DataView → element bytes, ArrayBuffer → backing bytes, BunFile → the
/// referenced file's contents (an I/O error surfaces via the `Err`), other
/// values → their string coercion (lenient, like a JS shim would behave).
fn payload_bytes(value: f64) -> Result<Vec<u8>, crate::error::CoreError> {
    if is_string_value(value) {
        return Ok(value_to_string(value).into_bytes());
    }
    if let Some(bytes) = crate::buffer::bytes::no_gc(|scope| {
        crate::buffer::bytes::bytes(value, scope)
            .ok()
            .map(<[u8]>::to_vec)
    }) {
        return Ok(bytes);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    if let Some(path) = bun_file_path(value.get_nanbox_f64()) {
        return std::fs::read(&path)
            .map_err(|err| unsafe { crate::io_error::fs_error(&err, "open", &path) });
    }
    Ok(value_to_string(value.get_nanbox_f64()).into_bytes())
}

// ---------------------------------------------------------------------------
// Bun.stringWidth
// ---------------------------------------------------------------------------

/// `Bun.stringWidth(input, options?)`. Non-string inputs are string-coerced
/// (Bun does the same: `Bun.stringWidth(123) === 3`).
#[unsafe(no_mangle)]
pub extern "C" fn js_bun_string_width(input: f64, options: f64) -> f64 {
    let text = value_to_string(input);
    let count_ansi = object_field(options, b"countAnsiEscapeCodes")
        .map(|v| crate::value::js_is_truthy(v) != 0)
        .unwrap_or(false);
    let ambiguous_is_narrow = object_field(options, b"ambiguousIsNarrow")
        .map(|v| crate::value::js_is_truthy(v) != 0)
        .unwrap_or(true);
    let cps: Vec<u32> = text.chars().map(u32::from).collect();
    bun_string_width(&cps, count_ansi, ambiguous_is_narrow) as f64
}

// ---------------------------------------------------------------------------
// Bun.hash
// ---------------------------------------------------------------------------

/// `Bun.hash(input, seed?)` — Wyhash64, returns a BigInt. `seed` may be a
/// number or a bigint (Bun accepts both; they hash identically).
#[unsafe(no_mangle)]
pub extern "C" fn js_bun_hash(input: f64, seed: f64) -> f64 {
    let seed = hash_seed(seed);
    let bytes = match payload_bytes(input) {
        Ok(bytes) => bytes,
        // Unreadable BunFile input — hash the empty payload rather than
        // throwing from a sync context (Bun.hash only accepts in-memory
        // payloads in practice).
        Err(_) => Vec::new(),
    };
    let h = wyhash(seed, &bytes);
    let ptr = crate::bigint_hooks::js_bigint_from_u64(h);
    crate::value::js_nanbox_bigint(ptr as i64)
}

fn hash_seed(seed: f64) -> u64 {
    if is_undefined_or_null(seed) {
        return 0;
    }
    if crate::value::js_nanbox_is_bigint(seed) != 0 {
        let ptr = crate::value::js_nanbox_get_bigint(seed) as *const crate::bigint::BigIntHeader;
        if !ptr.is_null() {
            // 1024-bit two's complement; the low limb is the wrapped u64.
            return unsafe { (*ptr).limbs[0] };
        }
        return 0;
    }
    if seed.is_finite() {
        return seed as i64 as u64;
    }
    0
}

// ---------------------------------------------------------------------------
// Bun.file / BunFile methods
// ---------------------------------------------------------------------------

fn mime_type_for_path(path: &str) -> &'static str {
    let ext = path.rsplit('/').next().unwrap_or(path);
    let ext = match ext.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => ext,
        _ => "",
    };
    // Matches Bun's mapping for the common extensions (probed on v1.3.12).
    match ext.to_ascii_lowercase().as_str() {
        "txt" | "text" => "text/plain;charset=utf-8",
        "json" => "application/json;charset=utf-8",
        "js" | "mjs" | "cjs" | "ts" | "mts" | "cts" | "tsx" | "jsx" => {
            "text/javascript;charset=utf-8"
        }
        "html" | "htm" => "text/html;charset=utf-8",
        "css" => "text/css;charset=utf-8",
        "md" => "text/markdown",
        "yml" | "yaml" => "text/yaml",
        "xml" => "application/xml",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "wasm" => "application/wasm",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        _ => "application/octet-stream",
    }
}

fn read_file_or_reject(path: &str) -> Result<Vec<u8>, f64> {
    if let Some(bytes) = crate::embedded::lookup(path) {
        return Ok(bytes.to_vec());
    }
    if crate::embedded::is_virtual_path(path) {
        let error = std::io::Error::new(std::io::ErrorKind::NotFound, "virtual file not found");
        return Err(unsafe { crate::fs::build_fs_error_value(&error, "open", path) });
    }
    std::fs::read(path)
        .map_err(|err| unsafe { crate::fs::build_fs_error_value(&err, "open", path) })
}

/// A `Bun.file(path)` value used as a Fetch body (`new Response(Bun.file(path))`).
pub struct BunFileBody {
    pub path: String,
    /// The file's bytes, or the OS error number its read failed with.
    pub bytes: Result<Vec<u8>, i32>,
    /// The type Bun gives the file's extension.
    pub mime: &'static str,
}

pub fn is_bun_file(value: f64) -> bool {
    branded_payload(value, BUN_FILE_PATH_KEY).is_some()
}

/// `None` for any value that is not a `Bun.file(...)`.
pub fn bun_file_body(value: f64) -> Option<BunFileBody> {
    const ENOENT: i32 = 2;
    let path = bun_file_path(value)?;
    let bytes = if let Some(bytes) = crate::embedded::lookup(&path) {
        Ok(bytes.to_vec())
    } else if crate::embedded::is_virtual_path(&path) {
        Err(ENOENT)
    } else {
        std::fs::read(&path).map_err(|err| err.raw_os_error().unwrap_or(ENOENT))
    };
    let mime = mime_type_for_path(&path);
    Some(BunFileBody { path, bytes, mime })
}

/// The error a failed `Bun.file` body read raises, as Bun reports it: node's
/// fs error for `open` (`ENOENT: no such file or directory, open '<path>'`).
pub fn bun_file_read_error(path: &str, errno: i32) -> f64 {
    let error = std::io::Error::from_raw_os_error(errno);
    unsafe { crate::fs::build_fs_error_value(&error, "open", path) }
}

extern "C" fn bun_file_text(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let path = value_to_string(captured(closure));
    match read_file_or_reject(&path) {
        Ok(bytes) => promise_value(boxed_str(String::from_utf8_lossy(&bytes).as_bytes())),
        Err(err) => promise_rejected(err),
    }
}

extern "C" fn bun_file_json(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let path = value_to_string(captured(closure));
    match read_file_or_reject(&path) {
        Ok(bytes) => json_parse_promise(&bytes),
        Err(err) => promise_rejected(err),
    }
}

extern "C" fn bun_file_array_buffer(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let path = value_to_string(captured(closure));
    match read_file_or_reject(&path) {
        Ok(bytes) => promise_value(array_buffer_from_bytes(&bytes)),
        Err(err) => promise_rejected(err),
    }
}

extern "C" fn bun_file_bytes(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let path = value_to_string(captured(closure));
    match read_file_or_reject(&path) {
        Ok(bytes) => promise_value(uint8_array_from_bytes(&bytes)),
        Err(err) => promise_rejected(err),
    }
}

extern "C" fn bun_file_exists(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let path = value_to_string(captured(closure));
    let exists = if crate::embedded::lookup(&path).is_some() {
        true
    } else if crate::embedded::is_virtual_path(&path) {
        false
    } else {
        std::fs::metadata(&path)
            .map(|metadata| metadata.is_file())
            .unwrap_or(false)
    };
    promise_value(bool_value(exists))
}

fn json_parse_promise(bytes: &[u8]) -> f64 {
    let text = String::from_utf8_lossy(bytes);
    let text_ptr = js_string_from_bytes(text.as_ptr(), text.len() as u32);
    match unsafe { crate::json_hooks::parse_result(text_ptr) } {
        Ok(value) => promise_value(f64::from_bits(value.bits())),
        Err(err) => promise_rejected(err),
    }
}

fn array_buffer_from_bytes(bytes: &[u8]) -> f64 {
    crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::ArrayBuffer, bytes)
}

fn uint8_array_from_bytes(bytes: &[u8]) -> f64 {
    crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::Uint8Array, bytes)
}

/// `Bun.file(path)` — BunFile-like lazy handle.
#[unsafe(no_mangle)]
pub extern "C" fn js_bun_file(path: f64) -> f64 {
    let path_string = match bun_path_from_value(path) {
        Ok(path) => path,
        Err(error) => crate::exception::throw_core(error),
    };
    let path_value = boxed_str(path_string.as_bytes());

    let obj = js_object_alloc(0, 9);
    set_field(obj, BUN_FILE_PATH_KEY, bun_file_brand_value(path_value));
    set_field(obj, b"name", path_value);
    let size = if let Some(bytes) = crate::embedded::lookup(&path_string) {
        bytes.len() as u64
    } else if crate::embedded::is_virtual_path(&path_string) {
        0
    } else {
        std::fs::metadata(&path_string)
            .map(|metadata| metadata.len())
            .unwrap_or(0)
    };
    set_field(obj, b"size", size as f64);
    set_field(
        obj,
        b"type",
        boxed_str(mime_type_for_path(&path_string).as_bytes()),
    );
    set_field(
        obj,
        b"text",
        bound_method(
            crate::fn_info!(bun_file_text, 0; with_declared(0)),
            path_value,
        ),
    );
    set_field(
        obj,
        b"json",
        bound_method(
            crate::fn_info!(bun_file_json, 0; with_declared(0)),
            path_value,
        ),
    );
    set_field(
        obj,
        b"arrayBuffer",
        bound_method(
            crate::fn_info!(bun_file_array_buffer, 0; with_declared(0)),
            path_value,
        ),
    );
    set_field(
        obj,
        b"bytes",
        bound_method(
            crate::fn_info!(bun_file_bytes, 0; with_declared(0)),
            path_value,
        ),
    );
    set_field(
        obj,
        b"exists",
        bound_method(
            crate::fn_info!(bun_file_exists, 0; with_declared(0)),
            path_value,
        ),
    );
    f64::from_bits(JSValue::pointer(obj as *const u8).bits())
}

// ---------------------------------------------------------------------------
// Bun.write
// ---------------------------------------------------------------------------

/// `Bun.write(dest, data)` — resolves with the number of bytes written.
/// `dest`: path string, BunFile, or `Bun.stdout` / `Bun.stderr`.
/// `data`: string, TypedArray/DataView, ArrayBuffer, or BunFile.
/// Parent directories of a path destination are created (Bun parity).
#[unsafe(no_mangle)]
pub extern "C" fn js_bun_write(dest: f64, data: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let dest = scope.root_nanbox_f64(dest);
    let bytes = match payload_bytes(data) {
        Ok(bytes) => bytes,
        Err(err) => return promise_rejected(err.value()),
    };

    // Bun.stdout / Bun.stderr destination.
    if let Some(fd) = bun_std_fd(dest.get_nanbox_f64()) {
        let result = if fd == 2 {
            let mut out = crate::agent_state::stdio::stderr().lock();
            out.write_all(&bytes).and_then(|_| out.flush())
        } else {
            let mut out = crate::agent_state::stdio::stdout().lock();
            out.write_all(&bytes).and_then(|_| out.flush())
        };
        return match result {
            Ok(()) => promise_value(bytes.len() as f64),
            Err(err) => {
                promise_rejected(unsafe { crate::fs::build_fs_error_value(&err, "write", "") })
            }
        };
    }

    // Path (string) or BunFile destination.
    let path = if let Some(path) = bun_file_path(dest.get_nanbox_f64()) {
        path
    } else if let Ok(path) = bun_path_from_value(dest.get_nanbox_f64()) {
        path
    } else {
        let msg = b"Bun.write: destination must be a path, BunFile, or Bun.stdout/stderr";
        let msg_ptr = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
        let err = crate::error::js_typeerror_new(msg_ptr);
        return promise_rejected(f64::from_bits(JSValue::pointer(err as *const u8).bits()));
    };

    if let Some(parent) = std::path::Path::new(&path).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = crate::agent_state::fs::create_dir_all(parent);
        }
    }
    match crate::agent_state::fs::write(&path, &bytes) {
        Ok(()) => promise_value(bytes.len() as f64),
        Err(err) => {
            promise_rejected(unsafe { crate::fs::build_fs_error_value(&err, "open", &path) })
        }
    }
}

// ---------------------------------------------------------------------------
// Bun.stdin / Bun.stdout / Bun.stderr
// ---------------------------------------------------------------------------

extern "C" fn bun_stdin_text(_closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let mut buf = Vec::new();
    match crate::agent_state::stdio::read_stdin_to_end(&mut buf) {
        Ok(_) => promise_value(boxed_str(String::from_utf8_lossy(&buf).as_bytes())),
        Err(err) => promise_rejected(unsafe { crate::fs::build_fs_error_value(&err, "read", "") }),
    }
}

extern "C" fn bun_stdin_json(_closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let mut buf = Vec::new();
    match crate::agent_state::stdio::read_stdin_to_end(&mut buf) {
        Ok(_) => json_parse_promise(&buf),
        Err(err) => promise_rejected(unsafe { crate::fs::build_fs_error_value(&err, "read", "") }),
    }
}

extern "C" fn bun_stdin_array_buffer(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let mut buf = Vec::new();
    match crate::agent_state::stdio::read_stdin_to_end(&mut buf) {
        Ok(_) => promise_value(array_buffer_from_bytes(&buf)),
        Err(err) => promise_rejected(unsafe { crate::fs::build_fs_error_value(&err, "read", "") }),
    }
}

/// `Bun.stdin` — minimal BunFile-like read handle over process stdin.
#[unsafe(no_mangle)]
pub extern "C" fn js_bun_stdin() -> f64 {
    let obj = js_object_alloc(0, 8);
    set_field(obj, BUN_STD_FD_KEY, bun_file_brand_value(0.0));
    set_field(obj, b"size", f64::INFINITY);
    set_field(obj, b"type", boxed_str(b"application/octet-stream"));
    set_field(
        obj,
        b"text",
        bound_method(
            crate::fn_info!(bun_stdin_text, 0; with_declared(0)),
            undefined(),
        ),
    );
    set_field(
        obj,
        b"json",
        bound_method(
            crate::fn_info!(bun_stdin_json, 0; with_declared(0)),
            undefined(),
        ),
    );
    set_field(
        obj,
        b"arrayBuffer",
        bound_method(
            crate::fn_info!(bun_stdin_array_buffer, 0; with_declared(0)),
            undefined(),
        ),
    );
    f64::from_bits(JSValue::pointer(obj as *const u8).bits())
}

fn bun_std_out_like(fd: f64) -> f64 {
    let obj = js_object_alloc(0, 4);
    set_field(obj, BUN_STD_FD_KEY, bun_file_brand_value(fd));
    set_field(obj, b"type", boxed_str(b"application/octet-stream"));
    f64::from_bits(JSValue::pointer(obj as *const u8).bits())
}

/// `Bun.stdout` — write target for `Bun.write(Bun.stdout, ...)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_bun_stdout() -> f64 {
    bun_std_out_like(1.0)
}

/// `Bun.stderr` — write target for `Bun.write(Bun.stderr, ...)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_bun_stderr() -> f64 {
    bun_std_out_like(2.0)
}

/// Explicit failure for Bun surfaces outside Perry's maintained compatibility
/// target. Direct `Bun.<member>(...)` calls lower here instead of degrading to
/// an opaque "value is not a function" error.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_bun_unsupported(member: f64) -> f64 {
    let member = value_to_string(member);
    let message = format!("Bun.{member} is not supported by Perry");
    let message = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::error(message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_bytes_preserves_uint8array_binary_data() {
        let expected = [0, 127, 128, 255];
        let buffer = crate::buffer::js_uint8array_alloc(expected.len() as i32);
        for (i, byte) in expected.iter().enumerate() {
            crate::buffer::js_buffer_set(buffer, i as i32, *byte as i32);
        }
        let value = f64::from_bits(JSValue::pointer(buffer as *const u8).bits());
        assert_eq!(payload_bytes(value).unwrap(), expected);
    }

    fn parse_json(text: &str) -> f64 {
        let text = js_string_from_bytes(text.as_ptr(), text.len() as u32);
        f64::from_bits(
            unsafe { crate::json_hooks::parse_result(text) }
                .unwrap()
                .bits(),
        )
    }

    /// Data cannot pose as a BunFile or a standard stream: only the values
    /// this module makes carry the brand.
    #[test]
    fn json_data_is_never_a_bun_file() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let path = std::env::temp_dir().join(format!("perry-bun-brand-{}.txt", std::process::id()));
        std::fs::write(&path, b"secret").unwrap();
        let path = path.to_str().unwrap();

        let forged = scope.root_nanbox_f64(parse_json(&format!(
            r#"{{"__perryBunFilePath":{path:?},"__perryBunStdFd":1}}"#
        )));
        assert!(bun_file_body(forged.get_nanbox_f64()).is_none());
        assert_eq!(bun_std_fd(forged.get_nanbox_f64()), None);
        assert_eq!(
            payload_bytes(forged.get_nanbox_f64()).unwrap(),
            b"[object Object]"
        );
        js_bun_write(forged.get_nanbox_f64(), boxed_str(b"overwritten"));
        assert_eq!(std::fs::read(path).unwrap(), b"secret");

        let file = scope.root_nanbox_f64(js_bun_file(boxed_str(path.as_bytes())));
        assert_eq!(
            bun_file_body(file.get_nanbox_f64()).unwrap().bytes.unwrap(),
            b"secret"
        );
        assert_eq!(payload_bytes(file.get_nanbox_f64()).unwrap(), b"secret");
        assert_eq!(bun_std_fd(js_bun_stderr()), Some(2));
        std::fs::remove_file(path).unwrap();
    }
}
