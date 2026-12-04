//! The agent's current directory. Shared by every JS agent of the program
//! (Node: Workers see the process directory and cannot `chdir`), never the
//! process's: relative paths resolve against it at the syscall boundary.

use std::borrow::Cow;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::RwLock;

static CWD: RwLock<Option<PathBuf>> = RwLock::new(None);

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
        None => std::env::current_dir(),
    }
}

/// [`cwd`] as a lossy string, empty when it cannot be read.
pub fn cwd_string() -> String {
    cwd()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `process.chdir(target)`. An embedded agent checks that `target` (resolved
/// against its directory) is a directory it can enter and records it; the
/// process directory never changes. The `io::Error` kinds match what
/// `chdir(2)` / `SetCurrentDirectory` report.
pub fn set_cwd(target: &str) -> std::io::Result<()> {
    let Some(_) = agent_cwd() else {
        return std::env::set_current_dir(target);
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
