use crate::pheap::scan::{self, REGS};
use std::cell::RefCell;

const MASK: u64 = 0xA5A5_0000_0000_0000;

type Body = extern "C" fn();

#[cfg(all(target_arch = "x86_64", not(windows)))]
#[unsafe(naked)]
extern "C" fn fill(masked: *const u64, body: Body) {
    core::arch::naked_asm!(
        "push rbx",
        "push rbp",
        "push r12",
        "push r13",
        "push r14",
        "push r15",
        "sub rsp, 8",
        "mov r11, 0xA5A5000000000000",
        "mov rbx, qword ptr [rdi]",
        "xor rbx, r11",
        "mov rbp, qword ptr [rdi + 8]",
        "xor rbp, r11",
        "mov r12, qword ptr [rdi + 16]",
        "xor r12, r11",
        "mov r13, qword ptr [rdi + 24]",
        "xor r13, r11",
        "mov r14, qword ptr [rdi + 32]",
        "xor r14, r11",
        "mov r15, qword ptr [rdi + 40]",
        "xor r15, r11",
        "call rsi",
        "add rsp, 8",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop rbp",
        "pop rbx",
        "ret",
    )
}

#[cfg(all(target_arch = "x86_64", windows))]
#[unsafe(naked)]
extern "C" fn fill(masked: *const u64, body: Body) {
    core::arch::naked_asm!(
        "push rbx",
        "push rbp",
        "push r12",
        "push r13",
        "push r14",
        "push r15",
        "push rdi",
        "push rsi",
        // The callee's shadow space, then the caller's xmm6..xmm15.
        "sub rsp, 200",
        "movups xmmword ptr [rsp + 32], xmm6",
        "movups xmmword ptr [rsp + 48], xmm7",
        "movups xmmword ptr [rsp + 64], xmm8",
        "movups xmmword ptr [rsp + 80], xmm9",
        "movups xmmword ptr [rsp + 96], xmm10",
        "movups xmmword ptr [rsp + 112], xmm11",
        "movups xmmword ptr [rsp + 128], xmm12",
        "movups xmmword ptr [rsp + 144], xmm13",
        "movups xmmword ptr [rsp + 160], xmm14",
        "movups xmmword ptr [rsp + 176], xmm15",
        "mov r11, 0xA5A5000000000000",
        "movq xmm0, r11",
        "punpcklqdq xmm0, xmm0",
        "mov rbx, qword ptr [rcx]",
        "xor rbx, r11",
        "mov rbp, qword ptr [rcx + 8]",
        "xor rbp, r11",
        "mov r12, qword ptr [rcx + 16]",
        "xor r12, r11",
        "mov r13, qword ptr [rcx + 24]",
        "xor r13, r11",
        "mov r14, qword ptr [rcx + 32]",
        "xor r14, r11",
        "mov r15, qword ptr [rcx + 40]",
        "xor r15, r11",
        "mov rdi, qword ptr [rcx + 48]",
        "xor rdi, r11",
        "mov rsi, qword ptr [rcx + 56]",
        "xor rsi, r11",
        "movups xmm6, xmmword ptr [rcx + 64]",
        "pxor xmm6, xmm0",
        "movups xmm7, xmmword ptr [rcx + 80]",
        "pxor xmm7, xmm0",
        "movups xmm8, xmmword ptr [rcx + 96]",
        "pxor xmm8, xmm0",
        "movups xmm9, xmmword ptr [rcx + 112]",
        "pxor xmm9, xmm0",
        "movups xmm10, xmmword ptr [rcx + 128]",
        "pxor xmm10, xmm0",
        "movups xmm11, xmmword ptr [rcx + 144]",
        "pxor xmm11, xmm0",
        "movups xmm12, xmmword ptr [rcx + 160]",
        "pxor xmm12, xmm0",
        "movups xmm13, xmmword ptr [rcx + 176]",
        "pxor xmm13, xmm0",
        "movups xmm14, xmmword ptr [rcx + 192]",
        "pxor xmm14, xmm0",
        "movups xmm15, xmmword ptr [rcx + 208]",
        "pxor xmm15, xmm0",
        "call rdx",
        "movups xmm6, xmmword ptr [rsp + 32]",
        "movups xmm7, xmmword ptr [rsp + 48]",
        "movups xmm8, xmmword ptr [rsp + 64]",
        "movups xmm9, xmmword ptr [rsp + 80]",
        "movups xmm10, xmmword ptr [rsp + 96]",
        "movups xmm11, xmmword ptr [rsp + 112]",
        "movups xmm12, xmmword ptr [rsp + 128]",
        "movups xmm13, xmmword ptr [rsp + 144]",
        "movups xmm14, xmmword ptr [rsp + 160]",
        "movups xmm15, xmmword ptr [rsp + 176]",
        "add rsp, 200",
        "pop rsi",
        "pop rdi",
        "pop r15",
        "pop r14",
        "pop r13",
        "pop r12",
        "pop rbp",
        "pop rbx",
        "ret",
    )
}

#[cfg(target_arch = "aarch64")]
#[unsafe(naked)]
extern "C" fn fill(masked: *const u64, body: Body) {
    core::arch::naked_asm!(
        "sub sp, sp, #160",
        "stp x19, x20, [sp]",
        "stp x21, x22, [sp, #16]",
        "stp x23, x24, [sp, #32]",
        "stp x25, x26, [sp, #48]",
        "stp x27, x28, [sp, #64]",
        "stp x29, x30, [sp, #80]",
        "stp d8, d9, [sp, #96]",
        "stp d10, d11, [sp, #112]",
        "stp d12, d13, [sp, #128]",
        "stp d14, d15, [sp, #144]",
        "movz x9, #0xA5A5, lsl #48",
        "ldp x19, x20, [x0]",
        "ldp x21, x22, [x0, #16]",
        "ldp x23, x24, [x0, #32]",
        "ldp x25, x26, [x0, #48]",
        "ldp x27, x28, [x0, #64]",
        "ldr x29, [x0, #80]",
        "eor x19, x19, x9",
        "eor x20, x20, x9",
        "eor x21, x21, x9",
        "eor x22, x22, x9",
        "eor x23, x23, x9",
        "eor x24, x24, x9",
        "eor x25, x25, x9",
        "eor x26, x26, x9",
        "eor x27, x27, x9",
        "eor x28, x28, x9",
        "eor x29, x29, x9",
        "ldr x10, [x0, #88]",
        "eor x10, x10, x9",
        "fmov d8, x10",
        "ldr x10, [x0, #96]",
        "eor x10, x10, x9",
        "fmov d9, x10",
        "ldr x10, [x0, #104]",
        "eor x10, x10, x9",
        "fmov d10, x10",
        "ldr x10, [x0, #112]",
        "eor x10, x10, x9",
        "fmov d11, x10",
        "ldr x10, [x0, #120]",
        "eor x10, x10, x9",
        "fmov d12, x10",
        "ldr x10, [x0, #128]",
        "eor x10, x10, x9",
        "fmov d13, x10",
        "ldr x10, [x0, #136]",
        "eor x10, x10, x9",
        "fmov d14, x10",
        "ldr x10, [x0, #144]",
        "eor x10, x10, x9",
        "fmov d15, x10",
        "mov x10, xzr",
        "blr x1",
        "ldp x19, x20, [sp]",
        "ldp x21, x22, [sp, #16]",
        "ldp x23, x24, [sp, #32]",
        "ldp x25, x26, [sp, #48]",
        "ldp x27, x28, [sp, #64]",
        "ldp x29, x30, [sp, #80]",
        "ldp d8, d9, [sp, #96]",
        "ldp d10, d11, [sp, #112]",
        "ldp d12, d13, [sp, #128]",
        "ldp d14, d15, [sp, #144]",
        "add sp, sp, #160",
        "ret",
    )
}

/// The pattern of register word `i` (`0x5151_0000_0000_1000 + i`), xor-ed
/// with `MASK`: the plain pattern is never computed outside `fill`.
fn masked(i: usize) -> u64 {
    0xF4F4_0000_0000_1000 + i as u64
}

thread_local! {
    /// Which patterns the scan read (kept xor-ed).
    static SEEN: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

extern "C" fn read_all() {
    scan::from_entry(|| {
        SEEN.with(|seen| {
            let mut seen = seen.borrow_mut();
            scan::for_each_word(&mut |word, _| {
                if word >> 32 == 0x5151_0000 {
                    seen.push(word ^ MASK);
                }
            });
        });
    });
}

fn every_register_is_read() {
    scan::test_force_scan();
    let words: Vec<u64> = (0..REGS).map(masked).collect();
    fill(words.as_ptr(), read_all);
    let seen = SEEN.with(|seen| seen.take());
    for (i, word) in words.iter().enumerate() {
        assert!(
            seen.contains(word),
            "callee-saved register word {i} of {REGS} did not reach the scan"
        );
    }
}

#[test]
fn the_scan_reads_every_callee_saved_register() {
    every_register_is_read();
    std::thread::spawn(every_register_is_read).join().unwrap();
}

/// A thread the Rust runtime did not start, as a UI toolkit's or a JNI
/// caller's thread is: its stack has bounds and is scanned to its top.
#[cfg(unix)]
#[test]
fn a_foreign_thread_is_scanned() {
    extern "C" fn body(top: *mut libc::c_void) -> *mut libc::c_void {
        let here = 0u8;
        let at = &raw const here as usize;
        let (low, high) = crate::pheap::os::stack_bounds();
        if low < at && at < high && high % 8 == 0 {
            every_register_is_read();
            unsafe { *(top as *mut usize) = high };
        }
        core::ptr::null_mut()
    }
    let mut high = 0usize;
    unsafe {
        let mut attr: libc::pthread_attr_t = core::mem::zeroed();
        assert_eq!(libc::pthread_attr_init(&mut attr), 0);
        assert_eq!(libc::pthread_attr_setstacksize(&mut attr, 1 << 20), 0);
        let mut id: libc::pthread_t = core::mem::zeroed();
        let arg = (&raw mut high).cast::<libc::c_void>();
        assert_eq!(libc::pthread_create(&mut id, &attr, body, arg), 0);
        assert_eq!(libc::pthread_join(id, core::ptr::null_mut()), 0);
        libc::pthread_attr_destroy(&mut attr);
    }
    assert_ne!(high, 0, "the thread's own frame lies outside its bounds");
    assert_ne!(high, crate::pheap::os::stack_bounds().1);
}

/// The bounds hold for a frame deep in the stack (a caller that enters
/// compiled code far below the thread's first frame).
#[test]
fn the_bounds_hold_a_deep_frame() {
    #[inline(never)]
    fn deep(n: usize) -> bool {
        let pad = std::hint::black_box([n as u8; 4096]);
        let at = &raw const pad as usize;
        let (low, top) = crate::pheap::os::stack_bounds();
        let held = low <= at && at < top;
        held && (n == 0 || deep(n - 1)) && std::hint::black_box(&pad)[0] == n as u8
    }
    let ok = std::thread::Builder::new()
        .stack_size(4 << 20)
        .spawn(|| deep(200))
        .unwrap()
        .join()
        .unwrap();
    assert!(ok);
}
