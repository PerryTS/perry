//! `writeFile` / `writeFileSync` input-consumption helpers, split out of
//! `stream.rs` to keep that file under the 2k-line limit. These resolve the
//! many shapes Node accepts for the `data` argument (string, Buffer,
//! TypedArray/DataView, async iterables, streams) and the abort-`signal`
//! option, then drive the bytes to an fd or path. `use super::*` pulls in the
//! private `stream.rs` helpers (`bytes_from_buffer_value`,
//! `encoding_tag_from_options`, `object_value`, the `STREAM_REGISTRY`, …).

use super::*;

mod deferred;
pub(crate) use deferred::{close_after_writes, try_start_deferred_write_file};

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
use crate::buffer::bytes::{NotBytes, ReadLease};
use crate::fs::fd_sync_ops::sync_file;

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
        return match ReadLease::new(crate::value::js_nanbox_pointer(addr as i64)) {
            Ok(bytes) => Ok(bytes),
            Err(NotBytes::Detached) => Ok(ReadLease::Snapshot(Vec::new())),
            Err(_) => Err(write_file_data_type_error(value)),
        };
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

/// The iterator, and whether it came from `Symbol.asyncIterator`.
fn write_file_iterator_for_value(value: f64) -> Option<(f64, bool)> {
    if write_file_raw_ptr_from_value(value) == 0 {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    call_well_known_iterator(value.get_nanbox_f64(), "asyncIterator")
        .map(|iterator| (iterator, true))
        .or_else(|| {
            call_well_known_iterator(value.get_nanbox_f64(), "iterator")
                .map(|iterator| (iterator, false))
        })
}

/// The `data` of the sync forms and of callback `appendFile`: a string, Buffer
/// or view, not a stream or an iterable.
pub(crate) fn validate_direct_write_data(data: f64) {
    if !is_direct_write_data(data) {
        crate::exception::throw_open(write_file_data_type_error(data));
    }
}

/// The `data` of the promise forms and of callback `writeFile`: also a stream
/// or an iterable.
pub(crate) fn validate_write_file_source(data: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let data = scope.root_nanbox_f64(data);
    if !is_write_file_iterable_source(data.get_nanbox_f64()) {
        validate_direct_write_data(data.get_nanbox_f64());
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

/// node's checks of `encoding` and `flush`, which throw; the answer is `flush`.
pub(crate) fn validate_write_file_options(options: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let field = |name: &[u8]| {
        unsafe { options_field_value(options.get_nanbox_f64(), name) }
            .map(|value| f64::from_bits(value.bits()))
    };
    let encoding = if JSValue::from_bits(options.get_nanbox_f64().to_bits()).is_any_string() {
        Some(options.get_nanbox_f64())
    } else {
        field(b"encoding")
    };
    if let Some(encoding) = encoding.filter(|value| crate::value::js_is_truthy(*value) != 0) {
        if crate::buffer::js_buffer_is_encoding(encoding) == 0
            && js_string_value(encoding).as_deref() != Some("buffer")
        {
            crate::validators::throw_invalid_arg_value_inspected(
                "encoding",
                "is invalid encoding",
                encoding,
            );
        }
    }
    let flush = field(b"flush").map(|value| (value, JSValue::from_bits(value.to_bits())));
    match flush {
        Some((value, js)) if !js.is_undefined() && !js.is_null() => {
            crate::validators::validate_boolean(value, "options.flush");
            js.as_bool()
        }
        _ => false,
    }
}

/// The bytes a view holds now, which a later transfer of its buffer does not
/// take away; `None` for data that cannot change.
pub(crate) fn hold_view_bytes(data: f64) -> Option<ReadLease> {
    if !is_direct_write_data(data) || JSValue::from_bits(data.to_bits()).is_any_string() {
        return None;
    }
    write_file_chunk_bytes(data, 0).ok()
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

pub(crate) fn write_fd_chunk_result(fd: i32, bytes: &[u8]) -> Result<(), crate::error::CoreError> {
    let result = FD_REGISTRY.with(|registry| {
        let mut registry = registry.borrow_mut();
        let Some(file) = registry.get_mut(&fd) else {
            return Err(std::io::Error::from_raw_os_error(libc::EBADF));
        };
        if FD_APPEND_MODE.with(|flags| flags.borrow().get(&fd).copied().unwrap_or(false)) {
            file.seek(SeekFrom::End(0))?;
        }
        file.write_all(bytes)
    });
    result.map_err(|err| unsafe { fs_error_no_path(&err, "write") })
}

/// node's `writeFileSync`, and its `appendFileSync` with the default flag `a`.
/// Options are validated as `getOptions` does (an `options.signal` must be an
/// AbortSignal), and an aborted signal does not stop the synchronous write.
pub(crate) unsafe fn write_file_sync_result(
    path_value: f64,
    data: f64,
    options: f64,
    default_flag: &str,
) -> Result<(), f64> {
    validate::validate_path_or_fd("path", path_value, "write");
    let options = validate::validate_string_or_object_options("options", options);
    validate_direct_write_data(data);
    let scope = crate::gc::RuntimeHandleScope::new();
    let path_value = scope.root_nanbox_f64(path_value);
    let data = scope.root_nanbox_f64(data);
    let options = scope.root_nanbox_f64(options);
    write_file_signal_from_options(options.get_nanbox_f64())?;
    write_file_path_or_fd(
        path_value.get_nanbox_f64(),
        data.get_nanbox_f64(),
        options.get_nanbox_f64(),
        default_flag,
        None,
        false,
        crate::object::view_brand::view_brand(data.get_nanbox_f64()).is_some(),
    )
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

/// Write a string, Buffer or view. `held` is what a view contained when an
/// async form was called. `check_signal: false` is a request submitted before
/// its signal aborted: the abort no longer cancels it.
pub(crate) unsafe fn write_file_path_or_fd(
    path_value: f64,
    data: f64,
    options: f64,
    default_flag: &str,
    held: Option<&[u8]>,
    check_signal: bool,
    sync_byte_length_reads: bool,
) -> Result<(), f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let path_value = scope.root_nanbox_f64(path_value);
    let data = scope.root_nanbox_f64(data);
    let options = scope.root_nanbox_f64(options);
    validate::validate_path_or_fd("path", path_value.get_nanbox_f64(), "write");
    options.set_nanbox_f64(validate::validate_string_or_object_options(
        "options",
        options.get_nanbox_f64(),
    ));
    let flush = validate_write_file_options(options.get_nanbox_f64());
    validate_direct_write_data(data.get_nanbox_f64());
    if check_signal {
        check_write_file_aborted(write_file_signal_from_options(options.get_nanbox_f64())?)?;
    }
    let encoding = encoding_tag_from_options(options.get_nanbox_f64());

    let fd = numeric_fd_value(path_value.get_nanbox_f64());
    let mut file = None;
    if fd.is_none() {
        let path = decode_path_value(path_value.get_nanbox_f64()).unwrap_or_else(|| {
            validate::throw_invalid_path_arg("path", path_value.get_nanbox_f64())
        });
        match open_file_for_write(&path, options.get_nanbox_f64(), default_flag) {
            Ok(opened) => file = Some((opened, path)),
            Err(err) => return Err(build_fs_error_value(&err, "open", &path)),
        }
    }
    let mut write = |bytes: &[u8]| match (&mut file, fd) {
        (Some((file, path)), _) => file
            .write_all(bytes)
            .map_err(|err| build_fs_error_value(&err, "write", path)),
        (None, fd) => write_fd_chunk_result(fd.unwrap_or(-1), bytes).map_err(|error| error.value()),
    };
    if sync_byte_length_reads {
        write_file_sync_view(data.get_nanbox_f64(), write)?;
    } else if let Some(bytes) = held {
        write(bytes)?;
    } else {
        write(&*write_file_chunk_bytes(data.get_nanbox_f64(), encoding)?)?;
    }
    match (&file, fd) {
        (Some((file, path)), _) if flush => {
            sync_file(file, false).map_err(|err| build_fs_error_value(&err, "fsync", path))
        }
        (None, Some(fd)) if flush && sync_byte_length_reads => {
            fsync_result(fd).map_err(|error| error.value())
        }
        _ => Ok(()),
    }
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
