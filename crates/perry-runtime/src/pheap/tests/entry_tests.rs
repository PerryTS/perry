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

thread_local! {
    static OWN: std::cell::Cell<u64> = const { std::cell::Cell::new(7) };
}

/// Whether the scan of a new thread reads its frame, and whether a thread local of it; whether
/// the runtime takes that thread local for a place the scan reads.
fn a_threads_scan(sabotage: u16) -> (bool, bool, bool) {
    std::thread::spawn(move || {
        scan::test_force_scan();
        scan::set_sabotage(sabotage);
        let local = core::hint::black_box(0u64);
        let frame = &raw const local as usize;
        let own = OWN.with(|own| own.as_ptr() as usize);
        let (low, top) = os::stack_bounds();
        assert!(low < frame && frame < own && own < top, "premise: glibc");
        let (mut reads_frame, mut reads_own) = (false, false);
        scan::from_entry(|| {
            scan::for_each_word(&mut |_, at| {
                reads_frame |= at == frame;
                reads_own |= at == own;
            });
        });
        (reads_frame, reads_own, scan::on_this_stack(own))
    })
    .join()
    .unwrap()
}

/// A thread's stack does not hold the entry: its frames end at the thread's statics.
#[test]
fn the_scan_of_a_thread_ends_at_its_thread_locals() {
    assert_eq!(a_threads_scan(0), (true, false, false));
    assert_eq!(a_threads_scan(scan::ENVWORDS), (true, true, true));
}

/// The entry function of a thread is the outermost frame of the program: the scan reads it,
/// on a stack of glibc's and on one its maker gave, which glibc cuts the same way.
#[test]
fn the_scan_of_a_thread_reads_its_entry_function() {
    extern "C" fn entry(seen: *mut libc::c_void) -> *mut libc::c_void {
        scan::test_force_scan();
        let local = core::hint::black_box(0u64);
        let own = OWN.with(|own| own.as_ptr() as usize);
        let (mut frame, mut statics) = (false, false);
        scan::from_entry(|| {
            scan::for_each_word(&mut |_, at| {
                frame |= at == &raw const local as usize;
                statics |= at == own;
            });
        });
        // SAFETY: the maker's pair, which it reads after the join.
        unsafe { *seen.cast::<(bool, bool)>() = (frame, statics) };
        std::ptr::null_mut()
    }
    const STACK: usize = 4 << 20;
    let mut own_stack = vec![0u128; STACK / 16];
    for given in [false, true] {
        let mut seen = (false, true);
        // SAFETY: plain pthread calls; stack and pair outlive the join.
        unsafe {
            let (mut attr, mut thread) = std::mem::zeroed::<(libc::pthread_attr_t, _)>();
            assert_eq!(libc::pthread_attr_init(&mut attr), 0);
            if given {
                let at = own_stack.as_mut_ptr().cast();
                assert_eq!(libc::pthread_attr_setstack(&mut attr, at, STACK), 0);
            }
            let made = libc::pthread_create(&mut thread, &attr, entry, (&raw mut seen).cast());
            assert_eq!(made, 0);
            assert_eq!(libc::pthread_join(thread, std::ptr::null_mut()), 0);
        }
        assert_eq!(seen, (true, false), "given={given}");
    }
}
