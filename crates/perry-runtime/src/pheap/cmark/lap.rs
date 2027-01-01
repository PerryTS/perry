//! Where the instructions of a cycle's end go.

/// `PHEAP_CMARK_LOG`: user instructions of this thread since the ending
/// collection began, by part, for the pause table.
#[cfg(all(target_os = "linux", not(test)))]
pub fn lap(name: &str) {
    use super::{BUILT, heap};
    use std::cell::RefCell;
    if !BUILT || !heap().cm.log {
        return;
    }
    crate::perry_thread_local! { static L: RefCell<(i32, u64, String)> = const { RefCell::new((-2, 0, String::new())) }; }
    L.with(|l| {
        let mut l = l.borrow_mut();
        if l.0 == -2 {
            // perf_event_attr: type 0 (hardware), size, config 1 (instructions), exclude kernel and hypervisor.
            let mut attr = [0u64; 16];
            attr[0] = 128 << 32;
            attr[1] = 1;
            attr[5] = (1 << 5) | (1 << 6);
            l.0 = unsafe { libc::syscall(libc::SYS_perf_event_open, attr.as_ptr(), 0, -1, -1, 0) }
                as i32;
        }
        let mut now = 0u64;
        unsafe { libc::read(l.0, (&mut now as *mut u64).cast(), 8) };
        if name == "begin" {
            l.2.clear();
        } else {
            let part = format!(" {name}={}", now - l.1);
            l.2 += &part;
        }
        if name == "rest" {
            eprintln!("[cmark-pause]{}", l.2);
        }
        unsafe { libc::read(l.0, (&mut now as *mut u64).cast(), 8) };
        l.1 = now;
    });
}
#[cfg(not(all(target_os = "linux", not(test))))]
pub fn lap(_: &str) {}
