//! How many arenas of the C library LLVM allocates from (Linux, glibc).
//!
//! Rust's allocations in the compiler are mimalloc's, LLVM's are the C
//! library's. glibc gives every thread an arena of its own, up to eight per
//! processor, and what a finished job freed in one serves no thread of another:
//! at the peak of a large debug build about half of the resident memory was
//! free.
//!
//! A debug build bounds them. Threads that share an arena wait for each other,
//! so there are as many as let few of the running jobs meet: with four the
//! kernel worked more than twice as much, with eight a fifth more. Other builds
//! stay as they are: the bound saved little there.

/// See above.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const ARENAS: libc::c_int = 8;

/// Bound the arenas in a `debug` build, before its workers ask for theirs. A
/// bound the user set in the environment stays.
pub(super) fn apply(debug: bool) {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        let set = std::env::var_os("MALLOC_ARENA_MAX").is_some();
        let tunables = std::env::var("GLIBC_TUNABLES").unwrap_or_default();
        if debug && !set && !tunables.contains("glibc.malloc.arena_max") {
            // SAFETY: takes numbers only and sets one of the allocator's.
            unsafe { libc::mallopt(libc::M_ARENA_MAX, ARENAS) };
        }
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    let _ = debug;
}
