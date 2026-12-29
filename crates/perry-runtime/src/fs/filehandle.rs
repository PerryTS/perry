//! `fs/promises.FileHandle` — per-method closures + object construction.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicPtr, Ordering};

use crate::closure::ClosureHeader;
use crate::value::bool_value;

use super::*;

thread_local! {
    static READ_LINES_REGISTRY: RefCell<HashMap<usize, ReadLinesState>> =
        RefCell::new(HashMap::new());
    static NEXT_READ_LINES_ID: RefCell<usize> = const { RefCell::new(1) };
    static STREAM_ITER_REGISTRY: RefCell<HashMap<usize, FileHandleStreamIterState>> =
        RefCell::new(HashMap::new());
    static NEXT_STREAM_ITER_ID: RefCell<usize> = const { RefCell::new(1) };
}

#[path = "filehandle_writer.rs"]
mod writer;
pub(crate) use writer::filehandle_writer_impl;

type ReadableWebStreamFactory = unsafe extern "C" fn(f64, f64) -> f64;

static READABLE_WEB_STREAM_FACTORY: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());

/// Called by `perry-stdlib` when `bundled-streams` is linked. The runtime owns
/// FileHandle state and fd reads; stdlib owns Web Streams handle allocation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_filehandle_readable_web_stream_factory(
    f: ReadableWebStreamFactory,
) {
    READABLE_WEB_STREAM_FACTORY.store(f as *mut (), Ordering::Release);
}

struct ReadLinesState {
    lines: Vec<String>,
    /// What stopped the read, given after the lines read before it.
    failure: Option<crate::fs::errors::FsReadFailure>,
    index: usize,
    fd: i32,
    handle: f64,
}

#[derive(Clone)]
struct FileHandleStreamIterState {
    fd: i32,
    handle: f64,
    auto_close: bool,
    position: Option<u64>,
    remaining: Option<u64>,
    chunk_size: usize,
    /// The option of `pull()`, or `undefined`.
    signal: f64,
    started: bool,
    done: bool,
}

pub(crate) fn scan_filehandle_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    READ_LINES_REGISTRY.with(|states| {
        for state in states.borrow_mut().values_mut() {
            visitor.visit_nanbox_f64_slot(&mut state.handle);
        }
    });
    STREAM_ITER_REGISTRY.with(|states| {
        for state in states.borrow_mut().values_mut() {
            visitor.visit_nanbox_f64_slot(&mut state.handle);
            visitor.visit_nanbox_f64_slot(&mut state.signal);
        }
    });
}

pub(crate) unsafe fn build_file_io_result(
    count_name: &str,
    count: f64,
    value_name: &str,
    value: f64,
) -> f64 {
    let obj = crate::object::js_object_alloc(0, 2);
    let set = |name: &str, v: f64| {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        crate::object::js_object_set_field_by_name(obj, key, v);
    };
    set(count_name, count);
    set(value_name, value);
    f64::from_bits(crate::value::JSValue::pointer(obj as *const u8).bits())
}

pub(crate) fn make_filehandle_method(fd: i32, info: *const crate::closure::JsFunctionInfo) -> f64 {
    let closure = crate::closure::js_closure_alloc(info, 1);
    crate::closure::closure_set_capture_word(closure, 0, fd as i64);
    f64::from_bits(crate::value::JSValue::pointer(closure as *const u8).bits())
}

pub(crate) fn make_filehandle_method_with_handle(
    fd: i32,
    handle: f64,
    info: *const crate::closure::JsFunctionInfo,
) -> f64 {
    let closure = crate::closure::js_closure_alloc(info, 2);
    crate::closure::closure_set_capture_word(closure, 0, fd as i64);
    crate::closure::js_closure_set_capture_f64(closure, 1, handle);
    f64::from_bits(crate::value::JSValue::pointer(closure as *const u8).bits())
}

fn make_filehandle_method_with_handle_length(
    fd: i32,
    handle: f64,
    info: *const crate::closure::JsFunctionInfo,
    length: u32,
) -> f64 {
    let closure = crate::closure::js_closure_alloc(info, 2);
    crate::closure::closure_set_capture_word(closure, 0, fd as i64);
    crate::closure::js_closure_set_capture_f64(closure, 1, handle);
    crate::object::set_builtin_closure_length(closure as usize, length);
    f64::from_bits(crate::value::JSValue::pointer(closure as *const u8).bits())
}

pub(crate) fn filehandle_fd(closure: *const ClosureHeader) -> i32 {
    crate::closure::js_closure_get_capture_ptr(closure, 0) as i32
}

fn filehandle_object(closure: *const ClosureHeader) -> Option<f64> {
    if closure.is_null() {
        return None;
    }
    let captures = crate::closure::real_capture_count(unsafe { (*closure).capture_count });
    if captures < 2 {
        return None;
    }
    Some(crate::closure::js_closure_get_capture_f64(closure, 1))
}

fn filehandle_field_fd(handle: f64) -> Option<i32> {
    let ptr = crate::value::js_nanbox_get_pointer(handle);
    if ptr < 0x1000 {
        return None;
    }
    let key = crate::string::js_string_from_bytes(b"fd".as_ptr(), 2);
    let value =
        crate::object::js_object_get_field_by_name(ptr as *const crate::object::ObjectHeader, key);
    let js = crate::value::JSValue::from_bits(value.bits());
    if js.is_number() {
        Some(f64::from_bits(value.bits()) as i32)
    } else {
        None
    }
}

fn set_filehandle_field_fd(handle: f64, fd: i32) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let handle = scope.root_nanbox_f64(handle);
    let key = crate::string::js_string_from_bytes(b"fd".as_ptr(), 2);
    let ptr = crate::value::js_nanbox_get_pointer(handle.get_nanbox_f64());
    if ptr >= 0x1000 {
        crate::object::js_object_set_field_by_name(
            ptr as *mut crate::object::ObjectHeader,
            key,
            fd as f64,
        );
    }
}

fn filehandle_bool_field(handle: f64, name: &[u8]) -> bool {
    if crate::value::js_nanbox_get_pointer(handle) < 0x1000 {
        return false;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let handle = scope.root_nanbox_f64(handle);
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let ptr = crate::value::js_nanbox_get_pointer(handle.get_nanbox_f64());
    let value =
        crate::object::js_object_get_field_by_name(ptr as *const crate::object::ObjectHeader, key);
    value.bits() == crate::value::TAG_TRUE
}

fn set_filehandle_bool_field(handle: f64, name: &[u8], value: bool) {
    if crate::value::js_nanbox_get_pointer(handle) < 0x1000 {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let handle = scope.root_nanbox_f64(handle);
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let ptr = crate::value::js_nanbox_get_pointer(handle.get_nanbox_f64());
    let tag = if value {
        crate::value::TAG_TRUE
    } else {
        crate::value::TAG_FALSE
    };
    crate::object::js_object_set_field_by_name(
        ptr as *mut crate::object::ObjectHeader,
        key,
        f64::from_bits(tag),
    );
}

fn throw_filehandle_invalid_state(message: &str) -> ! {
    crate::fs::validate::throw_error_with_code(message, "ERR_INVALID_STATE")
}

/// Resolve the *live* fd for a FileHandle mutator. The closure captures the
/// original fd at open time (capture 0) and, when available, the handle object
/// (capture 1). After `close()`, `close_filehandle_fd` rewrites the handle's
/// `fd` field to `-1` and removes it from the registry, but the closure still
/// holds the stale numeric fd — so we re-read the live fd from the handle when
/// present (#2752). Returns the live fd, which is `< 0` / unregistered once the
/// handle has been closed.
fn live_filehandle_fd(closure: *const ClosureHeader) -> i32 {
    let fallback = filehandle_fd(closure);
    match filehandle_object(closure) {
        Some(handle) => filehandle_field_fd(handle).unwrap_or(fallback),
        None => fallback,
    }
}

/// `Err(EBADF rejection promise)` when the FileHandle is closed / its fd is no
/// longer a live descriptor; `Ok(live_fd)` otherwise. Node rejects FileHandle
/// mutators on a closed handle with `code: "EBADF"` and the matching `syscall`.
fn live_filehandle_fd_or_ebadf(
    closure: *const ClosureHeader,
    syscall: &'static str,
) -> Result<i32, f64> {
    let fd = live_filehandle_fd(closure);
    if fd < 0 || !crate::fs::fd_is_registered(fd) {
        return Err(promise_rejected_fs(
            (crate::fs::validate::ebadf_error(syscall)).value(),
        ));
    }
    Ok(fd)
}

pub(crate) fn close_filehandle_fd(fd: i32, handle: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let handle = scope.root_nanbox_f64(handle);
    if fd >= 0 && crate::fs::fd_is_registered(fd) {
        let _ = js_fs_close_sync(fd as f64);
    }
    set_filehandle_field_fd(handle.get_nanbox_f64(), -1);
}

fn make_read_lines_method(id: usize, info: *const crate::closure::JsFunctionInfo) -> f64 {
    let closure = crate::closure::js_closure_alloc(info, 1);
    crate::closure::closure_set_capture_word(closure, 0, id as i64);
    f64::from_bits(crate::value::JSValue::pointer(closure as *const u8).bits())
}

fn read_lines_id(closure: *const ClosureHeader) -> usize {
    crate::closure::js_closure_get_capture_ptr(closure, 0) as usize
}

fn build_read_lines_step(value: f64, done: bool) -> f64 {
    unsafe {
        crate::iter_result::make_iter_result(
            crate::value::JSValue::from_bits(value.to_bits()),
            done,
        )
    }
}

extern "C" fn read_lines_next_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    let id = read_lines_id(closure);
    let next = READ_LINES_REGISTRY.with(|states| {
        let mut states = states.borrow_mut();
        let state = states.get_mut(&id)?;
        if state.index >= state.lines.len() {
            return states.remove(&id).map(Err);
        }
        let line = state.lines[state.index].clone();
        state.index += 1;
        Some(Ok(line))
    });
    // The close can allocate: it runs with the registry not borrowed.
    let next = match next {
        Some(Err(ended)) => {
            close_filehandle_fd(ended.fd, ended.handle);
            ended.failure.map(Err)
        }
        Some(Ok(line)) => Some(Ok(line)),
        None => None,
    };
    let line = match next {
        Some(Ok(line)) => line,
        // SAFETY: the failure is plain data; the value goes straight to the rejection.
        Some(Err(failure)) => return promise_rejected_fs(unsafe { failure.error_value() }),
        None => {
            return promise_value_fs(build_read_lines_step(
                f64::from_bits(crate::value::TAG_UNDEFINED),
                true,
            ));
        }
    };
    let s = js_string_from_bytes(line.as_ptr(), line.len() as u32);
    let value = f64::from_bits(crate::value::JSValue::string_ptr(s).bits());
    promise_value_fs(build_read_lines_step(value, false))
}

extern "C" fn read_lines_return_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    READ_LINES_REGISTRY.with(|states| {
        states.borrow_mut().remove(&read_lines_id(closure));
    });
    promise_value_fs(build_read_lines_step(
        f64::from_bits(crate::value::TAG_UNDEFINED),
        true,
    ))
}

extern "C" fn read_lines_close_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    READ_LINES_REGISTRY.with(|states| {
        states.borrow_mut().remove(&read_lines_id(closure));
    });
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

extern "C" fn read_lines_iterator_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    f64::from_bits(crate::closure::js_closure_get_capture_ptr(closure, 0) as u64)
}

fn install_read_lines_async_iterator(target: f64, iterator: f64) {
    let async_iterator = crate::symbol::well_known_symbol("asyncIterator");
    if async_iterator.is_null() {
        return;
    }
    let closure = crate::closure::js_closure_alloc(
        crate::fn_info!(read_lines_iterator_impl, 0; with_declared(0)),
        1,
    );
    crate::closure::js_closure_set_capture_ptr(closure, 0, iterator.to_bits() as i64);
    let closure_value = f64::from_bits(crate::value::JSValue::pointer(closure as *const u8).bits());
    let symbol_value =
        f64::from_bits(crate::value::JSValue::pointer(async_iterator as *const u8).bits());
    unsafe {
        crate::symbol::js_object_set_symbol_property(target, symbol_value, closure_value);
    }
}

fn install_filehandle_async_dispose(handle: f64, method: f64) {
    let async_dispose = crate::symbol::well_known_symbol("asyncDispose");
    if async_dispose.is_null() {
        return;
    }
    let symbol_value =
        f64::from_bits(crate::value::JSValue::pointer(async_dispose as *const u8).bits());
    unsafe {
        crate::symbol::js_object_set_symbol_property(handle, symbol_value, method);
    }
}

const FILEHANDLE_LOCKED: &[u8] = b"__perry_filehandle_locked";

fn make_filehandle_webstream_callback(
    fd: i32,
    handle: f64,
    auto_close: bool,
    info: *const crate::closure::JsFunctionInfo,
) -> f64 {
    let closure = crate::closure::js_closure_alloc(info, 3);
    crate::closure::closure_set_capture_word(closure, 0, fd as i64);
    crate::closure::js_closure_set_capture_f64(closure, 1, handle);
    crate::closure::closure_set_capture_word(closure, 2, if auto_close { 1 } else { 0 });
    f64::from_bits(crate::value::JSValue::pointer(closure as *const u8).bits())
}

fn webstream_handle(closure: *const ClosureHeader) -> f64 {
    crate::closure::js_closure_get_capture_f64(closure, 1)
}

fn webstream_auto_close(closure: *const ClosureHeader) -> bool {
    crate::closure::js_closure_get_capture_ptr(closure, 2) != 0
}

fn allocate_uint8array_chunk(bytes: &[u8]) -> f64 {
    crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::Uint8Array, bytes)
}

fn read_filehandle_webstream_chunk(fd: i32) -> Option<Vec<u8>> {
    FD_REGISTRY.with(|r| {
        let mut reg = r.borrow_mut();
        let file = reg.get_mut(&fd)?;
        let mut bytes = vec![0u8; 16 * 1024];
        match file.read(&mut bytes) {
            Ok(0) | Err(_) => None,
            Ok(n) => {
                bytes.truncate(n);
                Some(bytes)
            }
        }
    })
}

extern "C" fn filehandle_webstream_pull_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let handle = webstream_handle(closure);
    let fallback_fd = filehandle_fd(closure);
    let fd = filehandle_field_fd(handle).unwrap_or(fallback_fd);
    if fd < 0 || !fd_is_registered(fd) {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    if let Some(bytes) = read_filehandle_webstream_chunk(fd) {
        return allocate_uint8array_chunk(&bytes);
    }
    if webstream_auto_close(closure) {
        close_filehandle_fd(fd, handle);
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

extern "C" fn filehandle_webstream_cancel_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _reason: f64,
) -> f64 {
    let handle = webstream_handle(closure);
    let fallback_fd = filehandle_fd(closure);
    let fd = filehandle_field_fd(handle).unwrap_or(fallback_fd);
    if webstream_auto_close(closure) {
        close_filehandle_fd(fd, handle);
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn readable_webstream_auto_close(options: f64) -> bool {
    crate::fs::validate::validate_object_options("options", options);
    let auto_close_value = unsafe { options_field_value(options, b"autoClose") };
    let Some(value) = auto_close_value else {
        return false;
    };
    let js = crate::value::JSValue::from_bits(value.bits());
    if js.is_bool() {
        return js.as_bool();
    }
    let message = format!(
        "The \"options.autoClose\" argument must be of type boolean. Received {}",
        crate::fs::validate::describe_received(f64::from_bits(value.bits()))
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

pub(crate) extern "C" fn filehandle_readable_web_stream_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    options: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let fallback_fd = filehandle_fd(closure);
    let handle = scope.root_nanbox_f64(filehandle_object(closure).unwrap_or(undefined_value()));
    let fd = filehandle_field_fd(handle.get_nanbox_f64()).unwrap_or(fallback_fd);
    if fd < 0 || !fd_is_registered(fd) {
        throw_filehandle_invalid_state("Invalid state: The FileHandle is closed");
    }
    throw_if_locked(handle.get_nanbox_f64());
    set_filehandle_bool_field(handle.get_nanbox_f64(), FILEHANDLE_LOCKED, true);
    let auto_close = readable_webstream_auto_close(options.get_nanbox_f64());
    if !web_streams_linked() {
        throw_filehandle_invalid_state("Invalid state: ReadableStream is unavailable");
    }
    let pull = scope.root_nanbox_f64(make_filehandle_webstream_callback(
        fd,
        handle.get_nanbox_f64(),
        auto_close,
        crate::fn_info!(filehandle_webstream_pull_impl, 0; with_declared(0)),
    ));
    let cancel = make_filehandle_webstream_callback(
        fd,
        handle.get_nanbox_f64(),
        auto_close,
        crate::fn_info!(filehandle_webstream_cancel_impl, 1; with_declared(1)),
    );
    web_byte_stream(pull.get_nanbox_f64(), cancel)
}

/// Whether the program links stdlib's web streams.
pub(crate) fn web_streams_linked() -> bool {
    !READABLE_WEB_STREAM_FACTORY
        .load(Ordering::Acquire)
        .is_null()
}

/// A web byte stream over native callbacks: each `pull` call returns the next
/// `Uint8Array`, `undefined` at the end, or throws. Needs [`web_streams_linked`].
pub(crate) fn web_byte_stream(pull: f64, cancel: f64) -> f64 {
    let raw = READABLE_WEB_STREAM_FACTORY.load(Ordering::Acquire);
    assert!(!raw.is_null(), "web streams are linked");
    // NOT-A-JS-BODY: a native Rust helper registered by another crate.
    let factory: ReadableWebStreamFactory = unsafe { std::mem::transmute(raw) };
    unsafe { factory(pull, cancel) }
}

fn undefined_value() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn boxed_ptr(ptr: *const u8) -> f64 {
    f64::from_bits(crate::value::JSValue::pointer(ptr).bits())
}

fn install_symbol_method(target: f64, short_name: &str, method: f64) {
    let symbol = crate::symbol::well_known_symbol(short_name);
    if symbol.is_null() {
        return;
    }
    let symbol_value = boxed_ptr(symbol as *const u8);
    unsafe {
        crate::symbol::js_object_set_symbol_property(target, symbol_value, method);
    }
}

fn object_set_field(obj: *mut crate::object::ObjectHeader, name: &str, value: f64) {
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    crate::object::js_object_set_field_by_name(obj, key, value);
}

fn options_bool_field_checked(options: f64, field: &[u8], display: &str, default: bool) -> bool {
    let Some(value) = (unsafe { options_field_value(options, field) }) else {
        return default;
    };
    let js = crate::value::JSValue::from_bits(value.bits());
    if js.is_bool() {
        return js.as_bool();
    }
    let message = format!(
        "The \"{}\" property must be of type boolean. Received {}",
        display,
        crate::fs::validate::describe_received(f64::from_bits(value.bits()))
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

/// An integer option of `writer()` and `pull()`: `None` when it is absent or
/// the `-1` that stands for it.
fn options_integer_field(options: f64, field: &[u8], display: &str, min: f64) -> Option<u64> {
    let value = f64::from_bits(unsafe { options_field_value(options, field) }?.bits());
    let js = crate::value::JSValue::from_bits(value.to_bits());
    if js.is_undefined() || (js.is_number() && js.as_number() == -1.0) {
        return None;
    }
    let max = 9_007_199_254_740_991.0;
    Some(crate::validators::validate_integer(value, display, min, max) as u64)
}

struct HandleStreamOptions {
    auto_close: bool,
    start: Option<u64>,
    limit: Option<u64>,
    chunk_size: usize,
}

fn parse_stream_iter_options(options: f64) -> HandleStreamOptions {
    crate::fs::validate::validate_object_options("options", options);
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let o = || options.get_nanbox_f64();
    let chunk_size = unsafe { options_field_value(o(), b"chunkSize") };
    HandleStreamOptions {
        auto_close: options_bool_field_checked(o(), b"autoClose", "options.autoClose", false),
        start: options_integer_field(o(), b"start", "options.start", 0.0),
        limit: options_integer_field(o(), b"limit", "options.limit", 1.0),
        chunk_size: match chunk_size.map(|value| f64::from_bits(value.bits())) {
            Some(size) if size.to_bits() != crate::value::TAG_UNDEFINED => {
                let max = 9_007_199_254_740_991.0;
                crate::validators::validate_integer(size, "options.chunkSize", 1.0, max) as usize
            }
            _ => 128 * 1024,
        },
    }
}

/// node's `kLocked`: a writer, an iteration of `pull()` or a web stream has the
/// handle. A web stream keeps it for good.
fn is_handle_locked(handle: f64) -> bool {
    STREAM_ITER_REGISTRY.with(|states| {
        let states = states.borrow();
        let mut reading = states.values().filter(|state| state.started && !state.done);
        reading.any(|state| state.handle.to_bits() == handle.to_bits())
    }) || filehandle_bool_field(handle, FILEHANDLE_LOCKED)
}

fn throw_if_locked(handle: f64) {
    if is_handle_locked(handle) {
        throw_filehandle_invalid_state("Invalid state: The FileHandle is locked");
    }
}

fn next_stream_iter_id() -> usize {
    NEXT_STREAM_ITER_ID.with(|next| {
        let mut next = next.borrow_mut();
        let id = *next;
        *next = next.saturating_add(1);
        id
    })
}

fn stream_iter_method(
    id: usize,
    self_value: f64,
    info: *const crate::closure::JsFunctionInfo,
) -> f64 {
    let closure = crate::closure::js_closure_alloc(info, 2);
    crate::closure::closure_set_capture_word(closure, 0, id as i64);
    crate::closure::js_closure_set_capture_f64(closure, 1, self_value);
    boxed_ptr(closure as *const u8)
}

fn stream_iter_id(closure: *const ClosureHeader) -> usize {
    crate::closure::js_closure_get_capture_ptr(closure, 0) as usize
}

fn stream_iter_self(closure: *const ClosureHeader) -> f64 {
    crate::closure::js_closure_get_capture_f64(closure, 1)
}

fn signal_reason(signal: f64) -> f64 {
    crate::event_target_hook_slots::abort_signal_ptr_from_value(signal)
        .map_or(undefined_value(), |signal| {
            crate::event_target_hook_slots::js_abort_signal_reason(signal)
        })
}

fn build_chunk_batch(bytes: &[u8]) -> f64 {
    let chunk = allocate_uint8array_chunk(bytes);
    let arr = crate::array::js_array_alloc(1);
    let arr = crate::array::js_array_push_f64(arr, chunk);
    boxed_ptr(arr as *const u8)
}

fn maybe_close_iter_handle(close: Option<(i32, f64)>) {
    if let Some((fd, handle)) = close {
        let live_fd = filehandle_field_fd(handle).unwrap_or(fd);
        close_filehandle_fd(live_fd, handle);
    }
}

enum StreamIterAction {
    Batch(Vec<u8>),
    Done(Option<(i32, f64)>),
    /// The failure, and the handle to close after it.
    Reject(crate::error::CoreError, Option<(i32, f64)>),
    /// The signal whose reason is the failure.
    Aborted(f64),
}

/// Takes the handle for the iteration `id`, on its first read.
fn start_stream_iter(id: usize) -> Result<(), crate::error::CoreError> {
    let waiting = STREAM_ITER_REGISTRY.with(|states| {
        let states = states.borrow();
        let state = states.get(&id).filter(|state| !state.started);
        state.map(|state| (state.handle, state.fd))
    });
    let Some((handle, fd)) = waiting else {
        return Ok(());
    };
    let refusal = if filehandle_field_fd(handle).unwrap_or(fd) != fd {
        Some("Invalid state: The FileHandle is closed")
    } else if is_handle_locked(handle) {
        Some("Invalid state: The FileHandle is locked")
    } else {
        None
    };
    STREAM_ITER_REGISTRY.with(|states| {
        if let Some(state) = states.borrow_mut().get_mut(&id) {
            state.started = refusal.is_none();
            state.done = refusal.is_some();
        }
    });
    refusal.map_or(Ok(()), |message| {
        Err(crate::error::CoreError::with_code(
            message,
            "ERR_INVALID_STATE",
            0,
        ))
    })
}

fn read_stream_iter_action(id: usize) -> StreamIterAction {
    if let Err(err) = start_stream_iter(id) {
        return StreamIterAction::Reject(err, None);
    }
    let aborted = STREAM_ITER_REGISTRY.with(|states| {
        let mut states = states.borrow_mut();
        let state = states.get_mut(&id).filter(|state| !state.done)?;
        let signal = crate::event_target_hook_slots::abort_signal_ptr_from_value(state.signal)?;
        if crate::event_target_hook_slots::js_abort_signal_is_aborted(signal) == 0 {
            return None;
        }
        state.done = true;
        let close = state.auto_close.then_some((state.fd, state.handle));
        Some((state.signal, close))
    });
    if let Some((signal, close)) = aborted {
        let scope = crate::gc::RuntimeHandleScope::new();
        let signal = scope.root_nanbox_f64(signal);
        maybe_close_iter_handle(close);
        return StreamIterAction::Aborted(signal.get_nanbox_f64());
    }
    // The read of the handle's `fd` makes a key, and the error objects below
    // are allocated too: each may collect, and the root scanner borrows the
    // registry, so neither happens inside the borrow.
    let live = STREAM_ITER_REGISTRY.with(|states| {
        let states = states.borrow();
        let state = states.get(&id).filter(|state| !state.done)?;
        Some((state.handle, state.fd))
    });
    let Some((handle, own_fd)) = live else {
        return StreamIterAction::Done(None);
    };
    let fd = filehandle_field_fd(handle).unwrap_or(own_fd);
    let action = STREAM_ITER_REGISTRY.with(|states| {
        let mut states = states.borrow_mut();
        let Some(state) = states.get_mut(&id).filter(|state| !state.done) else {
            return Ok(StreamIterAction::Done(None));
        };
        if matches!(state.remaining, Some(0)) {
            state.done = true;
            let close = state.auto_close.then_some((state.fd, state.handle));
            return Ok(StreamIterAction::Done(close));
        }

        if fd < 0 || !fd_is_registered(fd) {
            state.done = true;
            return Err((None, None));
        }
        let max_len = state
            .remaining
            .map(|remaining| remaining.min(state.chunk_size as u64) as usize)
            .unwrap_or(state.chunk_size)
            .max(1);
        let mut bytes = vec![0u8; max_len];
        let read_result = FD_REGISTRY.with(|registry| {
            let mut registry = registry.borrow_mut();
            let Some(file) = registry.get_mut(&fd) else {
                return Err(None);
            };
            let read = match state.position {
                Some(position) => file.read_at(&mut bytes, position),
                None => file.read(&mut bytes),
            };
            read.map_err(Some)
        });
        let n = match read_result {
            Ok(n) => n,
            Err(err) => {
                state.done = true;
                let close = state.auto_close.then_some((state.fd, state.handle));
                return Err((err, close));
            }
        };
        if n == 0 {
            state.done = true;
            let close = state.auto_close.then_some((state.fd, state.handle));
            return Ok(StreamIterAction::Done(close));
        }
        bytes.truncate(n);
        if let Some(position) = state.position.as_mut() {
            *position = position.saturating_add(n as u64);
        }
        if let Some(remaining) = state.remaining.as_mut() {
            *remaining = remaining.saturating_sub(n as u64);
        }
        Ok(StreamIterAction::Batch(bytes))
    });
    // `None`: the descriptor is not open.
    action.unwrap_or_else(|(err, close)| {
        let err = match err {
            Some(err) => unsafe { fs_error_no_path(&err, "read") },
            None => crate::fs::validate::ebadf_error("read"),
        };
        StreamIterAction::Reject(err, close)
    })
}

extern "C" fn stream_iter_next_async_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    match read_stream_iter_action(stream_iter_id(closure)) {
        StreamIterAction::Batch(bytes) => {
            promise_value_fs(build_read_lines_step(build_chunk_batch(&bytes), false))
        }
        StreamIterAction::Done(close) => {
            maybe_close_iter_handle(close);
            promise_value_fs(build_read_lines_step(undefined_value(), true))
        }
        StreamIterAction::Reject(err, close) => {
            let scope = crate::gc::RuntimeHandleScope::new();
            let err = scope.root_nanbox_f64(err.value());
            maybe_close_iter_handle(close);
            promise_rejected_fs(err.get_nanbox_f64())
        }
        StreamIterAction::Aborted(signal) => promise_rejected_fs(signal_reason(signal)),
    }
}

extern "C" fn stream_iter_return_async_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let close = STREAM_ITER_REGISTRY.with(|states| {
        let mut states = states.borrow_mut();
        let Some(mut state) = states.remove(&stream_iter_id(closure)) else {
            return None;
        };
        state.done = true;
        state.auto_close.then_some((state.fd, state.handle))
    });
    maybe_close_iter_handle(close);
    promise_value_fs(build_read_lines_step(undefined_value(), true))
}

extern "C" fn stream_iter_next_sync_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    match read_stream_iter_action(stream_iter_id(closure)) {
        StreamIterAction::Batch(bytes) => build_read_lines_step(build_chunk_batch(&bytes), false),
        StreamIterAction::Done(close) => {
            maybe_close_iter_handle(close);
            build_read_lines_step(undefined_value(), true)
        }
        StreamIterAction::Reject(err, close) => {
            maybe_close_iter_handle(close);
            crate::exception::throw_core(err)
        }
        StreamIterAction::Aborted(_) => unreachable!("pullSync() takes no signal"),
    }
}

extern "C" fn stream_iter_return_sync_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let close = STREAM_ITER_REGISTRY.with(|states| {
        let mut states = states.borrow_mut();
        let Some(mut state) = states.remove(&stream_iter_id(closure)) else {
            return None;
        };
        state.done = true;
        state.auto_close.then_some((state.fd, state.handle))
    });
    maybe_close_iter_handle(close);
    build_read_lines_step(undefined_value(), true)
}

extern "C" fn stream_iter_self_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    stream_iter_self(closure)
}

fn build_filehandle_stream_iter_object(id: usize, is_sync: bool) -> f64 {
    let obj = crate::object::js_object_alloc(0, 2);
    let self_value = boxed_ptr(obj as *const u8);
    let (next_fn, return_fn, symbol_name) = if is_sync {
        (
            crate::fn_info!(stream_iter_next_sync_impl, 0; with_declared(0)),
            crate::fn_info!(stream_iter_return_sync_impl, 0; with_declared(0)),
            "iterator",
        )
    } else {
        (
            crate::fn_info!(stream_iter_next_async_impl, 0; with_declared(0)),
            crate::fn_info!(stream_iter_return_async_impl, 0; with_declared(0)),
            "asyncIterator",
        )
    };
    object_set_field(obj, "next", stream_iter_method(id, self_value, next_fn));
    object_set_field(obj, "return", stream_iter_method(id, self_value, return_fn));
    install_symbol_method(
        self_value,
        symbol_name,
        stream_iter_method(
            id,
            self_value,
            crate::fn_info!(stream_iter_self_impl, 0; with_declared(0)),
        ),
    );
    self_value
}

fn build_stream_iter_state(
    closure: *const ClosureHeader,
    options: f64,
    is_sync: bool,
) -> FileHandleStreamIterState {
    let handle = filehandle_object(closure).unwrap_or(undefined_value());
    let fallback_fd = filehandle_fd(closure);
    let fd = filehandle_field_fd(handle).unwrap_or(fallback_fd);
    if fd < 0 || !fd_is_registered(fd) {
        throw_filehandle_invalid_state("Invalid state: The FileHandle is closed");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let handle = scope.root_nanbox_f64(handle);
    let options = scope.root_nanbox_f64(options);
    throw_if_locked(handle.get_nanbox_f64());
    let parsed = parse_stream_iter_options(options.get_nanbox_f64());
    let signal = if is_sync {
        Ok(None)
    } else {
        write_file_signal_from_options(options.get_nanbox_f64())
    };
    let signal = signal
        .unwrap_or_else(|error| crate::exception::throw_open(error))
        .map(|signal| boxed_ptr(signal as *const u8));
    FileHandleStreamIterState {
        fd,
        handle: handle.get_nanbox_f64(),
        auto_close: parsed.auto_close,
        position: parsed.start,
        remaining: parsed.limit,
        chunk_size: parsed.chunk_size,
        signal: signal.unwrap_or(undefined_value()),
        started: false,
        done: false,
    }
}

pub(crate) extern "C" fn filehandle_pull_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    options: f64,
) -> f64 {
    let state = build_stream_iter_state(closure, options, false);
    let id = next_stream_iter_id();
    STREAM_ITER_REGISTRY.with(|states| {
        states.borrow_mut().insert(id, state);
    });
    build_filehandle_stream_iter_object(id, false)
}

pub(crate) extern "C" fn filehandle_pull_sync_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    options: f64,
) -> f64 {
    let state = build_stream_iter_state(closure, options, true);
    let id = next_stream_iter_id();
    STREAM_ITER_REGISTRY.with(|states| {
        states.borrow_mut().insert(id, state);
    });
    build_filehandle_stream_iter_object(id, true)
}

fn filehandle_close_promise() -> f64 {
    crate::async_hook_slots::run_provider_completion("FILEHANDLECLOSEREQ", || {
        let promise =
            crate::promise::js_promise_resolved(f64::from_bits(crate::value::TAG_UNDEFINED));
        f64::from_bits(crate::value::JSValue::pointer(promise as *const u8).bits())
    })
}

pub(crate) extern "C" fn filehandle_close_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let fd = filehandle_fd(closure);
    if let Some(handle) = filehandle_object(closure) {
        let fd = filehandle_field_fd(handle).unwrap_or(fd);
        if let Some(promise) = close_after_writes(fd, handle) {
            return promise;
        }
        close_filehandle_fd(fd, handle);
        return filehandle_close_promise();
    }
    let _ = js_fs_close_sync(fd as f64);
    filehandle_close_promise()
}

pub(crate) extern "C" fn filehandle_sync_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    match live_filehandle_fd_or_ebadf(closure, "fsync") {
        Ok(fd) => filehandle_sync_promise(fd, false),
        Err(rejection) => rejection,
    }
}

pub(crate) extern "C" fn filehandle_datasync_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    match live_filehandle_fd_or_ebadf(closure, "fdatasync") {
        Ok(fd) => filehandle_sync_promise(fd, true),
        Err(rejection) => rejection,
    }
}

pub(crate) extern "C" fn filehandle_stat_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    options: f64,
) -> f64 {
    let fd = match live_filehandle_fd_or_ebadf(closure, "fstat") {
        Ok(fd) => fd,
        Err(rejection) => return rejection,
    };
    promise_value_fs(js_fs_fstat_sync_options(fd as f64, options))
}

pub(crate) extern "C" fn filehandle_truncate_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    len: f64,
) -> f64 {
    let fd = match live_filehandle_fd_or_ebadf(closure, "ftruncate") {
        Ok(fd) => fd,
        Err(rejection) => return rejection,
    };
    let _ = js_fs_ftruncate_sync(fd as f64, len);
    promise_undefined_fs()
}

pub(crate) extern "C" fn filehandle_utimes_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    atime: f64,
    mtime: f64,
) -> f64 {
    let fd = match live_filehandle_fd_or_ebadf(closure, "futimes") {
        Ok(fd) => fd,
        Err(rejection) => return rejection,
    };
    let _ = js_fs_futimes_sync(fd as f64, atime, mtime);
    promise_undefined_fs()
}

pub(crate) extern "C" fn filehandle_chmod_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    mode: f64,
) -> f64 {
    let fd = match live_filehandle_fd_or_ebadf(closure, "fchmod") {
        Ok(fd) => fd,
        Err(rejection) => return rejection,
    };
    let _ = js_fs_fchmod_sync(fd as f64, mode);
    promise_undefined_fs()
}

pub(crate) extern "C" fn filehandle_chown_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    uid: f64,
    gid: f64,
) -> f64 {
    let fd = match live_filehandle_fd_or_ebadf(closure, "fchown") {
        Ok(fd) => fd,
        Err(rejection) => return rejection,
    };
    let _ = crate::fs::fchown_sync_inner(fd, uid, gid);
    promise_undefined_fs()
}

pub(crate) extern "C" fn filehandle_read_file_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    encoding: f64,
) -> f64 {
    let fd = filehandle_fd(closure);
    FD_REGISTRY.with(|r| {
        let mut reg = r.borrow_mut();
        let Some(file) = reg.get_mut(&fd) else {
            return promise_value_fs(f64::from_bits(crate::value::TAG_UNDEFINED));
        };
        let mut bytes = Vec::new();
        if let Err(err) = file.read_to_end(&mut bytes) {
            // #10452: a failed read rejects (`EISDIR ... read` for a directory)
            // instead of resolving with whatever was read before it failed.
            return promise_rejected_fs(unsafe { (fs_error_no_path(&err, "read")).value() });
        }
        if read_file_encoding(encoding).is_none() {
            promise_value_fs(crate::buffer::bytes::from_slice(
                crate::buffer::bytes::Brand::Buffer,
                &bytes,
            ))
        } else {
            let s = js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
            promise_value_fs(f64::from_bits(crate::value::JSValue::string_ptr(s).bits()))
        }
    })
}

pub(crate) extern "C" fn filehandle_write_file_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    data: f64,
    options: f64,
) -> f64 {
    let fd = match live_filehandle_fd_or_ebadf(closure, "write") {
        Ok(fd) => fd,
        Err(rejection) => return rejection,
    };
    // Neither form rewinds, truncates or seeks to the end: both write at the
    // file position, while append-mode descriptors still append.
    let target = filehandle_object(closure).unwrap_or(fd as f64);
    write_file_to_handle(target, data, options)
}

pub(crate) extern "C" fn filehandle_append_file_impl(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    data: f64,
    options: f64,
) -> f64 {
    filehandle_write_file_impl(closure, this, data, options)
}

pub(crate) extern "C" fn filehandle_read_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    buffer: f64,
    offset: f64,
    length: f64,
    position: f64,
) -> f64 {
    // The check of the handle allocates.
    let scope = crate::gc::RuntimeHandleScope::new();
    let [buffer, offset, length, position] =
        [buffer, offset, length, position].map(|value| scope.root_nanbox_f64(value));
    let fd = match live_filehandle_fd_or_ebadf(closure, "read") {
        Ok(fd) => fd,
        Err(rejection) => return rejection,
    };
    let mut bytes_read = 0.0;
    let read = || {
        bytes_read = read_through_handle(fd, &buffer, [&offset, &length, &position]);
    };
    if let Some(rejection) = argument_rejection(read) {
        return rejection;
    }
    file_io_promise("bytesRead", bytes_read, "buffer", buffer.get_nanbox_f64())
}

/// node's `read(handle, bufferOrParams, offset, length, position)`: leaves the
/// buffer it read into in `buffer`, and answers the count.
fn read_through_handle(
    fd: i32,
    buffer: &crate::gc::RuntimeHandle<'_>,
    given: [&crate::gc::RuntimeHandle<'_>; 3],
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let mut args = IoArgs::given(&scope, given.map(|value| value.get_nanbox_f64()));
    if !crate::fs::is_view(buffer.get_nanbox_f64()) {
        let options = scope.root_nanbox_f64(buffer.get_nanbox_f64());
        if options.get_nanbox_f64().to_bits() != crate::value::TAG_UNDEFINED {
            validate_nullable_options(options.get_nanbox_f64());
        }
        let own = option_field(&options, b"buffer").unwrap_or_else(|| {
            use crate::buffer::bytes::{Brand, Init, new_bytes};
            new_bytes(Brand::Buffer, 16 * 1024, Init::Zero).0
        });
        buffer.set_nanbox_f64(own);
        args = IoArgs::from_options(&scope, buffer, options.get_nanbox_f64());
        crate::fs::validate_read_buffer(buffer.get_nanbox_f64());
    }
    let offset = args.offset.get_nanbox_f64();
    if offset.to_bits() != crate::value::TAG_NULL && is_options(offset) {
        args = IoArgs::from_options(&scope, buffer, offset);
    }
    args.default_length(buffer);
    let Some(range) = args.read_range(buffer) else {
        return 0.0;
    };
    match crate::fs::read_sync_result(fd, buffer.get_nanbox_f64(), &range) {
        Ok(bytes) => bytes,
        Err(err) => unsafe { crate::exception::throw_core(fs_error_no_path(&err, "read")) },
    }
}

/// A promise of `{ [count_name]: count, [data_name]: data }`.
fn file_io_promise(count_name: &str, count: f64, data_name: &str, data: f64) -> f64 {
    promise_value_fs(unsafe { build_file_io_result(count_name, count, data_name, data) })
}

pub(crate) extern "C" fn filehandle_write_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    data: f64,
    offset: f64,
    length: f64,
    position: f64,
) -> f64 {
    // The check of the handle allocates.
    let scope = crate::gc::RuntimeHandleScope::new();
    let [data, offset, length, position] =
        [data, offset, length, position].map(|value| scope.root_nanbox_f64(value));
    let fd = match live_filehandle_fd_or_ebadf(closure, "write") {
        Ok(fd) => fd,
        Err(rejection) => return rejection,
    };
    let mut bytes_written = 0.0;
    let write = || {
        // `buffer?.byteLength === 0` is answered before any other argument.
        let value = data.get_nanbox_f64();
        let has_length = crate::value::JSValue::from_bits(value.to_bits()).is_pointer();
        if has_length && crate::fs::view_byte_length_get(value) == 0.0 {
            return;
        }
        bytes_written = crate::fs::js_fs_write_buffer_sync(
            fd as f64,
            data.get_nanbox_f64(),
            offset.get_nanbox_f64(),
            length.get_nanbox_f64(),
            position.get_nanbox_f64(),
        );
    };
    if let Some(rejection) = argument_rejection(write) {
        return rejection;
    }
    file_io_promise(
        "bytesWritten",
        bytes_written,
        "buffer",
        data.get_nanbox_f64(),
    )
}

/// A method of a `FileHandle` rejects with the error of an argument `check`
/// instead of throwing it.
fn argument_rejection(check: impl FnOnce()) -> Option<f64> {
    if crate::exception::trap(check).is_some() {
        return None;
    }
    let err = crate::exception::js_get_exception();
    crate::exception::js_clear_exception();
    Some(promise_rejected_fs(err))
}

pub(crate) extern "C" fn filehandle_readv_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    buffers: f64,
    position: f64,
) -> f64 {
    vector_through_handle(
        closure,
        [buffers, position],
        "read",
        "bytesRead",
        js_fs_readv_sync,
    )
}

pub(crate) extern "C" fn filehandle_writev_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    buffers: f64,
    position: f64,
) -> f64 {
    let args = [buffers, position];
    vector_through_handle(closure, args, "write", "bytesWritten", js_fs_writev_sync)
}

fn vector_through_handle(
    closure: *const ClosureHeader,
    args: [f64; 2],
    syscall: &'static str,
    count_name: &str,
    request: extern "C" fn(f64, f64, f64) -> f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let [buffers, position] = args.map(|value| scope.root_nanbox_f64(value));
    let fd = match live_filehandle_fd_or_ebadf(closure, syscall) {
        Ok(fd) => fd,
        Err(rejection) => return rejection,
    };
    let mut count = 0.0;
    let run = || {
        count = request(
            fd as f64,
            buffers.get_nanbox_f64(),
            position.get_nanbox_f64(),
        );
    };
    if let Some(rejection) = argument_rejection(run) {
        return rejection;
    }
    file_io_promise(count_name, count, "buffers", buffers.get_nanbox_f64())
}

pub(crate) fn path_for_fd(fd: i32) -> Option<String> {
    FD_PATHS.with(|paths| paths.borrow().get(&fd).cloned())
}

pub(crate) extern "C" fn filehandle_create_read_stream_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    options: f64,
) -> f64 {
    let fallback_fd = filehandle_fd(closure);
    let handle = filehandle_object(closure).unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED));
    let fd = filehandle_field_fd(handle).unwrap_or(fallback_fd);
    if let Some(path) = path_for_fd(fd) {
        let s = js_string_from_bytes(path.as_ptr(), path.len() as u32);
        js_fs_create_read_stream_from_filehandle(
            crate::value::js_nanbox_string(s as i64),
            fd,
            handle,
            options,
        )
    } else {
        let s = js_string_from_bytes(b"".as_ptr(), 0);
        js_fs_create_read_stream_from_filehandle(
            crate::value::js_nanbox_string(s as i64),
            fd,
            handle,
            options,
        )
    }
}

pub(crate) extern "C" fn filehandle_create_write_stream_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    options: f64,
) -> f64 {
    let fallback_fd = filehandle_fd(closure);
    let handle = filehandle_object(closure).unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED));
    let fd = filehandle_field_fd(handle).unwrap_or(fallback_fd);
    if let Some(path) = path_for_fd(fd) {
        let s = js_string_from_bytes(path.as_ptr(), path.len() as u32);
        js_fs_create_write_stream_from_filehandle(
            crate::value::js_nanbox_string(s as i64),
            fd,
            handle,
            options,
        )
    } else {
        let s = js_string_from_bytes(b"".as_ptr(), 0);
        js_fs_create_write_stream_from_filehandle(
            crate::value::js_nanbox_string(s as i64),
            fd,
            handle,
            options,
        )
    }
}

pub(crate) extern "C" fn filehandle_read_lines_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    options: f64,
) -> f64 {
    let fallback_fd = filehandle_fd(closure);
    let handle = filehandle_object(closure).unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED));
    let fd = filehandle_field_fd(handle).unwrap_or(fallback_fd);
    if !fd_is_registered(fd) {
        crate::fs::validate::throw_range_error_with_code(
            "The value of \"fd\" is out of range. It must be >= 0 && <= 2147483647. Received -1",
        );
    }

    let (bytes, failure) = FD_REGISTRY.with(|r| {
        let mut reg = r.borrow_mut();
        let mut bytes = Vec::new();
        let mut read = Ok(0);
        let Some(file) = reg.get_mut(&fd) else {
            return (bytes, None);
        };
        let start = unsafe { options_number_field(options, b"start") }
            .filter(|n| n.is_finite() && *n >= 0.0)
            .map(|n| n as u64);
        let end = unsafe { options_number_field(options, b"end") }
            .filter(|n| n.is_finite() && *n >= 0.0)
            .map(|n| n as u64);
        if let Some(start) = start {
            let _ = file.seek(SeekFrom::Start(start));
        }
        if let Some(end) = end {
            let start_for_len = start.unwrap_or(0);
            if end >= start_for_len {
                let max_len = end.saturating_sub(start_for_len).saturating_add(1);
                read = Read::by_ref(file).take(max_len).read_to_end(&mut bytes);
            }
        } else {
            read = file.read_to_end(&mut bytes);
        }
        let failure = read.err().map(crate::fs::errors::FsReadFailure::read);
        (bytes, failure)
    });
    let text = String::from_utf8_lossy(&bytes);
    let lines = text.lines().map(ToOwned::to_owned).collect::<Vec<_>>();
    let id = NEXT_READ_LINES_ID.with(|next| {
        let mut next = next.borrow_mut();
        let id = *next;
        *next = next.saturating_add(1);
        id
    });
    READ_LINES_REGISTRY.with(|states| {
        states.borrow_mut().insert(
            id,
            ReadLinesState {
                lines,
                failure,
                index: 0,
                fd,
                handle,
            },
        );
    });

    let iterator_obj = crate::object::js_object_alloc(0, 2);
    let set_iterator = |name: &str, v: f64| {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        crate::object::js_object_set_field_by_name(iterator_obj, key, v);
    };
    set_iterator(
        "next",
        make_read_lines_method(
            id,
            crate::fn_info!(read_lines_next_impl, 1; with_declared(1)),
        ),
    );
    set_iterator(
        "return",
        make_read_lines_method(
            id,
            crate::fn_info!(read_lines_return_impl, 1; with_declared(1)),
        ),
    );
    let iterator = f64::from_bits(crate::value::JSValue::pointer(iterator_obj as *const u8).bits());
    install_read_lines_async_iterator(iterator, iterator);

    let interface_obj = crate::object::js_object_alloc(0, 1);
    let close_key = crate::string::js_string_from_bytes(b"close".as_ptr(), 5);
    crate::object::js_object_set_field_by_name(
        interface_obj,
        close_key,
        make_read_lines_method(
            id,
            crate::fn_info!(read_lines_close_impl, 0; with_declared(0)),
        ),
    );
    let interface =
        f64::from_bits(crate::value::JSValue::pointer(interface_obj as *const u8).bits());
    install_read_lines_async_iterator(interface, iterator);
    interface
}

/// Cross-thread codec for FileHandle values (see `thread::FsThreadCodec`):
/// keeps the fs surface out of binaries that never create a FileHandle. The
/// probe unifies the two identity checks the thread serializer makes.
static FS_THREAD_CODEC_IMPL: crate::thread_hook_slots::FsThreadCodec =
    crate::thread_hook_slots::FsThreadCodec {
        is_filehandle: fs_codec_is_filehandle,
        build_detached: build_detached_filehandle_object,
    };

fn fs_codec_is_filehandle(value: f64) -> bool {
    crate::fs::is_fs_filehandle_value(value) || crate::fs::filehandle_object_fd(value).is_some()
}

fn build_filehandle_object(fd: i32) -> f64 {
    crate::fs::install_handle_roots();
    // Bounded native initialization; the created closures do not execute JS.
    let _no_move = crate::gc::GcSuppressScope::new();
    // Arm BEFORE the object exists: every FileHandle (attached or detached)
    // is minted here, so the thread codec is live from the first moment a
    // probe could ever match.
    crate::thread_hook_slots::arm_fs_thread_codec(&FS_THREAD_CODEC_IMPL);
    let obj = crate::object::js_object_alloc(CLASS_ID_FS_FILEHANDLE, 23);
    let handle = f64::from_bits(crate::value::JSValue::pointer(obj as *const u8).bits());
    let set = |name: &str, v: f64| {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        crate::object::js_object_set_field_by_name(obj, key, v);
    };
    set("fd", fd as f64);
    let close_method =
        make_filehandle_method_with_handle(fd, handle, crate::fn_info!(filehandle_close_impl, 0));
    set("close", close_method);
    install_filehandle_async_dispose(handle, close_method);
    set(
        "sync",
        make_filehandle_method(fd, crate::fn_info!(filehandle_sync_impl, 0)),
    );
    set(
        "datasync",
        make_filehandle_method(fd, crate::fn_info!(filehandle_datasync_impl, 0)),
    );
    set(
        "stat",
        make_filehandle_method_with_handle(
            fd,
            handle,
            crate::fn_info!(filehandle_stat_impl, 1; with_declared(1)),
        ),
    );
    set(
        "truncate",
        make_filehandle_method_with_handle(
            fd,
            handle,
            crate::fn_info!(filehandle_truncate_impl, 1),
        ),
    );
    set(
        "utimes",
        make_filehandle_method_with_handle(fd, handle, crate::fn_info!(filehandle_utimes_impl, 2)),
    );
    set(
        "chmod",
        make_filehandle_method_with_handle(fd, handle, crate::fn_info!(filehandle_chmod_impl, 1)),
    );
    set(
        "chown",
        make_filehandle_method_with_handle(fd, handle, crate::fn_info!(filehandle_chown_impl, 2)),
    );
    set(
        "readFile",
        make_filehandle_method(fd, crate::fn_info!(filehandle_read_file_impl, 1)),
    );
    set(
        "writeFile",
        make_filehandle_method_with_handle(
            fd,
            handle,
            crate::fn_info!(filehandle_write_file_impl, 2; with_declared(2)),
        ),
    );
    set(
        "appendFile",
        make_filehandle_method_with_handle(
            fd,
            handle,
            crate::fn_info!(filehandle_append_file_impl, 2; with_declared(2)),
        ),
    );
    set(
        "read",
        make_filehandle_method(
            fd,
            crate::fn_info!(filehandle_read_impl, 4; with_declared(5)),
        ),
    );
    set(
        "write",
        make_filehandle_method(
            fd,
            crate::fn_info!(filehandle_write_impl, 4; with_declared(5)),
        ),
    );
    set(
        "readv",
        make_filehandle_method(fd, crate::fn_info!(filehandle_readv_impl, 2)),
    );
    set(
        "writev",
        make_filehandle_method(fd, crate::fn_info!(filehandle_writev_impl, 2)),
    );
    set(
        "createReadStream",
        make_filehandle_method_with_handle(
            fd,
            handle,
            crate::fn_info!(filehandle_create_read_stream_impl, 1),
        ),
    );
    set(
        "createWriteStream",
        make_filehandle_method_with_handle(
            fd,
            handle,
            crate::fn_info!(filehandle_create_write_stream_impl, 1),
        ),
    );
    set(
        "readLines",
        make_filehandle_method_with_handle(
            fd,
            handle,
            crate::fn_info!(filehandle_read_lines_impl, 1; with_declared(1)),
        ),
    );
    set(
        "readableWebStream",
        make_filehandle_method_with_handle(
            fd,
            handle,
            crate::fn_info!(filehandle_readable_web_stream_impl, 1; with_declared(1)),
        ),
    );
    set(
        "pull",
        make_filehandle_method_with_handle_length(
            fd,
            handle,
            crate::fn_info!(filehandle_pull_impl, 1; with_declared(1)),
            0,
        ),
    );
    set(
        "pullSync",
        make_filehandle_method_with_handle_length(
            fd,
            handle,
            crate::fn_info!(filehandle_pull_sync_impl, 1; with_declared(1)),
            0,
        ),
    );
    set(
        "writer",
        make_filehandle_method_with_handle_length(
            fd,
            handle,
            crate::fn_info!(filehandle_writer_impl, 1; with_declared(1)),
            0,
        ),
    );
    unsafe {
        set_filehandle_owner_fd(obj, fd);
    }
    handle
}

pub(crate) fn build_detached_filehandle_object() -> f64 {
    build_filehandle_object(-1)
}

pub(crate) unsafe fn js_fs_filehandle_open_result(
    path_value: f64,
    flags_value: f64,
    mode_value: f64,
) -> Result<f64, crate::error::CoreError> {
    match fs_open_sync_mode_result(path_value, flags_value, mode_value) {
        Ok(fd) => Ok(build_filehandle_object(fd)),
        Err((err, path)) => Err(fs_error(&err, "open", &path)),
    }
}
