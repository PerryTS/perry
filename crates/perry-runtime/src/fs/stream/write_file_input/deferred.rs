//! Resumable iterable writes. Native read turns must run outside the write callback.

use super::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::Write;

const ITERATOR: usize = 0;
const SINK: usize = 1;
const PENDING: usize = 2;
const ERROR: usize = 3;
const SIGNAL: usize = 4;
const ABORT_LISTENER: usize = 5;

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Pulling,
    WaitingNext,
    HandlingNext,
    WaitingReturn,
}

enum Destination {
    Path { file: std::fs::File, path: String },
    BorrowedFd(i32),
}

struct Operation {
    roots: [f64; 8],
    destination: Option<Destination>,
    pending_path: Option<String>,
    mode: f64,
    encoding: i32,
    flush: bool,
    async_iterator: bool,
    phase: Phase,
}

impl Operation {
    fn writes_to(&self, fd: i32) -> bool {
        matches!(self.destination, Some(Destination::BorrowedFd(own)) if own == fd)
    }
}

/// A `FileHandle.close()` called while writes still use the descriptor.
struct ClosingHandle {
    fd: i32,
    handle: f64,
    promise: f64,
}

crate::perry_thread_local! {
    static OPERATIONS: RefCell<HashMap<usize, Operation>> = RefCell::new(HashMap::new());
    static CLOSING_HANDLES: RefCell<Vec<ClosingHandle>> = const { RefCell::new(Vec::new()) };
    static WRITERS: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) };
    static NEXT_OPERATION: Cell<usize> = const { Cell::new(1) };
}

fn scan_pending(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    OPERATIONS.with(|operations| {
        for operation in operations.borrow_mut().values_mut() {
            for value in &mut operation.roots {
                visitor.visit_nanbox_f64_slot(value);
            }
        }
    });
    CLOSING_HANDLES.with(|closing| {
        for close in closing.borrow_mut().iter_mut() {
            visitor.visit_nanbox_f64_slot(&mut close.handle);
            visitor.visit_nanbox_f64_slot(&mut close.promise);
        }
    });
}

fn register_scanner() {
    crate::gc::gc_register_mutable_root_scanner_named_once(
        "crate::fs::pending_iterable_writes",
        scan_pending,
    );
}

fn has_writes_to(fd: i32) -> bool {
    WRITERS.with(|writers| writers.borrow().contains(&fd))
        || OPERATIONS.with(|operations| operations.borrow().values().any(|op| op.writes_to(fd)))
}

/// `close()` waits for the `writer()` of `fd`, of which there is one at a time,
/// and for its syncs. Each ends with a [`release_writer`].
pub(crate) fn hold_for_writer(fd: i32) {
    WRITERS.with(|writers| writers.borrow_mut().push(fd));
}

/// A writer or a sync of `fd` ended: a `close()` that waited for the last one
/// runs now.
pub(crate) fn release_writer(fd: i32) {
    WRITERS.with(|writers| {
        let mut writers = writers.borrow_mut();
        if let Some(at) = writers.iter().position(|held| *held == fd) {
            writers.swap_remove(at);
        }
    });
    close_waiting_handle(fd);
}

pub(crate) fn is_closing(fd: i32) -> bool {
    CLOSING_HANDLES.with(|closing| closing.borrow().iter().any(|close| close.fd == fd))
}

/// The promise of a `close()` that waits for the writes still using `fd`;
/// `None` when there are none, and the handle can close now.
pub(crate) fn close_after_writes(fd: i32, handle: f64) -> Option<f64> {
    if !has_writes_to(fd) {
        return None;
    }
    let waiting = CLOSING_HANDLES.with(|closing| {
        let closing = closing.borrow();
        closing.iter().find(|c| c.fd == fd).map(|c| c.promise)
    });
    if waiting.is_some() {
        return waiting;
    }
    register_scanner();
    let scope = crate::gc::RuntimeHandleScope::new();
    let handle = scope.root_nanbox_f64(handle);
    let promise = crate::value::js_nanbox_pointer(crate::promise::js_promise_new() as i64);
    CLOSING_HANDLES.with(|closing| {
        closing.borrow_mut().push(ClosingHandle {
            fd,
            handle: handle.get_nanbox_f64(),
            promise,
        })
    });
    Some(promise)
}

fn close_waiting_handle(fd: i32) {
    if has_writes_to(fd) {
        return;
    }
    let close = CLOSING_HANDLES.with(|closing| {
        let mut closing = closing.borrow_mut();
        let at = closing.iter().position(|close| close.fd == fd)?;
        Some(closing.swap_remove(at))
    });
    let Some(close) = close else {
        return;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise = scope.root_nanbox_f64(close.promise);
    close_filehandle_fd(fd, close.handle);
    crate::promise::js_promise_resolve(
        crate::value::js_nanbox_get_pointer(promise.get_nanbox_f64())
            as *mut crate::promise::Promise,
        undefined_value(),
    );
}

/// The signal of the operation, read from its options once, has aborted.
fn check_operation_aborted(signal: f64) -> Result<(), f64> {
    check_write_file_aborted(crate::event_target_hook_slots::abort_signal_ptr_from_value(
        signal,
    ))
}

fn operation_id(closure: *const ClosureHeader) -> usize {
    js_closure_get_capture_ptr(closure, 0) as usize
}

fn snapshot<'a>(
    scope: &'a crate::gc::RuntimeHandleScope,
    id: usize,
) -> Option<Vec<crate::gc::RuntimeHandle<'a>>> {
    let values = OPERATIONS.with(|operations| {
        operations
            .borrow()
            .get(&id)
            .map(|operation| operation.roots)
    })?;
    Some(scope.root_nanbox_f64_slice(&values))
}

fn phase_is(id: usize, phase: Phase) -> bool {
    OPERATIONS.with(|operations| {
        operations
            .borrow()
            .get(&id)
            .is_some_and(|operation| operation.phase == phase)
    })
}

fn transition(id: usize, from: Phase, to: Phase) -> bool {
    OPERATIONS.with(|operations| {
        let mut operations = operations.borrow_mut();
        let Some(operation) = operations.get_mut(&id) else {
            return false;
        };
        if operation.phase != from {
            return false;
        }
        operation.phase = to;
        operation.roots[PENDING] = undefined_value();
        true
    })
}

fn finish(id: usize, success: bool) {
    let operation = OPERATIONS.with(|operations| operations.borrow_mut().remove(&id));
    let Some(operation) = operation else {
        return;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let roots = scope.root_nanbox_f64_slice(&operation.roots);
    let fd = match operation.destination {
        Some(Destination::BorrowedFd(fd)) => Some(fd),
        _ => None,
    };
    if roots[ABORT_LISTENER].get_nanbox_f64().to_bits() != crate::value::TAG_UNDEFINED {
        let event = scope.root_nanbox_f64(string_value(b"abort"));
        if let Some(signal) = crate::event_target_hook_slots::abort_signal_ptr_from_value(
            roots[SIGNAL].get_nanbox_f64(),
        ) {
            crate::event_target_hook_slots::js_abort_signal_remove_listener(
                signal,
                event.get_nanbox_f64(),
                roots[ABORT_LISTENER].get_nanbox_f64(),
            );
        }
    }
    crate::fs::complete_deferred_write(
        roots[SINK].get_nanbox_f64(),
        operation.mode,
        operation.pending_path.as_deref(),
        (!success).then(|| roots[ERROR].get_nanbox_f64()),
    );
    if let Some(fd) = fd {
        close_waiting_handle(fd);
    }
}

fn await_result(id: usize, value: f64, returning: bool) {
    let result = crate::exception::catch_js_throw(|| {
        let scope = crate::gc::RuntimeHandleScope::new();
        let value = scope.root_nanbox_f64(value);
        let promise = if crate::promise::js_value_is_promise(value.get_nanbox_f64()) != 0 {
            crate::value::js_nanbox_get_pointer(value.get_nanbox_f64())
                as *mut crate::promise::Promise
        } else {
            crate::promise::js_promise_resolved(value.get_nanbox_f64())
        };
        let promise = scope.root_raw_mut_ptr(promise);
        let expected = if returning {
            Phase::WaitingReturn
        } else {
            Phase::WaitingNext
        };
        OPERATIONS.with(|operations| {
            if let Some(operation) = operations.borrow_mut().get_mut(&id) {
                if operation.phase == expected {
                    operation.roots[PENDING] =
                        promise.with_mut_ptr(|promise: *mut crate::promise::Promise| {
                            crate::value::js_nanbox_pointer(promise as i64)
                        });
                }
            }
        });
        let (fulfilled, rejected) = if returning {
            (
                crate::fn_info!(return_fulfilled, 1; with_declared(1)),
                crate::fn_info!(return_rejected, 1; with_declared(1)),
            )
        } else {
            (
                crate::fn_info!(next_fulfilled, 1; with_declared(1)),
                crate::fn_info!(next_rejected, 1; with_declared(1)),
            )
        };
        let fulfilled = scope.root_raw_mut_ptr(js_closure_alloc(fulfilled, 1));
        fulfilled.with_mut_ptr(|closure| {
            crate::closure::closure_set_capture_word(closure, 0, id as i64)
        });
        let rejected = scope.root_raw_mut_ptr(js_closure_alloc(rejected, 1));
        rejected.with_mut_ptr(|closure| {
            crate::closure::closure_set_capture_word(closure, 0, id as i64)
        });
        promise.with_mut_ptr(|promise_ptr| {
            fulfilled.with_const_ptr(|fulfilled_ptr| {
                rejected.with_const_ptr(|rejected_ptr| {
                    crate::promise::js_promise_attach_handlers(
                        promise_ptr,
                        fulfilled_ptr,
                        rejected_ptr,
                    )
                })
            })
        });
    });
    if let Err(error) = result {
        if returning {
            finish(id, false);
        } else {
            fail(id, error);
        }
    }
}

fn fail(id: usize, error: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let error = scope.root_nanbox_f64(error);
    let destination = OPERATIONS.with(|operations| {
        let mut operations = operations.borrow_mut();
        let operation = operations.get_mut(&id)?;
        if operation.phase == Phase::WaitingReturn {
            return None;
        }
        operation.phase = Phase::WaitingReturn;
        operation.roots[ERROR] = error.get_nanbox_f64();
        operation.roots[PENDING] = undefined_value();
        // An opened file closes now. A borrowed descriptor stays in use until
        // the iterator has closed.
        let opened = matches!(operation.destination, Some(Destination::Path { .. }));
        Some(opened.then(|| operation.destination.take()))
    });
    let Some(destination) = destination else {
        return;
    };
    drop(destination);
    let Some(roots) = snapshot(&scope, id) else {
        return;
    };
    if roots[ITERATOR].get_nanbox_f64().to_bits() == crate::value::TAG_UNDEFINED {
        return finish(id, false);
    }
    let returned = crate::exception::catch_js_throw(|| unsafe {
        crate::runtime_state_key!(b"return").call_value(
            roots[ITERATOR].get_nanbox_f64(),
            std::ptr::null(),
            0,
        )
    });
    match returned {
        Ok(value) => await_result(id, value, true),
        Err(_) => finish(id, false),
    }
}

/// `for await` does not call `return()` of an async iterator that failed
/// itself; it does for a sync one.
fn fail_from_iterator(id: usize, error: f64) {
    OPERATIONS.with(|operations| {
        if let Some(operation) = operations.borrow_mut().get_mut(&id) {
            if operation.async_iterator {
                operation.roots[ITERATOR] = undefined_value();
            }
        }
    });
    fail(id, error);
}

fn pull(id: usize) {
    if !transition(id, Phase::Pulling, Phase::WaitingNext) {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let Some(roots) = snapshot(&scope, id) else {
        return;
    };
    let result = crate::exception::catch_js_throw(|| {
        check_operation_aborted(roots[SIGNAL].get_nanbox_f64())?;
        Ok(unsafe {
            crate::object::js_native_call_method(
                roots[ITERATOR].get_nanbox_f64(),
                b"next".as_ptr().cast(),
                4,
                std::ptr::null(),
                0,
            )
        })
    });
    match result {
        Ok(Ok(value)) => await_result(id, value, false),
        Ok(Err(error)) => fail(id, error),
        Err(error) => fail_from_iterator(id, error),
    }
}

/// `flush: true` reaches the disk before the write settles.
fn flush_destination(id: usize) -> Result<(), f64> {
    let flushed = OPERATIONS.with(|operations| match operations.borrow().get(&id) {
        Some(Operation {
            flush: true,
            destination: Some(Destination::Path { file, path }),
            ..
        }) => sync_file(file, false).map_err(|error| (error, path.clone())),
        _ => Ok(()),
    });
    flushed.map_err(|(error, path)| unsafe { build_fs_error_value(&error, "fsync", &path) })
}

fn consume_result(id: usize, value: f64) -> Result<bool, f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let Some(roots) = snapshot(&scope, id) else {
        return Ok(false);
    };
    check_operation_aborted(roots[SIGNAL].get_nanbox_f64())?;
    let Some((chunk, done)) = iterator_result_value_done(value.get_nanbox_f64()) else {
        throw_plain_type_error_value("Iterator result is not an object");
    };
    let chunk = scope.root_nanbox_f64(chunk);
    if done {
        flush_destination(id)?;
        return Ok(true);
    }
    let encoding = OPERATIONS.with(|operations| {
        operations
            .borrow()
            .get(&id)
            .map_or(0, |operation| operation.encoding)
    });
    // A chunk that cannot be converted is no failure of the iterator, which must close.
    let bytes = crate::exception::catch_js_throw(|| {
        write_file_chunk_bytes(chunk.get_nanbox_f64(), encoding)
    })
    .flatten()?;
    // No JS or managed allocation runs under this borrow; error values are built afterward.
    let written = OPERATIONS.with(|operations| {
        let mut operations = operations.borrow_mut();
        let Some(operation) = operations.get_mut(&id) else {
            return Ok(None);
        };
        if operation.phase != Phase::HandlingNext {
            return Ok(None);
        }
        match operation.destination.as_mut() {
            Some(Destination::BorrowedFd(fd)) => Ok(Some(*fd)),
            Some(Destination::Path { file, path }) => file
                .write_all(&bytes)
                .map(|()| None)
                .map_err(|error| (error, path.clone())),
            None => Ok(None),
        }
    });
    match written {
        Ok(Some(fd)) => write_fd_chunk_result(fd, &bytes).map_err(|error| error.value())?,
        Ok(None) => {}
        Err((error, path)) => return Err(unsafe { build_fs_error_value(&error, "write", &path) }),
    }
    Ok(false)
}

extern "C" fn next_fulfilled(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let id = operation_id(closure);
    if !transition(id, Phase::WaitingNext, Phase::HandlingNext) {
        return undefined_value();
    }
    match crate::exception::catch_js_throw(|| consume_result(id, value)) {
        Ok(Ok(true)) if phase_is(id, Phase::HandlingNext) => finish(id, true),
        Ok(Ok(false)) => {
            if transition(id, Phase::HandlingNext, Phase::Pulling) {
                pull(id);
            }
        }
        Ok(Err(error)) => fail(id, error),
        Err(error) => fail_from_iterator(id, error),
        _ => {}
    }
    undefined_value()
}

extern "C" fn next_rejected(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    error: f64,
) -> f64 {
    let id = operation_id(closure);
    if transition(id, Phase::WaitingNext, Phase::HandlingNext) {
        fail_from_iterator(id, error);
    }
    undefined_value()
}

extern "C" fn return_fulfilled(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    let id = operation_id(closure);
    if phase_is(id, Phase::WaitingReturn) {
        finish(id, false);
    }
    undefined_value()
}

extern "C" fn return_rejected(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _reason: f64,
) -> f64 {
    return_fulfilled(closure, _this, _reason)
}

extern "C" fn abort(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _event: f64,
) -> f64 {
    let id = operation_id(closure);
    let active = OPERATIONS.with(|operations| {
        operations
            .borrow()
            .get(&id)
            .is_some_and(|operation| operation.phase != Phase::WaitingReturn)
    });
    if active {
        let error = crate::event_target_hook_slots::js_abort_error_value();
        fail(id, error);
    }
    undefined_value()
}

extern "C" fn pull_tick(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    pull(operation_id(closure));
    undefined_value()
}

fn start(id: usize) {
    let result = crate::exception::catch_js_throw(|| {
        let scope = crate::gc::RuntimeHandleScope::new();
        let Some(roots) = snapshot(&scope, id) else {
            return Ok(());
        };
        if roots[SIGNAL].get_nanbox_f64().to_bits() != crate::value::TAG_UNDEFINED {
            let listener = scope.root_raw_mut_ptr(js_closure_alloc(
                crate::fn_info!(abort, 1; with_declared(1)),
                1,
            ));
            listener.with_mut_ptr(|closure| {
                crate::closure::closure_set_capture_word(closure, 0, id as i64)
            });
            OPERATIONS.with(|operations| {
                if let Some(operation) = operations.borrow_mut().get_mut(&id) {
                    operation.roots[ABORT_LISTENER] =
                        listener.with_mut_ptr(|listener: *mut ClosureHeader| {
                            crate::value::js_nanbox_pointer(listener as i64)
                        });
                }
            });
            let event = scope.root_string_ptr(js_string_from_bytes(b"abort".as_ptr(), 5));
            if let Some(signal) = crate::event_target_hook_slots::abort_signal_ptr_from_value(
                roots[SIGNAL].get_nanbox_f64(),
            ) {
                unsafe {
                    event.with_const_ptr(|event_ptr| {
                        listener.with_mut_ptr::<ClosureHeader, _>(|listener_ptr| {
                            crate::event_target_hook_slots::js_event_target_add_event_listener(
                                signal,
                                event_ptr,
                                listener_ptr as i64,
                            )
                        })
                    });
                }
            }
            check_operation_aborted(roots[SIGNAL].get_nanbox_f64())?;
        }
        let closure = scope.root_raw_mut_ptr(js_closure_alloc(
            crate::fn_info!(pull_tick, 0; with_declared(0)),
            1,
        ));
        closure.with_mut_ptr(|closure| {
            crate::closure::closure_set_capture_word(closure, 0, id as i64)
        });
        closure.with_mut_ptr::<ClosureHeader, _>(|closure_ptr| {
            crate::builtins::js_queue_microtask(closure_ptr as i64)
        });
        Ok(())
    });
    match result {
        Ok(Ok(())) => {}
        Ok(Err(error)) | Err(error) => fail(id, error),
    }
}

pub(crate) fn try_start_deferred_write_file(
    path: f64,
    data: f64,
    options: f64,
    sink: f64,
    mode: f64,
    pending_path: Option<String>,
) -> Result<bool, f64> {
    if is_direct_write_data(data) {
        return Ok(false);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let path = scope.root_nanbox_f64(path);
    let data = scope.root_nanbox_f64(data);
    let options = scope.root_nanbox_f64(options);
    let sink = scope.root_nanbox_f64(sink);
    validate::validate_path_or_fd("path", path.get_nanbox_f64(), "write");
    options.set_nanbox_f64(validate::validate_string_or_object_options(
        "options",
        options.get_nanbox_f64(),
    ));
    let flush = validate_write_file_options(options.get_nanbox_f64());
    validate_write_file_source(data.get_nanbox_f64());
    let signal = write_file_signal_from_options(options.get_nanbox_f64())?;
    check_write_file_aborted(signal)?;
    let signal = scope.root_nanbox_f64(if signal.is_some() {
        unsafe {
            options_field_value(options.get_nanbox_f64(), b"signal")
                .map_or_else(undefined_value, |value| f64::from_bits(value.bits()))
        }
    } else {
        undefined_value()
    });
    let encoding = encoding_tag_from_options(options.get_nanbox_f64());
    let destination = if let Some(fd) = numeric_fd_value(path.get_nanbox_f64()) {
        Destination::BorrowedFd(fd)
    } else {
        let decoded = unsafe { decode_path_value(path.get_nanbox_f64()) }
            .unwrap_or_else(|| validate::throw_invalid_path_arg("path", path.get_nanbox_f64()));
        let flag = crate::fs::default_write_flag(mode);
        let file = open_file_for_write(&decoded, options.get_nanbox_f64(), flag)
            .map_err(|error| unsafe { build_fs_error_value(&error, "open", &decoded) })?;
        Destination::Path {
            file,
            path: decoded.into_text(),
        }
    };
    // Keep the owned File outside the throw trap so a user iterator throw cannot skip its drop.
    let (iterator, async_iterator) = match crate::exception::catch_js_throw(|| {
        if let Some(id) = fs_read_stream_id(data.get_nanbox_f64()) {
            if let Some(error) = stored_node_error_value(id) {
                return Err(error);
            }
        }
        write_file_iterator_for_value(data.get_nanbox_f64())
            .ok_or_else(|| write_file_data_type_error(data.get_nanbox_f64()))
    }) {
        Ok(result) => result?,
        Err(error) => return Err(error),
    };
    let iterator = scope.root_nanbox_f64(iterator);
    register_scanner();
    let id = NEXT_OPERATION.with(|next| {
        let id = next.get();
        next.set(id + 1);
        id
    });
    OPERATIONS.with(|operations| {
        operations.borrow_mut().insert(
            id,
            Operation {
                roots: [
                    iterator.get_nanbox_f64(),
                    sink.get_nanbox_f64(),
                    undefined_value(),
                    undefined_value(),
                    signal.get_nanbox_f64(),
                    undefined_value(),
                    data.get_nanbox_f64(),
                    path.get_nanbox_f64(),
                ],
                destination: Some(destination),
                pending_path,
                mode,
                encoding,
                flush,
                async_iterator,
                phase: Phase::Pulling,
            },
        );
    });
    start(id);
    Ok(true)
}

#[cfg(test)]
mod relocation_tests;
