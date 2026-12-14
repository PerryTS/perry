//! Itanium-ABI exception transport for `try`/`catch` (`invoke`/`landingpad`).
//!
//! Replaces the `longjmp` transport for generated-code `try` handlers (#7302):
//! `js_throw` stores the thrown JS value in the GC-rooted TLS slot exactly as
//! before, then raises a payload-free `_Unwind_Exception` with class
//! `PERRYJS\0`. Generated functions containing `try` carry
//! `personality ptr @perry_eh_personality` and a `landingpad {ptr,i32}
//! catch ptr null` per handler; the personality below walks the LSDA and
//! transfers control there. The landing pad ignores the `{ptr,i32}` pair —
//! the value is read back via `js_get_exception()`, unchanged.
//!
//! The unwinder steps *through* runtime Rust frames without running any
//! cleanup (the runtime is built `panic=abort` + forced unwind tables — see
//! `docs/invoke-eh-experiment.md`). The managed state those frames held is
//! restored by the catching pad itself (`exception::js_eh_pad_enter`, by
//! frame marks). Rust-side catches (`js_call_catching`, `exception::trap`)
//! are landing pads too: the trap shim `ffi/perry_trap.ll` invokes the body
//! under a catch-all pad with this personality, so the walk lands in
//! whichever handler is innermost. With no handler at all, phase 1 returns
//! without unwinding: that is the uncaught path, recognised from the
//! personality's own verdicts ([`raise_found_no_handler`]), NOT from the
//! status `_Unwind_RaiseException` returns (see there).
//!
//! The personality routine and LSDA walk are a port of Rust std's
//! `rust_eh_personality` / `sys::personality::dwarf` (MIT OR Apache-2.0),
//! trimmed to the encodings LLVM emits for Perry's targets and with the
//! type-table/filter logic dropped (Perry landing pads are always
//! `catch ptr null` — catch-all; there are no cleanups and no filters in
//! generated code).

#![allow(non_upper_case_globals)]

use crate::eh_lsda::find_landing_pad_in_lsda;
use core::ffi::c_int;

// ---------------------------------------------------------------------------
// Minimal libunwind / libgcc Itanium unwind API bindings.
// ---------------------------------------------------------------------------

pub(crate) type UnwindReasonCode = c_int;
pub(crate) const _URC_HANDLER_FOUND: UnwindReasonCode = 6;
pub(crate) const _URC_INSTALL_CONTEXT: UnwindReasonCode = 7;
pub(crate) const _URC_CONTINUE_UNWIND: UnwindReasonCode = 8;
pub(crate) const _URC_FATAL_PHASE1_ERROR: UnwindReasonCode = 3;

type UnwindAction = c_int;
const _UA_SEARCH_PHASE: UnwindAction = 1;

// The Itanium ABI requires double-word alignment; LLVM libunwind stores
// through the object with `movaps`.
#[repr(C, align(16))]
pub struct UnwindException {
    pub class: u64,
    pub cleanup: Option<extern "C" fn(UnwindReasonCode, *mut UnwindException)>,
    // The SysV/Itanium header reserves 2 private words; some ports scribble
    // on more. Over-sizing is harmless — the unwinder only uses its own view.
    pub private: [usize; 6],
}

// An opaque unwind context handle passed to the personality routine.
#[repr(C)]
pub struct UnwindContext {
    _opaque: [u8; 0],
}

unsafe extern "C" {
    /// Returns only on failure (`_URC_END_OF_STACK` when no handler exists —
    /// but see [`raise_found_no_handler`]: the returned status is not
    /// reliable on every libgcc).
    fn _Unwind_RaiseException(exception: *mut UnwindException) -> UnwindReasonCode;
    fn _Unwind_GetLanguageSpecificData(ctx: *mut UnwindContext) -> *const u8;
    fn _Unwind_GetIPInfo(ctx: *mut UnwindContext, ip_before_insn: *mut c_int) -> usize;
    fn _Unwind_GetRegionStart(ctx: *mut UnwindContext) -> usize;
    fn _Unwind_SetGR(ctx: *mut UnwindContext, reg_index: c_int, value: usize);
    fn _Unwind_SetIP(ctx: *mut UnwindContext, value: usize);
    fn _Unwind_GetCFA(ctx: *mut UnwindContext) -> usize;
    fn _Unwind_Backtrace(
        trace: unsafe extern "C" fn(*mut UnwindContext, *mut core::ffi::c_void) -> UnwindReasonCode,
        arg: *mut core::ffi::c_void,
    ) -> UnwindReasonCode;
}

// ---------------------------------------------------------------------------
// Unwind-table self-check.
// ---------------------------------------------------------------------------

/// The exception transport requires the unwinder to step *through* runtime
/// Rust frames, which requires those frames to carry unwind tables. The
/// runtime is built `panic=abort` (no tables by default) plus
/// `-C force-unwind-tables=yes` — and that flag rides on RUSTFLAGS, which a
/// stray environment override silently drops. A runtime built that way
/// strands EVERY throw that crosses a helper frame, and since a handler is
/// found by the walk alone, a stranded throw would look uncaught. This check
/// runs once, on the first `js_throw` of the process: `_Unwind_Backtrace`
/// uses the same CFI the raise path does, so if it cannot see past this
/// module's own nested Rust frames, the raise path is broken too — abort
/// loudly instead of reporting an uncaught exception.
///
/// WASI has no unwinder to check yet: `try` blocks lower to plain calls and a
/// throw ends the program (#11378), so there is nothing to verify.
#[cfg(target_os = "wasi")]
pub(crate) fn verify_unwind_tables_once() {}

#[cfg(not(target_os = "wasi"))]
pub(crate) fn verify_unwind_tables_once() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let frames = selfcheck_frame_a();
        // With tables present the backtrace sees at least the two
        // #[inline(never)] frames plus their callers; without them it stops
        // after the first frame (or errors out with a count of 0/1).
        if frames < 3 {
            eprintln!(
                "perry: FATAL: unwind tables are missing from this runtime \
                 build ({frames} frame(s) visible to the unwinder). The \
                 exception transport cannot cross runtime frames; rebuild \
                 with RUSTFLAGS=\"-C force-unwind-tables=yes\" (see \
                 docs/invoke-eh-experiment.md)."
            );
            std::process::abort();
        }
    });
}

#[cfg(not(target_os = "wasi"))]
#[inline(never)]
fn selfcheck_frame_a() -> usize {
    std::hint::black_box(selfcheck_frame_b()) + usize::from(std::hint::black_box(false))
}

#[cfg(not(target_os = "wasi"))]
#[inline(never)]
fn selfcheck_frame_b() -> usize {
    unsafe extern "C" fn count(
        _ctx: *mut UnwindContext,
        arg: *mut core::ffi::c_void,
    ) -> UnwindReasonCode {
        unsafe { *(arg as *mut usize) += 1 };
        // _URC_NO_REASON: the ONLY value that lets _Unwind_Backtrace keep
        // walking — any other reason code stops the trace after one frame.
        0
    }
    let mut n: usize = 0;
    unsafe {
        _Unwind_Backtrace(count, &mut n as *mut usize as *mut core::ffi::c_void);
    }
    std::hint::black_box(n)
}

/// The raise ended with no frame accepting the throw: no frame had a handler,
/// or a frame without CFI ended the walk early. `PERRY_EH_TRACE=1` tells the
/// two apart: a `_Unwind_Backtrace` from here reports how many frames it
/// stepped and why it stopped (`5` = it reached the outermost frame), and
/// names the raw status the raise itself returned (see
/// [`raise_found_no_handler`] for why that one is only reported, not used).
#[cfg(not(target_os = "wasi"))]
pub(crate) fn diagnose_end_of_stack(raise_status: UnwindReasonCode) {
    if !eh_trace_enabled() {
        return;
    }
    unsafe extern "C" fn count(
        _ctx: *mut UnwindContext,
        arg: *mut core::ffi::c_void,
    ) -> UnwindReasonCode {
        unsafe { *(arg as *mut usize) += 1 };
        0
    }
    let mut n: usize = 0;
    let reason =
        unsafe { _Unwind_Backtrace(count, &mut n as *mut usize as *mut core::ffi::c_void) };
    eprintln!(
        "[perry-eh] uncaught: no handler in {n} frame(s); walk ended with reason {reason} \
         ({}); the raise returned {raise_status}",
        if reason == 5 {
            "reached the outermost frame"
        } else {
            "a frame without unwind tables stopped the walk"
        }
    );
}

// DWARF register numbers for the exception-pointer / exception-selector
// registers the landing pad reads (LLVM TargetLowering::getException*Register).
#[cfg(target_arch = "x86_64")]
const UNWIND_DATA_REG: (c_int, c_int) = (0, 1); // RAX, RDX
#[cfg(any(target_arch = "arm", target_arch = "aarch64"))]
const UNWIND_DATA_REG: (c_int, c_int) = (0, 1); // R0/X0, R1/X1
#[cfg(target_arch = "x86")]
const UNWIND_DATA_REG: (c_int, c_int) = (0, 2); // EAX, EDX
                                                // WASI (#11377): clang's `__builtin_eh_return_data_regno` is 0/1 on
                                                // WebAssembly, the pair wasm libunwind's `_Unwind_SetGR` understands.
#[cfg(all(target_arch = "wasm32", target_os = "wasi"))]
const UNWIND_DATA_REG: (c_int, c_int) = (0, 1);

/// `PERRYJS\0` — vendor-tagged exception class. The personality is
/// class-agnostic (every Perry landing pad is a catch-all), but the tag keeps
/// Perry exceptions distinguishable from C++/Rust ones in a debugger and lets
/// a future mixed-runtime personality discriminate.
pub const PERRY_EXCEPTION_CLASS: u64 = u64::from_be_bytes(*b"PERRYJS\0");

extern "C" fn perry_exception_cleanup(_reason: UnwindReasonCode, _exc: *mut UnwindException) {
    // Per-thread static object, payload lives in the TLS exception slot:
    // nothing to free. Reached only if foreign code deletes our exception.
}

thread_local! {
    static EXC_OBJECT: std::cell::UnsafeCell<UnwindException> =
        const {
            std::cell::UnsafeCell::new(UnwindException {
                class: PERRY_EXCEPTION_CLASS,
                cleanup: Some(perry_exception_cleanup),
                private: [0; 6],
            })
        };
}

/// Address of this thread's `_Unwind_Exception` object — what a landing
/// pad receives in x0. The owned fast transport passes it explicitly
/// because it installs the context itself (#7302 follow-up).
pub(crate) fn exception_object_addr() -> u64 {
    EXC_OBJECT.with(|c| c.get()) as u64
}

/// What the personality concluded about the raise in progress. A search that
/// walks the whole stack without any personality accepting leaves it at
/// [`VERDICT_NONE`].
#[cfg(not(target_os = "wasi"))]
const VERDICT_NONE: u8 = 0;
/// Phase 1 accepted a handler (`_URC_HANDLER_FOUND`): a raise that then
/// returns lost the handler between the two phases.
#[cfg(not(target_os = "wasi"))]
const VERDICT_HANDLER_FOUND: u8 = 1;
/// The personality could not decode a frame's LSDA (`_URC_FATAL_PHASE1_ERROR`).
#[cfg(not(target_os = "wasi"))]
const VERDICT_PHASE1_ERROR: u8 = 2;

#[cfg(not(target_os = "wasi"))]
crate::perry_thread_local! {
    static RAISE_VERDICT: std::cell::Cell<u8> = const { std::cell::Cell::new(VERDICT_NONE) };
}

#[cfg(not(target_os = "wasi"))]
#[inline]
fn record_verdict(verdict: u8) {
    RAISE_VERDICT.with(|v| v.set(verdict));
}

/// After [`raise_perry_exception`] returned: did phase 1 simply find no
/// handler (the uncaught path, stack intact), as opposed to the transport
/// failing?
///
/// This reads the personality's own verdicts instead of the status
/// `_Unwind_RaiseException` returned. libgcc's aarch64 `_Unwind_RaiseException`
/// shares its epilogue with the `__builtin_eh_return` path used to install a
/// context, and PAC-enabled builds hand the caller the exception object
/// pointer in the return register instead of `_URC_END_OF_STACK` (observed:
/// a different 32-bit "status" per run, tracking ASLR). C++ never notices —
/// `__cxa_throw` ignores the status — but an uncaught `throw` here would be
/// reported as a transport failure and abort instead of exiting with the
/// uncaught report and status 1. The personality's verdicts are ours, so they
/// are the only thing a caller may trust: no handler accepted and no LSDA
/// failed means the search ended at the outermost frame.
#[cfg(not(target_os = "wasi"))]
pub(crate) fn raise_found_no_handler() -> bool {
    RAISE_VERDICT.with(|v| v.get()) == VERDICT_NONE
}

/// Raise the per-thread Perry exception. Returns ONLY if the unwinder found
/// no handler (the caller reports the uncaught exception and exits) — with a
/// handler-stack entry present this indicates lost unwind tables between the
/// throw point and the handler frame (e.g. a stray `RUSTFLAGS` dropped
/// `-C force-unwind-tables` from the runtime build), which the caller must
/// report loudly rather than mask. The returned status is diagnostic only:
/// classify the outcome with [`raise_found_no_handler`].
pub(crate) fn raise_perry_exception() -> UnwindReasonCode {
    crate::gc::allocation_pacing::forbid_throw_in_collection();
    #[cfg(not(target_os = "wasi"))]
    record_verdict(VERDICT_NONE);
    let exc = EXC_OBJECT.with(|c| c.get());
    unsafe {
        // Re-arm the header on every raise: the unwinder scribbles on the
        // private words, and a rethrow-from-catch reuses this object (legal:
        // the previous unwind completed when control reached the pad).
        (*exc).class = PERRY_EXCEPTION_CLASS;
        (*exc).cleanup = Some(perry_exception_cleanup);
        (*exc).private = [0; 6];
        _Unwind_RaiseException(exc)
    }
}

/// The single-phase transport for the throw in progress (`crate::eh_walker`):
/// walk to the handler frame and enter its landing pad directly. Returns
/// only when the walk declined; the caller then raises two-phase
/// ([`raise_perry_exception`]). In `PERRY_EH_WALKER=diff` mode it records
/// the prediction the personality checks and always declines.
pub(crate) fn try_fast_transport() {
    crate::eh_walker::predict_before_raise();
    crate::eh_walker::try_fast_transport(exception_object_addr());
}

// ---------------------------------------------------------------------------
// Personality routine.
// ---------------------------------------------------------------------------

/// The personality for Perry-generated functions (Itanium two-phase model).
///
/// Search phase: report `HANDLER_FOUND` iff the current IP sits inside a
/// call-site range with a landing pad (Perry pads are all catch-all handlers).
/// Cleanup phase: install the landing pad. IPs outside every range mean the
/// active call site was not `invoke`-protected — continue unwinding (that is
/// the deliberate semantic for throws escaping a frame with no enclosing
/// `try`; the C++ personality would `terminate` here instead).
///
/// `PERRY_EH_TRACE=1` prints one line per personality invocation (phase,
/// owning function, ip offset, decoded pad). Diagnostic only: it changes no
/// verdict, and the env probe is a cached `OnceLock` so the throw path pays
/// one branch. This is the instrument a "transport failed / no landing pad"
/// hunt needs — it names the frame the walk gave up on, which no other
/// output does.
fn eh_trace_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    cfg!(perry_diagnostics)
        && *crate::once_init::get_or_init(&ON, || std::env::var_os("PERRY_EH_TRACE").is_some())
}

/// # Safety
/// Called by the system unwinder with a live unwind context.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_eh_personality(
    version: c_int,
    actions: UnwindAction,
    exception_class: u64,
    exception_object: *mut UnwindException,
    context: *mut UnwindContext,
) -> UnwindReasonCode {
    if version != 1 {
        return _URC_FATAL_PHASE1_ERROR;
    }
    // Only Perry's own throws are JS exceptions. A foreign exception (a Rust
    // panic under the panic=unwind test harness, C++ from a native addon)
    // keeps unwinding past JS handlers and runtime traps instead of being
    // caught as though it were a `throw` — the contract the Windows
    // personality keeps with its SEH code check.
    if exception_class != PERRY_EXCEPTION_CLASS {
        return _URC_CONTINUE_UNWIND;
    }
    // A worker-base handoff (`exception::hand_to_worker_base`) passes every
    // handler but the base trap's shim.
    #[cfg(not(target_os = "wasi"))]
    if crate::exception::worker_base_handoff_pending()
        && _Unwind_GetRegionStart(context) != crate::exception::worker_base_shim_addr()
    {
        return _URC_CONTINUE_UNWIND;
    }
    let lpad = match find_landing_pad(context) {
        Ok(l) => l,
        Err(()) => {
            if eh_trace_enabled() {
                eprintln!(
                    "[perry-eh] personality actions={:#x} region={:#x}: LSDA parse FAILED",
                    actions,
                    _Unwind_GetRegionStart(context),
                );
            }
            #[cfg(not(target_os = "wasi"))]
            record_verdict(VERDICT_PHASE1_ERROR);
            return _URC_FATAL_PHASE1_ERROR;
        }
    };
    if eh_trace_enabled() {
        let mut before: c_int = 0;
        let ip = _Unwind_GetIPInfo(context, &mut before);
        let region = _Unwind_GetRegionStart(context);
        #[cfg(not(target_os = "wasi"))]
        let name = {
            let mut info: libc::Dl_info = std::mem::zeroed();
            if libc::dladdr(region as *const libc::c_void, &mut info) != 0
                && !info.dli_sname.is_null()
            {
                std::ffi::CStr::from_ptr(info.dli_sname)
                    .to_string_lossy()
                    .into_owned()
            } else {
                String::from("?")
            }
        };
        // WASI has no `dladdr` (#11377).
        #[cfg(target_os = "wasi")]
        let name = String::from("?");
        eprintln!(
            "[perry-eh] personality actions={:#x} region={:#x} ({name}) ip=+{:#x} lpad={:?}",
            actions,
            region,
            ip.wrapping_sub(region),
            lpad,
        );
    }
    if actions & _UA_SEARCH_PHASE != 0 {
        match lpad {
            Some(_) => {
                #[cfg(not(target_os = "wasi"))]
                record_verdict(VERDICT_HANDLER_FOUND);
                _URC_HANDLER_FOUND
            }
            None => _URC_CONTINUE_UNWIND,
        }
    } else {
        match lpad {
            Some(lpad) => {
                // W1 diff mode (#7302 follow-up): the owned walker predicted
                // where this throw lands before the raise; the system
                // unwinder is the oracle. Any mismatch is a walker bug —
                // fail loudly here, where both answers are in hand.
                crate::eh_walker::verify_prediction(lpad as u64, _Unwind_GetCFA(context) as u64);
                _Unwind_SetGR(context, UNWIND_DATA_REG.0, exception_object as usize);
                _Unwind_SetGR(context, UNWIND_DATA_REG.1, 0);
                _Unwind_SetIP(context, lpad);
                _URC_INSTALL_CONTEXT
            }
            None => _URC_CONTINUE_UNWIND,
        }
    }
}

/// LSDA walk: map the frame's current IP to its landing pad, if any.
unsafe fn find_landing_pad(context: *mut UnwindContext) -> Result<Option<usize>, ()> {
    let lsda = _Unwind_GetLanguageSpecificData(context);
    if lsda.is_null() {
        return Ok(None);
    }
    let mut ip_before_insn: c_int = 0;
    let ip = _Unwind_GetIPInfo(context, &mut ip_before_insn);
    // The return address points one byte past the call instruction, which
    // could fall into the next call-site range.
    let ip = if ip_before_insn != 0 {
        ip
    } else {
        ip.wrapping_sub(1)
    };
    let func_start = _Unwind_GetRegionStart(context);
    find_landing_pad_in_lsda(lsda, ip, func_start)
}

// Keep the personality (and therefore this module's symbols) out of
// dead-strip's reach in the static archives: generated code references
// `perry_eh_personality` by name only.
#[used(compiler)]
static _KEEP_PERSONALITY: unsafe extern "C" fn(
    c_int,
    UnwindAction,
    u64,
    *mut UnwindException,
    *mut UnwindContext,
) -> UnwindReasonCode = perry_eh_personality;

/// Allocation-free tag-0 transport; the payload remains in rooted TLS.
#[cfg(target_os = "wasi")]
pub(crate) fn raise_wasm_exception() -> ! {
    unsafe extern "C-unwind" {
        fn perry_wasm_throw_header(object: *mut UnwindException) -> !;
    }
    EXC_OBJECT.with(|object| unsafe { perry_wasm_throw_header(object.get()) })
}

/// The wasm32-wasip2 unit-test binary links every `#[unsafe(no_mangle)]` symbol of
/// the runtime, including [`perry_eh_personality`], which names the Itanium
/// unwinder entry points. WASI has no unwinder (it throws with the wasm EH
/// proposal; linking libunwind would define `__cpp_exception` a second time),
/// and nothing calls the personality there, so the test binary gets
/// definitions that abort if the premise ever fails.
#[cfg(all(test, target_os = "wasi"))]
mod wasi_test_unwinder_stubs {
    use super::{c_int, UnwindContext};

    fn never_called() -> ! {
        std::process::abort()
    }

    #[unsafe(no_mangle)]
    extern "C" fn _Unwind_GetLanguageSpecificData(_ctx: *mut UnwindContext) -> *const u8 {
        never_called()
    }
    #[unsafe(no_mangle)]
    extern "C" fn _Unwind_GetIPInfo(_ctx: *mut UnwindContext, _before: *mut c_int) -> usize {
        never_called()
    }
    #[unsafe(no_mangle)]
    extern "C" fn _Unwind_GetRegionStart(_ctx: *mut UnwindContext) -> usize {
        never_called()
    }
    #[unsafe(no_mangle)]
    extern "C" fn _Unwind_GetCFA(_ctx: *mut UnwindContext) -> usize {
        never_called()
    }
    #[unsafe(no_mangle)]
    extern "C" fn _Unwind_SetGR(_ctx: *mut UnwindContext, _reg: c_int, _value: usize) {
        never_called()
    }
    #[unsafe(no_mangle)]
    extern "C" fn _Unwind_SetIP(_ctx: *mut UnwindContext, _value: usize) {
        never_called()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn unwind_exception_is_double_word_aligned() {
        assert_eq!(std::mem::align_of::<super::UnwindException>(), 16);
    }
}
