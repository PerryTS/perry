//! POSIX fd ops: open/close/read/write/readv/writev, mkdtemp, realpath,
//! readlink, link/symlink, rename, truncate, fchmod/fchown/fstat/fsync/
//! fdatasync/ftruncate/futimes/utimes/lutimes/rmdir + statfs builder.

use crate::agent_state::fs;
use std::io::{Read, Seek, SeekFrom, Write};

use crate::closure::ClosureHeader;

use super::*;

/// `Array.isArray` semantics, so subclass and Proxy arrays reach the
/// subclass-aware accessors; anything else is null, never a masked word.
pub(crate) fn array_ptr_from_value(value: f64) -> *const crate::array::ArrayHeader {
    if crate::array::js_array_is_array(value).to_bits() != crate::value::TAG_TRUE {
        return std::ptr::null();
    }
    crate::value::JSValue::from_bits(value.to_bits()).as_pointer::<crate::array::ArrayHeader>()
}

/// Node's `validateBufferArray`: `buffers` is an array of `ArrayBufferView`s,
/// checked before the fd.
pub(crate) fn validate_buffer_array(buffers_value: f64) {
    let (all_views, buffers_value) = {
        let scope = crate::gc::RuntimeHandleScope::new();
        let buffers = scope.root_nanbox_f64(buffers_value);
        let arr = array_ptr_from_value(buffers_value);
        let mut all_views = !arr.is_null();
        if all_views {
            for i in 0..crate::array::js_array_length(arr) {
                // An index getter runs program code, which can move the array.
                let arr = array_ptr_from_value(buffers.get_nanbox_f64());
                let item = crate::array::js_array_get_f64(arr, i);
                if crate::object::view_brand::view_brand(item).is_none() {
                    all_views = false;
                    break;
                }
            }
        }
        (all_views, buffers.get_nanbox_f64())
    };
    if !all_views {
        crate::validators::throw_invalid_arg_type("buffers", "an ArrayBufferView[]", buffers_value);
    }
}

pub(super) fn open_options_from_flags(flags_value: f64) -> (fs::OpenOptions, bool) {
    if flags_value.is_finite() {
        let mut opts = fs::OpenOptions::new();
        let append_mode = apply_numeric_open_flags(&mut opts, flags_value as i32);
        return (opts, append_mode);
    }
    open_options_from_flag_str(&flag_string(flags_value))
}

/// The string-flag half of `open_options_from_flags`, callable without a
/// NaN-boxed value: the deferred `fs.WriteStream` open (#9493) runs on a later
/// event-loop turn holding only the Rust-side flag string.
pub(crate) fn open_options_from_flag_str(flags: &str) -> (fs::OpenOptions, bool) {
    let mut opts = fs::OpenOptions::new();
    // node's `stringToFlags` spellings.
    let flags = match flags {
        "as" | "sa" => "a",
        "as+" | "sa+" => "a+",
        "xa" => "ax",
        "xa+" => "ax+",
        "xw" => "wx",
        "xw+" => "wx+",
        "sr+" => "rs+",
        flags => flags,
    };
    let append_mode = matches!(flags, "a" | "a+" | "ax" | "ax+");
    {
        match flags {
            "r" | "rs" => {
                opts.read(true);
            }
            "r+" | "rs+" => {
                opts.read(true).write(true);
            }
            "w" => {
                opts.write(true).create(true).truncate(true);
            }
            "w+" => {
                opts.read(true).write(true).create(true).truncate(true);
            }
            "a" => {
                opts.write(true).create(true).append(true);
            }
            "a+" => {
                opts.read(true).write(true).create(true).append(true);
            }
            "wx" => {
                opts.write(true).create_new(true);
            }
            "wx+" => {
                opts.read(true).write(true).create_new(true);
            }
            "ax" => {
                opts.write(true).create_new(true).append(true);
            }
            "ax+" => {
                opts.read(true).write(true).create_new(true).append(true);
            }
            _ => {
                opts.read(true);
            }
        }
    }
    (opts, append_mode)
}

#[cfg(unix)]
fn apply_numeric_open_flags(opts: &mut fs::OpenOptions, flags: i32) -> bool {
    use std::os::unix::fs::OpenOptionsExt;
    match flags & libc::O_ACCMODE {
        libc::O_WRONLY => {
            opts.write(true);
        }
        libc::O_RDWR => {
            opts.read(true).write(true);
        }
        _ => {
            opts.read(true);
        }
    }
    if flags & libc::O_CREAT != 0 && flags & libc::O_EXCL != 0 {
        opts.create_new(true);
    } else if flags & libc::O_CREAT != 0 {
        opts.create(true);
    }
    if flags & libc::O_TRUNC != 0 {
        opts.truncate(true);
    }
    let append_mode = flags & libc::O_APPEND != 0;
    if append_mode {
        opts.append(true).write(true);
    }
    // Everything `OpenOptions` does not model — O_NONBLOCK, O_NOCTTY, O_NOFOLLOW,
    // O_SYNC, O_CLOEXEC… — still has to reach open(2); Node passes the flag word
    // through verbatim. Dropping O_NONBLOCK left the descriptor blocking, so a
    // `readSync` that Node answers with EAGAIN hung forever instead.
    // `custom_flags` cannot clobber the access mode: std masks O_ACCMODE out.
    const MODELED: i32 =
        libc::O_ACCMODE | libc::O_CREAT | libc::O_EXCL | libc::O_TRUNC | libc::O_APPEND;
    opts.custom_flags(flags & !MODELED);
    append_mode
}

#[cfg(not(unix))]
fn apply_numeric_open_flags(opts: &mut fs::OpenOptions, flags: i32) -> bool {
    let append_mode = flags & 0x8 != 0;
    let access = flags & 0x3;
    match access {
        1 => {
            opts.write(true);
        }
        2 => {
            opts.read(true).write(true);
        }
        _ => {
            opts.read(true);
        }
    }
    if flags & 0x200 != 0 && flags & 0x800 != 0 {
        opts.create_new(true);
    } else if flags & 0x200 != 0 {
        opts.create(true);
    }
    if flags & 0x400 != 0 {
        opts.truncate(true);
    }
    if append_mode {
        opts.append(true).write(true);
    }
    append_mode
}

pub(crate) unsafe fn fs_open_sync_result(
    path_value: f64,
    flags_value: f64,
) -> Result<i32, (std::io::Error, String)> {
    fs_open_sync_mode_result(
        path_value,
        flags_value,
        f64::from_bits(crate::value::TAG_UNDEFINED),
    )
}

/// Pass `mode` to `open(2)`: the umask applies, and only an open that
/// creates the file uses it.
pub(super) fn apply_open_mode(opts: &mut fs::OpenOptions, mode: Option<u32>) {
    #[cfg(unix)]
    if let Some(mode) = mode {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(mode & 0o7777);
    }
    #[cfg(not(unix))]
    let _ = (opts, mode);
}

/// `fs.open*(path, flags, mode)`: `mode` is node's file mode (default
/// `0o666`), validated after the path as node's `parseFileMode` does.
pub(crate) unsafe fn fs_open_sync_mode_result(
    path_value: f64,
    flags_value: f64,
    mode_value: f64,
) -> Result<i32, (std::io::Error, String)> {
    crate::fs::validate::validate_path("path", path_value);
    let path_str = match decode_path_value(path_value) {
        Some(s) => s,
        None => {
            return Err((
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid path"),
                String::new(),
            ));
        }
    };
    let mode = super::parse_file_mode(mode_value, "mode");
    if opens_read_only(flags_value) {
        if let Some(bytes) = crate::embedded::lookup(&path_str) {
            let entry = FdEntry::Embedded(std::io::Cursor::new(bytes));
            return Ok(register_opened_file(entry, &path_str, false));
        }
        if crate::embedded::is_virtual_path(&path_str) {
            return Err((enoent_os_error(), path_str.into_text()));
        }
    }
    let (mut opts, append_mode) = open_options_from_flags(flags_value);
    apply_open_mode(&mut opts, mode);
    match opts.open(crate::agent_state::os_path(path_str.as_path())) {
        Ok(file) => Ok(register_opened_file(file, &path_str, append_mode)),
        Err(err) => Err((err, path_str.into_text())),
    }
}

/// Numeric flag bits that create, replace or extend a file, as
/// `apply_numeric_open_flags` reads them.
#[cfg(unix)]
const WRITE_INTENT_FLAGS: i32 =
    libc::O_ACCMODE | libc::O_CREAT | libc::O_EXCL | libc::O_TRUNC | libc::O_APPEND;
#[cfg(not(unix))]
const WRITE_INTENT_FLAGS: i32 = 0x3 | 0x8 | 0x200 | 0x400 | 0x800;

/// Whether an open with these flags can be served by the embedded registry.
fn opens_read_only(flags_value: f64) -> bool {
    if flags_value.is_finite() {
        return flags_value as i32 & WRITE_INTENT_FLAGS == 0;
    }
    matches!(flag_string(flags_value).as_str(), "r" | "rs" | "sr")
}

/// Register an opened file under a fresh synthetic fd.
fn register_opened_file(file: impl Into<FdEntry>, path_str: &str, append_mode: bool) -> i32 {
    crate::fs_hook_slots::install_fd();
    let fd = allocate_synthetic_fd();
    FD_REGISTRY.with(|r| {
        r.borrow_mut().insert(fd, file);
    });
    FD_PATHS.with(|r| {
        r.borrow_mut().insert(fd, path_str.to_string());
    });
    FD_APPEND_MODE.with(|r| {
        r.borrow_mut().insert(fd, append_mode);
    });
    fd
}

/// #9493: open + register `path_str` with a flag string, for the deferred
/// `fs.WriteStream` open. Path validation (the throwing kind) already ran on
/// the constructing turn, so this takes the decoded Rust path and never
/// throws; the caller turns an `Err` into the stream's `'error'` event.
/// `mode` is node's `{ mode }`, the `open(2)` mode argument: it applies only
/// when the open creates the file.
pub(crate) fn fs_open_path_str_mode_result(
    path_str: &str,
    flags: &str,
    mode: Option<u32>,
) -> Result<i32, std::io::Error> {
    let (mut opts, append_mode) = open_options_from_flag_str(flags);
    apply_open_mode(&mut opts, mode);
    let file = opts.open(crate::agent_state::os_path_str(path_str))?;
    Ok(register_opened_file(file, path_str, append_mode))
}

// The path; the flags are a number or a flag string read as it is (no
// coercion); the fd is a number.
crate::realm_decl! { "node:fs.openSync", effects = { path(arg(0)); stores(fresh); returns(prim(num)) } }
/// `fs.openSync(path, flags, mode)` — small fd registry for deterministic tests.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_open_sync(path_value: f64, flags_value: f64, mode_value: f64) -> f64 {
    unsafe {
        match fs_open_sync_mode_result(path_value, flags_value, mode_value) {
            Ok(fd) => fd as f64,
            Err((err, path)) => crate::exception::throw_core(fs_error(&err, "open", &path)),
        }
    }
}

// node closeSync: validate the fd, the close.
crate::realm_decl! { "node:fs.closeSync", effects = { coerce(arg(0), ShallowInspect); stores(fresh); returns(prim(undefined)) } }
/// `fs.closeSync(fd)` — close a registry fd.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_close_sync(fd_value: f64) -> i32 {
    crate::fs::validate::validate_fd_open(fd_value, "close");
    let fd = fd_value as i32;
    FD_REGISTRY.with(|r| {
        // An adopted entry is closed here, by the program's own close.
        let removed = r.borrow_mut().remove(&fd).map(FdEntry::into_file);
        if removed.is_some() {
            FD_PATHS.with(|paths| {
                paths.borrow_mut().remove(&fd);
            });
            FD_APPEND_MODE.with(|flags| {
                flags.borrow_mut().remove(&fd);
            });
            1
        } else {
            0
        }
    })
}

// `readSync(fd, buffer, offset, length, position)` and the options form
// `readSync(fd, buffer, { offset, length, position })`
// (`js_fs_read_sync_options`, whose fields are [[Get]]): the numbers are
// read as they are (`number_arg`, `position_arg`: a non-Number is absent, a
// bigint position is read too; no ToNumber, so no `valueOf` runs); the fd is
// a number (`validate_fd_open`). The bytes go into the buffer's backing
// store (`bytes_mut`); a value that is no byte view gets nothing. The result
// is the byte count.
crate::realm_decl! { "node:fs.readSync", effects = { reads(field(arg(2), offset)); reads(field(arg(2), length)); reads(field(arg(2), position)); stores_bytes(arg(1)); returns(prim(num)) } }
/// `fs.readSync(fd, buffer, offset, length, position)` — Buffer subset.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_read_sync(
    fd_value: f64,
    buffer_value: f64,
    offset_value: f64,
    length_value: f64,
    position_value: f64,
) -> f64 {
    crate::fs::validate::validate_fd(fd_value);
    validate_read_buffer(buffer_value);
    crate::fs::validate::validate_fd_open(fd_value, "read");
    let Some((offset_value, length_value, position_value)) =
        validate_read_sync_args(buffer_value, offset_value, length_value, position_value)
    else {
        return 0.0;
    };
    match read_sync_result(
        fd_value,
        buffer_value,
        offset_value,
        length_value,
        position_value,
    ) {
        Ok(bytes) => bytes,
        // Node surfaces the syscall error (EAGAIN on a non-blocking fd with no
        // data ready, EISDIR, EIO…). Collapsing every failure to 0 made it
        // indistinguishable from a clean EOF.
        Err(err) => unsafe { crate::exception::throw_core(fs_error_no_path(&err, "read")) },
    }
}

/// Node's argument checks of `fs.readSync` after the fd, in its order: an
/// absent offset is 0 and any other non-null offset is `validateInteger(offset,
/// 'offset', 0)`; a `null` offset takes the options form (offset 0, the whole
/// buffer, position null); the position (`null`/`undefined`, an integer from
/// -1, or a bigint) is checked before the length; `length |= 0` and a zero length is 0 bytes read before anything
/// else is checked; an empty buffer cannot be written; then
/// `validateOffsetLengthRead` (`length >= 0`, `offset + length <=
/// byteLength`). `None` is the early "0 bytes" answer. An object offset is
/// left to the options-form entry.
fn validate_read_sync_args(
    buffer_value: f64,
    offset_value: f64,
    length_value: f64,
    position_value: f64,
) -> Option<(f64, f64, f64)> {
    use crate::validators::{
        format_range_received, throw_invalid_arg_type, throw_out_of_range, validate_integer,
        MAX_SAFE_INTEGER,
    };
    use crate::value::JSValue;
    let offset_jv = JSValue::from_bits(offset_value.to_bits());
    let mut offset_value = offset_value;
    let mut length_value = length_value;
    let mut position_value = position_value;
    if offset_jv.is_null() {
        offset_value = 0.0;
        length_value = buffer_len_from_value(buffer_value) as f64;
        position_value = f64::from_bits(crate::value::TAG_NULL);
    } else if offset_jv.is_undefined() {
        offset_value = 0.0;
    } else if offset_jv.is_number() || offset_jv.is_any_string() || offset_jv.is_bool() {
        validate_integer(offset_value, "offset", 0.0, MAX_SAFE_INTEGER);
    } else {
        return Some((offset_value, length_value, position_value));
    }
    let position_jv = JSValue::from_bits(position_value.to_bits());
    if position_jv.is_undefined() {
        position_value = f64::from_bits(crate::value::TAG_NULL);
    } else if !position_jv.is_null() && !position_jv.is_bigint() {
        if !position_jv.is_number() {
            throw_invalid_arg_type("position", "of type bigint or integer", position_value);
        }
        validate_integer(position_value, "position", -1.0, MAX_SAFE_INTEGER);
    }
    // `length |= 0`: ToInt32 of a number; anything else Perry reads as 0.
    let length = match number_arg(length_value) {
        Some(n) if n.is_finite() => (n.trunc().rem_euclid(4_294_967_296.0) as u32) as i32 as f64,
        _ => 0.0,
    };
    if length == 0.0 {
        return None;
    }
    let byte_length = buffer_len_from_value(buffer_value) as f64;
    if byte_length == 0.0 {
        crate::validators::throw_invalid_arg_value_inspected(
            "buffer",
            "is empty and cannot be written",
            buffer_value,
        );
    }
    if length < 0.0 {
        throw_out_of_range("length", ">= 0", &format_range_received(length));
    }
    if offset_value + length > byte_length {
        throw_out_of_range(
            "length",
            &format!("<= {}", format_range_received(byte_length - offset_value)),
            &format_range_received(length),
        );
    }
    Some((offset_value, length, position_value))
}

/// The `readSync` core, with the syscall error preserved so the throwing
/// (`fs.readSync`) and reporting (`fs.read(…, cb)`) surfaces can each render it
/// the way Node does.
pub(crate) fn read_sync_result(
    fd_value: f64,
    buffer_value: f64,
    offset_value: f64,
    length_value: f64,
    position_value: f64,
) -> Result<f64, std::io::Error> {
    let fd = fd_value as i32;
    // Node (`fs.read`/`fs.readSync`): an absent (`undefined`/`null`) offset
    // is 0 and the length is `length | 0`, so a non-number reads 0 bytes.
    // Both arrive as NaN-boxed values; read them as numbers first.
    let offset = number_arg(offset_value).unwrap_or(0.0).max(0.0) as usize;
    let length = number_arg(length_value).map_or(0, |length| length.max(0.0) as usize);
    let position = position_arg(position_value);
    let buf = buffer_ptr_from_value(buffer_value);
    if buf.is_null() {
        return Ok(0.0);
    }
    crate::buffer::bytes::no_gc(|scope| {
        FD_REGISTRY.with(|r| {
            let mut reg = r.borrow_mut();
            let Some(file) = reg.get_mut(&fd) else {
                return Ok(0.0);
            };
            let restore_pos = position.and_then(|_| file.stream_position().ok());
            if let Some(pos) = position {
                let _ = file.seek(SeekFrom::Start(pos));
            }
            unsafe {
                let Ok(bytes) = crate::buffer::bytes::bytes_mut(
                    crate::value::js_nanbox_pointer(buf as i64),
                    scope,
                ) else {
                    return Ok(0.0);
                };
                let cap = bytes.len();
                if offset >= cap {
                    if let Some(pos) = restore_pos {
                        let _ = file.seek(SeekFrom::Start(pos));
                    }
                    return Ok(0.0);
                }
                let n = length.min(cap - offset);
                let data = bytes.as_mut_ptr().add(offset);
                let result = match file.read(std::slice::from_raw_parts_mut(data, n)) {
                    Ok(read) => Ok(read as f64),
                    Err(err) => Err(err),
                };
                if let Some(pos) = restore_pos {
                    let _ = file.seek(SeekFrom::Start(pos));
                }
                result
            }
        })
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_fs_read_sync_options(
    fd_value: f64,
    buffer_value: f64,
    options_value: f64,
) -> f64 {
    crate::fs::validate::validate_fd(fd_value);
    validate_read_buffer(buffer_value);
    unsafe {
        let offset = options_number_field(options_value, b"offset").unwrap_or(0.0);
        let length = options_number_field(options_value, b"length")
            .unwrap_or_else(|| buffer_len_from_value(buffer_value) as f64 - offset.max(0.0));
        let position = options_field_value(options_value, b"position")
            .map(|v| f64::from_bits(v.bits()))
            .unwrap_or_else(|| f64::from_bits(crate::value::TAG_NULL));
        js_fs_read_sync(fd_value, buffer_value, offset, length, position)
    }
}

// Every arity's arm (`js_fs_write_buffer_sync`, `js_fs_write_sync_args`,
// `js_fs_write_sync_options_dispatch`, this): the data is a string's or a
// Buffer/TypedArray's bytes, read as they are after the view's `byteLength`
// [[Get]]s (anything else writes no bytes; no ToString); a third argument
// that is an object is the options, whose `offset`, `length` and `position`
// are [[Get]]; numbers and a bigint position are read as they are. The result is the byte count.
crate::realm_decl! { "node:fs.writeSync", effects = { reads(field(arg(2), offset)); reads(field(arg(2), length)); reads(field(arg(2), position)); stores(fresh); returns(prim(num)) } }
/// `fs.writeSync(fd, string)` — string subset.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_write_sync(fd_value: f64, data_value: f64) -> f64 {
    js_fs_write_string_sync_options(
        fd_value,
        data_value,
        f64::from_bits(crate::value::TAG_UNDEFINED),
    )
}

/// `fs.writeSync(fd, string[, position])`.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_write_string_sync_options(
    fd_value: f64,
    data_value: f64,
    position_value: f64,
) -> f64 {
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    write_encoded_string_sync(fd_value, data_value, position_value, undefined)
}

/// `fs.writeSync(fd, string[, position[, encoding]])`.
fn write_encoded_string_sync(
    fd_value: f64,
    data_value: f64,
    position_value: f64,
    encoding: f64,
) -> f64 {
    if is_view(data_value) {
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        return write_view_sync(fd_value, data_value, position_value, undefined, undefined);
    }
    crate::fs::validate::validate_fd(fd_value);
    validate_write_data(data_value);
    validate_hex_length(data_value, encoding);
    crate::fs::validate::validate_fd_open(fd_value, "write");
    match write_string_sync_result(fd_value as i32, data_value, position_value, encoding) {
        Ok(bytes) => bytes,
        Err(err) => unsafe { crate::exception::throw_core(fs_error_no_path(&err, "write")) },
    }
}

/// node's `validateEncoding` of a write, the only check it makes there: hex
/// needs an even length. An encoding it does not know is utf8.
pub(crate) fn validate_hex_length(data_value: f64, encoding: f64) {
    const HEX: i32 = 1;
    if crate::buffer::js_encoding_tag_from_value(encoding) != HEX {
        return;
    }
    let length = unsafe { crate::value::js_get_property(data_value, b"length".as_ptr() as i64, 6) };
    if length % 2.0 != 0.0 {
        crate::validators::throw_invalid_arg_value_inspected(
            "encoding",
            &format!("is invalid for data of length {length}"),
            encoding,
        );
    }
}

pub(crate) fn write_string_sync_result(
    fd: i32,
    data_value: f64,
    position_value: f64,
    encoding: f64,
) -> Result<f64, std::io::Error> {
    let encoding = crate::buffer::js_encoding_tag_from_value(encoding);
    let bytes = bytes_from_string_value(data_value, encoding);
    let position = write_position_arg(position_value);
    FD_REGISTRY.with(|r| {
        let mut reg = r.borrow_mut();
        let Some(file) = reg.get_mut(&fd) else {
            return Ok(0.0);
        };
        let restore_pos = position.and_then(|_| file.stream_position().ok());
        if let Some(pos) = position {
            let _ = file.seek(SeekFrom::Start(pos));
        }
        let result = file.write(&bytes).map(|written| written as f64);
        if let Some(pos) = restore_pos {
            let _ = file.seek(SeekFrom::Start(pos));
        }
        result
    })
}

/// `fs.writeSync(fd, buffer, offset, length, position)` — Buffer subset.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_write_buffer_sync(
    fd_value: f64,
    buffer_value: f64,
    offset_value: f64,
    length_value: f64,
    position_value: f64,
) -> f64 {
    if is_view(buffer_value) {
        return write_view_sync(
            fd_value,
            buffer_value,
            offset_value,
            length_value,
            position_value,
        );
    }
    // `writeSync(fd, string, position, encoding)`.
    write_encoded_string_sync(fd_value, buffer_value, offset_value, length_value)
}

pub(crate) fn write_buffer_sync_inner(
    fd: i32,
    buffer_value: f64,
    offset_value: f64,
    length_value: f64,
    position_value: f64,
) -> f64 {
    write_buffer_sync_result(fd, buffer_value, offset_value, length_value, position_value)
        .unwrap_or(0.0)
}

pub(crate) fn write_buffer_sync_result(
    fd: i32,
    buffer_value: f64,
    offset_value: f64,
    length_value: f64,
    position_value: f64,
) -> Result<f64, std::io::Error> {
    // Node: an absent (`undefined`/`null`) offset is 0 and a non-number
    // length is "the rest of the buffer after offset". Both arrive as
    // NaN-boxed values, which plain f64 arithmetic reads as 0 bytes.
    let offset = number_arg(offset_value).unwrap_or(0.0).max(0.0) as usize;
    let length = number_arg(length_value).map_or(usize::MAX, |length| length.max(0.0) as usize);
    let position = write_position_arg(position_value);
    let buf = buffer_ptr_from_value(buffer_value);
    if buf.is_null() {
        return Ok(0.0);
    }
    crate::buffer::bytes::no_gc(|scope| {
        FD_REGISTRY.with(|r| {
            let mut reg = r.borrow_mut();
            let Some(file) = reg.get_mut(&fd) else {
                return Ok(0.0);
            };
            let restore_pos = position.and_then(|_| file.stream_position().ok());
            if let Some(pos) = position {
                let _ = file.seek(SeekFrom::Start(pos));
            }
            unsafe {
                let Ok(bytes) =
                    crate::buffer::bytes::bytes(crate::value::js_nanbox_pointer(buf as i64), scope)
                else {
                    return Ok(0.0);
                };
                let cap = bytes.len();
                if offset >= cap {
                    if let Some(pos) = restore_pos {
                        let _ = file.seek(SeekFrom::Start(pos));
                    }
                    return Ok(0.0);
                }
                let n = length.min(cap - offset);
                let data = bytes.as_ptr().add(offset);
                let result = file
                    .write(std::slice::from_raw_parts(data, n))
                    .map(|written| written as f64);
                if let Some(pos) = restore_pos {
                    let _ = file.seek(SeekFrom::Start(pos));
                }
                result
            }
        })
    })
}

pub(crate) fn is_view(value: f64) -> bool {
    crate::object::view_brand::view_brand(value).is_some()
}

/// Node's `validateBuffer`: what is read into must be a view.
pub(crate) fn validate_read_buffer(value: f64) {
    if !is_view(value) {
        crate::validators::throw_invalid_arg_type(
            "buffer",
            "an instance of Buffer, TypedArray, or DataView",
            value,
        );
    }
}

/// What is written must be a string or a view.
pub(crate) fn validate_write_data(value: f64) {
    let is_bytes =
        is_view(value) || crate::value::JSValue::from_bits(value.to_bits()).is_any_string();
    if !is_bytes || crate::validators::is_key(value) {
        crate::validators::throw_invalid_arg_type(
            "buffer",
            "of type string or an instance of Buffer, TypedArray, or DataView",
            value,
        );
    }
}

/// node's `writeSync` on an ArrayBufferView. A third argument that is an
/// object or null is the options, destructured in node's order (a missing
/// length defaults to `byteLength - offset` there); the bytes written are
/// [`view_write_extent`]'s range.
fn write_view_sync(
    fd_value: f64,
    data: f64,
    offset_or_options: f64,
    length: f64,
    position: f64,
) -> f64 {
    use crate::value::JSValue;
    crate::fs::validate::validate_fd(fd_value);
    let null = f64::from_bits(crate::value::TAG_NULL);
    let scope = crate::gc::RuntimeHandleScope::new();
    let data = scope.root_nanbox_f64(data);
    let third = JSValue::from_bits(offset_or_options.to_bits());
    let is_options = third.is_null()
        || (third.is_pointer() && !crate::object::value_is_callable(offset_or_options));
    let (offset, length, position) = if is_options {
        let options = scope.root_nanbox_f64(offset_or_options);
        let field = |name: &[u8]| unsafe {
            options_field_value(options.get_nanbox_f64(), name).map(|v| f64::from_bits(v.bits()))
        };
        let offset = field(b"offset").filter(|v| !JSValue::from_bits(v.to_bits()).is_undefined());
        let offset = scope.root_nanbox_f64(offset.unwrap_or(0.0));
        let length = match field(b"length") {
            Some(length) => length,
            None => {
                let offset = crate::builtins::js_number_coerce(offset.get_nanbox_f64());
                view_default_length(data.get_nanbox_f64(), offset)
            }
        };
        let length = scope.root_nanbox_f64(length);
        let position = field(b"position").unwrap_or(null);
        (offset.get_nanbox_f64(), length.get_nanbox_f64(), position)
    } else if JSValue::from_bits(position.to_bits()).is_undefined() {
        (offset_or_options, length, null)
    } else {
        (offset_or_options, length, position)
    };
    let offset = scope.root_nanbox_f64(offset);
    let length = scope.root_nanbox_f64(length);
    let position = scope.root_nanbox_f64(position);
    let (start, count) = view_write_extent(&data, offset.get_nanbox_f64(), length.get_nanbox_f64());
    crate::fs::validate::validate_fd_open(fd_value, "write");
    match write_buffer_sync_result(
        fd_value as i32,
        data.get_nanbox_f64(),
        start as f64,
        count as f64,
        position.get_nanbox_f64(),
    ) {
        Ok(bytes) => bytes,
        Err(err) => unsafe { crate::exception::throw_core(fs_error_no_path(&err, "write")) },
    }
}

/// node's `writeSync` range on an ArrayBufferView: a nullish offset is 0,
/// otherwise `validateInteger`; a length that is not a number is
/// `byteLength - offset`; then `validateOffsetLengthWrite` against a fresh
/// `byteLength`. Each `byteLength` is a [[Get]], so an accessor runs, and the
/// range is the one it reported, not the view's current extent.
pub(crate) fn view_write_extent(
    data: &crate::gc::RuntimeHandle<'_>,
    offset_value: f64,
    length_value: f64,
) -> (usize, usize) {
    use crate::validators::{
        format_range_received, throw_out_of_range, validate_int32, validate_integer,
        MAX_SAFE_INTEGER,
    };
    let offset_jv = crate::value::JSValue::from_bits(offset_value.to_bits());
    let offset = if offset_jv.is_undefined() || offset_jv.is_null() {
        0.0
    } else {
        validate_integer(offset_value, "offset", 0.0, MAX_SAFE_INTEGER)
    };
    let length = match number_arg(length_value) {
        Some(length) => length,
        None => view_default_length(data.get_nanbox_f64(), offset),
    };
    let byte_length =
        crate::builtins::js_number_coerce(view_byte_length_get(data.get_nanbox_f64()));
    if offset > byte_length {
        throw_out_of_range(
            "offset",
            &format!("<= {}", format_range_received(byte_length)),
            &format_range_received(offset),
        );
    }
    if length > byte_length - offset {
        throw_out_of_range(
            "length",
            &format!("<= {}", format_range_received(byte_length - offset)),
            &format_range_received(length),
        );
    }
    if length < 0.0 {
        throw_out_of_range("length", ">= 0", &format_range_received(length));
    }
    let length = validate_int32(length, "length", 0, i32::MAX);
    (offset as usize, length as usize)
}

fn view_default_length(data: f64, offset: f64) -> f64 {
    crate::builtins::js_number_coerce(view_byte_length_get(data)) - offset
}

pub(crate) fn view_byte_length_get(data: f64) -> f64 {
    const KEY: &[u8] = b"byteLength";
    unsafe { crate::value::js_get_property(data, KEY.as_ptr() as i64, KEY.len() as i64) }
}

/// A file position argument: a non-negative number, or `None` (`null`,
/// `undefined`, `-1`) for "use the current file position".
fn position_arg(value: f64) -> Option<u64> {
    // Node accepts a bigint position as well as a number.
    let jv = crate::value::JSValue::from_bits(value.to_bits());
    let number = if jv.is_bigint() {
        Some(crate::bigint::js_bigint_to_f64(
            jv.as_bigint_ptr() as *const crate::bigint::BigIntHeader
        ))
    } else {
        number_arg(value)
    };
    number
        .filter(|position| position.is_finite() && *position >= 0.0)
        .map(|position| position as u64)
}

/// Where a write goes: Node writes at the file's own position for a bigint and
/// for a number that is no integer, too.
fn write_position_arg(value: f64) -> Option<u64> {
    number_arg(value)
        .filter(|position| position.fract() == 0.0 && *position >= 0.0)
        .map(|position| position as u64)
}

/// A number argument as an f64, whether it is a plain double or an int32.
fn number_arg(value: f64) -> Option<f64> {
    let jv = crate::value::JSValue::from_bits(value.to_bits());
    if jv.is_number() {
        Some(value)
    } else {
        None
    }
}

/// `fs.writeSync(fd, buffer, offset, length)`, and the four-argument string
/// form `fs.writeSync(fd, string, position, encoding)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_write_sync_args(
    fd_value: f64,
    data_value: f64,
    third: f64,
    fourth: f64,
) -> f64 {
    if is_view(data_value) {
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        return write_view_sync(fd_value, data_value, third, fourth, undefined);
    }
    write_encoded_string_sync(fd_value, data_value, third, fourth)
}

/// `fs.writeSync(fd, data, third)`: `third` is an options object, a
/// buffer offset (Buffer data), or a file position (string data).
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_write_sync_options_dispatch(
    fd_value: f64,
    data_value: f64,
    options_value: f64,
) -> f64 {
    if is_view(data_value) {
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        return write_view_sync(fd_value, data_value, options_value, undefined, undefined);
    }
    js_fs_write_string_sync_options(fd_value, data_value, options_value)
}

// node readvSync: the fd validated, the read into each buffer, the byte count; it calls no program function.
crate::realm_decl! { "node:fs.readvSync", effects = { coerce(arg(0), ShallowInspect); coerce(arg(2), ShallowInspect); stores_bytes(elems(arg(1))); stores(fresh); returns(prim(num)) } }
/// `fs.readvSync(fd, buffers[, position])` — deterministic Buffer[] subset.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_readv_sync(fd_value: f64, buffers_value: f64, position_value: f64) -> f64 {
    validate_buffer_array(buffers_value);
    // #2013: always reject a non-number fd; only run the EBADF registry
    // probe when the iovec array is non-empty. Node's empty-array path
    // surfaces `EINVAL` from the syscall instead of the JS-level EBADF —
    // matching that exact code would need an `EINVAL` throw here that
    // doesn't fit the validate-then-pass shape, so we settle for the
    // common-case `readv(123, [buf])` → `EBADF` parity and leave the
    // empty-array divergence as a follow-up.
    let buffers_for_check = array_ptr_from_value(buffers_value);
    let buffers_nonempty =
        !buffers_for_check.is_null() && crate::array::js_array_length(buffers_for_check) > 0;
    if buffers_nonempty {
        crate::fs::validate::validate_fd_open(fd_value, "read");
    } else {
        crate::fs::validate::validate_fd(fd_value);
    }
    let fd = fd_value as i32;
    let position = if position_value.is_finite() && position_value >= 0.0 {
        Some(position_value as u64)
    } else {
        None
    };
    let buffers = array_ptr_from_value(buffers_value);
    if buffers.is_null() {
        return 0.0;
    }
    let handles = crate::gc::RuntimeHandleScope::new();
    let buffers = handles.root_raw_const_ptr(buffers);
    FD_REGISTRY.with(|r| {
        let mut reg = r.borrow_mut();
        let Some(file) = reg.get_mut(&fd) else {
            return 0.0;
        };
        let restore_pos = position.and_then(|_| file.stream_position().ok());
        if let Some(pos) = position {
            let _ = file.seek(SeekFrom::Start(pos));
        }
        let mut total = 0usize;
        unsafe {
            let len =
                buffers.with_const_ptr(|buffers_ptr| crate::array::js_array_length(buffers_ptr));
            for i in 0..len {
                let value = buffers
                    .with_const_ptr(|buffers_ptr| crate::array::js_array_get_f64(buffers_ptr, i));
                let buf = buffer_ptr_from_value(value);
                if buf.is_null() {
                    continue;
                }
                let (filled, eof) = crate::buffer::bytes::no_gc(|scope| {
                    let Ok(bytes) = crate::buffer::bytes::bytes_mut(
                        crate::value::js_nanbox_pointer(buf as i64),
                        scope,
                    ) else {
                        return (0, false);
                    };
                    let cap = bytes.len();
                    if cap == 0 {
                        return (0, false);
                    }
                    let data = bytes.as_mut_ptr();
                    // Node's readv fills each iovec completely (short read only
                    // at EOF). Use `read` in a loop so we don't return partially
                    // filled buffers when the kernel splits the read.
                    let mut filled = 0usize;
                    let mut eof = false;
                    while filled < cap {
                        let slice = std::slice::from_raw_parts_mut(data.add(filled), cap - filled);
                        match file.read(slice) {
                            Ok(0) => {
                                eof = true;
                                break;
                            }
                            Ok(n) => filled += n,
                            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                            Err(_) => {
                                eof = true;
                                break;
                            }
                        }
                    }
                    (filled, eof)
                });
                total += filled;
                if eof {
                    break;
                }
            }
        }
        if let Some(pos) = restore_pos {
            let _ = file.seek(SeekFrom::Start(pos));
        }
        total as f64
    })
}

// node writevSync: the fd validated, each buffer written, the byte count; it calls no program function.
crate::realm_decl! { "node:fs.writevSync", effects = { coerce(arg(0), ShallowInspect); coerce(arg(2), ShallowInspect); reads(elems(arg(1))); stores(fresh); returns(prim(num)) } }
/// `fs.writevSync(fd, buffers[, position])` — deterministic Buffer[] subset.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_writev_sync(fd_value: f64, buffers_value: f64, position_value: f64) -> f64 {
    validate_buffer_array(buffers_value);
    // Match Node: skip fd validation when the buffers array is empty (Node's
    // own writev returns 0 without touching the fd), validate only when
    // there's something to write.
    let buffers_for_check = array_ptr_from_value(buffers_value);
    let buffers_nonempty =
        !buffers_for_check.is_null() && crate::array::js_array_length(buffers_for_check) > 0;
    if buffers_nonempty {
        // #2013: upgrade from type-only validation to type + EBADF so
        // `fs.writevSync(123, [buf])` matches Node's
        // `EBADF: bad file descriptor, writev` instead of silently
        // returning 0.
        crate::fs::validate::validate_fd_open(fd_value, "writev");
    }
    writev_sync_inner(fd_value as i32, buffers_value, position_value)
}

pub(crate) fn writev_sync_inner(fd: i32, buffers_value: f64, position_value: f64) -> f64 {
    let position = write_position_arg(position_value);
    let buffers = array_ptr_from_value(buffers_value);
    if buffers.is_null() {
        return 0.0;
    }
    let handles = crate::gc::RuntimeHandleScope::new();
    let buffers = handles.root_raw_const_ptr(buffers);
    FD_REGISTRY.with(|r| {
        let mut reg = r.borrow_mut();
        let Some(file) = reg.get_mut(&fd) else {
            return 0.0;
        };
        let restore_pos = position.and_then(|_| file.stream_position().ok());
        if let Some(pos) = position {
            let _ = file.seek(SeekFrom::Start(pos));
        }
        let mut total = 0usize;
        let len = buffers.with_const_ptr(|buffers_ptr| crate::array::js_array_length(buffers_ptr));
        for i in 0..len {
            let value = buffers
                .with_const_ptr(|buffers_ptr| crate::array::js_array_get_f64(buffers_ptr, i));
            let buf = buffer_ptr_from_value(value);
            if buf.is_null() {
                continue;
            }
            let result = crate::buffer::bytes::no_gc(|scope| {
                let Ok(bytes) =
                    crate::buffer::bytes::bytes(crate::value::js_nanbox_pointer(buf as i64), scope)
                else {
                    return Ok(0);
                };
                file.write_all(bytes).map(|()| bytes.len())
            });
            match result {
                Ok(count) => total += count,
                Err(_) => break,
            }
        }
        if let Some(pos) = restore_pos {
            let _ = file.seek(SeekFrom::Start(pos));
        }
        total as f64
    })
}

#[derive(Default, Clone, Copy)]
struct StatFsFields {
    fs_type: u64,
    bsize: u64,
    frsize: u64,
    blocks: u64,
    bfree: u64,
    bavail: u64,
    files: u64,
    ffree: u64,
}

unsafe fn build_statfs_object(fields: StatFsFields, bigint: bool) -> f64 {
    let obj = crate::object::js_object_alloc(0, 8);
    let set = |name: &str, v: f64| {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        crate::object::js_object_set_field_by_name(obj, key, v);
    };
    for (name, value) in [
        ("type", fields.fs_type),
        ("bsize", fields.bsize),
        ("frsize", fields.frsize),
        ("blocks", fields.blocks),
        ("bfree", fields.bfree),
        ("bavail", fields.bavail),
        ("files", fields.files),
        ("ffree", fields.ffree),
    ] {
        if bigint {
            set(name, bigint_u64_value(value));
        } else {
            set(name, value as f64);
        }
    }
    f64::from_bits(crate::value::JSValue::pointer(obj as *const u8).bits())
}

#[cfg(any(
    target_os = "android",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "ios",
    target_os = "linux",
    target_os = "macos",
    target_os = "tvos",
    target_os = "watchos"
))]
unsafe fn statfs_type(c_path: *const libc::c_char) -> u64 {
    let mut stat: libc::statfs = std::mem::zeroed();
    if libc::statfs(c_path, &mut stat) == 0 {
        stat.f_type as u64
    } else {
        0
    }
}

#[cfg(not(any(
    target_os = "android",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "ios",
    target_os = "linux",
    target_os = "macos",
    target_os = "tvos",
    target_os = "watchos"
)))]
unsafe fn statfs_type(_c_path: *const libc::c_char) -> u64 {
    0
}

/// `fs.statfsSync(path)` — stable StatFs subset used by Node/Bun tests.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_statfs_sync(path_value: f64) -> f64 {
    js_fs_statfs_sync_options(path_value, f64::from_bits(crate::value::TAG_UNDEFINED))
}

// node statfsSync: getValidatedPath, options.bigint, the StatFs record.
crate::realm_decl! { "node:fs.statfsSync", effects = { path(arg(0)); reads(field(arg(1), bigint)); stores(fresh); returns(fresh(Object.prototype, fields = {type: prim(num | bigint), bsize: prim(num | bigint), frsize: prim(num | bigint), blocks: prim(num | bigint), bfree: prim(num | bigint), bavail: prim(num | bigint), files: prim(num | bigint), ffree: prim(num | bigint)})) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_statfs_sync_options(path_value: f64, options_value: f64) -> f64 {
    // #2921 — Node validates `path` and surfaces filesystem errors instead of
    // returning a zero-filled StatFs object. A non path-like argument throws
    // `TypeError [ERR_INVALID_ARG_TYPE]`; a missing/unreadable path throws the
    // OS error (`ENOENT`, …) with syscall `statfs`.
    crate::fs::validate::validate_path("path", path_value);
    let bigint = unsafe { options_bool_field(options_value, b"bigint") };
    unsafe {
        let path = match decode_path_value(path_value) {
            Some(s) => s,
            None => {
                // The type was accepted by `validate_path` but could not be
                // decoded — treat as a missing target rather than fake stats.
                let err = std::io::Error::from(std::io::ErrorKind::NotFound);
                crate::exception::throw_core(fs_error(&err, "statfs", ""))
            }
        };
        #[cfg(unix)]
        {
            let c_path = match std::ffi::CString::new(
                crate::agent_state::os_path(path.as_path())
                    .as_os_str()
                    .as_encoded_bytes(),
            ) {
                Ok(s) => s,
                Err(_) => {
                    let err = std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "path contained an interior null byte",
                    );
                    crate::exception::throw_core(fs_error(&err, "statfs", &path))
                }
            };
            let mut stat: libc::statvfs = std::mem::zeroed();
            if libc::statvfs(c_path.as_ptr(), &mut stat) == 0 {
                return build_statfs_object(
                    StatFsFields {
                        fs_type: statfs_type(c_path.as_ptr()),
                        bsize: stat.f_bsize as u64,
                        frsize: stat.f_frsize as u64,
                        blocks: stat.f_blocks as u64,
                        bfree: stat.f_bfree as u64,
                        bavail: stat.f_bavail as u64,
                        files: stat.f_files as u64,
                        ffree: stat.f_ffree as u64,
                    },
                    bigint,
                );
            }
            // statvfs failed — surface the OS error (ENOENT, EACCES, …) the way
            // Node does instead of swallowing it into default stats.
            let err = std::io::Error::last_os_error();
            crate::exception::throw_core(fs_error(&err, "statfs", &path))
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            build_statfs_object(StatFsFields::default(), bigint)
        }
    }
}

pub(crate) fn alloc_dir_state(entries: Vec<f64>) -> usize {
    crate::fs::install_handle_roots();
    let id = NEXT_DIR_ID.with(|n| {
        let mut n = n.borrow_mut();
        let id = *n;
        *n += 1;
        id
    });
    DIR_REGISTRY.with(|r| {
        r.borrow_mut().insert(
            id,
            DirState {
                entries,
                index: 0,
                closed: false,
                operation_pending: false,
            },
        );
    });
    id
}

pub(crate) fn scan_fs_dir_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    DIR_REGISTRY.with(|r| {
        for state in r.borrow_mut().values_mut() {
            for entry in &mut state.entries {
                visitor.visit_nanbox_f64_slot(entry);
            }
        }
    });
}

pub(crate) fn dir_id_of(closure: *const ClosureHeader) -> usize {
    crate::closure::js_closure_get_capture_ptr(closure, 0) as usize
}

fn dir_closed_error_value() -> crate::error::CoreError {
    let message = "Directory handle was closed";
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(msg, "ERR_DIR_CLOSED");
    crate::error::CoreError::error(msg)
}

fn dir_concurrent_operation_error_value() -> crate::error::CoreError {
    let message =
        "Cannot do synchronous work on directory handle with concurrent asynchronous operations";
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(msg, "ERR_DIR_CONCURRENT_OPERATION");
    crate::error::CoreError::error(msg)
}

pub(crate) fn dir_mark_closed(id: usize) {
    DIR_REGISTRY.with(|r| {
        if let Some(state) = r.borrow_mut().get_mut(&id) {
            state.closed = true;
            state.operation_pending = false;
            state.entries.clear();
        }
    });
}

pub(crate) fn dir_close_result(id: usize) -> Result<(), crate::error::CoreError> {
    DIR_REGISTRY.with(|r| {
        let mut reg = r.borrow_mut();
        let Some(state) = reg.get_mut(&id) else {
            return Err(dir_closed_error_value());
        };
        if state.closed {
            return Err(dir_closed_error_value());
        }
        state.closed = true;
        state.entries.clear();
        Ok(())
    })
}

fn dir_close_sync_result(id: usize) -> Result<(), crate::error::CoreError> {
    DIR_REGISTRY.with(|r| {
        let mut reg = r.borrow_mut();
        let Some(state) = reg.get_mut(&id) else {
            return Err(dir_closed_error_value());
        };
        if state.closed {
            return Err(dir_closed_error_value());
        }
        if state.operation_pending {
            return Err(dir_concurrent_operation_error_value());
        }
        state.closed = true;
        state.entries.clear();
        Ok(())
    })
}

pub(crate) fn dir_read_next_result(id: usize) -> Result<Option<f64>, crate::error::CoreError> {
    DIR_REGISTRY.with(|r| {
        let mut reg = r.borrow_mut();
        let Some(state) = reg.get_mut(&id) else {
            return Err(dir_closed_error_value());
        };
        if state.closed {
            return Err(dir_closed_error_value());
        }
        if state.index >= state.entries.len() {
            return Ok(None);
        }
        let value = state.entries[state.index];
        state.index += 1;
        Ok(Some(value))
    })
}

fn dir_read_next_sync_result(id: usize) -> Result<Option<f64>, crate::error::CoreError> {
    DIR_REGISTRY.with(|r| {
        let mut reg = r.borrow_mut();
        let Some(state) = reg.get_mut(&id) else {
            return Err(dir_closed_error_value());
        };
        if state.closed {
            return Err(dir_closed_error_value());
        }
        if state.operation_pending {
            return Err(dir_concurrent_operation_error_value());
        }
        if state.index >= state.entries.len() {
            return Ok(None);
        }
        let value = state.entries[state.index];
        state.index += 1;
        Ok(Some(value))
    })
}

pub(crate) fn dir_read_next(id: usize) -> f64 {
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    match dir_read_next_sync_result(id) {
        Ok(Some(value)) => value,
        Ok(None) => f64::from_bits(TAG_NULL),
        Err(err) => crate::exception::throw_core(err),
    }
}

pub(crate) fn make_dir_method(id: usize, func: *const crate::closure::JsFunctionInfo) -> f64 {
    let closure = crate::closure::js_closure_alloc(func, 1);
    crate::closure::closure_set_capture_word(closure, 0, id as i64);
    f64::from_bits(crate::value::JSValue::pointer(closure as *const u8).bits())
}

pub(crate) extern "C" fn dir_read_sync_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    dir_read_next(dir_id_of(closure))
}

pub(crate) extern "C" fn dir_close_sync_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = dir_id_of(closure);
    match dir_close_sync_result(id) {
        Ok(()) => f64::from_bits(crate::value::TAG_UNDEFINED),
        Err(err) => crate::exception::throw_core(err),
    }
}

fn dir_begin_async_operation(id: usize) -> Result<(), crate::error::CoreError> {
    DIR_REGISTRY.with(|r| {
        let mut reg = r.borrow_mut();
        let Some(state) = reg.get_mut(&id) else {
            return Err(dir_closed_error_value());
        };
        if state.closed {
            return Err(dir_closed_error_value());
        }
        state.operation_pending = true;
        Ok(())
    })
}

fn dir_clear_operation_pending(id: usize) {
    DIR_REGISTRY.with(|r| {
        if let Some(state) = r.borrow_mut().get_mut(&id) {
            state.operation_pending = false;
        }
    });
}

extern "C" fn dir_finish_read_promise_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = dir_id_of(closure);
    let promise = crate::closure::closure_capture_ref(closure, 1) as *mut crate::promise::Promise;
    let value = crate::closure::js_closure_get_capture_f64(closure, 2);
    let is_error = crate::closure::js_closure_get_capture_f64(closure, 3) != 0.0;
    dir_clear_operation_pending(id);
    if is_error {
        crate::promise::js_promise_reject(promise, value);
    } else {
        crate::promise::js_promise_resolve(promise, value);
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn dir_pending_read_promise(
    id: usize,
    result: Result<Option<f64>, crate::error::CoreError>,
) -> f64 {
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    let promise = crate::promise::js_promise_new();
    let (value, is_error) = match result {
        Ok(Some(value)) => (value, false),
        Ok(None) => (f64::from_bits(TAG_NULL), false),
        Err(err) => (err.value(), true),
    };
    let closure = crate::closure::js_closure_alloc(
        crate::fn_info!(dir_finish_read_promise_impl, 0; with_declared(0)),
        4,
    );
    crate::closure::closure_set_capture_word(closure, 0, id as i64);
    crate::closure::closure_set_capture_ref(closure, 1, promise as i64);
    crate::closure::js_closure_set_capture_f64(closure, 2, value);
    crate::closure::js_closure_set_capture_f64(closure, 3, if is_error { 1.0 } else { 0.0 });
    crate::builtins::js_queue_microtask(closure as i64);
    f64::from_bits(crate::value::JSValue::pointer(promise as *const u8).bits())
}

extern "C" fn dir_finish_read_callback_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    let id = dir_id_of(closure);
    let callback = crate::closure::closure_capture_ref(closure, 1) as *const ClosureHeader;
    let value = crate::closure::js_closure_get_capture_f64(closure, 2);
    let kind = crate::closure::js_closure_get_capture_f64(closure, 3) as i32;
    match kind {
        0 => {
            crate::closure::js_closure_call2(
                callback,
                crate::closure::plain_call_receiver(),
                f64::from_bits(TAG_NULL),
                value,
            );
        }
        1 => {
            crate::closure::js_closure_call2(
                callback,
                crate::closure::plain_call_receiver(),
                f64::from_bits(TAG_NULL),
                f64::from_bits(TAG_NULL),
            );
        }
        _ => {
            crate::closure::js_closure_call2(
                callback,
                crate::closure::plain_call_receiver(),
                value,
                f64::from_bits(TAG_NULL),
            );
        }
    }
    dir_clear_operation_pending(id);
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn dir_schedule_read_callback(
    id: usize,
    callback: *const ClosureHeader,
    result: Result<Option<f64>, crate::error::CoreError>,
) {
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    let (value, kind) = match result {
        Ok(Some(value)) => (value, 0.0),
        Ok(None) => (f64::from_bits(TAG_NULL), 1.0),
        Err(err) => (err.value(), 2.0),
    };
    let closure = crate::closure::js_closure_alloc(
        crate::fn_info!(dir_finish_read_callback_impl, 0; with_declared(0)),
        4,
    );
    crate::closure::closure_set_capture_word(closure, 0, id as i64);
    crate::closure::closure_set_capture_ref(closure, 1, callback as i64);
    crate::closure::js_closure_set_capture_f64(closure, 2, value);
    crate::closure::js_closure_set_capture_f64(closure, 3, kind);
    crate::builtins::js_queue_microtask(closure as i64);
}

pub(crate) extern "C" fn dir_read_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    callback: f64,
) -> f64 {
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    let id = dir_id_of(closure);
    let begin = dir_begin_async_operation(id);
    let pending = begin.is_ok();
    let entry = match begin {
        Ok(()) => dir_read_next_result(id),
        Err(err) => Err(err),
    };
    let cb = extract_closure_ptr(callback);
    if !cb.is_null() {
        if pending {
            dir_schedule_read_callback(id, cb, entry);
        } else {
            match entry {
                Ok(Some(value)) => {
                    crate::closure::js_closure_call2(
                        cb,
                        crate::closure::plain_call_receiver(),
                        f64::from_bits(TAG_NULL),
                        value,
                    );
                }
                Ok(None) => {
                    crate::closure::js_closure_call2(
                        cb,
                        crate::closure::plain_call_receiver(),
                        f64::from_bits(TAG_NULL),
                        f64::from_bits(TAG_NULL),
                    );
                }
                Err(err) => {
                    crate::closure::js_closure_call2(
                        cb,
                        crate::closure::plain_call_receiver(),
                        err.value(),
                        f64::from_bits(TAG_NULL),
                    );
                }
            }
        }
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    if pending {
        return dir_pending_read_promise(id, entry);
    }
    match entry {
        Ok(Some(value)) => promise_value_fs(value),
        Ok(None) => promise_value_fs(f64::from_bits(TAG_NULL)),
        Err(err) => promise_rejected_fs(err.value()),
    }
}

pub(crate) extern "C" fn dir_close_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    callback: f64,
) -> f64 {
    const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
    let closed = dir_close_result(dir_id_of(closure));
    let cb = extract_closure_ptr(callback);
    if !cb.is_null() {
        let err = match closed {
            Ok(()) => f64::from_bits(TAG_NULL),
            Err(err) => err.value(),
        };
        crate::closure::js_closure_call1(cb, crate::closure::plain_call_receiver(), err);
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    match closed {
        Ok(()) => promise_undefined_fs(),
        Err(err) => promise_rejected_fs(err.value()),
    }
}

fn dir_iterator_method(
    id: usize,
    self_value: f64,
    func: *const crate::closure::JsFunctionInfo,
) -> f64 {
    let closure = crate::closure::js_closure_alloc(func, 2);
    crate::closure::closure_set_capture_word(closure, 0, id as i64);
    crate::closure::js_closure_set_capture_f64(closure, 1, self_value);
    f64::from_bits(crate::value::JSValue::pointer(closure as *const u8).bits())
}

fn dir_iterator_id_of(closure: *const ClosureHeader) -> usize {
    crate::closure::js_closure_get_capture_ptr(closure, 0) as usize
}

fn dir_iterator_self_value(closure: *const ClosureHeader) -> f64 {
    crate::closure::js_closure_get_capture_f64(closure, 1)
}

fn dir_iterator_result(value: f64, done: bool) -> f64 {
    unsafe {
        crate::iter_result::make_iter_result(
            crate::value::JSValue::from_bits(value.to_bits()),
            done,
        )
    }
}

extern "C" fn dir_iterator_next_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    match dir_read_next_result(dir_iterator_id_of(closure)) {
        Ok(Some(value)) => promise_value_fs(dir_iterator_result(value, false)),
        Ok(None) => {
            dir_mark_closed(dir_iterator_id_of(closure));
            promise_value_fs(dir_iterator_result(
                f64::from_bits(crate::value::TAG_UNDEFINED),
                true,
            ))
        }
        Err(err) => promise_rejected_fs(err.value()),
    }
}

extern "C" fn dir_iterator_return_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    dir_mark_closed(dir_iterator_id_of(closure));
    promise_value_fs(dir_iterator_result(
        f64::from_bits(crate::value::TAG_UNDEFINED),
        true,
    ))
}

extern "C" fn dir_iterator_self_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    dir_iterator_self_value(closure)
}

extern "C" fn dir_entries_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    unsafe { build_dir_iterator_object(dir_id_of(closure)) }
}

extern "C" fn dir_dispose_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    dir_mark_closed(dir_id_of(closure));
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

extern "C" fn dir_async_dispose_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    dir_mark_closed(dir_id_of(closure));
    promise_undefined_fs()
}

extern "C" fn dir_path_getter_impl(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    crate::closure::js_closure_get_capture_f64(closure, 0)
}

unsafe fn install_dir_symbol(target: f64, short_name: &str, method: f64) {
    let symbol = crate::symbol::well_known_symbol(short_name);
    if symbol.is_null() {
        return;
    }
    let symbol_value = f64::from_bits(crate::value::JSValue::pointer(symbol as *const u8).bits());
    crate::symbol::js_object_set_symbol_property(target, symbol_value, method);
}

unsafe fn build_dir_iterator_object(id: usize) -> f64 {
    let obj = crate::object::js_object_alloc(0, 2);
    let self_value = f64::from_bits(crate::value::JSValue::pointer(obj as *const u8).bits());
    let set = |name: &str, v: f64| {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        crate::object::js_object_set_field_by_name(obj, key, v);
    };
    set(
        "next",
        dir_iterator_method(
            id,
            self_value,
            crate::fn_info!(dir_iterator_next_impl, 0; with_declared(0)),
        ),
    );
    set(
        "return",
        dir_iterator_method(
            id,
            self_value,
            crate::fn_info!(dir_iterator_return_impl, 0; with_declared(0)),
        ),
    );
    install_dir_symbol(
        self_value,
        "asyncIterator",
        dir_iterator_method(
            id,
            self_value,
            crate::fn_info!(dir_iterator_self_impl, 0; with_declared(0)),
        ),
    );
    self_value
}

unsafe fn install_dir_proto_method(
    proto: *mut crate::object::ObjectHeader,
    name: &str,
    value: f64,
) {
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    crate::object::js_object_set_field_by_name(proto, key, value);
    crate::object::set_property_attrs(
        proto as usize,
        name.to_string(),
        crate::object::PropertyAttrs::new(true, false, true),
    );
}

unsafe fn install_dir_proto_path(proto: *mut crate::object::ObjectHeader, path: &str) {
    let path_ptr = js_string_from_bytes(path.as_ptr(), path.len() as u32);
    let path_value = crate::value::js_nanbox_string(path_ptr as i64);
    let getter = crate::closure::js_closure_alloc(
        crate::fn_info!(dir_path_getter_impl, 0; with_declared(0)),
        1,
    );
    crate::closure::js_closure_set_capture_f64(getter, 0, path_value);
    let getter_value = crate::value::js_nanbox_pointer(getter as i64);

    let key = crate::string::js_string_from_bytes(b"path".as_ptr(), b"path".len() as u32);
    crate::object::js_object_set_field_by_name(proto, key, getter_value);
    crate::object::set_accessor_descriptor(
        proto as usize,
        "path".to_string(),
        crate::object::AccessorDescriptor {
            get: getter_value.to_bits(),
            set: 0,
        },
    );
    crate::object::set_property_attrs(
        proto as usize,
        "path".to_string(),
        crate::object::PropertyAttrs::new(true, false, true),
    );
}

pub(crate) unsafe fn build_dir_object(id: usize, path: &str) -> f64 {
    let obj = crate::object::js_object_alloc(CLASS_ID_FS_DIR, 0);
    let self_value = f64::from_bits(crate::value::JSValue::pointer(obj as *const u8).bits());
    let proto = crate::object::js_object_alloc(0, 7);
    let proto_value = f64::from_bits(crate::value::JSValue::pointer(proto as *const u8).bits());
    crate::object::prototype_chain::object_set_static_prototype(
        obj as usize,
        proto_value.to_bits(),
    );

    install_dir_proto_method(
        proto,
        "constructor",
        crate::object::bound_native_callable_export_value("fs", "Dir"),
    );
    install_dir_proto_path(proto, path);
    install_dir_proto_method(
        proto,
        "readSync",
        make_dir_method(id, crate::fn_info!(dir_read_sync_impl, 0; with_declared(0))),
    );
    install_dir_proto_method(
        proto,
        "closeSync",
        make_dir_method(
            id,
            crate::fn_info!(dir_close_sync_impl, 0; with_declared(0)),
        ),
    );
    install_dir_proto_method(
        proto,
        "read",
        make_dir_method(id, crate::fn_info!(dir_read_impl, 1; with_declared(1))),
    );
    install_dir_proto_method(
        proto,
        "close",
        make_dir_method(id, crate::fn_info!(dir_close_impl, 1; with_declared(1))),
    );

    let entries = make_dir_method(id, crate::fn_info!(dir_entries_impl, 0; with_declared(0)));
    install_dir_proto_method(proto, "entries", entries);
    install_dir_symbol(proto_value, "asyncIterator", entries);
    install_dir_symbol(
        proto_value,
        "dispose",
        make_dir_method(id, crate::fn_info!(dir_dispose_impl, 0; with_declared(0))),
    );
    install_dir_symbol(
        proto_value,
        "asyncDispose",
        make_dir_method(
            id,
            crate::fn_info!(dir_async_dispose_impl, 0; with_declared(0)),
        ),
    );
    self_value
}
