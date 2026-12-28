//! File mutations leave the calling turn before touching the destination.
//! Iterable writes resume from promise reactions so native source callbacks
//! can run; a pending path stays owned until terminal completion.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::closure::{
    ClosureHeader, js_closure_alloc, js_closure_get_capture_f64, js_closure_set_capture_f64,
};

use super::validate;
use crate::buffer::bytes::ReadLease;

const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;

/// Capture layout for the parked operation. Slot 4 holds `Mode`.
const CAP_PATH: u32 = 0;
const CAP_DATA: u32 = 1;
const CAP_OPTIONS: u32 = 2;
const CAP_SINK: u32 = 3;
const CAP_MODE: u32 = 4;
/// What a write's options and source were when it was submitted, which later
/// changes to those objects do not alter: `SUBMIT_*` bits.
const CAP_SUBMITTED: u32 = 5;
/// The bytes of a view as they were at the call: a boxed `ReadLease`, or 0.
/// The caller may transfer or detach the buffer before the turn comes.
const CAP_HELD: u32 = 6;
const CAPTURE_COUNT: u32 = 7;
/// The signal or `mode` was invalid, or the signal was already
/// aborted: no request was queued. A later abort leaves a submitted request in place.
const SUBMIT_NONE: u8 = 1;
/// `flush: true`: the write waits for its open, then fsyncs.
const SUBMIT_FLUSH: u8 = 2;
/// A promise-form source read from JS (an iterable): its open was submitted.
const SUBMIT_ITERABLE: u8 = 4;

const MODE_APPEND_PROMISE: f64 = 0.0;
const MODE_WRITE_PROMISE: f64 = 1.0;
const MODE_APPEND_CALLBACK: f64 = 2.0;
const MODE_WRITE_CALLBACK: f64 = 3.0;
const MODE_UNLINK_PROMISE: f64 = 4.0;
const MODE_UNLINK_CALLBACK: f64 = 5.0;
/// The callback forms of a write to a file descriptor, with a `signal` or with
/// `flush`: node reaches those callbacks from JS, with `this` undefined.
const MODE_APPEND_CALLBACK_PLAIN: f64 = 6.0;
const MODE_WRITE_CALLBACK_PLAIN: f64 = 7.0;

crate::perry_thread_local! {
    /// Number of parked writes by decoded path. File-descriptor writes do not
    /// participate: an unlink has no fd form, so they can never alias it.
    static PENDING_PATH_WRITES: RefCell<HashMap<String, usize>> = RefCell::new(HashMap::new());
}

fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

fn is_append_file_mode(mode: f64) -> bool {
    mode == MODE_APPEND_PROMISE
        || mode == MODE_APPEND_CALLBACK
        || mode == MODE_APPEND_CALLBACK_PLAIN
}

fn is_write_file_mode(mode: f64) -> bool {
    mode == MODE_WRITE_PROMISE || mode == MODE_WRITE_CALLBACK || mode == MODE_WRITE_CALLBACK_PLAIN
}

fn is_write_mode(mode: f64) -> bool {
    is_append_file_mode(mode) || is_write_file_mode(mode)
}

/// The flag a write opens its path with when the options name none.
pub(crate) fn default_write_flag(mode: f64) -> &'static str {
    if is_append_file_mode(mode) { "a" } else { "w" }
}

fn is_promise_mode(mode: f64) -> bool {
    mode == MODE_APPEND_PROMISE || mode == MODE_WRITE_PROMISE || mode == MODE_UNLINK_PROMISE
}

fn path_key(path: f64) -> Option<String> {
    if super::numeric_fd_value(path).is_some() {
        return None;
    }
    unsafe { super::decode_path_value(path) }.map(super::FsPath::into_text)
}

fn track_pending_path_write(path: f64) {
    let Some(path) = path_key(path) else {
        return;
    };
    PENDING_PATH_WRITES.with(|writes| {
        *writes.borrow_mut().entry(path).or_insert(0) += 1;
    });
}

fn finish_pending_path_write(path: &str) {
    PENDING_PATH_WRITES.with(|writes| {
        let mut writes = writes.borrow_mut();
        let Some(count) = writes.get_mut(path) else {
            return;
        };
        *count -= 1;
        if *count == 0 {
            writes.remove(path);
        }
    });
}

/// Whether an async write already owns this path's earlier queue position.
/// Used by unlink to join the same timer queue instead of overtaking it.
pub(crate) fn has_pending_path_write(path: f64) -> bool {
    let Some(path) = path_key(path) else {
        return false;
    };
    PENDING_PATH_WRITES.with(|writes| writes.borrow().contains_key(&path))
}

/// Park `perform_deferred_fs_op` on the next event-loop turn with the
/// operation's five captured values.
///
/// The JS values are rooted across the closure allocation. `js_closure_alloc`
/// is a GC allocation, and under the default copied-minor scavenge a raw
/// NaN-boxed `f64` copy held only in a Rust local names from-space the moment
/// one runs — the same shape as the bare-pointer-across-allocation class the
/// moving collector made live. The closure itself needs no handle here:
/// `schedule_native_turn` roots it for exactly this reason (see
/// `schedule_callback_timer`'s own `RuntimeHandleScope`).
/// `provider` is node's async_hooks type for the form: FSREQCALLBACK for a
/// callback, FSREQPROMISE for a promise.
fn park(path: f64, data: f64, options: f64, sink: f64, mode: f64, provider: &'static str) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let path_handle = scope.root_nanbox_f64(path);
    let data_handle = scope.root_nanbox_f64(data);
    let sink_handle = scope.root_nanbox_f64(sink);
    let options = if is_write_mode(mode) {
        snapshot_write_options(options)
    } else {
        options
    };
    let options_handle = scope.root_nanbox_f64(options);
    let mut submitted = 0u8;
    let mut mode = mode;
    let mut held = 0.0;
    if is_write_mode(mode) {
        if super::stream::validate_write_file_options(options_handle.get_nanbox_f64()) {
            submitted |= SUBMIT_FLUSH;
        }
        if !super::write_mode_option_valid(options_handle.get_nanbox_f64()) {
            submitted |= SUBMIT_NONE;
        }
        if is_promise_mode(mode)
            && !super::stream::is_direct_write_data(data_handle.get_nanbox_f64())
        {
            submitted |= SUBMIT_ITERABLE;
        }
        // Last, as node's `checkAborted`: an option getter may have aborted it.
        if super::stream::write_file_signal_stops_submission(options_handle.get_nanbox_f64()) {
            submitted |= SUBMIT_NONE;
        }
        if submitted & SUBMIT_FLUSH != 0
            || super::numeric_fd_value(path_handle.get_nanbox_f64()).is_some()
            || unsafe { super::options_field_value(options_handle.get_nanbox_f64(), b"signal") }
                .is_some_and(|signal| !signal.is_undefined())
        {
            mode = match mode {
                MODE_APPEND_CALLBACK => MODE_APPEND_CALLBACK_PLAIN,
                MODE_WRITE_CALLBACK => MODE_WRITE_CALLBACK_PLAIN,
                _ => mode,
            };
        }
    }
    if is_write_mode(mode) {
        held = super::stream::hold_view_bytes(data_handle.get_nanbox_f64())
            .map_or(0.0, |bytes| Box::into_raw(Box::new(bytes)) as usize as f64);
    }
    let closure = js_closure_alloc(crate::fn_info!(perform_deferred_fs_op, 0), CAPTURE_COUNT);
    js_closure_set_capture_f64(closure, CAP_PATH, path_handle.get_nanbox_f64());
    js_closure_set_capture_f64(closure, CAP_DATA, data_handle.get_nanbox_f64());
    js_closure_set_capture_f64(closure, CAP_OPTIONS, options_handle.get_nanbox_f64());
    js_closure_set_capture_f64(closure, CAP_SINK, sink_handle.get_nanbox_f64());
    js_closure_set_capture_f64(closure, CAP_MODE, mode);
    js_closure_set_capture_f64(closure, CAP_SUBMITTED, f64::from(submitted));
    js_closure_set_capture_f64(closure, CAP_HELD, held);
    // Zero delay: the operation runs on the next turn of whichever loop is
    // driving — the generated event loop, or the poll loop an `await` spins.
    // A pending callback timer is a live event source, so a program that ends
    // by draining its loop still performs it; `process.exit()` performs it
    // without settling it (`perform_parked_at_exit`).
    EXIT_DRAIN.get_or_init(|| drain_parked);
    let _ = crate::timer::schedule_native_turn(closure as i64, provider);
    if is_write_mode(mode) {
        track_pending_path_write(path_handle.get_nanbox_f64());
    }
}

/// node reads a write's options before its first request, so the parked
/// operation keeps a plain copy of the fields it consumes: later changes to the
/// caller's object, and getters, do not reach the turn or the exit path.
fn snapshot_write_options(options: f64) -> f64 {
    let value = crate::value::JSValue::from_bits(options.to_bits());
    if !value.is_pointer() {
        return options;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let copy = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
    for field in [
        b"encoding".as_slice(),
        b"signal",
        b"flag",
        b"flags",
        b"flush",
        b"mode",
    ] {
        let read = unsafe { super::options_field_value(options.get_nanbox_f64(), field) };
        let Some(field_value) = read else {
            continue;
        };
        let field_value = scope.root_nanbox_f64(f64::from_bits(field_value.bits()));
        let key = scope.root_string_ptr(crate::string::js_string_from_bytes(
            field.as_ptr(),
            field.len() as u32,
        ));
        copy.with_mut_ptr(|copy| {
            key.with_const_ptr(|key| {
                crate::object::js_object_set_field_by_name(copy, key, field_value.get_nanbox_f64())
            })
        });
    }
    copy.with_mut_ptr(|copy: *mut crate::object::ObjectHeader| {
        crate::value::js_nanbox_pointer(copy as i64)
    })
}

/// Park a promise-form operation and hand back its PENDING promise.
///
/// Every JS value here is held across two allocations (`js_promise_new` and,
/// inside `park`, the closure plus the timer's async-resource init), so the
/// returned promise is re-read from its handle rather than from the local that
/// created it.
fn park_promise(path: f64, data: f64, options: f64, mode: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let path_handle = scope.root_nanbox_f64(path);
    let data_handle = scope.root_nanbox_f64(data);
    let options_handle = scope.root_nanbox_f64(options);
    let promise = crate::promise::js_promise_new();
    let promise_handle = scope.root_nanbox_f64(f64::from_bits(
        crate::value::JSValue::pointer(promise as *const u8).bits(),
    ));
    park(
        path_handle.get_nanbox_f64(),
        data_handle.get_nanbox_f64(),
        options_handle.get_nanbox_f64(),
        promise_handle.get_nanbox_f64(),
        mode,
        "FSREQPROMISE",
    );
    promise_handle.get_nanbox_f64()
}

/// `fs.promises.appendFile(path, data[, options])`.
pub(crate) fn defer_append_file_promise(path: f64, data: f64, options: f64) -> f64 {
    defer_file_write_promise(path, data, options, MODE_APPEND_PROMISE)
}

/// `fs.promises.writeFile(path, data[, options])`.
pub(crate) fn defer_write_file_promise(path: f64, data: f64, options: f64) -> f64 {
    defer_file_write_promise(path, data, options, MODE_WRITE_PROMISE)
}

fn defer_file_write_promise(path: f64, data: f64, options: f64, mode: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let path = scope.root_nanbox_f64(path);
    let data = scope.root_nanbox_f64(data);
    let options = scope.root_nanbox_f64(options);
    validate::validate_path_or_fd("path", path.get_nanbox_f64(), "write");
    options.set_nanbox_f64(validate::validate_string_or_object_options(
        "options",
        options.get_nanbox_f64(),
    ));
    super::stream::validate_write_file_source(data.get_nanbox_f64());
    let (path, data, options) = (
        path.get_nanbox_f64(),
        data.get_nanbox_f64(),
        options.get_nanbox_f64(),
    );
    // A FileHandle is in use from the call on, so that its `close()` waits.
    if super::filehandle_object_fd(path).is_some() {
        return write_file_to_handle(path, data, options);
    }
    park_promise(path, data, options, mode)
}

/// `writeFile` and `appendFile` of a FileHandle: both write at its position.
/// What an option getter or the iterable throws rejects the promise too.
pub(crate) fn write_file_to_handle(target: f64, data: f64, options: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let data = scope.root_nanbox_f64(data);
    let options = scope.root_nanbox_f64(options);
    let sink = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        crate::promise::js_promise_new() as i64,
    ));
    let written = crate::exception::catch_js_throw(|| {
        let started = super::try_start_deferred_write_file(
            target.get_nanbox_f64(),
            data.get_nanbox_f64(),
            options.get_nanbox_f64(),
            sink.get_nanbox_f64(),
            MODE_WRITE_PROMISE,
            None,
        )?;
        if !started {
            unsafe {
                super::stream::write_file_path_or_fd(
                    target.get_nanbox_f64(),
                    data.get_nanbox_f64(),
                    options.get_nanbox_f64(),
                    "a",
                    None,
                    true,
                    false,
                )?;
            }
        }
        Ok(started)
    });
    match written.and_then(|written| written) {
        Ok(true) => sink.get_nanbox_f64(),
        Ok(false) => super::promise_undefined_fs(),
        Err(err) => super::promise_rejected_fs(err),
    }
}

/// `fs.promises.unlink(path)` when a write to `path` is already parked.
pub(crate) fn defer_unlink_promise(path: f64) -> f64 {
    validate::validate_path("path", path);
    park_promise(path, undefined(), undefined(), MODE_UNLINK_PROMISE)
}

/// `fs.appendFile(path, data[, options], cb)`.
pub(crate) fn defer_append_file_callback(
    path: f64,
    data: f64,
    options: f64,
    callback: *const ClosureHeader,
) {
    validate::validate_path_or_fd("path", path, "write");
    let options = validate::validate_string_or_object_options("options", options);
    park(
        path,
        data,
        options,
        callback_sink_value(callback),
        MODE_APPEND_CALLBACK,
        "FSREQCALLBACK",
    );
}

/// `fs.writeFile(path, data[, options], cb)`.
pub(crate) fn defer_write_file_callback(
    path: f64,
    data: f64,
    options: f64,
    callback: *const ClosureHeader,
) {
    validate::validate_path_or_fd("path", path, "write");
    let options = validate::validate_string_or_object_options("options", options);
    park(
        path,
        data,
        options,
        callback_sink_value(callback),
        MODE_WRITE_CALLBACK,
        "FSREQCALLBACK",
    );
}

/// `fs.unlink(path, callback)` when a write to `path` is already parked.
pub(crate) fn defer_unlink_callback(path: f64, callback: *const ClosureHeader) {
    validate::validate_path("path", path);
    park(
        path,
        undefined(),
        undefined(),
        callback_sink_value(callback),
        MODE_UNLINK_CALLBACK,
        "FSREQCALLBACK",
    );
}

fn callback_sink_value(callback: *const ClosureHeader) -> f64 {
    if callback.is_null() {
        undefined()
    } else {
        f64::from_bits(crate::value::JSValue::pointer(callback as *const u8).bits())
    }
}

fn callback_from_sink(sink: f64) -> *const ClosureHeader {
    super::extract_closure_ptr(sink)
}

/// The parked operation. Runs on a later event-loop turn; never on the turn
/// that scheduled it, which is the whole point.
extern "C" fn perform_deferred_fs_op(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let mode = js_closure_get_capture_f64(closure, CAP_MODE);
    // The operation allocates (error values, decoded strings), so the captured
    // JS values are read through handles rather than held raw across it — the
    // sink especially, which is used AFTER the operation returns.
    let scope = crate::gc::RuntimeHandleScope::new();
    let path_handle = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, CAP_PATH));
    let data_handle = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, CAP_DATA));
    let options_handle = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, CAP_OPTIONS));
    let sink_handle = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, CAP_SINK));
    let held = take_held(js_closure_get_capture_f64(closure, CAP_HELD));
    let pending_path = if is_write_mode(mode) {
        path_key(path_handle.get_nanbox_f64())
    } else {
        None
    };

    if (mode == MODE_UNLINK_PROMISE || mode == MODE_UNLINK_CALLBACK)
        && has_pending_path_write(path_handle.get_nanbox_f64())
    {
        let provider = if is_promise_mode(mode) {
            "FSREQPROMISE"
        } else {
            "FSREQCALLBACK"
        };
        park(
            path_handle.get_nanbox_f64(),
            data_handle.get_nanbox_f64(),
            options_handle.get_nanbox_f64(),
            sink_handle.get_nanbox_f64(),
            mode,
            provider,
        );
        return undefined();
    }

    // A throw from inside a timer callback would terminate the process; every
    // path that used to throw synchronously has already run on the calling
    // turn, so anything caught here is routed to the operation's own sink.
    let outcome = crate::exception::catch_js_throw(|| {
        let path = path_handle.get_nanbox_f64();
        let data = data_handle.get_nanbox_f64();
        let options = options_handle.get_nanbox_f64();
        if is_write_mode(mode) {
            if super::try_start_deferred_write_file(
                path,
                data,
                options,
                sink_handle.get_nanbox_f64(),
                mode,
                pending_path.clone(),
            )? {
                return Ok(true);
            }
        }
        perform_effect(mode, path, data, options, held.as_deref(), true).map(|()| false)
    });
    let error = match outcome {
        Ok(Ok(true)) => return undefined(),
        Ok(Ok(false)) => None,
        Ok(Err(error)) | Err(error) => Some(error),
    };
    complete_deferred_write(
        sink_handle.get_nanbox_f64(),
        mode,
        pending_path.as_deref(),
        error,
    );
    undefined()
}

fn take_held(ticket: f64) -> Option<Box<ReadLease>> {
    let held = ticket as usize as *mut ReadLease;
    // Each parked operation is performed once, on its turn or at exit.
    (!held.is_null()).then(|| unsafe { Box::from_raw(held) })
}

/// The operation's effect on the file system, without settling its sink.
fn perform_effect(
    mode: f64,
    path: f64,
    data: f64,
    options: f64,
    held: Option<&ReadLease>,
    check_signal: bool,
) -> Result<(), f64> {
    if mode == MODE_UNLINK_PROMISE || mode == MODE_UNLINK_CALLBACK {
        return unsafe { super::js_fs_unlink_result(path).map_err(|error| error.value()) };
    }
    unsafe {
        super::stream::write_file_path_or_fd(
            path,
            data,
            options,
            default_write_flag(mode),
            held.map(|bytes| &**bytes),
            check_signal,
            false,
        )
    }
}

/// The largest source that node's `fs.promises.writeFile` / `appendFile`
/// writes in a single request; a larger one is written chunk by chunk from JS
/// after the open.
const PROMISE_ONE_REQUEST_BYTES: usize = 512 * 1024;

/// The end of the process (`process.exit()`, a fatal exit) performs the
/// operations still parked, in the order they were queued, as libuv's
/// threadpool finishes the requests already queued. No promise or callback
/// settles. A write whose later requests node issues from JS gets only its
/// first one, the open: a source read from JS (an iterable), a `flush: true`
/// write to a path, or a promise-form source over one request. A source that
/// node rejects is never opened.
pub(crate) fn perform_parked_at_exit() {
    if let Some(drain) = EXIT_DRAIN.get() {
        drain();
    }
}

/// Installed by `park`, the only producer. Every exit path reaches
/// `perform_parked_at_exit`, so a direct call would link the fs write paths into
/// programs that never park an operation.
static EXIT_DRAIN: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

fn drain_parked() {
    let scope = crate::gc::RuntimeHandleScope::new();
    let parked: crate::gc::RootedSlice<'_> =
        crate::timer::take_native_turns(perform_deferred_fs_op as *const u8)
            .into_iter()
            .map(|closure| scope.root_raw_const_ptr(closure as *const ClosureHeader))
            .collect();
    // A throw (an options getter) skips only its own operation.
    for handle in &parked {
        let _ = crate::exception::catch_js_throw(|| perform_at_exit(handle));
    }
}

fn perform_at_exit(handle: &crate::gc::RuntimeHandle<'_>) -> Result<(), f64> {
    // Captures are read through the rooted closure after every probe that
    // allocates, so a collection that moves them is never read stale.
    let capture = |slot| {
        handle.with_const_ptr(|closure: *const ClosureHeader| {
            js_closure_get_capture_f64(closure, slot)
        })
    };
    let mode = capture(CAP_MODE);
    if !is_write_mode(mode) {
        return perform_effect(
            mode,
            capture(CAP_PATH),
            capture(CAP_DATA),
            capture(CAP_OPTIONS),
            None,
            false,
        );
    }
    let held = take_held(capture(CAP_HELD));
    let submitted = capture(CAP_SUBMITTED) as u8;
    if submitted & SUBMIT_NONE != 0 {
        return Ok(());
    }
    // A file descriptor has no open: node's first request is the write itself.
    let to_fd = super::numeric_fd_value(capture(CAP_PATH)).is_some();
    let len = match &held {
        Some(bytes) => Some(bytes.len()),
        None => super::stream::direct_write_data_len(capture(CAP_DATA), capture(CAP_OPTIONS)),
    };
    let open_only = match len {
        Some(len) => {
            !to_fd
                && (submitted & SUBMIT_FLUSH != 0
                    || (is_promise_mode(mode) && len > PROMISE_ONE_REQUEST_BYTES))
        }
        // Only the promise form reads an iterable; the callback form rejects it.
        None if submitted & SUBMIT_ITERABLE != 0 => true,
        None => return Ok(()),
    };
    if open_only {
        open_for_write(mode, capture(CAP_PATH), capture(CAP_OPTIONS));
        return Ok(());
    }
    perform_effect(
        mode,
        capture(CAP_PATH),
        capture(CAP_DATA),
        capture(CAP_OPTIONS),
        held.as_deref(),
        false,
    )
}

/// The open a write to a path starts with: `w` truncates, `a` creates.
fn open_for_write(mode: f64, path: f64, options: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    if let Some(path) = unsafe { super::decode_path_value(path) } {
        let options = options.get_nanbox_f64();
        let _ = super::open_file_for_write(&path, options, default_write_flag(mode));
    }
}

pub(crate) fn complete_deferred_write(
    sink: f64,
    mode: f64,
    pending_path: Option<&str>,
    error: Option<f64>,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let sink = scope.root_nanbox_f64(sink);
    let error = error.map(|error| scope.root_nanbox_f64(error));
    if let Some(path) = pending_path {
        finish_pending_path_write(path);
    }
    if is_promise_mode(mode) {
        let promise = crate::value::js_nanbox_get_pointer(sink.get_nanbox_f64())
            as *mut crate::promise::Promise;
        if !promise.is_null() {
            match error {
                None => crate::promise::js_promise_resolve(promise, undefined()),
                Some(error) => crate::promise::js_promise_reject(promise, error.get_nanbox_f64()),
            }
        }
    } else {
        let callback = callback_from_sink(sink.get_nanbox_f64());
        if !callback.is_null() && (mode == MODE_APPEND_CALLBACK || mode == MODE_WRITE_CALLBACK) {
            let error = error.map(|error| error.get_nanbox_f64());
            super::callbacks::call_request_cb(
                callback,
                error.unwrap_or(f64::from_bits(crate::value::TAG_NULL)),
            );
        } else if !callback.is_null() {
            match error {
                None => super::callbacks::call_cb0(callback),
                Some(error) => unsafe {
                    super::callbacks::call_cb_err1(callback, error.get_nanbox_f64())
                },
            }
        }
    }
}
