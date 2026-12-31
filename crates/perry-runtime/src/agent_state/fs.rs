//! `std::fs` with the agent's current directory: each path argument a
//! program supplied goes through [`super::os_path`] at the syscall. A drop-in
//! for `use std::fs;` in the runtime's file-system surfaces (types are
//! std's). `OpenOptions::open` takes the resolved path at its call site:
//! `opts.open(os_path_str(p))`.
//!
//! A symlink's *target* is stored as written (relative targets are relative
//! to the link), so only the link path is resolved.

use std::io;
use std::path::{Path, PathBuf};

pub use std::fs::{
    DirBuilder, DirEntry, File, FileTimes, FileType, Metadata, OpenOptions, Permissions, ReadDir,
};

use super::os_path;

pub fn metadata<P: AsRef<Path>>(path: P) -> io::Result<Metadata> {
    std::fs::metadata(os_path(path.as_ref()))
}

pub fn symlink_metadata<P: AsRef<Path>>(path: P) -> io::Result<Metadata> {
    std::fs::symlink_metadata(os_path(path.as_ref()))
}

pub fn read_dir<P: AsRef<Path>>(path: P) -> io::Result<ReadDir> {
    let entries = std::fs::read_dir(os_path(path.as_ref()));
    // For a path that is no directory Windows has one code, which libuv reads
    // as ENOENT everywhere but here.
    #[cfg(windows)]
    let entries = entries.map_err(|err| match err.raw_os_error() {
        Some(code) if code == windows_sys::Win32::Foundation::ERROR_DIRECTORY.cast_signed() => {
            io::ErrorKind::NotADirectory.into()
        }
        _ => err,
    });
    entries
}

pub fn read<P: AsRef<Path>>(path: P) -> io::Result<Vec<u8>> {
    std::fs::read(os_path(path.as_ref()))
}

pub fn read_to_string<P: AsRef<Path>>(path: P) -> io::Result<String> {
    std::fs::read_to_string(os_path(path.as_ref()))
}

pub fn write<P: AsRef<Path>, C: AsRef<[u8]>>(path: P, contents: C) -> io::Result<()> {
    std::fs::write(os_path(path.as_ref()), contents)
}

pub fn create_dir<P: AsRef<Path>>(path: P) -> io::Result<()> {
    std::fs::create_dir(os_path(path.as_ref()))
}

pub fn create_dir_all<P: AsRef<Path>>(path: P) -> io::Result<()> {
    std::fs::create_dir_all(os_path(path.as_ref()))
}

pub fn remove_file<P: AsRef<Path>>(path: P) -> io::Result<()> {
    let path = os_path(path.as_ref());
    // `unlink` takes any link; Windows removes a link to a directory as a directory.
    #[cfg(windows)]
    if std::fs::symlink_metadata(&path)
        .is_ok_and(|found| std::os::windows::fs::FileTypeExt::is_symlink_dir(&found.file_type()))
    {
        return std::fs::remove_dir(path);
    }
    std::fs::remove_file(path)
}

pub fn remove_dir<P: AsRef<Path>>(path: P) -> io::Result<()> {
    std::fs::remove_dir(os_path(path.as_ref()))
}

pub fn remove_dir_all<P: AsRef<Path>>(path: P) -> io::Result<()> {
    std::fs::remove_dir_all(os_path(path.as_ref()))
}

pub fn rename<P: AsRef<Path>, Q: AsRef<Path>>(from: P, to: Q) -> io::Result<()> {
    std::fs::rename(os_path(from.as_ref()), os_path(to.as_ref()))
}

pub fn copy<P: AsRef<Path>, Q: AsRef<Path>>(from: P, to: Q) -> io::Result<u64> {
    std::fs::copy(os_path(from.as_ref()), os_path(to.as_ref()))
}

pub fn hard_link<P: AsRef<Path>, Q: AsRef<Path>>(original: P, link: Q) -> io::Result<()> {
    std::fs::hard_link(os_path(original.as_ref()), os_path(link.as_ref()))
}

pub fn read_link<P: AsRef<Path>>(path: P) -> io::Result<PathBuf> {
    let target = std::fs::read_link(os_path(path.as_ref()));
    // Node names a path that is no link EINVAL.
    #[cfg(windows)]
    let target = target.map_err(|err| {
        use windows_sys::Win32::Foundation::{ERROR_INVALID_PARAMETER, ERROR_NOT_A_REPARSE_POINT};
        match err.raw_os_error().map(i32::cast_unsigned) {
            Some(ERROR_NOT_A_REPARSE_POINT) => {
                io::Error::from_raw_os_error(ERROR_INVALID_PARAMETER.cast_signed())
            }
            _ => err,
        }
    });
    target
}

pub fn canonicalize<P: AsRef<Path>>(path: P) -> io::Result<PathBuf> {
    std::fs::canonicalize(os_path(path.as_ref()))
}

pub fn set_permissions<P: AsRef<Path>>(path: P, perm: Permissions) -> io::Result<()> {
    std::fs::set_permissions(os_path(path.as_ref()), perm)
}

pub fn exists<P: AsRef<Path>>(path: P) -> io::Result<bool> {
    std::fs::exists(os_path(path.as_ref()))
}

/// `OpenOptions::open` as Node opens: on Windows a directory opens too, and one
/// that the options would create or empty is EISDIR.
pub fn open_with<P: AsRef<Path>>(options: &mut OpenOptions, path: P) -> io::Result<File> {
    let path = os_path(path.as_ref());
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Foundation::{ERROR_FILE_EXISTS, ERROR_INVALID_FUNCTION};
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;
        options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        options.open(&path).map_err(|err| {
            let exists = err.raw_os_error() == Some(ERROR_FILE_EXISTS.cast_signed());
            if !exists && path.is_dir() {
                return io::Error::from_raw_os_error(ERROR_INVALID_FUNCTION.cast_signed());
            }
            err
        })
    }
    #[cfg(not(windows))]
    options.open(path)
}

/// `File::open`.
pub fn open_file<P: AsRef<Path>>(path: P) -> io::Result<File> {
    File::open(os_path(path.as_ref()))
}

/// `File::create`.
pub fn create_file<P: AsRef<Path>>(path: P) -> io::Result<File> {
    File::create(os_path(path.as_ref()))
}

/// `Path::exists`.
pub fn path_exists<P: AsRef<Path>>(path: P) -> bool {
    os_path(path.as_ref()).exists()
}

/// `Path::is_dir`.
pub fn is_dir<P: AsRef<Path>>(path: P) -> bool {
    os_path(path.as_ref()).is_dir()
}

/// `Path::is_file`.
pub fn is_file<P: AsRef<Path>>(path: P) -> bool {
    os_path(path.as_ref()).is_file()
}

/// `symlink`: the link path resolves, the target is stored as written.
#[cfg(unix)]
pub fn symlink<P: AsRef<Path>, Q: AsRef<Path>>(target: P, link: Q) -> io::Result<()> {
    std::os::unix::fs::symlink(target, os_path(link.as_ref()))
}

/// A link of Windows is made for a file or for a directory, and as Node does,
/// the target decides. Its separators are `\`: a relative target with `/` is
/// stored as given and never resolves.
#[cfg(windows)]
pub fn symlink<P: AsRef<Path>, Q: AsRef<Path>>(target: P, link: Q) -> io::Result<()> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    let link = os_path(link.as_ref());
    let target: Vec<u16> = (target.as_ref().as_os_str().encode_wide())
        .map(|unit| {
            if unit == u16::from(b'/') {
                u16::from(b'\\')
            } else {
                unit
            }
        })
        .collect();
    let target = std::ffi::OsString::from_wide(&target);
    if link.parent().is_some_and(|dir| dir.join(&target).is_dir()) {
        std::os::windows::fs::symlink_dir(target, link)
    } else {
        std::os::windows::fs::symlink_file(target, link)
    }
}
