//! R-SCAN-ENTRY: the scan of the process's own stack ends where the process was entered.
use crate::pheap::{os, scan};

const ASK: &core::ffi::CStr = c"PERRY_TEST_SCAN_ON_MAIN";

/// Runs before `main` on the process's own stack: every test runs on a thread with another one.
#[used]
#[unsafe(link_section = ".init_array")]
static BEFORE_MAIN: extern "C" fn() = before_main;

extern "C" fn before_main() {
    if unsafe { libc::getenv(ASK.as_ptr()) }.is_null() {
        return;
    }
    scan::test_force_scan();
    let local = core::hint::black_box(0u64);
    let (mut words, mut own_frame) = (0, false);
    scan::from_entry(|| {
        scan::for_each_word(&mut |_, at| {
            words += 1;
            own_frame |= at == &raw const local as usize;
        });
    });
    let entry = crate::native_stack::process_entry();
    // The kernel puts the number of arguments at the entry.
    let argc = if entry == 0 {
        0
    } else {
        unsafe { *(entry as *const usize) }
    };
    println!("scan words={words} own_frame={own_frame} argc={argc}");
    unsafe { libc::_exit(0) }
}

/// The words a scan on the main thread reads with `pad` more bytes of environment.
fn words(pad: usize, sabotage: &str) -> usize {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["one", "two"])
        .env(ASK.to_str().unwrap(), "1")
        .env("PERRY_TEST_PAD", "x".repeat(pad))
        .env("PHEAP_SABOTAGE", sabotage)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text
        .strip_prefix("scan words=")
        .unwrap_or_else(|| panic!("{out:?}"));
    let (words, rest) = line.split_once(' ').unwrap();
    assert_eq!(rest.trim_end(), "own_frame=true argc=3");
    words.parse().unwrap()
}

#[test]
fn the_scan_ends_where_the_process_was_entered() {
    // Frames that align themselves move by a few words from run to run.
    let near = |a: usize, b: usize| a.abs_diff(b) < 64;
    let (short, long) = (words(0, ""), words(8192, ""));
    assert!(near(short, long), "{short} words, {long} with 8 KB more");
    let (short, long) = (words(0, "envwords"), words(8192, "envwords"));
    assert!(!near(short, long), "the sabotage word: {short} and {long}");
}

/// A thread's stack does not hold the entry: it is read to its top.
#[test]
fn the_scan_of_a_thread_ends_at_the_top_of_its_stack() {
    std::thread::spawn(|| {
        scan::test_force_scan();
        let mut end = 0;
        scan::from_entry(|| end = scan::for_each_word(&mut |_, _| {}).1);
        assert_eq!(end, os::stack_bounds().1);
    })
    .join()
    .unwrap();
}
