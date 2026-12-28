//! The memory of the computer and of this process.

/// The memory this process can get: the computer's, or less where a control
/// group limits it.
pub(super) fn available() -> Option<u64> {
    physical().into_iter().chain(cgroup_limit()).min()
}

/// The memory limit of the control group this process runs in, or of one
/// around it.
fn cgroup_limit() -> Option<u64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let groups = std::fs::read_to_string("/proc/self/cgroup").ok()?;
    cgroup_limit_in(std::path::Path::new("/sys/fs/cgroup"), &groups)
}

/// `groups` is `/proc/self/cgroup`: `0::<path>` names the group of version 2,
/// `<n>:<controllers>:<path>` one of version 1. A group without a limit says
/// `max` (version 2) or a number no computer reaches (version 1).
fn cgroup_limit_in(root: &std::path::Path, groups: &str) -> Option<u64> {
    let limits = groups.lines().filter_map(|line| {
        let mut parts = line.splitn(3, ':');
        let (_, controllers, path) = (parts.next()?, parts.next()?, parts.next()?);
        let (root, file) = if controllers.is_empty() {
            (root.to_path_buf(), "memory.max")
        } else if controllers.split(',').any(|c| c == "memory") {
            (root.join("memory"), "memory.limit_in_bytes")
        } else {
            return None;
        };
        let own = root.join(path.trim().trim_start_matches('/'));
        own.ancestors()
            .take_while(|group| group.starts_with(&root))
            .filter_map(|group| std::fs::read_to_string(group.join(file)).ok())
            .filter_map(|limit| limit.trim().parse::<u64>().ok())
            .min()
    });
    limits.min()
}

/// The memory this process holds.
#[cfg(not(any(target_os = "macos", windows)))]
pub(super) fn resident() -> Option<u64> {
    perry_codegen::workers::resident_bytes().map(|(resident, _)| resident)
}

/// ` (resident 817 MiB)`, for the end of a line, or nothing.
pub(super) fn resident_note() -> String {
    resident().map_or(String::new(), |held| {
        format!(" (resident {:.0} MiB)", held as f64 / 1_048_576.0)
    })
}

#[cfg(target_os = "macos")]
pub(super) fn resident() -> Option<u64> {
    // SAFETY: the call fills the version of the struct it is asked for, which
    // is plain numbers.
    unsafe {
        let mut usage: libc::rusage_info_v0 = std::mem::zeroed();
        let into = std::ptr::addr_of_mut!(usage).cast();
        let failed = libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V0, into) != 0;
        (!failed).then_some(usage.ri_phys_footprint)
    }
}

#[cfg(windows)]
pub(super) fn resident() -> Option<u64> {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: the call fills the struct, plain numbers, whose size it is told.
    unsafe {
        let mut counters: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let ok = K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) != 0;
        ok.then_some(counters.WorkingSetSize as u64)
    }
}

/// Return memory the allocators hold but nobody uses to the system: the
/// compiler's own, and the C library's, which LLVM allocates from.
pub(super) fn return_freed() {
    #[cfg(all(unix, target_pointer_width = "64", not(test)))]
    {
        unsafe extern "C" {
            fn mi_collect(force: bool);
        }
        // SAFETY: only frees pages nothing is allocated in.
        unsafe { mi_collect(true) };
    }
    perry_codegen::workers::return_freed_c_heap();
}

#[cfg(unix)]
fn physical() -> Option<u64> {
    // SAFETY: `sysconf` reads a constant of the system.
    let (pages, size) = unsafe {
        (
            libc::sysconf(libc::_SC_PHYS_PAGES),
            libc::sysconf(libc::_SC_PAGESIZE),
        )
    };
    u64::try_from(pages)
        .ok()?
        .checked_mul(u64::try_from(size).ok()?)
}

#[cfg(windows)]
fn physical() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: the call fills the struct, plain numbers, whose size it is told.
    unsafe {
        let mut status: MEMORYSTATUSEX = std::mem::zeroed();
        status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut status) != 0).then_some(status.ullTotalPhys)
    }
}

#[cfg(not(any(unix, windows)))]
fn physical() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(root: &std::path::Path, path: &str, file: &str, limit: &str) {
        let dir = root.join(path);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(file), format!("{limit}\n")).unwrap();
    }

    #[test]
    fn the_lowest_limit_around_the_process_counts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        group(root, "a.slice/b.scope", "memory.max", "max");
        assert_eq!(cgroup_limit_in(root, "0::/a.slice/b.scope\n"), None);
        group(root, "a.slice", "memory.max", "3000");
        assert_eq!(cgroup_limit_in(root, "0::/a.slice/b.scope\n"), Some(3000));
        group(root, "a.slice/b.scope", "memory.max", "2000");
        assert_eq!(cgroup_limit_in(root, "0::/a.slice/b.scope\n"), Some(2000));
        // A container sees its own group at the root.
        group(root, "", "memory.max", "1000");
        assert_eq!(cgroup_limit_in(root, "0::/not/there\n"), Some(1000));
    }

    #[test]
    fn a_version_1_limit_counts_too() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        group(root, "memory/docker/x", "memory.limit_in_bytes", "4000");
        let groups = "5:cpu,cpuacct:/docker/x\n4:memory:/docker/x\n0::/\n";
        assert_eq!(cgroup_limit_in(root, groups), Some(4000));
        assert_eq!(cgroup_limit_in(root, "5:cpu:/docker/x\n"), None);
    }

    #[test]
    fn this_process_and_computer_have_memory() {
        if cfg!(any(target_os = "linux", target_os = "macos", windows)) {
            assert!(resident().unwrap() > 0);
            assert!(available().unwrap() > resident().unwrap() / 2);
        }
    }
}
