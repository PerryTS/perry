//! `writeFile` / `writeFileSync` input-consumption helpers, split out of
//! `stream.rs` to keep that file under the 2k-line limit. These resolve the
//! many shapes Node accepts for the `data` argument (string, Buffer,
//! TypedArray/DataView, async iterables, streams) and the abort-`signal`
//! option, then drive the bytes to an fd or path. `use super::*` pulls in the
//! private `stream.rs` helpers (`bytes_from_buffer_value`,
//! `encoding_tag_from_options`, `object_value`, the `STREAM_REGISTRY`, …).

use super::*;

mod deferred;
pub(crate) use deferred::try_start_deferred_write_file;

fn write_file_data_type_error(value: f64) -> f64 {
    let message = format!(
        "The \"data\" argument must be of type string or an instance of Buffer, TypedArray, or DataView. Received {}",
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::build_type_error_with_code_value(&message, "ERR_INVALID_ARG_TYPE")
}

fn write_file_signal_type_error(value: f64) -> f64 {
    let message = format!(
        "The \"options.signal\" property must be an instance of AbortSignal. Received {}",
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::build_type_error_with_code_value(&message, "ERR_INVALID_ARG_TYPE")
}

fn write_file_signal_from_options(options_value: f64) -> Result<Option<*mut ObjectHeader>, f64> {
    let value = JSValue::from_bits(options_value.to_bits());
    if value.is_undefined() || value.is_null() || value.is_any_string() {
        return Ok(None);
    }
    unsafe {
        let Some(signal_value) = options_field_value(options_value, b"signal") else {
            return Ok(None);
        };
        let signal_f64 = f64::from_bits(signal_value.bits());
        let signal_js = JSValue::from_bits(signal_value.bits());
        if signal_js.is_undefined() {
            return Ok(None);
        }
        match crate::event_target_hook_slots::abort_signal_ptr_from_value(signal_f64) {
            Some(signal) => Ok(Some(signal)),
            None => Err(write_file_signal_type_error(signal_f64)),
        }
    }
}

fn root_write_file_signal<'a>(
    scope: &'a crate::gc::RuntimeHandleScope,
    signal: Option<*mut ObjectHeader>,
) -> Option<crate::gc::RuntimeHandle<'a>> {
    signal.map(|signal| scope.root_nanbox_f64(crate::value::js_nanbox_pointer(signal as i64)))
}

fn write_file_signal_ptr(
    signal: &Option<crate::gc::RuntimeHandle<'_>>,
) -> Option<*mut ObjectHeader> {
    let signal = signal.as_ref()?.get_nanbox_f64();
    Some(crate::value::js_nanbox_get_pointer(signal) as *mut ObjectHeader)
}

fn check_write_file_aborted(signal: Option<*mut ObjectHeader>) -> Result<(), f64> {
    let Some(signal) = signal else {
        return Ok(());
    };
    if crate::event_target_hook_slots::js_abort_signal_is_aborted(signal) != 0 {
        Err(crate::event_target_hook_slots::js_abort_error_value())
    } else {
        Ok(())
    }
}

// A write can allocate an error value. Use the existing B1 read lease for
// both visible byte spans and owned string/array decoding. Its pin retains
// native storage until the write (and any error construction) has finished.
use crate::buffer::bytes::ReadLease;

fn write_file_chunk_bytes(value: f64, encoding_tag: i32) -> Result<ReadLease, f64> {
    if crate::validators::is_key(value) {
        return Err(write_file_data_type_error(value));
    }
    let js = JSValue::from_bits(value.to_bits());
    if js.is_any_string() {
        return Ok(ReadLease::Snapshot(bytes_from_string_value(
            value,
            encoding_tag,
        )));
    }
    let addr = crate::value::addr_class::object_ref_addr(value);
    if crate::buffer::is_registered_buffer(addr)
        || crate::typedarray_hook_slots::lookup_typed_array_kind(addr).is_some()
    {
        return ReadLease::new(crate::value::js_nanbox_pointer(addr as i64))
            .map_err(|_| write_file_data_type_error(value));
    }
    if crate::array::js_array_is_array(value).to_bits() == crate::value::TAG_TRUE {
        let buf = crate::buffer::js_buffer_from_value(value.to_bits() as i64, encoding_tag);
        if buf.is_null() {
            return Ok(ReadLease::Snapshot(Vec::new()));
        }
        return Ok(ReadLease::Snapshot(bytes_from_buffer_value(
            crate::value::js_nanbox_pointer(buf as i64),
        )));
    }
    Err(write_file_data_type_error(value))
}

fn write_file_raw_ptr_from_value(value: f64) -> usize {
    let bits = value.to_bits();
    let js = JSValue::from_bits(bits);
    if js.is_pointer() || js.is_string() || js.is_bigint() {
        return (bits & crate::value::POINTER_MASK) as usize;
    }
    0
}

unsafe fn write_file_gc_type_for_ptr(raw: usize) -> Option<u8> {
    if raw < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return None;
    }
    let header = (raw as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    let gc_type = (*header).obj_type;
    if gc_type <= crate::gc::GC_TYPE_MAX {
        Some(gc_type)
    } else {
        None
    }
}

fn write_file_object_ptr_from_value(value: f64) -> Option<*const ObjectHeader> {
    let raw = write_file_raw_ptr_from_value(value);
    if raw < 0x10000 || crate::buffer::is_registered_buffer(raw) {
        return None;
    }
    unsafe {
        if !matches!(
            write_file_gc_type_for_ptr(raw),
            Some(crate::gc_object_type_pat!())
        ) {
            return None;
        }
    }
    Some(raw as *const ObjectHeader)
}

fn is_callable_write_value(value: f64) -> bool {
    let raw = write_file_raw_ptr_from_value(value);
    raw >= 0x10000
        && !crate::buffer::is_registered_buffer(raw)
        && crate::closure::is_closure_ptr(raw)
}

fn well_known_iterator_method(value: f64, name: &str) -> Option<f64> {
    let sym = crate::symbol::well_known_symbol(name);
    if sym.is_null() {
        return None;
    }
    let sym_value = f64::from_bits(JSValue::pointer(sym as *const u8).bits());
    let method = unsafe { crate::symbol::js_object_get_symbol_property(value, sym_value) };
    if !is_callable_write_value(method) {
        return None;
    }
    Some(method)
}

fn call_well_known_iterator(value: f64, name: &str) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let method = scope.root_nanbox_f64(well_known_iterator_method(value.get_nanbox_f64(), name)?);
    let iterator = unsafe {
        crate::closure::native_call_value_this(
            method.get_nanbox_f64(),
            crate::closure::JsThis::from_f64(value.get_nanbox_f64()),
            std::ptr::null(),
            0,
        )
    };
    (iterator.to_bits() != crate::value::TAG_UNDEFINED).then_some(iterator)
}

fn value_has_named_next(value: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    if write_file_object_ptr_from_value(value.get_nanbox_f64()).is_none() {
        return false;
    }
    let key = scope.root_string_ptr(js_string_from_bytes(b"next".as_ptr(), 4));
    let Some(obj) = write_file_object_ptr_from_value(value.get_nanbox_f64()) else {
        return false;
    };
    let field =
        key.with_const_ptr(|key_ptr| crate::object::js_object_get_field_by_name(obj, key_ptr));
    is_callable_write_value(f64::from_bits(field.bits()))
}

fn write_file_iterator_for_value(value: f64) -> Option<f64> {
    if write_file_raw_ptr_from_value(value) == 0 {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    if let Some(iter) = call_well_known_iterator(value.get_nanbox_f64(), "asyncIterator") {
        return Some(iter);
    }
    if value_has_named_next(value.get_nanbox_f64()) {
        return Some(value.get_nanbox_f64());
    }
    call_well_known_iterator(value.get_nanbox_f64(), "iterator")
}

fn write_file_data_has_source(value: f64) -> bool {
    if is_direct_write_data(value) || fs_read_stream_id(value).is_some() {
        return true;
    }
    if write_file_raw_ptr_from_value(value) == 0 || crate::validators::is_key(value) {
        return false;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    well_known_iterator_method(value.get_nanbox_f64(), "asyncIterator").is_some()
        || value_has_named_next(value.get_nanbox_f64())
        || well_known_iterator_method(value.get_nanbox_f64(), "iterator").is_some()
}

fn validate_write_file_data_source(value: f64) -> Result<(), f64> {
    if write_file_data_has_source(value) {
        Ok(())
    } else {
        Err(write_file_data_type_error(value))
    }
}

fn settle_write_file_value(value: f64) -> Result<f64, f64> {
    if crate::promise::js_value_is_promise(value) == 0 {
        return Ok(value);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let value_handle = scope.root_nanbox_f64(value);
    // It can reject while the loop runs below, with no reaction attached: the
    // write consumes the rejection as its own failure.
    crate::promise::js_promise_mark_internally_handled(
        crate::value::js_nanbox_get_pointer(value) as *mut crate::promise::Promise
    );
    for _ in 0..10_000 {
        let current = value_handle.get_nanbox_f64();
        if crate::promise::js_value_is_promise(current) == 0 {
            return Ok(current);
        }
        let promise = crate::value::js_nanbox_get_pointer(current) as *mut crate::promise::Promise;
        if promise.is_null() {
            return Ok(current);
        }
        unsafe {
            match (*promise).state {
                crate::promise::PromiseState::Fulfilled => return Ok((*promise).value),
                crate::promise::PromiseState::Rejected => return Err((*promise).reason),
                crate::promise::PromiseState::Pending => {}
            }
        }
        // The write can be called from a job or a timer callback, where only a
        // nested loop's own drain runs jobs and timers.
        crate::promise::js_promise_run_microtasks_await_loop();
        crate::event_pump::run_stdlib_pump();
        let _ = crate::timer::js_await_loop_tick_timers();
        if crate::event_pump::perry_has_work() == 0 {
            break;
        }
        crate::event_pump::js_wait_for_event();
    }
    let current = value_handle.get_nanbox_f64();
    let promise = crate::value::js_nanbox_get_pointer(current) as *mut crate::promise::Promise;
    if promise.is_null() {
        return Ok(current);
    }
    unsafe {
        match (*promise).state {
            crate::promise::PromiseState::Fulfilled => Ok((*promise).value),
            crate::promise::PromiseState::Rejected => Err((*promise).reason),
            // Going on would report a file that ends here as complete.
            crate::promise::PromiseState::Pending => {
                Err(make_error_value("The iterable to write did not settle"))
            }
        }
    }
}

fn iterator_result_value_done(result: f64) -> Option<(f64, bool)> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let result = scope.root_nanbox_f64(result);
    write_file_object_ptr_from_value(result.get_nanbox_f64())?;
    let done_key = scope.root_string_ptr(js_string_from_bytes(b"done".as_ptr(), 4));
    let value_key = scope.root_string_ptr(js_string_from_bytes(b"value".as_ptr(), 5));
    let obj = write_file_object_ptr_from_value(result.get_nanbox_f64())?;
    let done = done_key.with_const_ptr(|done_key_ptr| {
        crate::object::js_object_get_field_by_name(obj, done_key_ptr)
    });
    let done = scope.root_nanbox_f64(f64::from_bits(done.bits()));
    let obj = write_file_object_ptr_from_value(result.get_nanbox_f64())?;
    let value = value_key.with_const_ptr(|value_key_ptr| {
        crate::object::js_object_get_field_by_name(obj, value_key_ptr)
    });
    Some((
        f64::from_bits(value.bits()),
        crate::value::js_is_truthy(done.get_nanbox_f64()) != 0,
    ))
}

/// `for await` closes its iterator when its body fails: it waits for `return()`
/// and keeps the error of the body.
#[cold]
fn close_write_file_iterator(iterator: f64, error: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let error = scope.root_nanbox_f64(error);
    let returned = crate::exception::catch_js_throw(|| unsafe {
        crate::runtime_state_key!(b"return").call_value(iterator, std::ptr::null(), 0)
    });
    let _ = returned.and_then(settle_write_file_value);
    error.get_nanbox_f64()
}

fn consume_iterator_for_write_file<F>(
    iterator: f64,
    encoding_tag: i32,
    signal: Option<*mut ObjectHeader>,
    mut write_chunk: F,
) -> Result<(), f64>
where
    F: FnMut(&[u8]) -> Result<(), f64>,
{
    let scope = crate::gc::RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(iterator);
    // `next()` and the write can collect, which moves the signal.
    let signal = root_write_file_signal(&scope, signal);
    let check_aborted = || check_write_file_aborted(write_file_signal_ptr(&signal));
    check_aborted()?;
    loop {
        let next_result = unsafe {
            crate::object::js_native_call_method(
                iterator.get_nanbox_f64(),
                b"next".as_ptr() as *const i8,
                4,
                std::ptr::null(),
                0,
            )
        };
        let next_result = settle_write_file_value(next_result)?;
        let Some((chunk, done)) = iterator_result_value_done(next_result) else {
            return Ok(());
        };
        if done {
            return Ok(());
        }
        let written = check_aborted()
            .and_then(|()| write_file_chunk_bytes(chunk, encoding_tag))
            .and_then(|bytes| write_chunk(&bytes))
            .and_then(|()| check_aborted());
        if let Err(error) = written {
            return Err(close_write_file_iterator(iterator.get_nanbox_f64(), error));
        }
    }
}

fn fs_read_stream_id(value: f64) -> Option<usize> {
    STREAM_REGISTRY.with(|registry| {
        registry.borrow().iter().find_map(|(id, state)| {
            (state.kind == StreamKind::Read
                && state.object_value.to_bits() == value.to_bits()
                && !state.destroyed)
                .then_some(*id)
        })
    })
}

/// `data` is a source that node's promise-form writeFile reads from JS: a read
/// stream or a symbol iterable (`isCustomIterable`). Strings, Buffers and
/// typed arrays are not; a bare `next` method is rejected before the open.
pub(crate) fn is_write_file_iterable_source(data: f64) -> bool {
    if fs_read_stream_id(data).is_some() {
        return true;
    }
    if is_direct_write_data(data)
        || write_file_raw_ptr_from_value(data) == 0
        || crate::validators::is_key(data)
    {
        return false;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let data = scope.root_nanbox_f64(data);
    well_known_iterator_method(data.get_nanbox_f64(), "asyncIterator").is_some()
        || well_known_iterator_method(data.get_nanbox_f64(), "iterator").is_some()
}

/// node's `validateBoolean(options.flush ?? false)`: `None` for a value that
/// is not a boolean, which node rejects before the first request.
pub(crate) fn write_file_flush_option(options: f64) -> Option<bool> {
    match unsafe { options_field_value(options, b"flush") } {
        None => Some(false),
        Some(value) if value.is_undefined() || value.is_null() => Some(false),
        Some(value) if value.is_bool() => Some(value.as_bool()),
        Some(_) => None,
    }
}

/// How many bytes a direct (string, Buffer or typed array) writeFile source
/// writes under `options`' encoding; `None` for a source read from JS.
pub(crate) fn direct_write_data_len(data: f64, options: f64) -> Option<usize> {
    if !is_direct_write_data(data) {
        return None;
    }
    // The encoding lookup can allocate, and a collection can move `data`.
    let scope = crate::gc::RuntimeHandleScope::new();
    let data = scope.root_nanbox_f64(data);
    let encoding = encoding_tag_from_options(options);
    write_file_chunk_bytes(data.get_nanbox_f64(), encoding)
        .ok()
        .map(|bytes| bytes.len())
}

/// writeFile submits no request: `options.signal` fails node's
/// `validateAbortSignal` (anything but an object with an `aborted` property),
/// or is already aborted. Both checks run before the first request.
pub(crate) fn write_file_signal_stops_submission(options: f64) -> bool {
    let value = JSValue::from_bits(options.to_bits());
    if value.is_undefined() || value.is_null() || value.is_any_string() {
        return false;
    }
    let Some(signal) = (unsafe { options_field_value(options, b"signal") }) else {
        return false;
    };
    if signal.is_undefined() {
        return false;
    }
    let signal = f64::from_bits(signal.bits());
    if let Some(ptr) = crate::event_target_hook_slots::abort_signal_ptr_from_value(signal) {
        return crate::event_target_hook_slots::js_abort_signal_is_aborted(ptr) != 0;
    }
    if !JSValue::from_bits(signal.to_bits()).is_pointer() {
        return true;
    }
    // Presence, not value: `{ aborted: undefined }` is a valid, live signal.
    let scope = crate::gc::RuntimeHandleScope::new();
    let signal = scope.root_nanbox_f64(signal);
    let key = crate::string::js_string_from_bytes(b"aborted".as_ptr(), 7);
    let key = f64::from_bits(JSValue::string_ptr(key).bits());
    let has = crate::object::field_get_set::has_property::js_object_has_property(
        signal.get_nanbox_f64(),
        key,
    );
    if crate::value::js_is_truthy(has) == 0 {
        return true;
    }
    unsafe { options_field_value(signal.get_nanbox_f64(), b"aborted") }
        .is_some_and(|aborted| crate::value::js_is_truthy(f64::from_bits(aborted.bits())) != 0)
}

/// `check_signal: false` is a request submitted before its signal aborted:
/// the abort no longer cancels it.
fn consume_write_file_input<F>(
    data: f64,
    options: f64,
    check_signal: bool,
    mut write_chunk: F,
) -> Result<(), f64>
where
    F: FnMut(&[u8]) -> Result<(), f64>,
{
    // Reading the options and finding the iterator can collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let data = scope.root_nanbox_f64(data);
    let options = scope.root_nanbox_f64(options);
    let signal = if check_signal {
        let signal = write_file_signal_from_options(options.get_nanbox_f64())?;
        let signal = root_write_file_signal(&scope, signal);
        check_write_file_aborted(write_file_signal_ptr(&signal))?;
        signal
    } else {
        None
    };
    let encoding_tag = encoding_tag_from_options(options.get_nanbox_f64());
    if is_direct_write_data(data.get_nanbox_f64()) {
        let bytes = write_file_chunk_bytes(data.get_nanbox_f64(), encoding_tag)?;
        return write_chunk(&bytes);
    }
    if let Some(id) = fs_read_stream_id(data.get_nanbox_f64()) {
        if let Some(error) = stored_node_error_value(id) {
            return Err(error);
        }
    }
    if let Some(iterator) = write_file_iterator_for_value(data.get_nanbox_f64()) {
        let signal = write_file_signal_ptr(&signal);
        return consume_iterator_for_write_file(iterator, encoding_tag, signal, write_chunk);
    }
    Err(write_file_data_type_error(data.get_nanbox_f64()))
}

pub(crate) fn write_fd_chunk_result(
    fd: i32,
    bytes: &[u8],
    force_append: bool,
) -> Result<(), crate::error::CoreError> {
    let result = FD_REGISTRY.with(|registry| {
        let mut registry = registry.borrow_mut();
        let Some(file) = registry.get_mut(&fd) else {
            return Err(std::io::Error::from_raw_os_error(libc::EBADF));
        };
        if force_append
            || FD_APPEND_MODE.with(|flags| flags.borrow().get(&fd).copied().unwrap_or(false))
        {
            file.seek(SeekFrom::End(0))?;
        }
        file.write_all(bytes)
    });
    result.map_err(|err| unsafe { fs_error_no_path(&err, "write") })
}

pub(crate) unsafe fn write_file_to_fd_result(
    fd: i32,
    data: f64,
    options: f64,
    force_append: bool,
) -> Result<(), f64> {
    let options = validate::validate_string_or_object_options("options", options);
    validate_write_file_data_source(data)?;
    consume_write_file_input(data, options, true, |bytes| {
        write_fd_chunk_result(fd, bytes, force_append).map_err(|error| error.value())
    })
}

pub(crate) unsafe fn write_file_path_or_fd_result(
    path_value: f64,
    data: f64,
    options: f64,
) -> Result<(), f64> {
    write_file_path_or_fd(path_value, data, options, true, false)
}

/// node's `writeFileSync`: the data is a string, Buffer or typed array
/// (`validateStringAfterArrayBufferView`), never a stream, iterable or
/// Promise; only the `fs/promises` form reads those. Options are validated as
/// `getOptions` does (an `options.signal` must be an AbortSignal), and an
/// aborted signal does not stop the synchronous write.
pub(crate) unsafe fn write_file_sync_result(
    path_value: f64,
    data: f64,
    options: f64,
) -> Result<(), f64> {
    validate::validate_path_or_fd("path", path_value, "write");
    let options = validate::validate_string_or_object_options("options", options);
    if !is_direct_write_data(data) {
        return Err(write_file_data_type_error(data));
    }
    write_file_signal_from_options(options)?;
    write_file_path_or_fd(path_value, data, options, false, true)
}

/// The write a request already submitted performs at exit. Its signal was
/// checked when it was submitted, and a later abort does not cancel it.
pub(crate) unsafe fn write_file_submitted_at_exit(
    path_value: f64,
    data: f64,
    options: f64,
) -> Result<(), f64> {
    write_file_path_or_fd(path_value, data, options, false, false)
}

/// writeFileSync's loop over an ArrayBufferView, after the open: `length =
/// data.byteLength`, then `writeSync(fd, data, offset, length)` while `length
/// > 0`, each bounded by the length the accessor reported. A throw from an
/// accessor or a range check is the call's, and leaves the file to be closed.
fn write_file_sync_view<W>(data: f64, mut write: W) -> Result<(), f64>
where
    W: FnMut(&[u8]) -> Result<(), f64>,
{
    let scope = crate::gc::RuntimeHandleScope::new();
    let data = scope.root_nanbox_f64(data);
    let mut outcome = Ok(());
    crate::exception::catch_js_throw(|| {
        let first = scope.root_nanbox_f64(crate::fs::view_byte_length_get(data.get_nanbox_f64()));
        // Only the first length can be a heap value; the rest are numbers.
        let mut remaining: Option<f64> = None;
        let mut offset = 0usize;
        loop {
            let length = remaining.unwrap_or_else(|| first.get_nanbox_f64());
            if crate::builtins::js_rel_gt(length, 0.0).to_bits() != crate::value::TAG_TRUE {
                return;
            }
            let length = remaining.unwrap_or_else(|| first.get_nanbox_f64());
            let (start, count) = crate::fs::view_write_extent(&data, offset as f64, length);
            let bytes = match write_file_chunk_bytes(data.get_nanbox_f64(), 0) {
                Ok(bytes) => bytes,
                Err(error) => return outcome = Err(error),
            };
            let end = start.saturating_add(count).min(bytes.len());
            let chunk = &bytes[start.min(end)..end];
            if let Err(error) = write(chunk) {
                return outcome = Err(error);
            }
            offset = start + chunk.len();
            let length = remaining.unwrap_or_else(|| first.get_nanbox_f64());
            remaining = Some(crate::builtins::js_number_coerce(length) - chunk.len() as f64);
            if chunk.is_empty() {
                return;
            }
        }
    })?;
    outcome
}

unsafe fn write_file_path_or_fd(
    path_value: f64,
    data: f64,
    options: f64,
    check_signal: bool,
    sync_byte_length_reads: bool,
) -> Result<(), f64> {
    validate::validate_path_or_fd("path", path_value, "write");
    let options = validate::validate_string_or_object_options("options", options);
    validate_write_file_data_source(data)?;
    if check_signal {
        let signal = write_file_signal_from_options(options)?;
        check_write_file_aborted(signal)?;
    }

    let is_view = sync_byte_length_reads && crate::object::view_brand::view_brand(data).is_some();
    if let Some(fd) = numeric_fd_value(path_value) {
        if is_view {
            return write_file_sync_view(data, |bytes| {
                write_fd_chunk_result(fd, bytes, false).map_err(|error| error.value())
            });
        }
        return consume_write_file_input(data, options, check_signal, |bytes| {
            write_fd_chunk_result(fd, bytes, false).map_err(|error| error.value())
        });
    }

    let path = match decode_path_value(path_value) {
        Some(path) => path,
        None => validate::throw_invalid_path_arg("path", path_value),
    };
    let flag = write_file_flag(options, "w");
    let mode = write_mode_from_options(options);
    let mut file = match open_file_for_write_flag(&path, &flag, mode) {
        Ok(file) => file,
        Err(err) => return Err(build_fs_error_value(&err, "open", &path)),
    };
    if is_view {
        return write_file_sync_view(data, |bytes| {
            file.write_all(bytes)
                .map_err(|err| build_fs_error_value(&err, "write", &path))
        });
    }
    consume_write_file_input(data, options, check_signal, |bytes| {
        file.write_all(bytes)
            .map_err(|err| build_fs_error_value(&err, "write", &path))
    })
}

#[cfg(test)]
mod write_input_tests {
    use super::*;
    use crate::buffer::bytes::{self, Brand};

    #[test]
    fn byte_write_input_retains_the_visible_storage_without_a_copy() {
        // Pointer identity is the B1 contract: copying can preserve output
        // while reintroducing an allocation for every extracted file.
        for brand in [Brand::Buffer, Brand::Uint8Array, Brand::DataView] {
            for len in [1, 255, 256, 257, 1024 * 1024] {
                let data = vec![0x61; len];
                let value = bytes::from_slice(brand, &data);
                let visible = bytes::no_gc(|scope| bytes::bytes(value, scope).unwrap().as_ptr());
                let chunk = write_file_chunk_bytes(value, 0).unwrap();
                assert_eq!(
                    chunk.as_ptr(),
                    visible,
                    "writeFile copied {brand:?}, {len} bytes"
                );
                assert_eq!(&*chunk, data);
            }
        }
        let source = bytes::from_slice(Brand::Buffer, b"before-visible-after");
        let source_ptr =
            JSValue::from_bits(source.to_bits()).as_pointer::<crate::buffer::BufferHeader>();
        let view = crate::buffer::js_buffer_slice(source_ptr, 7, 14);
        let value = crate::value::js_nanbox_pointer(view as i64);
        let visible = bytes::no_gc(|scope| bytes::bytes(value, scope).unwrap().as_ptr());
        let chunk = write_file_chunk_bytes(value, 2).unwrap();
        assert_eq!(chunk.as_ptr(), visible);
        assert_eq!(&*chunk, b"visible");
    }
}
