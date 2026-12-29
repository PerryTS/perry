//! File-backed Writable hooks and construction: node's `_construct`, `_write`,
//! `_writev` and `_destroy` of `fs.WriteStream`, over the shared Writable.
//!
//! Each fs request (open, write, close) is one native turn, as a thread-pool
//! request is in node: the timer queue roots its closure and keeps the loop
//! alive, and a `process.exit()` before it runs abandons it.

use super::readable::{StreamMethod, file_stream_id, file_stream_object, stream_options};
use super::*;

/// Parks `turn` as one fs request of the stream `id`; `values` are its captures.
fn park(turn: *const crate::closure::JsFunctionInfo, id: usize, values: &[f64]) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let values = scope.root_nanbox_f64_slice(values);
    let closure = js_closure_alloc(turn, 1 + values.len() as u32);
    crate::closure::closure_set_capture_word(closure, 0, id as i64);
    for (slot, value) in (1..).zip(&values) {
        crate::closure::js_closure_set_capture_f64(closure, slot, value.get_nanbox_f64());
    }
    let _ = crate::timer::schedule_native_turn(closure as i64, "FSREQCALLBACK");
}

fn with_state<R>(id: usize, f: impl FnOnce(&mut StreamState) -> R) -> Option<R> {
    STREAM_REGISTRY.with(|registry| registry.borrow_mut().get_mut(&id).map(f))
}

fn call(callback: f64, error: Option<f64>) {
    let this = crate::closure::plain_call_receiver();
    let args = error.as_ref().map_or(&[][..], std::slice::from_ref);
    // SAFETY: a callback of the shared Writable; `args` outlives the call.
    unsafe { crate::closure::js_native_call_value(callback, this, args.as_ptr(), args.len()) };
}

fn is_error(value: f64) -> bool {
    crate::value::js_is_truthy(value) != 0
}

/// Publishes `fd` and `pending`, which node derives from it.
fn publish_fd(stream: &crate::gc::RuntimeHandle<'_>, fd: Option<i32>) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = fd.map_or_else(null_value, f64::from);
    set_object_field_rooted(&scope, stream, b"fd", value);
    set_object_field_rooted(&scope, stream, b"pending", bool_value(fd.is_none()));
}

extern "C" fn write_stream_construct_impl(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    callback: f64,
) -> f64 {
    let id = file_stream_id(this.as_f64());
    let opens = with_state(id, |state| state.io_pending);
    if opens == Some(true) {
        let turn = crate::fn_info!(write_stream_open_turn, 0; with_declared(0));
        park(turn, id, &[this.as_f64(), callback]);
    } else {
        call(callback, None);
    }
    undefined_value()
}

fn open_path(id: usize) -> Result<i32, f64> {
    let options = with_state(id, |state| {
        let (path, flags) = (state.path.clone(), state.flags.clone());
        (path, flags, state.mode, state.mode_error.take())
    });
    let (path, flags, mode, mode_error) = options.unwrap_or_default();
    if let Some((code, message)) = mode_error {
        let kind = if code == "ERR_OUT_OF_RANGE" { 2 } else { 1 };
        return Err(crate::error::CoreError::with_code(&message, code, kind).value());
    }
    fs_open_path_str_mode_result(&path, &flags, mode)
        .map_err(|err| unsafe { build_fs_error_value(&err, "open", &path) })
}

/// The `open(2)`. The shared Writable holds a `destroy()` made meanwhile.
extern "C" fn write_stream_open_turn(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = stream_id_of(closure);
    let scope = crate::gc::RuntimeHandleScope::new();
    let [stream, callback] = [1, 2].map(|slot| {
        scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, slot))
    });
    let opened = open_path(id);
    with_state(id, |state| {
        state.io_pending = false;
        state.fd = opened.ok();
    });
    let fd = match opened {
        Ok(fd) => fd,
        Err(error) => {
            call(callback.get_nanbox_f64(), Some(error));
            return undefined_value();
        }
    };
    publish_fd(&stream, Some(fd));
    let open = string_value(b"open");
    call_js_method2(stream.get_nanbox_f64(), b"emit", open, f64::from(fd));
    let ready = string_value(b"ready");
    call_js_method1(stream.get_nanbox_f64(), b"emit", ready);
    // node's `emitConstructNT`: the first write starts a tick after `'ready'`.
    crate::node_stream::queue_write_callback(callback.get_nanbox_f64());
    undefined_value()
}

extern "C" fn write_stream_write_impl(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    chunk: f64,
    _encoding: f64,
    callback: f64,
) -> f64 {
    let id = file_stream_id(this.as_f64());
    with_state(id, |state| state.io_pending = true);
    let turn = crate::fn_info!(write_stream_write_turn, 0; with_declared(0));
    park(turn, id, &[this.as_f64(), callback, chunk]);
    undefined_value()
}

extern "C" fn write_stream_writev_impl(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    records: f64,
    callback: f64,
) -> f64 {
    let id = file_stream_id(this.as_f64());
    with_state(id, |state| state.io_pending = true);
    let turn = crate::fn_info!(write_stream_writev_turn, 0; with_declared(0));
    park(turn, id, &[this.as_f64(), callback, records]);
    undefined_value()
}

extern "C" fn write_stream_write_turn(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let chunk = crate::closure::js_closure_get_capture_f64(closure, 3);
    complete_write(closure, &[chunk])
}

extern "C" fn write_stream_writev_turn(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let records = crate::closure::js_closure_get_capture_f64(closure, 3);
    let records = JSValue::from_bits(records.to_bits()).as_pointer::<crate::array::ArrayHeader>();
    // Nothing here allocates in the JS heap, so the chunks stay where they are.
    let chunks: crate::gc::HeldValues = (0..crate::array::js_array_length(records))
        .map(|index| {
            let record = crate::array::js_array_get_f64(records, index);
            crate::object::js_object_get_own_field_or_undef(record, b"chunk".as_ptr(), 5)
        })
        .collect();
    complete_write(closure, &chunks)
}

/// The `write(2)`s of one `_write` or `_writev`, then its callback.
fn complete_write(closure: *const ClosureHeader, chunks: &[f64]) -> f64 {
    let id = stream_id_of(closure);
    let written = write_chunks(id, chunks);
    let scope = crate::gc::RuntimeHandleScope::new();
    let [stream, callback] = [1, 2].map(|slot| {
        scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, slot))
    });
    let (destroyed, total) = with_state(id, |state| {
        state.io_pending = false;
        if state.close_request.is_none() {
            state.bytes_written += *written.as_ref().unwrap_or(&0);
        }
        (state.close_request.is_some(), state.bytes_written)
    })
    .unwrap_or_default();
    let error = match written {
        Err(err) => Some(unsafe { build_fs_error_value_no_path(&err, "write") }),
        Ok(_) if destroyed => Some(crate::node_stream::writable_destroyed_error("write")),
        Ok(_) => {
            let bytes_written = crate::runtime_state_key!(b"bytesWritten");
            bytes_written.write_value(stream.get_nanbox_f64(), total as f64);
            None
        }
    };
    let error = error.map(|error| scope.root_nanbox_f64(error));
    let error = || error.as_ref().map(|error| error.get_nanbox_f64());
    call(callback.get_nanbox_f64(), error());
    if destroyed {
        let request = with_state(id, |state| state.close_request.take()).flatten();
        if let Some((given, done)) = request {
            let error = error().filter(|_| !is_error(given)).unwrap_or(given);
            close(&stream, id, error, done);
        }
    }
    undefined_value()
}

fn write_chunks(id: usize, chunks: &[f64]) -> std::io::Result<u64> {
    let (fd, position) =
        with_state(id, |state| (state.fd, state.start.map(|_| state.position))).unwrap_or_default();
    let total = crate::buffer::bytes::no_gc(|scope| {
        FD_REGISTRY.with(|registry| {
            let mut registry = registry.borrow_mut();
            let file = fd.and_then(|fd| registry.get_mut(&fd));
            let file = file.ok_or_else(ebadf_os_error)?;
            let mut file = file.writer_at(position);
            let bytes = |chunk: f64| crate::buffer::bytes::bytes(chunk, scope).unwrap_or(&[]);
            if let [chunk] = chunks {
                let chunk = bytes(*chunk);
                file.write_all(chunk)?;
                return Ok(chunk.len() as u64);
            }
            let mut total = 0;
            let mut writer = std::io::BufWriter::with_capacity(WRITE_BATCH, file);
            let result = chunks.iter().try_for_each(|chunk| {
                let chunk = bytes(*chunk);
                total += chunk.len() as u64;
                writer.write_all(chunk)
            });
            let result = result.and_then(|()| writer.flush());
            // Dropped as it is, a writer would try again what just failed.
            let _ = writer.into_parts();
            result.map(|()| total)
        })
    })?;
    with_state(id, |state| state.position += total);
    Ok(total)
}

/// The `_destroy` hook: a request in flight keeps the fd until it completes.
extern "C" fn write_stream_destroy_impl(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    error: f64,
    callback: f64,
) -> f64 {
    let id = file_stream_id(this.as_f64());
    let waits = with_state(id, |state| {
        if state.io_pending {
            state.close_request = Some((error, callback));
        }
        state.io_pending
    });
    if waits != Some(true) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let stream = scope.root_nanbox_f64(this.as_f64());
        close(&stream, id, error, callback);
    }
    undefined_value()
}

/// node's `close(stream, err, cb)`. Its `!stream.fd` never closes fd 0.
fn close(stream: &crate::gc::RuntimeHandle<'_>, id: usize, error: f64, callback: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let error = scope.root_nanbox_f64(error);
    let callback = scope.root_nanbox_f64(callback);
    let fd = with_state(id, |state| state.fd.take()).flatten();
    publish_fd(stream, None);
    let (error, callback) = (error.get_nanbox_f64(), callback.get_nanbox_f64());
    if let Some(fd) = fd.filter(|fd| *fd != 0) {
        let turn = crate::fn_info!(write_stream_close_turn, 0; with_declared(0));
        park(turn, id, &[error, callback, f64::from(fd)]);
    } else {
        STREAM_REGISTRY.with(|registry| registry.borrow_mut().remove(&id));
        call(callback, Some(error));
    }
}

extern "C" fn write_stream_close_turn(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = stream_id_of(closure);
    let scope = crate::gc::RuntimeHandleScope::new();
    let [error, callback] = [1, 2].map(|slot| {
        scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, slot))
    });
    let fd = crate::closure::js_closure_get_capture_f64(closure, 3) as i32;
    let state = STREAM_REGISTRY.with(|registry| registry.borrow_mut().remove(&id));
    if let Some(FdOwner::FileHandle(handle)) = state.map(|state| state.owner) {
        if fd_is_registered(fd) {
            close_filehandle_fd(fd, handle);
        }
    } else if fd_is_registered(fd) {
        let _ = js_fs_close_sync(f64::from(fd));
    } else {
        error.set_nanbox_f64(unsafe { build_fs_error_value_no_path(&ebadf_os_error(), "close") });
    }
    call(callback.get_nanbox_f64(), Some(error.get_nanbox_f64()));
    undefined_value()
}

/// `WriteStream.prototype.close(cb)`: node ends the stream, so what it accepted
/// is written.
extern "C" fn write_stream_close_impl(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    cb: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cb = scope.root_nanbox_f64(cb);
    let this = scope.root_nanbox_f64(current_receiver_value(this));
    let auto_close = with_state(file_stream_id(this.get_nanbox_f64()), |state| {
        state.auto_close
    });
    if is_callable_value(cb.get_nanbox_f64()) {
        let closed = crate::runtime_state_key!(b"closed").read_value(this.get_nanbox_f64());
        if crate::value::js_is_truthy(closed) != 0 {
            crate::builtins::js_queue_next_tick(extract_closure_ptr(cb.get_nanbox_f64()) as i64);
            return undefined_value();
        }
        let event = string_value(b"close");
        call_js_method2(this.get_nanbox_f64(), b"on", event, cb.get_nanbox_f64());
    }
    if auto_close == Some(false) {
        let event = scope.root_nanbox_f64(string_value(b"finish"));
        let destroy = crate::runtime_state_key!(b"destroy").read_value(this.get_nanbox_f64());
        call_js_method2(
            this.get_nanbox_f64(),
            b"on",
            event.get_nanbox_f64(),
            destroy,
        );
    }
    call_js_method0(this.get_nanbox_f64(), b"end");
    undefined_value()
}

/// The methods of `fs.WriteStream.prototype`, by name and `length`. Each finds
/// its file through `this`, so an override can call them with `super`.
pub(super) fn write_stream_methods() -> [StreamMethod; 5] {
    [
        (
            "_construct",
            crate::fn_info!(#[realm(realm_decl! { "node:fs.FileWriteStream.prototype._construct"; })] export crate::fs::stream::writable::write_stream_construct_impl, 1; with_declared(1)),
            1,
        ),
        (
            "_write",
            crate::fn_info!(#[realm(realm_decl! { "node:fs.FileWriteStream.prototype._write"; })] export crate::fs::stream::writable::write_stream_write_impl, 3; with_declared(3)),
            3,
        ),
        (
            "_writev",
            crate::fn_info!(#[realm(realm_decl! { "node:fs.FileWriteStream.prototype._writev"; })] export crate::fs::stream::writable::write_stream_writev_impl, 2; with_declared(2)),
            2,
        ),
        (
            "_destroy",
            crate::fn_info!(#[realm(realm_decl! { "node:fs.FileWriteStream.prototype._destroy"; })] export crate::fs::stream::writable::write_stream_destroy_impl, 2; with_declared(2)),
            2,
        ),
        (
            "close",
            crate::fn_info!(#[realm(realm_decl! { "node:fs.FileWriteStream.prototype.close"; })] export crate::fs::stream::writable::write_stream_close_impl, 1; with_declared(1)),
            1,
        ),
    ]
}

pub(super) fn create_write_stream(state: StreamState, given: f64) -> f64 {
    let (path, fd, auto_close) = (state.path.clone(), state.fd, state.auto_close);
    let emit_close = state.emit_close;
    let scope = crate::gc::RuntimeHandleScope::new();
    let given = scope.root_nanbox_f64(given);
    let encoding = checked_encoding_option(given.get_nanbox_f64());
    let encoding = encoding.map(|encoding| scope.root_nanbox_f64(encoding));
    // A `destroy()` before the open waits for it, as node's `kDestroy` does.
    let id = alloc_stream(StreamState {
        io_pending: fd.is_none(),
        ..state
    });
    let options = scope.root_nanbox_f64(stream_options(auto_close, emit_close));
    for name in [b"highWaterMark".as_slice(), b"signal"] {
        if let Some(value) = unsafe { options_field_value(given.get_nanbox_f64(), name) } {
            set_object_field_rooted(&scope, &options, name, f64::from_bits(value.bits()));
        }
    }
    let stream = scope.root_nanbox_f64(file_stream_object(
        "WriteStream",
        id,
        &options,
        crate::node_stream::js_node_stream_writable_subclass_init,
    ));
    publish_fd(&stream, fd);
    set_object_field_str_rooted(&scope, &stream, b"path", &path);
    set_object_field_rooted(&scope, &stream, b"bytesWritten", 0.0);
    if let Some(encoding) = encoding {
        call_js_method1(
            stream.get_nanbox_f64(),
            b"setDefaultEncoding",
            encoding.get_nanbox_f64(),
        );
    }
    stream.get_nanbox_f64()
}

/// The `encoding` option, or the options that are an encoding, when it is
/// truthy. Throws as node's `getOptions` for a value that names none.
pub(super) fn checked_encoding_option(options: f64) -> Option<f64> {
    let encoding = if JSValue::from_bits(options.to_bits()).is_any_string() {
        options
    } else {
        f64::from_bits(unsafe { options_field_value(options, b"encoding") }?.bits())
    };
    if crate::value::js_is_truthy(encoding) == 0 {
        return None;
    }
    if crate::buffer::js_buffer_is_encoding(encoding) == 0
        && js_string_value(encoding).as_deref() != Some("buffer")
    {
        crate::validators::throw_invalid_arg_value_inspected(
            "encoding",
            "is invalid encoding",
            encoding,
        );
    }
    Some(encoding)
}

#[cfg(test)]
#[path = "writable_tests.rs"]
mod tests;
