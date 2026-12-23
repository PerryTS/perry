//! The agent's current directory. Shared by every JS agent of the program
//! (Node: Workers see the process directory and cannot `chdir`), never the
//! process's: relative paths resolve against it at the syscall boundary.

use std::borrow::Cow;
use std::cell::RefCell;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::RwLock;

static CWD: RwLock<Option<PathBuf>> = RwLock::new(None);

/// How often the program changed the process's directory.
static PROCESS_DIR_CHANGES: AtomicU64 = AtomicU64::new(0);

crate::perry_thread_local! {
    /// The process's directory as this thread last read it, and the
    /// [`PROCESS_DIR_CHANGES`] of that read.
    static PROCESS_DIR: RefCell<Option<(u64, PathBuf)>> = const { RefCell::new(None) };
}

/// Every thread reads the process's directory again at its next [`cwd`].
pub fn process_dir_changed() {
    PROCESS_DIR_CHANGES.fetch_add(1, Ordering::Release);
}

/// The process's directory, read once per change, as Node does
/// (lib/internal/bootstrap/switches/does_own_process_state.js, and the shared
/// counter of lib/internal/worker.js): a directory that is renamed or removed
/// keeps the name the program entered it by.
fn process_dir() -> std::io::Result<PathBuf> {
    // Read before the directory: a change in between is seen next time.
    let changes = PROCESS_DIR_CHANGES.load(Ordering::Acquire);
    let known = PROCESS_DIR.try_with(|known| match &*known.borrow() {
        Some((at, dir)) if *at == changes => Some(dir.clone()),
        _ => None,
    });
    if let Ok(Some(dir)) = known {
        return Ok(dir);
    }
    let dir = std::env::current_dir()?;
    let _ = PROCESS_DIR.try_with(|known| *known.borrow_mut() = Some((changes, dir.clone())));
    Ok(dir)
}

pub(super) fn install(dir: PathBuf) {
    *CWD.write().unwrap_or_else(|e| e.into_inner()) = Some(dir);
}

pub(super) fn uninstall() {
    *CWD.write().unwrap_or_else(|e| e.into_inner()) = None;
}

fn agent_cwd() -> Option<PathBuf> {
    if !super::active() {
        return None;
    }
    CWD.read().ok().and_then(|guard| guard.clone())
}

/// The current directory: the agent's, or the process's in a stock program.
pub fn cwd() -> std::io::Result<PathBuf> {
    match agent_cwd() {
        Some(dir) => Ok(dir),
        None => process_dir(),
    }
}

/// [`cwd`] as a lossy string, empty when it cannot be read.
pub fn cwd_string() -> String {
    cwd()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The directory as it is named now, for the `path` of a failed `chdir`
/// (Node asks libuv there, not its kept answer). Lossy, empty when it cannot
/// be read.
pub(crate) fn current_cwd_string() -> String {
    agent_cwd()
        .map_or_else(std::env::current_dir, Ok)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `process.chdir(target)`. An embedded agent checks that `target` (resolved
/// against its directory) is a directory it can enter and records it; the
/// process directory never changes. The `io::Error` kinds match what
/// `chdir(2)` / `SetCurrentDirectory` report.
pub fn set_cwd(target: &str) -> std::io::Result<()> {
    let Some(_) = agent_cwd() else {
        std::env::set_current_dir(target)?;
        process_dir_changed();
        return Ok(());
    };
    let resolved = normalize(&os_path(Path::new(target)));
    let meta = std::fs::metadata(&resolved)?;
    if !meta.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotADirectory,
            "not a directory",
        ));
    }
    // A directory we cannot list is one `chdir` would refuse.
    std::fs::read_dir(&resolved)?;
    install(resolved);
    Ok(())
}

/// `path` as the OS must see it: in an embedded agent a relative path is
/// joined to the agent's directory; anything else (and every path in a stock
/// program) is returned unchanged.
///
/// Windows forms: `x` and `.\x` join the directory; `\x` takes the
/// directory's root (drive or UNC share); `C:x` joins the directory when it
/// is on drive `C:`, else that drive's root (the per-drive directories are
/// process state too); `C:\x`, `\\server\share\x` and `\\?\` paths are
/// absolute.
pub fn os_path(path: &Path) -> Cow<'_, Path> {
    let Some(dir) = agent_cwd() else {
        return Cow::Borrowed(path);
    };
    resolve_against(&dir, path)
}

/// [`os_path`] for a `&str`.
pub fn os_path_str(path: &str) -> Cow<'_, Path> {
    os_path(Path::new(path))
}

pub(crate) fn resolve_against<'a>(dir: &Path, path: &'a Path) -> Cow<'a, Path> {
    if path.as_os_str().is_empty() || path.is_absolute() {
        return Cow::Borrowed(path);
    }
    let mut components = path.components();
    match components.next() {
        Some(Component::Prefix(prefix)) => {
            // `C:x` (drive-relative): `is_absolute` is false for it.
            let rest: PathBuf = components.collect();
            let drive_dir = match (prefix.kind(), dir_prefix(dir)) {
                (Prefix::Disk(d), Some(Prefix::Disk(c)))
                | (Prefix::Disk(d), Some(Prefix::VerbatimDisk(c)))
                    if d.eq_ignore_ascii_case(&c) =>
                {
                    dir.to_path_buf()
                }
                _ => {
                    let mut root = PathBuf::from(prefix.as_os_str());
                    root.push("\\");
                    root
                }
            };
            Cow::Owned(drive_dir.join(rest))
        }
        Some(Component::RootDir) => {
            // `\x` on Windows: the root of the directory's drive or share.
            let mut root = PathBuf::new();
            for c in dir.components() {
                match c {
                    Component::Prefix(_) | Component::RootDir => root.push(c.as_os_str()),
                    _ => break,
                }
            }
            if root.as_os_str().is_empty() {
                return Cow::Borrowed(path);
            }
            Cow::Owned(root.join(components.as_path()))
        }
        _ => Cow::Owned(dir.join(path)),
    }
}

fn dir_prefix(dir: &Path) -> Option<Prefix<'_>> {
    match dir.components().next() {
        Some(Component::Prefix(p)) => Some(p.kind()),
        _ => None,
    }
}

/// Lexically fold `.` and `..` so the recorded directory reads like the one
/// `process.cwd()` returns after a real `chdir` (no symlink resolution, as
/// libuv's `uv_cwd` after `chdir` of a non-canonical path on Windows).
pub(crate) fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                let at_root = matches!(
                    out.components().next_back(),
                    None | Some(Component::RootDir) | Some(Component::Prefix(_))
                );
                if !at_root {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}
