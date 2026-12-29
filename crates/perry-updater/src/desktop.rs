//! Desktop platform glue (macOS / Windows / Linux).
//!
//! Module of `perry-updater` — atomic replace of the running executable,
//! well-known per-OS path resolution, and detached relaunch via `setsid`
//! (Unix) or `DETACHED_PROCESS` (Windows). cfg(target_os) gates the per-OS
//! arms; mobile builds reach the unix branch and produce non-fatal results
//! (callers should gate updater code with `os.platform()` since update
//! delivery on iOS/Android goes through the OS store anyway).

use crate::core::{alloc_string, compute_sha256_hex, extract_str};
use perry_runtime::StringHeader;

// ============================================================================
// Path resolution
// ============================================================================

/// Resolve the path to the running executable, accounting for platform
/// quirks. macOS: walks up to the surrounding `.app` bundle if applicable.
/// Linux: honors `$APPIMAGE` when set (the AppImage runtime points
/// `current_exe()` inside the squashfs mount, which is read-only — the real
/// target to replace is the AppImage file itself).
#[unsafe(no_mangle)]
pub extern "C" fn perry_updater_get_exe_path() -> *mut StringHeader {
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return alloc_string(""),
    };

    let canonical = exe.canonicalize().unwrap_or(exe);
    #[cfg(target_os = "linux")]
    let canonical = without_deleted_mark(canonical);

    if cfg!(target_os = "linux")
        && let (Ok(image), Ok(mount)) = (std::env::var("APPIMAGE"), std::env::var("APPDIR"))
        && !image.is_empty()
        && is_inside(&canonical, &mount)
    {
        return alloc_string(&image);
    }

    #[cfg(target_os = "macos")]
    {
        // If we live inside an .app bundle (path .../Foo.app/Contents/MacOS/Foo),
        // return the .app bundle path — that's the codesign unit.
        let mut walk = canonical.as_path();
        while let Some(parent) = walk.parent() {
            if parent.extension().map(|e| e == "app").unwrap_or(false) {
                return alloc_string(&parent.to_string_lossy());
            }
            walk = parent;
        }
    }

    alloc_string(&without_verbatim_prefix(&canonical.to_string_lossy()))
}

/// Linux adds the mark once another copy of the program installed an update:
/// the path without it is the program that is there now.
#[cfg(any(target_os = "linux", test))]
fn without_deleted_mark(path: std::path::PathBuf) -> std::path::PathBuf {
    match path
        .to_str()
        .and_then(|text| text.strip_suffix(" (deleted)"))
    {
        Some(plain) if !path.exists() => plain.into(),
        _ => path,
    }
}

/// `canonicalize` on Windows answers `\\?\C:\app.exe`, which only some programs
/// understand. Beyond `MAX_PATH`, less the suffixes used here, it is needed.
fn without_verbatim_prefix(path: &str) -> String {
    let plain = match path.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => path.strip_prefix(r"\\?\").unwrap_or(path).to_string(),
    };
    if cfg!(windows) && plain.len() < 200 {
        plain
    } else {
        path.to_string()
    }
}

/// Whether `exe` runs from the AppImage mounted at `mount`. Programs started by
/// another AppImage inherit its variables, and must not replace that file.
fn is_inside(exe: &std::path::Path, mount: &str) -> bool {
    !mount.is_empty()
        && std::path::Path::new(mount)
            .canonicalize()
            .is_ok_and(|mount| exe.starts_with(mount))
}

/// Sibling backup path: `<exe>.prev` (or `<bundle>.app.prev` on macOS).
#[unsafe(no_mangle)]
pub extern "C" fn perry_updater_get_backup_path() -> *mut StringHeader {
    let p = perry_updater_get_exe_path();
    if p.is_null() {
        return alloc_string("");
    }
    let exe_str = unsafe {
        let len = (*p).byte_len as usize;
        let data = (p as *const u8).add(std::mem::size_of::<StringHeader>());
        let bytes = std::slice::from_raw_parts(data, len);
        std::str::from_utf8(bytes).unwrap_or("").to_string()
    };
    if exe_str.is_empty() {
        return alloc_string("");
    }
    alloc_string(&format!("{}.prev", exe_str))
}

/// Per-OS user-writable state directory + sentinel file path.
///
/// macOS: `~/Library/Application Support/<app>/updater.sentinel`
/// Windows: `%LOCALAPPDATA%\<app>\updater.sentinel`
/// Linux: `$XDG_STATE_HOME/<app>/updater.sentinel` (default: `~/.local/state`)
///
/// `<app>` is read from the `PERRY_APP_ID` env var if set; otherwise falls
/// back to the basename of the running exe. Apps that ship the updater
/// SHOULD set `PERRY_APP_ID` at compile/launch time so the path is stable
/// across renames.
#[unsafe(no_mangle)]
pub extern "C" fn perry_updater_get_sentinel_path() -> *mut StringHeader {
    let app = app_id();

    let dir: std::path::PathBuf;
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        dir = std::path::PathBuf::from(home)
            .join("Library/Application Support")
            .join(&app);
    }
    #[cfg(target_os = "windows")]
    {
        let local = std::env::var("LOCALAPPDATA")
            .or_else(|_| std::env::var("APPDATA"))
            .unwrap_or_else(|_| "C:\\Temp".into());
        dir = std::path::PathBuf::from(local).join(&app);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let state = std::env::var("XDG_STATE_HOME").unwrap_or_else(|_| {
            let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
            format!("{}/.local/state", home)
        });
        dir = std::path::PathBuf::from(state).join(&app);
    }
    // No per-user state directory convention (wasm32 WASI).
    #[cfg(not(any(unix, windows)))]
    {
        dir = std::env::temp_dir().join(&app);
    }

    alloc_string(&dir.join("updater.sentinel").to_string_lossy())
}

fn app_id() -> String {
    if let Ok(id) = std::env::var("PERRY_APP_ID")
        && !id.is_empty()
    {
        return id;
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(stem) = exe.file_stem()
    {
        return stem.to_string_lossy().to_string();
    }
    "perry-app".to_string()
}

// ============================================================================
// Atomic install
// ============================================================================

/// Publish a desktop update with a completed `<target>.prev` backup first.
/// Regular files use one rename; macOS directories use a native swap. Windows
/// needs `replace_in_use` when a program that runs has no second name.
/// Unsupported platforms/filesystems fail without removing the live target.
/// This is namespace atomicity, not power-loss durability or a snapshot of
/// concurrently modified bundles. See the updater guide for recovery states.
/// Returns 1 after publication, even if subsequent cleanup fails, or 0 on error.
#[unsafe(no_mangle)]
pub extern "C" fn perry_updater_install(staged_path_val: i64, target_path_val: i64) -> i64 {
    let staged = match unsafe { extract_str(staged_path_val) } {
        Some(s) => s,
        None => return 0,
    };
    let target = match unsafe { extract_str(target_path_val) } {
        Some(s) => s,
        None => return 0,
    };
    i64::from(install_with(&staged, &target, &mut publish_path))
}

fn install_with<F>(staged: &str, target: &str, publish: &mut F) -> bool
where
    F: FnMut(&str, &str) -> std::io::Result<()>,
{
    install_with_io(staged, target, publish, &mut snapshot_backup)
}

fn install_with_io<F, B>(staged: &str, target: &str, publish: &mut F, backup: &mut B) -> bool
where
    F: FnMut(&str, &str) -> std::io::Result<()>,
    B: FnMut(&str, &std::path::Path) -> std::io::Result<()>,
{
    let Ok((staged, target, prev)) = install_paths(staged, target) else {
        return false;
    };
    let mut scratch = None;
    if std::path::Path::new(&target).exists() {
        let Ok(prepared) = PreparedBackup::new(&target) else {
            return false;
        };
        let snapshot = prepared.0.join("snapshot");
        if backup(&target, &snapshot).is_err() {
            return false;
        }
        // Another copy of the program installed this version already. A backup
        // of it would take the place of the old version.
        if !std::path::Path::new(&staged).is_dir() {
            let Some(new) = compute_sha256_hex(&staged) else {
                return false;
            };
            if compute_sha256_hex(snapshot.to_str().unwrap()) == Some(new) {
                let _ = remove_path(&staged);
                return true;
            }
        }
        if publish(snapshot.to_str().unwrap(), &prev).is_err() {
            return false;
        }
        // The fresh backup now holds the current live version, so a later
        // rollback swap is safe again. Clearing earlier would re-expose a
        // stale broken prev when this install fails before the backup
        // publishes.
        let _ = remove_path(&format!("{}.rollback", prev));
        scratch = Some(prepared);
    }

    // Execute permission must be in place before the new entry becomes live.
    #[cfg(unix)]
    let original_permissions = {
        use std::os::unix::fs::PermissionsExt;
        if std::path::Path::new(&staged).is_file() {
            let Ok(metadata) = std::fs::metadata(&staged) else {
                return false;
            };
            let permissions = metadata.permissions();
            // On disk before the rename, or a power failure can leave the
            // name of the program on an incomplete file.
            let ready = std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))
                .and_then(|()| std::fs::File::open(&staged)?.sync_all());
            if ready.is_err() {
                return false;
            }
            Some(permissions)
        } else {
            None
        }
    };
    // As above. Windows flushes only what is open for writing.
    #[cfg(windows)]
    if std::fs::OpenOptions::new()
        .write(true)
        .open(&staged)
        .and_then(|file| file.sync_all())
        .is_err()
    {
        return false;
    }
    if publish(&staged, &target).is_err() {
        #[cfg(unix)]
        if let Some(permissions) = original_permissions {
            let _ = std::fs::set_permissions(&staged, permissions);
        }
        return false;
    }
    // A directory exchange leaves the old tree at staged. Backup already
    // exists at prev, so interruption or cleanup failure cannot strand it.
    let _ = remove_path(&staged);
    drop(scratch);
    true
}

/// Restore a completed backup without first removing the live target.
/// Uncertified directory protocols return 0 without mutation.
#[unsafe(no_mangle)]
pub extern "C" fn perry_updater_perform_rollback(target_path_val: i64) -> i64 {
    let target = match unsafe { extract_str(target_path_val) } {
        Some(s) => s,
        None => return 0,
    };
    i64::from(perform_rollback_with(&target, &mut publish_path))
}

fn perform_rollback_with<F>(target: &str, publish: &mut F) -> bool
where
    F: FnMut(&str, &str) -> std::io::Result<()>,
{
    // Derive `.prev` from the normalized target, mirroring install_paths: a
    // caller-supplied trailing separator must not resolve the backup inside
    // the target bundle.
    let Ok(normalized) = normalized_path(target) else {
        return false;
    };
    let Some(target) = normalized.to_str() else {
        return false;
    };
    let prev = format!("{}.prev", target);
    let marker = format!("{}.rollback", prev);
    // The marker is write-ahead intent, not proof: the swap may have
    // committed, or the process may have died between the marker write and
    // the swap, in which case prev still holds the only good backup. It names
    // the backup, so prev being that same file means there was no swap. In
    // every other case the armed path swaps nothing and deletes nothing; the
    // next install refreshes prev and clears the marker.
    let backup = file_identity(&prev);
    if std::path::Path::new(&marker).exists()
        && (backup.is_empty() || std::fs::read_to_string(&marker).ok() != Some(backup.clone()))
    {
        return true;
    }
    let Ok((prev, target)) = replacement_paths(&prev, target) else {
        return false;
    };
    if std::fs::write(&marker, backup).is_err() {
        return false;
    }
    if publish(&prev, &target).is_err() {
        // An atomic rename either commits or does not, so a failed publish
        // leaves no swap to record; drop the intent so a later rollback can
        // retry from the intact backup.
        let _ = remove_path(&marker);
        return false;
    }
    // A successful directory swap puts the broken version at prev. Cleanup
    // is not part of the publication result; leaving the marker armed when
    // cleanup fails makes every later attempt stop without touching either
    // path, since the armed branch cannot tell a completed swap from a
    // crashed one.
    if remove_path(&prev).is_ok() {
        let _ = remove_path(&marker);
    }
    true
}

/// Volume and number of a file or directory. The number stays with it when it
/// is renamed.
fn file_id(path: &str) -> std::io::Result<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = std::fs::symlink_metadata(path)?;
        Ok((metadata.dev(), metadata.ino()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows_sys::Win32::Storage::FileSystem as fs;
        let file = std::fs::OpenOptions::new()
            .access_mode(fs::FILE_READ_ATTRIBUTES)
            .custom_flags(fs::FILE_FLAG_BACKUP_SEMANTICS | fs::FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        // SAFETY: plain integers, for which zero is a value.
        let mut info: fs::BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: the handle and the structure outlive the call.
        if unsafe { fs::GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let number = u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow);
        Ok((u64::from(info.dwVolumeSerialNumber), number))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

/// Empty when unknown.
fn file_identity(path: &str) -> String {
    file_id(path).map_or(String::new(), |(_, number)| number.to_string())
}

fn invalid_paths() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        "unsupported updater paths",
    )
}

fn normalized_path(path: &str) -> std::io::Result<std::path::PathBuf> {
    let path = std::path::Path::new(path);
    let name = path.file_name().ok_or_else(invalid_paths)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."));
    Ok(parent.canonicalize()?.join(name))
}

fn checked_metadata(path: &std::path::Path) -> std::io::Result<Option<std::fs::Metadata>> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() || meta.is_dir() => Ok(Some(meta)),
        Ok(_) => Err(invalid_paths()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

fn replacement_paths(source: &str, target: &str) -> std::io::Result<(String, String)> {
    if !cfg!(any(target_os = "macos", target_os = "linux", windows)) {
        return Err(invalid_paths());
    }
    let source = normalized_path(source)?;
    let target = normalized_path(target)?;
    let src = checked_metadata(&source)?.ok_or_else(invalid_paths)?;
    let dst = checked_metadata(&target)?;
    if source == target
        || source.starts_with(&target)
        || target.starts_with(&source)
        || (src.is_dir() && !cfg!(target_os = "macos"))
        || dst.as_ref().is_some_and(|m| m.is_dir() != src.is_dir())
    {
        return Err(invalid_paths());
    }
    let parent = target.parent().and_then(|parent| parent.to_str());
    let parent = file_id(parent.ok_or_else(invalid_paths)?)?;
    let source = source.to_str().ok_or_else(invalid_paths)?.to_owned();
    let target = target.to_str().ok_or_else(invalid_paths)?.to_owned();
    let id = file_id(&source)?;
    if id.0 != parent.0 || (dst.is_some() && !on_volume_but_not(&target, id)?) {
        return Err(invalid_paths());
    }
    Ok((source, target))
}

/// Whether `path` is another file than `id`, on the same volume.
fn on_volume_but_not(path: &str, id: (u64, u64)) -> std::io::Result<bool> {
    let other = file_id(path)?;
    Ok(other.0 == id.0 && other.1 != id.1)
}

fn install_paths(staged: &str, target: &str) -> std::io::Result<(String, String, String)> {
    let (staged, target) = replacement_paths(staged, target)?;
    let prev = format!("{}.prev", target);
    let prev_meta = checked_metadata(std::path::Path::new(&prev))?;
    let stage_meta = std::fs::metadata(&staged)?;
    if staged == prev
        || std::path::Path::new(&staged).starts_with(&prev)
        || std::path::Path::new(&prev).starts_with(&staged)
        || prev_meta
            .as_ref()
            .is_some_and(|m| m.is_dir() != stage_meta.is_dir())
    {
        return Err(invalid_paths());
    }
    if prev_meta.is_some() && !on_volume_but_not(&prev, file_id(&staged)?)? {
        return Err(invalid_paths());
    }
    Ok((staged, target, prev))
}

// An exclusively-created sibling directory owns only this attempt's scratch.
// An interrupted process can leave it behind, but never an incomplete prev.
struct PreparedBackup(std::path::PathBuf);

impl PreparedBackup {
    fn new(target: &str) -> std::io::Result<Self> {
        static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::path::PathBuf::from(format!(
            "{}.prev.prepare-{}-{}",
            target,
            std::process::id(),
            sequence
        ));
        std::fs::create_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for PreparedBackup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn snapshot_backup(target: &str, snapshot: &std::path::Path) -> std::io::Result<()> {
    if std::path::Path::new(target).is_file() {
        let linked = std::fs::hard_link(target, snapshot);
        // FAT and exFAT have no links.
        #[cfg(windows)]
        let linked = linked.or_else(|_| {
            std::fs::copy(target, snapshot)?;
            let copy = std::fs::OpenOptions::new().write(true).open(snapshot)?;
            copy.sync_all()
        });
        return linked;
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::ffi::OsStrExt;
        unsafe extern "C" {
            fn copyfile(
                from: *const std::ffi::c_char,
                to: *const std::ffi::c_char,
                state: *mut std::ffi::c_void,
                flags: u32,
            ) -> i32;
        }
        let from = std::ffi::CString::new(target)?;
        let to = std::ffi::CString::new(snapshot.as_os_str().as_bytes())?;
        // copyfile.h: ALL includes stat/ACL/xattrs/data; recursive clone
        // preserves symlinks and requires a nonexistent snapshot destination.
        let flags = 0xf | (1 << 15) | (1 << 24);
        // SAFETY: NUL-terminated paths outlive the call; null requests no state.
        if unsafe { copyfile(from.as_ptr(), to.as_ptr(), std::ptr::null_mut(), flags) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    Err(invalid_paths())
}

fn publish_path(from: &str, to: &str) -> std::io::Result<()> {
    if std::path::Path::new(from).is_dir() && std::path::Path::new(to).exists() {
        #[cfg(target_os = "macos")]
        {
            unsafe extern "C" {
                fn renamex_np(
                    from: *const std::ffi::c_char,
                    to: *const std::ffi::c_char,
                    flags: u32,
                ) -> i32;
            }
            let from = std::ffi::CString::new(from)?;
            let to = std::ffi::CString::new(to)?;
            // SAFETY: both C strings are live; RENAME_SWAP is 2 in sys/stdio.h.
            if unsafe { renamex_np(from.as_ptr(), to.as_ptr(), 2) } != 0 {
                return Err(std::io::Error::last_os_error());
            }
            return Ok(());
        }
        #[cfg(not(target_os = "macos"))]
        return Err(invalid_paths());
    }
    let renamed = std::fs::rename(from, to);
    #[cfg(windows)]
    if matches!(&renamed, Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied)
        && std::path::Path::new(to).is_file()
    {
        return replace_in_use(from, to, |from, to| std::fs::hard_link(from, to));
    }
    renamed
}

/// Windows does not replace the only name of a program that runs. With a
/// second name it does, in one step. Without hard links the program moves
/// aside first, and comes back when the new one cannot take its place.
/// What stays under the second name is deleted by a later start, in
/// `removeLeftovers` of the TypeScript half.
#[cfg(windows)]
fn replace_in_use<L>(from: &str, to: &str, link: L) -> std::io::Result<()>
where
    L: Fn(&str, &str) -> std::io::Result<()>,
{
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let sequence = SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let aside = format!("{to}.replaced-{}-{sequence}", std::process::id());
    if link(to, &aside).is_ok() {
        let replaced = std::fs::rename(from, to);
        // Refused for a program that runs, unless `to` still names it too.
        let _ = std::fs::remove_file(&aside);
        if replaced.is_ok() {
            return replaced;
        }
    }
    std::fs::rename(to, &aside)?;
    if let Err(error) = std::fs::rename(from, to) {
        std::fs::rename(&aside, to)?;
        return Err(error);
    }
    let _ = std::fs::remove_file(&aside);
    Ok(())
}

fn remove_path(p: &str) -> std::io::Result<()> {
    let path = std::path::Path::new(p);
    if !path.exists() {
        return Ok(());
    }
    if path.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

// ============================================================================
// Detached relaunch
// ============================================================================

/// Spawn `exe_path` as a detached child process and return the child's PID,
/// or -1.0 on failure. The caller is expected to call `process.exit(0)`
/// shortly after — that's how the running process hands off to the new one.
///
/// No args are passed in v1; callers that need argv must wait until the
/// runtime exposes a NaN-boxed array reader here. For most autoupdate flows
/// the relaunched binary does not need extra args (it inspects its own
/// sentinel file at startup).
#[unsafe(no_mangle)]
pub extern "C" fn perry_updater_relaunch(exe_path_val: i64) -> f64 {
    let exe = match unsafe { extract_str(exe_path_val) } {
        Some(s) => s,
        None => return -1.0,
    };

    // Reuse the runtime's shared detached-spawn helper rather than
    // duplicating the per-OS setsid / DETACHED_PROCESS dance. Keeps the
    // detach behavior (and its quirks) in exactly one place.
    let start = || perry_runtime::child_process::spawn_detached_command(&exe, &[], None);
    let pid = start();
    // Windows starts no file that somebody has open for writing: a second copy
    // that installs the same version, or a virus scanner. It takes moments.
    #[cfg(windows)]
    let pid = pid.or_else(|| {
        (0..20).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            start()
        })
    });
    pid.map_or(-1.0, f64::from)
}

#[cfg(test)]
#[path = "desktop_tests.rs"]
mod tests;
