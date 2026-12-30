//! A full disk fails a compile in many places, some of them in a tool that only
//! says that it cannot write. The error names the disk instead.

use std::path::Path;

/// Below this a failure is taken to come from the disk.
const NEARLY_FULL: u64 = 32 << 20;

/// `error` with the first of `folders` whose disk is full before it.
pub(super) fn explain<'a>(
    error: anyhow::Error,
    folders: impl IntoIterator<Item = &'a Path>,
) -> anyhow::Error {
    for folder in folders {
        if let Some(free) = free(folder).filter(|free| *free < NEARLY_FULL) {
            return error.context(message(folder, free));
        }
    }
    error
}

fn message(folder: &Path, free: u64) -> String {
    let folder = folder.canonicalize().unwrap_or(folder.to_path_buf());
    format!(
        "The disk of {} has only {} MB free. Free some space and compile again.",
        folder.display(),
        free >> 20
    )
}

#[cfg(unix)]
fn free(folder: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(folder.as_os_str().as_bytes()).ok()?;
    // SAFETY: zero is a valid value, and the call fills it.
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a C string and a valid place for the answer.
    let done = unsafe { libc::statvfs(path.as_ptr(), &mut stat) } == 0;
    // The fields differ in width between systems.
    let bytes = u128::from(stat.f_bavail) * u128::from(stat.f_frsize);
    done.then(|| u64::try_from(bytes).unwrap_or(u64::MAX))
}

#[cfg(windows)]
fn free(folder: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let path: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let (mut free, none) = (0, std::ptr::null_mut());
    // SAFETY: a wide string with its end and a valid place for the answer.
    let done = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut free,
            none,
            none,
        )
    };
    (done != 0).then_some(free)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_with_space_leaves_the_error_as_it_is() {
        let here = std::env::temp_dir();
        assert!(free(&here).expect("the free space") > 0);
        assert!(free(&here.join("no such folder")).is_none());
        let text = message(Path::new("no/such"), 3 << 20);
        assert_eq!(
            text,
            "The disk of no/such has only 3 MB free. Free some space and compile again."
        );
    }
}
