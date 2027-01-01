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

/// The bits of `fs.constants` that `OpenOptions` models.
#[cfg(not(unix))]
pub(crate) mod open_bits {
    pub(crate) const O_APPEND: i32 = 0x8;
    #[cfg(windows)]
    pub(crate) const O_CREAT: i32 = 0x100;
    #[cfg(windows)]
    pub(crate) const O_TRUNC: i32 = 0x200;
    #[cfg(windows)]
    pub(crate) const O_EXCL: i32 = 0x400;
    #[cfg(not(windows))]
    pub(crate) const O_CREAT: i32 = 0x200;
    #[cfg(not(windows))]
    pub(crate) const O_TRUNC: i32 = 0x400;
    #[cfg(not(windows))]
    pub(crate) const O_EXCL: i32 = 0x800;
}

#[cfg(not(unix))]
fn apply_numeric_open_flags(opts: &mut fs::OpenOptions, flags: i32) -> bool {
    use open_bits::*;
    let append_mode = flags & O_APPEND != 0;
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
    if flags & O_CREAT != 0 && flags & O_EXCL != 0 {
        opts.create_new(true);
    } else if flags & O_CREAT != 0 {
        opts.create(true);
    }
    if flags & O_TRUNC != 0 {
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
    open_unchecked_flags(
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
    let flags = crate::value::JSValue::from_bits(flags_value.to_bits());
    if !flags.is_undefined() && !flags.is_null() {
        super::require_open_flag(flags_value);
    }
    open_unchecked_flags(path_value, flags_value, mode_value)
}

/// The open of [`fs_open_sync_mode_result`] and of the streams, which report a
/// failure as an event: a flag `open` does not know reads.
unsafe fn open_unchecked_flags(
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
    match fs::open_with(&mut opts, path_str.as_path()) {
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
const WRITE_INTENT_FLAGS: i32 =
    0x3 | open_bits::O_APPEND | open_bits::O_CREAT | open_bits::O_TRUNC | open_bits::O_EXCL;

/// Whether an open with these flags can be served by the embedded registry.
fn opens_read_only(flags_value: f64) -> bool {
    if flags_value.is_finite() {
        return flags_value as i32 & WRITE_INTENT_FLAGS == 0;
    }
    matches!(flag_string(flags_value).as_str(), "r" | "rs" | "sr")
}

/// Register an opened file under a fresh synthetic fd.
pub(super) fn register_opened_file(
    file: impl Into<FdEntry>,
    path_str: &str,
    append_mode: bool,
) -> i32 {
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
    let file = fs::open_with(&mut opts, path_str)?;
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
// (`js_fs_read_sync_options`, whose fields are [[Get]]): the length is
// ToInt32, and an offset of the options is subtracted from `byteLength`, so
// their `valueOf` runs; the fd is a number (`validate_fd_open`). The bytes go into the buffer's backing
// store (`bytes_mut`); a value that is no byte view gets nothing. The result
// is the byte count.
crate::realm_decl! { "node:fs.readSync", effects = { reads(field(arg(2), offset)); reads(field(arg(2), length)); reads(field(arg(2), position)); coerce(arg(3), ToPrimitive); coerce(field(arg(2), offset), ToPrimitive); coerce(field(arg(2), length), ToPrimitive); stores_bytes(arg(1)); returns(prim(num)) } }
/// `fs.readSync(fd, buffer, offset, length, position)` — Buffer subset.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_read_sync(
    fd_value: f64,
    buffer_value: f64,
    offset_value: f64,
    length_value: f64,
    position_value: f64,
) -> f64 {
    validate_read_buffer(buffer_value);
    let scope = crate::gc::RuntimeHandleScope::new();
    let fd = scope.root_nanbox_f64(fd_value);
    let data = scope.root_nanbox_f64(buffer_value);
    let args = if is_options(offset_value) {
        validate_nullable_options(offset_value);
        IoArgs::from_options(&scope, &data, offset_value)
    } else {
        IoArgs::given(&scope, [offset_value, length_value, position_value])
    };
    args.refuse_null_offset();
    let Some(range) = args.read_range(&data) else {
        return 0.0;
    };
    let fd = fd.get_nanbox_f64();
    crate::fs::validate::validate_fd_open(fd, "read");
    match read_sync_result(fd as i32, data.get_nanbox_f64(), &range) {
        Ok(bytes) => bytes,
        Err(err) => unsafe { crate::exception::throw_core(fs_error_no_path(&err, "read")) },
    }
}

/// The `readSync` core, with the syscall error preserved so the throwing
/// (`fs.readSync`) and reporting (`fs.read(…, cb)`) surfaces can each render it
/// the way Node does.
pub(crate) fn read_sync_result(
    fd: i32,
    buffer_value: f64,
    range: &IoRange,
) -> Result<f64, std::io::Error> {
    let &IoRange {
        offset,
        length,
        position,
    } = range;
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
                file.seek(SeekFrom::Start(pos))?;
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
    let null = f64::from_bits(crate::value::TAG_NULL);
    // `readSync(fd, buffer, undefined)` has no options, as `null` says.
    let absent = crate::value::JSValue::from_bits(options_value.to_bits()).is_undefined();
    let options = if absent { null } else { options_value };
    validate_read_buffer(buffer_value);
    validate_nullable_options(options);
    js_fs_read_sync(fd_value, buffer_value, options, ABSENT, ABSENT)
}

// Every arity's arm (`js_fs_write_buffer_sync`, `js_fs_write_sync_args`,
// `js_fs_write_sync_options_dispatch`, this): the data is a string's or a
// Buffer/TypedArray's bytes, read as they are after the view's `byteLength`
// [[Get]]s (anything else writes no bytes; no ToString); a third argument
// that is an object is the options, whose `offset`, `length` and `position`
// are [[Get]]; numbers and a bigint position are read as they are. The result is the byte count.
crate::realm_decl! { "node:fs.writeSync", effects = { reads(field(arg(2), offset)); reads(field(arg(2), length)); reads(field(arg(2), position)); coerce(field(arg(2), offset), ToPrimitive); stores(fresh); returns(prim(num)) } }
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
    let position = write_position(position_value);
    FD_REGISTRY.with(|r| {
        let mut reg = r.borrow_mut();
        let Some(file) = reg.get_mut(&fd) else {
            return Ok(0.0);
        };
        let written = file.writer_at(position).write(&bytes)?;
        Ok(written as f64)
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

pub(crate) fn write_buffer_sync_result(
    fd: i32,
    buffer_value: f64,
    range: &IoRange,
) -> Result<f64, std::io::Error> {
    let &IoRange {
        offset,
        length,
        position,
    } = range;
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
            let Ok(bytes) =
                crate::buffer::bytes::bytes(crate::value::js_nanbox_pointer(buf as i64), scope)
            else {
                return Ok(0.0);
            };
            let Some(bytes) = bytes.get(offset..).filter(|bytes| !bytes.is_empty()) else {
                return Ok(0.0);
            };
            let bytes = &bytes[..length.min(bytes.len())];
            let written = file.writer_at(position).write(bytes)?;
            Ok(written as f64)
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

/// The arguments of a write from a view, whose third one may be the options.
pub(crate) fn view_write_args<'s>(
    scope: &'s crate::gc::RuntimeHandleScope,
    data: &crate::gc::RuntimeHandle<'_>,
    [offset, length, position]: [f64; 3],
) -> IoArgs<'s> {
    if is_options(offset) {
        IoArgs::from_options(scope, data, offset)
    } else {
        IoArgs::given(scope, [offset, length, position])
    }
}

/// node's `writeSync` on an ArrayBufferView.
fn write_view_sync(fd_value: f64, data: f64, offset: f64, length: f64, position: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let fd = scope.root_nanbox_f64(fd_value);
    let data = scope.root_nanbox_f64(data);
    let range = view_write_args(&scope, &data, [offset, length, position]).write_range(&data);
    let fd = fd.get_nanbox_f64();
    crate::fs::validate::validate_fd_open(fd, "write");
    match write_buffer_sync_result(fd as i32, data.get_nanbox_f64(), &range) {
        Ok(bytes) => bytes,
        Err(err) => unsafe { crate::exception::throw_core(fs_error_no_path(&err, "write")) },
    }
}

pub(crate) fn view_byte_length_get(data: f64) -> f64 {
    const KEY: &[u8] = b"byteLength";
    unsafe { crate::value::js_get_property(data, KEY.as_ptr() as i64, KEY.len() as i64) }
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
    crate::fs::validate::validate_fd_open(fd_value, "read");
    match readv_result(fd_value as i32, buffers_value, position_value) {
        Ok(bytes) => bytes,
        Err(err) => unsafe { crate::exception::throw_core(fs_error_no_path(&err, "read")) },
    }
}

pub(crate) fn is_empty_vector(buffers: f64) -> bool {
    let buffers = array_ptr_from_value(buffers);
    buffers.is_null() || crate::array::js_array_length(buffers) == 0
}

pub(crate) fn readv_result(
    fd: i32,
    buffers_value: f64,
    position_value: f64,
) -> std::io::Result<f64> {
    // libuv refuses a vector of no buffers.
    if is_empty_vector(buffers_value) {
        return Err(einval_os_error());
    }
    let position = write_position(position_value);
    let buffers = array_ptr_from_value(buffers_value);
    if buffers.is_null() {
        return Ok(0.0);
    }
    let handles = crate::gc::RuntimeHandleScope::new();
    let buffers = handles.root_raw_const_ptr(buffers);
    FD_REGISTRY.with(|r| {
        let mut reg = r.borrow_mut();
        let Some(file) = reg.get_mut(&fd) else {
            return Ok(0.0);
        };
        let restore_pos = position.and_then(|_| file.stream_position().ok());
        if let Some(pos) = position {
            file.seek(SeekFrom::Start(pos))?;
        }
        let mut total = 0usize;
        let mut failed = None;
        unsafe {
            let len = buffers.with_const_ptr(crate::array::js_array_length);
            for i in 0..len {
                let value = buffers
                    .with_const_ptr(|buffers_ptr| crate::array::js_array_get_f64(buffers_ptr, i));
                let buf = buffer_ptr_from_value(value);
                if buf.is_null() {
                    continue;
                }
                let (filled, eof, error) = crate::buffer::bytes::no_gc(|scope| {
                    let Ok(bytes) = crate::buffer::bytes::bytes_mut(
                        crate::value::js_nanbox_pointer(buf as i64),
                        scope,
                    ) else {
                        return (0, false, None);
                    };
                    let cap = bytes.len();
                    if cap == 0 {
                        return (0, false, None);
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
                            Err(err) => return (filled, true, Some(err)),
                        }
                    }
                    (filled, eof, None)
                });
                total += filled;
                failed = error;
                if eof {
                    break;
                }
            }
        }
        if let Some(pos) = restore_pos {
            let _ = file.seek(SeekFrom::Start(pos));
        }
        // What was read before the failure counts, as in readv(2).
        failed.filter(|_| total == 0).map_or(Ok(total as f64), Err)
    })
}

// node writevSync: the fd validated, each buffer written, the byte count; it calls no program function.
crate::realm_decl! { "node:fs.writevSync", effects = { coerce(arg(0), ShallowInspect); coerce(arg(2), ShallowInspect); reads(elems(arg(1))); stores(fresh); returns(prim(num)) } }
/// `fs.writevSync(fd, buffers[, position])` — deterministic Buffer[] subset.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_writev_sync(fd_value: f64, buffers_value: f64, position_value: f64) -> f64 {
    validate_buffer_array(buffers_value);
    if is_empty_vector(buffers_value) {
        return 0.0;
    }
    crate::fs::validate::validate_fd_open(fd_value, "write");
    match writev_result(fd_value as i32, buffers_value, position_value) {
        Ok(bytes) => bytes,
        Err(err) => unsafe { crate::exception::throw_core(fs_error_no_path(&err, "write")) },
    }
}

pub(crate) fn writev_result(
    fd: i32,
    buffers_value: f64,
    position_value: f64,
) -> std::io::Result<f64> {
    let position = write_position(position_value);
    let buffers = array_ptr_from_value(buffers_value);
    if buffers.is_null() {
        return Ok(0.0);
    }
    let handles = crate::gc::RuntimeHandleScope::new();
    let buffers = handles.root_raw_const_ptr(buffers);
    FD_REGISTRY.with(|r| {
        let mut reg = r.borrow_mut();
        let Some(file) = reg.get_mut(&fd) else {
            return Ok(0.0);
        };
        let mut out = file.writer_at(position);
        let mut failed = None;
        let len = buffers.with_const_ptr(crate::array::js_array_length);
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
                    return Ok(());
                };
                out.write_all(bytes)
            });
            if let Err(err) = result {
                failed = Some(err);
                break;
            }
        }
        if failed.is_none() && len > 0 && out.written() == 0 {
            // `writev(2)` of nothing still tells whether the file takes writes.
            failed = out.write(&[]).err();
        }
        let total = out.written();
        failed.filter(|_| total == 0).map_or(Ok(total as f64), Err)
    })
}

#[derive(Default, Clone, Copy)]
pub(super) struct StatFsFields {
    fs_type: u64,
    pub(super) bsize: u64,
    pub(super) frsize: u64,
    pub(super) blocks: u64,
    pub(super) bfree: u64,
    pub(super) bavail: u64,
    files: u64,
    ffree: u64,
}

const STATFS_CLASS_ID: u32 = 0xFFFF_0098;
const STATFS_KEYS: &[u8] = b"type\0bsize\0frsize\0blocks\0bfree\0bavail\0files\0ffree\0";

/// An instance of Node's internal class `StatFs`, which `fs` does not export.
unsafe fn build_statfs_object(fields: StatFsFields, bigint: bool) -> f64 {
    static NAME: std::sync::Once = std::sync::Once::new();
    NAME.call_once(|| {
        let name = "StatFs";
        crate::object::js_register_class_name(STATFS_CLASS_ID, name.as_ptr(), name.len() as u32);
    });
    // In the order of `STATFS_KEYS`.
    let values = [
        fields.fs_type,
        fields.bsize,
        fields.frsize,
        fields.blocks,
        fields.bfree,
        fields.bavail,
        fields.files,
        fields.ffree,
    ];
    let obj = crate::object::js_object_alloc_class_with_keys(
        STATFS_CLASS_ID,
        0,
        values.len() as u32,
        STATFS_KEYS.as_ptr(),
        (STATFS_KEYS.len() - 1) as u32,
    );
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(obj as i64));
    for (index, value) in values.into_iter().enumerate() {
        let value = if bigint {
            bigint_u64_value(value)
        } else {
            value as f64
        };
        let record = crate::value::js_nanbox_get_pointer(obj.get_nanbox_f64());
        crate::object::js_object_set_field_f64(record as *mut _, index as u32, value);
    }
    obj.get_nanbox_f64()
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
    target_os = "watchos",
    windows
)))]
unsafe fn statfs_type(_c_path: *const libc::c_char) -> u64 {
    0
}

/// What the volume or the device of `file` tells under `class`.
///
/// # Safety
/// `T` is the `repr(C)` record of `class`, and any bytes are a valid one.
#[cfg(windows)]
unsafe fn volume_information<T: Default>(file: &fs::File, class: i32) -> std::io::Result<T> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{HANDLE, NTSTATUS, RtlNtStatusToDosError};
    use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQueryVolumeInformationFile(
            file: HANDLE,
            io_status: *mut IO_STATUS_BLOCK,
            information: *mut std::ffi::c_void,
            length: u32,
            class: i32,
        ) -> NTSTATUS;
    }
    let mut information = T::default();
    // SAFETY: the handle is open for the whole call, and both out pointers are
    // writable for the lengths that the call is given.
    let status = unsafe {
        let mut io_status: IO_STATUS_BLOCK = std::mem::zeroed();
        NtQueryVolumeInformationFile(
            file.as_raw_handle(),
            &mut io_status,
            (&raw mut information).cast(),
            std::mem::size_of::<T>() as u32,
            class,
        )
    };
    if status < 0 {
        // SAFETY: takes a number and gives a number.
        let code = unsafe { RtlNtStatusToDosError(status) };
        return Err(std::io::Error::from_raw_os_error(code as i32));
    }
    Ok(information)
}

/// Is `file` the null device? It has no metadata.
#[cfg(windows)]
pub(super) fn is_null_device(file: &fs::File) -> bool {
    /// `FILE_FS_DEVICE_INFORMATION`
    #[repr(C)]
    #[derive(Default)]
    struct Device {
        kind: u32,
        characteristics: u32,
    }
    const FILE_FS_DEVICE_INFORMATION_CLASS: i32 = 4;
    // SAFETY: `Device` is the record of its class, integers only.
    unsafe { volume_information::<Device>(file, FILE_FS_DEVICE_INFORMATION_CLASS) }
        .is_ok_and(|device| device.kind == super::stats::FILE_DEVICE_NULL)
}

/// The volume that holds `path`, a file or a directory. Windows has no file
/// system type number and no count of file nodes, so those fields stay 0.
#[cfg(windows)]
pub(super) fn windows_statfs(path: &std::path::Path) -> std::io::Result<StatFsFields> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES,
    };

    /// `FILE_FS_FULL_SIZE_INFORMATION`
    #[repr(C)]
    #[derive(Default)]
    struct FullSize {
        total_units: i64,
        caller_available_units: i64,
        actual_available_units: i64,
        sectors_per_unit: u32,
        bytes_per_sector: u32,
    }
    const FILE_FS_FULL_SIZE_INFORMATION_CLASS: i32 = 7;

    let file = fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    // SAFETY: `FullSize` is the record of its class, integers only.
    let size: FullSize = unsafe { volume_information(&file, FILE_FS_FULL_SIZE_INFORMATION_CLASS) }?;
    let unit = u64::from(size.sectors_per_unit) * u64::from(size.bytes_per_sector);
    Ok(StatFsFields {
        bsize: unit,
        frsize: unit,
        blocks: size.total_units as u64,
        bfree: size.actual_available_units as u64,
        bavail: size.caller_available_units as u64,
        ..StatFsFields::default()
    })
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
    statfs_record(path_value, bigint)
}

/// `path_value` has passed `validate_path`: every throw is the error of the
/// file system, which the callback form hands to its callback.
pub(super) fn statfs_record(path_value: f64, bigint: bool) -> f64 {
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
        #[cfg(windows)]
        match windows_statfs(&crate::agent_state::os_path(path.as_path())) {
            Ok(fields) => build_statfs_object(fields, bigint),
            Err(err) => crate::exception::throw_core(fs_error(&err, "statfs", &path)),
        }
        #[cfg(not(any(unix, windows)))]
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

/// Why a directory refuses an operation. The error object is made after the
/// borrow of `DIR_REGISTRY` ends: its allocation can collect, and the root
/// scanner borrows the registry.
type DirError = fn() -> crate::error::CoreError;

pub(crate) fn dir_close_result(id: usize) -> Result<(), crate::error::CoreError> {
    DIR_REGISTRY
        .with(|r| {
            let mut reg = r.borrow_mut();
            let Some(state) = reg.get_mut(&id) else {
                return Err(dir_closed_error_value as DirError);
            };
            if state.closed {
                return Err(dir_closed_error_value as DirError);
            }
            state.closed = true;
            state.entries.clear();
            Ok(())
        })
        .map_err(|error| error())
}

fn dir_close_sync_result(id: usize) -> Result<(), crate::error::CoreError> {
    DIR_REGISTRY
        .with(|r| {
            let mut reg = r.borrow_mut();
            let Some(state) = reg.get_mut(&id) else {
                return Err(dir_closed_error_value as DirError);
            };
            if state.closed {
                return Err(dir_closed_error_value as DirError);
            }
            if state.operation_pending {
                return Err(dir_concurrent_operation_error_value as DirError);
            }
            state.closed = true;
            state.entries.clear();
            Ok(())
        })
        .map_err(|error| error())
}

pub(crate) fn dir_read_next_result(id: usize) -> Result<Option<f64>, crate::error::CoreError> {
    DIR_REGISTRY
        .with(|r| {
            let mut reg = r.borrow_mut();
            let Some(state) = reg.get_mut(&id) else {
                return Err(dir_closed_error_value as DirError);
            };
            if state.closed {
                return Err(dir_closed_error_value as DirError);
            }
            if state.index >= state.entries.len() {
                return Ok(None);
            }
            let value = state.entries[state.index];
            state.index += 1;
            Ok(Some(value))
        })
        .map_err(|error| error())
}

fn dir_read_next_sync_result(id: usize) -> Result<Option<f64>, crate::error::CoreError> {
    DIR_REGISTRY
        .with(|r| {
            let mut reg = r.borrow_mut();
            let Some(state) = reg.get_mut(&id) else {
                return Err(dir_closed_error_value as DirError);
            };
            if state.closed {
                return Err(dir_closed_error_value as DirError);
            }
            if state.operation_pending {
                return Err(dir_concurrent_operation_error_value as DirError);
            }
            if state.index >= state.entries.len() {
                return Ok(None);
            }
            let value = state.entries[state.index];
            state.index += 1;
            Ok(Some(value))
        })
        .map_err(|error| error())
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
    DIR_REGISTRY
        .with(|r| {
            let mut reg = r.borrow_mut();
            let Some(state) = reg.get_mut(&id) else {
                return Err(dir_closed_error_value as DirError);
            };
            if state.closed {
                return Err(dir_closed_error_value as DirError);
            }
            state.operation_pending = true;
            Ok(())
        })
        .map_err(|error| error())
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
    let (value, is_error) = match result {
        Ok(Some(value)) => (value, false),
        Ok(None) => (f64::from_bits(TAG_NULL), false),
        Err(err) => (err.value(), true),
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let promise = scope.root_raw_mut_ptr(crate::promise::js_promise_new());
    let closure = crate::closure::js_closure_alloc(
        crate::fn_info!(dir_finish_read_promise_impl, 0; with_declared(0)),
        4,
    );
    crate::closure::closure_set_capture_word(closure, 0, id as i64);
    promise.with_const_ptr(|promise: *const crate::promise::Promise| {
        crate::closure::closure_set_capture_ref(closure, 1, promise as i64)
    });
    crate::closure::js_closure_set_capture_f64(closure, 2, value.get_nanbox_f64());
    crate::closure::js_closure_set_capture_f64(closure, 3, if is_error { 1.0 } else { 0.0 });
    crate::builtins::js_queue_microtask(closure as i64);
    promise.with_const_ptr(|promise: *const u8| {
        f64::from_bits(crate::value::JSValue::pointer(promise).bits())
    })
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
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let callback = scope.root_raw_const_ptr(callback);
    let closure = crate::closure::js_closure_alloc(
        crate::fn_info!(dir_finish_read_callback_impl, 0; with_declared(0)),
        4,
    );
    crate::closure::closure_set_capture_word(closure, 0, id as i64);
    callback.with_const_ptr(|callback: *const ClosureHeader| {
        crate::closure::closure_set_capture_ref(closure, 1, callback as i64)
    });
    crate::closure::js_closure_set_capture_f64(closure, 2, value.get_nanbox_f64());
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
