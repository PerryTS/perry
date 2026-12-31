//! Shared Node-compatible I/O error values and libuv descriptions.
use crate::string::js_string_from_bytes;

pub(crate) fn io_error_code(err: &std::io::Error) -> &'static str {
    // #10539 review: on Windows `raw_os_error` is a Win32 code, not an errno,
    // so it goes through libuv's own translation table.
    #[cfg(windows)]
    if let Some((_, code)) = err
        .raw_os_error()
        .and_then(crate::util_syserr::win32_error_to_uv)
    {
        return code;
    }
    // An OS error is named by libuv's errno map, the table `util.getSystemErrorMap()`
    // serves, so every errno gets the code node reports. An errno outside that map is
    // node's `uvUnmappedError`: "UNKNOWN".
    #[cfg(unix)]
    if let Some(raw) = err.raw_os_error() {
        return crate::util_syserr::system_error_name_for_errno(raw).unwrap_or("UNKNOWN");
    }
    // An error built from an `ErrorKind` alone (no OS errno) is named by its kind.
    use std::io::ErrorKind;
    match err.kind() {
        ErrorKind::NotFound => "ENOENT",
        ErrorKind::PermissionDenied => "EACCES",
        ErrorKind::AlreadyExists => "EEXIST",
        ErrorKind::NotADirectory => "ENOTDIR",
        ErrorKind::InvalidInput => "EINVAL",
        ErrorKind::InvalidData => "EINVAL",
        ErrorKind::Interrupted => "EINTR",
        ErrorKind::WriteZero => "ENOSPC",
        ErrorKind::TimedOut => "ETIMEDOUT",
        ErrorKind::WouldBlock => "EAGAIN",
        ErrorKind::UnexpectedEof => "EOF",
        _ => "EIO",
    }
}

pub(crate) fn io_error_errno(err: &std::io::Error) -> i32 {
    #[cfg(unix)]
    if let Some(raw) = err.raw_os_error() {
        return -raw;
    }
    // Windows has no errno to negate: libuv gives each code a fixed negative
    // number there (`ENOENT` is -4058, not -2), and that is what node reports.
    #[cfg(windows)]
    {
        const UV_WINDOWS_EIO: i32 = -4070;
        crate::util_syserr::uv_windows_errno(io_error_code(err)).unwrap_or(UV_WINDOWS_EIO)
    }
    // No OS errno: the number libuv gives the code the kind was named with.
    #[cfg(unix)]
    return crate::util_syserr::system_error_code_for_name(io_error_code(err))
        .map_or(-libc::EIO, |code| code as i32);
    #[cfg(not(any(unix, windows)))]
    match io_error_code(err) {
        "ENOENT" => -2,
        "EACCES" => -13,
        "EEXIST" => -17,
        "ENOTDIR" => -20,
        "ENOTEMPTY" => -39,
        "EISDIR" => -21,
        "EPERM" => -1,
        "EINVAL" => -22,
        "EINTR" => -4,
        "ENOSPC" => -28,
        "ETIMEDOUT" => -110,
        "EAGAIN" => -11,
        _ => -5,
    }
}

/// Attach Node's fs diagnostic fields to `err_ptr` as **own properties of the
/// error object**.
///
/// They are not entries in a side table keyed by the message string:
///
/// * **Right error.** `new Error(e.message)` must not inherit the fs error's `.code`,
///   `.syscall`, `.errno` and `.path`; node gives `undefined`.
/// * **Visible to reflection.** In node `Object.keys(e)` is `code,errno,path,syscall`, and
///   `JSON.stringify(e)` and `{...e}` carry them; a getter backed by a side table is
///   absent from all of it.
///
/// They are ordinary own data properties, the same ones a user assignment adds,
/// but the error's property object is born with all of them at once. An error
/// that has own properties already keeps them and takes these one at a time.
///
/// # Safety
/// `err_ptr` is a live error.
pub(crate) unsafe fn attach_fs_error_props(
    err_ptr: *mut crate::error::ErrorHeader,
    code: &str,
    errno: i32,
    syscall: &str,
    path: Option<&str>,
    dest: Option<&str>,
) {
    let _birth = crate::gc::GcSuppressScope::new();
    let string = |s: &str| {
        crate::value::js_nanbox_string(js_string_from_bytes(s.as_ptr(), s.len() as u32) as i64)
    };
    // Insertion order is observable — `Object.keys`, `for…in`, `{...err}` and
    // `JSON.stringify` all report it — so the keys stand in the order node's
    // `uvException` adds them: errno, code, syscall, path, dest.
    // `errno` is numeric in node (-2 for ENOENT), not a string.
    let mut entries = [
        ("errno", errno as f64),
        ("code", string(code)),
        ("syscall", string(syscall)),
        ("", 0.0),
        ("", 0.0),
    ];
    let mut count = 3;
    for (key, value) in [("path", path), ("dest", dest)] {
        if let Some(value) = value {
            entries[count] = (key, string(value));
            count += 1;
        }
    }
    let entries = &entries[..count];
    if !crate::object::cell_expando_birth(err_ptr as usize, entries) {
        for &(key, value) in entries {
            crate::node_submodules::set_error_user_prop(err_ptr as usize, key, value);
        }
    }
}

/// The description Node puts in an fs error message: libuv's fixed lowercase
/// phrasing for the errno ("no such file or directory"), not Rust's `Display`,
/// which reads "No such file or directory (os error 2)" (#10451). An error
/// synthesized without an OS errno keeps its own text.
pub(crate) fn fs_error_description(err: &std::io::Error) -> String {
    if err.raw_os_error().is_some() {
        let code = io_error_errno(err) as i64;
        if let Some(message) = crate::util_syserr::system_error_message_for_code(code) {
            return message.to_string();
        }
        // node's `uvUnmappedError` message for an errno libuv does not map.
        #[cfg(unix)]
        return "unknown error".to_string();
    }
    err.to_string()
}

pub(crate) unsafe fn build_fs_error_value(
    err: &std::io::Error,
    syscall: &'static str,
    path: &str,
) -> f64 {
    fs_error(err, syscall, path).value()
}

/// The spelling of `path` in an fs error. On Windows Node hands the system the
/// resolved path and names that one; `mkdtemp` and the text of a relative link
/// are no such paths.
fn named_path<'a>(path: &'a str, syscall: &str) -> std::borrow::Cow<'a, str> {
    #[cfg(windows)]
    if !path.is_empty()
        && syscall != "mkdtemp"
        && !path.starts_with(crate::embedded::VIRTUAL_PREFIX)
    {
        if syscall == "symlink" && !std::path::Path::new(path).is_absolute() {
            return path.replace('/', "\\").into();
        }
        return crate::path::resolve_win32_str(path).into();
    }
    let _ = syscall;
    path.into()
}

/// A Node-shaped fs error (`code`, `errno`, `syscall`, `path`), typed: the
/// form a throw site takes ([`crate::exception::throw_core`]).
pub(crate) unsafe fn fs_error(
    err: &std::io::Error,
    syscall: &'static str,
    path: &str,
) -> crate::error::CoreError {
    let code = io_error_code(err);
    let errno = io_error_errno(err);
    let desc = fs_error_description(err);
    let path = &*named_path(path, syscall);
    let msg = format!("{}: {}, {} '{}'", code, desc, syscall, path);
    let msg_ptr = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    let error = crate::error::CoreError::error(msg_ptr);
    attach_fs_error_props(
        error.header_addr() as *mut _,
        code,
        errno,
        syscall,
        Some(path),
        None,
    );
    error
}

/// Build a Node-shaped fs error carrying both `path` and `dest`, for the
/// two-path mutators (rename/copyFile/link/symlink). Node's message reads
/// `CODE: <desc>, <syscall> '<path>' -> '<dest>'` and exposes `.path`/`.dest`.
pub(crate) unsafe fn build_fs_error_value_with_dest(
    err: &std::io::Error,
    syscall: &'static str,
    path: &str,
    dest: &str,
) -> f64 {
    fs_error_with_dest(err, syscall, path, dest).value()
}

pub(crate) unsafe fn fs_error_with_dest(
    err: &std::io::Error,
    syscall: &'static str,
    path: &str,
    dest: &str,
) -> crate::error::CoreError {
    let code = io_error_code(err);
    let errno = io_error_errno(err);
    let desc = fs_error_description(err);
    let (path, dest) = (&*named_path(path, syscall), &*named_path(dest, ""));
    let msg = format!("{}: {}, {} '{}' -> '{}'", code, desc, syscall, path, dest);
    let msg_ptr = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    let error = crate::error::CoreError::error(msg_ptr);
    attach_fs_error_props(
        error.header_addr() as *mut _,
        code,
        errno,
        syscall,
        Some(path),
        Some(dest),
    );
    error
}

pub(crate) unsafe fn build_fs_error_value_no_path(
    err: &std::io::Error,
    syscall: &'static str,
) -> f64 {
    fs_error_no_path(err, syscall).value()
}

/// [`fs_error`] without a `path` (fd-based syscalls).
pub(crate) unsafe fn fs_error_no_path(
    err: &std::io::Error,
    syscall: &'static str,
) -> crate::error::CoreError {
    let code = io_error_code(err);
    let errno = io_error_errno(err);
    let desc = fs_error_description(err);
    let msg = format!("{}: {}, {}", code, desc, syscall);
    let msg_ptr = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    let error = crate::error::CoreError::error(msg_ptr);
    attach_fs_error_props(
        error.header_addr() as *mut _,
        code,
        errno,
        syscall,
        None,
        None,
    );
    error
}
