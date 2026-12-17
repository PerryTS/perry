use super::*;

use crate::agent_state::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::os::unix::io::AsRawFd;

/// Core path-based `truncate` op. Node surfaces the `open` syscall error
/// when the path can't be opened for truncation (ENOENT / EISDIR / EACCES),
/// so failures are reported with `code`/`syscall: "open"`/`path` (#2743)
/// instead of collapsing to a silent no-op.
pub(crate) unsafe fn js_fs_truncate_result(
    path_value: f64,
    len_value: f64,
) -> Result<(), crate::error::CoreError> {
    validate::validate_path("path", path_value);
    let path_str = match decode_path_value(path_value) {
        Some(s) => s,
        None => return Ok(()),
    };
    let len = if len_value.is_finite() && len_value >= 0.0 {
        len_value as u64
    } else {
        0
    };
    match fs::OpenOptions::new()
        .write(true)
        .open(crate::agent_state::os_path(path_str.as_path()))
    {
        Ok(file) => match file.set_len(len) {
            Ok(()) => Ok(()),
            Err(err) => Err(fs_error(&err, "ftruncate", &path_str)),
        },
        Err(err) => Err(fs_error(&err, "open", &path_str)),
    }
}

// node truncateSync: the path or fd, the length validated, the truncate; it calls no program function.
crate::realm_decl! { "node:fs.truncateSync", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); stores(fresh); returns(prim(undefined)) } }
/// `fs.truncateSync(path, len)` — truncate/extend a file by path.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_truncate_sync(path_value: f64, len_value: f64) -> i32 {
    validate::validate_path("path", path_value);
    unsafe {
        match js_fs_truncate_result(path_value, len_value) {
            Ok(()) => 1,
            Err(err_val) => crate::exception::throw_core(err_val),
        }
    }
}

/// Core fd-based `ftruncate` op. Surfaces `EBADF` for a closed/unknown fd and
/// the underlying syscall error (e.g. `EINVAL`) when `set_len` fails, instead
/// of collapsing to a silent status-0 (#2749). Returns a NaN-boxed Node-shaped
/// fs error carrying `code`/`syscall: "ftruncate"`.
pub(crate) unsafe fn js_fs_ftruncate_result(
    fd_value: f64,
    len_value: f64,
) -> Result<(), crate::error::CoreError> {
    let fd = fd_value as i32;
    let len = if len_value.is_finite() && len_value >= 0.0 {
        len_value as u64
    } else {
        0
    };
    FD_REGISTRY.with(|r| {
        let reg = r.borrow();
        let Some(file) = reg.get(&fd).and_then(FdEntry::os_file) else {
            return Err(crate::fs::validate::ebadf_error("ftruncate"));
        };
        match file.set_len(len) {
            Ok(()) => Ok(()),
            Err(err) => Err(fs_error_no_path(&err, "ftruncate")),
        }
    })
}

// node ftruncateSync: the fd and length validated, the ftruncate; it calls no program function.
crate::realm_decl! { "node:fs.ftruncateSync", effects = { coerce(arg(0), ShallowInspect); coerce(arg(1), ShallowInspect); stores(fresh); returns(prim(undefined)) } }
/// `fs.ftruncateSync(fd, len)` — truncate/extend an open registry fd.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_ftruncate_sync(fd_value: f64, len_value: f64) -> i32 {
    crate::fs::validate::validate_fd(fd_value);
    unsafe {
        match js_fs_ftruncate_result(fd_value, len_value) {
            Ok(()) => 1,
            Err(err_val) => crate::exception::throw_core(err_val),
        }
    }
}

// The fd is a number (a non-number throws after a shallow inspection, as
// the callback form); an fd that is not open throws EBADF; the result is
// undefined.
crate::realm_decl! { "node:fs.fsyncSync", effects = { coerce(arg(0), ShallowInspect); stores(fresh); returns(prim(undefined)) } }
/// `fs.fsyncSync(fd)` — flush an open registry fd.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_fsync_sync(fd_value: f64) -> i32 {
    crate::fs::validate::validate_fd_open(fd_value, "fsync");
    fsync_sync_inner(fd_value as i32)
}

/// Internal fsync without validation — for the FileHandle wrappers, which
/// may legitimately hold a `-1` sentinel from a failed open and rely on
/// the silent no-op behavior.
pub(crate) fn fsync_sync_inner(fd: i32) -> i32 {
    FD_REGISTRY.with(|r| {
        let reg = r.borrow();
        let Some(file) = reg.get(&fd) else {
            return 0;
        };
        if file.os_file().is_none_or(|file| file.sync_all().is_ok()) {
            1
        } else {
            0
        }
    })
}

// The fd is a number (a non-number throws after a shallow inspection, as
// the callback form); an fd that is not open throws EBADF; the result is
// undefined.
crate::realm_decl! { "node:fs.fdatasyncSync", effects = { coerce(arg(0), ShallowInspect); stores(fresh); returns(prim(undefined)) } }
/// `fs.fdatasyncSync(fd)` — flush file data for an open registry fd.
/// Perry maps this to `sync_data`, falling back to fsync-like semantics.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_fdatasync_sync(fd_value: f64) -> i32 {
    crate::fs::validate::validate_fd_open(fd_value, "fdatasync");
    fdatasync_sync_inner(fd_value as i32)
}

pub(crate) fn fdatasync_sync_inner(fd: i32) -> i32 {
    FD_REGISTRY.with(|r| {
        let reg = r.borrow();
        let Some(file) = reg.get(&fd) else {
            return 0;
        };
        if file.os_file().is_none_or(|file| file.sync_data().is_ok()) {
            1
        } else {
            0
        }
    })
}

// node fchmodSync: the fd and mode validated, the fchmod; it calls no program function.
crate::realm_decl! { "node:fs.fchmodSync", effects = { coerce(arg(0), ShallowInspect); coerce(arg(1), ShallowInspect); stores(fresh); returns(prim(undefined)) } }
/// `fs.fchmodSync(fd, mode)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_fchmod_sync(fd_value: f64, mode: f64) -> i32 {
    // #2013: fd validation (type + range) + EBADF on missing fd. Mode
    // validation deliberately omitted — Node uses `parseFileMode`,
    // which throws `ERR_INVALID_ARG_VALUE`, before the fd check; adding
    // the same shape here is a separate follow-up tracked alongside the
    // mode-on-existing-path gap in `lchmodSync`.
    crate::fs::validate::validate_fd_open(fd_value, "fchmod");
    let fd = fd_value as i32;
    FD_REGISTRY.with(|r| {
        let reg = r.borrow();
        let Some(file) = reg.get(&fd).and_then(FdEntry::os_file) else {
            return 0;
        };
        #[cfg(unix)]
        {
            let perms = fs::Permissions::from_mode(mode as u32);
            if file.set_permissions(perms).is_ok() {
                1
            } else {
                0
            }
        }
        #[cfg(not(unix))]
        {
            let _ = (file, mode);
            1
        }
    })
}

// node fchownSync: the fd, uid and gid validated, the fchown; it calls no program function.
crate::realm_decl! { "node:fs.fchownSync", effects = { coerce(arg(0), ShallowInspect); coerce(arg(1), ShallowInspect); coerce(arg(2), ShallowInspect); stores(fresh); returns(prim(undefined)) } }
/// `fs.fchownSync(fd, uid, gid)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_fchown_sync(fd_value: f64, uid_value: f64, gid_value: f64) -> i32 {
    match js_fs_fchown_result(fd_value, uid_value, gid_value) {
        Ok(()) => 1,
        Err(err) => crate::exception::throw_core(err),
    }
}

pub(crate) fn js_fs_fchown_result(
    fd_value: f64,
    uid_value: f64,
    gid_value: f64,
) -> Result<(), crate::error::CoreError> {
    // #2013 order: validate fd type, uid type+range, gid type+range,
    // THEN bounce on EBADF where fchown reaches an fd check. Node's
    // `validateInteger(uid)` fires before
    // the syscall, so `fchownSync(1, "", 0)` throws ERR_INVALID_ARG_TYPE
    // for `uid`, not EBADF for `fd` — preserve that order. Windows returns
    // success after argument validation because libuv makes fchown a no-op.
    crate::fs::validate::validate_fd(fd_value);
    crate::fs::validate::validate_int32(uid_value, "uid", -1, u32::MAX as i64);
    crate::fs::validate::validate_int32(gid_value, "gid", -1, u32::MAX as i64);
    // libuv treats fchown as a successful no-op on Windows because ownership
    // changes are unsupported there. Match Node by returning success before
    // checking whether the otherwise-valid descriptor is open.
    #[cfg(windows)]
    {
        let _ = fd_value;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        if !crate::fs::fd_is_registered(fd_value as i32) {
            return Err(crate::fs::validate::ebadf_error("fchown"));
        }
        unsafe { fchown_sync_inner_result(fd_value as i32, uid_value, gid_value) }
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    #[test]
    fn fchown_on_unopened_fd_is_a_successful_noop() {
        assert!(super::js_fs_fchown_result(987_654_321.0, 0.0, 0.0).is_ok());
    }
}

/// Core fd-based `fchown` op. Surfaces the syscall failure (e.g. `EPERM` for a
/// non-root chown) as a NaN-boxed Node-shaped fs error with `code`/`syscall:
/// "fchown"` instead of collapsing to a silent status-0 (#2749). Assumes the
/// fd has already been validated/registered; a missing fd returns `EBADF`.
pub(crate) unsafe fn fchown_sync_inner_result(
    fd: i32,
    uid_value: f64,
    gid_value: f64,
) -> Result<(), crate::error::CoreError> {
    #[cfg(unix)]
    {
        FD_REGISTRY.with(|r| {
            let reg = r.borrow();
            let Some(file) = reg.get(&fd).and_then(FdEntry::os_file) else {
                return Err(crate::fs::validate::ebadf_error("fchown"));
            };
            let rc = libc::fchown(
                file.as_raw_fd(),
                uid_value as libc::uid_t,
                gid_value as libc::gid_t,
            );
            if rc == 0 {
                Ok(())
            } else {
                Err(fs_error_no_path(&std::io::Error::last_os_error(), "fchown"))
            }
        })
    }
    #[cfg(not(unix))]
    {
        let _ = (fd, uid_value, gid_value);
        Ok(())
    }
}

pub(crate) fn fchown_sync_inner(fd: i32, uid_value: f64, gid_value: f64) -> i32 {
    unsafe {
        match fchown_sync_inner_result(fd, uid_value, gid_value) {
            Ok(()) => 1,
            Err(_) => 0,
        }
    }
}

/// `fs.fstatSync(fd)` — return the same Stats shape as `statSync`.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_fstat_sync(fd_value: f64) -> f64 {
    js_fs_fstat_sync_options(fd_value, f64::from_bits(crate::value::TAG_UNDEFINED))
}

// node fstatSync: the fd validated, options.bigint, the Stats of the fd (statSync's shape).
crate::realm_decl! { "node:fs.fstatSync", effects = { coerce(arg(0), ShallowInspect); reads(field(arg(1), bigint)); stores(fresh); returns(fresh(Object.prototype, fields = {isFile: native("%FsStatsPredicate%"), isDirectory: native("%FsStatsPredicate%"), isSymbolicLink: native("%FsStatsPredicate%"), isBlockDevice: native("%FsStatsPredicate%"), isCharacterDevice: native("%FsStatsPredicate%"), isFIFO: native("%FsStatsPredicate%"), isSocket: native("%FsStatsPredicate%"), size: prim(num | bigint), atimeMs: prim(num | bigint), mtimeMs: prim(num | bigint), ctimeMs: prim(num | bigint), birthtimeMs: prim(num | bigint), mode: prim(num | bigint), uid: prim(num | bigint), gid: prim(num | bigint), nlink: prim(num | bigint), dev: prim(num | bigint), rdev: prim(num | bigint), blksize: prim(num | bigint), ino: prim(num | bigint), blocks: prim(num | bigint), atimeNs: prim(bigint | undefined), mtimeNs: prim(bigint | undefined), ctimeNs: prim(bigint | undefined), birthtimeNs: prim(bigint | undefined), atime: fresh(Date.prototype), mtime: fresh(Date.prototype), ctime: fresh(Date.prototype), birthtime: fresh(Date.prototype)})) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_fstat_sync_options(fd_value: f64, options_value: f64) -> f64 {
    crate::fs::validate::validate_fd(fd_value);
    let bigint = unsafe { options_bool_field(options_value, b"bigint") };
    let fd = fd_value as i32;
    match fstat_stats_value(fd, bigint) {
        Ok(stats) => stats,
        Err(err) => crate::exception::throw_core(err),
    }
}

pub(crate) fn fstat_stats_value(fd: i32, bigint: bool) -> Result<f64, crate::error::CoreError> {
    FD_REGISTRY.with(|r| {
        let reg = r.borrow();
        let Some(file) = reg.get(&fd) else {
            return Err(crate::fs::validate::ebadf_error("fstat"));
        };
        let file = match file {
            FdEntry::Owned(file) => file,
            FdEntry::Adopted(file) => file,
            FdEntry::Embedded(cursor) => {
                return Ok(unsafe { embedded_file_stats(cursor.get_ref().len(), bigint) })
            }
        };
        match file.metadata() {
            Ok(meta) => {
                let ft = meta.file_type();
                #[cfg(unix)]
                let mode = meta.permissions().mode();
                #[cfg(not(unix))]
                let mode = if meta.permissions().readonly() {
                    0o444
                } else {
                    0o666
                };
                let (uid, gid) = metadata_owner_ids(&meta);
                let nlink = metadata_nlink(&meta);
                let (atime, mtime, ctime, birth) = metadata_times_ms(&meta);
                Ok(unsafe {
                    build_stats_object(
                        ft.is_file(),
                        ft.is_dir(),
                        ft.is_symlink(),
                        meta.len(),
                        mode,
                        uid,
                        gid,
                        nlink,
                        atime,
                        mtime,
                        ctime,
                        birth,
                        bigint,
                        Some(&meta),
                    )
                })
            }
            Err(_) => Err(crate::fs::validate::ebadf_error("fstat")),
        }
    })
}
