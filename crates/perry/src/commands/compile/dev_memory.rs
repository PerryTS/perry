//! How much memory a `perry dev` session may hold.
//!
//! A session keeps every module of the program. It gives that up, and never
//! the build, where the compiler gets too large for the machine.

use std::sync::OnceLock;

/// The part of the memory the compiler may hold with a session.
const SHARE: u64 = 4;

const MIB: u64 = 1 << 20;

/// `None` while the compiler holds no more than a session may; otherwise what
/// to tell the user. Memory that is free but not returned does not count.
pub(super) fn too_large() -> Option<String> {
    let limit = limit()?;
    if resident()? <= limit {
        return None;
    }
    return_freed();
    let held = resident()?;
    (held > limit).then(|| {
        format!(
            "session dropped: the compiler holds {} MB, and with a session it may hold {} MB. \
             Rebuilds collect every module.",
            held / MIB,
            limit / MIB
        )
    })
}

/// `PERRY_DEV_SESSION_MB`, or a quarter of the memory this process can get.
fn limit() -> Option<u64> {
    static LIMIT: OnceLock<Option<u64>> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        let set = std::env::var("PERRY_DEV_SESSION_MB").ok();
        if let Some(set) = set.and_then(|value| value.trim().parse::<u64>().ok()) {
            return Some(set.saturating_mul(MIB));
        }
        let all = physical().into_iter().chain(cgroup_limit()).min()?;
        Some(all / SHARE)
    })
}

/// The memory limit of the control group this process runs in, or of one
/// around it.
fn cgroup_limit() -> Option<u64> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let groups = std::fs::read_to_string("/proc/self/cgroup").ok()?;
    let own = groups.lines().find_map(|line| line.strip_prefix("0::"))?;
    let root = std::path::Path::new("/sys/fs/cgroup");
    let own = root.join(own.trim().trim_start_matches('/'));
    own.ancestors()
        .take_while(|group| group.starts_with(root))
        .filter_map(|group| std::fs::read_to_string(group.join("memory.max")).ok())
        .filter_map(|limit| limit.trim().parse::<u64>().ok())
        .min()
}

#[cfg(not(target_os = "macos"))]
fn resident() -> Option<u64> {
    perry_codegen::workers::resident_bytes().map(|(resident, _)| resident)
}

#[cfg(target_os = "macos")]
fn resident() -> Option<u64> {
    // SAFETY: the call fills the version of the struct it is asked for, which
    // is plain numbers.
    unsafe {
        let mut usage: libc::rusage_info_v0 = std::mem::zeroed();
        let into = std::ptr::addr_of_mut!(usage).cast();
        let failed = libc::proc_pid_rusage(libc::getpid(), libc::RUSAGE_INFO_V0, into) != 0;
        (!failed).then_some(usage.ri_phys_footprint)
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
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: only frees pages nothing is allocated in.
    unsafe {
        libc::malloc_trim(0);
    }
}

fn physical() -> Option<u64> {
    #[cfg(unix)]
    {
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
    #[cfg(not(unix))]
    None
}
