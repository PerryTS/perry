//! Shared `_setjmp` FFI declaration (issue #856).
//!
//! ## #9305: this extern must NOT be used to arm a longjmp target
//!
//! rustc cannot express `returns_twice`, so LLVM compiles any Rust caller
//! of this extern under a one-return assumption and may color stack slots
//! across the call — which corrupted `run_microtasks`' longjmp-return path
//! (#9305). The ONLY remaining legitimate caller is the GC's
//! register-snapshot spill (`gc/roots.rs`), which never longjmps and so
//! really is a single-return call. Runtime catches never use a jmp_buf on
//! native targets (they are landing pads: `exception::trap`, the shim
//! `src/ffi/perry_trap.ll`); on WASI every jmp_buf that `js_throw` can
//! `longjmp` to is armed through the C trampoline `perry_sjlj_try`
//! (`src/ffi/perry_sjlj.c`).
//!
//! Before this module, both `gc.rs` (register-snapshot path) and `promise.rs`
//! (microtask-trap unwind path) declared their own `extern "C" fn setjmp(...)`
//! with conflicting parameter types — `*mut u64` vs `*mut i32`. The Rust
//! compiler emitted a `clashing_extern_declarations` warning. Both
//! declarations linked to the same C symbol (`_setjmp` on Apple,
//! `setjmp` on most other targets), so any one of them necessarily disagreed with
//! the real libc signature; we got away with it on macOS/aarch64 only
//! because the ABI happens to pass the pointer in `x0` regardless of
//! pointee type and the C side only reads/writes a fixed number of bytes.
//! That's undefined behaviour, not safety.
//!
//! The canonical libc shape is `int setjmp(int env[_JBLEN])`. On darwin
//! `_JBLEN = 48` (i.e. 48 `c_int`s = 192 bytes); on glibc Linux the
//! layout is also an `int[]` though the length differs. We declare the
//! one true extern here as `unsafe extern "C" fn(*mut c_int) -> c_int`
//! and have both call sites cast their working buffer to `*mut c_int`.
//! The callers can keep viewing the buffer through their preferred lens
//! (`u64` register slots in `gc.rs`, `i32` for the unwind-context byte
//! layout in `promise.rs`); only the FFI boundary needs to agree with
//! libc.
//!
//! ## Apple vs. non-Apple symbol choice
//!
//! On Apple platforms we deliberately want the *fast* `_setjmp(3)`
//! variant (Mach-O linker symbol `__setjmp`) — it skips the
//! `sigprocmask` / `__sigaltstack` syscalls that ordinary `setjmp(3)`
//! pays for on darwin. Profiling showed those syscalls accounted for
//! ~43% of CPU time in `js_promise_run_microtasks`, and on GC stack
//! scans they cost ~25 μs per call on arm64. Perry never `siglongjmp`s
//! out of a signal handler, so saving the signal mask is wasted work.
//!
//! On Linux glibc, plain `setjmp` already skips the signal-mask save
//! (POSIX leaves it implementation-defined; glibc opted for the fast
//! path). Other BSDs match macOS but we don't currently switch them
//! over — that's a separate perf measurement.
//!
//! See `promise.rs::js_promise_run_microtasks` and
//! `gc.rs::mark_stack_roots` for the original perf write-ups.

use std::os::raw::c_int;

#[cfg(target_vendor = "apple")]
unsafe extern "C" {
    /// `_setjmp(3)` — the fast, signal-state-skipping variant. The
    /// Mach-O linker symbol is `__setjmp` (the leading `_` is the
    /// C ABI prefix that Rust adds automatically on Apple). Verified
    /// via `nm /usr/lib/system/libsystem_platform.dylib | grep setjmp`.
    #[link_name = "_setjmp"]
    pub fn setjmp(env: *mut c_int) -> c_int;
}

#[cfg(all(target_os = "windows", target_arch = "aarch64"))]
#[link(name = "libvcruntime")]
unsafe extern "C" {
    /// MSVC implements ARM64 `setjmp` as a compiler intrinsic. Clang lowers
    /// the public `_setjmp` spelling to `__intrinsic_setjmpex`, passing the
    /// current frame as a hidden second argument. Rust does not perform that
    /// lowering, so calling the ordinary CRT `setjmp` thunk leaves an
    /// unresolved `__intrinsic_setjmp` reference when lld links the final PE.
    ///
    /// Perry deliberately uses the non-unwinding form of `longjmp` and clears
    /// `_JUMP_BUFFER::Frame` before jumping (see the Windows caveat below).
    /// Consequently the hidden frame argument is not observed: as on x64, its
    /// unspecified register value is stored and then cleared before `longjmp`.
    /// Linking the static VCRuntime implementation makes the intrinsic
    /// available to Perry's manually linked executables.
    #[link_name = "__intrinsic_setjmpex"]
    pub fn setjmp(env: *mut c_int) -> c_int;
}

#[cfg(all(
    not(target_vendor = "apple"),
    not(all(target_os = "windows", target_arch = "aarch64"))
))]
unsafe extern "C" {
    /// `setjmp(3)`. On glibc Linux this already doesn't save the
    /// signal mask, so it's the same fast path we want.
    ///
    /// ## Windows MSVC caveats (#7356)
    ///
    /// The symbol resolves to the CRT `_setjmp`, which imposes two extra
    /// contracts the POSIX shape doesn't:
    ///
    /// 1. **16-byte alignment.** `_JUMP_BUFFER` saves Xmm6–Xmm15 with
    ///    aligned stores; an 8-mod-16 buffer is an immediate
    ///    STATUS_ACCESS_VIOLATION (measured). Every caller's buffer must
    ///    be 16-aligned (`exception.rs`'s `JmpBuf` is `repr(align(16))`;
    ///    tests here use `AlignedJmpBufBytes`).
    /// 2. **`Frame` (the first 8 bytes) is garbage after this extern.**
    ///    The CRT `_setjmp` stores its *second* parameter there, which a
    ///    one-arg call leaves as whatever RDX held. `longjmp` treats a
    ///    nonzero `Frame` as a request for a REAL `RtlUnwindEx` stack
    ///    unwind — with a garbage target: STATUS_BAD_STACK in release
    ///    binaries, GS-cookie aborts under the panic=unwind test
    ///    harness. `js_throw` (the only `longjmp` site) zeroes the slot
    ///    before jumping to force the non-unwinding POSIX semantics the
    ///    runtime's savepoint restores assume.
    pub fn setjmp(env: *mut c_int) -> c_int;
}

/// Minimum buffer size in bytes that any `setjmp` caller must allocate
/// to be safe across the platforms Perry currently supports.
///
/// - macOS arm64: `_JBLEN = 48` `c_int`s = 192 bytes.
/// - macOS x86_64: `_JBLEN = 37` `c_int`s = 148 bytes (rounded to 156).
/// - Linux x86_64 glibc: `__jmp_buf` is 8 `i64` = 64 bytes plus
///   ~12 bytes of signal-state fields = ~152 bytes for `jmp_buf`.
/// - Windows x64 MSVC: 16 doubles = 128 bytes for `_JBLEN`, padded
///   to 256 bytes of `_JUMP_BUFFER` — and the buffer must be
///   **16-byte aligned** (aligned XMM stores; see the extern's docs).
/// - Windows arm64 MSVC: `_JBLEN = 24` `u64`s = 192 bytes.
///
/// We surface 192 here so callers can `const_assert!` against it.
pub const JMP_BUF_MIN_BYTES: usize = 192;

#[cfg(all(test, not(target_os = "wasi")))]
mod tests {
    use super::*;

    /// 256 bytes at the 16-byte alignment MSVC's `_setjmp` requires
    /// (aligned XMM stores — an under-aligned buffer AVs on Windows,
    /// #7356). Mirrors `exception.rs`'s `JmpBuf` / gc's snapshot buffer.
    #[repr(C, align(16))]
    struct AlignedJmpBufBytes([u8; 256]);

    impl AlignedJmpBufBytes {
        fn new() -> Self {
            AlignedJmpBufBytes([0u8; 256])
        }
    }

    /// Round-trip test: call `setjmp` against a buffer that satisfies
    /// the minimum size requirement. We never `longjmp` here — the
    /// goal is just to confirm the extern signature matches libc and
    /// the buffer is wide enough for libc to scribble into without
    /// corrupting adjacent stack frames. A return value of 0 means
    /// "first call, not coming from a longjmp."
    #[test]
    fn setjmp_smoke_via_c_int_buffer() {
        // 256 bytes, well above `JMP_BUF_MIN_BYTES`, 16-aligned.
        let mut buf = AlignedJmpBufBytes::new();
        // SAFETY: `buf` is exclusively owned, lives for the duration
        // of this call, and exceeds `JMP_BUF_MIN_BYTES`. We never
        // longjmp into it, so the saved state is never read.
        let rv = unsafe { setjmp(buf.0.as_mut_ptr() as *mut c_int) };
        assert_eq!(rv, 0, "first-time setjmp must return 0");
    }

    /// Exercise the same code path that `gc.rs::mark_stack_roots`
    /// uses — a `u64` register-snapshot blob cast at the FFI
    /// boundary. This is the regression test for issue #856: both
    /// the `u64` viewpoint (gc.rs) and the `i32` viewpoint
    /// (promise.rs / exception.rs) must funnel through the same
    /// `*mut c_int` extern without producing a clashing-declaration
    /// warning.
    #[test]
    fn setjmp_via_u64_buffer_cast() {
        let mut buf = AlignedJmpBufBytes::new(); // 256 bytes — matches gc.rs
        let rv = unsafe { setjmp(buf.0.as_mut_ptr() as *mut u64 as *mut c_int) };
        assert_eq!(rv, 0);
    }

    /// Exercise the `i32`/`c_int` buffer shape that
    /// `promise.rs::js_promise_run_microtasks` passes (via
    /// `exception.rs::js_try_push`'s `JmpBuf { data: [i32; 64] }`).
    #[test]
    fn setjmp_via_i32_buffer_cast() {
        let mut buf = AlignedJmpBufBytes::new(); // 256 bytes — matches exception.rs
        let rv = unsafe { setjmp(buf.0.as_mut_ptr() as *mut i32 as *mut c_int) };
        assert_eq!(rv, 0);
    }

    /// Compile-time check that our minimum-bytes constant is at least
    /// as large as the darwin arm64 `jmp_buf`.
    const _: () = {
        assert!(JMP_BUF_MIN_BYTES >= 48 * core::mem::size_of::<c_int>());
    };

    /// Issue #856 regression — drive the actual `promise.rs` setjmp
    /// site by draining microtasks with an empty queue. The microtask
    /// runner installs the unwind trap via `setjmp(trap_buf)` on
    /// every drain (the buffer is an `i32` slab from
    /// `exception.rs::js_try_push`). Before this fix, the conflicting
    /// `*mut u64` extern in `gc.rs` and `*mut i32` extern here meant
    /// one of them had to disagree with libc's real signature — the
    /// resulting buffer scribble was UB, masked by macOS arm64
    /// happening to read/write a fixed byte count regardless of
    /// pointee type. With the shared extern, this drain should
    /// complete cleanly even when no microtasks are queued.
    #[test]
    fn issue_856_promise_microtask_setjmp_does_not_crash() {
        // No microtasks queued; the run loop installs the setjmp
        // trap, sees an empty queue, calls `js_try_end`, and returns.
        // We just want to confirm that path doesn't trash the stack.
        let _ran = crate::promise::js_promise_run_microtasks();
    }
}
