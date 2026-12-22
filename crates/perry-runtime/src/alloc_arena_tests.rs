//! The first arena mimalloc creates is 64 MiB, and `MIMALLOC_ARENA_RESERVE` still sets it.
//!
//! mimalloc reserves its first arena on the process's first allocation, long before any Perry
//! code runs, and writes the arena's bitmaps (sized for the whole reservation) right then. The
//! vendored build makes 64 MiB the compile-time default (`third_party/libmimalloc-sys/build.rs`,
//! `MI_DEFAULT_ARENA_RESERVE`) instead of upstream's 1 GiB, so a program's startup does not
//! write the bitmap headers of a gigabyte it will never use. A setting applied after the first
//! allocation would leave the option reading 64 MiB while the arena already is 1 GiB (#6882),
//! so these tests read back the size of the arena mimalloc actually created, not the option.
//!
//! Each case runs in a fresh child process (this test binary, filtered to the probe), so its
//! first allocation happens under the environment the case sets.

use std::process::Command;

const MIB: usize = 1024 * 1024;
const PROBE_ENV: &str = "PERRY_FIRST_ARENA_PROBE";
const PROBE_TEST: &str = "alloc_arena_tests::first_arena_probe";

unsafe extern "C" {
    // mimalloc's own accessors (the vendored static library, `arena.c` / `init.c`).
    fn _mi_subproc_main() -> *mut libc::c_void;
    fn mi_arena_from_index(subproc: *mut libc::c_void, idx: usize) -> *mut libc::c_void;
    fn mi_arena_area(arena_id: *mut libc::c_void, size: *mut usize) -> *mut libc::c_void;
}

/// Size in bytes of the first arena this process's mimalloc created.
fn first_arena_size() -> usize {
    // Make sure the allocator has served this process (it has: the test harness allocates).
    std::hint::black_box(Box::new(1u64));
    let mut size = 0usize;
    // SAFETY: the main subprocess is static; arena 0 exists once anything was allocated and
    // arenas are never removed; `mi_arena_area` only reads the arena header.
    let start = unsafe {
        let arena = mi_arena_from_index(_mi_subproc_main(), 0);
        assert!(
            !arena.is_null(),
            "mimalloc has no arena after an allocation"
        );
        mi_arena_area(arena, &mut size)
    };
    assert!(!start.is_null());
    size
}

/// Runs only as the child of [`first_arena_size_in_child`]; prints the first arena's size.
#[test]
fn first_arena_probe() {
    if std::env::var_os(PROBE_ENV).is_some() {
        println!("first_arena_bytes={}", first_arena_size());
    }
}

/// Runs the probe in a child process with `MIMALLOC_ARENA_RESERVE` set to `reserve` (or unset).
fn first_arena_size_in_child(reserve: Option<&str>) -> usize {
    let mut cmd = Command::new(std::env::current_exe().expect("test binary path"));
    cmd.args(["--exact", PROBE_TEST, "--nocapture", "--test-threads=1"]);
    cmd.env(PROBE_ENV, "1");
    match reserve {
        Some(value) => cmd.env("MIMALLOC_ARENA_RESERVE", value),
        None => cmd.env_remove("MIMALLOC_ARENA_RESERVE"),
    };
    let out = cmd.output().expect("run the probe");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "probe failed: {stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The harness prints the probe's line after its own `test <name> ... ` on the same line.
    let (_, rest) = stdout
        .split_once("first_arena_bytes=")
        .unwrap_or_else(|| panic!("probe printed no size: {stdout}"));
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().expect("arena size")
}

#[test]
fn first_arena_is_64_mib_by_default() {
    if std::env::var_os(PROBE_ENV).is_some() {
        return;
    }
    assert_eq!(first_arena_size_in_child(None), 64 * MIB);
}

#[test]
fn first_arena_follows_mimalloc_arena_reserve_env() {
    if std::env::var_os(PROBE_ENV).is_some() {
        return;
    }
    assert_eq!(first_arena_size_in_child(Some("256MiB")), 256 * MIB);
}
