//! `utimes` / `lutimes` / `futimes` (and the shared time-argument coercion +
//! `timespec` conversion), split out of `fs/mod.rs` to keep it under the 2k
//! limit. `use super::*` pulls in the private `validate`, `decode_path_value`,
//! `build_fs_error_value`, and fd-validation helpers.

use super::*;

#[cfg(unix)]
fn seconds_to_timespec(seconds: f64) -> libc::timespec {
    let safe = if seconds.is_finite() {
        seconds
    } else {
        current_unix_timestamp_seconds()
    };
    let seconds_floor = safe.floor();
    let mut secs = seconds_floor as libc::time_t;
    let mut nanos = ((safe - seconds_floor) * 1_000_000_000.0).round() as libc::c_long;
    if nanos >= 1_000_000_000 {
        secs += 1;
        nanos = 0;
    }
    libc::timespec {
        tv_sec: secs,
        tv_nsec: nanos.clamp(0, 999_999_999),
    }
}

#[cfg(windows)]
fn file_times(atime: f64, mtime: f64) -> std::fs::FileTimes {
    use std::time::{Duration, UNIX_EPOCH};
    const TICKS_PER_SECOND: u64 = 10_000_000;
    let time = |seconds: f64| {
        let safe = if seconds.is_finite() {
            seconds
        } else {
            current_unix_timestamp_seconds()
        };
        // Whole ticks of the Windows clock, cut as libuv cuts them.
        let ticks = (safe * TICKS_PER_SECOND as f64) as i64;
        let distance = ticks.unsigned_abs();
        let nanos = (distance % TICKS_PER_SECOND) as u32 * 100;
        let distance = Duration::new(distance / TICKS_PER_SECOND, nanos);
        let time = match ticks < 0 {
            true => UNIX_EPOCH.checked_sub(distance),
            false => UNIX_EPOCH.checked_add(distance),
        };
        time.unwrap_or(UNIX_EPOCH)
    };
    std::fs::FileTimes::new()
        .set_accessed(time(atime))
        .set_modified(time(mtime))
}

fn current_unix_timestamp_seconds() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs_f64())
        .unwrap_or(0.0)
}

fn invalid_time_arg(arg_name: &str, value: f64) -> ! {
    let message = format!(
        "The \"{}\" argument must be an instance of Date or an Time in seconds. Received {}",
        arg_name,
        validate::describe_received(value)
    );
    validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

pub(crate) fn to_unix_timestamp_or_throw(time_value: f64, arg_name: &str) -> f64 {
    let js_value = crate::value::JSValue::from_bits(time_value.to_bits());
    if js_value.is_any_string() {
        let number = crate::builtins::js_number_coerce(time_value);
        if number.is_nan() {
            invalid_time_arg(arg_name, time_value);
        }
        return number;
    }
    if js_value.is_number() {
        let number = js_value.as_number();
        if !number.is_finite() {
            invalid_time_arg(arg_name, time_value);
        }
        return if number < 0.0 {
            current_unix_timestamp_seconds()
        } else {
            number
        };
    }
    if crate::date::is_date_value(time_value) {
        return crate::date::date_cell_timestamp(time_value) / 1000.0;
    }
    invalid_time_arg(arg_name, time_value);
}

/// Apply timestamps to a path. On `utimensat` failure builds a Node-shaped fs
/// error with the real errno and `syscall: "utime"`/`"lutime"` and `path`
/// (#2745). `Ok(())` on success.
#[cfg(unix)]
pub(crate) fn set_path_times_result(
    path: &std::path::Path,
    atime: f64,
    mtime: f64,
    nofollow: bool,
) -> Result<(), crate::error::CoreError> {
    let c_path = match std::ffi::CString::new(
        crate::agent_state::os_path(path)
            .as_os_str()
            .as_encoded_bytes(),
    ) {
        Ok(s) => s,
        Err(_) => return Ok(()),
    };
    let times = [seconds_to_timespec(atime), seconds_to_timespec(mtime)];
    let flags = if nofollow {
        libc::AT_SYMLINK_NOFOLLOW
    } else {
        0
    };
    unsafe {
        if libc::utimensat(libc::AT_FDCWD, c_path.as_ptr(), times.as_ptr(), flags) == 0 {
            Ok(())
        } else {
            let syscall = if nofollow { "lutime" } else { "utime" };
            Err(crate::io_error::fs_error(
                &std::io::Error::last_os_error(),
                syscall,
                &path.to_string_lossy(),
            ))
        }
    }
}

#[cfg(windows)]
pub(crate) fn set_path_times_result(
    path: &std::path::Path,
    atime: f64,
    mtime: f64,
    nofollow: bool,
) -> Result<(), crate::error::CoreError> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_WRITE_ATTRIBUTES,
    };
    let (syscall, link) = match nofollow {
        true => ("lutime", FILE_FLAG_OPEN_REPARSE_POINT),
        false => ("utime", 0),
    };
    std::fs::OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES)
        // Without it a directory does not open.
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | link)
        .open(crate::agent_state::os_path(path))
        .and_then(|file| file.set_times(file_times(atime, mtime)))
        .map_err(|err| unsafe { crate::io_error::fs_error(&err, syscall, &path.to_string_lossy()) })
}

/// Shared `utimes`/`lutimes` op for sync/callback/promise wrappers (#2745).
pub(crate) unsafe fn js_fs_utimes_result(
    path_value: f64,
    atime_value: f64,
    mtime_value: f64,
    nofollow: bool,
) -> Result<(), crate::error::CoreError> {
    validate::validate_path("path", path_value);
    let atime = to_unix_timestamp_or_throw(atime_value, "time");
    let mtime = to_unix_timestamp_or_throw(mtime_value, "time");
    let path = match decode_path_value(path_value) {
        Some(s) => s,
        None => return Ok(()),
    };
    #[cfg(any(unix, windows))]
    {
        set_path_times_result(path.as_path(), atime, mtime, nofollow)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (path, atime, mtime, nofollow);
        Ok(())
    }
}

// The path; a time is a number, a numeric string or a Date's time value,
// read as it is (no valueOf: `to_unix_timestamp_or_throw`, as node's
// toUnixTimestamp); the dispatch arm returns undefined.
crate::realm_decl! { "node:fs.utimesSync", effects = { path(arg(0)); stores(fresh); returns(prim(undefined)) } }
/// `fs.utimesSync(path, atime, mtime)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_utimes_sync(path_value: f64, atime_value: f64, mtime_value: f64) -> i32 {
    validate::validate_path("path", path_value);
    let atime = to_unix_timestamp_or_throw(atime_value, "time");
    let mtime = to_unix_timestamp_or_throw(mtime_value, "time");
    unsafe {
        match js_fs_utimes_result(path_value, atime, mtime, false) {
            Ok(()) => 1,
            Err(err) => crate::exception::throw_core(err),
        }
    }
}

// node lutimesSync: getValidatedPath, the two times, the lutimes; it calls no program function.
crate::realm_decl! { "node:fs.lutimesSync", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); coerce(arg(2), ShallowInspect); stores(fresh); returns(prim(undefined)) } }
/// `fs.lutimesSync(path, atime, mtime)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_lutimes_sync(path_value: f64, atime_value: f64, mtime_value: f64) -> i32 {
    validate::validate_path("path", path_value);
    let atime = to_unix_timestamp_or_throw(atime_value, "time");
    let mtime = to_unix_timestamp_or_throw(mtime_value, "time");
    unsafe {
        match js_fs_utimes_result(path_value, atime, mtime, true) {
            Ok(()) => 1,
            Err(err) => crate::exception::throw_core(err),
        }
    }
}

/// Core fd-based `futimes` op. Surfaces `EBADF` for a closed/unknown fd and
/// the underlying `futimens` syscall failure as a NaN-boxed Node-shaped fs
/// error with `code`/`syscall: "futime"` instead of a silent status-0 (#2749).
/// Node names this syscall `"futime"` (singular), so the error mirrors that.
pub(crate) unsafe fn js_fs_futimes_result(
    fd_value: f64,
    atime_value: f64,
    mtime_value: f64,
) -> Result<(), crate::error::CoreError> {
    let atime = to_unix_timestamp_or_throw(atime_value, "atime");
    let mtime = to_unix_timestamp_or_throw(mtime_value, "mtime");
    let fd = fd_value as i32;
    FD_REGISTRY.with(|r| {
        let reg = r.borrow();
        let Some(file) = reg.get(&fd).and_then(FdEntry::os_file) else {
            return Err(crate::fs::validate::ebadf_error("futime"));
        };
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            let times = [seconds_to_timespec(atime), seconds_to_timespec(mtime)];
            if libc::futimens(file.as_raw_fd(), times.as_ptr()) == 0 {
                Ok(())
            } else {
                Err(crate::io_error::fs_error_no_path(
                    &std::io::Error::last_os_error(),
                    "futime",
                ))
            }
        }
        #[cfg(windows)]
        {
            file.set_times(file_times(atime, mtime))
                .map_err(|err| crate::io_error::fs_error_no_path(&err, "futime"))
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = (file, atime, mtime);
            Ok(())
        }
    })
}

// node futimesSync: the fd and the two times validated, the futimes; it calls no program function.
crate::realm_decl! { "node:fs.futimesSync", effects = { coerce(arg(0), ShallowInspect); coerce(arg(1), ShallowInspect); coerce(arg(2), ShallowInspect); stores(fresh); returns(prim(undefined)) } }
/// `fs.futimesSync(fd, atime, mtime)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_futimes_sync(fd_value: f64, atime_value: f64, mtime_value: f64) -> i32 {
    crate::fs::validate::validate_fd(fd_value);
    unsafe {
        match js_fs_futimes_result(fd_value, atime_value, mtime_value) {
            Ok(()) => 1,
            Err(err) => crate::exception::throw_core(err),
        }
    }
}
