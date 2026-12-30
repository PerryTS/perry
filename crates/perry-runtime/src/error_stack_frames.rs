//! #9486 — real, named frames in `Error.prototype.stack`.
//!
//! Split out of `error.rs` to keep that file under the 2,000-line CI cap
//! (`scripts/check/check_file_size.sh`); included from there with
//! `#[path = "error_stack_frames.rs"] mod stack_frames;`, so `use super::*`
//! resolves against `error.rs`.
//!
//! # What was broken
//!
//! `current_stack_frame()` produced exactly one line — `    at <anonymous>`
//! outside a `--debug-symbols` build — because nothing ever looked at the
//! native stack. Node prints the real call chain, so every `err.stack` a
//! compiled app rendered (cc's `doctor`, commander's parse-error report) lost
//! its diagnostic content entirely.
//!
//! # The two halves, and why each one is the cheap one
//!
//! **Capture** is a frame-pointer chain walk. Codegen tags every generated
//! function `"frame-pointer"="non-leaf"` (`perry-codegen/src/function.rs`),
//! which is the same property the collector's own `fp_chain` walker relies on
//! (`gc/roots/stack_maps.rs`), so `[fp] = caller fp` / `[fp+8] = return
//! address` holds for JS frames on both supported architectures. Two loads per
//! frame, no allocation, no symbolication — and it runs on EVERY `new Error`,
//! including the overwhelming majority whose `.stack` is never read. On
//! x86_64 Linux the runtime's own frames keep no record, so the walk starts
//! at the constructor's frame, names each frame's function with one
//! `.eh_frame_hdr` search, steps JS frames by their records and runtime
//! frames by their unwind rows (`eh_walker_trace.rs`), and stops after
//! `Error.stackTraceLimit` JS frames or at `main`.
//!
//! **Resolution** happens on first `.stack` read and reuses the registry
//! codegen already fills: `js_register_function_name_static` records
//! `(compiled address, JS display name)` once per function in
//! `__perry_init_strings_*` (72,713 entries for the claude-code bundle) so
//! `fn.name` and `[Function: f]` work. That table is keyed by exact function
//! address and is itself address-ordered; a return address points into the
//! MIDDLE of a function, so containment reads its predecessor directly. No
//! copied index or validity check is needed.
//!
//! # Why the frames are named but not positioned
//!
//! A `file:line:col` would need a per-return-address line table — an
//! O(instructions) artifact, against this one's O(functions). The issue's bar
//! is frame COUNT and NAMES; positions are explicitly not byte-compared
//! against node. A resolved frame renders as `    at name (<anonymous>)` —
//! V8's own spelling for a frame whose script position is unknown, and the
//! shape the stack-parsing libraries in real bundles expect.

use super::*;
use std::sync::OnceLock;

#[cfg(all(
    any(target_vendor = "apple", target_os = "linux"),
    any(target_arch = "aarch64", target_arch = "x86_64")
))]
#[path = "error_debug_lines.rs"]
mod debug_lines;

/// CALLLOC1: `    at <file>:<line>` of the innermost compiled-JS frame on the
/// current stack, read from the DWARF line table of a `--debug-symbols`
/// build; `None` in any other build (no reader installed, nothing walked) or
/// when the table has no line there.
///
/// That frame's return address minus one is the call instruction that left
/// it: the dispatch (or allocation) whose call site #5247 used to store in a
/// thread-local before every call. The walk is unfiltered: it must see frames
/// the JS-only capture leaves out (closures, getters and async bodies carry no
/// registered name and, on x86-64 Linux, sit outside the JS text section).
/// Runtime frames lie in no Perry line sequence and are passed over.
#[cfg(all(
    any(target_vendor = "apple", target_os = "linux"),
    any(target_arch = "aarch64", target_arch = "x86_64")
))]
#[inline(never)]
fn innermost_js_frame_line() -> Option<String> {
    if !debug_lines::installed() {
        return None;
    }
    let mut pcs = [0usize; MAX_REPORTED_FRAMES];
    let n = walk::capture(&mut pcs);
    debug_lines::innermost_js_line(&pcs[..n])
}

/// Targets whose capture walks no frames have no frame to look up.
#[cfg(not(all(
    any(target_vendor = "apple", target_os = "linux"),
    any(target_arch = "aarch64", target_arch = "x86_64")
)))]
fn innermost_js_frame_line() -> Option<String> {
    None
}

#[cfg(all(test, unix))]
static STATIC_SYMBOL_SPAWN_ATTEMPTS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

#[cfg(test)]
per_test_global! {
    static FRAME_RESOLUTION_ATTEMPTS: std::sync::atomic::AtomicUsize =
        std::sync::atomic::AtomicUsize::new(0);
}

/// Return addresses captured per construction, and the ceiling on
/// `Error.stackTraceLimit`. 16 words = 128 bytes of encoded blob. On x86_64
/// Linux the capture keeps JS frames only (it classifies each frame as it
/// walks); the frame-pointer targets keep every native frame while they fit,
/// and drop the runtime's own from a deeper stack ([`keep_named_code`]).
pub(crate) const MAX_CAPTURED_FRAMES: usize = 16;

/// Frames a diagnostic report names ([`native_stack`]), and the depth a capture
/// on a frame-pointer target looks for JS frames in.
#[cfg(unix)]
pub(crate) const MAX_REPORTED_FRAMES: usize = 64;

/// V8's default `Error.stackTraceLimit`: the limit when no `Error`
/// constructor exists yet, and for a payload that carries none.
const RENDER_LIMIT: usize = 10;

/// Encoded characters per captured address: 48 bits at 6 bits per character.
/// Both supported platforms keep user-space text well under 2^47.
const PC_CHARS: usize = 8;
const PC_BITS: u32 = 48;

/// A frame whose nearest registered function starts more than this far below
/// it is not plausibly inside that function: the address belongs to an
/// unregistered one — runtime Rust code, a codegen thunk — that happens to
/// sort after it. Rejecting it is what keeps a native frame out of the trace
/// under some unrelated JS function's name, and dropping a frame is the right
/// way to be wrong here: a MISSING frame is visibly missing, while a
/// MIS-NAMED one sends the reader after the wrong function.
///
/// 64 KiB of machine code is a very large single JS function and a very small
/// slice of the runtime, which is the asymmetry this number trades on.
const MAX_FUNCTION_SPAN: usize = 64 * 1024;

/// `PERRY_ERROR_STACK_DIAG=1` prints, per `.stack` materialisation, what the
/// capture collected and what the resolver made of it.
///
/// Parsed by VALUE, not by presence: `PERRY_GC_DIAG` was `var_os(..).is_some()`
/// for long enough that `PERRY_GC_DIAG=0` ENABLED diagnostics and silently
/// collapsed one arm of an A/B (fixed in #7993). A new knob does not get to
/// repeat that.
pub(crate) fn diag_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    cfg!(perry_diagnostics)
        && *crate::once_init::get_or_init(&ON, || {
            matches!(
                std::env::var("PERRY_ERROR_STACK_DIAG").ok().as_deref(),
                Some("1") | Some("on") | Some("true")
            )
        })
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+-";

fn decode_char(c: u8) -> Option<u64> {
    let v = match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'-' => 63,
        _ => return None,
    };
    Some(v as u64)
}

/// Encode captured addresses into an ASCII blob.
///
/// ASCII rather than the raw little-endian words for one reason: the blob is
/// carried in a `StringHeader` (the only GC cell shape an `ErrorHeader` field
/// and a closure capture slot can both already hold and trace), and a
/// `StringHeader` whose payload is arbitrary bytes is a UTF-8 hazard for every
/// generic string path that might ever touch it. Six bits per character costs
/// 8 bytes per address — the same as the raw word — so the safety is free.
pub(crate) fn encode_pcs(pcs: &[usize], out: &mut [u8; MAX_CAPTURED_FRAMES * PC_CHARS]) -> usize {
    let mut n = 0usize;
    for &pc in pcs.iter().take(MAX_CAPTURED_FRAMES) {
        let v = pc as u64;
        if v >> PC_BITS != 0 {
            continue;
        }
        for i in 0..PC_CHARS {
            let shift = PC_BITS - 6 * (i as u32 + 1);
            out[n + i] = ALPHABET[((v >> shift) & 0x3f) as usize];
        }
        n += PC_CHARS;
    }
    n
}

/// Inverse of [`encode_pcs`]. A blob whose length is not a multiple of
/// [`PC_CHARS`], or that contains a character outside the alphabet, decodes to
/// nothing rather than to garbage addresses.
fn decode_pcs(blob: &[u8]) -> Vec<usize> {
    if blob.is_empty() || !blob.len().is_multiple_of(PC_CHARS) {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(blob.len() / PC_CHARS);
    for chunk in blob.as_chunks::<PC_CHARS>().0 {
        let mut v: u64 = 0;
        for &c in chunk {
            match decode_char(c) {
                Some(bits) => v = (v << 6) | bits,
                None => return Vec::new(),
            }
        }
        out.push(v as usize);
    }
    out
}

// ---------------------------------------------------------------------------
// Capture: the frame-pointer chain walk (unwind tables on x86_64 Linux).
// ---------------------------------------------------------------------------

#[cfg(all(
    any(target_vendor = "apple", target_os = "linux"),
    any(target_arch = "aarch64", target_arch = "x86_64")
))]
mod walk {
    use super::{MAX_CAPTURED_FRAMES, MAX_REPORTED_FRAMES};

    /// A frame record is two words and must be word-aligned; anything else is
    /// a corrupt chain and abandons the walk, exactly as the collector's
    /// `fp_chain::visit` does.
    #[cfg(not(all(target_arch = "x86_64", target_os = "linux")))]
    const FRAME_RECORD_ALIGN_MASK: usize = 0x7;

    #[cfg(target_arch = "aarch64")]
    #[inline(always)]
    fn current_frame_pointer() -> usize {
        let fp: usize;
        unsafe {
            core::arch::asm!("mov {fp}, x29", fp = out(reg) fp, options(nomem, nostack));
        }
        fp
    }

    #[cfg(target_arch = "x86_64")]
    #[inline(always)]
    fn current_frame_pointer() -> usize {
        let fp: usize;
        unsafe {
            core::arch::asm!("mov {fp}, rbp", fp = out(reg) fp, options(nomem, nostack));
        }
        fp
    }

    // #11625: use `libc`'s own declarations instead of hand-rolling a local
    // `extern "C"` block. `libc::pthread_t` is `uintptr_t` (a `usize`) on
    // Apple targets, not a pointer — a second, ad hoc declaration here that
    // typed the parameter as `*mut core::ffi::c_void` was ABI-compatible
    // (both are one word, passed in the same register) but a distinct Rust
    // type from `stack_guard.rs`'s `libc`-typed declaration of the same
    // symbol, which `-D warnings` promotes `clashing_extern_declarations`
    // into a hard build failure.
    #[cfg(target_vendor = "apple")]
    fn stack_top_uncached() -> usize {
        unsafe { libc::pthread_get_stackaddr_np(libc::pthread_self()) as usize }
    }

    #[cfg(all(target_os = "linux", not(target_vendor = "apple")))]
    fn stack_top_uncached() -> usize {
        crate::native_stack::stack_top()
    }

    // The bound is a property of the thread, and `new Error` is frequent
    // enough that two libc calls per construction would be the dominant cost
    // of the capture.
    crate::perry_thread_local! {
        static STACK_TOP: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    fn stack_top() -> usize {
        STACK_TOP.with(|c| {
            let cached = c.get();
            if cached != 0 {
                return cached;
            }
            let top = stack_top_uncached();
            c.set(top);
            top
        })
    }

    /// Collect return addresses from this frame outward, innermost first.
    ///
    /// Fails closed: any misaligned, non-increasing or out-of-bounds frame
    /// pointer ends the walk and keeps whatever was collected before it,
    /// rather than reading a word at a fabricated address.
    pub(super) fn diag_stack_top() -> usize {
        stack_top()
    }

    pub(super) fn diag_frame_pointer() -> usize {
        current_frame_pointer()
    }

    /// Where an `Error` capture starts walking. x86_64 Linux: the register
    /// context of the constructor frame that captured it, so the walk steps
    /// none of the capture's own helper frames. Elsewhere the frame-pointer
    /// chain needs no origin.
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    pub(crate) type Origin = crate::eh_walker::WalkRegs;
    #[cfg(not(all(target_arch = "x86_64", target_os = "linux")))]
    pub(crate) struct Origin;

    /// Capture the calling frame's origin. Always inlined, so the origin is
    /// the CALLER's frame, which stays live while the walk runs beneath it.
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    #[inline(always)]
    pub(crate) fn origin() -> Origin {
        crate::eh_walker::capture_here()
    }
    #[cfg(not(all(target_arch = "x86_64", target_os = "linux")))]
    #[inline(always)]
    pub(crate) fn origin() -> Origin {
        Origin
    }

    /// The JS text section's bounds (x86_64 Linux). Codegen places every
    /// body it publishes a named `JsFunctionInfo` for in `perry_js_text`
    /// (`perry_codegen::codegen::helpers::js_text_section`), and the linker
    /// defines these symbols around that output section. The anchor keeps the
    /// section, and so the symbols, in every image that links the runtime,
    /// one without compiled JS included; its own frame never appears (it is
    /// never called).
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    #[unsafe(link_section = "perry_js_text")]
    #[inline(never)]
    extern "C" fn js_text_anchor() {}

    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    pub(super) fn js_text_bounds() -> (usize, usize) {
        unsafe extern "C" {
            static __start_perry_js_text: u8;
            static __stop_perry_js_text: u8;
        }
        // Referencing the anchor keeps its section live under
        // `--gc-sections` (the link passes `-z start-stop-gc`, so the bounds
        // themselves retain nothing).
        std::hint::black_box(js_text_anchor as extern "C" fn());
        (
            std::ptr::addr_of!(__start_perry_js_text) as usize,
            std::ptr::addr_of!(__stop_perry_js_text) as usize,
        )
    }

    /// x86_64 Linux: the JS frames above `origin`, innermost first, at most
    /// `out.len()` of them. A frame is JS when its function (the covering
    /// FDE's start) lies in the JS text section: exactly the bodies
    /// `render_frames` can name, decided by where the code lives (two
    /// compares), so the walk stops once it holds `Error.stackTraceLimit` of
    /// them and stores no runtime frame. A body without a name lies outside
    /// it; its frame counts where a function with a name is inlined at the
    /// call. A frame no table covers is kept for the resolver to judge.
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    pub(super) fn capture_js(
        origin: Origin,
        out: &mut [usize; MAX_CAPTURED_FRAMES],
        want: usize,
    ) -> usize {
        let top = stack_top();
        let out = &mut out[..want.min(MAX_CAPTURED_FRAMES)];
        if top == 0 || out.is_empty() {
            return 0;
        }
        let (lo, hi) = js_text_bounds();
        crate::eh_walker::capture_js_return_addresses(origin, out, top, |pc, start| {
            let (pc, start) = (pc as usize, start as usize);
            start == 0
                || (lo..hi).contains(&start)
                || super::inline_frames::holds_a_named_frame(pc, start, lo..hi)
        })
    }

    /// Elsewhere the chain walk is two loads per frame, so it keeps every
    /// frame (`render_frames` drops the runtime ones and applies the limit).
    /// A callback the runtime calls (a `valueOf`, a getter, a trap) can stand
    /// on more runtime frames than the capture holds; those give way to the
    /// JS frames below them.
    #[cfg(not(all(target_arch = "x86_64", target_os = "linux")))]
    pub(super) fn capture_js(
        _origin: Origin,
        out: &mut [usize; MAX_CAPTURED_FRAMES],
        _want: usize,
    ) -> usize {
        let mut pcs = [0usize; MAX_REPORTED_FRAMES];
        let n = capture(&mut pcs);
        if n > out.len() {
            let bounds = crate::builtins::with_bundle_function_names(|names| names.bounds());
            if let Some(bounds) = bounds.flatten() {
                return super::keep_named_code(&pcs[..n], bounds, out);
            }
        }
        let n = n.min(out.len());
        out[..n].copy_from_slice(&pcs[..n]);
        n
    }

    /// x86_64 Linux: the runtime keeps no frame-pointer chain there (rustc's
    /// default, and the archives no longer force one), so the frames are
    /// stepped by their unwind tables instead (`eh_walker_trace.rs`). Never
    /// inlined, so the first address that walk reports is the return into
    /// this function and the second the return into its caller, which is
    /// where the frame-pointer walk below starts.
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    #[inline(never)]
    pub(super) fn capture(out: &mut [usize]) -> usize {
        let top = stack_top();
        if top == 0 {
            return 0;
        }
        let mut pcs = [0usize; MAX_REPORTED_FRAMES + 1];
        let want = out.len().min(MAX_REPORTED_FRAMES);
        let n = crate::eh_walker::capture_return_addresses(&mut pcs[..want + 1], top);
        if n <= 1 {
            return 0;
        }
        out[..n - 1].copy_from_slice(&pcs[1..n]);
        n - 1
    }

    /// Everywhere else every frame keeps a frame record (rustc's Apple and
    /// AArch64 Linux defaults; generated code always), so the chain is the
    /// walk: two loads per frame.
    #[cfg(not(all(target_arch = "x86_64", target_os = "linux")))]
    pub(super) fn capture(out: &mut [usize]) -> usize {
        let top = stack_top();
        if top == 0 {
            return 0;
        }
        // The low bound is this frame's own stack address. On aarch64 the
        // platform ABI makes x29 a real frame pointer everywhere, so this is
        // belt-and-braces; on x86_64 the runtime's own Rust frames may omit
        // one, in which case `rbp` still holds the frame pointer of the
        // innermost function that DID establish one — generated code always
        // does — and that is exactly the frame the capture wants. What the
        // bound rules out is the remaining case: an `rbp` holding something
        // that is not a stack address at all, which would otherwise start the
        // walk on fabricated frame records.
        let probe = 0usize;
        let low = &probe as *const usize as usize;
        let mut n = 0usize;
        let mut fp = current_frame_pointer();
        if fp < low {
            return 0;
        }
        while n < out.len() && fp != 0 {
            if fp & FRAME_RECORD_ALIGN_MASK != 0 {
                break;
            }
            match fp.checked_add(16) {
                Some(end) if end <= top => {}
                _ => break,
            }
            // SAFETY: `fp` is word-aligned and `fp..fp+16` lies inside this
            // thread's stack, so both words of the frame record are readable.
            let return_address = unsafe { *((fp + 8) as *const usize) };
            let caller_fp = unsafe { *(fp as *const usize) };
            if return_address == 0 {
                break;
            }
            out[n] = return_address;
            n += 1;
            if caller_fp <= fp {
                break;
            }
            fp = caller_fp;
        }
        n
    }
}

#[cfg(not(all(
    any(target_vendor = "apple", target_os = "linux"),
    any(target_arch = "aarch64", target_arch = "x86_64")
)))]
mod walk {
    use super::MAX_CAPTURED_FRAMES;

    /// Windows and the non-frame-pointer targets capture a single `<anonymous>` frame, rather
    /// than guess at a chain shape the ABI does not guarantee.
    pub(super) fn capture(_out: &mut [usize]) -> usize {
        0
    }

    pub(crate) struct Origin;

    #[inline(always)]
    pub(crate) fn origin() -> Origin {
        Origin
    }

    pub(super) fn capture_js(
        _origin: Origin,
        _out: &mut [usize; MAX_CAPTURED_FRAMES],
        _want: usize,
    ) -> usize {
        0
    }

    pub(super) fn diag_stack_top() -> usize {
        0
    }

    pub(super) fn diag_frame_pointer() -> usize {
        0
    }
}

/// Copies to `out` the return addresses that can lie in a named body.
#[cfg(any(
    target_vendor = "apple",
    all(target_os = "linux", target_arch = "aarch64")
))]
fn keep_named_code(
    pcs: &[usize],
    code: crate::builtins::NamedCode,
    out: &mut [usize; MAX_CAPTURED_FRAMES],
) -> usize {
    let end = code
        .end
        .unwrap_or(code.last.saturating_add(MAX_FUNCTION_SPAN));
    // Inclusive: a call that does not return can be the last instruction.
    let named = code.first..=end;
    let kept = pcs.iter().filter(|pc| named.contains(pc));
    let mut n = 0;
    for (slot, pc) in out.iter_mut().zip(kept) {
        *slot = *pc;
        n += 1;
    }
    n
}

/// Capture the JS frames above `origin` (at most `want`) and encode them.
/// Returns `(buffer, len)`; `len == 0` means nothing was captured.
fn capture_encoded(
    origin: walk::Origin,
    want: usize,
) -> ([u8; MAX_CAPTURED_FRAMES * PC_CHARS], usize) {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    {
        return crate::snap_census::input_call("stack.capture", &format!("{:?}", (want,)), || {
            let mut pcs = [0usize; MAX_CAPTURED_FRAMES];
            let n = walk::capture_js(origin, &mut pcs, want);
            crate::snap_census::pc_check(&pcs[..n], walk::js_text_bounds());
            if diag_enabled() {
                eprintln!(
                    "[stackdiag] capture: frames={n} want={want} top={:#x} fp0={:#x} pcs={:x?}",
                    walk::diag_stack_top(),
                    walk::diag_frame_pointer(),
                    &pcs[..n]
                );
            }
            let mut blob = [0u8; MAX_CAPTURED_FRAMES * PC_CHARS];
            if n == 0 {
                return (blob, 0);
            }
            let len = encode_pcs(&pcs[..n], &mut blob);
            (blob, len)
        });
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    {
        #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
        {
            let mut pcs = [0usize; MAX_CAPTURED_FRAMES];
            let n = walk::capture_js(origin, &mut pcs, want);
            if diag_enabled() {
                eprintln!(
                    "[stackdiag] capture: frames={n} want={want} top={:#x} fp0={:#x} pcs={:x?}",
                    walk::diag_stack_top(),
                    walk::diag_frame_pointer(),
                    &pcs[..n]
                );
            }
            let mut blob = [0u8; MAX_CAPTURED_FRAMES * PC_CHARS];
            if n == 0 {
                return (blob, 0);
            }
            let len = encode_pcs(&pcs[..n], &mut blob);
            (blob, len)
        }
    }
}
/// Raw return addresses of the current native stack, innermost first, for
/// the GC's site-attribution diagnostics (`gc/diag_sites.rs`, the
/// `PERRY_ALLOC_SITE_SAMPLE` sampler). Every native frame, runtime ones
/// included, with no `Error.stackTraceLimit` and no encoding.
pub(crate) fn capture_ips(out: &mut [usize; MAX_CAPTURED_FRAMES]) -> usize {
    walk::capture(out)
}

/// Best-effort one-line description of a code address for diagnostics: the
/// registered JS display name when `ip` is inside a compiled user function,
/// else the nearest dynamic linker symbol (`dladdr`), else an executable-image
/// offset. `PERRY_STACK_SYMBOLS=1` opts into replacing that offset with a
/// retained static symbol. Never called on a hot path — the JS-name index takes
/// a lock, while the expensive static table is never loaded by default.
pub(crate) fn describe_ip(ip: usize) -> String {
    let js = crate::builtins::with_bundle_function_names(|names| {
        let lookup_ip = ip.saturating_sub(1);
        symbol_for_ip(names, lookup_ip).and_then(|(start, name)| {
            std::str::from_utf8(name)
                .ok()
                .map(|name| (start, name.to_string()))
        })
    })
    .flatten();
    if let Some((start, name)) = js.filter(|(_, name)| !name.is_empty()) {
        return format_js_description(ip, start, &name);
    }
    #[cfg(unix)]
    {
        if let Some(info) = dladdr_info(ip) {
            if info.dli_sname.is_null() {
                return describe_unnamed_native_ip(ip, info.dli_fbase as usize);
            } else {
                let name = unsafe { std::ffi::CStr::from_ptr(info.dli_sname) }.to_string_lossy();
                let off = ip.saturating_sub(info.dli_saddr as usize);
                let mut n = name.into_owned();
                if n.len() > 72 {
                    n.truncate(72);
                }
                return format!("{n}+{off:#x}");
            }
        }
    }
    format!("{ip:#x}")
}

#[cfg(unix)]
fn describe_unnamed_native_ip(ip: usize, image_base: usize) -> String {
    if stack_symbols_enabled() {
        if let Some((name, off)) = static_symbol_for_ip(ip, image_base) {
            return format!("rt:{name}+{off:#x}");
        }
    } else if executable_image_base() == Some(image_base)
        && let Some(off) = ip.checked_sub(image_base)
    {
        return format!("rt+{off:#x}");
    }
    format!("{ip:#x}")
}

fn format_js_description(ip: usize, start: usize, name: &str) -> String {
    if ip.saturating_sub(1).saturating_sub(start) > MAX_FUNCTION_SPAN / 2 {
        format!("js:{name}@{ip:#x}")
    } else {
        format!("js:{name}")
    }
}

#[cfg(unix)]
fn dladdr_info(ip: usize) -> Option<libc::Dl_info> {
    let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
    // SAFETY: `dladdr` only reads the address and fills `info`.
    (unsafe { libc::dladdr(ip as *const libc::c_void, &mut info) } != 0).then_some(info)
}

/// Static executable symbolization is deliberately opt-in: `nm` is a process
/// spawn and can consume seconds on a large retained-symbol binary. Read the
/// switch once so every default-path miss pays only a cached boolean load.
///
/// #11541: served by the `gc-instruments` feature. The `nm` table (process
/// spawn, output parse) was linked into every binary
/// because `PERRY_GC_DIAG`'s charge report can reach it; without the feature
/// this is a constant `false` and the table drops out of the link, and a
/// binary built without it aborts at startup when the knob is set (see
/// `gc::instruments::INSTRUMENT_KNOBS`).
#[cfg(unix)]
fn stack_symbols_enabled() -> bool {
    if !cfg!(perry_gc_instruments) {
        return false;
    }
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *crate::once_init::get_or_init(&ENABLED, || {
        crate::gc::env_flag_enabled("PERRY_STACK_SYMBOLS")
    })
}

/// Loaded base of this executable, derived without opening the executable or
/// spawning a tool. Zero is the cached failure sentinel; supported Unix image
/// bases are non-null.
#[cfg(unix)]
fn executable_image_base() -> Option<usize> {
    static IMAGE_BASE: OnceLock<usize> = OnceLock::new();
    let base = *crate::once_init::get_or_init(&IMAGE_BASE, || {
        // Anchored on `describe_ip`, which every caller already links: an
        // anchor inside the `nm` table would keep that table live.
        dladdr_info(describe_ip as *const () as usize)
            .map(|info| info.dli_fbase as usize)
            .unwrap_or(0)
    });
    (base != 0).then_some(base)
}

#[cfg(unix)]
struct StaticSymbolIndex {
    image_base: usize,
    /// Runtime-relocated `(text symbol start, demangled name)` entries.
    entries: Vec<(usize, String)>,
}

#[cfg(unix)]
fn static_symbol_index() -> &'static Option<StaticSymbolIndex> {
    static INDEX: OnceLock<Option<StaticSymbolIndex>> = OnceLock::new();
    INDEX.get_or_init(load_static_symbol_index)
}

#[cfg(unix)]
fn relocated_address(address: usize, preferred_base: usize, image_base: usize) -> Option<usize> {
    if image_base >= preferred_base {
        address.checked_add(image_base - preferred_base)
    } else {
        address.checked_sub(preferred_base - image_base)
    }
}

/// Read the executable's retained `t`/`T` symbols exactly once. `nm -nC`
/// gives us the same address order and demangling a developer would use by
/// hand, without making an object-file parser part of every shipped runtime.
/// A stripped image, a host without `nm`, or an unfamiliar `nm` format simply
/// leaves the old bare-address fallback in place.
#[cfg(unix)]
fn load_static_symbol_index() -> Option<StaticSymbolIndex> {
    let executable = std::env::current_exe().ok()?;
    #[cfg(test)]
    STATIC_SYMBOL_SPAWN_ATTEMPTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let output = std::process::Command::new("nm")
        .arg("-nC")
        .arg(executable)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = std::str::from_utf8(&output.stdout).ok()?;
    let mut preferred_base = None;
    let mut raw_entries = Vec::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let Some(address) = fields
            .next()
            .and_then(|word| usize::from_str_radix(word, 16).ok())
        else {
            continue;
        };
        let Some(kind) = fields.next() else {
            continue;
        };
        let name = fields.collect::<Vec<_>>().join(" ");
        if name.ends_with("__mh_execute_header") || name.ends_with("__executable_start") {
            preferred_base = Some(address);
        }
        if !matches!(kind, "t" | "T") || name.is_empty() {
            continue;
        }
        raw_entries.push((address, name));
    }
    if raw_entries.is_empty() {
        return None;
    }
    crate::cold_sort::sort_by_key(&mut raw_entries, |(address, _)| *address);

    // `dladdr` reports the loaded base. Mach-O and GNU-linked ELF images also
    // publish their preferred base as one of the marker symbols above. For an
    // ELF variant without that marker, select PIE-relative versus absolute
    // `nm` addresses by whichever places a text symbol nearest this function.
    let image_base = executable_image_base()?;
    let preferred_base = preferred_base.unwrap_or_else(|| {
        let anchor = load_static_symbol_index as *const () as usize;
        let absolute_distance = raw_entries
            .iter()
            .map(|(address, _)| address.abs_diff(anchor))
            .min()
            .unwrap_or(usize::MAX);
        let relative_distance = raw_entries
            .iter()
            .filter_map(|(address, _)| address.checked_add(image_base))
            .map(|address| address.abs_diff(anchor))
            .min()
            .unwrap_or(usize::MAX);
        if relative_distance < absolute_distance {
            0
        } else {
            image_base
        }
    });

    let mut entries: Vec<_> = raw_entries
        .into_iter()
        .filter_map(|(address, name)| {
            relocated_address(address, preferred_base, image_base).map(|address| (address, name))
        })
        .collect();
    crate::cold_sort::sort_by_key(&mut entries, |(address, _)| *address);
    entries.dedup_by(|right, left| right.0 == left.0);
    (!entries.is_empty()).then_some(StaticSymbolIndex {
        image_base,
        entries,
    })
}

#[cfg(unix)]
fn static_symbol_for_ip(ip: usize, image_base: usize) -> Option<(&'static str, usize)> {
    let index = static_symbol_index().as_ref()?;
    // Never apply the executable's lower-bound table to a shared library.
    if image_base != index.image_base {
        return None;
    }
    let at = index.entries.partition_point(|(address, _)| *address <= ip);
    let (start, name) = &index.entries[at.checked_sub(1)?];
    Some((name.as_str(), ip - *start))
}

/// The native stack for a diagnostic report: one numbered line per frame,
/// innermost first, each named by [`describe_ip`]. It reads no symbol table, so
/// a stripped image prints the same lines as an unstripped one.
#[cfg(unix)]
#[cold]
#[inline(never)]
pub(crate) fn native_stack() -> String {
    let mut pcs = [0usize; MAX_REPORTED_FRAMES];
    let n = walk::capture(&mut pcs);
    let lines: Vec<String> = pcs[..n]
        .iter()
        .enumerate()
        .map(|(i, &pc)| format!("{i:4}: {}", describe_ip(pc)))
        .collect();
    lines.join("\n")
}

/// `describe_ip` for a chain, innermost first, skipping frames inside `skip`
/// (a set of symbol-name substrings the caller considers plumbing). Returns
/// up to `max` descriptions joined by ` < `.
pub(crate) fn describe_chain(pcs: &[usize], max: usize) -> String {
    let mut out = Vec::with_capacity(max);
    for &pc in pcs {
        if out.len() >= max {
            break;
        }
        out.push(describe_ip(pc));
    }
    out.join(" < ")
}

// ---------------------------------------------------------------------------
// Resolution: address -> JS display name.
// ---------------------------------------------------------------------------

/// Resolve `ip` to the display name of the function containing it.
///
/// The binary search already guarantees the NEXT registered function starts
/// above `ip`, so the only open question is whether `ip` is inside THIS
/// function or past its end — and the registry has no end addresses, it names
/// starts. [`MAX_FUNCTION_SPAN`] is that missing bound, and it is what stops
/// an address well past the last registered function (every runtime Rust
/// frame, on a link layout that places the archives after the generated
/// objects) from being reported under that function's name.
///
/// The index contains only the codegen-only image registry, so runtime builtin
/// thunks cannot become predecessors at all. The remaining residual is within
/// the bundle: an address inside an UNREGISTERED generated function that sits
/// within the span of a registered one resolves to the preceding registered
/// name. That is the same shape as the collector's own function table
/// (`stack_maps_index.rs`: "a function with no safepoints is absent … so an
/// `ip` inside one resolves to the previous mapped function"). On ELF the
/// `.eh_frame_hdr` FDE that covers `ip` closes it; on Mach-O the linker's list
/// of functions closes it for the last body, which the runtime's code follows.
fn symbol_for_ip(
    names: &crate::builtins::BundleFunctionNames<'_>,
    ip: usize,
) -> Option<(usize, &'static [u8])> {
    let (start, name) = names.predecessor(ip)?;
    if ip - start > MAX_FUNCTION_SPAN {
        return None;
    }
    // Where the unwind tables give the containing function's exact start
    // (ELF), an address whose function is NOT the registered one is a frame
    // of an unregistered function (a module initializer, a thunk, runtime
    // code placed after the bundle) and is dropped rather than reported
    // under its neighbour's name. WebAssembly has no unwind tables to read.
    #[cfg(not(any(windows, target_family = "wasm")))]
    if let Some(fn_start) = crate::eh_walker::function_start_for(ip as u64)
        && fn_start != start as u64
    {
        return None;
    }
    #[cfg(target_vendor = "apple")]
    if names
        .bounds()
        .is_some_and(|code| code.last == start && code.end.is_some_and(|end| ip >= end))
    {
        return None;
    }
    Some((start, name))
}

#[path = "error_inline_frames.rs"]
mod inline_frames;

fn name_for_ip(
    names: &crate::builtins::BundleFunctionNames<'_>,
    ip: usize,
) -> Option<&'static [u8]> {
    symbol_for_ip(names, ip).map(|(_, name)| name)
}

/// Render captured frames as `.stack` frame lines, or `None` when nothing in
/// the capture resolved to a JS function.
///
/// Unresolved frames are DROPPED rather than printed as bare addresses. Node
/// elides its own internal frames the same way, and the frames this drops are
/// exactly the runtime's: `js_error_new_with_message`, `alloc_error`, the
/// builtin that invoked a callback. A capture in which nothing resolves
/// returns `None` so the caller can fall back to a single line
/// instead of producing a headed stack with no frames at all.
pub(crate) fn render_frames(blob: &[u8], limit: usize) -> Option<String> {
    #[cfg(test)]
    FRAME_RESOLUTION_ATTEMPTS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let pcs = decode_pcs(blob);
    if pcs.is_empty() {
        return None;
    }
    crate::builtins::with_bundle_function_names(|names| {
        if diag_enabled() {
            eprintln!(
                "[stackdiag] resolve: registry_entries={} first={:#x} last={:#x}",
                names.len(),
                names.first_key_value().map(|(a, _)| a).unwrap_or(0),
                names.last_key_value().map(|(a, _)| a).unwrap_or(0)
            );
            for pc in &pcs {
                let hit = name_for_ip(names, pc.saturating_sub(1))
                    .and_then(|n| std::str::from_utf8(n).ok().map(|s| s.to_string()));
                eprintln!("[stackdiag]   ip={pc:#x} -> {hit:?}");
            }
        }
        let mut out = String::new();
        let mut rendered = 0usize;
        // The frame just below this one, when it resolved: a boxed entry
        // whose body never returns cannot tail-call it, and its frame would
        // name the function a second time. Only a body-only record below a
        // callable one is that pair; two same-named callables are two frames.
        let mut inner: Option<(usize, &[u8])> = None;
        for pc in &pcs {
            if rendered >= limit {
                break;
            }
            // R-INLINE-FRAMES: the frames of the functions inlined at this
            // call come first, each named as its own physical frame would be
            // (an address at its entry; a function the registry does not name
            // is dropped, as its frame would have been).
            inline_frames::inlined_at(*pc, |entry| {
                if rendered >= limit {
                    return;
                }
                // An exact function entry: the registry names it exactly when
                // it has a record at that address (no containment question,
                // so no unwind-table check: a body without calls of its own
                // may have no unwind entry at all).
                let Some((start, name)) = names.predecessor(entry) else {
                    return;
                };
                let Ok(name) = std::str::from_utf8(name) else {
                    return;
                };
                if start != entry || name.is_empty() {
                    return;
                }
                inner = Some((start, name.as_bytes()));
                if rendered > 0 {
                    out.push('\n');
                }
                out.push_str("    at ");
                out.push_str(&crate::install_root::resolve_frame_label(
                    name,
                    entry as *const u8,
                ));
                if !name.starts_with("Object.<anonymous> (") && !name.starts_with("file://") {
                    out.push_str(" (<anonymous>)");
                }
                rendered += 1;
            });
            if rendered >= limit {
                break;
            }
            // A return address points AFTER the call instruction; on a tail
            // position that byte can belong to the next function, so resolve
            // the call site itself.
            let lookup_ip = pc.saturating_sub(1);
            let below = inner.take();
            let Some((start, name)) = symbol_for_ip(names, lookup_ip) else {
                continue;
            };
            let Ok(name) = std::str::from_utf8(name) else {
                continue;
            };
            if name.is_empty() {
                continue;
            }
            inner = Some((start, name.as_bytes()));
            if below.is_some_and(|(s, n)| {
                s != start
                    && n == name.as_bytes()
                    && names.is_callable_record(start)
                    && !names.is_callable_record(s)
            }) {
                continue;
            }
            if rendered > 0 {
                out.push('\n');
            }
            // `at <name> (<anonymous>)`, not a bare `at <name>`: V8 already
            // spells an unknown script position `(<anonymous>)`, and keeping
            // the `name (location)` shape is what lets the stack-parsing
            // libraries in real bundles (`error-stack-parser`,
            // `source-map-support`) read the name out of the frame at all.
            out.push_str("    at ");
            // A module label of an `@entry` program names its file below the
            // install root.
            out.push_str(&crate::install_root::resolve_frame_label(
                name,
                lookup_ip as *const u8,
            ));
            if lookup_ip.saturating_sub(start) > MAX_FUNCTION_SPAN / 2 {
                // The registry has starts, not exact extents. Preserve the JS
                // name inside the accepted span, but expose the raw address in
                // the suspicious outer half so a residual mis-name cannot
                // send an audit after the named function without a clue.
                out.push_str(" [");
                out.push_str(&format!("{pc:#x}"));
                out.push(']');
            }
            // Module labels carry their location: a bare ESM file URL or
            // CommonJS's Object.<anonymous> (path). Neither needs an unknown
            // location appended to it.
            if !name.starts_with("Object.<anonymous> (") && !name.starts_with("file://") {
                out.push_str(" (<anonymous>)");
            }
            rendered += 1;
        }
        if rendered == 0 { None } else { Some(out) }
    })
    .flatten()
}

/// `Error.stackTraceLimit` as the capture reads it: the own data value on
/// this thread's `Error` constructor, floored and clamped to
/// [`MAX_CAPTURED_FRAMES`]. A value that is not a number captures nothing
/// (V8 then leaves `stack` undefined; perry keeps the header line). No
/// `Error` constructor yet (runtime-internal errors during startup): V8's
/// default.
fn stack_trace_limit() -> usize {
    let ctor = crate::object::ERROR_CONSTRUCTOR_PTR.with(|c| c.get());
    if ctor == 0 {
        return RENDER_LIMIT;
    }
    let Some(bits) = crate::closure::closure_get_own_dynamic_prop(ctor, "stackTraceLimit") else {
        return 0;
    };
    let value = crate::value::JSValue::from_bits(bits.to_bits());
    if !value.is_number() {
        return 0;
    }
    let n = value.as_number();
    if n >= MAX_CAPTURED_FRAMES as f64 {
        MAX_CAPTURED_FRAMES
    } else if n >= 1.0 {
        n as usize
    } else {
        0
    }
}

/// #9486: build the `frames` payload for an error being constructed — the
/// `Error.stackTraceLimit` in force, the encoded JS return addresses, plus
/// the recorded #5247 line when there is one. Returns an empty vector when
/// there is nothing to record, in which case no string is allocated at all.
///
/// Always inlined, so the walk starts at the constructor frame that called
/// it (see [`walk::origin`]).
#[inline(always)]
pub(crate) fn capture_frames_payload() -> Vec<u8> {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    {
        return crate::snap_census::input_call("stack.payload", &format!("{:?}", ()), || {
            let origin = walk::origin();
            capture_frames_payload_from(origin)
        });
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    {
        #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
        {
            let origin = walk::origin();
            capture_frames_payload_from(origin)
        }
    }
}
#[inline(never)]
fn capture_frames_payload_from(origin: walk::Origin) -> Vec<u8> {
    let limit = stack_trace_limit();
    if limit == 0 {
        // `Error.stackTraceLimit = 0`: a header and no frame lines.
        return vec![ALPHABET[0]];
    }
    let (blob, len) = capture_encoded(origin, limit);
    // CALLLOC1: where frames are walked nothing is stored per call; the
    // innermost frame's line takes the stored call site's place.
    let recorded = recorded_stack_frame().or_else(innermost_js_frame_line);
    if len == 0 && recorded.is_none() {
        return Vec::new();
    }
    let recorded = recorded.unwrap_or_default();
    let mut out = Vec::with_capacity(1 + len + recorded.len() + 1);
    out.push(ALPHABET[limit]);
    out.extend_from_slice(&blob[..len]);
    if !recorded.is_empty() {
        out.push(b'\n');
        out.extend_from_slice(recorded.as_bytes());
    }
    out
}

/// Join a `.stack` header and its frame lines; no frame lines (an
/// `Error.stackTraceLimit` of 0) leaves the header alone, as in V8.
pub(crate) fn join_stack(head: &str, lines: &str) -> String {
    if lines.is_empty() {
        head.to_string()
    } else {
        format!("{head}\n{lines}")
    }
}

/// #9486: render the frame lines of a `.stack` from a captured `frames`
/// payload. The recorded #5247 call site comes first (it is the innermost
/// position we know), then the resolved native frames outward.
///
/// The payload's first character is the `Error.stackTraceLimit` the capture
/// ran under (an [`ALPHABET`] index); the frame lines stop there. An empty
/// payload is a capture that found nothing.
pub(crate) fn frames_payload_to_lines(payload: &[u8]) -> String {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    {
        return crate::snap_census::input_call(
            "stack.rendered",
            &format!("{:?}", (payload,)),
            || {
                let (limit, payload) = match payload.split_first() {
                    Some((c, rest)) => match decode_char(*c) {
                        Some(limit) => (limit as usize, rest),
                        None => (RENDER_LIMIT, payload),
                    },
                    None => (RENDER_LIMIT, payload),
                };
                if limit == 0 {
                    return String::new();
                }
                let (blob, recorded) = match payload.iter().position(|b| *b == b'\n') {
                    Some(at) => (&payload[..at], std::str::from_utf8(&payload[at + 1..]).ok()),
                    None => (payload, None),
                };
                // The recorded #5247 line is the innermost frame and counts toward it.
                let resolved = render_frames(blob, limit - usize::from(recorded.is_some()));
                match (recorded, resolved) {
                    (Some(line), Some(frames)) => format!("{line}\n{frames}"),
                    (Some(line), None) => line.to_string(),
                    (None, Some(frames)) => frames,
                    (None, None) => "    at <anonymous>".to_string(),
                }
            },
        );
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    {
        #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
        {
            let (limit, payload) = match payload.split_first() {
                Some((c, rest)) => match decode_char(*c) {
                    Some(limit) => (limit as usize, rest),
                    None => (RENDER_LIMIT, payload),
                },
                None => (RENDER_LIMIT, payload),
            };
            if limit == 0 {
                return String::new();
            }
            let (blob, recorded) = match payload.iter().position(|b| *b == b'\n') {
                Some(at) => (&payload[..at], std::str::from_utf8(&payload[at + 1..]).ok()),
                None => (payload, None),
            };
            // The recorded #5247 line is the innermost frame and counts toward it.
            let resolved = render_frames(blob, limit - usize::from(recorded.is_some()));
            match (recorded, resolved) {
                (Some(line), Some(frames)) => format!("{line}\n{frames}"),
                (Some(line), None) => line.to_string(),
                (None, Some(frames)) => frames,
                (None, None) => "    at <anonymous>".to_string(),
            }
        }
    }
}
/// #9486: format-and-memoise half of [`js_error_get_stack`].
pub(crate) unsafe fn materialize_error_stack(error: *mut ErrorHeader) -> *mut StringHeader {
    if !(*error).stack.is_null() {
        return (*error).stack;
    }
    // Reading the code allocates, and `error` is a bare pointer: root it
    // first and re-read it after every allocation.
    let scope = crate::gc::RuntimeHandleScope::new();
    let error_handle = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(error as i64));
    let current =
        || crate::value::js_nanbox_get_pointer(error_handle.get_nanbox_f64()) as *mut ErrorHeader;
    let code = crate::node_submodules::error_code_for_error(error);
    let error = current();
    let mut name = read_string_header_owned((*error).name);
    if let Some(code) = code {
        name = format!("{name} [{code}]");
    }
    let message = read_string_header_owned((*error).message);
    let head = if name.is_empty() {
        message
    } else if message.is_empty() {
        name
    } else {
        format!("{name}: {message}")
    };
    let head = if head.is_empty() {
        "Error".to_string()
    } else {
        head
    };
    let payload = read_string_header_owned((*error).frames);
    let text = join_stack(&head, &frames_payload_to_lines(payload.as_bytes()));

    let stack_ptr = js_string_from_bytes(text.as_ptr(), text.len() as u32);
    let stack_handle = scope.root_string_ptr(stack_ptr);
    let error = current();
    stack_handle.with_mut_ptr::<StringHeader, _>(|stack_ptr| {
        crate::gc::runtime_store_gc_ptr_slot(
            error as usize,
            &(*error).stack as *const _ as usize,
            stack_ptr as usize,
        );
        // The capture has served its purpose; releasing it keeps a long-lived
        // error from pinning 128 bytes of encoded addresses forever.
        crate::gc::runtime_store_gc_ptr_slot(
            error as usize,
            &(*error).frames as *const _ as usize,
            0,
        );
        stack_ptr
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[inline(never)]
    fn kept_runtime_symbol_probe(value: usize) -> usize {
        std::hint::black_box(value)
            .wrapping_mul(0x9486)
            .wrapping_add(17)
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn pcs_round_trip_through_the_ascii_blob() {
        let pcs = [0x1_0000_1234usize, 0x7fff_ffff_0000, 1, 0];
        let mut buf = [0u8; MAX_CAPTURED_FRAMES * PC_CHARS];
        let len = encode_pcs(&pcs, &mut buf);
        assert_eq!(len, pcs.len() * PC_CHARS);
        assert!(
            buf[..len].iter().all(|b| b.is_ascii_graphic()),
            "the blob rides in a StringHeader — every byte must be plain ASCII"
        );
        assert_eq!(decode_pcs(&buf[..len]), pcs.to_vec());
    }

    #[test]
    #[cfg(any(
        target_vendor = "apple",
        all(target_os = "linux", target_arch = "aarch64")
    ))]
    fn runtime_frames_give_way_to_the_js_frames_below_them() {
        let (first, last) = (0x1000_0000, 0x2000_0000);
        let end = last + 0x100;
        let runtime = end + 1;
        let mut pcs = vec![first + 8];
        pcs.extend(std::iter::repeat_n(runtime, MAX_CAPTURED_FRAMES + 4));
        pcs.extend([first - 1, last + 8, last + 16]);
        let mut out = [0usize; MAX_CAPTURED_FRAMES];
        let n = keep_named_code(
            &pcs,
            crate::builtins::NamedCode {
                first,
                last,
                end: Some(end),
            },
            &mut out,
        );
        assert_eq!(out[..n], [first + 8, last + 8, last + 16]);
    }

    #[test]
    fn a_malformed_blob_decodes_to_nothing_rather_than_to_addresses() {
        assert!(decode_pcs(b"AAA").is_empty(), "short blob");
        assert!(
            decode_pcs(b"AAAAAAA!").is_empty(),
            "character outside the alphabet"
        );
        assert!(decode_pcs(b"").is_empty(), "empty blob");
    }

    #[cfg(all(
        any(target_vendor = "apple", target_os = "linux"),
        any(target_arch = "aarch64", target_arch = "x86_64")
    ))]
    // Stands in for a compiled JS body: it publishes a bundle name below and,
    // on x86_64 Linux, lives in the JS text section as codegen places every
    // named body, the range the capture keeps frames of.
    #[cfg_attr(
        all(target_arch = "x86_64", target_os = "linux"),
        unsafe(link_section = "perry_js_text")
    )]
    // The probe's own frame must be on the stack while the constructor
    // captures: the result passes through `black_box`, so the construction
    // is a call that returns here, never a tail call that pops this frame
    // first (an optimized build turns `js_error_new()` in tail position into
    // a jump once it inlines it). Compiled JS calls the constructor and uses
    // its result, so it always keeps its frame.
    #[inline(never)]
    fn unread_error_probe() -> *mut ErrorHeader {
        std::hint::black_box(crate::error::js_error_new())
    }

    #[cfg(all(
        any(target_vendor = "apple", target_os = "linux"),
        any(target_arch = "aarch64", target_arch = "x86_64")
    ))]
    #[test]
    fn constructing_an_error_does_not_resolve_its_captured_names() {
        crate::builtins::test_publish_bundle_name(
            unread_error_probe as *const u8 as usize,
            b"unreadErrorProbe",
        );
        let before = FRAME_RESOLUTION_ATTEMPTS.load(std::sync::atomic::Ordering::SeqCst);
        let error = unread_error_probe();
        let scope = crate::gc::RuntimeHandleScope::new();
        let rooted = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(error as i64));
        unsafe {
            assert!(
                (*error).stack.is_null(),
                "construction must keep stack lazy"
            );
            assert!(
                !(*error).frames.is_null(),
                "the capture must actually be live"
            );
            assert_eq!(
                FRAME_RESOLUTION_ATTEMPTS.load(std::sync::atomic::Ordering::SeqCst),
                before,
                "names belong to the stack read, not construction",
            );
            assert!(!crate::error::js_error_get_stack(error).is_null());
            assert!(
                FRAME_RESOLUTION_ATTEMPTS.load(std::sync::atomic::Ordering::SeqCst) > before,
                "the stack read must exercise resolution",
            );
            let error =
                crate::value::js_nanbox_get_pointer(rooted.get_nanbox_f64()) as *mut ErrorHeader;
            assert!(
                (*error).frames.is_null(),
                "materialization must consume the capture"
            );
        }
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn new_image_replacement_is_visible_without_a_name_snapshot() {
        const START: usize = 0x0000_7d10_0010_0000;
        const BEFORE: &[u8] = b"bundleNameBefore";
        const AFTER: &[u8] = b"bundleNameAfter";
        crate::builtins::test_publish_bundle_name(START as *const u8 as usize, BEFORE);
        let mut blob = [0u8; MAX_CAPTURED_FRAMES * PC_CHARS];
        let len = encode_pcs(&[START + 32], &mut blob);
        assert_eq!(
            render_frames(&blob[..len], RENDER_LIMIT).as_deref(),
            Some("    at bundleNameBefore (<anonymous>)")
        );
        crate::builtins::test_publish_bundle_name(START as *const u8 as usize, AFTER);

        assert_eq!(
            render_frames(&blob[..len], RENDER_LIMIT).as_deref(),
            Some("    at bundleNameAfter (<anonymous>)"),
            "a new stack read must use the metadata owner's current name"
        );
    }

    /// The containment rule is the whole correctness story of the resolver: a
    /// registry entry names a function START, and mis-reading the gap after
    /// the last one is how a runtime frame would acquire a JS function's name.
    #[test]
    fn containment_rejects_addresses_past_a_function() {
        let names = crate::builtins::test_bundle_names(&[(0x1000, b"first"), (0x2000, b"second")]);
        assert_eq!(
            name_for_ip(&names, 0x1004).map(|n| n.to_vec()),
            Some(b"first".to_vec())
        );
        assert_eq!(
            name_for_ip(&names, 0x2000).map(|n| n.to_vec()),
            Some(b"second".to_vec())
        );
        assert!(
            name_for_ip(&names, 0x0fff).is_none(),
            "below the first entry belongs to nobody"
        );
        assert!(
            name_for_ip(&names, 0x2000 + MAX_FUNCTION_SPAN + 1).is_none(),
            "past the last entry by more than a function's plausible span is \
             a runtime frame, not `second`"
        );
    }

    /// The function the linker placed right after the last named one keeps its
    /// own frame out of the trace.
    #[test]
    #[cfg(any(
        target_vendor = "apple",
        all(target_os = "linux", target_arch = "aarch64")
    ))]
    fn the_last_named_function_ends_where_the_next_one_starts() {
        let last = kept_runtime_symbol_probe as *const () as usize;
        assert_ne!(std::hint::black_box(kept_runtime_symbol_probe(3)), 0);
        let end = crate::eh_walker::function_end_for(last).expect("the image lists its functions");
        let names = crate::builtins::test_bundle_names(&[(last, b"lastCompiled")]);
        assert_eq!(name_for_ip(&names, end - 1), Some(&b"lastCompiled"[..]));
        assert_eq!(name_for_ip(&names, end), None);
    }

    /// Builtin/getter thunks use the owned name-registration entry point. The
    /// stack index must use only codegen's image registry, or the lower-bound
    /// lookup gives every nearby runtime function the thunk's JS name.
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn describe_ip_does_not_name_runtime_code_after_a_builtin_thunk() {
        const THUNK_START: usize = 0x0000_7e00_0000_0000;
        const THUNK_NAME: &[u8] = b"get years";
        const BUNDLE_START: usize = THUNK_START - 2 * MAX_FUNCTION_SPAN;
        const BUNDLE_NAME: &[u8] = b"bundleWitness9979";
        static OWNER: crate::codegen_abi::FunctionMetadataOwner =
            crate::codegen_abi::FunctionMetadataOwner::native();
        let native = crate::codegen_abi::NativeFunctionInfo::new(
            unsafe { crate::closure::JsFunctionInfo::from_code(THUNK_START as *const u8, 0) },
            &OWNER,
        );
        crate::builtins::test_publish_bundle_name(BUNDLE_START as *const u8 as usize, BUNDLE_NAME);
        crate::builtins::register_function_name(&native.info, THUNK_NAME);
        assert_eq!(
            crate::builtins::test_registered_name(&native.info).as_deref(),
            Some("get years"),
            "the excluded thunk must still have its reflection name"
        );
        assert_eq!(describe_ip(BUNDLE_START + 32), "js:bundleWitness9979");
        let ip = THUNK_START + 32;
        let last_bundle_start = crate::builtins::with_bundle_function_names(|names| {
            names.last_key_value().map(|(start, _)| start)
        })
        .flatten();
        assert!(
            last_bundle_start.is_none_or(|start| ip.saturating_sub(start) > MAX_FUNCTION_SPAN),
            "the fake runtime thunk must sit outside the generated bundle range"
        );
        let description = describe_ip(ip);
        assert!(
            !description.starts_with("js:") && !description.contains("get years"),
            "runtime code after an owned builtin thunk was misnamed: {description}"
        );

        let mut blob = [0u8; MAX_CAPTURED_FRAMES * PC_CHARS];
        let len = encode_pcs(&[BUNDLE_START + 32, ip], &mut blob);
        assert_eq!(
            render_frames(&blob[..len], RENDER_LIMIT).as_deref(),
            Some("    at bundleWitness9979 (<anonymous>)"),
            "rendering must retain the bundle frame and omit the runtime thunk"
        );
        let far_ip = BUNDLE_START + MAX_FUNCTION_SPAN / 2 + 2;
        let len = encode_pcs(&[far_ip], &mut blob);
        assert_eq!(
            render_frames(&blob[..len], RENDER_LIMIT),
            Some(format!(
                "    at bundleWitness9979 [{far_ip:#x}] (<anonymous>)"
            )),
            "the rendered stack must preserve a suspicious frame's address"
        );
    }

    /// The outer half of the heuristic containment span is deliberately still
    /// accepted, but it must carry the original address so a residual false
    /// association is visible to the reader.
    #[test]
    fn suspicious_js_name_keeps_the_raw_ip_visible() {
        let start = 0x1000;
        let ip = start + MAX_FUNCTION_SPAN / 2 + 2;
        assert_eq!(
            format_js_description(ip, start, "maybeFunction"),
            format!("js:maybeFunction@{ip:#x}")
        );
    }

    /// The shipping default identifies executable-image misses by their PIE
    /// offset and must never enter the `nm` spawn path. The child process gives
    /// the cached flag a deterministic unset environment; removing the gate is
    /// sabotage-proved by the spawn counter becoming non-zero.
    #[cfg(unix)]
    #[test]
    fn describe_ip_defaults_to_an_executable_offset_without_spawning_nm() {
        const CHILD_ENV: &str = "PERRY_TEST_STACK_SYMBOLS_DEFAULT_CHILD";
        if std::env::var_os(CHILD_ENV).is_none() {
            let status =
                std::process::Command::new(std::env::current_exe().expect("current test binary"))
                    .arg("describe_ip_defaults_to_an_executable_offset_without_spawning_nm")
                    .arg("--nocapture")
                    .env_remove("PERRY_STACK_SYMBOLS")
                    .env(CHILD_ENV, "1")
                    .status()
                    .expect("launch isolated default stack-symbol witness");
            assert!(status.success(), "default stack-symbol witness failed");
            return;
        }

        assert!(!stack_symbols_enabled(), "the default child must be OFF");
        assert_eq!(
            STATIC_SYMBOL_SPAWN_ATTEMPTS.load(std::sync::atomic::Ordering::Relaxed),
            0
        );
        let ip = kept_runtime_symbol_probe as *const () as usize;
        assert_ne!(std::hint::black_box(kept_runtime_symbol_probe(3)), 0);
        let info = dladdr_info(ip).expect("the probe must belong to the main executable image");
        let image_base = executable_image_base().expect("the executable base must resolve");
        assert_eq!(info.dli_fbase as usize, image_base);

        // Mach-O dladdr can expose local symbols. Supply the missing-name
        // condition explicitly, retaining the real probe address and image.
        let description = describe_unnamed_native_ip(ip, image_base);
        assert_eq!(description, format!("rt+{:#x}", ip - image_base));
        assert_eq!(
            STATIC_SYMBOL_SPAWN_ATTEMPTS.load(std::sync::atomic::Ordering::Relaxed),
            0,
            "the default address fallback must not attempt to spawn `nm`"
        );
    }

    /// A kept local Rust symbol is present in the executable's static `t`
    /// table. Exercise a missing dynamic name explicitly because Mach-O can
    /// expose local symbols through dladdr. This isolated child opts into
    /// `PERRY_STACK_SYMBOLS`; no in-process test mutates the cached flag.
    /// The table is served by `gc-instruments` (#11541): without the feature
    /// the knob aborts at startup, so there is no opted-in state to test.
    #[cfg(all(unix, perry_gc_instruments))]
    #[test]
    fn describe_ip_names_a_kept_runtime_symbol_when_nm_is_opted_in() {
        const CHILD_ENV: &str = "PERRY_TEST_STACK_SYMBOLS_NM_CHILD";
        if std::env::var_os(CHILD_ENV).is_none() {
            let status =
                std::process::Command::new(std::env::current_exe().expect("current test binary"))
                    .arg("describe_ip_names_a_kept_runtime_symbol_when_nm_is_opted_in")
                    .arg("--nocapture")
                    .env("PERRY_STACK_SYMBOLS", "1")
                    .env(CHILD_ENV, "1")
                    .status()
                    .expect("launch isolated opt-in stack-symbol witness");
            assert!(status.success(), "opt-in stack-symbol witness failed");
            return;
        }

        assert!(stack_symbols_enabled(), "the opt-in child must be ON");
        let ip = kept_runtime_symbol_probe as *const () as usize;
        assert_ne!(std::hint::black_box(kept_runtime_symbol_probe(3)), 0);
        let info = dladdr_info(ip).expect("the probe must belong to the main executable image");

        let description = describe_unnamed_native_ip(ip, info.dli_fbase as usize);
        assert_eq!(
            STATIC_SYMBOL_SPAWN_ATTEMPTS.load(std::sync::atomic::Ordering::Relaxed),
            1,
            "the opted-in path must attempt exactly one `nm` spawn"
        );
        if static_symbol_index().is_none() {
            eprintln!("skipped symbol assertion: `nm -nC` could not read this test binary");
            return;
        }
        assert!(
            description.starts_with("rt:"),
            "static fallback did not identify a runtime symbol: {description}"
        );
        assert!(
            description.contains("kept_runtime_symbol_probe"),
            "static fallback did not demangle the probe name: {description}"
        );
        assert!(
            description.ends_with("+0x0"),
            "the exact function start should have offset zero: {description}"
        );
    }

    /// The report stack names every frame (std's printed `<unknown>` for each)
    /// and starts at the function that asked for it.
    #[cfg(unix)]
    #[test]
    fn native_stack_names_the_frames_of_its_caller() {
        let report = native_stack();
        let lines: Vec<&str> = report.lines().collect();
        assert!(lines.len() > 1, "{report}");
        for (i, line) in lines.iter().enumerate() {
            let name = line.strip_prefix(&format!("{i:4}: ")).expect(line);
            assert!(!name.is_empty() && name != "<unknown>", "{report}");
        }
    }

    /// A capture in which no address resolves must not produce an empty frame
    /// list — the caller has to be able to fall back.
    #[test]
    fn a_capture_with_no_resolvable_frame_renders_nothing() {
        let mut buf = [0u8; MAX_CAPTURED_FRAMES * PC_CHARS];
        // Address 8, which no registry can plausibly contain.
        let len = encode_pcs(&[8usize], &mut buf);
        assert_eq!(render_frames(&buf[..len], RENDER_LIMIT), None);
    }

    /// The payload carries the `Error.stackTraceLimit` the capture ran
    /// under: 0 renders no frame lines at all (the header stands alone), and
    /// a payload with no limit character falls back to the default.
    #[test]
    fn the_payload_limit_bounds_the_frame_lines() {
        assert_eq!(frames_payload_to_lines(b"A"), "");
        assert_eq!(join_stack("Error: x", ""), "Error: x");
        assert_eq!(
            frames_payload_to_lines(b"B\n    at recorded (<anonymous>)"),
            "    at recorded (<anonymous>)"
        );
        assert_eq!(frames_payload_to_lines(b""), "    at <anonymous>");
    }

    #[test]
    fn the_walk_sees_more_than_one_frame() {
        // The unit binary is Rust, not generated code, so nothing here
        // RESOLVES — but the chain itself must be walkable, which is the
        // half of the capture this crate can test on its own.
        #[inline(never)]
        fn innermost() -> usize {
            let mut pcs = [0usize; MAX_CAPTURED_FRAMES];
            capture_ips(&mut pcs) * PC_CHARS
        }
        #[inline(never)]
        fn middle() -> usize {
            std::hint::black_box(innermost())
        }
        let len = std::hint::black_box(middle());
        if cfg!(all(
            any(target_vendor = "apple", target_os = "linux"),
            any(target_arch = "aarch64", target_arch = "x86_64")
        )) {
            assert!(
                len >= 2 * PC_CHARS,
                "the frame-pointer chain must yield at least two return \
                 addresses from a two-deep call; got {} chars",
                len
            );
        }
    }
}
