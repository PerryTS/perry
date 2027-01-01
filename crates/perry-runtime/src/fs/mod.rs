//! File system module - provides file operations

mod path_arg;
pub(crate) use path_arg::FsPath;
mod read_file;
use read_file::{read_file_bytes_with_options, read_file_string_with_options};

mod errors;
pub(crate) use errors::*;

use crate::agent_state::fs;
use std::cell::RefCell;
use std::collections::HashMap as StdHashMap;
use std::io::{Read, Seek};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicI32, Ordering};

use crate::closure::ClosureHeader;
use crate::string::{StringHeader, js_string_from_bytes};
use crate::value::{POINTER_MASK, POINTER_TAG};

mod callbacks;
pub use callbacks::*;
// #9442: the async write entry points park their work on a later event-loop
// turn instead of doing it inline, so `process.exit()` abandons it the way
// Node's does.
mod deferred;
pub(crate) use deferred::*;
mod stream;
pub use stream::*;
mod filehandle;
pub use filehandle::*;
mod dir_glob_watch;
pub use dir_glob_watch::*;
mod fd_entry;
use fd_entry::FdEntry;
mod fd_ops;
mod fd_source;
pub(crate) mod io_args;
pub use fd_ops::*;
pub(crate) use io_args::*;
mod cp;
pub use cp::*;
mod stats;
pub use stats::*;
mod dirent;
pub use dirent::*;
mod open_as_blob;
mod time;
pub use open_as_blob::*;
pub mod validate;
pub use time::js_fs_to_unix_timestamp;
mod fd_sync_ops;
mod sync_request;
pub(crate) use fd_sync_ops::{
    fchown_sync_inner, fdatasync_result, fstat_stats_value, fsync_result, js_fs_fchown_result,
    js_fs_ftruncate_result, js_fs_truncate_result,
};
pub use fd_sync_ops::{
    js_fs_fchmod_sync, js_fs_fchown_sync, js_fs_fdatasync_sync, js_fs_fstat_sync,
    js_fs_fstat_sync_options, js_fs_fsync_sync, js_fs_ftruncate_sync, js_fs_truncate_sync,
};
use sync_request::{filehandle_sync_promise, request_sync};

pub(crate) const CLASS_ID_FS_DIR: u32 = 0xFFFF_0086;
pub(crate) const CLASS_ID_FS_DIRENT: u32 = 0xFFFF_0087;
pub(crate) const CLASS_ID_FS_READ_STREAM: u32 = 0xFFFF_0088;
pub(crate) const CLASS_ID_FS_WRITE_STREAM: u32 = 0xFFFF_0089;
pub(crate) const CLASS_ID_FS_STATS_EXPORT: u32 = 0xFFFF_008A;
pub(crate) const CLASS_ID_FS_UTF8_STREAM: u32 = 0xFFFF_008B;
pub(crate) const CLASS_ID_FS_FILEHANDLE: u32 = 0xFFFF_008C;

/// The descriptors above stderr this process inherited across exec: open and
/// without `FD_CLOEXEC`. Every descriptor the runtime opens itself (Rust std
/// files, sockets, epoll) is close-on-exec, and
/// a descriptor that survived exec is not, so the flag is the exact test.
#[cfg(unix)]
fn inherited_unix_fds() -> Vec<i32> {
    let is_inherited = |fd: i32| {
        // SAFETY: F_GETFD only reads the descriptor flags.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
        flags >= 0 && flags & libc::FD_CLOEXEC == 0
    };
    let dir = if cfg!(any(target_os = "linux", target_os = "android")) {
        "/proc/self/fd"
    } else {
        "/dev/fd"
    };
    // The directory listing holds its own (close-on-exec) descriptor while
    // it is read; collect first, test the flags after it is closed.
    let listed: Option<Vec<i32>> = std::fs::read_dir(dir).ok().map(|entries| {
        entries
            .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<i32>().ok())
            .filter(|&fd| fd > 2)
            .collect()
    });
    let mut fds: Vec<i32> = match listed {
        Some(listed) => listed.into_iter().filter(|&fd| is_inherited(fd)).collect(),
        None => {
            // No descriptor directory: probe up to the descriptor limit.
            let limit = unsafe { libc::sysconf(libc::_SC_OPEN_MAX) };
            let limit = if limit <= 0 {
                1024
            } else {
                limit.min(65536) as i32
            };
            (3..limit).filter(|&fd| is_inherited(fd)).collect()
        }
    };
    fds.sort_unstable();
    fds
}

/// The descriptors above stderr this process was started with: the open slots
/// of the CRT table its parent passed. `libc::get_osfhandle` cannot be asked
/// instead, since it ends the process at a closed descriptor. The fork channel
/// is the transport's, which has closed the slot.
#[cfg(windows)]
fn inherited_crt_handles() -> Vec<(i32, std::os::windows::io::RawHandle)> {
    use windows_sys::Win32::System::Threading::{GetStartupInfoW, STARTUPINFOW};
    // SAFETY: the call fills `info`, and its table stays valid for the process.
    let table = unsafe {
        let mut info: STARTUPINFOW = std::mem::zeroed();
        GetStartupInfoW(&mut info);
        if info.lpReserved2.is_null() {
            return Vec::new();
        }
        std::slice::from_raw_parts(info.lpReserved2, info.cbReserved2 as usize)
    };
    crate::child_process::windows_fork::crt_descriptors(table)
        .into_iter()
        .filter(|(fd, _)| *fd > 2 && Some(*fd) != crate::process::ipc_channel_fd())
        .collect()
}

/// Seed the registry with the process-standard descriptors.
///
/// `allocate_synthetic_fd` hands out ids from 100 up, so 0/1/2 were never
/// inserted by anything and every fs op on stdin/stdout/stderr failed the
/// `fd_is_registered` gate with EBADF — `fs.writeSync(1, …)` threw where Node
/// writes to the terminal.
///
/// Each entry is backed by a `dup` of the real descriptor: the registry owns
/// `fs::File`s and closes them when an entry is dropped (`closeSync`, thread
/// teardown), and that must never take the process's actual stdout with it.
/// The duplicate shares the open file description, so reads and writes land on
/// the same terminal/pipe.
fn std_fd_registry() -> FdTable {
    // An embedded agent's descriptors 0..N are the handles its host passed
    // (including fd 3 and up), never the process's.
    if let Some(seed) = crate::agent_state::stdio::registry_seed() {
        let mut map = FdTable::default();
        for (fd, file) in seed {
            NEXT_FD.fetch_max(fd + 1, Ordering::Relaxed);
            map.insert(fd, file);
        }
        return map;
    }
    #[allow(unused_mut)] // populated only by the Unix descriptor-duplication arm
    let mut map = FdTable::default();
    // Descriptors above stderr that the process inherited across exec
    // are the program's fds 3.., as in Node (a parent's `stdio[3]` pipe, a
    // shell's `3<file`). Their entries are `FdEntry::Adopted`: they name the
    // descriptor itself, with no duplicate, but never close it on drop (thread
    // teardown, registry drop), as Node never closes an fd it did not open;
    // only `closeSync(3)` (or a socket built on it) closes fd 3, and a peer
    // then sees EOF, as in Node.
    // The registry is per thread but the descriptors are per process: the first
    // registry built claims them, so no two threads list one fd twice.
    #[cfg(unix)]
    {
        use std::os::fd::FromRawFd;
        for fd in 0..=2 {
            // SAFETY: `F_DUPFD_CLOEXEC` returns a fresh descriptor we
            // exclusively own, so handing it to `File` (which closes on drop)
            // cannot double-close.
            let duped = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 0) };
            if duped >= 0 {
                map.insert(fd, unsafe { fs::File::from_raw_fd(duped) });
            }
        }
        if !INHERITED_FDS_CLAIMED.swap(true, Ordering::AcqRel) {
            adopt_inherited_fds(&mut map);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::{AsHandle, AsRawHandle};
        let (stdin, stdout, stderr) = (std::io::stdin(), std::io::stdout(), std::io::stderr());
        let handles = [stdin.as_handle(), stdout.as_handle(), stderr.as_handle()];
        for (fd, handle) in (0..).zip(handles) {
            // A program without a console has no standard handles.
            if handle.as_raw_handle().is_null() {
                continue;
            }
            if let Ok(duplicate) = handle.try_clone_to_owned() {
                map.insert(fd, fs::File::from(duplicate));
            }
        }
        if !INHERITED_FDS_CLAIMED.swap(true, Ordering::AcqRel) {
            adopt_inherited_fds(&mut map);
        }
    }
    // WASI has no `dup`: the registry entry wraps the descriptor itself, so
    // `closeSync(1)` closes stdout, as it does in Node. The single-threaded
    // module runs no thread-local destructors, so nothing else closes it.
    #[cfg(target_os = "wasi")]
    {
        use std::os::fd::FromRawFd;
        for fd in 0..=2 {
            // SAFETY: descriptors 0..=2 are the preopened standard streams
            // and this thread-local is their only owner.
            map.insert(fd, unsafe { fs::File::from_raw_fd(fd) });
        }
    }
    map
}

/// Record every inherited descriptor above stderr in `map` as an adopted
/// entry, and move the synthetic-id counter past them.
#[cfg(unix)]
fn adopt_inherited_fds(map: &mut FdTable) {
    use std::os::fd::FromRawFd;
    let inherited = inherited_unix_fds();
    for &fd in &inherited {
        // SAFETY: the descriptor was just listed as open. The entry is
        // `Adopted`, so it never closes it: the `File` is only a handle for
        // reads and writes until an explicit close takes it back.
        let file = unsafe { fs::File::from_raw_fd(fd) };
        map.insert(fd, FdEntry::Adopted(std::mem::ManuallyDrop::new(file)));
    }
    if let Some(&highest) = inherited.iter().max() {
        NEXT_FD.fetch_max(highest + 1, Ordering::Relaxed);
    }
}

/// As on unix, for the slots of the CRT table.
#[cfg(windows)]
fn adopt_inherited_fds(map: &mut FdTable) {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    for (fd, handle) in inherited_crt_handles() {
        // A child gets only what its `stdio` names; a stray copy in it would
        // keep the peer of a pipe from its EOF.
        // SAFETY: the handle is one this process was started with. The entry is
        // `Adopted`, so it never closes it by itself.
        let file = unsafe {
            if SetHandleInformation(handle.cast(), HANDLE_FLAG_INHERIT, 0) == 0 {
                continue;
            }
            fs::File::from_raw_handle(handle)
        };
        map.insert(fd, FdEntry::Adopted(std::mem::ManuallyDrop::new(file)));
        NEXT_FD.fetch_max(fd + 1, Ordering::Relaxed);
    }
}

/// The fd registry's map: `HashMap<i32, FdEntry>` whose `insert` also takes a
/// plain `File` (an owned entry).
#[derive(Default)]
pub(crate) struct FdTable(StdHashMap<i32, FdEntry>);

impl FdTable {
    pub(crate) fn insert(&mut self, fd: i32, entry: impl Into<FdEntry>) -> Option<FdEntry> {
        self.0.insert(fd, entry.into())
    }
    pub(crate) fn remove(&mut self, fd: &i32) -> Option<FdEntry> {
        self.0.remove(fd)
    }
    pub(crate) fn get(&self, fd: &i32) -> Option<&FdEntry> {
        self.0.get(fd)
    }
    pub(crate) fn get_mut(&mut self, fd: &i32) -> Option<&mut FdEntry> {
        self.0.get_mut(fd)
    }
    pub(crate) fn contains_key(&self, fd: &i32) -> bool {
        self.0.contains_key(fd)
    }
}

thread_local! {
    static FD_REGISTRY: RefCell<FdTable> = RefCell::new(std_fd_registry());
    static FD_PATHS: RefCell<StdHashMap<i32, String>> = RefCell::new(StdHashMap::new());
    static FD_APPEND_MODE: RefCell<StdHashMap<i32, bool>> = RefCell::new(StdHashMap::new());
    static DIR_REGISTRY: RefCell<StdHashMap<usize, DirState>> = RefCell::new(StdHashMap::new());
    static NEXT_DIR_ID: RefCell<usize> = const { RefCell::new(1) };
}

static NEXT_FD: AtomicI32 = AtomicI32::new(100);
#[cfg(any(unix, windows))]
static INHERITED_FDS_CLAIMED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
#[path = "buffer_argument_tests.rs"]
mod buffer_argument_tests;
#[cfg(test)]
mod embedded_fd_tests;
#[cfg(all(test, unix))]
#[path = "fd_adopt_tests.rs"]
mod fd_adopt_tests;
#[cfg(test)]
mod fd_sync_error_tests;
#[cfg(all(test, unix))]
#[path = "file_mode_tests.rs"]
mod file_mode_tests;
#[cfg(test)]
mod options_value_tests;
#[cfg(all(test, windows))]
mod statfs_windows_tests;

pub(crate) fn scan_fs_handle_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    scan_filehandle_roots_mut(visitor);
    scan_fs_dir_roots_mut(visitor);
}

pub(crate) fn allocate_synthetic_fd() -> i32 {
    // Building the registry first moves the counter past inherited
    // descriptors, so a synthetic id never shadows one.
    FD_REGISTRY.with(|_| ());
    NEXT_FD.fetch_add(1, Ordering::Relaxed)
}

/// True if `fd` is a Perry-tracked open file descriptor (one returned by
/// `openSync`/`open` and not yet closed). Perry uses a synthetic fd registry
/// — ids start at 100 and are process-unique — so a raw OS-level check (e.g.
/// `fcntl`) is meaningless here; membership in the current thread's
/// `FD_REGISTRY` is the source of truth.
/// Used by `validate::validate_path_or_fd` to surface `EBADF` for an unknown
/// numeric fd (#2013).
pub(crate) fn fd_is_registered(fd: i32) -> bool {
    FD_REGISTRY.with(|r| r.borrow().contains_key(&fd))
}

/// True if `fd` is an embedded asset. Its number names no OS descriptor, so it
/// must never reach a syscall.
pub(crate) fn fd_is_embedded(fd: i32) -> bool {
    FD_REGISTRY.with(|r| r.borrow().get(&fd).is_some_and(FdEntry::is_embedded))
}

/// Give `file` a descriptor number of its own.
#[cfg(windows)]
pub(crate) fn register_file(file: fs::File) -> i32 {
    let fd = allocate_synthetic_fd();
    FD_REGISTRY.with(|r| r.borrow_mut().insert(fd, file));
    fd
}

/// Move a program descriptor out of the registry to a new owner (a
/// `net.Socket({ fd })`), which closes it. fs operations on `fd` then fail
/// with EBADF, as under Node once the socket has closed it.
pub(crate) fn take_registered_fd(fd: i32) -> Option<fs::File> {
    let entry = FD_REGISTRY.with(|r| r.borrow_mut().remove(&fd))?;
    FD_PATHS.with(|paths| paths.borrow_mut().remove(&fd));
    FD_APPEND_MODE.with(|flags| flags.borrow_mut().remove(&fd));
    entry.into_file()
}

pub(crate) fn try_clone_registered_fd(fd: i32) -> Option<fs::File> {
    FD_REGISTRY.with(|r| {
        r.borrow()
            .get(&fd)
            .and_then(FdEntry::os_file)
            .and_then(|file| file.try_clone().ok())
    })
}

pub(crate) fn filehandle_object_fd(value: f64) -> Option<i32> {
    let bits = value.to_bits();
    if (bits & !POINTER_MASK) != POINTER_TAG {
        return None;
    }
    let addr = (bits & POINTER_MASK) as usize;
    if addr < 0x1000 {
        return None;
    }
    let header = unsafe { crate::value::addr_class::try_read_tracked_gc_header(addr) }?;
    unsafe {
        if crate::gc_type_is_not_object!((*header.as_ptr()).obj_type)
            || (*header.as_ptr()).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        {
            return None;
        }
        let obj = addr as *const crate::object::ObjectHeader;
        if (*obj).class_id != CLASS_ID_FS_FILEHANDLE
            || crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _)).is_null()
        {
            return None;
        }
        let word = (*crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _))).native_state;
        (word != 0).then_some(word.wrapping_sub(1) as u32 as i32)
    }
}

/// FileHandle's immutable initial fd is private POD, separate from its public
/// mutable `fd` property. Nonzero encoding includes detached/closed fd -1.
pub(crate) unsafe fn set_filehandle_owner_fd(obj: *mut crate::object::ObjectHeader, fd: i32) {
    let _no_move = crate::gc::GcSuppressScope::new();
    debug_assert_eq!((*obj).class_id, CLASS_ID_FS_FILEHANDLE);
    let meta = crate::object::object_meta_ensure(
        crate::meta_obj_runtime_born!(obj),
        crate::object::MetaReason::RuntimeHandle,
    );
    (*meta).native_state = u64::from(fd as u32) + 1;
}

struct DirState {
    entries: Vec<f64>,
    index: usize,
    closed: bool,
    operation_pending: bool,
}

fn object_class_id(value: f64) -> Option<u32> {
    let bits = value.to_bits();
    let js_value = crate::value::JSValue::from_bits(bits);
    if !js_value.is_pointer() {
        return None;
    }
    let obj = js_value.as_pointer::<crate::object::ObjectHeader>();
    if crate::value::addr_class::is_handle_band(obj as usize) {
        return None;
    }
    unsafe {
        let gc_header =
            (obj as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        if crate::gc_type_is_not_object!((*gc_header).obj_type) {
            return None;
        }
        Some((*obj).class_id)
    }
}

pub(crate) fn is_fs_dir_instance_value(value: f64) -> bool {
    object_class_id(value) == Some(CLASS_ID_FS_DIR)
}

pub(crate) fn is_fs_dirent_instance_value(value: f64) -> bool {
    object_class_id(value) == Some(CLASS_ID_FS_DIRENT)
}

pub(crate) fn is_fs_stats_instance_value(value: f64) -> bool {
    matches!(
        object_class_id(value),
        Some(stats::STATS_REGULAR_CLASS_ID | stats::STATS_BIGINT_CLASS_ID)
    )
}

pub(crate) fn is_fs_stream_instance_value(value: f64, constructor_name: &str) -> bool {
    match constructor_name {
        "ReadStream" | "FileReadStream" => {
            object_class_id(value) == Some(CLASS_ID_FS_READ_STREAM)
                || stream::is_stream_instance(value, "ReadStream")
        }
        "WriteStream" | "FileWriteStream" => stream::is_stream_instance(value, "WriteStream"),
        "Utf8Stream" => object_class_id(value) == Some(CLASS_ID_FS_UTF8_STREAM),
        _ => false,
    }
}

pub(crate) fn is_fs_filehandle_value(value: f64) -> bool {
    object_class_id(value) == Some(CLASS_ID_FS_FILEHANDLE)
}

fn numeric_fd_value(value: f64) -> Option<i32> {
    if value.is_finite() && value >= 0.0 && value <= i32::MAX as f64 {
        Some(value as i32)
    } else {
        if let Some(fd) = filehandle_object_fd(value) {
            return Some(fd);
        }
        unsafe {
            let bits = value.to_bits();
            // #10694: the brand probes read the cell's header, so only a
            // POINTER payload or an allocator-owned raw word is an address.
            let addr = crate::value::addr_class::object_ref_addr(value);
            if crate::buffer::js_buffer_is_buffer(value.to_bits() as i64) == 1
                || crate::value::JSValue::from_bits(bits).is_any_string()
            {
                return None;
            }
            if crate::typedarray_hook_slots::lookup_typed_array_kind(addr).is_some() {
                return None;
            }
            options_number_field(value, b"fd").map(|fd| fd as i32)
        }
    }
}

/// Read a file synchronously and return its contents as a string.
/// Throws a Node-shaped fs error on failure. Accepts NaN-boxed string path.
// These readFileSync entry points intentionally throw on I/O failure. They
// must permit the generated landingpad transport to cross their Rust FFI
// frames so Node-style `try { readFileSync(optional) } catch { ... }` works
// when runtime and application live in separate dynamic images.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_fs_read_file_sync(path_value: f64) -> *mut StringHeader {
    js_fs_read_file_sync_options(path_value, f64::from_bits(crate::value::TAG_UNDEFINED))
}

#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_fs_read_file_sync_options(
    path_value: f64,
    options_value: f64,
) -> *mut StringHeader {
    validate::validate_path_or_fd("path", path_value, "read");
    let options_value = validate::validate_string_or_object_options("options", options_value);
    unsafe {
        // Debug: log path on Android
        #[cfg(target_os = "android")]
        {
            unsafe extern "C" {
                fn __android_log_print(prio: i32, tag: *const u8, fmt: *const u8, ...) -> i32;
            }
            let path_str_for_log = decode_path_value(path_value)
                .map(FsPath::into_text)
                .unwrap_or_default();
            let c_path = std::ffi::CString::new(path_str_for_log).unwrap_or_default();
            __android_log_print(
                3,
                c"PerryFS".as_ptr().cast(),
                c"readFileSync: path='%s'".as_ptr().cast(),
                c_path.as_ptr(),
            );
        }

        match read_file_string_with_options(
            path_value,
            options_value,
            read_file_encoding(options_value)
                .as_deref()
                .unwrap_or("utf8"),
        ) {
            Ok(text) => {
                #[cfg(target_os = "android")]
                {
                    unsafe extern "C" {
                        fn __android_log_print(
                            prio: i32,
                            tag: *const u8,
                            fmt: *const u8,
                            ...
                        ) -> i32;
                    }
                    __android_log_print(
                        3,
                        c"PerryFS".as_ptr().cast(),
                        c"readFileSync: OK, %d bytes".as_ptr().cast(),
                        (*text).byte_len as i32,
                    );
                }
                text
            }
            Err(failure) => {
                #[cfg(target_os = "android")]
                {
                    unsafe extern "C" {
                        fn __android_log_print(
                            prio: i32,
                            tag: *const u8,
                            fmt: *const u8,
                            ...
                        ) -> i32;
                    }
                    let c_err = std::ffi::CString::new("read failed").unwrap_or_default();
                    __android_log_print(
                        6,
                        c"PerryFS".as_ptr().cast(),
                        c"readFileSync: ERROR: %s".as_ptr().cast(),
                        c_err.as_ptr(),
                    );
                }
                // Node's `readFileSync` THROWS for an unreadable path
                // (ENOENT/EACCES/EISDIR/…). Returning an empty string here made
                // callers that try/catch a missing file behave wrongly: e.g.
                // Next.js `loadManifest` wraps an optional manifest read
                // (`subresource-integrity-manifest.json`, absent in most builds)
                // in try/catch and falls back to `{}` on ENOENT — but an empty
                // string slipped past the catch into `JSON.parse('')`, throwing a
                // misleading `SyntaxError: Unexpected end of JSON input`. Surface
                // a Node-shaped fs error instead. This is a real, catchable JS
                // throw (caught by JS try/catch) — NOT the null-pointer segfault
                // the previous empty-string workaround was guarding against.
                crate::exception::throw_core(failure.core_error())
            }
        }
    }
}

// node's readFileSync: the options (a string is the encoding) [[Get]]
// `encoding` (before the path is validated), then `flag` and `flags` for a
// path (a file descriptor reads from its own position); the path or fd. It
// keeps nothing of the program's and calls nothing else: the contents are
// a string for an encoding, a Buffer otherwise.
crate::realm_decl! { "node:fs.readFileSync", effects = { reads(field(arg(1), encoding)); path(arg(0)); reads(field(arg(1), flag)); reads(field(arg(1), flags)); stores(fresh); returns(prim(str) | fresh(Buffer.prototype)) } }
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_fs_read_file_dispatch(path_value: f64, options_value: f64) -> f64 {
    let options_value = validate::validate_string_or_object_options("options", options_value);
    // Read the encoding once, before path validation, preserving option getter order.
    let encoding = read_file_encoding(options_value);
    validate::validate_path_or_fd("path", path_value, "read");
    if let Some(encoding) = encoding {
        let str_ptr = read_file_string_with_options(path_value, options_value, &encoding)
            .unwrap_or_else(|failure| unsafe {
                crate::exception::throw_core(failure.core_error())
            });
        f64::from_bits(crate::value::JSValue::string_ptr(str_ptr).bits())
    } else {
        // Throws on failure (#10452) — never null, so never `undefined`.
        let buf = js_fs_read_file_binary_options(path_value, options_value);
        f64::from_bits(crate::value::JSValue::pointer(buf as *const u8).bits())
    }
}

/// `readFile`'s shared core for the sync, callback and promise forms (#10452):
/// the contents in the selected text encoding or as a Buffer, or the Node-shaped
/// error value to throw, hand to the callback, or reject with.
pub(crate) unsafe fn read_file_value_result(
    path_value: f64,
    options_value: f64,
    encoding: Option<&str>,
) -> Result<f64, crate::error::CoreError> {
    validate::validate_path_or_fd("path", path_value, "read");
    let options_value = validate::validate_string_or_object_options("options", options_value);
    Ok(if let Some(encoding) = encoding {
        let str_ptr = read_file_string_with_options(path_value, options_value, encoding)
            .map_err(|failure| failure.async_core_error())?;
        f64::from_bits(crate::value::JSValue::string_ptr(str_ptr).bits())
    } else {
        let bytes = read_file_bytes_with_options(path_value, options_value)
            .map_err(|failure| failure.async_core_error())?;
        let buf = buffer_from_file_bytes(&bytes);
        f64::from_bits(crate::value::JSValue::pointer(buf as *const u8).bits())
    })
}

/// Write content to a file synchronously
/// Returns 1 on success, 0 on failure
/// Accepts NaN-boxed string values
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_write_file_sync(path_value: f64, content_value: f64) -> i32 {
    js_fs_write_file_sync_options(
        path_value,
        content_value,
        f64::from_bits(crate::value::TAG_UNDEFINED),
    )
}

fn js_string_value(value: f64) -> Option<String> {
    unsafe {
        let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let (ptr, len) = crate::string::str_bytes_from_jsvalue(value, &mut scratch)?;
        if ptr.is_null() {
            return Some(String::new());
        }
        Some(String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len as usize)).into_owned())
    }
}

pub(crate) fn read_file_encoding(options_value: f64) -> Option<String> {
    let value = crate::value::JSValue::from_bits(options_value.to_bits());
    if value.is_undefined() || value.is_null() {
        return None;
    }
    if let Some(enc) = js_string_value(options_value) {
        return (!enc.is_empty()).then_some(enc);
    }
    unsafe {
        let enc = options_field_value(options_value, b"encoding")?;
        let enc_js = crate::value::JSValue::from_bits(enc.bits());
        if enc_js.is_undefined()
            || enc_js.is_null()
            || crate::value::js_is_truthy(f64::from_bits(enc.bits())) == 0
        {
            None
        } else if let Some(text) = js_string_value(f64::from_bits(enc.bits())) {
            Some(text)
        } else {
            let encoding = f64::from_bits(enc.bits());
            let key = crate::builtins::is_key(encoding)
                .then(|| js_string_value(crate::builtins::key_as_text(encoding)))
                .flatten();
            let received = key.map_or(String::new(), |key| format!(". Received {key}"));
            validate::throw_type_error_with_code(
                &format!("The argument 'encoding' is invalid encoding{received}"),
                "ERR_INVALID_ARG_VALUE",
            )
        }
    }
}

/// The open of `readFile`. A `flag` is a string or the bits of open(2).
fn read_file_open_options(options_value: f64) -> fs::OpenOptions {
    let value = crate::value::JSValue::from_bits(options_value.to_bits());
    if value.is_undefined() || value.is_null() || js_string_value(options_value).is_some() {
        return open_options_from_flag_str("r").0;
    }
    let flag = unsafe { options_field_value(options_value, b"flag") };
    let flag = match flag.filter(|flag| !flag.is_null() && !flag.is_undefined()) {
        Some(flag) => {
            let given = f64::from_bits(flag.bits());
            let text = checked_flag(given, "r");
            if flag.is_number() {
                return open_options_from_flags(given).0;
            }
            text
        }
        None => file_options_flag(options_value, "r"),
    };
    open_options_from_flag_str(&flag).0
}

/// A `flag` option that is present. As in node's `stringToFlags`, a value that
/// is neither a string nor an integer throws.
fn checked_flag(flag: f64, default_flag: &str) -> String {
    if let Some(text) = js_string_value(flag) {
        return if text.is_empty() {
            default_flag.to_string()
        } else {
            text
        };
    }
    if crate::value::JSValue::from_bits(flag.to_bits()).is_number() {
        crate::validators::validate_int32(flag, "flags", i32::MIN, i32::MAX);
        return default_flag.to_string();
    }
    crate::validators::throw_invalid_arg_value_inspected("flags", "is invalid", flag)
}

// node writeFileSync: getOptions (encoding, signal), validateBoolean(flush),
// the data a string or ArrayBufferView (never an iterable or a Promise), then
// getValidatedPath / the fd and the open with flag and mode. It calls no
// program function, keeps nothing of the program's and answers undefined.
crate::realm_decl! { "node:fs.writeFileSync", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); coerce(arg(2), ShallowInspect); reads(field(arg(2), encoding)); reads(field(arg(2), signal)); coerce(field(arg(2), signal), ShallowInspect); reads(field(arg(2), flush)); reads(field(arg(2), flag)); reads(field(arg(2), flags)); reads(field(arg(2), mode)); stores(fresh); returns(prim(undefined)) } }
/// Write content to a file synchronously.
/// Returns 1 on success and throws a Node-shaped fs error on failure (#9421).
///
/// The callback and promise forms run the same `write_file_path_or_fd` core.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_write_file_sync_options(
    path_value: f64,
    content_value: f64,
    options_value: f64,
) -> i32 {
    unsafe {
        match write_file_sync_result(path_value, content_value, options_value, "w") {
            Ok(()) => 1,
            // Native fs failures and argument TypeErrors: no program value is consumed.
            Err(err) => crate::exception::throw_open(err),
        }
    }
}

// node appendFileSync: getOptions, then writeFileSync with flag 'a': the
// data a string or ArrayBufferView, the path or fd validated, the open with
// flag and mode. It calls no program function and answers undefined.
/// Append content to a file synchronously.
/// Returns 1 on success and throws a Node-shaped fs error on failure (#9421).
/// Accepts NaN-boxed string values
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_append_file_sync(path_value: f64, content_value: f64) -> i32 {
    js_fs_append_file_sync_options(
        path_value,
        content_value,
        f64::from_bits(crate::value::TAG_UNDEFINED),
    )
}

crate::realm_decl! { "node:fs.appendFileSync", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); coerce(arg(2), ShallowInspect); reads(field(arg(2), encoding)); reads(field(arg(2), signal)); coerce(field(arg(2), signal), ShallowInspect); reads(field(arg(2), flush)); reads(field(arg(2), flag)); reads(field(arg(2), flags)); reads(field(arg(2), mode)); stores(fresh); returns(prim(undefined)) } }
/// Append content to a file synchronously.
/// Returns 1 on success and throws a Node-shaped fs error on failure (#9421).
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_append_file_sync_options(
    path_value: f64,
    content_value: f64,
    options_value: f64,
) -> i32 {
    unsafe {
        match write_file_sync_result(path_value, content_value, options_value, "a") {
            Ok(()) => 1,
            // Native fs failures and argument TypeErrors: no program value is consumed.
            Err(err) => crate::exception::throw_open(err),
        }
    }
}

// node's existsSync: getValidatedPath on the argument (any error is
// `false`), then the existence check; it keeps nothing of the program's
// and calls nothing else. The path text it decodes is its own
// (`stores(fresh)`, as every allocating native declares).
crate::realm_decl! { "node:fs.existsSync", effects = { path(arg(0)); stores(fresh); returns(prim(bool)) } }
/// Check if a file or directory exists
/// Returns 1 if exists, 0 if not
/// Accepts NaN-boxed string path
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_exists_sync(path_value: f64) -> i32 {
    unsafe {
        // A null byte or a file URL that names no path throws in every other call.
        let decoded = crate::exception::catch_js_throw(|| decode_path_value(path_value));
        let Ok(Some(path_str)) = decoded else {
            return 0;
        };

        // #5731/#9941 — a registered embedded file or inferred directory
        // exists for the life of the process; an unresolved `$perryfs/...`
        // path must not fall through to a disk check of the virtual spelling.
        if crate::embedded::metadata(&path_str).is_some() {
            return 1;
        }
        if crate::embedded::is_virtual_path(&path_str) {
            return 0;
        }

        i32::from(
            crate::agent_state::fs::path_exists(&path_str)
                || crate::node_api_host::hooks::ships_absent_path(&path_str),
        )
    }
}

fn parse_mode_string(s: &str) -> Option<u32> {
    u32::from_str_radix(s.trim(), 8)
        .ok()
        .or_else(|| s.parse::<u32>().ok())
}

/// node `parseFileMode(value, name)`: nullish is the default, an octal
/// string or a uint32 is the mode, and anything else throws node's error.
fn parse_file_mode(value: f64, name: &str) -> Option<u32> {
    let jv = crate::value::JSValue::from_bits(value.to_bits());
    if jv.is_undefined() || jv.is_null() {
        return None;
    }
    let Some(s) = string_value(value) else {
        return Some(crate::validators::validate_uint32(value, name));
    };
    if s.is_empty() || !s.bytes().all(|b| matches!(b, b'0'..=b'7')) {
        crate::validators::throw_invalid_arg_value(
            name,
            "must be a 32-bit unsigned integer or an octal string",
            &format!("'{s}'"),
        );
    }
    let octal = s.bytes().fold(0.0, |n, b| n * 8.0 + f64::from(b - b'0'));
    Some(crate::validators::validate_uint32(octal, name))
}

/// node mkdir: a bare number or string is the `mode` argument; an options
/// object carries it as `field_name` (`options.mode`, or `mode` for
/// `fs.promises.mkdir`).
fn mkdir_mode_from_options(options_value: f64, field_name: &str) -> Option<u32> {
    let jv = crate::value::JSValue::from_bits(options_value.to_bits());
    if jv.is_number() || string_value(options_value).is_some() {
        return parse_file_mode(options_value, "mode");
    }
    let mode = unsafe { options_field_value(options_value, b"mode") }?;
    // `mkdirSync`/`mkdir` call `parseFileMode(options.mode, 'options.mode')`
    // without a default, so `null` coalesces to `undefined` and throws;
    // `fs.promises.mkdir` passes `0o777` and keeps the default.
    if mode.is_null() && field_name == "options.mode" {
        crate::validators::validate_uint32(f64::from_bits(crate::value::TAG_UNDEFINED), field_name);
    }
    parse_file_mode(f64::from_bits(mode.bits()), field_name)
}

/// `mode` for a `writeFile` / `appendFile` options argument.
///
/// Unlike `mkdir`, a bare string option here is the ENCODING, not the mode, so
/// only an options *object* can carry `mode`. Returned as the `open(2)` mode:
/// it applies when the file is created and is ignored for an existing one,
/// which is exactly what Node does. #9421.
fn write_mode_from_options(options_value: f64) -> Option<u32> {
    unsafe {
        let mode = options_field_value(options_value, b"mode")?;
        let bits = mode.bits();
        let mode_value = crate::value::JSValue::from_bits(bits);
        let v = f64::from_bits(bits);
        if mode_value.is_number() && v.is_finite() {
            return Some(v as u32);
        }
        if let Some(s) = options_string_field(options_value, b"mode") {
            return parse_mode_string(&s);
        }
    }
    None
}

/// node's `parseFileMode` accepts `options.mode`: nullish (the default), an
/// octal string, or an unsigned 32-bit integer. Anything else is rejected
/// before the first request.
pub(crate) fn write_mode_option_valid(options_value: f64) -> bool {
    let Some(mode) = (unsafe { options_field_value(options_value, b"mode") }) else {
        return true;
    };
    if mode.is_undefined() || mode.is_null() {
        return true;
    }
    if mode.is_number() {
        let n = f64::from_bits(mode.bits());
        return n.fract() == 0.0 && (0.0..=u32::MAX as f64).contains(&n);
    }
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    match crate::string::str_bytes_from_jsvalue(f64::from_bits(mode.bits()), &mut scratch) {
        Some((ptr, len)) if !ptr.is_null() && len > 0 => {
            let bytes = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
            std::str::from_utf8(bytes).is_ok_and(|s| u32::from_str_radix(s, 8).is_ok())
        }
        _ => false,
    }
}

/// Create a directory synchronously (no options: never recursive, so the
/// result is always undefined; codegen discards the status).
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_mkdir_sync(path_value: f64) -> i32 {
    let _ = js_fs_mkdir_sync_options(path_value, f64::from_bits(crate::value::TAG_UNDEFINED));
    1
}

/// The directory node's recursive mkdir creates first, spelled as node's
/// MKDirpSync spells it: the path itself, or a prefix of it cut at a path
/// separator, walking up while the OS parent is missing. None when the path
/// already exists (node returns undefined then). On Windows node gives the
/// resolved path with the verbatim prefix it hands to the system.
fn mkdirp_first_created(path: &std::path::Path) -> Option<String> {
    if fs::path_exists(path) {
        return None;
    }
    #[cfg(windows)]
    let resolved = crate::path::resolve_win32_str(&path.to_string_lossy());
    #[cfg(windows)]
    let path = std::path::Path::new(&resolved);
    #[cfg(windows)]
    let is_sep = |c: &u8| *c == b'/' || *c == b'\\';
    #[cfg(not(windows))]
    let is_sep = |c: &u8| *c == b'/';
    // SAFETY: every slice is the whole path or the path cut just before an
    // ASCII separator, which `from_encoded_bytes_unchecked` allows.
    fn at(b: &[u8]) -> &std::path::Path {
        std::path::Path::new(unsafe { std::ffi::OsStr::from_encoded_bytes_unchecked(b) })
    }
    let mut cur = path.as_os_str().as_encoded_bytes();
    loop {
        let parent_missing = at(cur)
            .parent()
            .is_some_and(|p| !p.as_os_str().is_empty() && !fs::path_exists(p));
        match cur.iter().rposition(is_sep) {
            Some(i) if i > 0 && parent_missing => cur = &cur[..i],
            _ => break,
        }
    }
    let first = at(cur).to_string_lossy();
    #[cfg(windows)]
    let first = crate::path::win32_to_namespaced_path(&first);
    Some(first.into())
}

/// `Ok(Some(path))`: recursive mkdir created `path` first (node's return
/// value); `Ok(None)`: undefined.
pub(crate) unsafe fn js_fs_mkdir_result(
    path_value: f64,
    options_value: f64,
    mode_field_name: &str,
) -> Result<Option<String>, crate::error::CoreError> {
    validate::validate_path("path", path_value);
    validate::validate_mkdir_options(options_value);
    let path_str = match decode_path_value(path_value) {
        Some(s) => s,
        None => validate::throw_invalid_path_arg("path", path_value),
    };
    let recursive = options_bool_field(options_value, b"recursive");
    #[cfg(unix)]
    let mode = mkdir_mode_from_options(options_value, mode_field_name);
    // Without a mode to give, the option is still validated.
    #[cfg(not(unix))]
    mkdir_mode_from_options(options_value, mode_field_name);
    let first = if recursive {
        mkdirp_first_created(path_str.as_path())
    } else {
        None
    };
    // `mkdir(2)` takes the mode, so the umask applies and every directory a
    // recursive call creates gets it; an existing directory keeps its own.
    let mut builder = fs::DirBuilder::new();
    builder.recursive(recursive);
    #[cfg(unix)]
    if let Some(mode) = mode {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(mode & 0o7777);
    }
    match builder.create(crate::agent_state::os_path(path_str.as_path())) {
        Ok(()) => Ok(first),
        Err(err) => {
            // The file is not the path itself but one of its parents.
            let below_file = first.is_some() && err.kind() == std::io::ErrorKind::AlreadyExists;
            let err = match below_file {
                true => std::io::ErrorKind::NotADirectory.into(),
                false => err,
            };
            Err(fs_error(&err, "mkdir", &path_str))
        }
    }
}

/// The JS value of a mkdir result: the first created directory or undefined.
pub(crate) fn mkdir_result_value(first: Option<String>) -> f64 {
    match first {
        Some(p) => dir_glob_watch::string_value(p.as_bytes()),
        None => f64::from_bits(crate::value::TAG_UNDEFINED),
    }
}

// node mkdirSync: getValidatedPath, then `recursive` (validateBoolean: a
// non-boolean is ERR_INVALID_ARG_TYPE with its inspected value) and `mode`.
crate::realm_decl! { "node:fs.mkdirSync", effects = { path(arg(0)); reads(field(arg(1), recursive)); reads(field(arg(1), mode)); coerce(field(arg(1), recursive), ShallowInspect); stores(fresh); returns(prim(undefined) | prim(str)) } }
/// `fs.mkdirSync(path, options)`: undefined, or with `recursive` the first
/// directory created.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_mkdir_sync_options(path_value: f64, options_value: f64) -> f64 {
    unsafe {
        match js_fs_mkdir_result(path_value, options_value, "options.mode") {
            Ok(first) => mkdir_result_value(first),
            Err(err) => crate::exception::throw_core(err),
        }
    }
}

/// Check if a path is a directory.
/// Returns 1 if directory, 0 if not (or error).
/// Accepts NaN-boxed string path.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_is_directory(path_value: f64) -> i32 {
    unsafe {
        let path_str = match decode_path_value(path_value) {
            Some(s) => s,
            None => return 0,
        };

        if crate::agent_state::fs::is_dir(&path_str) {
            1
        } else {
            0
        }
    }
}

pub(crate) unsafe fn js_fs_unlink_result(path_value: f64) -> Result<(), crate::error::CoreError> {
    validate::validate_path("path", path_value);
    let path_str = match decode_path_value(path_value) {
        Some(s) => s,
        None => return Ok(()),
    };

    match fs::remove_file(&path_str) {
        Ok(_) => Ok(()),
        Err(err) => Err(fs_error(&err, "unlink", &path_str)),
    }
}

// node unlinkSync: getValidatedPath, then the unlink.
crate::realm_decl! { "node:fs.unlinkSync", effects = { path(arg(0)); stores(fresh); returns(prim(undefined)) } }
/// Remove a file synchronously.
/// Returns 1 on success and throws a Node-shaped fs error on failure.
/// Accepts NaN-boxed string path.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_unlink_sync(path_value: f64) -> i32 {
    unsafe {
        match js_fs_unlink_result(path_value) {
            Ok(()) => 1,
            Err(err_val) => {
                crate::exception::throw_core(err_val);
            }
        }
    }
}

/// Shared `chmod` op. On failure builds a Node-shaped fs error
/// (`code`/`syscall: "chmod"`/`path`) so the sync FFI can throw and the
/// callback/promise wrappers can surface the same error (#2746).
pub(crate) unsafe fn js_fs_chmod_result(
    path_value: f64,
    mode: f64,
) -> Result<(), crate::error::CoreError> {
    // #2013: path-only validation. Mode coercion goes through Node's
    // `parseFileMode` which throws ERR_INVALID_ARG_VALUE (not the
    // ERR_INVALID_ARG_TYPE / ERR_OUT_OF_RANGE shape `validate_int32`
    // emits) — left as a follow-up to keep the diff small.
    crate::fs::validate::validate_path("path", path_value);
    let path_str = match decode_path_value(path_value) {
        Some(s) => s,
        None => return Ok(()),
    };

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = fs::Permissions::from_mode(mode as u32);
        match fs::set_permissions(&path_str, perms) {
            Ok(_) => Ok(()),
            Err(err) => Err(fs_error(&err, "chmod", &path_str)),
        }
    }
    // Windows has one such bit: a file that nobody may write.
    #[cfg(windows)]
    {
        fs::metadata(&path_str)
            .and_then(|meta| {
                let mut permissions = meta.permissions();
                permissions.set_readonly(mode as u32 & 0o200 == 0);
                fs::set_permissions(&path_str, permissions)
            })
            .map_err(|err| fs_error(&err, "chmod", &path_str))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (path_str, mode);
        Ok(())
    }
}

// node chmodSync: getValidatedPath, parseFileMode, the chmod.
crate::realm_decl! { "node:fs.chmodSync", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); stores(fresh); returns(prim(undefined)) } }
/// Change file permissions (POSIX mode bits). Accepts NaN-boxed string path + numeric mode (e.g. 0o755).
/// Returns 1 on success and throws a Node-shaped fs error on failure.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_chmod_sync(path_value: f64, mode: f64) -> i32 {
    unsafe {
        match js_fs_chmod_result(path_value, mode) {
            Ok(()) => 1,
            Err(err_val) => crate::exception::throw_core(err_val),
        }
    }
}

/// Read a file synchronously as binary and return a Buffer (binary-safe, works for PNG etc.)
/// Returns a *mut BufferHeader on success and throws a Node-shaped fs error on
/// failure, like the string form (#10452). Accepts NaN-boxed string path.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_fs_read_file_binary(
    path_value: f64,
) -> *mut crate::buffer::BufferHeader {
    js_fs_read_file_binary_options(path_value, f64::from_bits(crate::value::TAG_UNDEFINED))
}

#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_fs_read_file_binary_options(
    path_value: f64,
    options_value: f64,
) -> *mut crate::buffer::BufferHeader {
    validate::validate_path_or_fd("path", path_value, "read");
    let options_value = validate::validate_string_or_object_options("options", options_value);
    unsafe {
        match read_file_bytes_with_options(path_value, options_value) {
            Ok(bytes) => buffer_from_file_bytes(&bytes),
            Err(failure) => crate::exception::throw_core(failure.core_error()),
        }
    }
}

/// A fresh Buffer holding `bytes`, independent of its storage placement.
unsafe fn buffer_from_file_bytes(bytes: &[u8]) -> *mut crate::buffer::BufferHeader {
    crate::value::JSValue::from_bits(
        crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::Buffer, bytes).to_bits(),
    )
    .as_pointer::<crate::buffer::BufferHeader>()
    .cast_mut()
}

/// Recursively remove a directory or file.
/// Returns 1 on success, 0 on failure.
/// Accepts NaN-boxed string path.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_rm_recursive(path_value: f64) -> i32 {
    js_fs_rm_recursive_options(path_value, f64::from_bits(crate::value::TAG_UNDEFINED))
}

/// Shared `fs.rm` op. Reports Node-shaped removal failures (#2747):
/// missing-path → `ENOENT`/`syscall: "lstat"` (unless `{ force: true }`),
/// a non-recursive directory → `ERR_FS_EISDIR`/`syscall: "rm"`, and underlying
/// `remove_*` errors with their errno. Preserves `{ force: true }` missing-path
/// success.
pub(crate) unsafe fn js_fs_rm_result(
    path_value: f64,
    options_value: f64,
) -> Result<(), crate::error::CoreError> {
    use std::path::Path;

    validate::validate_path("path", path_value);
    validate::validate_object_options("options", options_value);
    let path_str = match decode_path_value(path_value) {
        Some(s) => s,
        None => return Ok(()),
    };
    let force = options_bool_field(options_value, b"force");

    let p = Path::new(&path_str);
    let meta = match fs::symlink_metadata(p) {
        Ok(meta) => meta,
        Err(err) => {
            return if force {
                Ok(())
            } else {
                Err(fs_error(&err, "lstat", &path_str))
            };
        }
    };
    let ft = meta.file_type();
    if ft.is_dir() {
        let recursive = options_bool_field(options_value, b"recursive");
        if recursive {
            match fs::remove_dir_all(&path_str) {
                Ok(_) => Ok(()),
                Err(err) => Err(fs_error(&err, "rm", &path_str)),
            }
        } else {
            // Node refuses to remove a directory without `recursive: true`,
            // surfacing a custom `ERR_FS_EISDIR` (not a raw errno).
            Err(build_eisdir_rm_error(&path_str))
        }
    } else {
        match fs::remove_file(&path_str) {
            Ok(_) => Ok(()),
            Err(err) => Err(fs_error(&err, "unlink", &path_str)),
        }
    }
}

// node rmSync: getValidatedPath, then the options object (validateObject:
// a non-object is ERR_INVALID_ARG_TYPE with its inspected value), `force`
// and `recursive`.
crate::realm_decl! { "node:fs.rmSync", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); reads(field(arg(1), force)); reads(field(arg(1), recursive)); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_rm_recursive_options(path_value: f64, options_value: f64) -> i32 {
    unsafe {
        match js_fs_rm_result(path_value, options_value) {
            Ok(()) => 1,
            Err(err_val) => crate::exception::throw_core(err_val),
        }
    }
}

/// Build Node's `ERR_FS_EISDIR` error for `fs.rm` on a directory without
/// `recursive: true`. Node sets `code: "ERR_FS_EISDIR"`, `syscall: "rm"`, and
/// `path`.
unsafe fn build_eisdir_rm_error(path: &str) -> crate::error::CoreError {
    let msg = format!("Path is a directory: rm returned EISDIR (is a directory) {path}");
    let msg_ptr = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::node_submodules::register_error_code_pub(msg_ptr, "ERR_FS_EISDIR");
    crate::node_submodules::register_error_syscall(msg_ptr, "rm");
    crate::node_submodules::register_error_path(msg_ptr, path.to_string());
    crate::error::CoreError::error(msg_ptr)
}

// node chownSync: getValidatedPath, uid and gid validated, the chown; it calls no program function.
crate::realm_decl! { "node:fs.chownSync", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); coerce(arg(2), ShallowInspect); stores(fresh); returns(prim(undefined)) } }
/// `fs.chownSync(path, uid, gid)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_chown_sync(path_value: f64, uid_value: f64, gid_value: f64) -> i32 {
    crate::fs::validate::validate_path("path", path_value);
    crate::fs::validate::validate_int32(uid_value, "uid", -1, u32::MAX as i64);
    crate::fs::validate::validate_int32(gid_value, "gid", -1, u32::MAX as i64);
    unsafe {
        match js_fs_chown_result(path_value, uid_value, gid_value, true) {
            Ok(()) => 1,
            Err(err_val) => crate::exception::throw_core(err_val),
        }
    }
}

// node lchownSync: getValidatedPath, uid and gid validated, the lchown; it calls no program function.
crate::realm_decl! { "node:fs.lchownSync", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); coerce(arg(2), ShallowInspect); stores(fresh); returns(prim(undefined)) } }
/// `fs.lchownSync(path, uid, gid)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_lchown_sync(path_value: f64, uid_value: f64, gid_value: f64) -> i32 {
    crate::fs::validate::validate_path("path", path_value);
    crate::fs::validate::validate_int32(uid_value, "uid", -1, u32::MAX as i64);
    crate::fs::validate::validate_int32(gid_value, "gid", -1, u32::MAX as i64);
    unsafe {
        match js_fs_chown_result(path_value, uid_value, gid_value, false) {
            Ok(()) => 1,
            Err(err_val) => crate::exception::throw_core(err_val),
        }
    }
}

/// `fs.lchmodSync(path, mode)` — chmod a symlink itself (not its target).
/// Implemented via `lchmod(2)` on macOS/BSD. On Linux, Node exposes the
/// `fs.lchmodSync` property with value `undefined`, so attempted calls throw a
/// plain TypeError before argument validation.
pub(crate) fn lchmod_is_callable_on_this_platform() -> bool {
    cfg!(all(
        unix,
        any(
            target_os = "macos",
            target_os = "ios",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd",
            target_os = "dragonfly"
        )
    ))
}

fn throw_plain_type_error(message: &str) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

/// Shared `lchmod` op (macOS/BSD only). On failure builds a Node-shaped fs
/// error carrying the real errno and `syscall: "open"` (#2746). Callers must
/// have already verified `lchmod_is_callable_on_this_platform()`.
pub(crate) unsafe fn js_fs_lchmod_result(
    path_value: f64,
    mode: f64,
) -> Result<(), crate::error::CoreError> {
    #[cfg(all(
        unix,
        any(
            target_os = "macos",
            target_os = "ios",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd",
            target_os = "dragonfly"
        )
    ))]
    {
        // `libc` 0.2 doesn't expose `lchmod` uniformly across BSD targets,
        // so declare it directly. Signature matches POSIX:
        //   int lchmod(const char *path, mode_t mode);
        unsafe extern "C" {
            fn lchmod(path: *const libc::c_char, mode: libc::mode_t) -> libc::c_int;
        }
        let Some(path_str) = decode_path_value(path_value) else {
            return Ok(());
        };
        let Some(c_path) = path_str.os_c_string() else {
            return Ok(());
        };
        let rc = lchmod(c_path.as_ptr(), mode as libc::mode_t);
        if rc == 0 {
            Ok(())
        } else {
            Err(fs_error(
                &std::io::Error::last_os_error(),
                "open",
                &path_str,
            ))
        }
    }
    #[cfg(all(
        unix,
        not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd",
            target_os = "dragonfly"
        ))
    ))]
    {
        let _ = (path_value, mode);
        unreachable!("unsupported lchmod platforms throw before syscall dispatch")
    }
    #[cfg(not(unix))]
    {
        let _ = (path_value, mode);
        unreachable!("unsupported lchmod platforms throw before syscall dispatch")
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_fs_lchmod_sync(path_value: f64, mode: f64) -> i32 {
    // Mode range validation is deliberately not done here: Node opens the
    // path first, so a bad-path call surfaces ENOENT before mode validation
    // would fire. Validating mode here would deviate from Node ordering on
    // paths that don't exist. The mode-validation gap on existing paths is
    // a separate follow-up.
    if !lchmod_is_callable_on_this_platform() {
        let _ = (path_value, mode);
        throw_plain_type_error("fs.lchmodSync is not a function");
    }
    crate::fs::validate::validate_path("path", path_value);
    unsafe {
        match js_fs_lchmod_result(path_value, mode) {
            Ok(()) => 1,
            Err(err_val) => crate::exception::throw_core(err_val),
        }
    }
}

/// Shared `chown`/`lchown` op. On syscall failure builds a Node-shaped fs
/// error carrying the real errno and `syscall: "chown"`/`"lchown"` (#2746).
pub(crate) unsafe fn js_fs_chown_result(
    path_value: f64,
    uid_value: f64,
    gid_value: f64,
    follow: bool,
) -> Result<(), crate::error::CoreError> {
    crate::fs::validate::validate_path("path", path_value);
    crate::fs::validate::validate_int32(uid_value, "uid", -1, u32::MAX as i64);
    crate::fs::validate::validate_int32(gid_value, "gid", -1, u32::MAX as i64);
    #[cfg(unix)]
    {
        let Some(path_str) = decode_path_value(path_value) else {
            return Ok(());
        };
        let Some(c_path) = path_str.os_c_string() else {
            return Ok(());
        };
        let uid = uid_value as libc::uid_t;
        let gid = gid_value as libc::gid_t;
        let rc = if follow {
            libc::chown(c_path.as_ptr(), uid, gid)
        } else {
            libc::lchown(c_path.as_ptr(), uid, gid)
        };
        if rc == 0 {
            Ok(())
        } else {
            let syscall = if follow { "chown" } else { "lchown" };
            Err(fs_error(
                &std::io::Error::last_os_error(),
                syscall,
                &path_str,
            ))
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (path_value, uid_value, gid_value, follow);
        Ok(())
    }
}

/// Helper: decode a NaN-boxed PathLike (string / Buffer / file: URL) into an
/// owned [`FsPath`]. Returns `None` if the value is not a recognized path form
/// or a string's bytes are not valid UTF-8. A Buffer's bytes are kept as they are.
///
/// Always owns — previous revisions returned `&str` and used `Box::leak` for
/// the Buffer/URL paths, which leaked memory on every fs call with those
/// argument shapes. The extra allocation is negligible next to the syscall
/// cost that follows.
pub(crate) unsafe fn decode_path_value(path_value: f64) -> Option<FsPath> {
    decode_path_value_named(path_value, "path")
}

pub(crate) unsafe fn decode_path_value_named(path_value: f64, arg_name: &str) -> Option<FsPath> {
    fn reject_null_bytes(path: FsPath, arg_name: &str) -> FsPath {
        if path.as_path().as_os_str().as_encoded_bytes().contains(&0) {
            validate::throw_invalid_path_arg_value(arg_name, &path);
        }
        path
    }

    let jsval = crate::value::JSValue::from_bits(path_value.to_bits());
    // #1781: a path <= 5 bytes ("a.ts", "x", ".", "..", "/tmp") is an
    // inline SSO value that `is_string()` (STRING_TAG-only) misses,
    // so short relative paths silently decoded to None. Read the inline
    // bytes directly.
    if jsval.is_short_string() {
        let mut buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let n = jsval.short_string_to_buf(&mut buf);
        return std::str::from_utf8(&buf[..n])
            .ok()
            .map(|s| reject_null_bytes(FsPath::from_text(s.to_string()), arg_name));
    }
    if jsval.is_string() {
        let path_ptr = jsval.as_string_ptr();
        if path_ptr.is_null() {
            return None;
        }
        let len = (*path_ptr).byte_len as usize;
        let data_ptr = (path_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        let path_bytes = std::slice::from_raw_parts(data_ptr, len);
        return std::str::from_utf8(path_bytes)
            .ok()
            .map(|s| reject_null_bytes(FsPath::from_text(s.to_string()), arg_name));
    }
    if crate::buffer::js_buffer_is_buffer(path_value.to_bits() as i64) == 1 {
        let buf = buffer_ptr_from_value(path_value);
        if buf.is_null() {
            return None;
        }
        let path = crate::buffer::bytes::no_gc(|scope| {
            crate::buffer::bytes::bytes(crate::value::js_nanbox_pointer(buf as i64), scope)
                .ok()
                .map(FsPath::from_bytes)
        });
        return path.map(|p| reject_null_bytes(p, arg_name));
    }
    if jsval.is_pointer() {
        let obj = jsval.as_pointer::<crate::object::ObjectHeader>();
        if obj.is_null() {
            return None;
        }
        let protocol = crate::url::href::component_of(
            obj as *mut crate::object::ObjectHeader,
            crate::url::href::Component::Protocol,
        );
        if protocol != "file:" {
            return None;
        }
        return Some(reject_null_bytes(
            FsPath::from_text(crate::url_hooks::file_url_to_path_string(path_value)),
            arg_name,
        ));
    }
    None
}

fn string_value(value: f64) -> Option<String> {
    // Both string representations (heap `STRING_TAG` and inline
    // `SHORT_STRING_TAG`); `None` for anything that is not a string.
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let (ptr, len) = crate::string::str_bytes_from_jsvalue(value, &mut scratch)?;
    if ptr.is_null() {
        return None;
    }
    unsafe {
        Some(String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len as usize)).into_owned())
    }
}

fn file_options_flag(options_value: f64, default_flag: &str) -> String {
    unsafe {
        options_string_field(options_value, b"flag")
            .or_else(|| options_string_field(options_value, b"flags"))
            .filter(|flag| !flag.is_empty())
            .unwrap_or_else(|| default_flag.to_string())
    }
}

/// The open of `writeFile` and `appendFile`. A `flag` is read as `open` reads
/// it, a string or the bits of open(2); a falsy one is `default_flag`.
fn open_file_for_write(
    path: impl AsRef<std::path::Path>,
    options_value: f64,
    default_flag: &str,
) -> std::io::Result<fs::File> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options_value);
    let mode = write_mode_from_options(options.get_nanbox_f64());
    let (mut open, _) = match given_flag(options.get_nanbox_f64()) {
        Some(flag) => {
            require_open_flag(flag);
            open_options_from_flags(flag)
        }
        None => open_options_from_flag_str(default_flag),
    };
    apply_open_mode(&mut open, mode);
    fs::open_with(&mut open, path)
}

/// The `flag` option of a whole-file operation; a falsy one is the default.
pub(crate) fn given_flag(options_value: f64) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options_value);
    let given = |name: &[u8]| {
        unsafe { options_field_value(options.get_nanbox_f64(), name) }
            .map(|flag| f64::from_bits(flag.bits()))
            .filter(|flag| crate::value::js_is_truthy(*flag) != 0)
    };
    given(b"flag").or_else(|| given(b"flags"))
}

/// Throws, as node's `stringToFlags`, for a flag `open` does not know.
pub(crate) fn require_open_flag(flag: f64) {
    if js_string_value(flag).is_some_and(|text| !is_open_flag(&text)) {
        crate::validators::throw_invalid_arg_value_inspected("flags", "is invalid", flag);
    }
    checked_flag(flag, "r");
}

/// The strings node's `stringToFlags` knows.
fn is_open_flag(flag: &str) -> bool {
    matches!(
        flag.strip_suffix('+').unwrap_or(flag),
        "r" | "rs" | "sr" | "w" | "wx" | "xw" | "a" | "ax" | "xa" | "as" | "sa"
    )
}

/// Core `rename` op. Returns `Ok(())` on success or a NaN-boxed Node-shaped
/// fs error (with `code`/`syscall`/`path`/`dest`) on failure. Shared by the
/// sync FFI (which throws), the callback wrapper, and the promise thunk so
/// destination-side failures (#2735) are no longer silently dropped.
pub(crate) unsafe fn js_fs_rename_result(
    from_value: f64,
    to_value: f64,
) -> Result<(), crate::error::CoreError> {
    crate::fs::validate::validate_path("oldPath", from_value);
    crate::fs::validate::validate_path("newPath", to_value);
    let from = match decode_path_value(from_value) {
        Some(s) => s,
        None => return Ok(()),
    };
    let to = match decode_path_value(to_value) {
        Some(s) => s,
        None => return Ok(()),
    };
    match fs::rename(&from, &to) {
        Ok(_) => Ok(()),
        Err(err) => Err(fs_error_with_dest(&err, "rename", &from, &to)),
    }
}

// node renameSync: getValidatedPath on both paths, the rename.
crate::realm_decl! { "node:fs.renameSync", effects = { path(arg(0)); path(arg(1)); stores(fresh); returns(prim(undefined)) } }
/// `fs.renameSync(from, to)` — returns 1 on success, throws on failure.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_rename_sync(from_value: f64, to_value: f64) -> i32 {
    unsafe {
        match js_fs_rename_result(from_value, to_value) {
            Ok(()) => 1,
            Err(err_val) => crate::exception::throw_core(err_val),
        }
    }
}

/// `fs.copyFileSync(from, to)` — returns 1 on success, 0 on failure.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_copy_file_sync(from_value: f64, to_value: f64) -> i32 {
    js_fs_copy_file_sync_flags(
        from_value,
        to_value,
        f64::from_bits(crate::value::TAG_UNDEFINED),
    )
}

/// Core `copyFile` op. Returns `Ok(())` or a NaN-boxed Node-shaped fs error
/// with `code`/`syscall: "copyfile"`/`path`/`dest`. Preserves the explicit
/// `COPYFILE_EXCL` destination-exists `EEXIST` case while also surfacing
/// generic copy failures such as a missing source or destination parent
/// (#2737).
pub(crate) unsafe fn js_fs_copy_file_result(
    from_value: f64,
    to_value: f64,
    flags_value: f64,
) -> Result<(), crate::error::CoreError> {
    crate::fs::validate::validate_path("src", from_value);
    crate::fs::validate::validate_path("dest", to_value);
    let flags_jv = crate::value::JSValue::from_bits(flags_value.to_bits());
    if !flags_jv.is_undefined() {
        crate::fs::validate::validate_fs_mode(flags_value);
    }
    let from = match decode_path_value(from_value) {
        Some(s) => s,
        None => return Ok(()),
    };
    let to = match decode_path_value(to_value) {
        Some(s) => s,
        None => return Ok(()),
    };
    let excl = flags_value.is_finite() && (flags_value as i64 & 1) == 1;
    if excl && crate::agent_state::fs::path_exists(&to) {
        // Node: `EEXIST: file already exists, copyfile '<src>' -> '<dst>'`.
        let err = std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "destination already exists",
        );
        return Err(fs_error_with_dest(&err, "copyfile", &from, &to));
    }
    match fs::copy(&from, &to) {
        Ok(_) => Ok(()),
        Err(err) => Err(fs_error_with_dest(&err, "copyfile", &from, &to)),
    }
}

// node copyFileSync: getValidatedPath on src and dest, the mode, the copy.
crate::realm_decl! { "node:fs.copyFileSync", effects = { path(arg(0)); path(arg(1)); coerce(arg(2), ShallowInspect); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_copy_file_sync_flags(
    from_value: f64,
    to_value: f64,
    flags_value: f64,
) -> i32 {
    unsafe {
        match js_fs_copy_file_result(from_value, to_value, flags_value) {
            Ok(()) => 1,
            Err(err_val) => crate::exception::throw_core(err_val),
        }
    }
}

/// Shared `fs.access` op. On a failed existence or mode check builds a
/// Node-shaped fs error carrying the real errno and `syscall: "access"`
/// (#2748). Returns `Ok(())` when the access check passes.
pub(crate) unsafe fn js_fs_access_result(
    path_value: f64,
    mode_value: f64,
) -> Result<(), crate::error::CoreError> {
    validate::validate_path("path", path_value);
    validate::validate_fs_mode(mode_value);
    let path_str = match decode_path_value(path_value) {
        Some(s) => s,
        None => return Ok(()),
    };
    let mode = if mode_value.is_finite() {
        mode_value as i32
    } else {
        0
    };
    #[cfg(unix)]
    {
        let Some(c_path) = path_str.os_c_string() else {
            return Ok(());
        };
        if libc::access(c_path.as_ptr(), mode) == 0 {
            Ok(())
        } else {
            Err(fs_error(
                &std::io::Error::last_os_error(),
                "access",
                &path_str,
            ))
        }
    }
    #[cfg(not(unix))]
    {
        const W_OK: i32 = 2;
        const ERROR_ACCESS_DENIED: i32 = 5;
        fs::metadata(&path_str)
            .and_then(|meta| {
                let denied = cfg!(windows)
                    && mode & W_OK != 0
                    && meta.is_file()
                    && meta.permissions().readonly();
                match denied {
                    true => Err(std::io::Error::from_raw_os_error(ERROR_ACCESS_DENIED)),
                    false => Ok(()),
                }
            })
            .map_err(|err| fs_error(&err, "access", &path_str))
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_fs_access_sync_mode(path_value: f64, mode_value: f64) -> i32 {
    unsafe {
        match js_fs_access_result(path_value, mode_value) {
            Ok(()) => 1,
            Err(_) => 0,
        }
    }
}

fn fs_encoding_option(options_value: f64) -> Option<String> {
    let value = crate::value::JSValue::from_bits(options_value.to_bits());
    if value.is_undefined() || value.is_null() {
        return None;
    }
    if let Some(s) = js_string_value(options_value) {
        return Some(s);
    }
    unsafe { options_string_field(options_value, b"encoding") }
}

fn encoded_string_ptr(bytes: &[u8], encoding: &str) -> *mut StringHeader {
    // An OS name need not be UTF-8, so every encoding goes through the Buffer
    // decoder: a string built from the raw bytes would be malformed.
    let tag = match encoding {
        "hex" => 1,
        "base64" => 2,
        "base64url" => 3,
        "latin1" | "binary" => 4,
        "ascii" => 5,
        "utf16le" | "utf-16le" | "ucs2" | "ucs-2" => 6,
        _ => 0,
    };
    crate::buffer::decode_bytes_to_string(bytes, tag)
        .unwrap_or_else(|crate::buffer::StringTooLong| crate::string::throw_string_too_long())
}

/// `fs::canonicalize` in the spelling Node shows and module keys have: without
/// the verbatim prefix that it gives every path on Windows.
pub(crate) fn real_path(path: impl AsRef<std::path::Path>) -> std::io::Result<std::path::PathBuf> {
    let real = fs::canonicalize(path)?;
    #[cfg(windows)]
    {
        let text = real.to_string_lossy();
        Ok(perry_abi::source_path::without_verbatim_prefix(&text)
            .into_owned()
            .into())
    }
    #[cfg(not(windows))]
    Ok(real)
}

/// The step at which Node's walk along `path` fails: its `lstat` of the first
/// component that is not there, or its `stat` of a link that leads nowhere.
fn realpath_failure(path: &str) -> Option<(std::io::Error, &'static str, String)> {
    #[cfg(windows)]
    let path = &crate::path::resolve_win32_str(path);
    let whole = std::path::absolute(crate::agent_state::os_path_str(path)).ok()?;
    let mut walked = std::path::PathBuf::new();
    for component in whole.components() {
        match component {
            std::path::Component::ParentDir => {
                walked.pop();
                continue;
            }
            _ => walked.push(component),
        }
        if let std::path::Component::Prefix(_) = component {
            continue;
        }
        let failed = |err, syscall| Some((err, syscall, walked.to_string_lossy().into_owned()));
        match std::fs::symlink_metadata(&walked) {
            Err(err) => return failed(err, "lstat"),
            Ok(meta) if meta.is_symlink() => match std::fs::metadata(&walked) {
                Err(err) => return failed(err, "stat"),
                Ok(_) => walked = real_path(&walked).ok()?,
            },
            Ok(_) => {}
        }
    }
    None
}

fn realpath_bytes_result(
    path_value: f64,
    syscall: &'static str,
) -> Result<Vec<u8>, crate::error::CoreError> {
    unsafe {
        let path_str = match decode_path_value_named(path_value, "path") {
            Some(s) => s,
            None => validate::throw_invalid_path_arg("path", path_value),
        };
        match real_path(&path_str) {
            #[cfg(not(windows))]
            Ok(p) => Ok(p.into_os_string().into_encoded_bytes()),
            #[cfg(windows)]
            Ok(p) => Ok(p.to_string_lossy().as_bytes().to_vec()),
            Err(err) => {
                let step = (syscall == "lstat").then(|| realpath_failure(&path_str));
                Err(match step.flatten() {
                    Some((err, syscall, path)) => fs_error(&err, syscall, &path),
                    None => fs_error(&err, syscall, &path_str),
                })
            }
        }
    }
}

fn realpath_value_result(
    path_value: f64,
    options_value: f64,
    syscall: &'static str,
) -> Result<f64, crate::error::CoreError> {
    let bytes = realpath_bytes_result(path_value, syscall)?;
    if fs_encoding_option(options_value).as_deref() == Some("buffer") {
        return Ok(buffer_value_from_bytes(&bytes));
    }
    let enc = fs_encoding_option(options_value).unwrap_or_else(|| "utf8".to_string());
    let s = encoded_string_ptr(&bytes, &enc);
    Ok(f64::from_bits(crate::value::JSValue::string_ptr(s).bits()))
}

/// `fs.realpathSync(path)` — returns raw *mut StringHeader i64.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_realpath_sync(path_value: f64) -> i64 {
    js_fs_realpath_sync_options(path_value, f64::from_bits(crate::value::TAG_UNDEFINED))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_fs_realpath_sync_options(path_value: f64, options_value: f64) -> i64 {
    validate::validate_path("path", path_value);
    let options_value = validate::validate_string_or_object_options("options", options_value);
    let bytes = match realpath_bytes_result(path_value, "lstat") {
        Ok(bytes) => bytes,
        Err(err) => crate::exception::throw_core(err),
    };
    let enc = fs_encoding_option(options_value).unwrap_or_else(|| "utf8".to_string());
    encoded_string_ptr(&bytes, &enc) as i64
}

// The path; the options (a string is the encoding) [[Get]] `encoding`; the
// result is a string, or a Buffer for `encoding: "buffer"`.
crate::realm_decl! { "node:fs.realpathSync", effects = { path(arg(0)); reads(field(arg(1), encoding)); stores(fresh); returns(prim(str) | fresh(Buffer.prototype)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_realpath_dispatch(path_value: f64, options_value: f64) -> f64 {
    validate::validate_path("path", path_value);
    let options_value = validate::validate_string_or_object_options("options", options_value);
    match realpath_value_result(path_value, options_value, "lstat") {
        Ok(value) => value,
        Err(err) => crate::exception::throw_core(err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_fs_realpath_promises_dispatch(path_value: f64, options_value: f64) -> f64 {
    validate::validate_path("path", path_value);
    let options_value = validate::validate_string_or_object_options("options", options_value);
    match realpath_value_result(path_value, options_value, "realpath") {
        Ok(value) => value,
        Err(err) => crate::exception::throw_core(err),
    }
}

pub(crate) fn js_fs_realpath_value_result(
    path_value: f64,
    options_value: f64,
    syscall: &'static str,
) -> Result<f64, crate::error::CoreError> {
    validate::validate_path("path", path_value);
    let options_value = validate::validate_string_or_object_options("options", options_value);
    realpath_value_result(path_value, options_value, syscall)
}

/// `fs.mkdtempSync(prefix)` — creates a unique temp directory whose
/// name starts with `prefix`. Returns raw *mut StringHeader i64 with
/// the created path.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_mkdtemp_sync(prefix_value: f64) -> i64 {
    js_fs_mkdtemp_sync_options(prefix_value, f64::from_bits(crate::value::TAG_UNDEFINED))
}

pub(crate) fn mkdtemp_bytes_result(prefix_value: f64) -> Result<Vec<u8>, crate::error::CoreError> {
    use rand::distr::{Alphanumeric, SampleString};

    let Some(prefix) = (unsafe { decode_path_value_named(prefix_value, "prefix") }) else {
        validate::throw_invalid_path_arg("prefix", prefix_value)
    };
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    // mkdtemp(3) creates the directory for its owner only.
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    let mut attempts = 0;
    loop {
        // Six characters, as mkdtemp(3) appends: a longer suffix takes a Unix
        // socket path under the directory past `sun_path` (104 bytes on macOS).
        let suffix = Alphanumeric.sample_string(&mut rand::rng(), 6);
        let mut candidate = prefix.as_path().as_os_str().to_owned();
        candidate.push(suffix);
        attempts += 1;
        match builder.create(crate::agent_state::os_path(candidate.as_ref())) {
            Ok(()) => return Ok(candidate.into_encoded_bytes()),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists && attempts < 64 => {}
            // Node's error names the template, not the candidate.
            Err(err) => {
                let template = format!("{prefix}XXXXXX");
                return Err(unsafe { fs_error(&err, "mkdtemp", &template) });
            }
        }
    }
}

mod mkdtemp_disposable;
pub(crate) use mkdtemp_disposable::*;

#[unsafe(no_mangle)]
pub extern "C" fn js_fs_mkdtemp_disposable_sync(prefix_value: f64, options_value: f64) -> f64 {
    js_fs_mkdtemp_disposable_object(prefix_value, options_value, false)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_fs_mkdtemp_sync_options(prefix_value: f64, options_value: f64) -> i64 {
    validate::validate_path("prefix", prefix_value);
    let options_value = validate::validate_string_or_object_options("options", options_value);
    let bytes = match mkdtemp_bytes_result(prefix_value) {
        Ok(bytes) => bytes,
        Err(err) => crate::exception::throw_core(err),
    };
    let enc = fs_encoding_option(options_value).unwrap_or_else(|| "utf8".to_string());
    encoded_string_ptr(&bytes, &enc) as i64
}

// The prefix path; the options (a string is the encoding) [[Get]]
// `encoding`; the result is a string, or a Buffer for `encoding: "buffer"`.
crate::realm_decl! { "node:fs.mkdtempSync", effects = { path(arg(0)); reads(field(arg(1), encoding)); stores(fresh); returns(prim(str) | fresh(Buffer.prototype)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_mkdtemp_dispatch(prefix_value: f64, options_value: f64) -> f64 {
    validate::validate_path("prefix", prefix_value);
    let options_value = validate::validate_string_or_object_options("options", options_value);
    let bytes = match mkdtemp_bytes_result(prefix_value) {
        Ok(bytes) => bytes,
        Err(err) => crate::exception::throw_core(err),
    };
    if fs_encoding_option(options_value).as_deref() == Some("buffer") {
        return buffer_value_from_bytes(&bytes);
    }
    let enc = fs_encoding_option(options_value).unwrap_or_else(|| "utf8".to_string());
    let s = encoded_string_ptr(&bytes, &enc);
    f64::from_bits(crate::value::JSValue::string_ptr(s).bits())
}

/// Read a symlink target. On `read_link` failure builds a Node-shaped fs
/// error (`EINVAL` for a regular file, `ENOENT` for a missing path) with
/// `syscall: "readlink"` and `path` (#2733) instead of returning empty bytes.
fn readlink_result(path_value: f64) -> Result<Vec<u8>, crate::error::CoreError> {
    unsafe {
        let path_str = match decode_path_value(path_value) {
            Some(s) => s,
            None => return Ok(Vec::new()),
        };
        match fs::read_link(&path_str) {
            Ok(p) => Ok(p.into_os_string().into_encoded_bytes()),
            Err(err) => Err(fs_error(&err, "readlink", &path_str)),
        }
    }
}

fn readlink_value_result(
    path_value: f64,
    options_value: f64,
) -> Result<f64, crate::error::CoreError> {
    let bytes = readlink_result(path_value)?;
    if fs_encoding_option(options_value).as_deref() == Some("buffer") {
        return Ok(buffer_value_from_bytes(&bytes));
    }
    let enc = fs_encoding_option(options_value).unwrap_or_else(|| "utf8".to_string());
    let s = encoded_string_ptr(&bytes, &enc);
    Ok(f64::from_bits(crate::value::JSValue::string_ptr(s).bits()))
}

/// `fs.rmdirSync(path)` — removes an empty directory. Returns i32 status.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_rmdir_sync(path_value: f64) -> i32 {
    js_fs_rmdir_sync_options(path_value, f64::from_bits(crate::value::TAG_UNDEFINED))
}

/// `fs.rmdirSync(path[, options])` — removes an empty directory. Returns i32
/// status.
/// Shared `fs.rmdir` op. Reports removal failures (#2747) with the real errno
/// and `syscall: "rmdir"` — `ENOENT` (missing), `ENOTDIR` (not a directory),
/// `ENOTEMPTY` (non-empty, non-recursive).
pub(crate) unsafe fn js_fs_rmdir_result(
    path_value: f64,
    options_value: f64,
) -> Result<(), crate::error::CoreError> {
    validate::validate_path("path", path_value);
    validate_rmdir_options(options_value)?;
    let path_str = match decode_path_value(path_value) {
        Some(s) => s,
        None => return Ok(()),
    };
    match fs::remove_dir(&path_str) {
        Ok(_) => Ok(()),
        Err(err) => Err(fs_error(&err, "rmdir", &path_str)),
    }
}

pub(crate) unsafe fn validate_rmdir_options(
    options_value: f64,
) -> Result<(), crate::error::CoreError> {
    validate::validate_object_options("options", options_value);
    let Some(recursive) = options_field_value(options_value, b"recursive") else {
        return Ok(());
    };
    if crate::value::JSValue::from_bits(recursive.bits()).is_undefined() {
        return Ok(());
    }
    let received = crate::exception::string_header_to_string(crate::value::js_jsvalue_to_string(
        f64::from_bits(recursive.bits()),
    ));
    let received = if crate::value::JSValue::from_bits(recursive.bits()).is_any_string() {
        format!("'{received}'")
    } else {
        received
    };
    Err(validate::type_error_with_registered_code(
        &format!("The property 'options.recursive' is no longer supported. Received {received}"),
        "ERR_INVALID_ARG_VALUE",
    ))
}

// node rmdirSync: getValidatedPath, the options' recursive, the rmdir; it calls no program function.
crate::realm_decl! { "node:fs.rmdirSync", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); reads(field(arg(1), recursive)); coerce(field(arg(1), recursive), ToPrimitive); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_rmdir_sync_options(path_value: f64, options_value: f64) -> i32 {
    unsafe {
        match js_fs_rmdir_result(path_value, options_value) {
            Ok(()) => 1,
            Err(err_val) => crate::exception::throw_core(err_val),
        }
    }
}

mod utimes;
pub(crate) use utimes::*;

/// Core hard-`link` op. Returns `Ok(())` or a NaN-boxed Node-shaped fs error
/// with `code`/`syscall: "link"`/`path`/`dest`. Surfaces missing-source
/// (ENOENT), missing-destination-parent (ENOENT), and existing-destination
/// (EEXIST) failures (#2738).
pub(crate) unsafe fn js_fs_link_result(
    from_value: f64,
    to_value: f64,
) -> Result<(), crate::error::CoreError> {
    validate::validate_path("existingPath", from_value);
    validate::validate_path("newPath", to_value);
    let from = match decode_path_value(from_value) {
        Some(s) => s,
        None => return Ok(()),
    };
    let to = match decode_path_value(to_value) {
        Some(s) => s,
        None => return Ok(()),
    };
    match fs::hard_link(&from, &to) {
        Ok(()) => Ok(()),
        Err(err) => Err(fs_error_with_dest(&err, "link", &from, &to)),
    }
}

// node linkSync: getValidatedPath on both paths, the link; it calls no program function.
crate::realm_decl! { "node:fs.linkSync", effects = { path(arg(0)); path(arg(1)); stores(fresh); returns(prim(undefined)) } }
/// `fs.linkSync(existingPath, newPath)` — create a hard link.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_link_sync(from_value: f64, to_value: f64) -> i32 {
    validate::validate_path("existingPath", from_value);
    validate::validate_path("newPath", to_value);
    unsafe {
        match js_fs_link_result(from_value, to_value) {
            Ok(()) => 1,
            Err(err_val) => crate::exception::throw_core(err_val),
        }
    }
}

/// Core `symlink` op. Returns `Ok(())` or a NaN-boxed Node-shaped fs error
/// with `code`/`syscall: "symlink"`/`path`/`dest`. Dangling targets are
/// allowed (Node behavior); destination-side failures such as a missing
/// destination parent (ENOENT) or existing destination (EEXIST) now surface
/// instead of collapsing to a silent no-op (#2740). Node sets `path` to the
/// target and `dest` to the link path.
pub(crate) unsafe fn js_fs_symlink_result(
    target_value: f64,
    path_value: f64,
) -> Result<(), crate::error::CoreError> {
    validate::validate_path("target", target_value);
    validate::validate_path("path", path_value);
    let target = match decode_path_value(target_value) {
        Some(s) => s,
        None => return Ok(()),
    };
    let path = match decode_path_value(path_value) {
        Some(s) => s,
        None => return Ok(()),
    };
    #[cfg(any(unix, windows))]
    let res = crate::agent_state::fs::symlink(&target, &path);
    #[cfg(target_os = "wasi")]
    let res = std::os::wasi::fs::symlink_path(&target, &path);
    match res {
        Ok(()) => Ok(()),
        Err(err) => Err(fs_error_with_dest(&err, "symlink", &target, &path)),
    }
}

// node symlinkSync: getValidatedPath on target and path, the type, the symlink; it calls no program function.
crate::realm_decl! { "node:fs.symlinkSync", effects = { path(arg(0)); path(arg(1)); coerce(arg(2), ShallowInspect); stores(fresh); returns(prim(undefined)) } }
/// `fs.symlinkSync(target, path)` — create a symbolic link.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_symlink_sync(target_value: f64, path_value: f64) -> i32 {
    validate::validate_path("target", target_value);
    validate::validate_path("path", path_value);
    unsafe {
        match js_fs_symlink_result(target_value, path_value) {
            Ok(()) => 1,
            Err(err_val) => crate::exception::throw_core(err_val),
        }
    }
}

// The path; the options (a string is the encoding) [[Get]] `encoding`; the
// result is a string, or a Buffer for `encoding: "buffer"`.
crate::realm_decl! { "node:fs.readlinkSync", effects = { path(arg(0)); reads(field(arg(1), encoding)); stores(fresh); returns(prim(str) | fresh(Buffer.prototype)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_readlink_dispatch(path_value: f64, options_value: f64) -> f64 {
    validate::validate_path("path", path_value);
    match readlink_value_result(path_value, options_value) {
        Ok(v) => v,
        Err(err_val) => crate::exception::throw_core(err_val),
    }
}

/// `Result`-returning readlink for callback/promise wrappers that need the
/// error value rather than a throw (#2733).
pub(crate) fn js_fs_readlink_value_result(
    path_value: f64,
    options_value: f64,
) -> Result<f64, crate::error::CoreError> {
    crate::fs::validate::validate_path("path", path_value);
    let options_value =
        crate::fs::validate::validate_string_or_object_options("options", options_value);
    readlink_value_result(path_value, options_value)
}

fn flag_string(value: f64) -> String {
    unsafe { decode_flags_string(value).unwrap_or_else(|| "r".to_string()) }
}

/// The Buffer or view a value holds, or null for a value of any other kind.
fn buffer_ptr_from_value(value: f64) -> *mut crate::buffer::BufferHeader {
    if crate::buffer::bytes::span(value, false).is_err() {
        return std::ptr::null_mut();
    }
    crate::value::JSValue::from_bits(value.to_bits())
        .as_pointer::<crate::buffer::BufferHeader>()
        .cast_mut()
}

/// Stats predicate shortcuts — not currently called from codegen, but
/// available so future fast paths can compute `stat.isFile()` without
/// going through the closure dispatch chain.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_stats_is_file(_stats: f64) -> f64 {
    const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
    f64::from_bits(TAG_FALSE)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_fs_stats_is_directory(_stats: f64) -> f64 {
    const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
    f64::from_bits(TAG_FALSE)
}

// ============================================================
// Throwing variant of accessSync — Node-compatible semantics.
// Checks existence via `js_fs_access_sync`; on failure calls
// `js_throw` which longjmps into the nearest enclosing try/catch.
// ============================================================
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_access_sync_throw(path_value: f64) -> f64 {
    js_fs_access_sync_throw_mode(path_value, f64::from_bits(crate::value::TAG_UNDEFINED))
}

// node accessSync: getValidatedPath, the mode, the access check; it calls no program function.
crate::realm_decl! { "node:fs.accessSync", effects = { path(arg(0)); coerce(arg(1), ShallowInspect); stores(fresh); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_access_sync_throw_mode(path_value: f64, mode_value: f64) -> f64 {
    validate::validate_path("path", path_value);
    validate::validate_fs_mode(mode_value);
    const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
    // #2748: surface the real failure (ENOENT for a missing path, EACCES for a
    // failed W_OK/X_OK mode check) with Node fields `code`/`syscall: "access"`/
    // `path` instead of a generic ENOENT-only Error.
    unsafe {
        match js_fs_access_result(path_value, mode_value) {
            Ok(()) => f64::from_bits(TAG_UNDEFINED),
            // js_throw is `-> !` (diverges via setjmp/longjmp into the nearest
            // try/catch). No code path reaches here. #853.
            Err(err_val) => crate::exception::throw_core(err_val),
        }
    }
}

// ============================================================
// Callback-style fs APIs — error propagation
//
// Node's callback-style fs APIs invoke `cb(err, value)`; the legacy Perry
// implementations always passed `err = null` because the sync variants
// return sentinel values (0, undefined, empty string) on failure. These
// helpers probe the filesystem first and build a Node-shaped Error so
// `cb(err, ...)` can fire with a real first argument when the operation
// can't proceed.
//
// Coverage is intentionally pragmatic — we detect the common ENOENT /
// EACCES / EEXIST / ENOTDIR cases via `std::fs::metadata` (or a syscall
// probe for write ops) and skip the actual call when the probe fails.
// More exotic kernel errors still surface as `cb(null, sentinel)`; this
// is the same divergence STATUS.md documents for the sync APIs.
// ============================================================

#[cfg(test)]
mod sso_tests_1781 {
    use super::*;

    /// #1781: a path <= 5 bytes ("x", ".", "..", "a.ts", "/tmp") is an inline
    /// SSO value that `is_string()` (STRING_TAG-only) misses, so short
    /// relative paths silently decoded to None and the fs op failed.
    #[test]
    fn decode_path_value_handles_sso_short_paths() {
        for p in ["x", ".", "..", "a.ts", "/tmp"] {
            let v = crate::value::JSValue::try_short_string(p.as_bytes())
                .expect("path <= 5 bytes encodes as inline SSO");
            assert!(v.is_short_string(), "{p:?} should be an inline SSO value");
            let got = unsafe { decode_path_value(f64::from_bits(v.bits())) };
            assert_eq!(got.as_deref(), Some(p), "path decode mismatch for {p:?}");
        }
    }
}

mod roots;
pub(crate) use roots::{install_handle_roots, install_stream_roots, install_watcher_roots};
pub(crate) use roots::{install_roots, register_roots};
