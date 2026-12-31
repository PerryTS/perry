//! Sweep quarantine (#11842): the non-moving sweeps' counterpart of
//! `PERRY_GC_PROTECT_FROMSPACE`.
//!
//! An object a sweep frees by mistake does not fault. Its bytes go back to the
//! allocator (a swept old hole is reused by the next same-size allocation, a
//! dead block is reset or released, a malloc object is `dealloc`ed), and a
//! holder that still points there reads an unrelated, newer object. The damage
//! shows up later and somewhere else: a wrong file, a lost field, a string
//! header with an absurd length.
//!
//! `PERRY_GC_PROTECT_OLD_SWEEP` (instrument builds only) stops that reuse:
//!
//! - every object a non-moving sweep frees (old or nursery) is recorded, its
//!   payload is filled with a poison word whose NaN-box is a pointer into
//!   unmapped memory, and its header is invalidated like an old hole;
//! - at `=1`, every whole page inside a freed old or malloc object is also made
//!   `PROT_NONE` (nursery pages are not: a copying minor resets whole nursery
//!   blocks, which `PERRY_GC_PROTECT_FROMSPACE` covers);
//! - no swept block is reset or released, no old hole is listed for reuse, a
//!   dead malloc object is never handed back to the system allocator, and a
//!   synchronous full visits every dead object instead of skipping dead blocks.
//!
//! The first use of a stale reference then faults. The installed reporter
//! names the freed object the fault address, or any register, points into,
//! and which sweep freed it, then prints a backtrace. `poison` fills and
//! records without protecting pages. Freed memory stays mapped for the life of
//! the process, so use it on bounded runs.

use std::sync::atomic::{AtomicU64, Ordering};

static SPANS_RETIRED: AtomicU64 = AtomicU64::new(0);
static BYTES_PROTECTED: AtomicU64 = AtomicU64::new(0);

/// Poison word: a NaN-boxed pointer to `0xDEAD_0000`, which is never mapped,
/// so a field read out of a freed object faults when it is followed.
const SWEPT_POISON_WORD: u64 = 0x7FFD_0000_DEAD_0000;

#[cfg(not(perry_gc_instruments))]
#[inline(always)]
pub(crate) fn old_sweep_protection_mode() -> FromSpaceProtection {
    FromSpaceProtection::Off
}

#[cfg(perry_gc_instruments)]
pub(crate) fn old_sweep_protection_mode() -> FromSpaceProtection {
    #[cfg(test)]
    if let Some(mode) = MODE_OVERRIDE.with(std::cell::Cell::get) {
        return mode;
    }
    use std::sync::OnceLock;
    static CACHED: OnceLock<FromSpaceProtection> = OnceLock::new();
    *crate::once_init::get_or_init(&CACHED, || {
        parse_protection_mode(std::env::var("PERRY_GC_PROTECT_OLD_SWEEP").ok().as_deref())
    })
}

#[cfg(all(test, perry_gc_instruments))]
thread_local! {
    static MODE_OVERRIDE: std::cell::Cell<Option<FromSpaceProtection>> =
        const { std::cell::Cell::new(None) };
}

/// RAII test override for the mode, thread-local like the from-space one.
#[cfg(all(test, perry_gc_instruments))]
pub(crate) struct OldSweepProtectionGuard(Option<FromSpaceProtection>);

#[cfg(all(test, perry_gc_instruments))]
impl OldSweepProtectionGuard {
    pub(crate) fn set(mode: FromSpaceProtection) -> Self {
        Self(MODE_OVERRIDE.with(|cell| cell.replace(Some(mode))))
    }
}

#[cfg(all(test, perry_gc_instruments))]
impl Drop for OldSweepProtectionGuard {
    fn drop(&mut self) {
        MODE_OVERRIDE.with(|cell| cell.set(self.0));
    }
}

#[inline]
pub(crate) fn old_sweep_quarantine_enabled() -> bool {
    old_sweep_protection_mode() != FromSpaceProtection::Off
}

/// Where a retired object lived.
#[derive(Clone, Copy, Debug)]
pub(crate) enum RetiredKind {
    Nursery,
    Old,
    Malloc,
}

/// One retired object, kept so the fault reporter can say what used to live
/// at an address.
#[derive(Clone, Copy)]
struct RetiredSpan {
    header: usize,
    #[cfg(unix)]
    freed: Freed,
}

/// What the fault reporter says of a retired object.
#[cfg(unix)]
#[derive(Clone, Copy)]
struct Freed {
    total_size: usize,
    obj_type: u8,
    kind: RetiredKind,
    /// The sweep that freed it, counted from 1.
    sweep_seq: u64,
    /// That sweep followed a budgeted (incremental) cycle.
    budgeted: bool,
}

static RETIRED: std::sync::Mutex<Vec<RetiredSpan>> = std::sync::Mutex::new(Vec::new());
static SWEEP_SEQ: AtomicU64 = AtomicU64::new(0);
static SWEEP_BUDGETED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Called once per sweep, so a report can say which sweep freed an object.
pub(crate) fn note_sweep_started(budgeted: bool) {
    if old_sweep_quarantine_enabled() {
        SWEEP_SEQ.fetch_add(1, Ordering::Relaxed);
        SWEEP_BUDGETED.store(budgeted, Ordering::Relaxed);
    }
}

/// Record, poison and (old/malloc, at `=1`) protect an object a sweep just
/// freed. The header is left in place, so heap walkers still see its size;
/// the caller invalidates it.
///
/// # Safety
/// `header` must head a dead object of `total_size` bytes that nothing may
/// legally touch again.
pub(crate) unsafe fn retire_swept_object(header: usize, total_size: usize, kind: RetiredKind) {
    let start = header + crate::gc::GC_HEADER_SIZE;
    let len = total_size.saturating_sub(crate::gc::GC_HEADER_SIZE);
    let mode = old_sweep_protection_mode();
    if SPANS_RETIRED.fetch_add(1, Ordering::Relaxed) == 0 {
        eprintln!(
            "[gc-sweep-quarantine] on: swept memory is poisoned{} and never reused",
            if mode == FromSpaceProtection::ProtectPages {
                " and protected"
            } else {
                ""
            }
        );
        install_fault_reporter();
    }
    let span = RetiredSpan {
        header,
        #[cfg(unix)]
        freed: Freed {
            total_size,
            obj_type: (*(header as *const crate::gc::GcHeader)).obj_type,
            kind,
            sweep_seq: SWEEP_SEQ.load(Ordering::Relaxed),
            budgeted: SWEEP_BUDGETED.load(Ordering::Relaxed),
        },
    };
    static THREAD_EXIT_HOOK: std::sync::Once = std::sync::Once::new();
    THREAD_EXIT_HOOK.call_once(|| {
        super::thread_exit::register_thread_exit_range_hook(release_retired_spans_in_freed_ranges)
    });
    if let Ok(mut spans) = RETIRED.lock() {
        spans.push(span);
    }
    let words = start as *mut u64;
    for i in 0..len / 8 {
        // GC_STORE_AUDIT(POINTER_FREE): diagnostic poison in a freed object.
        words.add(i).write(SWEPT_POISON_WORD);
    }
    if mode != FromSpaceProtection::ProtectPages || matches!(kind, RetiredKind::Nursery) {
        return;
    }
    if let Some((base, bytes)) = page_interior(start, len) {
        #[cfg(unix)]
        let prot_none = libc::PROT_NONE;
        #[cfg(not(unix))]
        let prot_none = 0i32;
        if mprotect_range(base, bytes, prot_none) {
            BYTES_PROTECTED.fetch_add(bytes as u64, Ordering::Relaxed);
        }
    }
}

/// Thread-exit range hook (#11471): the exiting thread's arena and
/// `gc_malloc` blocks go back to the allocator, quarantined objects included,
/// and another thread may reuse them. A span left over would make the
/// reporter call a fault on that newer object a use of freed memory.
fn release_retired_spans_in_freed_ranges(freed: &super::thread_exit::FreedRanges) {
    RETIRED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|span| !freed.contains(span.header));
}

#[cfg(not(unix))]
fn install_fault_reporter() {}

/// The SIGSEGV and SIGBUS actions installed before ours. The reporter hands
/// every fault back to them, so the stack-overflow guard and the other
/// instruments' reporters still see their own faults.
#[cfg(unix)]
static PREVIOUS_ACTIONS: std::sync::OnceLock<[libc::sigaction; 2]> = std::sync::OnceLock::new();

#[cfg(unix)]
fn install_fault_reporter() {
    // SAFETY: standard `sigaction` install with a `SA_SIGINFO` handler; the
    // previous actions are read into zeroed storage first.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = sweep_fault_handler as *const () as usize;
        action.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
        libc::sigemptyset(&mut action.sa_mask);
        let mut previous: [libc::sigaction; 2] = std::mem::zeroed();
        libc::sigaction(libc::SIGSEGV, &action, &mut previous[0]);
        libc::sigaction(libc::SIGBUS, &action, &mut previous[1]);
        let _ = PREVIOUS_ACTIONS.set(previous);
    }
}

#[cfg(unix)]
fn find_span(spans: &[RetiredSpan], addr: usize) -> Option<RetiredSpan> {
    spans
        .iter()
        .rev()
        .find(|span| addr >= span.header && addr < span.header + span.freed.total_size)
        .copied()
}

#[cfg(unix)]
fn describe(what: &str, value: usize, span: RetiredSpan) {
    eprintln!(
        "  {what}={value:#x} is inside a freed object: header={:#x} +{} obj_type={} size={} \
         {:?} freed_by_sweep={} budgeted={} (sweeps so far: {})",
        span.header,
        value - span.header,
        span.freed.obj_type,
        span.freed.total_size,
        span.freed.kind,
        span.freed.sweep_seq,
        span.freed.budgeted,
        SWEEP_SEQ.load(Ordering::Relaxed),
    );
}

/// Name the freed objects the fault address and the registers point into and
/// print a backtrace, then restore the previous handler so the instruction
/// faults again and is handled as it would have been. A fault that touches no
/// freed object is passed on silently. This is a debug path that runs once,
/// on the way down, so it may allocate.
#[cfg(unix)]
extern "C" fn sweep_fault_handler(
    signum: libc::c_int,
    info: *mut libc::siginfo_t,
    ctx: *mut libc::c_void,
) {
    let addr = if info.is_null() {
        0
    } else {
        // SAFETY: kernel-provided siginfo for SIGSEGV/SIGBUS.
        unsafe { (*info).si_addr() as usize }
    };
    if let Ok(spans) = RETIRED.try_lock() {
        let mut hits: Vec<(&str, usize, RetiredSpan)> = Vec::new();
        if let Some(span) = find_span(&spans, addr) {
            hits.push(("fault address", addr, span));
        }
        for (name, value) in registers(ctx) {
            if let Some(span) = find_span(&spans, value) {
                hits.push((name, value, span));
            }
        }
        if !hits.is_empty() {
            eprintln!("\n[gc-sweep-quarantine] signal {signum} at {addr:#x}");
            for (what, value, span) in hits {
                describe(what, value, span);
            }
            eprintln!("  backtrace:");
            emit_native_backtrace();
        }
    }
    // Hand the fault back to whoever handled it before: the instruction faults
    // again and that handler (or the default action) deals with it.
    // SAFETY: restores an action `sigaction` itself returned, or the default.
    unsafe {
        let index = usize::from(signum == libc::SIGBUS);
        let mut action: libc::sigaction = match PREVIOUS_ACTIONS.get() {
            Some(previous) => previous[index],
            None => std::mem::zeroed(),
        };
        if PREVIOUS_ACTIONS.get().is_none() {
            action.sa_sigaction = libc::SIG_DFL;
            libc::sigemptyset(&mut action.sa_mask);
        }
        libc::sigaction(signum, &action, std::ptr::null_mut());
    }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn registers(ctx: *mut libc::c_void) -> Vec<(&'static str, usize)> {
    const NAMES: [&str; 17] = [
        "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15", "rdi", "rsi", "rbp", "rbx", "rdx",
        "rax", "rcx", "rsp", "rip",
    ];
    if ctx.is_null() {
        return Vec::new();
    }
    // SAFETY: `ctx` is the kernel-provided ucontext of the faulting thread.
    let gregs = unsafe { (*(ctx as *const libc::ucontext_t)).uc_mcontext.gregs };
    NAMES
        .iter()
        .enumerate()
        .map(|(i, &name)| (name, gregs[i] as usize))
        .collect()
}

#[cfg(all(unix, not(all(target_os = "linux", target_arch = "x86_64"))))]
fn registers(_ctx: *mut libc::c_void) -> Vec<(&'static str, usize)> {
    Vec::new()
}

/// `(objects retired, bytes protected)` since process start.
#[cfg(all(test, perry_gc_instruments))]
pub(crate) fn old_sweep_quarantine_stats() -> (u64, u64) {
    (
        SPANS_RETIRED.load(Ordering::Relaxed),
        BYTES_PROTECTED.load(Ordering::Relaxed),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span_at(header: usize) -> RetiredSpan {
        RetiredSpan {
            header,
            #[cfg(unix)]
            freed: Freed {
                total_size: 64,
                obj_type: 0,
                kind: RetiredKind::Old,
                sweep_seq: 1,
                budgeted: false,
            },
        }
    }

    #[test]
    fn protection_knob_parses_off_poison_and_protect() {
        // OFF is the default and every unrecognised spelling: a typo must not
        // silently enable an instrument that never reuses swept memory.
        for raw in [
            None,
            Some("0"),
            Some("off"),
            Some("false"),
            Some("yes"),
            Some(""),
        ] {
            assert_eq!(
                parse_protection_mode(raw),
                FromSpaceProtection::Off,
                "{raw:?} must leave the protection off"
            );
        }
        for raw in ["1", "on", "true"] {
            assert_eq!(
                parse_protection_mode(Some(raw)),
                FromSpaceProtection::ProtectPages,
                "{raw} must select mprotect + poison"
            );
        }
        assert_eq!(
            parse_protection_mode(Some("poison")),
            FromSpaceProtection::PoisonOnly,
            "`poison` must select the no-mprotect fallback"
        );
    }

    #[cfg(target_pointer_width = "64")]
    /// Only the spans inside the exiting thread's blocks go; a span in memory
    /// that stays allocated still describes it.
    #[test]
    fn thread_exit_forgets_only_the_spans_in_freed_blocks() {
        // Addresses no real allocation in this process uses.
        let (freed_header, kept_header) = (0x7EAD_0000_1000usize, 0x7EAD_0010_1000usize);
        RETIRED
            .lock()
            .unwrap()
            .extend([span_at(freed_header), span_at(kept_header)]);
        release_retired_spans_in_freed_ranges(&super::super::thread_exit::FreedRanges::new(&[(
            freed_header,
            freed_header + 0x1000,
        )]));
        let mut spans = RETIRED.lock().unwrap();
        let left: Vec<usize> = spans
            .iter()
            .map(|span| span.header)
            .filter(|&header| header == freed_header || header == kept_header)
            .collect();
        spans.retain(|span| span.header != kept_header);
        assert_eq!(left, vec![kept_header]);
    }
}

// ---- From the deleted `arena/quarantine.rs` (the from-space quarantine): the
// protection mode and the page helpers the sweep quarantine shares.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FromSpaceProtection {
    /// Knob unset or explicitly off — the ordinary reset path runs.
    Off,
    /// Poison the retired bytes, do not change page protection.
    #[cfg(any(test, perry_gc_instruments))]
    PoisonOnly,
    /// Poison, then `mprotect(PROT_NONE)` the page-aligned interior.
    ProtectPages,
}

/// Pure knob parse, so the mapping is testable without mutating process
/// environment (the live reader caches in a `OnceLock`, as every other GC knob
/// does, and a cached knob cannot be re-read by a later test).
#[cfg(any(test, perry_gc_instruments))]
pub(crate) fn parse_protection_mode(raw: Option<&str>) -> FromSpaceProtection {
    match raw {
        Some("1") | Some("on") | Some("true") => FromSpaceProtection::ProtectPages,
        Some("poison") => FromSpaceProtection::PoisonOnly,
        _ => FromSpaceProtection::Off,
    }
}

#[cfg(unix)]
fn page_size() -> usize {
    use std::sync::OnceLock;
    static CACHED: OnceLock<usize> = OnceLock::new();
    *crate::once_init::get_or_init(&CACHED, || {
        let raw = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if raw > 0 { raw as usize } else { 4096 }
    })
}

/// Non-Unix: no `sysconf`. Only used to size the would-be protected interior,
/// which `mprotect_range` then declines to protect, so the value is inert.
#[cfg(not(unix))]
fn page_size() -> usize {
    4096
}

/// The page-aligned interior of `[base, base + size)`, or `None` when the block
/// is too small / too badly aligned to contain a whole page.
fn page_interior(base: usize, size: usize) -> Option<(usize, usize)> {
    let page = page_size();
    let start = base.checked_add(page - 1)? & !(page - 1);
    let end = (base.checked_add(size)?) & !(page - 1);
    if end > start {
        Some((start, end - start))
    } else {
        None
    }
}

#[cfg(unix)]
fn mprotect_range(base: usize, len: usize, prot: libc::c_int) -> bool {
    // SAFETY: `base`/`len` are page-aligned and describe memory this process
    // owns (an arena block detached from the arena and held by the quarantine).
    unsafe { libc::mprotect(base as *mut libc::c_void, len, prot) == 0 }
}

/// Non-Unix: there is no `mprotect`. Reporting failure is what makes the
/// degradation to poison-only visible in `bytes_protected` rather than silent.
#[cfg(not(unix))]
fn mprotect_range(_base: usize, _len: usize, _prot: i32) -> bool {
    false
}

// `libc::backtrace`/`backtrace_symbols_fd` are a glibc extension: they do not
// exist in musl, so `target_os = "linux"` alone selected a body that cannot
// compile for `x86_64-unknown-linux-musl` (#9245-era release leg, E0425). The
// musl build takes the empty arm below.
#[cfg(all(
    unix,
    any(target_os = "macos", all(target_os = "linux", target_env = "gnu"))
))]
fn emit_native_backtrace() {
    const MAX_FRAMES: usize = 64;
    let mut frames = [std::ptr::null_mut::<libc::c_void>(); MAX_FRAMES];
    // SAFETY: `backtrace`/`backtrace_symbols_fd` are the async-signal-safe pair
    // (`_fd` writes directly and does not call `malloc`).
    unsafe {
        let n = libc::backtrace(frames.as_mut_ptr(), MAX_FRAMES as libc::c_int);
        if n > 0 {
            libc::backtrace_symbols_fd(frames.as_ptr(), n, 2);
        }
    }
}

#[cfg(all(
    unix,
    not(any(target_os = "macos", all(target_os = "linux", target_env = "gnu")))
))]
fn emit_native_backtrace() {}
