//! What `perry-ffi` reads a file of the program with (its `FileReader`).
use super::*;
use crate::turnloop_pool::Delivery;

/// `fs.open(path, "r", callback)` with the wait for the file on the blocking
/// pool: a pipe opens only when somebody writes to it.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_open_on_pool(path: f64, callback: f64) -> f64 {
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    crate::fs::validate::validate_path("path", path);
    let Some(name) = (unsafe { decode_path_value(path) }) else {
        return undefined;
    };
    if crate::embedded::lookup(&name).is_some() || crate::embedded::is_virtual_path(&name) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let path = scope.root_nanbox_f64(path);
        let callback = scope.root_nanbox_f64(callback);
        let flags = crate::value::JSValue::try_short_string(b"r")
            .map_or(undefined, |flags| f64::from_bits(flags.bits()));
        return js_fs_open_callback(
            path.get_nanbox_f64(),
            flags,
            callback.get_nanbox_f64(),
            undefined,
        );
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(callback);
    let snapshot = crate::async_hook_slots::async_local_storage_static_snapshot_value();
    let file = crate::agent_state::os_path(name.as_path()).into_owned();
    let owner = std::thread::current().id();
    crate::turnloop_pool::submit_or_run_inline_rooted(
        vec![callback.get_nanbox_f64().to_bits(), snapshot.to_bits()],
        move || open_to_read(&file, std::thread::current().id() != owner),
        move |delivery, roots| {
            let result = match delivery {
                Delivery::Done(result) => result,
                Delivery::Cancelled | Delivery::Failed(_) => {
                    Err(std::io::Error::from(std::io::ErrorKind::Other))
                }
            };
            let scope = crate::gc::RuntimeHandleScope::new();
            let callback = scope.root_nanbox_f64(f64::from_bits(roots[0]));
            let snapshot = crate::value::js_nanbox_get_pointer(f64::from_bits(roots[1]))
                as *const ClosureHeader;
            crate::async_hook_slots::run_with_context_snapshot(snapshot, || {
                let answer = match result {
                    Ok(file) => {
                        let fd = fd_ops::register_opened_file(file, &name, false);
                        vec![f64::from_bits(crate::value::TAG_NULL), f64::from(fd)]
                    }
                    Err(error) => vec![unsafe { build_fs_error_value(&error, "open", &name) }],
                };
                let callback = extract_closure_ptr(callback.get_nanbox_f64());
                callbacks::defer_fs_callback(callback, &answer);
                undefined
            });
        },
    );
    undefined
}

/// `may_wait` is false on the thread of the program, where a job runs that the
/// pool refused: the writer of a pipe may be this very program.
fn open_to_read(file: &std::path::Path, may_wait: bool) -> std::io::Result<fs::File> {
    #[cfg(unix)]
    if !may_wait {
        use std::os::unix::fs::FileTypeExt;
        if fs::metadata(file).is_ok_and(|it| it.file_type().is_fifo()) {
            return Err(std::io::Error::from_raw_os_error(libc::EAGAIN));
        }
    }
    #[cfg(not(unix))]
    let _ = may_wait;
    let mut options = fs::OpenOptions::new();
    options.read(true);
    // A directory opens too, as in Node.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    }
    options.open(file)
}

/// One kind of source; the other fields stay as they were.
#[repr(C)]
pub struct FileSource {
    handle: isize,
    bytes: *const u8,
    len: usize,
    position: u64,
}

/// The descriptor of a `FileHandle`, or NaN for another value.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_filehandle_fd(value: f64) -> f64 {
    filehandle_object_fd(value).map_or(f64::NAN, f64::from)
}

/// Fill `out` with a duplicate of `fd` that the caller closes (1), or with the
/// bytes of an embedded asset and where `fd` stands in them (2). 0 when `fd` is
/// not the number of an open descriptor.
///
/// # Safety
/// `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_fs_fd_source(fd: f64, out: *mut FileSource) -> i32 {
    let number = fd as i32;
    if f64::from(number) != fd {
        return 0;
    }
    FD_REGISTRY.with(|registry| {
        let registry = registry.borrow();
        let Some(entry) = registry.get(&number) else {
            return 0;
        };
        if let FdEntry::Embedded(asset) = entry {
            let bytes: &'static [u8] = *asset.get_ref();
            unsafe {
                (*out).bytes = bytes.as_ptr();
                (*out).len = bytes.len();
                (*out).position = asset.position();
            }
            return 2;
        }
        #[cfg(any(unix, windows))]
        if let Some(Ok(file)) = entry.os_file().map(fs::File::try_clone) {
            #[cfg(unix)]
            let handle = std::os::fd::IntoRawFd::into_raw_fd(file) as isize;
            #[cfg(windows)]
            let handle = std::os::windows::io::IntoRawHandle::into_raw_handle(file) as isize;
            unsafe { (*out).handle = handle };
            return 1;
        }
        0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_outlives_the_descriptor_of_the_program() {
        let path = std::env::temp_dir().join(format!("perry-fd-source-{}", std::process::id()));
        fs::write(&path, "text").unwrap();
        let fd = fs_open_path_str_mode_result(path.to_str().unwrap(), "r", None).unwrap();
        let mut out = FileSource {
            handle: 0,
            bytes: std::ptr::null(),
            len: 0,
            position: 0,
        };
        for other in [fd as f64 + 0.5, fd as f64 + 4_294_967_296.0, f64::NAN] {
            assert_eq!(unsafe { js_fs_fd_source(other, &mut out) }, 0);
        }
        assert_eq!(unsafe { js_fs_fd_source(fd as f64, &mut out) }, 1);
        js_fs_close_sync(fd as f64);
        #[cfg(unix)]
        {
            use std::os::fd::FromRawFd;
            let file = unsafe { fs::File::from_raw_fd(out.handle as i32) };
            assert_eq!(std::io::read_to_string(file).unwrap(), "text");
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::{FromRawHandle, RawHandle};
            let file = unsafe { fs::File::from_raw_handle(out.handle as RawHandle) };
            assert_eq!(std::io::read_to_string(file).unwrap(), "text");
        }
        assert_eq!(unsafe { js_fs_fd_source(fd as f64, &mut out) }, 0);
        fs::remove_file(path).unwrap();
    }

    /// Without the refusal this test never ends.
    #[cfg(unix)]
    #[test]
    fn a_pipe_without_a_writer_is_not_opened_on_the_thread_of_the_program() {
        let path = std::env::temp_dir().join(format!("perry-fd-pipe-{}", std::process::id()));
        let name = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let error = open_to_read(&path, false).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(libc::EAGAIN));
        fs::remove_file(&path).unwrap();
        fs::write(&path, "text").unwrap();
        assert!(open_to_read(&path, false).is_ok());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn an_embedded_source_starts_where_the_descriptor_stands() {
        let mut cursor = std::io::Cursor::new(&b"abc"[..]);
        cursor.set_position(2);
        let fd = register_opened_file(FdEntry::Embedded(cursor), "embedded", false);
        let mut out = FileSource {
            handle: 0,
            bytes: std::ptr::null(),
            len: 0,
            position: 0,
        };
        assert_eq!(unsafe { js_fs_fd_source(fd as f64, &mut out) }, 2);
        assert_eq!((out.len, out.position), (3, 2));
        js_fs_close_sync(fd as f64);
    }
}
