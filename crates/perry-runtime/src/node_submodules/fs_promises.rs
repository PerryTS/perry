//! `node:fs/promises` thunks + shared Promise-construction helpers, plus the
//! `node:readline/promises` not-yet-implemented stubs.
//!
//! Extracted from `mod.rs` so the parent module stays under the file-size
//! gate. Pure code movement — no logic changes. The `promise_value` /
//! `promise_rejected` / `promise_undefined` helpers are `pub(crate)` because
//! the stream/promises, stream/consumers, and blob modules build their
//! resolved/rejected Promises through them.

use crate::closure::{
    ClosureHeader, js_closure_alloc, js_closure_get_capture_f64, js_closure_set_capture_f64,
};
use crate::event_target_hook_slots::abort_signal_ptr_from_value;
use crate::object::{
    ObjectHeader, js_object_alloc, js_object_get_field_by_name_f64, js_object_set_field_by_name,
};
use crate::string::{StringHeader, js_string_from_bytes};
use crate::value::{JSValue, js_jsvalue_to_string};

pub(crate) fn promise_value(value: f64) -> f64 {
    // Creating the promise allocates and resolving it can run a getter; either
    // can collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let promise = crate::promise::js_promise_new();
    let promise = scope.root_nanbox_f64(f64::from_bits(
        JSValue::pointer(promise as *const u8).bits(),
    ));
    crate::promise::js_promise_resolve(
        crate::value::js_nanbox_get_pointer(promise.get_nanbox_f64())
            as *mut crate::promise::Promise,
        value.get_nanbox_f64(),
    );
    promise.get_nanbox_f64()
}

pub(crate) fn promise_rejected(reason: f64) -> f64 {
    let promise = crate::promise::js_promise_rejected(reason);
    f64::from_bits(JSValue::pointer(promise as *const u8).bits())
}

pub(crate) fn promise_undefined() -> f64 {
    promise_value(f64::from_bits(crate::value::TAG_UNDEFINED))
}

fn catch_fs_promises_throw(call: impl FnOnce() -> f64) -> Result<f64, f64> {
    crate::exception::catch_js_throw(call)
}

fn promise_from_sync_value(call: impl FnOnce() -> f64) -> f64 {
    match catch_fs_promises_throw(call) {
        Ok(value) => crate::fs::promise_value_fs(value),
        Err(err) => crate::fs::promise_rejected_fs(err),
    }
}

fn promise_from_result_undefined(call: impl FnOnce() -> Result<(), f64>) -> f64 {
    match catch_fs_promises_throw(|| match call() {
        Ok(()) => crate::fs::promise_undefined_fs(),
        Err(err_val) => crate::fs::promise_rejected_fs(err_val),
    }) {
        Ok(promise) => promise,
        Err(err) => crate::fs::promise_rejected_fs(err),
    }
}

fn promise_from_result_value(call: impl FnOnce() -> Result<f64, f64>) -> f64 {
    match catch_fs_promises_throw(|| match call() {
        Ok(value) => crate::fs::promise_value_fs(value),
        Err(err_val) => crate::fs::promise_rejected_fs(err_val),
    }) {
        Ok(promise) => promise,
        Err(err) => crate::fs::promise_rejected_fs(err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_fs_promises_read_file(path: f64, options: f64) -> f64 {
    thunk_fs_promises_readFile(
        std::ptr::null(),
        crate::closure::plain_call_receiver(),
        path,
        options,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_fs_promises_write_file(path: f64, data: f64, options: f64) -> f64 {
    thunk_fs_promises_writeFile(
        std::ptr::null(),
        crate::closure::plain_call_receiver(),
        path,
        data,
        options,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_fs_promises_append_file(path: f64, data: f64, options: f64) -> f64 {
    thunk_fs_promises_appendFile(
        std::ptr::null(),
        crate::closure::plain_call_receiver(),
        path,
        data,
        options,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_fs_promises_mkdir(path: f64, options: f64) -> f64 {
    thunk_fs_promises_mkdir(
        std::ptr::null(),
        crate::closure::plain_call_receiver(),
        path,
        options,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_fs_promises_rmdir(path: f64, options: f64) -> f64 {
    thunk_fs_promises_rmdir(
        std::ptr::null(),
        crate::closure::plain_call_receiver(),
        path,
        options,
    )
}

#[allow(non_snake_case)] // thunk name mirrors JS API surface
pub(crate) extern "C" fn thunk_fs_promises_readFile(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    options: f64,
) -> f64 {
    // #10452: the Buffer form used to resolve `undefined` for a missing file.
    promise_from_result_value(|| unsafe {
        let options = crate::fs::validate::validate_string_or_object_options("options", options);
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        let [path, _, options, _] =
            crate::fs::with_checked_flag([path, undefined, options, undefined]);
        let text_encoding = crate::fs::read_file_encoding(options);
        crate::fs::read_file_value_result(path, options, text_encoding.as_deref())
            .map_err(|error| error.value())
    })
}

pub(crate) extern "C" fn thunk_fs_promises_open(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    flags: f64,
    mode: f64,
) -> f64 {
    match catch_fs_promises_throw(|| {
        match unsafe { crate::fs::js_fs_filehandle_open_result(path, flags, mode) } {
            Ok(handle) => {
                let scope = crate::gc::RuntimeHandleScope::new();
                let handle = scope.root_nanbox_f64(handle);
                let promise =
                    scope.root_nanbox_f64(crate::fs::promise_value_fs(handle.get_nanbox_f64()));
                let ids = crate::async_hook_slots::init_resource(
                    "FILEHANDLE",
                    handle.get_nanbox_f64(),
                    true,
                );
                // FILEHANDLE is owned by the public handle and remains live
                // after open; Node does not emit before/after/destroy for it.
                let _ = ids;
                promise.get_nanbox_f64()
            }
            Err(err_val) => crate::fs::promise_rejected_fs(err_val.value()),
        }
    }) {
        Ok(promise) => promise,
        Err(err) => crate::fs::promise_rejected_fs(err),
    }
}

#[allow(non_snake_case)] // thunk name mirrors JS API surface
pub(crate) extern "C" fn thunk_fs_promises_writeFile(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    data: f64,
    options: f64,
) -> f64 {
    // #9442: return a PENDING promise and park the write on a later turn, the
    // way Node returns before the thread pool has touched the file. Argument
    // validation that throws still runs here, so a bad path or options object
    // rejects exactly as it did before.
    match catch_fs_promises_throw(|| crate::fs::defer_write_file_promise(path, data, options)) {
        Ok(promise) => promise,
        Err(err) => crate::fs::promise_rejected_fs(err),
    }
}

#[allow(non_snake_case)] // thunk name mirrors JS API surface
pub(crate) extern "C" fn thunk_fs_promises_appendFile(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    data: f64,
    options: f64,
) -> f64 {
    // #9442: see `thunk_fs_promises_writeFile`. Five of these followed by
    // `process.exit(0)` in the same tick is the issue's repro; Node lands zero
    // records because none of the five has run yet.
    match catch_fs_promises_throw(|| crate::fs::defer_append_file_promise(path, data, options)) {
        Ok(promise) => promise,
        Err(err) => crate::fs::promise_rejected_fs(err),
    }
}

pub(crate) extern "C" fn thunk_fs_promises_chmod(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    mode: f64,
) -> f64 {
    promise_from_result_undefined(|| unsafe {
        crate::fs::js_fs_chmod_result(path, mode).map_err(|error| error.value())
    })
}

pub(crate) extern "C" fn thunk_fs_promises_chown(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    uid: f64,
    gid: f64,
) -> f64 {
    promise_from_result_undefined(|| unsafe {
        crate::fs::js_fs_chown_result(path, uid, gid, true).map_err(|error| error.value())
    })
}

pub(crate) extern "C" fn thunk_fs_promises_lchown(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    uid: f64,
    gid: f64,
) -> f64 {
    promise_from_result_undefined(|| unsafe {
        crate::fs::js_fs_chown_result(path, uid, gid, false).map_err(|error| error.value())
    })
}

pub(crate) extern "C" fn thunk_fs_promises_lchmod(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    mode: f64,
) -> f64 {
    if !crate::fs::lchmod_is_callable_on_this_platform() {
        let _ = (path, mode);
        let message = "The lchmod() method is not implemented";
        let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
        crate::node_submodules::register_error_code_pub(msg, "ERR_METHOD_NOT_IMPLEMENTED");
        let err = crate::error::js_error_new_with_message(msg);
        return crate::fs::promise_rejected_fs(crate::value::js_nanbox_pointer(err as i64));
    }
    promise_from_result_undefined(|| unsafe {
        crate::fs::js_fs_lchmod_result(path, mode).map_err(|error| error.value())
    })
}

pub(crate) extern "C" fn thunk_fs_promises_mkdir(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    options: f64,
) -> f64 {
    promise_from_sync_value(|| unsafe {
        match crate::fs::js_fs_mkdir_result(path, options, "mode") {
            Ok(first) => crate::fs::mkdir_result_value(first),
            Err(err) => crate::exception::throw_core(err),
        }
    })
}

pub(crate) extern "C" fn thunk_fs_promises_readdir(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    options: f64,
) -> f64 {
    promise_from_sync_value(|| {
        let raw = crate::fs::js_fs_readdir_sync(path, options);
        f64::from_bits(JSValue::pointer(raw.to_bits() as *const u8).bits())
    })
}

pub(crate) extern "C" fn thunk_fs_promises_stat(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    options: f64,
) -> f64 {
    promise_from_sync_value(|| {
        crate::fs::validate::validate_object_options("options", options);
        crate::fs::js_fs_stat_sync_options(path, options)
    })
}

pub(crate) extern "C" fn thunk_fs_promises_statfs(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    options: f64,
) -> f64 {
    promise_from_sync_value(|| crate::fs::js_fs_statfs_sync_options(path, options))
}

pub(crate) extern "C" fn thunk_fs_promises_lstat(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    options: f64,
) -> f64 {
    promise_from_sync_value(|| {
        crate::fs::validate::validate_object_options("options", options);
        crate::fs::js_fs_lstat_sync_options(path, options)
    })
}

pub(crate) extern "C" fn thunk_fs_promises_rm(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    options: f64,
) -> f64 {
    promise_from_result_undefined(|| unsafe {
        crate::fs::js_fs_rm_result(path, options).map_err(|error| error.value())
    })
}

pub(crate) extern "C" fn thunk_fs_promises_rmdir(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    options: f64,
) -> f64 {
    promise_from_result_undefined(|| unsafe {
        crate::fs::js_fs_rmdir_result(path, options).map_err(|error| error.value())
    })
}

pub(crate) extern "C" fn thunk_fs_promises_unlink(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
) -> f64 {
    // #9574: writeFile/appendFile are parked on the timer queue, while most
    // other fs promise operations still run synchronously. Do not let an
    // unlink of the same path overtake an earlier parked write: join that
    // queue so the write runs first and the cleanup removes its result.
    if crate::fs::has_pending_path_write(path) {
        return match catch_fs_promises_throw(|| crate::fs::defer_unlink_promise(path)) {
            Ok(promise) => promise,
            Err(err) => crate::fs::promise_rejected_fs(err),
        };
    }
    promise_from_result_undefined(|| unsafe {
        crate::fs::js_fs_unlink_result(path).map_err(|error| error.value())
    })
}

pub(crate) extern "C" fn thunk_fs_promises_rename(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    from: f64,
    to: f64,
) -> f64 {
    promise_from_result_undefined(|| unsafe {
        crate::fs::js_fs_rename_result(from, to).map_err(|error| error.value())
    })
}

#[allow(non_snake_case)] // thunk name mirrors JS API surface
pub(crate) extern "C" fn thunk_fs_promises_copyFile(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    from: f64,
    to: f64,
    flags: f64,
) -> f64 {
    promise_from_result_undefined(|| unsafe {
        crate::fs::js_fs_copy_file_result(from, to, flags).map_err(|error| error.value())
    })
}

pub(crate) extern "C" fn thunk_fs_promises_cp(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    from: f64,
    to: f64,
    options: f64,
) -> f64 {
    promise_from_result_undefined(|| crate::fs::js_fs_cp_async_result(from, to, options))
}

pub(crate) extern "C" fn thunk_fs_promises_truncate(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    len: f64,
) -> f64 {
    promise_from_result_undefined(|| unsafe {
        crate::fs::js_fs_truncate_result(path, len).map_err(|error| error.value())
    })
}

pub(crate) extern "C" fn thunk_fs_promises_utimes(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    atime: f64,
    mtime: f64,
) -> f64 {
    promise_from_result_undefined(|| unsafe {
        crate::fs::js_fs_utimes_result(path, atime, mtime, false).map_err(|e| e.value())
    })
}

pub(crate) extern "C" fn thunk_fs_promises_lutimes(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    atime: f64,
    mtime: f64,
) -> f64 {
    promise_from_result_undefined(|| unsafe {
        crate::fs::js_fs_utimes_result(path, atime, mtime, true).map_err(|e| e.value())
    })
}

pub(crate) extern "C" fn thunk_fs_promises_link(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    from: f64,
    to: f64,
) -> f64 {
    promise_from_result_undefined(|| unsafe {
        crate::fs::js_fs_link_result(from, to).map_err(|error| error.value())
    })
}

pub(crate) extern "C" fn thunk_fs_promises_symlink(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    target: f64,
    path: f64,
    _type: f64,
) -> f64 {
    promise_from_result_undefined(|| unsafe {
        crate::fs::js_fs_symlink_result(target, path).map_err(|error| error.value())
    })
}

pub(crate) extern "C" fn thunk_fs_promises_readlink(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    options: f64,
) -> f64 {
    promise_from_result_value(|| {
        crate::fs::js_fs_readlink_value_result(path, options).map_err(|error| error.value())
    })
}

pub(crate) extern "C" fn thunk_fs_promises_realpath(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    options: f64,
) -> f64 {
    promise_from_sync_value(|| crate::fs::js_fs_realpath_promises_dispatch(path, options))
}

pub(crate) extern "C" fn thunk_fs_promises_mkdtemp(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    prefix: f64,
    options: f64,
) -> f64 {
    promise_from_sync_value(|| crate::fs::js_fs_mkdtemp_dispatch(prefix, options))
}

#[allow(non_snake_case)] // thunk name mirrors JS API surface
pub(crate) extern "C" fn thunk_fs_promises_mkdtempDisposable(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    prefix: f64,
    options: f64,
) -> f64 {
    promise_from_sync_value(|| crate::fs::js_fs_mkdtemp_disposable_object(prefix, options, true))
}

pub(crate) extern "C" fn thunk_fs_promises_opendir(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    options: f64,
) -> f64 {
    match crate::fs::js_fs_opendir_value_with_path(path, options) {
        Ok(directory) => {
            let scope = crate::gc::RuntimeHandleScope::new();
            let directory = scope.root_nanbox_f64(directory);
            let _ = crate::async_hook_slots::init_resource(
                "DIRHANDLE",
                directory.get_nanbox_f64(),
                true,
            );
            crate::fs::promise_value_fs(directory.get_nanbox_f64())
        }
        Err(err) => crate::fs::promise_rejected_fs(err.value()),
    }
}

pub(crate) extern "C" fn thunk_fs_promises_glob(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    pattern: f64,
    options: f64,
) -> f64 {
    crate::fs::js_fs_promises_glob_iterator(pattern, options)
}

pub(crate) extern "C" fn thunk_fs_promises_watch(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    options: f64,
) -> f64 {
    crate::fs::js_fs_promises_watch(path, options)
}

pub(crate) extern "C" fn thunk_fs_promises_access(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    path: f64,
    mode: f64,
) -> f64 {
    promise_from_result_undefined(|| unsafe {
        crate::fs::js_fs_access_result(path, mode).map_err(|error| error.value())
    })
}

const RL_IF_INPUT: &[u8] = b"__perryReadlinePromisesInput";
const RL_IF_OUTPUT: &[u8] = b"__perryReadlinePromisesOutput";
const RL_IF_PENDING_TEXT: &[u8] = b"__perryReadlinePromisesPendingText";
/// The bytes of a character that the last chunk cut, one per UTF-16 unit.
const RL_IF_PARTIAL: &[u8] = b"__perryReadlinePromisesPartial";
const RL_IF_PENDING_PROMISE: &[u8] = b"__perryReadlinePromisesPendingPromise";
const RL_IF_QUERY: &[u8] = b"__perryReadlinePromisesQuery";
const RL_IF_ABORT_SIGNAL: &[u8] = b"__perryReadlinePromisesAbortSignal";
const RL_IF_ABORT_LISTENER: &[u8] = b"__perryReadlinePromisesAbortListener";
const RL_IF_CLOSED: &[u8] = b"__perryReadlinePromisesClosed";

const RL_ACTION_OUTPUT: &[u8] = b"__perryReadlinePromisesActionOutput";
const RL_ACTION_QUEUE: &[u8] = b"__perryReadlinePromisesActionQueue";
const RL_ACTION_AUTO: &[u8] = b"__perryReadlinePromisesActionAutoCommit";
const RL_ACTION_AUTO_PENDING: &[u8] = b"__perryReadlinePromisesActionAutoPending";

fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn null_value() -> f64 {
    f64::from_bits(JSValue::null().bits())
}

fn bool_value(value: bool) -> f64 {
    f64::from_bits(JSValue::bool(value).bits())
}

fn boxed_str(bytes: &[u8]) -> f64 {
    let ptr = js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

pub(crate) fn string_header_to_string(ptr: *const StringHeader) -> String {
    if ptr.is_null() {
        return String::new();
    }
    unsafe {
        let len = (*ptr).byte_len as usize;
        let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        String::from_utf8_lossy(std::slice::from_raw_parts(data, len)).into_owned()
    }
}

fn value_to_string(value: f64) -> String {
    string_header_to_string(js_jsvalue_to_string(value) as *const StringHeader)
}

fn object_ptr_from_value(value: f64) -> Option<*mut ObjectHeader> {
    let js = JSValue::from_bits(value.to_bits());
    if !js.is_pointer() {
        return None;
    }
    let ptr = js.as_pointer::<ObjectHeader>() as *mut ObjectHeader;
    if (ptr as usize) < 0x10000 {
        None
    } else {
        Some(ptr)
    }
}

fn raw_ptr_from_value(value: f64) -> Option<i64> {
    let js = JSValue::from_bits(value.to_bits());
    if !js.is_pointer() {
        return None;
    }
    let raw = js.as_pointer::<u8>() as i64;
    if raw >= 0x10000 { Some(raw) } else { None }
}

fn key_ptr(key: &[u8]) -> *mut StringHeader {
    js_string_from_bytes(key.as_ptr(), key.len() as u32)
}

fn object_field(value: f64, key: &[u8]) -> Option<f64> {
    // The key allocates: the object pointer is taken behind it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let key = key_ptr(key);
    let obj = object_ptr_from_value(value.get_nanbox_f64())?;
    let field = js_object_get_field_by_name_f64(obj as *const ObjectHeader, key);
    if JSValue::from_bits(field.to_bits()).is_undefined() {
        None
    } else {
        Some(field)
    }
}

fn set_value_field(object: f64, key: &[u8], value: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let [object, value] = [object, value].map(|value| scope.root_nanbox_f64(value));
    let key = key_ptr(key);
    if let Some(obj) = object_ptr_from_value(object.get_nanbox_f64()) {
        js_object_set_field_by_name(obj, key, value.get_nanbox_f64());
    }
}

fn is_undefined_value(value: f64) -> bool {
    JSValue::from_bits(value.to_bits()).is_undefined()
}

fn is_null_or_undefined(value: f64) -> bool {
    let js = JSValue::from_bits(value.to_bits());
    js.is_null() || js.is_undefined()
}

fn is_true_value(value: f64) -> bool {
    let js = JSValue::from_bits(value.to_bits());
    js.is_bool() && js.as_bool()
}

fn is_false_value(value: f64) -> bool {
    let js = JSValue::from_bits(value.to_bits());
    js.is_bool() && !js.as_bool()
}

fn call_write_value(output: f64, text: &str) {
    if !is_null_or_undefined(output) {
        crate::readline_helpers::write_to_output(output, text.as_bytes(), &[]);
    }
}

fn call_method(object: f64, name: &str, args: &[f64]) {
    // SAFETY: the name and `args` outlive the call.
    unsafe {
        crate::object::js_native_call_method(
            object,
            name.as_ptr().cast(),
            name.len(),
            args.as_ptr(),
            args.len(),
        );
    }
}

fn promise_ptr_from_value(value: f64) -> Option<*mut crate::promise::Promise> {
    raw_ptr_from_value(value).map(|raw| raw as *mut crate::promise::Promise)
}

/// A readline closure bound to `this_value`; `info` records the body's
/// declared arity.
fn readline_bound_method(info: *const crate::closure::JsFunctionInfo, this_value: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_value = scope.root_nanbox_f64(this_value);
    let closure = js_closure_alloc(info, 1);
    js_closure_set_capture_f64(closure, 0, this_value.get_nanbox_f64());
    f64::from_bits(JSValue::pointer(closure as *const u8).bits())
}

fn this_value(closure: *const ClosureHeader) -> f64 {
    js_closure_get_capture_f64(closure, 0)
}

fn cleanup_question_abort_listener(interface: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let interface = scope.root_nanbox_f64(interface);
    let [signal, listener] = [RL_IF_ABORT_SIGNAL, RL_IF_ABORT_LISTENER].map(|key| {
        let value = object_field(interface.get_nanbox_f64(), key).unwrap_or_else(undefined);
        scope.root_nanbox_f64(value)
    });
    if !is_undefined_value(signal.get_nanbox_f64())
        && !is_undefined_value(listener.get_nanbox_f64())
    {
        let event = scope.root_nanbox_f64(boxed_str(b"abort"));
        if let Some(signal_ptr) = abort_signal_ptr_from_value(signal.get_nanbox_f64()) {
            crate::event_target_hook_slots::js_abort_signal_remove_listener(
                signal_ptr,
                event.get_nanbox_f64(),
                listener.get_nanbox_f64(),
            );
        }
    }
    for key in [RL_IF_ABORT_SIGNAL, RL_IF_ABORT_LISTENER] {
        set_value_field(interface.get_nanbox_f64(), key, undefined());
    }
}

/// The promise of the question that waits, which then waits no more.
fn take_pending_question_promise(interface: f64) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let interface = scope.root_nanbox_f64(interface);
    let promise = object_field(interface.get_nanbox_f64(), RL_IF_PENDING_PROMISE)?;
    let promise = scope.root_nanbox_f64(promise);
    set_value_field(
        interface.get_nanbox_f64(),
        RL_IF_PENDING_PROMISE,
        undefined(),
    );
    cleanup_question_abort_listener(interface.get_nanbox_f64());
    Some(promise.get_nanbox_f64())
}

fn resolve_pending_question(interface: f64, line: &str) {
    let Some(promise) = take_pending_question_promise(interface) else {
        return;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(promise);
    let line = boxed_str(line.as_bytes());
    if let Some(promise) = promise_ptr_from_value(promise.get_nanbox_f64()) {
        crate::promise::js_promise_resolve(promise, line);
    }
}

fn abort_pending_question(interface: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let interface = scope.root_nanbox_f64(interface);
    let Some(promise) = take_pending_question_promise(interface.get_nanbox_f64()) else {
        cleanup_question_abort_listener(interface.get_nanbox_f64());
        return;
    };
    let promise = scope.root_nanbox_f64(promise);
    let output = object_field(interface.get_nanbox_f64(), RL_IF_OUTPUT);
    call_write_value(output.unwrap_or_else(undefined), "\r\n");
    let error = crate::event_target_hook_slots::js_abort_error_value();
    if let Some(promise) = promise_ptr_from_value(promise.get_nanbox_f64()) {
        crate::promise::js_promise_reject(promise, error);
    }
}

extern "C" fn readline_promises_abort_question(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    abort_pending_question(this_value(closure));
    undefined()
}

/// The text of a chunk, without a character that it cuts.
fn interface_chunk_text(interface: f64, chunk: f64) -> String {
    let bytes = crate::buffer::bytes::no_gc(|scope| {
        crate::buffer::bytes::bytes(chunk, scope).map(<[u8]>::to_vec)
    });
    let Ok(bytes) = bytes else {
        return value_to_string(chunk);
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let interface = scope.root_nanbox_f64(interface);
    let held = object_field(interface.get_nanbox_f64(), RL_IF_PARTIAL).map(value_to_string);
    let mut partial: Vec<u8> = held.unwrap_or_default().chars().map(|c| c as u8).collect();
    let had = !partial.is_empty();
    let text = crate::readline_helpers::decode_chunk(&mut partial, &bytes);
    if had || !partial.is_empty() {
        let held: String = partial.into_iter().map(char::from).collect();
        let held = boxed_str(held.as_bytes());
        set_value_field(interface.get_nanbox_f64(), RL_IF_PARTIAL, held);
    }
    text
}

fn append_interface_input(interface: f64, chunk: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let interface = scope.root_nanbox_f64(interface);
    let text = interface_chunk_text(interface.get_nanbox_f64(), chunk);
    let mut pending = object_field(interface.get_nanbox_f64(), RL_IF_PENDING_TEXT)
        .map(value_to_string)
        .unwrap_or_default();
    pending.push_str(&text);

    while let Some(pos) = pending.find('\n') {
        let line: String = pending.drain(..=pos).collect();
        let line = &line[..pos];
        let line = line.strip_suffix('\r').unwrap_or(line);
        resolve_pending_question(interface.get_nanbox_f64(), line);
    }

    let pending = boxed_str(pending.as_bytes());
    set_value_field(interface.get_nanbox_f64(), RL_IF_PENDING_TEXT, pending);
}

extern "C" fn readline_promises_input_data(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
) -> f64 {
    append_interface_input(this_value(closure), chunk);
    undefined()
}

extern "C" fn readline_promises_input_close(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let interface = scope.root_nanbox_f64(this_value(closure));
    cleanup_question_abort_listener(interface.get_nanbox_f64());
    set_value_field(interface.get_nanbox_f64(), RL_IF_CLOSED, bool_value(true));
    undefined()
}

fn attach_interface_input(interface: f64, input: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let [interface, input] = [interface, input].map(|value| scope.root_nanbox_f64(value));
    let data = crate::fn_info!(readline_promises_input_data, 1; with_declared(1));
    let close = crate::fn_info!(readline_promises_input_close, 0; with_declared(0));
    for (event, info) in [("data", data), ("end", close), ("close", close)] {
        let listener = readline_bound_method(info, interface.get_nanbox_f64());
        let listener = scope.root_nanbox_f64(listener);
        let event = boxed_str(event.as_bytes());
        let args = [event, listener.get_nanbox_f64()];
        call_method(input.get_nanbox_f64(), "on", &args);
    }
}

extern "C" fn readline_promises_close(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let interface = scope.root_nanbox_f64(this_value(closure));
    let field = |key| object_field(interface.get_nanbox_f64(), key);
    if field(RL_IF_CLOSED).is_some_and(is_true_value) {
        return undefined();
    }
    cleanup_question_abort_listener(interface.get_nanbox_f64());
    set_value_field(
        interface.get_nanbox_f64(),
        RL_IF_PENDING_PROMISE,
        undefined(),
    );
    set_value_field(interface.get_nanbox_f64(), RL_IF_CLOSED, bool_value(true));
    // node's `close()` pauses the input, and a paused stdin lets the program end.
    if let Some(input) = field(RL_IF_INPUT) {
        call_method(input, "pause", &[]);
    }
    undefined()
}

extern "C" fn readline_promises_question(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    query: f64,
    options: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let interface = scope.root_nanbox_f64(this_value(closure));
    let [query, options] = [query, options].map(|value| scope.root_nanbox_f64(value));
    let field = |key| object_field(interface.get_nanbox_f64(), key);
    let promise = crate::promise::js_promise_new();
    let promise = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(promise as i64));
    let reject = |error| {
        if let Some(promise) = promise_ptr_from_value(promise.get_nanbox_f64()) {
            crate::promise::js_promise_reject(promise, error);
        }
        promise.get_nanbox_f64()
    };
    let signal = object_field(options.get_nanbox_f64(), b"signal").unwrap_or_else(undefined);
    let signal = scope.root_nanbox_f64(signal);
    let signal_ptr = abort_signal_ptr_from_value(signal.get_nanbox_f64());
    if signal_ptr
        .is_some_and(|ptr| crate::event_target_hook_slots::js_abort_signal_is_aborted(ptr) != 0)
    {
        return reject(crate::event_target_hook_slots::js_abort_error_value());
    }
    if field(RL_IF_CLOSED).is_some_and(is_true_value) {
        return reject(crate::readline_helpers::use_after_close_error().value());
    }
    // One question waits at a time: another only shows the first again.
    if field(RL_IF_PENDING_PROMISE).is_some() {
        let query = field(RL_IF_QUERY).map(value_to_string).unwrap_or_default();
        call_write_value(field(RL_IF_OUTPUT).unwrap_or_else(undefined), &query);
        return promise.get_nanbox_f64();
    }
    let query = value_to_string(query.get_nanbox_f64());
    let set = |key, value| set_value_field(interface.get_nanbox_f64(), key, value);
    set(RL_IF_PENDING_PROMISE, promise.get_nanbox_f64());
    set(RL_IF_QUERY, boxed_str(query.as_bytes()));
    call_write_value(field(RL_IF_OUTPUT).unwrap_or_else(undefined), &query);
    if signal_ptr.is_none() {
        return promise.get_nanbox_f64();
    }
    let listener = readline_bound_method(
        crate::fn_info!(readline_promises_abort_question, 0),
        interface.get_nanbox_f64(),
    );
    let listener = scope.root_nanbox_f64(listener);
    for (key, value) in [
        (RL_IF_ABORT_SIGNAL, &signal),
        (RL_IF_ABORT_LISTENER, &listener),
    ] {
        set_value_field(interface.get_nanbox_f64(), key, value.get_nanbox_f64());
    }
    let event = boxed_str(b"abort");
    if let Some(signal_ptr) = abort_signal_ptr_from_value(signal.get_nanbox_f64()) {
        crate::event_target_hook_slots::js_abort_signal_add_listener(
            signal_ptr,
            event,
            listener.get_nanbox_f64(),
        );
    }
    promise.get_nanbox_f64()
}

fn readline_promises_create_interface(opts: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let opts = scope.root_nanbox_f64(opts);
    let option = |name| {
        let value = object_field(opts.get_nanbox_f64(), name).unwrap_or_else(undefined);
        scope.root_nanbox_f64(value)
    };
    let input = option(b"input");
    if is_undefined_value(input.get_nanbox_f64())
        || !crate::readline_helpers::has_method(input.get_nanbox_f64(), "on")
    {
        let message = b"input.on is not a function";
        let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
        crate::exception::throw_core(crate::error::CoreError::type_error(msg));
    }
    let output = option(b"output");

    let interface = crate::value::js_nanbox_pointer(js_object_alloc(0, 8) as i64);
    let interface = scope.root_nanbox_f64(interface);
    let set = |key: &[u8], value| set_value_field(interface.get_nanbox_f64(), key, value);
    set(RL_IF_INPUT, input.get_nanbox_f64());
    set(RL_IF_OUTPUT, output.get_nanbox_f64());
    set(RL_IF_PENDING_TEXT, boxed_str(b""));
    set(RL_IF_PENDING_PROMISE, undefined());
    set(RL_IF_ABORT_SIGNAL, undefined());
    set(RL_IF_ABORT_LISTENER, undefined());
    set(RL_IF_CLOSED, bool_value(false));
    let close = crate::fn_info!(readline_promises_close, 0; with_declared(0));
    let question = crate::fn_info!(readline_promises_question, 2; with_declared(2));
    for (key, info) in [(b"close".as_slice(), close), (b"question", question)] {
        set(key, readline_bound_method(info, interface.get_nanbox_f64()));
    }
    attach_interface_input(interface.get_nanbox_f64(), input.get_nanbox_f64());
    interface.get_nanbox_f64()
}

#[allow(non_snake_case)] // thunk name mirrors JS API surface
pub(crate) extern "C" fn thunk_readline_createInterface(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    opts: f64,
) -> f64 {
    readline_promises_create_interface(opts)
}

#[allow(non_snake_case)] // thunk name mirrors JS API surface
pub(crate) extern "C" fn thunk_readline_Interface(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    opts: f64,
) -> f64 {
    readline_promises_create_interface(opts)
}

fn number_to_i32(value: f64) -> i32 {
    let js = JSValue::from_bits(value.to_bits());
    if js.is_number() && value.is_finite() {
        return value as i32;
    }
    0
}

fn readline_action_auto_commit(value: f64) -> bool {
    object_field(value, RL_ACTION_AUTO)
        .map(is_true_value)
        .unwrap_or(true)
}

fn flush_readline_actions(value: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let field = |key| object_field(value.get_nanbox_f64(), key);
    let queue = field(RL_ACTION_QUEUE)
        .map(value_to_string)
        .unwrap_or_default();
    let empty = boxed_str(b"");
    set_value_field(value.get_nanbox_f64(), RL_ACTION_QUEUE, empty);
    set_value_field(
        value.get_nanbox_f64(),
        RL_ACTION_AUTO_PENDING,
        bool_value(false),
    );
    if !queue.is_empty() {
        call_write_value(field(RL_ACTION_OUTPUT).unwrap_or_else(undefined), &queue);
    }
}

extern "C" fn readline_auto_commit_callback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    flush_readline_actions(this_value(closure));
    undefined()
}

fn schedule_readline_auto_commit(value: &crate::gc::RuntimeHandle<'_>) {
    let pending = object_field(value.get_nanbox_f64(), RL_ACTION_AUTO_PENDING);
    if !readline_action_auto_commit(value.get_nanbox_f64()) || pending.is_some_and(is_true_value) {
        return;
    }
    set_value_field(
        value.get_nanbox_f64(),
        RL_ACTION_AUTO_PENDING,
        bool_value(true),
    );
    let info = crate::fn_info!(readline_auto_commit_callback, 0);
    let callback = readline_bound_method(info, value.get_nanbox_f64());
    let callback = crate::value::js_nanbox_get_pointer(callback);
    crate::timer::schedule_native_immediate(callback, &[], "Immediate");
}

/// Queues `sequence` and answers the `Readline` itself.
fn append_readline_action(value: f64, sequence: String) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let mut queue = object_field(value.get_nanbox_f64(), RL_ACTION_QUEUE)
        .map(value_to_string)
        .unwrap_or_default();
    queue.push_str(&sequence);
    let queue = boxed_str(queue.as_bytes());
    set_value_field(value.get_nanbox_f64(), RL_ACTION_QUEUE, queue);
    schedule_readline_auto_commit(&value);
    value.get_nanbox_f64()
}

extern "C" fn readline_action_clear_line(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    dir: f64,
) -> f64 {
    let value = this_value(closure);
    let mode = match number_to_i32(dir) {
        1 => 0,
        -1 => 1,
        _ => 2,
    };
    append_readline_action(value, format!("\x1b[{mode}K"))
}

extern "C" fn readline_action_clear_screen_down(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let value = this_value(closure);
    append_readline_action(value, "\x1b[0J".to_string())
}

extern "C" fn readline_action_cursor_to(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    x: f64,
    y: f64,
) -> f64 {
    let value = this_value(closure);
    let col = number_to_i32(x).saturating_add(1);
    let sequence = if is_null_or_undefined(y) {
        format!("\x1b[{col}G")
    } else {
        let row = number_to_i32(y).saturating_add(1);
        format!("\x1b[{row};{col}H")
    };
    append_readline_action(value, sequence)
}

extern "C" fn readline_action_move_cursor(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    dx: f64,
    dy: f64,
) -> f64 {
    let value = this_value(closure);
    let dx = number_to_i32(dx);
    let dy = number_to_i32(dy);
    let mut sequence = String::new();
    if dx > 0 {
        sequence.push_str(&format!("\x1b[{dx}C"));
    } else if dx < 0 {
        sequence.push_str(&format!("\x1b[{}D", dx.saturating_abs()));
    }
    if dy > 0 {
        sequence.push_str(&format!("\x1b[{dy}B"));
    } else if dy < 0 {
        sequence.push_str(&format!("\x1b[{}A", dy.saturating_abs()));
    }
    append_readline_action(value, sequence)
}

extern "C" fn readline_action_commit(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    flush_readline_actions(this_value(closure));
    promise_value(null_value())
}

extern "C" fn readline_action_rollback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(this_value(closure));
    let empty = boxed_str(b"");
    set_value_field(value.get_nanbox_f64(), RL_ACTION_QUEUE, empty);
    set_value_field(
        value.get_nanbox_f64(),
        RL_ACTION_AUTO_PENDING,
        bool_value(false),
    );
    value.get_nanbox_f64()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_promises_readline_new(output: f64, options: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let [output, options] = [output, options].map(|value| scope.root_nanbox_f64(value));
    let auto_commit = object_field(options.get_nanbox_f64(), b"autoCommit")
        .map(|v| !is_false_value(v))
        .unwrap_or(true);

    let readline = crate::value::js_nanbox_pointer(js_object_alloc(0, 8) as i64);
    let readline = scope.root_nanbox_f64(readline);
    let set = |key: &[u8], value| set_value_field(readline.get_nanbox_f64(), key, value);
    set(RL_ACTION_OUTPUT, output.get_nanbox_f64());
    set(RL_ACTION_QUEUE, boxed_str(b""));
    set(RL_ACTION_AUTO, bool_value(auto_commit));
    set(RL_ACTION_AUTO_PENDING, bool_value(false));
    let methods: [(&[u8], *const crate::closure::JsFunctionInfo); 6] = [
        (
            b"clearLine",
            crate::fn_info!(readline_action_clear_line, 1; with_declared(1)),
        ),
        (
            b"clearScreenDown",
            crate::fn_info!(readline_action_clear_screen_down, 0; with_declared(0)),
        ),
        (
            b"cursorTo",
            crate::fn_info!(readline_action_cursor_to, 2; with_declared(2)),
        ),
        (
            b"moveCursor",
            crate::fn_info!(readline_action_move_cursor, 2; with_declared(2)),
        ),
        (
            b"commit",
            crate::fn_info!(readline_action_commit, 0; with_declared(0)),
        ),
        (
            b"rollback",
            crate::fn_info!(readline_action_rollback, 0; with_declared(0)),
        ),
    ];
    for (key, info) in methods {
        set(key, readline_bound_method(info, readline.get_nanbox_f64()));
    }
    readline.get_nanbox_f64()
}

#[allow(non_snake_case)] // thunk name mirrors JS API surface
pub(crate) extern "C" fn thunk_readline_Readline(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    output: f64,
    options: f64,
) -> f64 {
    js_readline_promises_readline_new(output, options)
}

thunk!(
    thunk_fs_promises_constants,
    "node:fs/promises.constants is not callable."
);

#[cfg(test)]
#[path = "fs_promises_gc_tests.rs"]
mod gc_tests;
