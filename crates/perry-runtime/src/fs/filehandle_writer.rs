//! `FileHandle.writer()`: node's `stream/iter` Writer over a file handle.
//!
//! A write is done when its method returns, but it counts as pending until a
//! microtask later, just before the program can see its promise settle: beside
//! it the sync methods refuse, and `end()` leaves the writer closing.

use super::*;
use std::io::Write;

struct WriterState {
    fd: i32,
    /// The handle the writer locks; `undefined` once it let go of it.
    handle: f64,
    auto_close: bool,
    position: Option<u64>,
    remaining: Option<u64>,
    sync_threshold: usize,
    written: u64,
    /// Asynchronous operations whose promises the program cannot have seen settle.
    pending: u32,
    phase: Phase,
}

#[derive(Clone, Copy)]
enum Phase {
    Open,
    Ended,
    Failed(f64),
}

/// The slots of the array that holds a [`WriterState`]. Every method of the
/// writer captures it, so it lives as long as they do.
#[repr(u32)]
enum Slot {
    Fd,
    Handle,
    AutoClose,
    Position,
    Remaining,
    SyncThreshold,
    Written,
    Pending,
    Phase,
    Reason,
    Count,
}

impl WriterState {
    fn slots(&self) -> [f64; Slot::Count as usize] {
        let optional = |value: Option<u64>| value.map_or(undefined_value(), |value| value as f64);
        let (phase, reason) = match self.phase {
            Phase::Open => (0.0, undefined_value()),
            Phase::Ended => (1.0, undefined_value()),
            Phase::Failed(reason) => (2.0, reason),
        };
        [
            f64::from(self.fd),
            self.handle,
            bool_value(self.auto_close),
            optional(self.position),
            optional(self.remaining),
            self.sync_threshold as f64,
            self.written as f64,
            f64::from(self.pending),
            phase,
            reason,
        ]
    }

    fn read(state: *const crate::array::ArrayHeader) -> Self {
        let slot = |slot: Slot| crate::array::js_array_get_f64(state, slot as u32);
        let optional = |value: f64| (!value.is_nan()).then_some(value as u64);
        Self {
            fd: slot(Slot::Fd) as i32,
            handle: slot(Slot::Handle),
            auto_close: slot(Slot::AutoClose).to_bits() == crate::value::TAG_TRUE,
            position: optional(slot(Slot::Position)),
            remaining: optional(slot(Slot::Remaining)),
            sync_threshold: slot(Slot::SyncThreshold) as usize,
            written: slot(Slot::Written) as u64,
            pending: slot(Slot::Pending) as u32,
            phase: match slot(Slot::Phase) {
                0.0 => Phase::Open,
                1.0 => Phase::Ended,
                _ => Phase::Failed(slot(Slot::Reason)),
            },
        }
    }
}

/// `f` must not allocate on the heap: it holds values of the state.
fn with_writer<R>(closure: *const ClosureHeader, f: impl FnOnce(&mut WriterState) -> R) -> R {
    let array = crate::closure::js_closure_get_capture_f64(closure, 0);
    let array = crate::value::js_nanbox_get_pointer(array) as *mut crate::array::ArrayHeader;
    let mut state = WriterState::read(array);
    let result = f(&mut state);
    for (index, value) in state.slots().into_iter().enumerate() {
        crate::array::js_array_set_f64(array, index as u32, value);
    }
    result
}

fn invalid_argument(message: &str) -> ! {
    crate::fs::validate::throw_type_error_with_code(message, "ERR_INVALID_ARG_TYPE")
}

/// node's `toWriterUint8Array`: what is no Uint8Array is written as its string.
fn writer_chunk(chunk: f64) -> f64 {
    if crate::object::js_util_types_is_uint8_array(chunk).to_bits() == crate::value::TAG_TRUE {
        return chunk;
    }
    let text = crate::value::js_jsvalue_to_string(chunk);
    let text = crate::value::js_nanbox_string(text as i64);
    boxed_ptr(crate::builtins::js_text_encoder_encode(text) as *const u8)
}

/// node's `convertChunks`: the bytes of every chunk of a sequence.
fn writer_chunks<'a>(
    scope: &'a crate::gc::RuntimeHandleScope,
    chunks: f64,
) -> crate::gc::RootedSlice<'a> {
    let is_sequence = crate::value::JSValue::from_bits(chunks.to_bits()).is_pointer()
        && crate::collection_iter::is_iterable(chunks);
    if !is_sequence {
        invalid_argument("chunks cannot be converted to sequence.");
    }
    let list = scope.root_raw_const_ptr(crate::array::js_array_from_value(chunks).cast_const());
    let len = list.with_const_ptr(crate::array::js_array_length);
    (0..len)
        .map(|index| {
            let chunk = list.with_const_ptr(|list| crate::array::js_array_get_f64(list, index));
            scope.root_nanbox_f64(writer_chunk(chunk))
        })
        .collect()
}

/// The reason of an aborted `options.signal`.
fn aborted_reason(options: f64) -> Option<f64> {
    let value = crate::value::JSValue::from_bits(options.to_bits());
    if value.is_undefined() || value.is_null() {
        return None;
    }
    if !value.is_pointer() {
        invalid_argument("options cannot be converted to a dictionary.");
    }
    let signal = f64::from_bits(unsafe { options_field_value(options, b"signal") }?.bits());
    if signal.to_bits() == crate::value::TAG_UNDEFINED {
        return None;
    }
    let Some(signal) = crate::event_target_hook_slots::abort_signal_ptr_from_value(signal) else {
        invalid_argument("signal in options is not of type AbortSignal.");
    };
    (crate::event_target_hook_slots::js_abort_signal_is_aborted(signal) != 0)
        .then(|| crate::event_target_hook_slots::js_abort_signal_reason(signal))
}

/// Writes every byte of `chunks`, at `position` when there is one. Returns what
/// was written, also on failure.
fn write_all(fd: i32, position: Option<u64>, chunks: &[f64]) -> (u64, std::io::Result<()>) {
    let mut written = 0;
    let result = crate::buffer::bytes::no_gc(|scope| {
        FD_REGISTRY.with(|registry| {
            let mut registry = registry.borrow_mut();
            let file = registry.get_mut(&fd).ok_or_else(ebadf_os_error)?;
            let mut file = file.writer_at(position);
            let mut slices: Vec<std::io::IoSlice<'_>> = chunks
                .iter()
                .filter_map(|chunk| crate::buffer::bytes::bytes(*chunk, scope).ok())
                .map(std::io::IoSlice::new)
                .collect();
            let mut rest = &mut slices[..];
            // Drops the leading empty slices, or the last write would be of none.
            std::io::IoSlice::advance_slices(&mut rest, 0);
            let mut result = Ok(());
            while !rest.is_empty() {
                match file.write_vectored(rest) {
                    Ok(0) => {
                        result = Err(std::io::ErrorKind::WriteZero.into());
                        break;
                    }
                    Ok(count) => std::io::IoSlice::advance_slices(&mut rest, count),
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(err) => {
                        result = Err(err);
                        break;
                    }
                }
            }
            written = file.written();
            result
        })
    });
    (written, result)
}

fn chunks_len(chunks: &[f64]) -> u64 {
    crate::buffer::bytes::no_gc(|scope| {
        let len = |chunk: &f64| crate::buffer::bytes::bytes(*chunk, scope).map_or(0, <[u8]>::len);
        chunks.iter().map(|chunk| len(chunk) as u64).sum()
    })
}

/// Counts an asynchronous operation until the next microtask.
fn begin_pending(closure: *const ClosureHeader) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let state = crate::closure::js_closure_get_capture_f64(closure, 0);
    let state = scope.root_nanbox_f64(state);
    with_writer(closure, |state| state.pending += 1);
    let info = crate::fn_info!(writer_settled, 0; with_declared(0));
    let settled = crate::closure::js_closure_alloc(info, 1);
    crate::closure::js_closure_set_capture_f64(settled, 0, state.get_nanbox_f64());
    crate::builtins::js_queue_microtask(settled as i64);
}

extern "C" fn writer_settled(closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    with_writer(closure, |state| {
        state.pending = state.pending.saturating_sub(1)
    });
    undefined_value()
}

/// `write()` and `writev()`, once their arguments are converted.
fn write_async(
    closure: *const ClosureHeader,
    chunks: &[f64],
    aborted: Option<f64>,
    name: &str,
) -> f64 {
    let (phase, pending) = with_writer(closure, |state| (state.phase, state.pending));
    match phase {
        Phase::Failed(reason) => return promise_rejected_fs(reason),
        Phase::Ended => {
            let message = match pending {
                0 => "Invalid state: The writer is closed",
                _ => "Invalid state: The writer is closing",
            };
            let error = crate::error::CoreError::with_code(message, "ERR_INVALID_STATE", 1);
            return promise_rejected_fs(error.value());
        }
        Phase::Open => {}
    }
    if let Some(reason) = aborted {
        return promise_rejected_fs(reason);
    }
    let len = chunks_len(chunks);
    let result = with_writer(closure, |state| {
        if let Some(remaining) = state.remaining.as_mut() {
            if len > *remaining {
                return Err(Err(*remaining));
            }
            *remaining -= len;
        }
        let position = state.position;
        state.position = position.map(|position| position + len);
        let (written, result) = write_all(state.fd, position, chunks);
        state.written += written;
        result.map_err(Ok)
    });
    let error = match result {
        Ok(()) => {
            let scope = crate::gc::RuntimeHandleScope::new();
            let closure = scope.root_raw_const_ptr(closure);
            let written = scope.root_nanbox_f64(promise_undefined_fs());
            closure.with_const_ptr(begin_pending);
            return written.get_nanbox_f64();
        }
        Err(Ok(err)) => unsafe { fs_error_no_path(&err, "write") },
        Err(Err(remaining)) => {
            let message = format!(
                "The value of \"{name}\" is out of range. It must be <= {remaining} bytes. Received {}",
                crate::validators::format_range_received(len as f64)
            );
            crate::error::CoreError::with_code(&message, "ERR_OUT_OF_RANGE", 2)
        }
    };
    promise_rejected_fs(error.value())
}

/// `writeSync()` and `writevSync()`: `false` when nothing was written, so that
/// the caller can fall back to `write()`.
fn write_sync(closure: *const ClosureHeader, chunks: &[f64]) -> f64 {
    let len = chunks_len(chunks);
    let failed = with_writer(closure, |state| {
        let refused = !matches!(state.phase, Phase::Open)
            || state.pending != 0
            || len > state.sync_threshold as u64
            || state.remaining.is_some_and(|remaining| len > remaining);
        if refused {
            return Some(None);
        }
        let (written, result) = write_all(state.fd, state.position, chunks);
        state.written += written;
        state.position = state.position.map(|position| position + written);
        match result {
            Err(_) if written == 0 => Some(None),
            // A part is in the file: a caller that wrote it again would double it.
            Err(err) => Some(Some(err)),
            Ok(()) => {
                state.remaining = state.remaining.map(|remaining| remaining - len);
                None
            }
        }
    });
    match failed {
        None => bool_value(true),
        Some(None) => bool_value(false),
        Some(Some(err)) => crate::exception::throw_core(unsafe { fs_error_no_path(&err, "write") }),
    }
}

/// Unlocks the handle, and closes it with `autoClose`.
fn finish(closure: *const ClosureHeader, phase: Phase) {
    let (fd, handle, auto_close) = with_writer(closure, |state| {
        state.phase = phase;
        let handle = std::mem::replace(&mut state.handle, undefined_value());
        (state.fd, handle, state.auto_close)
    });
    let scope = crate::gc::RuntimeHandleScope::new();
    let handle = scope.root_nanbox_f64(handle);
    set_filehandle_bool_field(handle.get_nanbox_f64(), FILEHANDLE_LOCKED, false);
    release_writer(fd);
    maybe_close_iter_handle(auto_close.then(|| (fd, handle.get_nanbox_f64())));
}

/// The arguments, rooted, before a conversion that can run the program.
fn rooted_write(
    closure: *const ClosureHeader,
    data: f64,
    options: Option<f64>,
    vector: bool,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure = scope.root_raw_const_ptr(closure);
    let options = options.map(|options| scope.root_nanbox_f64(options));
    let chunks = if vector {
        writer_chunks(&scope, data)
    } else {
        std::iter::once(scope.root_nanbox_f64(writer_chunk(data))).collect()
    };
    let aborted = options.as_ref().and_then(|options| {
        let reason = aborted_reason(options.get_nanbox_f64())?;
        Some(scope.root_nanbox_f64(reason))
    });
    let chunks = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&chunks);
    closure.with_const_ptr(|closure| match options {
        Some(_) => {
            let aborted = aborted.map(|reason| reason.get_nanbox_f64());
            write_async(
                closure,
                &chunks,
                aborted,
                if vector { "writev" } else { "write" },
            )
        }
        None => write_sync(closure, &chunks),
    })
}

extern "C" fn writer_write_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    data: f64,
    options: f64,
) -> f64 {
    rooted_write(closure, data, Some(options), false)
}

extern "C" fn writer_writev_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    data: f64,
    options: f64,
) -> f64 {
    rooted_write(closure, data, Some(options), true)
}

extern "C" fn writer_write_sync_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    data: f64,
) -> f64 {
    rooted_write(closure, data, None, false)
}

extern "C" fn writer_writev_sync_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    data: f64,
) -> f64 {
    rooted_write(closure, data, None, true)
}

extern "C" fn writer_end_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    options: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure = scope.root_raw_const_ptr(closure);
    let aborted = aborted_reason(options);
    closure.with_const_ptr(|closure| {
        let (phase, written) = with_writer(closure, |state| (state.phase, state.written));
        match (phase, aborted) {
            (Phase::Failed(reason), _) | (Phase::Open, Some(reason)) => {
                return promise_rejected_fs(reason);
            }
            (Phase::Open, None) => {}
            (Phase::Ended, _) => return promise_value_fs(written as f64),
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        let closure = scope.root_raw_const_ptr(closure);
        closure.with_const_ptr(|closure| finish(closure, Phase::Ended));
        let ended = scope.root_nanbox_f64(promise_value_fs(written as f64));
        closure.with_const_ptr(begin_pending);
        ended.get_nanbox_f64()
    })
}

extern "C" fn writer_end_sync_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let state = |state: &mut WriterState| (state.phase, state.written, state.pending);
    let (phase, written, pending) = with_writer(closure, state);
    match phase {
        Phase::Failed(_) => return -1.0,
        _ if pending != 0 => return -1.0,
        Phase::Open => finish(closure, Phase::Ended),
        Phase::Ended => {}
    }
    written as f64
}

extern "C" fn writer_fail_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    if with_writer(closure, |state| matches!(state.phase, Phase::Open)) {
        finish(closure, Phase::Failed(reason));
    }
    undefined_value()
}

extern "C" fn writer_dispose_impl(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    writer_fail_impl(closure, this, undefined_value())
}

extern "C" fn writer_async_dispose_impl(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    writer_fail_impl(closure, this, undefined_value());
    promise_undefined_fs()
}

pub(crate) extern "C" fn filehandle_writer_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    options: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let handle = scope.root_nanbox_f64(filehandle_object(closure).unwrap_or(undefined_value()));
    let fd = filehandle_field_fd(handle.get_nanbox_f64()).unwrap_or(filehandle_fd(closure));
    if fd < 0 || !fd_is_registered(fd) {
        throw_filehandle_invalid_state("Invalid state: The FileHandle is closed");
    }
    if is_closing(fd) {
        throw_filehandle_invalid_state("Invalid state: The FileHandle is closing");
    }
    throw_if_locked(handle.get_nanbox_f64());
    let options = parse_stream_iter_options(options);
    set_filehandle_bool_field(handle.get_nanbox_f64(), FILEHANDLE_LOCKED, true);
    hold_for_writer(fd);
    let state = WriterState {
        fd,
        handle: handle.get_nanbox_f64(),
        auto_close: options.auto_close,
        position: options.start,
        remaining: options.limit,
        sync_threshold: options.chunk_size,
        written: 0,
        pending: 0,
        phase: Phase::Open,
    };
    let slots = state.slots();
    let state = crate::array::js_array_from_f64(slots.as_ptr(), slots.len() as u32);
    let state = scope.root_nanbox_f64(boxed_ptr(state as *const u8));

    let writer =
        scope.root_nanbox_f64(boxed_ptr(crate::object::js_object_alloc(0, 7) as *const u8));
    let method = |info| {
        let method = crate::closure::js_closure_alloc(info, 1);
        crate::closure::js_closure_set_capture_f64(method, 0, state.get_nanbox_f64());
        boxed_ptr(method as *const u8)
    };
    let methods: [(&str, *const crate::closure::JsFunctionInfo); 7] = [
        (
            "write",
            crate::fn_info!(writer_write_impl, 2; with_declared(1)),
        ),
        (
            "writev",
            crate::fn_info!(writer_writev_impl, 2; with_declared(1)),
        ),
        (
            "writeSync",
            crate::fn_info!(writer_write_sync_impl, 1; with_declared(1)),
        ),
        (
            "writevSync",
            crate::fn_info!(writer_writev_sync_impl, 1; with_declared(1)),
        ),
        ("end", crate::fn_info!(writer_end_impl, 1; with_declared(0))),
        (
            "endSync",
            crate::fn_info!(writer_end_sync_impl, 0; with_declared(0)),
        ),
        (
            "fail",
            crate::fn_info!(writer_fail_impl, 1; with_declared(1)),
        ),
    ];
    for (name, info) in methods {
        let method = scope.root_nanbox_f64(method(info));
        let object = crate::value::js_nanbox_get_pointer(writer.get_nanbox_f64());
        object_set_field(object as *mut _, name, method.get_nanbox_f64());
    }
    for (symbol, info) in [
        (
            "dispose",
            crate::fn_info!(writer_dispose_impl, 0; with_declared(0)),
        ),
        (
            "asyncDispose",
            crate::fn_info!(writer_async_dispose_impl, 0; with_declared(0)),
        ),
    ] {
        let method = method(info);
        install_symbol_method(writer.get_nanbox_f64(), symbol, method);
    }
    writer.get_nanbox_f64()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The state is an ordinary heap value that only the writer's methods hold.
    #[test]
    fn a_writer_keeps_its_state_in_what_its_methods_capture() {
        let state = WriterState {
            fd: 7,
            handle: undefined_value(),
            auto_close: true,
            position: None,
            remaining: Some(5),
            sync_threshold: 128,
            written: 0,
            pending: 0,
            phase: Phase::Open,
        };
        let slots = state.slots();
        let scope = crate::gc::RuntimeHandleScope::new();
        let array = crate::array::js_array_from_f64(slots.as_ptr(), slots.len() as u32);
        let array = scope.root_nanbox_f64(boxed_ptr(array as *const u8));
        let info = crate::fn_info!(writer_end_sync_impl, 0; with_declared(0));
        let method = crate::closure::js_closure_alloc(info, 1);
        crate::closure::js_closure_set_capture_f64(method, 0, array.get_nanbox_f64());
        with_writer(method, |state| {
            state.position = Some(1 << 40);
            state.remaining = None;
            state.written = 3;
            state.phase = Phase::Failed(1.5);
        });
        with_writer(method, |state| {
            assert_eq!(
                (state.fd, state.auto_close, state.sync_threshold),
                (7, true, 128)
            );
            assert_eq!((state.position, state.remaining), (Some(1 << 40), None));
            assert_eq!(state.written, 3);
            assert!(matches!(state.phase, Phase::Failed(1.5)));
        });
    }
}
