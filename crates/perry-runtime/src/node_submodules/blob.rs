//! Blob value construction for `node:stream/consumers` (`blob`) and the
//! Blob-instance method thunks (`text`, `arrayBuffer`, `bytes`, `slice`,
//! `stream`).
//!
//! Extracted from `mod.rs` so the parent module stays under the file-size
//! gate. Pure code movement — no logic changes.

use super::consumers::{
    buffer_from_bytes, bytes_to_array_buffer_value, bytes_to_text_value, bytes_to_uint8_array_value,
};
use super::fs_promises::{promise_rejected, promise_value};
use crate::closure::{js_closure_alloc, js_closure_get_capture_ptr, ClosureHeader};
use crate::iter_result::iterator_result;
use crate::object::{js_object_alloc, js_object_set_field_by_name, ObjectHeader};
use crate::string::{js_string_from_bytes, StringHeader};
use crate::value::bool_value;
use crate::value::JSValue;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
#[cfg(not(unix))]
use std::time::UNIX_EPOCH;

pub(crate) const CLASS_ID_BLOB: u32 = 0xFFFF0026;

#[derive(Clone)]
struct FileBlobState {
    path: String,
    fingerprint: FileBlobFingerprint,
    offset: u64,
    length: u64,
    content_type: String,
}

#[derive(Clone, PartialEq, Eq)]
struct FileBlobFingerprint {
    len: u64,
    is_file: bool,
    is_dir: bool,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    #[cfg(unix)]
    mode: u32,
    #[cfg(unix)]
    mtime: i64,
    #[cfg(unix)]
    mtime_nsec: i64,
    #[cfg(unix)]
    ctime: i64,
    #[cfg(unix)]
    ctime_nsec: i64,
    #[cfg(not(unix))]
    modified_ns: u128,
}

#[derive(Clone, Copy)]
struct FileBlobStreamState {
    blob_id: usize,
    consumed: bool,
}

thread_local! {
    static FILE_BLOBS: RefCell<HashMap<usize, FileBlobState>> = RefCell::new(HashMap::new());
    static NEXT_FILE_BLOB_ID: RefCell<usize> = const { RefCell::new(1) };
    static FILE_BLOB_STREAMS: RefCell<HashMap<usize, FileBlobStreamState>> = RefCell::new(HashMap::new());
    static NEXT_FILE_BLOB_STREAM_ID: RefCell<usize> = const { RefCell::new(1) };
}

fn blob_reader_promise_value(value: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    crate::async_hook_slots::run_provider_completion("BLOBREADER", || {
        promise_value(value.get_nanbox_f64())
    })
}

fn blob_reader_promise_rejected(reason: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let reason = scope.root_nanbox_f64(reason);
    crate::async_hook_slots::run_provider_completion("BLOBREADER", || {
        promise_rejected(reason.get_nanbox_f64())
    })
}

extern "C" fn blob_text_method(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    blob_text_promise(captured_blob_bytes(closure))
}

/// `text()` of a Blob or file-backed Blob: node rejects text longer than
/// `MAX_STRING_LENGTH` with `ERR_STRING_TOO_LONG`.
fn blob_text_promise(bytes: Vec<u8>) -> f64 {
    let text = crate::buffer::utf8_string_or_too_long_error(&bytes);
    drop(bytes);
    match text {
        Ok(text) => blob_reader_promise_value(f64::from_bits(JSValue::string_ptr(text).bits())),
        Err(error) => blob_reader_promise_rejected(error),
    }
}

extern "C" fn blob_array_buffer_method(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let bytes = captured_blob_bytes(closure);
    blob_reader_promise_value(bytes_to_array_buffer_value(&bytes))
}

extern "C" fn blob_bytes_method(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let bytes = captured_blob_bytes(closure);
    blob_reader_promise_value(bytes_to_uint8_array_value(&bytes))
}

extern "C" fn blob_slice_method(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    start: f64,
    end: f64,
    content_type: f64,
) -> f64 {
    let bytes = captured_blob_bytes(closure);
    let len = bytes.len() as i64;
    let normalize = |value: f64, default: i64| -> i64 {
        if value.is_nan() || value.to_bits() == crate::value::TAG_UNDEFINED {
            return default;
        }
        let n = value as i64;
        if n < 0 {
            (len + n).max(0)
        } else {
            n.min(len)
        }
    };
    let lo = normalize(start, 0);
    let hi = normalize(end, len);
    let (lo, hi) = if hi < lo { (lo, lo) } else { (lo, hi) };
    let content_type = string_from_value(content_type).unwrap_or_default();
    blob_value_from_bytes_and_type(&bytes[lo as usize..hi as usize], &content_type)
}

/// The largest chunk of a file blob's stream, as in Node.
const STREAM_CHUNK: u64 = 65536;

/// The web stream of a blob: `pull` captures the blob method's own capture and
/// the position of the next chunk.
fn blob_web_stream(
    pull: *const crate::closure::JsFunctionInfo,
    capture: impl FnOnce(*mut ClosureHeader),
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure = js_closure_alloc(pull, 2);
    capture(closure);
    crate::closure::closure_set_capture_word(closure, 1, 0);
    let closure = scope.root_nanbox_f64(f64::from_bits(JSValue::pointer(closure.cast()).bits()));
    let cancel = file_blob_stream_self_method_value(
        crate::fn_info!(file_blob_stream_undefined_method, 0; with_declared(0)),
    );
    crate::fs::web_byte_stream(closure.get_nanbox_f64(), cancel)
}

/// Move a pull closure's position past its next chunk of a file blob of `length`
/// bytes: the chunk's range, `None` at the end.
fn next_chunk(closure: *const ClosureHeader, length: u64) -> Option<(u64, u64)> {
    let start = js_closure_get_capture_ptr(closure, 1) as u64;
    let end = length.min(start + STREAM_CHUNK);
    crate::closure::closure_set_capture_word(closure.cast_mut(), 1, end as i64);
    (start < end).then_some((start, end))
}

extern "C" fn blob_stream_pull(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    // Node streams a blob held in memory as one chunk.
    let read = js_closure_get_capture_ptr(closure, 1) != 0;
    crate::closure::closure_set_capture_word(closure.cast_mut(), 1, 1);
    let bytes = if read {
        Vec::new()
    } else {
        captured_blob_bytes(closure)
    };
    if bytes.is_empty() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    bytes_to_uint8_array_value(&bytes)
}

extern "C" fn file_blob_stream_pull(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let state = file_blob_state(captured_file_blob_id(closure));
    let Some((start, end)) = next_chunk(closure, state.as_ref().map_or(0, |state| state.length))
    else {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    let state = state.expect("a blob with bytes");
    match read_file_blob_range(&state, start, end) {
        Ok(bytes) => bytes_to_uint8_array_value(&bytes),
        Err(reason) => crate::exception::throw_open(reason),
    }
}

extern "C" fn blob_stream_method(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    if !crate::fs::web_streams_linked() {
        let bytes = captured_blob_bytes(closure);
        return crate::node_stream::js_node_stream_readable_from(bytes_to_uint8_array_value(
            &bytes,
        ));
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let backing = crate::closure::closure_capture_ref(closure, 0);
    let backing = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(backing));
    blob_web_stream(
        crate::fn_info!(blob_stream_pull, 0; with_declared(0)),
        |pull| {
            crate::closure::closure_set_capture_ref(
                pull,
                0,
                backing_ptr(backing.get_nanbox_f64()) as i64,
            )
        },
    )
}

extern "C" fn file_blob_text_method(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    match read_file_blob_bytes(captured_file_blob_id(closure)) {
        Ok(bytes) => blob_text_promise(bytes),
        Err(reason) => blob_reader_promise_rejected(reason),
    }
}

extern "C" fn file_blob_array_buffer_method(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    match read_file_blob_bytes(captured_file_blob_id(closure)) {
        Ok(bytes) => blob_reader_promise_value(bytes_to_array_buffer_value(&bytes)),
        Err(reason) => blob_reader_promise_rejected(reason),
    }
}

extern "C" fn file_blob_bytes_method(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    match read_file_blob_bytes(captured_file_blob_id(closure)) {
        Ok(bytes) => blob_reader_promise_value(bytes_to_uint8_array_value(&bytes)),
        Err(reason) => blob_reader_promise_rejected(reason),
    }
}

extern "C" fn file_blob_slice_method(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    start: f64,
    end: f64,
    content_type: f64,
) -> f64 {
    let id = captured_file_blob_id(closure);
    let Some(state) = file_blob_state(id) else {
        return blob_value_from_bytes_and_type(&[], "");
    };
    let len = state.length as i64;
    let normalize = |value: f64, default: i64| -> i64 {
        if value.is_nan() || value.to_bits() == crate::value::TAG_UNDEFINED {
            return default;
        }
        let n = value as i64;
        if n < 0 {
            (len + n).max(0)
        } else {
            n.min(len)
        }
    };
    let lo = normalize(start, 0);
    let hi = normalize(end, len);
    let (lo, hi) = if hi < lo { (lo, lo) } else { (lo, hi) };
    let content_type = string_from_value(content_type)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let child = FileBlobState {
        path: state.path,
        fingerprint: state.fingerprint,
        offset: state.offset.saturating_add(lo as u64),
        length: (hi - lo) as u64,
        content_type,
    };
    blob_value_from_file_state(child)
}

extern "C" fn file_blob_stream_method(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = captured_file_blob_id(closure);
    if !crate::fs::web_streams_linked() {
        return file_blob_stream_value(id);
    }
    blob_web_stream(
        crate::fn_info!(file_blob_stream_pull, 0; with_declared(0)),
        |pull| crate::closure::closure_set_capture_word(pull, 0, id as i64),
    )
}

extern "C" fn file_blob_stream_get_reader_method(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let stream_id = captured_file_blob_stream_id(closure);
    let obj = js_object_alloc(0, 4);
    set_named_value(
        obj,
        b"read",
        file_blob_stream_method_value(
            crate::fn_info!(file_blob_stream_next_method, 0; with_declared(0)),
            stream_id,
        ),
    );
    set_named_value(
        obj,
        b"releaseLock",
        file_blob_stream_method_value(
            crate::fn_info!(file_blob_stream_undefined_method, 0; with_declared(0)),
            stream_id,
        ),
    );
    set_named_value(
        obj,
        b"cancel",
        file_blob_stream_method_value(
            crate::fn_info!(file_blob_stream_cancel_method, 1; with_declared(1)),
            stream_id,
        ),
    );
    set_named_value(
        obj,
        b"closed",
        promise_value(f64::from_bits(crate::value::TAG_UNDEFINED)),
    );
    object_value(obj)
}

extern "C" fn file_blob_stream_next_method(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    file_blob_stream_next(captured_file_blob_stream_id(closure))
}

extern "C" fn file_blob_stream_return_method(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let stream_id = captured_file_blob_stream_id(closure);
    FILE_BLOB_STREAMS.with(|streams| {
        if let Some(state) = streams.borrow_mut().get_mut(&stream_id) {
            state.consumed = true;
        }
    });
    resolved_iterator_promise(f64::from_bits(crate::value::TAG_UNDEFINED), true)
}

extern "C" fn file_blob_stream_values_method(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    _options: f64,
) -> f64 {
    let _ = closure;
    this.as_f64()
}

extern "C" fn file_blob_stream_async_iterator_method(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    this.as_f64()
}

extern "C" fn file_blob_stream_undefined_method(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

extern "C" fn file_blob_stream_cancel_method(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _reason: f64,
) -> f64 {
    let stream_id = captured_file_blob_stream_id(closure);
    FILE_BLOB_STREAMS.with(|streams| {
        if let Some(state) = streams.borrow_mut().get_mut(&stream_id) {
            state.consumed = true;
        }
    });
    promise_value(f64::from_bits(crate::value::TAG_UNDEFINED))
}

fn captured_file_blob_id(closure: *const ClosureHeader) -> usize {
    js_closure_get_capture_ptr(closure, 0) as usize
}

fn captured_file_blob_stream_id(closure: *const ClosureHeader) -> usize {
    js_closure_get_capture_ptr(closure, 0) as usize
}

fn captured_blob_bytes(closure: *const ClosureHeader) -> Vec<u8> {
    let raw = crate::closure::closure_capture_ref(closure, 0) as usize;
    if raw < 0x10000 || !crate::buffer::is_registered_buffer(raw) {
        return Vec::new();
    }
    crate::buffer::bytes::no_gc(|scope| {
        let value = crate::value::js_nanbox_pointer(raw as i64);
        crate::buffer::bytes::bytes(value, scope)
            .map(<[u8]>::to_vec)
            .unwrap_or_default()
    })
}

fn set_named_value(obj: *mut ObjectHeader, name: &[u8], value: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_nanbox_f64(f64::from_bits(JSValue::pointer(obj.cast()).bits()));
    let value = scope.root_nanbox_f64(value);
    let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(js_string_from_bytes(
        name.as_ptr(),
        name.len() as u32,
    ) as i64));
    let obj_ptr = JSValue::from_bits(obj.get_nanbox_f64().to_bits())
        .as_pointer::<ObjectHeader>()
        .cast_mut();
    let key_ptr = JSValue::from_bits(key.get_nanbox_f64().to_bits()).as_string_ptr();
    js_object_set_field_by_name(obj_ptr, key_ptr, value.get_nanbox_f64());
}

fn object_value(obj: *mut ObjectHeader) -> f64 {
    f64::from_bits(JSValue::pointer(obj as *const u8).bits())
}

fn blob_method_value(info: *const crate::closure::JsFunctionInfo, backing: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let backing = scope.root_nanbox_f64(backing);
    let closure = js_closure_alloc(info, 1);
    crate::closure::closure_set_capture_ref(
        closure,
        0,
        backing_ptr(backing.get_nanbox_f64()) as i64,
    );
    f64::from_bits(JSValue::pointer(closure as *const u8).bits())
}

fn file_blob_method_value(info: *const crate::closure::JsFunctionInfo, id: usize) -> f64 {
    let closure = js_closure_alloc(info, 1);
    crate::closure::closure_set_capture_word(closure, 0, id as i64);
    f64::from_bits(JSValue::pointer(closure as *const u8).bits())
}

fn file_blob_stream_method_value(info: *const crate::closure::JsFunctionInfo, id: usize) -> f64 {
    let closure = js_closure_alloc(info, 1);
    crate::closure::closure_set_capture_word(closure, 0, id as i64);
    f64::from_bits(JSValue::pointer(closure as *const u8).bits())
}

fn file_blob_stream_self_method_value(info: *const crate::closure::JsFunctionInfo) -> f64 {
    let closure = js_closure_alloc(info, 0);
    f64::from_bits(JSValue::pointer(closure as *const u8).bits())
}

/// A blob of this module, which has no `Blob.prototype` behind it.
pub(crate) fn is_blob_object(obj: *const ObjectHeader) -> bool {
    crate::object::js_object_get_class_id(obj) == CLASS_ID_BLOB
}

/// The own key a blob's contents are under. Enumeration, reflection and
/// inspection leave it out (`is_internal_runtime_key_bytes`).
pub(crate) const BLOB_CONTENTS_KEY: &[u8] = b"#<perry:blob-contents>";

extern "C" fn blob_contents(_closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// The one record the closure under [`BLOB_CONTENTS_KEY`] carries: its address
/// tells that closure from any value a program stores there.
fn blob_contents_info() -> *const crate::closure::JsFunctionInfo {
    crate::fn_info!(blob_contents, 0; with_declared(0))
}

/// Record what `blob` holds and return it. `source` is the buffer of its bytes,
/// or the id of its file. A program may replace the methods; this stays.
fn with_blob_contents(blob: f64, source: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let blob = scope.root_nanbox_f64(blob);
    let source = scope.root_nanbox_f64(source);
    let contents = js_closure_alloc(blob_contents_info(), 1);
    crate::closure::js_closure_set_capture_f64(contents, 0, source.get_nanbox_f64());
    set_named_value(
        JSValue::from_bits(blob.get_nanbox_f64().to_bits())
            .as_pointer::<ObjectHeader>()
            .cast_mut(),
        BLOB_CONTENTS_KEY,
        f64::from_bits(JSValue::pointer(contents as *const u8).bits()),
    );
    blob.get_nanbox_f64()
}

/// Whether `value` is a blob the runtime made (`fs.openAsBlob`,
/// `node:stream/consumers`): an object, unlike the Blobs of the fetch registry.
pub fn is_object_blob(value: f64) -> bool {
    let object = JSValue::from_bits(value.to_bits());
    if !object.is_pointer() {
        return false;
    }
    let addr = object.as_pointer::<u8>() as usize;
    unsafe { crate::value::addr_class::try_read_gc_header(addr) }
        .is_some_and(|header| crate::gc_type_is_object!(header.obj_type))
        && is_blob_object(addr as *const ObjectHeader)
}

/// The bytes and the type of an [`is_object_blob`] blob, read now, or the error
/// reading its file raises. `None` for any other value.
pub fn object_blob_contents(value: f64) -> Option<Result<(Vec<u8>, String), f64>> {
    if !is_object_blob(value) {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(value);
    let field = |name: &[u8]| {
        let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let object = JSValue::from_bits(object.get_nanbox_f64().to_bits());
        crate::object::js_object_get_field_by_name_f64(object.as_pointer::<ObjectHeader>(), key)
    };
    // `type` is the public member, as in Node; the bytes are not.
    let content_type = string_from_value(field(b"type")).unwrap_or_default();
    let contents = JSValue::from_bits(field(BLOB_CONTENTS_KEY).to_bits());
    if !contents.is_pointer() {
        return None;
    }
    let contents = contents.as_pointer::<ClosureHeader>();
    if !std::ptr::eq(
        crate::closure::get_valid_info(contents),
        blob_contents_info(),
    ) {
        return None;
    }
    let source = crate::closure::js_closure_get_capture_f64(contents, 0);
    let bytes = if JSValue::from_bits(source.to_bits()).is_pointer() {
        Ok(crate::buffer::bytes::no_gc(|scope| {
            crate::buffer::bytes::bytes(source, scope)
                .map(<[u8]>::to_vec)
                .unwrap_or_default()
        }))
    } else {
        read_file_blob_bytes(source as usize)
    };
    Some(bytes.map(|bytes| (bytes, content_type)))
}

pub(crate) fn blob_value_from_bytes(bytes: &[u8]) -> f64 {
    blob_value_from_bytes_and_type(bytes, "")
}

pub(crate) fn blob_value_from_bytes_and_type(bytes: &[u8], content_type: &str) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let backing = scope.root_nanbox_f64(f64::from_bits(
        JSValue::pointer(buffer_from_bytes(bytes, false, false).cast()).bits(),
    ));
    let content_type = scope.root_nanbox_f64(bytes_to_text_value(content_type.as_bytes()));
    let obj = js_object_alloc(CLASS_ID_BLOB, 7);
    let obj = scope.root_nanbox_f64(f64::from_bits(JSValue::pointer(obj.cast()).bits()));
    let obj_ptr = || {
        JSValue::from_bits(obj.get_nanbox_f64().to_bits())
            .as_pointer::<ObjectHeader>()
            .cast_mut()
    };
    set_named_value(obj_ptr(), b"size", bytes.len() as f64);
    set_named_value(obj_ptr(), b"type", content_type.get_nanbox_f64());
    let text = scope.root_nanbox_f64(blob_method_value(
        crate::fn_info!(blob_text_method, 0; with_declared(0)),
        backing.get_nanbox_f64(),
    ));
    set_named_value(obj_ptr(), b"text", text.get_nanbox_f64());
    let array_buffer = scope.root_nanbox_f64(blob_method_value(
        crate::fn_info!(blob_array_buffer_method, 0; with_declared(0)),
        backing.get_nanbox_f64(),
    ));
    set_named_value(obj_ptr(), b"arrayBuffer", array_buffer.get_nanbox_f64());
    let bytes_method = scope.root_nanbox_f64(blob_method_value(
        crate::fn_info!(blob_bytes_method, 0; with_declared(0)),
        backing.get_nanbox_f64(),
    ));
    set_named_value(obj_ptr(), b"bytes", bytes_method.get_nanbox_f64());
    let slice = scope.root_nanbox_f64(blob_method_value(
        crate::fn_info!(blob_slice_method, 3; with_declared(3)),
        backing.get_nanbox_f64(),
    ));
    set_named_value(obj_ptr(), b"slice", slice.get_nanbox_f64());
    let stream = scope.root_nanbox_f64(blob_method_value(
        crate::fn_info!(blob_stream_method, 0; with_declared(0)),
        backing.get_nanbox_f64(),
    ));
    set_named_value(obj_ptr(), b"stream", stream.get_nanbox_f64());
    with_blob_contents(obj.get_nanbox_f64(), backing.get_nanbox_f64())
}

fn backing_ptr(value: f64) -> *mut crate::buffer::BufferHeader {
    JSValue::from_bits(value.to_bits())
        .as_pointer::<crate::buffer::BufferHeader>()
        .cast_mut()
}

pub(crate) fn blob_value_from_file_path(
    path: &str,
    metadata: &fs::Metadata,
    content_type: String,
) -> f64 {
    blob_value_from_file_state(FileBlobState {
        path: path.to_string(),
        fingerprint: FileBlobFingerprint::from_metadata(metadata),
        offset: 0,
        length: metadata.len(),
        content_type,
    })
}

fn blob_value_from_file_state(state: FileBlobState) -> f64 {
    let size = state.length as f64;
    let content_type = state.content_type.clone();
    let id = register_file_blob_state(state);
    let obj = js_object_alloc(CLASS_ID_BLOB, 7);
    set_named_value(obj, b"size", size);
    set_named_value(obj, b"type", bytes_to_text_value(content_type.as_bytes()));
    set_named_value(
        obj,
        b"text",
        file_blob_method_value(
            crate::fn_info!(file_blob_text_method, 0; with_declared(0)),
            id,
        ),
    );
    set_named_value(
        obj,
        b"arrayBuffer",
        file_blob_method_value(
            crate::fn_info!(file_blob_array_buffer_method, 0; with_declared(0)),
            id,
        ),
    );
    set_named_value(
        obj,
        b"bytes",
        file_blob_method_value(
            crate::fn_info!(file_blob_bytes_method, 0; with_declared(0)),
            id,
        ),
    );
    set_named_value(
        obj,
        b"slice",
        file_blob_method_value(
            crate::fn_info!(file_blob_slice_method, 3; with_declared(3)),
            id,
        ),
    );
    set_named_value(
        obj,
        b"stream",
        file_blob_method_value(
            crate::fn_info!(file_blob_stream_method, 0; with_declared(0)),
            id,
        ),
    );
    with_blob_contents(object_value(obj), id as f64)
}

pub(crate) fn string_from_value(value: f64) -> Option<String> {
    let jsval = JSValue::from_bits(value.to_bits());
    if !jsval.is_any_string() {
        return None;
    }
    let ptr = crate::value::js_get_string_pointer_unified(value) as *const StringHeader;
    if ptr.is_null() || (ptr as usize) < 0x10000 {
        return None;
    }
    unsafe {
        let len = (*ptr).byte_len as usize;
        let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        Some(String::from_utf8_lossy(std::slice::from_raw_parts(data, len)).into_owned())
    }
}

impl FileBlobFingerprint {
    fn from_metadata(metadata: &fs::Metadata) -> Self {
        Self {
            len: metadata.len(),
            is_file: metadata.is_file(),
            is_dir: metadata.is_dir(),
            #[cfg(unix)]
            dev: metadata.dev(),
            #[cfg(unix)]
            ino: metadata.ino(),
            #[cfg(unix)]
            mode: metadata.mode(),
            #[cfg(unix)]
            mtime: metadata.mtime(),
            #[cfg(unix)]
            mtime_nsec: metadata.mtime_nsec(),
            #[cfg(unix)]
            ctime: metadata.ctime(),
            #[cfg(unix)]
            ctime_nsec: metadata.ctime_nsec(),
            #[cfg(not(unix))]
            modified_ns: metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|duration| duration.as_nanos())
                .unwrap_or(0),
        }
    }
}

fn register_file_blob_state(state: FileBlobState) -> usize {
    let id = NEXT_FILE_BLOB_ID.with(|next| {
        let mut next = next.borrow_mut();
        let id = *next;
        *next = next.saturating_add(1).max(1);
        id
    });
    FILE_BLOBS.with(|blobs| {
        blobs.borrow_mut().insert(id, state);
    });
    id
}

fn file_blob_state(id: usize) -> Option<FileBlobState> {
    FILE_BLOBS.with(|blobs| blobs.borrow().get(&id).cloned())
}

fn validate_file_blob_state(state: &FileBlobState) -> Result<(), f64> {
    let metadata = fs::metadata(&state.path).map_err(|_| not_readable_error_value())?;
    if FileBlobFingerprint::from_metadata(&metadata) != state.fingerprint {
        return Err(not_readable_error_value());
    }
    if !metadata.is_file() {
        return Err(not_readable_error_value());
    }
    if crate::agent_state::fs::open_file(&state.path).is_err() {
        return Err(not_readable_error_value());
    }
    Ok(())
}

fn read_file_blob_bytes(id: usize) -> Result<Vec<u8>, f64> {
    let state = file_blob_state(id).ok_or_else(not_readable_error_value)?;
    read_file_blob_range(&state, 0, state.length)
}

/// The bytes from `start` to `end` of the blob, whose file must be unchanged.
fn read_file_blob_range(state: &FileBlobState, start: u64, end: u64) -> Result<Vec<u8>, f64> {
    validate_file_blob_state(state)?;
    let len = usize::try_from(end - start).map_err(|_| not_readable_error_value())?;
    let mut file =
        crate::agent_state::fs::open_file(&state.path).map_err(|_| not_readable_error_value())?;
    file.seek(SeekFrom::Start(state.offset + start))
        .map_err(|_| not_readable_error_value())?;
    let mut bytes = vec![0u8; len];
    file.read_exact(&mut bytes)
        .map_err(|_| not_readable_error_value())?;
    Ok(bytes)
}

fn not_readable_error_value() -> f64 {
    let obj = js_object_alloc(0, 4);
    set_named_value(obj, b"name", bytes_to_text_value(b"NotReadableError"));
    set_named_value(
        obj,
        b"message",
        bytes_to_text_value(b"The blob could not be read"),
    );
    set_named_value(obj, b"code", 0.0);
    set_named_value(obj, b"stack", bytes_to_text_value(b""));
    object_value(obj)
}

fn resolved_iterator_promise(value: f64, done: bool) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let result = iterator_result(value, done);
    let result = scope.root_nanbox_f64(result);
    let promise = crate::promise::js_promise_resolved(result.get_nanbox_f64());
    f64::from_bits(JSValue::pointer(promise as *const u8).bits())
}

fn file_blob_stream_value(blob_id: usize) -> f64 {
    let stream_id = NEXT_FILE_BLOB_STREAM_ID.with(|next| {
        let mut next = next.borrow_mut();
        let id = *next;
        *next = next.saturating_add(1).max(1);
        id
    });
    FILE_BLOB_STREAMS.with(|streams| {
        streams.borrow_mut().insert(
            stream_id,
            FileBlobStreamState {
                blob_id,
                consumed: false,
            },
        );
    });

    let obj = js_object_alloc(0, 8);
    set_named_value(
        obj,
        b"getReader",
        file_blob_stream_method_value(
            crate::fn_info!(file_blob_stream_get_reader_method, 0; with_declared(0)),
            stream_id,
        ),
    );
    set_named_value(
        obj,
        b"next",
        file_blob_stream_method_value(
            crate::fn_info!(file_blob_stream_next_method, 0; with_declared(0)),
            stream_id,
        ),
    );
    set_named_value(
        obj,
        b"return",
        file_blob_stream_method_value(
            crate::fn_info!(file_blob_stream_return_method, 0; with_declared(0)),
            stream_id,
        ),
    );
    set_named_value(
        obj,
        b"values",
        file_blob_stream_self_method_value(
            crate::fn_info!(file_blob_stream_values_method, 1; with_declared(1)),
        ),
    );
    set_named_value(
        obj,
        b"cancel",
        file_blob_stream_method_value(
            crate::fn_info!(file_blob_stream_cancel_method, 1; with_declared(1)),
            stream_id,
        ),
    );
    set_named_value(obj, b"locked", bool_value(false));
    let obj_value = object_value(obj);
    let sym = crate::symbol::well_known_symbol("asyncIterator");
    if !sym.is_null() {
        let sym_value = f64::from_bits(JSValue::pointer(sym as *const u8).bits());
        unsafe {
            crate::symbol::js_object_set_symbol_property(
                obj_value,
                sym_value,
                file_blob_stream_self_method_value(
                    crate::fn_info!(file_blob_stream_async_iterator_method, 0; with_declared(0)),
                ),
            );
        }
    }
    obj_value
}

fn file_blob_stream_next(stream_id: usize) -> f64 {
    let action = FILE_BLOB_STREAMS.with(|streams| {
        let mut streams = streams.borrow_mut();
        let Some(state) = streams.get_mut(&stream_id) else {
            return None;
        };
        if state.consumed {
            return Some((state.blob_id, true));
        }
        state.consumed = true;
        Some((state.blob_id, false))
    });
    let Some((blob_id, already_done)) = action else {
        return resolved_iterator_promise(f64::from_bits(crate::value::TAG_UNDEFINED), true);
    };
    if already_done {
        return resolved_iterator_promise(f64::from_bits(crate::value::TAG_UNDEFINED), true);
    }
    let Some(state) = file_blob_state(blob_id) else {
        return promise_rejected(not_readable_error_value());
    };
    if state.length == 0 {
        return resolved_iterator_promise(f64::from_bits(crate::value::TAG_UNDEFINED), true);
    }
    match read_file_blob_bytes(blob_id) {
        Ok(bytes) => resolved_iterator_promise(bytes_to_uint8_array_value(&bytes), false),
        Err(reason) => promise_rejected(reason),
    }
}
