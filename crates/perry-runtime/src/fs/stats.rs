//! `Stats` / bigint-`Stats` object + `statSync` / `lstatSync`.

use crate::agent_state::fs;
#[cfg(unix)]
use std::os::unix::fs::{FileTypeExt, MetadataExt};

use super::*;

// ---------- Stats object ----------
//
// `fs.statSync(path)` returns a Node-style Stats object supporting
// Node's predicate methods and scalar/timestamp fields. We implement it as a
// plain ObjectHeader populated with closure fields for the predicates. The
// closures capture a pre-computed boolean result so calling them just returns
// the stored value via `js_closure_get_capture_f64`.

pub(crate) extern "C" fn stats_closure_return_captured(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    // Slot 0 holds the pre-computed NaN-boxed boolean.
    crate::closure::js_closure_get_capture_f64(closure, 0)
}

pub(crate) unsafe fn make_stats_predicate(value: bool) -> f64 {
    const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;
    const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
    let tag = if value { TAG_TRUE } else { TAG_FALSE };
    let closure =
        crate::closure::js_closure_alloc(
        crate::fn_info!(#[realm(realm_decl! { "%FsStatsPredicate%", provider = closure, effects = { returns(prim(bool)) } })] export crate::fs::stats::stats_closure_return_captured, 0),
        1,
    );
    crate::closure::js_closure_set_capture_f64(closure, 0, f64::from_bits(tag));
    // NaN-box the closure pointer with POINTER_TAG so the dynamic
    // dispatch path in `js_native_call_method` can unwrap it.
    const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
    f64::from_bits(POINTER_TAG | (closure as u64 & 0x0000_FFFF_FFFF_FFFF))
}

pub(crate) fn bigint_u64_value(value: u64) -> f64 {
    let ptr = crate::bigint_hooks::js_bigint_from_u64(value);
    crate::value::js_nanbox_bigint(ptr as i64)
}

pub(crate) fn bigint_i64_value(value: i64) -> f64 {
    let ptr = crate::bigint_hooks::js_bigint_from_i64(value);
    crate::value::js_nanbox_bigint(ptr as i64)
}

// Pre-packed Stats key lists. Null-separated bytes are the format
// `js_object_alloc_class_with_keys` expects; the shape cache builds the
// JS keys array once and reuses it across every `statSync` invocation.
//
// Field order MUST match the order writes are emitted below. The Date aliases
// live in hidden slots after the enumerable fields and are exposed through
// class-level getters/setters below.
pub(crate) const STATS_KEYS_REGULAR: &[u8] = b"isFile\0isDirectory\0isSymbolicLink\0isBlockDevice\0isCharacterDevice\0isFIFO\0isSocket\0size\0atimeMs\0mtimeMs\0ctimeMs\0birthtimeMs\0mode\0uid\0gid\0nlink\0dev\0rdev\0blksize\0ino\0blocks\0";
pub(crate) const STATS_REGULAR_COUNT: u32 = 25;
pub(crate) const STATS_REGULAR_CLASS_ID: u32 = 0xFFFF_0090;

pub(crate) const STATS_KEYS_BIGINT: &[u8] = b"isFile\0isDirectory\0isSymbolicLink\0isBlockDevice\0isCharacterDevice\0isFIFO\0isSocket\0size\0atimeMs\0mtimeMs\0ctimeMs\0birthtimeMs\0atimeNs\0mtimeNs\0ctimeNs\0birthtimeNs\0mode\0uid\0gid\0nlink\0dev\0rdev\0blksize\0ino\0blocks\0";
pub(crate) const STATS_BIGINT_COUNT: u32 = 29;
pub(crate) const STATS_BIGINT_CLASS_ID: u32 = 0xFFFF_0091;

const REGULAR_DATE_SLOT_BASE: u32 = 21;
const BIGINT_DATE_SLOT_BASE: u32 = 25;

fn stats_date_slot(
    this_value: f64,
    offset: u32,
) -> Option<(*mut crate::object::ObjectHeader, u32)> {
    let value = crate::value::JSValue::from_bits(this_value.to_bits());
    if !value.is_pointer() {
        return None;
    }
    let obj = value.as_pointer::<crate::object::ObjectHeader>() as *mut crate::object::ObjectHeader;
    if obj.is_null() {
        return None;
    }
    unsafe {
        match (*obj).class_id {
            STATS_REGULAR_CLASS_ID => Some((obj, REGULAR_DATE_SLOT_BASE + offset)),
            STATS_BIGINT_CLASS_ID => Some((obj, BIGINT_DATE_SLOT_BASE + offset)),
            _ => None,
        }
    }
}

fn stats_date_get(this_value: f64, offset: u32) -> f64 {
    if let Some((obj, slot)) = stats_date_slot(this_value, offset) {
        return f64::from_bits(crate::object::js_object_get_field(obj, slot).bits());
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn stats_date_set(this_value: f64, offset: u32, value: f64) -> f64 {
    if let Some((obj, slot)) = stats_date_slot(this_value, offset) {
        crate::object::js_object_set_field_f64(obj, slot, value);
    }
    value
}

extern "C" fn stats_atime_getter(this_value: f64) -> f64 {
    stats_date_get(this_value, 0)
}

extern "C" fn stats_mtime_getter(this_value: f64) -> f64 {
    stats_date_get(this_value, 1)
}

extern "C" fn stats_ctime_getter(this_value: f64) -> f64 {
    stats_date_get(this_value, 2)
}

extern "C" fn stats_birthtime_getter(this_value: f64) -> f64 {
    stats_date_get(this_value, 3)
}

extern "C" fn stats_atime_setter(this_value: f64, value: f64) -> f64 {
    stats_date_set(this_value, 0, value)
}

extern "C" fn stats_mtime_setter(this_value: f64, value: f64) -> f64 {
    stats_date_set(this_value, 1, value)
}

extern "C" fn stats_ctime_setter(this_value: f64, value: f64) -> f64 {
    stats_date_set(this_value, 2, value)
}

extern "C" fn stats_birthtime_setter(this_value: f64, value: f64) -> f64 {
    stats_date_set(this_value, 3, value)
}

/// The Date accessors `Stats` and `BigIntStats` declare.
static STATS_DATE_MEMBERS: [crate::object::ClassMemberDecl; 8] = {
    use crate::object::ClassMemberDecl as M;
    [
        M::native_accessor("atime", stats_atime_getter as *const u8, false),
        M::native_accessor("atime", stats_atime_setter as *const u8, true),
        M::native_accessor("mtime", stats_mtime_getter as *const u8, false),
        M::native_accessor("mtime", stats_mtime_setter as *const u8, true),
        M::native_accessor("ctime", stats_ctime_getter as *const u8, false),
        M::native_accessor("ctime", stats_ctime_setter as *const u8, true),
        M::native_accessor("birthtime", stats_birthtime_getter as *const u8, false),
        M::native_accessor("birthtime", stats_birthtime_setter as *const u8, true),
    ]
};
static STATS_DATE_DECLARATION: crate::object::ClassDeclaration =
    crate::object::ClassDeclaration::native(&STATS_DATE_MEMBERS);

fn ensure_stats_date_accessors_registered() {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| unsafe {
        for (class_id, class_name) in [
            (STATS_REGULAR_CLASS_ID, "Stats"),
            (STATS_BIGINT_CLASS_ID, "BigIntStats"),
        ] {
            // Class accessors resolve through the class's decl prototype,
            // which exists only for a class with a registered name. Without
            // one every Date alias below reads `undefined`.
            crate::object::js_register_class_name(
                class_id,
                class_name.as_ptr(),
                class_name.len() as u32,
            );
            crate::object::js_register_class_declaration(class_id, &STATS_DATE_DECLARATION);
        }
    });
}

/// What the metadata of Windows does not have: only an open handle tells it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FileLinks {
    pub(crate) nlink: f64,
    dev: u64,
    ino: u64,
    rdev: u64,
    blksize: u64,
    blocks: u64,
}

/// What `fs.watchFile` compares: like libuv, not the blocks.
impl PartialEq for FileLinks {
    fn eq(&self, other: &Self) -> bool {
        (self.nlink, self.dev, self.ino) == (other.nlink, other.dev, other.ino)
    }
}

impl FileLinks {
    const ONE: Self = Self {
        nlink: 1.0,
        dev: 0,
        ino: 0,
        rdev: 0,
        blksize: 0,
        blocks: 0,
    };
    /// A file of Windows; libuv gives every one this block size.
    #[cfg(windows)]
    const WINDOWS: Self = Self {
        blksize: 4096,
        ..Self::ONE
    };
}

#[cfg(windows)]
pub(super) const FILE_DEVICE_NULL: u32 = 0x15;

/// The `Stats` libuv makes for the null device.
#[cfg(windows)]
pub(crate) fn null_device_stats(bigint: bool) -> f64 {
    let links = FileLinks {
        rdev: u64::from(FILE_DEVICE_NULL) << 16,
        ..FileLinks::WINDOWS
    };
    let fields = StatFields {
        is_file: false,
        is_dir: false,
        is_symlink: false,
        size: 0,
        mode: 0o020666,
        uid: 0.0,
        gid: 0.0,
        links,
        atime_ms: 0.0,
        mtime_ms: 0.0,
        ctime_ms: 0.0,
        birthtime_ms: 0.0,
    };
    unsafe { build_stats_object(fields, bigint, None) }
}

/// Does `path`, whose metadata failed with `err`, name the null device?
#[cfg(windows)]
pub(super) fn is_null_device_path(path: &str, err: &std::io::Error) -> bool {
    use windows_sys::Win32::Foundation::ERROR_INVALID_FUNCTION;
    // Only a device gives this error: no other path is opened again.
    err.raw_os_error() == Some(ERROR_INVALID_FUNCTION as i32)
        && fs::File::open(crate::agent_state::os_path_str(path))
            .is_ok_and(|file| super::fd_ops::is_null_device(&file))
}

/// The fields a stat reports.
pub(crate) struct StatFields {
    pub(crate) is_file: bool,
    pub(crate) is_dir: bool,
    pub(crate) is_symlink: bool,
    pub(crate) size: u64,
    pub(crate) mode: u32,
    pub(crate) uid: f64,
    pub(crate) gid: f64,
    pub(crate) links: FileLinks,
    pub(crate) atime_ms: f64,
    pub(crate) mtime_ms: f64,
    pub(crate) ctime_ms: f64,
    pub(crate) birthtime_ms: f64,
}

pub(crate) unsafe fn build_stats_object(
    StatFields {
        is_file,
        is_dir,
        is_symlink,
        size,
        mode,
        uid,
        gid,
        links,
        atime_ms,
        mtime_ms,
        ctime_ms,
        birthtime_ms,
    }: StatFields,
    bigint: bool,
    meta_extra: Option<&fs::Metadata>,
) -> f64 {
    let FileLinks {
        dev,
        rdev,
        blksize,
        ino,
        blocks,
        ..
    } = links;
    let (is_block_device, is_character_device, is_fifo, is_socket) =
        metadata_special_file_predicates(meta_extra);
    // The null device is the only device that gets here on Windows.
    let is_character_device = is_character_device || cfg!(windows) && rdev != 0;
    // Real nanosecond timestamps when we have a Metadata in hand; otherwise
    // fall back to the millisecond × 1e6 approximation below.
    let times_ns = meta_extra.map(metadata_times_ns);
    ensure_stats_date_accessors_registered();

    let (obj, count) = if bigint {
        let o = crate::object::js_object_alloc_class_with_keys(
            STATS_BIGINT_CLASS_ID,
            0,
            STATS_BIGINT_COUNT,
            STATS_KEYS_BIGINT.as_ptr(),
            (STATS_KEYS_BIGINT.len() - 1) as u32,
        );
        (o, STATS_BIGINT_COUNT)
    } else {
        let o = crate::object::js_object_alloc_class_with_keys(
            STATS_REGULAR_CLASS_ID,
            0,
            STATS_REGULAR_COUNT,
            STATS_KEYS_REGULAR.as_ptr(),
            (STATS_KEYS_REGULAR.len() - 1) as u32,
        );
        (o, STATS_REGULAR_COUNT)
    };
    let _ = count;
    let set = |idx: u32, v: f64| {
        crate::object::js_object_set_field_f64(obj, idx, v);
    };
    // A Date's time value is an integer: Node builds these from the `*Ms`
    // field (`Math.round` of the fractional ms; the bigint ms is already
    // whole), so `st.mtime.getTime()` never carries a fraction.
    let set_date_aliases = |base: u32, times_ms: [f64; 4]| {
        for (i, ms) in times_ms.into_iter().enumerate() {
            set(base + i as u32, crate::date_hook_slots::alloc_date_cell(ms));
        }
    };
    set(0, make_stats_predicate(is_file));
    set(1, make_stats_predicate(is_dir));
    set(2, make_stats_predicate(is_symlink));
    set(3, make_stats_predicate(is_block_device));
    set(4, make_stats_predicate(is_character_device));
    set(5, make_stats_predicate(is_fifo));
    set(6, make_stats_predicate(is_socket));
    if bigint {
        let (a_ns, m_ns, c_ns, b_ns) = times_ns.unwrap_or((
            (atime_ms as i64).saturating_mul(1_000_000),
            (mtime_ms as i64).saturating_mul(1_000_000),
            (ctime_ms as i64).saturating_mul(1_000_000),
            (birthtime_ms as i64).saturating_mul(1_000_000),
        ));
        let ns_to_ms = |ns: i64| ns / 1_000_000;
        set(7, bigint_u64_value(size));
        set(8, bigint_i64_value(ns_to_ms(a_ns)));
        set(9, bigint_i64_value(ns_to_ms(m_ns)));
        set(10, bigint_i64_value(ns_to_ms(c_ns)));
        set(11, bigint_i64_value(ns_to_ms(b_ns)));
        set(12, bigint_i64_value(a_ns));
        set(13, bigint_i64_value(m_ns));
        set(14, bigint_i64_value(c_ns));
        set(15, bigint_i64_value(b_ns));
        set(16, bigint_u64_value(mode as u64));
        set(17, bigint_i64_value(uid as i64));
        set(18, bigint_i64_value(gid as i64));
        set(19, bigint_i64_value(links.nlink as i64));
        set(20, bigint_u64_value(dev));
        set(21, bigint_u64_value(rdev));
        set(22, bigint_u64_value(blksize));
        set(23, bigint_u64_value(ino));
        set(24, bigint_u64_value(blocks));
        set_date_aliases(
            BIGINT_DATE_SLOT_BASE,
            [a_ns, m_ns, c_ns, b_ns].map(|ns| ns_to_ms(ns) as f64),
        );
    } else {
        set(7, size as f64);
        set(8, atime_ms);
        set(9, mtime_ms);
        set(10, ctime_ms);
        set(11, birthtime_ms);
        set(12, mode as f64);
        set(13, uid);
        set(14, gid);
        set(15, links.nlink);
        set(16, dev as f64);
        set(17, rdev as f64);
        set(18, blksize as f64);
        set(19, ino as f64);
        set(20, blocks as f64);
        set_date_aliases(
            REGULAR_DATE_SLOT_BASE,
            [atime_ms, mtime_ms, ctime_ms, birthtime_ms].map(crate::object::js_math_round_value),
        );
    }
    const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
    f64::from_bits(POINTER_TAG | (obj as u64 & 0x0000_FFFF_FFFF_FFFF))
}

pub(crate) fn system_time_ms(time: std::io::Result<std::time::SystemTime>) -> f64 {
    time.ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

pub(crate) fn metadata_times_ms(meta: &fs::Metadata) -> (f64, f64, f64, f64) {
    let atime = system_time_ms(meta.accessed());
    let mtime = system_time_ms(meta.modified());
    let birth = system_time_ms(meta.created());
    let ctime = unix_ctime_ms(meta).unwrap_or(mtime);
    (atime, mtime, ctime, birth)
}

#[cfg(unix)]
pub(crate) fn unix_ctime_ms(meta: &fs::Metadata) -> Option<f64> {
    // `MetadataExt::ctime` is seconds since epoch; combine with the
    // nanosecond fraction so we don't drop sub-second precision in the
    // ms conversion. Matches Node's stat.ctimeMs on POSIX.
    let secs = meta.ctime();
    let nsecs = meta.ctime_nsec().max(0) as f64;
    Some(secs as f64 * 1000.0 + nsecs / 1_000_000.0)
}

#[cfg(not(unix))]
pub(crate) fn unix_ctime_ms(_meta: &fs::Metadata) -> Option<f64> {
    None
}

/// Nanosecond timestamps for `bigint: true` Stats. On Unix we read the
/// real `*time_nsec` fields directly; elsewhere we fall back to the
/// millisecond × 1_000_000 approximation.
#[cfg(unix)]
pub(crate) fn metadata_times_ns(meta: &fs::Metadata) -> (i64, i64, i64, i64) {
    let to_ns = |secs: i64, nsecs: i64| -> i64 {
        secs.saturating_mul(1_000_000_000)
            .saturating_add(nsecs.max(0))
    };
    let a = to_ns(meta.atime(), meta.atime_nsec());
    let m = to_ns(meta.mtime(), meta.mtime_nsec());
    let c = to_ns(meta.ctime(), meta.ctime_nsec());
    // birthtime is not always available via MetadataExt across Unixen;
    // when unset fall back to a derived value from `created()`.
    let birth = meta
        .created()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(m);
    (a, m, c, birth)
}

#[cfg(not(unix))]
pub(crate) fn metadata_times_ns(meta: &fs::Metadata) -> (i64, i64, i64, i64) {
    let to_ns = |ms: f64| -> i64 {
        if ms.is_finite() {
            (ms as i64).saturating_mul(1_000_000)
        } else {
            0
        }
    };
    let (atime_ms, mtime_ms, ctime_ms, birthtime_ms) = metadata_times_ms(meta);
    (
        to_ns(atime_ms),
        to_ns(mtime_ms),
        to_ns(ctime_ms),
        to_ns(birthtime_ms),
    )
}

pub(crate) fn metadata_owner_ids(meta: &fs::Metadata) -> (f64, f64) {
    #[cfg(unix)]
    {
        (meta.uid() as f64, meta.gid() as f64)
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        (-1.0, -1.0)
    }
}

/// The link count and identity of an open file; `meta` is its metadata.
pub(crate) fn file_links(file: &fs::File, meta: &fs::Metadata) -> FileLinks {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_STANDARD_INFO, FileStandardInfo,
            GetFileInformationByHandle, GetFileInformationByHandleEx,
        };
        let _ = meta;
        let mut standard = FILE_STANDARD_INFO::default();
        // SAFETY: the handle is open for the whole call and `standard` is writable for its size.
        let known = unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileStandardInfo,
                (&raw mut standard).cast(),
                std::mem::size_of::<FILE_STANDARD_INFO>() as u32,
            )
        } != 0;
        let allocated = if known { standard.AllocationSize } else { 0 };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the handle is open for the whole call and `info` is writable.
        match unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } {
            0 => FileLinks::WINDOWS,
            _ => FileLinks {
                nlink: f64::from(info.nNumberOfLinks),
                dev: u64::from(info.dwVolumeSerialNumber),
                ino: u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow),
                blocks: allocated as u64 / 512,
                ..FileLinks::WINDOWS
            },
        }
    }
    #[cfg(not(windows))]
    {
        let _ = file;
        metadata_links(meta)
    }
}

/// What the metadata alone tells.
fn metadata_links(meta: &fs::Metadata) -> FileLinks {
    #[cfg(unix)]
    return FileLinks {
        nlink: meta.nlink() as f64,
        dev: meta.dev(),
        ino: meta.ino(),
        rdev: meta.rdev(),
        blksize: meta.blksize(),
        blocks: meta.blocks(),
    };
    #[cfg(windows)]
    {
        let _ = meta;
        FileLinks::WINDOWS
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = meta;
        FileLinks::ONE
    }
}

/// The metadata of `path` and its links. `follow` is `stat`, not `lstat`.
pub(crate) fn metadata_and_links(
    path: &std::path::Path,
    follow: bool,
) -> std::io::Result<(fs::Metadata, FileLinks)> {
    // One handle answers both on Windows.
    // A file that does not open, being locked, still has metadata.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        };
        let link = if follow {
            0
        } else {
            FILE_FLAG_OPEN_REPARSE_POINT
        };
        let opened = fs::OpenOptions::new()
            .access_mode(0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | link)
            .open(crate::agent_state::os_path(path));
        match opened {
            Ok(file) => {
                let meta = file.metadata()?;
                let links = file_links(&file, &meta);
                return Ok((meta, links));
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Err(err),
            Err(_) => {}
        }
    }
    let meta = match follow {
        true => fs::metadata(path)?,
        false => fs::symlink_metadata(path)?,
    };
    let links = metadata_links(&meta);
    Ok((meta, links))
}

fn metadata_special_file_predicates(meta: Option<&fs::Metadata>) -> (bool, bool, bool, bool) {
    #[cfg(unix)]
    {
        if let Some(meta) = meta {
            let ft = meta.file_type();
            return (
                ft.is_block_device(),
                ft.is_char_device(),
                ft.is_fifo(),
                ft.is_socket(),
            );
        }
    }
    let _ = meta;
    (false, false, false, false)
}

/// `Stats` of an open embedded asset.
pub(crate) unsafe fn embedded_file_stats(size: usize, bigint: bool) -> f64 {
    build_embedded_stats(
        crate::embedded::EmbeddedMetadata {
            is_file: true,
            is_directory: false,
            size,
        },
        bigint,
    )
}

unsafe fn embedded_stats(path: &str, bigint: bool) -> Option<f64> {
    Some(build_embedded_stats(
        crate::embedded::metadata(path)?,
        bigint,
    ))
}

unsafe fn build_embedded_stats(meta: crate::embedded::EmbeddedMetadata, bigint: bool) -> f64 {
    let mode = if meta.is_directory {
        0o040555
    } else {
        0o100444
    };
    build_stats_object(
        StatFields {
            is_file: meta.is_file,
            is_dir: meta.is_directory,
            is_symlink: false,
            size: meta.size as u64,
            mode,
            uid: -1.0,
            gid: -1.0,
            links: FileLinks::ONE,
            atime_ms: 0.0,
            mtime_ms: 0.0,
            ctime_ms: 0.0,
            birthtime_ms: 0.0,
        },
        bigint,
        None,
    )
}

/// Node `statSync`/`lstatSync` with `{ throwIfNoEntry: false }` (exactly
/// `false`: node's binding checks `IsFalse()`) return `undefined` for ENOENT
/// and ENOTDIR instead of throwing.
unsafe fn stat_missing_returns_undefined(options_value: f64, err: &std::io::Error) -> bool {
    let no_entry = matches!(
        err.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    );
    no_entry
        && options_field_value(options_value, b"throwIfNoEntry")
            .is_some_and(|v| v.bits() == crate::value::TAG_FALSE)
}

/// `fs.statSync(path)` — returns a Stats-like object with Node-compatible
/// predicate methods and scalar fields, or throws a Node-shaped fs Error when
/// metadata lookup fails.
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_stat_sync(path_value: f64) -> f64 {
    js_fs_stat_sync_options(path_value, f64::from_bits(crate::value::TAG_UNDEFINED))
}

// The Stats object build_stats_object makes: own predicate closures, own
// numbers, the four Date accessors of its class (data-like: get/set the slot).
// node reads `bigint` and `throwIfNoEntry` of the options and returns
// undefined for a missing entry when `throwIfNoEntry` is false.
crate::realm_decl! { "node:fs.statSync", effects = { path(arg(0)); reads(field(arg(1), bigint)); reads(field(arg(1), throwIfNoEntry)); stores(fresh); returns(prim(undefined) | fresh(Object.prototype, fields = {isFile: native("%FsStatsPredicate%"), isDirectory: native("%FsStatsPredicate%"), isSymbolicLink: native("%FsStatsPredicate%"), isBlockDevice: native("%FsStatsPredicate%"), isCharacterDevice: native("%FsStatsPredicate%"), isFIFO: native("%FsStatsPredicate%"), isSocket: native("%FsStatsPredicate%"), size: prim(num | bigint), atimeMs: prim(num | bigint), mtimeMs: prim(num | bigint), ctimeMs: prim(num | bigint), birthtimeMs: prim(num | bigint), mode: prim(num | bigint), uid: prim(num | bigint), gid: prim(num | bigint), nlink: prim(num | bigint), dev: prim(num | bigint), rdev: prim(num | bigint), blksize: prim(num | bigint), ino: prim(num | bigint), blocks: prim(num | bigint), atimeNs: prim(bigint | undefined), mtimeNs: prim(bigint | undefined), ctimeNs: prim(bigint | undefined), birthtimeNs: prim(bigint | undefined), atime: fresh(Date.prototype), mtime: fresh(Date.prototype), ctime: fresh(Date.prototype), birthtime: fresh(Date.prototype)})) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_stat_sync_options(path_value: f64, options_value: f64) -> f64 {
    crate::fs::validate::validate_path("path", path_value);
    let bigint = unsafe { options_bool_field(options_value, b"bigint") };
    unsafe {
        let path_str = match decode_path_value(path_value) {
            Some(s) => s,
            None => {
                return build_stats_object(
                    StatFields {
                        is_file: false,
                        is_dir: false,
                        is_symlink: false,
                        size: 0,
                        mode: 0,
                        uid: -1.0,
                        gid: -1.0,
                        links: FileLinks::default(),
                        atime_ms: 0.0,
                        mtime_ms: 0.0,
                        ctime_ms: 0.0,
                        birthtime_ms: 0.0,
                    },
                    bigint,
                    None,
                );
            }
        };
        if let Some(stats) = embedded_stats(&path_str, bigint) {
            return stats;
        }
        match metadata_and_links(path_str.as_path(), true) {
            Ok((meta, links)) => {
                let is_file = meta.is_file();
                let is_dir = meta.is_dir();
                let is_symlink = meta.file_type().is_symlink();
                let size = meta.len();
                #[cfg(unix)]
                let mode = meta.permissions().mode();
                #[cfg(not(unix))]
                let mode = if meta.permissions().readonly() {
                    0o444
                } else {
                    0o666
                };
                let (uid, gid) = metadata_owner_ids(&meta);
                let (atime, mtime, ctime, birth) = metadata_times_ms(&meta);
                build_stats_object(
                    StatFields {
                        is_file,
                        is_dir,
                        is_symlink,
                        size,
                        mode,
                        uid,
                        gid,
                        links,
                        atime_ms: atime,
                        mtime_ms: mtime,
                        ctime_ms: ctime,
                        birthtime_ms: birth,
                    },
                    bigint,
                    Some(&meta),
                )
            }
            Err(err) => {
                #[cfg(windows)]
                if is_null_device_path(&path_str, &err) {
                    return null_device_stats(bigint);
                }
                if stat_missing_returns_undefined(options_value, &err) {
                    return f64::from_bits(crate::value::TAG_UNDEFINED);
                }
                let err_val = fs_error(&err, "stat", &path_str);
                crate::exception::throw_core(err_val)
            }
        }
    }
}

// The Stats object build_stats_object makes: own predicate closures, own
// numbers, the four Date accessors of its class (data-like: get/set the slot).
// node reads `bigint` and `throwIfNoEntry` of the options and returns
// undefined for a missing entry when `throwIfNoEntry` is false.
crate::realm_decl! { "node:fs.lstatSync", effects = { path(arg(0)); reads(field(arg(1), bigint)); reads(field(arg(1), throwIfNoEntry)); stores(fresh); returns(prim(undefined) | fresh(Object.prototype, fields = {isFile: native("%FsStatsPredicate%"), isDirectory: native("%FsStatsPredicate%"), isSymbolicLink: native("%FsStatsPredicate%"), isBlockDevice: native("%FsStatsPredicate%"), isCharacterDevice: native("%FsStatsPredicate%"), isFIFO: native("%FsStatsPredicate%"), isSocket: native("%FsStatsPredicate%"), size: prim(num | bigint), atimeMs: prim(num | bigint), mtimeMs: prim(num | bigint), ctimeMs: prim(num | bigint), birthtimeMs: prim(num | bigint), mode: prim(num | bigint), uid: prim(num | bigint), gid: prim(num | bigint), nlink: prim(num | bigint), dev: prim(num | bigint), rdev: prim(num | bigint), blksize: prim(num | bigint), ino: prim(num | bigint), blocks: prim(num | bigint), atimeNs: prim(bigint | undefined), mtimeNs: prim(bigint | undefined), ctimeNs: prim(bigint | undefined), birthtimeNs: prim(bigint | undefined), atime: fresh(Date.prototype), mtime: fresh(Date.prototype), ctime: fresh(Date.prototype), birthtime: fresh(Date.prototype)})) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_fs_lstat_sync_options(path_value: f64, options_value: f64) -> f64 {
    crate::fs::validate::validate_path("path", path_value);
    let bigint = unsafe { options_bool_field(options_value, b"bigint") };
    unsafe {
        let path_str = match decode_path_value(path_value) {
            Some(s) => s,
            None => {
                return build_stats_object(
                    StatFields {
                        is_file: false,
                        is_dir: false,
                        is_symlink: false,
                        size: 0,
                        mode: 0,
                        uid: -1.0,
                        gid: -1.0,
                        links: FileLinks::default(),
                        atime_ms: 0.0,
                        mtime_ms: 0.0,
                        ctime_ms: 0.0,
                        birthtime_ms: 0.0,
                    },
                    bigint,
                    None,
                );
            }
        };
        if let Some(stats) = embedded_stats(&path_str, bigint) {
            return stats;
        }
        match metadata_and_links(path_str.as_path(), false) {
            Ok((meta, links)) => {
                let ft = meta.file_type();
                let size = meta.len();
                #[cfg(unix)]
                let mode = meta.permissions().mode();
                #[cfg(not(unix))]
                let mode = if meta.permissions().readonly() {
                    0o444
                } else {
                    0o666
                };
                let (uid, gid) = metadata_owner_ids(&meta);
                let (atime, mtime, ctime, birth) = metadata_times_ms(&meta);
                build_stats_object(
                    StatFields {
                        is_file: ft.is_file(),
                        is_dir: ft.is_dir(),
                        is_symlink: ft.is_symlink(),
                        size,
                        mode,
                        uid,
                        gid,
                        links,
                        atime_ms: atime,
                        mtime_ms: mtime,
                        ctime_ms: ctime,
                        birthtime_ms: birth,
                    },
                    bigint,
                    Some(&meta),
                )
            }
            Err(err) => {
                #[cfg(windows)]
                if is_null_device_path(&path_str, &err) {
                    return null_device_stats(bigint);
                }
                if stat_missing_returns_undefined(options_value, &err) {
                    return f64::from_bits(crate::value::TAG_UNDEFINED);
                }
                let err_val = fs_error(&err, "lstat", &path_str);
                crate::exception::throw_core(err_val)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #8047/#8313: Stats reserves four hidden Date slots beyond its public
    /// keys.  Its cached canonical shape is therefore 21/21 while the object
    /// descriptor is 21/25.  Rejecting the cached id must retain that exact
    /// descriptor; rebuilding it without the removed header keys mirror made
    /// every named field, including `isFile`, disappear.
    #[test]
    fn stats_hidden_slots_retain_public_method_keys() {
        let _global = crate::gc::global_side_table_test_lock();
        unsafe {
            let value = build_stats_object(
                StatFields {
                    is_file: true,
                    is_dir: false,
                    is_symlink: false,
                    size: 14,
                    mode: 0o644,
                    uid: 0.0,
                    gid: 0.0,
                    links: FileLinks::ONE,
                    atime_ms: 0.0,
                    mtime_ms: 0.0,
                    ctime_ms: 0.0,
                    birthtime_ms: 0.0,
                },
                false,
                None,
            );
            let obj =
                crate::value::js_nanbox_get_pointer(value) as *mut crate::object::ObjectHeader;
            let descriptor = crate::object::shapes::object_shape_descriptor(obj)
                .expect("Stats must carry a shape descriptor");
            assert_eq!(descriptor.logical_key_count, 21);
            assert_eq!(descriptor.live_inline_slot_count, STATS_REGULAR_COUNT);
            assert!(!crate::object::object_keys(obj).is_null());

            let key = crate::string::js_string_from_bytes(b"isFile".as_ptr(), 6);
            let method = crate::object::js_object_get_field_by_name_f64(obj, key);
            assert_ne!(method.to_bits(), crate::value::TAG_UNDEFINED);
            assert!(crate::closure::is_closure_ptr(
                crate::value::js_nanbox_get_pointer(method) as usize
            ));
        }
    }
}
