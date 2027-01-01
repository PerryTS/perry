//! The conservative scan of the native stack and the
//! callee-saved registers, BESIDE the precise roots (NOROOTS_DESIGN.md).
//!
//! `PHEAP_ROOTS=compare` (an environment word read at run time, per thread):
//! every collection runs its precise roots and its trace as before, then this
//! scan; `gc/noroots.rs` checks that every cell a stack-map root names is
//! among the cells the scan names, and marks and counts what only the scan
//! names. Unset, nothing here runs but the origin capture at a collection's
//! entry (seven stores).
//!
//! RULE NP-2 (scan origin). A collection entry captures `rsp` and the six
//! callee-saved registers on its own frame ([`scan_origin`]) and publishes the
//! address for as long as it runs; the outermost entry wins. The scan reads
//! the six registers and every 8-byte word of `[origin.rsp, stack top)`. A
//! caller-saved register is dead across the call that reached the collector,
//! so a live value of a suspended frame is in that frame's memory or in a
//! callee-saved register, which is either still in the register at the
//! origin or was pushed by a frame above `origin.rsp`.
//!
//! R-SCAN-ENTRY. On the process's own stack the range ends where the process was entered
//! ([`read_end`]): above lie the arguments and the environment, which no frame owns. On a
//! thread's stack it ends at the thread's statics, which glibc puts above the first frame.
//!
//! RULE NP-3 (decoding a word). A POINTER/STRING/BIGINT boxed word names the
//! cell whose start (header + 8) is its payload. A raw word `w` in
//! `[0x1000, 2^48)` is a candidate address twice: `w`, and `w` plus the
//! receiver bias (`perry_abi::RECEIVER_HANDLE_FLOOR`). Where the system's
//! pointers can carry a tag in their top byte (Android and OpenHarmony on
//! AArch64), a raw word is read without it ([`address_bits`]). The biased candidate
//! names a cell only when it is that cell's exact start (header + header
//! size): a biased receiver is a handle, and a handle is a cell start.
//! The objects of `gc_malloc` answer to the same forms (`gc::noroots`).
//!
//! Where a pointer has 32 bits (wasm32), values keep their 8 bytes on 8-byte
//! boundaries and raw words have 4 on 4-byte boundaries: each aligned 8-byte
//! word is read once as a value and its two halves are raw candidates
//! ([`raw_candidates`]). A raw word or biased handle that compiled code keeps
//! in 64 bits is its low half, whatever the high half is: an address drops its
//! high half, so LLVM computes `value + 24` on the boxed value without taking
//! the tag off first. A tag therefore says nothing about the low half there; it
//! may be any address the cell answers to, not only its start.
//!
//! RULE NP-4 (resolving a candidate). `cells_named(a)`: the cell whose slot
//! holds `a` (header address and interior included) and the cell that ends
//! at `a`.
//!
//! RULE NP-6 (a target whose frames the scan does not read whole). wasm keeps
//! locals and operands outside the linear memory. The scan there reads what
//! compiled code stored to its linear-memory frame; a runtime frame names its
//! values through handle scopes. A collection may therefore start only in
//! compiled code, not wherever the program stands ([`compiled_points_only`]).

use core::cell::{Cell as Tls, UnsafeCell};

use super::{Cell, cells_named};

/// Callee-saved general registers of the ABI that can hold a value: rbx, rbp,
/// r12..r15 (SysV x86-64), and rdi, rsi (Windows x64); x19..x28, x29 (AAPCS64,
/// Windows on ARM64 included).
#[cfg(all(target_arch = "x86_64", not(windows)))]
pub const GP_REGS: usize = 6;
#[cfg(all(target_arch = "x86_64", windows))]
pub const GP_REGS: usize = 8;
#[cfg(target_arch = "aarch64")]
pub const GP_REGS: usize = 11;
/// Callee-saved floating-point words: none (SysV x86-64); xmm6..xmm15, two
/// words each (Windows x64); d8..d15, the low halves of v8..v15 (AAPCS64).
#[cfg(all(target_arch = "x86_64", not(windows)))]
pub const FP_REGS: usize = 0;
#[cfg(all(target_arch = "x86_64", windows))]
pub const FP_REGS: usize = 20;
#[cfg(target_arch = "aarch64")]
pub const FP_REGS: usize = 8;
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
pub const GP_REGS: usize = 0;
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
pub const FP_REGS: usize = 0;
/// Register words of an origin: the general ones first, then the FP ones.
pub const REGS: usize = GP_REGS + FP_REGS;

/// What a collection entry saw: its stack pointer and the callee-saved
/// registers ([`GP_REGS`], then [`FP_REGS`]). A register word is 64 bits on
/// both architectures, whatever the pointer width.
#[repr(C)]
pub struct ScanOrigin {
    pub rsp: usize,
    pub regs: [u64; REGS],
}

#[thread_local]
static ORIGIN: Tls<*const ScanOrigin> = Tls::new(core::ptr::null());

/// Publishes an origin while the entry that captured it runs. An entry
/// reached from another entry leaves the outer origin in place: the outer
/// frame is the one all mutator frames lie above.
pub struct OriginGuard(bool, *const ScanOrigin);

impl OriginGuard {
    /// The capture of a collection's own entry: used only when no origin is
    /// published (a path that passed no early entry).
    #[inline]
    pub fn enter(origin: &ScanOrigin) -> Self {
        know_stack_end();
        if ORIGIN.get().is_null() {
            ORIGIN.set(origin);
            Self(true, core::ptr::null())
        } else {
            Self(false, core::ptr::null())
        }
    }

    /// The capture of an early entry ([`from_entry`]): it replaces a published
    /// origin while it runs. An entry reached below another one lies deeper
    /// in the stack, so its range contains the outer one's: code that ran
    /// below the outer entry and asks for a collection is scanned.
    #[inline]
    pub fn enter_early(origin: &ScanOrigin) -> Self {
        know_stack_end();
        Self(true, ORIGIN.replace(origin))
    }
}

impl Drop for OriginGuard {
    #[inline]
    fn drop(&mut self) {
        if self.0 {
            ORIGIN.set(self.1);
        }
    }
}

/// Capture the scan origin on the frame of the function this is written in
/// and publish it to the end of the enclosing block. In the function itself,
/// not in a callee: a callee's frame is gone when the scan runs.
/// The stores of an origin capture, in the frame this is written in (a
/// callee's frame would be gone when the scan runs): the stack pointer and
/// every callee-saved register of the ABI that can hold a value. A register
/// this function's own prologue saved and reused has its saved copy in this
/// frame, at or above the captured stack pointer, where the stack part of
/// the scan reads it.
macro_rules! capture_origin {
    ($rec:expr) => {
        #[cfg(target_arch = "x86_64")]
        unsafe {
            core::arch::asm!(
                "mov qword ptr [rax], rsp",
                "mov qword ptr [rax + 8], rbx",
                "mov qword ptr [rax + 16], rbp",
                "mov qword ptr [rax + 24], r12",
                "mov qword ptr [rax + 32], r13",
                "mov qword ptr [rax + 40], r14",
                "mov qword ptr [rax + 48], r15",
                in("rax") $rec,
                options(nostack, preserves_flags),
            );
        }
        // Windows x64 also preserves rdi, rsi and all 128 bits of xmm6..xmm15.
        #[cfg(all(target_arch = "x86_64", windows))]
        unsafe {
            core::arch::asm!(
                "mov qword ptr [rax + 56], rdi",
                "mov qword ptr [rax + 64], rsi",
                "movups xmmword ptr [rax + 72], xmm6",
                "movups xmmword ptr [rax + 88], xmm7",
                "movups xmmword ptr [rax + 104], xmm8",
                "movups xmmword ptr [rax + 120], xmm9",
                "movups xmmword ptr [rax + 136], xmm10",
                "movups xmmword ptr [rax + 152], xmm11",
                "movups xmmword ptr [rax + 168], xmm12",
                "movups xmmword ptr [rax + 184], xmm13",
                "movups xmmword ptr [rax + 200], xmm14",
                "movups xmmword ptr [rax + 216], xmm15",
                in("rax") $rec,
                options(nostack, preserves_flags),
            );
        }
        // AAPCS64 6.1: x19-x28 and x29 are callee-saved, and the low 64 bits
        // of v8-v15. A NaN-boxed value is a `double`: one that lives across
        // a call is kept in d8-d15. x30 holds a return address (signed or
        // not, never a value); x18 is the platform register (the TEB on
        // Windows, the shadow call stack on Android and OpenHarmony) or a
        // caller-saved temporary.
        #[cfg(target_arch = "aarch64")]
        unsafe {
            core::arch::asm!(
                "mov x9, sp",
                "str x9, [x0]",
                "stp x19, x20, [x0, #8]",
                "stp x21, x22, [x0, #24]",
                "stp x23, x24, [x0, #40]",
                "stp x25, x26, [x0, #56]",
                "stp x27, x28, [x0, #72]",
                "str x29, [x0, #88]",
                "stp d8, d9, [x0, #96]",
                "stp d10, d11, [x0, #112]",
                "stp d12, d13, [x0, #128]",
                "stp d14, d15, [x0, #144]",
                in("x0") $rec,
                out("x9") _,
                options(nostack, preserves_flags),
            );
        }
        // wasm: no register holds a value in memory's sight, and the stack
        // grows down in linear memory: the record's own address (published,
        // so it has one) lies below every frame that called this one.
        #[cfg(target_family = "wasm")]
        unsafe {
            let rec: *mut $crate::pheap::scan::ScanOrigin = $rec;
            (*rec).rsp = rec as usize & !7;
        }
    };
}
pub(crate) use capture_origin;

macro_rules! scan_origin {
    () => {
        let mut __scan_origin = $crate::pheap::scan::ScanOrigin {
            rsp: 0,
            regs: [0; $crate::pheap::scan::REGS],
        };
        $crate::pheap::scan::capture_origin!(
            &mut __scan_origin as *mut $crate::pheap::scan::ScanOrigin
        );
        let _scan_origin_guard = $crate::pheap::scan::OriginGuard::enter(&__scan_origin);
    };
}
pub(crate) use scan_origin;

/// RULE NP-5 (early origin). In scan mode the scan origin is
/// captured on THIS frame, which holds the origin record and nothing else,
/// at every point where code outside the collector asks it for a decision or
/// a collection; `f` (the trigger evaluation, the collection) runs in frames
/// below it, which are therefore not scanned. Everything that called the
/// entry, compiled or runtime, lies above and is scanned. Not in scan mode:
/// `f` runs as before and the collection's own entry captures the origin.
#[inline(never)]
pub fn from_entry<R>(f: impl FnOnce() -> R) -> R {
    if !scanning() {
        return below_entry(f);
    }
    let mut origin = ScanOrigin {
        rsp: 0,
        regs: [0; REGS],
    };
    capture_origin!(&mut origin as *mut ScanOrigin);
    let _published = OriginGuard::enter_early(&origin);
    below_entry(f)
}

/// RULE NP-5 for an entry only compiled code calls. The entry took `origin` before it had a
/// frame: its caller's stack pointer at the call, and the callee-saved registers as that
/// caller left them. Between there and `f` lie only allocator frames, which hold no cell. A
/// word of one that this call did not write (padding, a slot of another path) is what an
/// earlier call left at that depth: read as a root, it keeps a dead cell, and through the
/// forwarding pointers of a grown array every buffer that came after it.
#[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
pub fn from_compiled<R>(origin: &ScanOrigin, f: impl FnOnce() -> R) -> R {
    if !scanning() {
        return below_entry(f);
    }
    if sabotage() & OWNFRAMES != 0 {
        return from_entry(f);
    }
    let _published = OriginGuard::enter_early(origin);
    below_entry(f)
}

/// Its own frame, so that nothing of `f` is inlined into [`from_entry`]'s.
#[inline(never)]
fn below_entry<R>(f: impl FnOnce() -> R) -> R {
    f()
}

const PRECISE: u8 = 1;
const COMPARE: u8 = 2;
const SCAN: u8 = 3;

/// `PHEAP_SABOTAGE` words of the scan (each must be caught by a test).
pub const NOREGS: u16 = 1;
pub const HALFSTACK: u16 = 2;
pub const NOHEADER: u16 = 4;
pub const NOBIAS: u16 = 8;
pub const NOEND: u16 = 16;
/// No stack word at all (registers only) / not the half of the range next to the origin.
pub const NOSTACK: u16 = 32;
pub const LOWHALF: u16 = 64;
/// The scan skips the captured FP callee-saved registers / the general ones.
pub const NOFPREG: u16 = 256;
pub const NOGPREG: u16 = 512;
/// The collection does not visit the runtime handle stack / the shadow slots.
pub const NOHANDLES: u16 = 1024;
pub const NOSHADOW: u16 = 2048;
/// A collection asked for by an allocation entry of compiled code reads the entry's own
/// frames too ([`from_compiled`]).
pub const OWNFRAMES: u16 = 128;
/// The scan reads the arguments and the environment of the process, and the statics of a
/// thread, too ([`read_end`]).
pub const ENVWORDS: u16 = 8192;
/// The scan looks up words that can name nothing too ([`may_name`]).
pub const ALLWORDS: u16 = 16384;
/// Not a fault: `gc::testing::rooted_only` leaves the stack out and names the
/// live handles instead (`test_visits_handles`).
#[cfg(any(test, feature = "gc-test-hooks"))]
pub const LIVE_HANDLES: u16 = 4096;

/// Every `PHEAP_SABOTAGE` word. The scan, the cycle and the heap each decode their own words from it.
pub const SABOTAGE_WORDS: [&str; 97] = [
    "stackunasked",
    "closestackonly",
    "raiselogs",
    "grownwords",
    "overflowall",
    "paddingwords",
    "countwords",
    "classtail",
    "growsilent",
    "disposesilent",
    "allwords",
    "unsweptall",
    "emptywalk",
    "envwords",
    "askgives",
    "pairgives",
    "jobsilent",
    "recordgives",
    "noidedges",
    "idsfree",
    "idsfinal",
    "endunasked",
    "outsidewords",
    "forgetsilent",
    "metarows",
    "fnrows",
    "leafarrays",
    "runslices",
    "hookslast",
    "bandofall",
    "dueheld",
    "plainrows",
    "ownframes",
    "noregs",
    "halfstack",
    "noheader",
    "nobias",
    "noend",
    "nostack",
    "lowhalf",
    "nofpreg",
    "nogpreg",
    "nohandles",
    "noshadow",
    "remembered",
    "repair",
    "dirty",
    "births",
    "edge",
    "dirtybit",
    "slotbit",
    "pageslots",
    "stay",
    "fullread",
    "heldbound",
    "oldroom",
    "committed",
    "deadparent",
    "freerow",
    "unsampled",
    // The marker (`cmark::Cm::read_env`).
    "nostart",
    "noyoungsnap",
    "nobornmark",
    "earlyend",
    "novalidate",
    "youngscope",
    "noclose",
    "minordisarm",
    "nolog",
    "norows",
    "noweakread",
    "noweaklog",
    "nopromoslots",
    "nomalloc",
    "noids",
    "nonotes",
    "noyoungholders",
    "noyoungpages",
    "noyounglarge",
    "noendlist",
    "endunread",
    "exactnotes",
    "oldunnoted",
    "nosweptbase",
    "nogrowth",
    "nopay",
    "noforget",
    "deadnames",
    "oldrownote",
    "nostartahead",
    "startages",
    "fullroom",
    "nobirthsweep",
    "leadall",
    "runstart",
    "sweepcursor",
    "freefirst",
];

/// The words `PHEAP_SABOTAGE` names.
pub fn sabotage_words() -> Vec<&'static str> {
    if !crate::pheap::SWITCHES {
        return Vec::new();
    }
    let named = std::env::var("PHEAP_SABOTAGE").unwrap_or_default();
    known_words("PHEAP_SABOTAGE", &named, &SABOTAGE_WORDS)
}

/// The words of the list `named`, the value of the switch `var`. A word that is not in `known`
/// ends the process: a run with a misspelled word would otherwise test nothing and pass.
pub(super) fn known_words(
    var: &str,
    named: &str,
    known: &'static [&'static str],
) -> Vec<&'static str> {
    (named.split(',').filter(|word| !word.is_empty()))
        .map(|word| {
            let found = known.iter().find(|known| **known == word);
            *found.unwrap_or_else(|| unknown_word(var, word, known))
        })
        .collect()
}

/// Reached from the refill of an allocation, so from GC leaves: it formats
/// nothing (`raw_stderr`).
#[cold]
#[inline(never)]
fn unknown_word(var: &str, word: &str, known: &[&str]) -> ! {
    use crate::raw_stderr::text;
    text(&["[noroots] FATAL: ", var, "=", word, ": not one of "]);
    for (i, known) in known.iter().enumerate() {
        text(&[if i == 0 { "" } else { "|" }, known]);
    }
    text(&["\n"]);
    std::process::abort();
}
// Cells seeded by a register word (read last: no stack word named them) and by a word of the upper half.
#[thread_local]
pub static REG_ONLY: Tls<u64> = Tls::new(0);
#[thread_local]
pub static UPPER_ONLY: Tls<u64> = Tls::new(0);

/// The address `halfstack` stops at and `lowhalf` starts at; 0 without an origin.
pub fn half_mark() -> usize {
    let origin = ORIGIN.get();
    if origin.is_null() {
        return 0;
    }
    let rsp = unsafe { (*origin).rsp };
    rsp + ((known_end(rsp, stack_top()).saturating_sub(rsp) / 2) & !7)
}

// 0 = the environment has not been read on this thread.
#[thread_local]
static MODE: Tls<u8> = Tls::new(0);
#[thread_local]
static SABOTAGE: Tls<u16> = Tls::new(0);
#[cold]
#[inline(never)]
fn read_env() -> u8 {
    // The mode follows the image. An image without root records
    // (compiled without roots) has the scan as its only stack root source.
    let records = cfg!(test) || crate::gc::image_has_root_records();
    let mode = match std::env::var("PHEAP_ROOTS").as_deref() {
        Ok("scan") => SCAN,
        Ok("") | Err(_) => {
            if records {
                PRECISE
            } else {
                SCAN
            }
        }
        Ok("compare") if records => COMPARE,
        Ok("precise") if records => PRECISE,
        Ok(other @ ("compare" | "precise")) => fatal(&format!(
            "PHEAP_ROOTS={other}: this image has no root records (compiled without roots); only the scan finds its stack roots"
        )),
        Ok(other) => fatal(&format!(
            "PHEAP_ROOTS={other}: not a mode (precise|compare|scan)"
        )),
    };
    // A runtime handle is a stack word on this target: root records do not
    // name it. (The test build visits the live handles from a list.)
    #[cfg(not(any(test, target_arch = "wasm32")))]
    if mode != SCAN {
        fatal(
            "this image has root records, but on this target only the stack scan finds the runtime's handles",
        );
    }
    let mut sabotage = 0u16;
    for word in sabotage_words() {
        sabotage |= match word {
            "noregs" => NOREGS,
            "halfstack" => HALFSTACK,
            "noheader" => NOHEADER,
            "nobias" => NOBIAS,
            "noend" => NOEND,
            "ownframes" => OWNFRAMES,
            "envwords" => ENVWORDS,
            "allwords" => ALLWORDS,
            "nostack" => NOSTACK,
            "lowhalf" => LOWHALF,
            "nofpreg" => NOFPREG,
            "nogpreg" => NOGPREG,
            "nohandles" => NOHANDLES,
            "noshadow" => NOSHADOW,
            _ => 0,
        };
    }
    SABOTAGE.set(sabotage);
    MODE.set(mode);
    mode
}

#[inline]
fn mode() -> u8 {
    if !crate::pheap::SWITCHES {
        return SCAN;
    }
    match MODE.get() {
        0 => read_env(),
        m => m,
    }
}

/// `PHEAP_ROOTS=compare` on this thread.
#[inline]
pub fn comparing() -> bool {
    mode() == COMPARE
}

/// `PHEAP_ROOTS=scan` on this thread: the scan is the only stack root source.
#[inline]
pub fn scanning() -> bool {
    mode() == SCAN
}

/// May a collection start wherever the program stands? In scan mode, on a
/// target whose scan reads every suspended frame whole. Then an allocation
/// slow path collects at once and compiled code holds no poll. Elsewhere a
/// collection that falls due at an allocation waits for the next precise
/// point (rule NP-6 on wasm, precise roots otherwise).
#[inline]
pub fn any_point() -> bool {
    crate::gc::conservative_scan_is_effective() && scanning()
}

/// Must every collection start in compiled code (R-COMPILED-POINT,
/// `gc::policy::owe_to_compiled_code`)? In scan mode, on a target whose scan
/// cannot read a runtime function's locals: wasm.
#[inline]
pub fn compiled_points_only() -> bool {
    !crate::gc::conservative_scan_is_effective() && scanning()
}

/// Is the first stack scan of a collection left to `gc::noroots::after_trace`?
/// Only in an audit build at the early moment (`pheap::audit`).
#[inline]
pub fn deferred() -> bool {
    #[cfg(feature = "pheap-audit")]
    if super::audit::early() {
        return scanning();
    }
    false
}

/// Whether `PHEAP_SABOTAGE=nohandles` drops the buffers of handles.
#[inline]
pub(crate) fn handles_dropped() -> bool {
    if !crate::pheap::SWITCHES {
        return false;
    }
    mode();
    SABOTAGE.get() & NOHANDLES != 0
}

/// Unit tests: this thread's collections read no stack word because the test
/// chose no mode, or because it runs inside `gc::testing::rooted_only`. The
/// runtime-handle scanner then visits the live handles, which are stack words
/// on this target.
#[cfg(all(any(test, feature = "gc-test-hooks"), not(target_arch = "wasm32")))]
pub fn test_visits_handles() -> bool {
    let precise = cfg!(test) && mode() == PRECISE && SABOTAGE.get() & NOSTACK == 0;
    precise || SABOTAGE.get() & LIVE_HANDLES != 0
}

/// Unit tests: this thread runs in scan mode, as every compiled program does.
/// The test build's default reads no stack word, so that a test can assert an
/// object's death; the live handles are visited from a list
/// (`test_visits_handles`). A test whose subject is a plain local, or which
/// must show that a handle is found where the program keeps it, calls this
/// first.
#[cfg(test)]
pub fn test_force_scan() {
    read_env();
    MODE.set(SCAN);
    FORCED.set(true);
}

// The test itself chose the scan (`test_force_scan`).
#[cfg(test)]
#[thread_local]
static FORCED: Tls<bool> = Tls::new(false);

/// Unit tests: while this lives, `PHEAP_ROOTS=scan` of the environment does
/// not hold on this thread. For a test that asserts an object's death: a dead
/// frame's word may still name the object under the scan. A test that chose
/// the scan itself keeps it.
#[cfg(test)]
pub struct NoStackGuard(u8);

#[cfg(test)]
impl NoStackGuard {
    pub fn new() -> Self {
        let before = mode();
        if before == SCAN && !FORCED.get() {
            MODE.set(PRECISE);
        }
        Self(before)
    }
}

#[cfg(test)]
impl Drop for NoStackGuard {
    fn drop(&mut self) {
        if !FORCED.get() {
            MODE.set(self.0);
        }
    }
}

/// Collect at every birth of a small cell on this thread, as `PHEAP_STRESS=everyalloc` does, or
/// stop that. Returns the number of collections so far.
#[cfg(test)]
pub(crate) fn test_every_birth_collects(on: bool) -> u64 {
    let h = super::heap();
    h.stress_every_alloc = on;
    // The window changed: no answer given before holds.
    crate::gc::trigger_watermark::retire_trigger_watermark();
    h.youngs + h.fulls
}

/// Unit tests: the scan of this thread reads no stack word and no register,
/// so an object survives only through a root that is not a local.
#[cfg(test)]
pub fn test_blind_scan() {
    mode();
    // A fault planted by the environment stays planted.
    SABOTAGE.set(SABOTAGE.get() | NOSTACK | NOREGS);
}

/// Unit tests: the collections of `f` scan these register words and no word of the stack.
#[cfg(test)]
pub fn test_with_registers<R>(words: &[u64], f: impl FnOnce() -> R) -> R {
    let before = (mode(), SABOTAGE.get());
    let mut origin = ScanOrigin {
        rsp: 0,
        regs: [0; REGS],
    };
    origin.rsp = &raw const origin as usize & !7;
    origin.regs[..words.len()].copy_from_slice(words);
    MODE.set(SCAN);
    SABOTAGE.set(before.1 | NOSTACK);
    let published = OriginGuard::enter_early(&origin);
    let result = f();
    drop(published);
    MODE.set(before.0);
    SABOTAGE.set(before.1);
    result
}

/// The words of this thread's stack from `sp` on.
#[cfg(test)]
pub(crate) fn test_words_from(sp: usize) -> u64 {
    ((known_end(sp, stack_top()) - sp) / 8) as u64
}

#[inline]
pub fn sabotage() -> u16 {
    if !crate::pheap::SWITCHES {
        return 0;
    }
    mode();
    SABOTAGE.get()
}

/// Tests: what this thread's scans leave out (`gc::testing::rooted_only`).
/// Returns what they left out before.
pub fn set_sabotage(bits: u16) -> u16 {
    mode();
    SABOTAGE.replace(bits)
}

#[cold]
#[inline(never)]
pub fn fatal(what: &str) -> ! {
    crate::raw_stderr::text(&["[noroots] FATAL: ", what, "\n"]);
    std::process::abort();
}

/// How a word names a cell. The order is the order of preference when several
/// words name one cell.
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Form {
    /// A boxed value whose payload is the cell start.
    Boxed = 0,
    /// A raw word equal to the cell start (header + 8).
    Start = 1,
    /// A raw word equal to the header address.
    Header = 2,
    /// A raw word inside the slot.
    Interior = 3,
    /// A raw word equal to the first byte after the slot.
    End = 4,
    /// A raw word that names the cell only after the receiver bias is added.
    Bias = 5,
}

pub const FORM_NAMES: [&str; 6] = ["boxed", "start", "header", "interior", "end", "bias"];

/// Where this thread's frames end ([`read_end`]; 0: not asked yet). The scan and
/// [`on_this_stack`] read this one word, so what the one takes for scanned the other scans.
#[thread_local]
static STACK_TOP: Tls<usize> = Tls::new(0);

/// Where a scan from `rsp` in the stack that ends at `top` ends: the known end, or `top`.
#[inline]
fn known_end(rsp: usize, top: usize) -> usize {
    let known = STACK_TOP.get();
    if rsp < known { known } else { top }
}

/// Asked once per thread, where its first origin is published: the question takes the
/// loader's lock, so no collection asks it. A scan of a thread that never asked reads the
/// stack to its top.
#[inline]
fn know_stack_end() {
    if STACK_TOP.get() == 0 {
        find_stack_top();
    }
}

#[cold]
#[inline(never)]
fn find_stack_top() -> usize {
    let here = 0usize;
    let top = read_end(&raw const here as usize, stack_top());
    STACK_TOP.set(top);
    top
}

/// The exclusive upper bound of the memory of this thread's stack (0: unknown).
fn stack_top() -> usize {
    super::os::stack_bounds().1
}

/// Where the scan from `rsp` in a stack that ends at `top` ends (R-SCAN-ENTRY).
///
/// The address the process was entered at lies in one stack only, the one the kernel made. A
/// scan that starts below it in that stack ends there.
///
/// glibc puts the static thread locals of a thread it makes into the top of its stack, above
/// its first frame (`native_stack::thread_statics`): the scan ends there. They are no frame. The
/// collector's own state is among them (the page it cuts cells from, its lists), and such a
/// word names whatever dead cell lies there, another one at each scan of the same stop. A cell
/// a thread local holds is held by its scanner, as on the process's first thread, whose thread
/// locals lie in no stack.
///
/// Every other stack is read to its top. Too much is safe there, too little is not:
/// - macOS puts the start code's frame and the strings of the first stack into one mapping
///   without a name for the border. A thread's locals come from `malloc`.
/// - Windows has neither arguments nor thread locals on a stack (they hang off the TEB).
/// - musl's `pthread_getattr_np` names a top below the thread locals.
/// - Android and OpenHarmony: no border is known for certain.
fn read_end(rsp: usize, top: usize) -> usize {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if sabotage() & ENVWORDS == 0 {
        let entry = crate::native_stack::process_entry();
        if rsp < entry && entry < top && entry & 7 == 0 {
            return entry;
        }
        let statics = crate::native_stack::thread_statics(rsp, top);
        if rsp < statics && statics < top {
            return statics;
        }
    }
    let _ = rsp;
    top
}

/// Whether `address` lies in the part of this thread's stack that a collection
/// from here reads: between this frame and the stack's upper bound. False
/// when the bound is unknown.
#[inline(always)]
pub(crate) fn on_this_stack(address: usize) -> bool {
    // Not the address of a local: inlined, this frame is the caller's, and its
    // locals lie in any order.
    let here: usize;
    #[cfg(target_arch = "x86_64")]
    // SAFETY: reads a register.
    unsafe {
        std::arch::asm!("mov {}, rsp", out(reg) here, options(nomem, nostack, preserves_flags));
    }
    #[cfg(target_arch = "aarch64")]
    // SAFETY: reads a register.
    unsafe {
        std::arch::asm!("mov {}, sp", out(reg) here, options(nomem, nostack, preserves_flags));
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        let local = 0u8;
        here = &raw const local as usize;
    }
    let mut top = STACK_TOP.get();
    if top == 0 {
        top = find_stack_top();
    }
    address >= here && address < top
}

/// The lowest stack address the scan of this collection reads (0: no origin).
pub fn origin_rsp() -> usize {
    let origin = ORIGIN.get();
    if origin.is_null() {
        0
    } else {
        unsafe { (*origin).rsp }
    }
}

/// Call `f(word, where)` for the captured registers (`where` = 0..REGS) and
/// for every word of `[origin.rsp, `[`read_end`]`)` (`where` = its address).
/// Returns that range. No origin or no stack bound is fatal: a scan that
/// silently reads less is a collector that frees live cells.
pub fn for_each_word(f: &mut dyn FnMut(u64, usize)) -> (usize, usize) {
    let origin = ORIGIN.get();
    if origin.is_null() {
        fatal(
            "a collection reached the stack scan without a scan origin (an entry that does not capture one)",
        );
    }
    let at = origin as usize;
    let origin = unsafe { &*origin };
    let (low, top) = super::os::stack_bounds();
    if top == 0 {
        fatal("the stack bound of this thread is unknown");
    }
    // An origin outside the thread's own stack (a collection entered on an
    // alternate signal stack) is a stop, never a scan of the wrong range.
    if origin.rsp == 0
        || origin.rsp & 7 != 0
        || origin.rsp < low
        || origin.rsp >= top
        || top & 7 != 0
    {
        fatal(&format!(
            "scan origin rsp=0x{:x} does not lie in this thread's stack [0x{low:x}, 0x{top:x})",
            origin.rsp
        ));
    }
    let top = known_end(origin.rsp, top);
    let sabotage = sabotage();
    let mid = origin.rsp + (((top - origin.rsp) / 2) & !7);
    let end = if sabotage & NOSTACK != 0 {
        origin.rsp
    } else if sabotage & HALFSTACK != 0 {
        mid
    } else {
        top
    };
    // The origin record lies in the range; its words are the registers, read above.
    let record = at..at + core::mem::size_of::<ScanOrigin>();
    let mut a = if sabotage & LOWHALF != 0 {
        mid
    } else {
        origin.rsp
    };
    while a < end {
        if !record.contains(&a) {
            f(unsafe { *(a as *const u64) }, a);
        }
        a += 8;
    }
    // The registers last, so a cell they seed was named by no stack word.
    if sabotage & NOREGS == 0 {
        for (i, &reg) in origin.regs.iter().enumerate() {
            let skip = if i < GP_REGS { NOGPREG } else { NOFPREG };
            if sabotage & skip == 0 {
                f(reg, i);
            }
        }
    }
    (origin.rsp, top)
}

/// The two raw words in an 8-byte word of a target with 32-bit pointers, low
/// address first (little-endian).
#[cfg(any(test, target_pointer_width = "32"))]
pub(crate) const fn halves(word: u64) -> [u32; 2] {
    [word as u32, (word >> 32) as u32]
}

/// The candidate addresses of an 8-byte stack word read as raw words (0: none).
#[cfg(target_pointer_width = "32")]
#[inline]
pub(crate) fn raw_candidates(word: u64, _tagged_pointers: bool) -> [usize; 2] {
    halves(word).map(|half| if half < 0x1000 { 0 } else { half as usize })
}

/// The candidate address of a stack word read as a raw word (0: none).
#[cfg(target_pointer_width = "64")]
#[inline]
pub(crate) fn raw_candidates(word: u64, tagged_pointers: bool) -> [usize; 1] {
    let word = address_bits(word, tagged_pointers);
    if (0x1000..1u64 << 48).contains(&word) {
        [word as usize]
    } else {
        [0]
    }
}

fn raw(a: usize, bias: bool, sabotage: u16, f: &mut dyn FnMut(Cell, Form)) {
    let (holds, ends) = cells_named(a);
    if bias {
        if let Some(cell) = holds {
            if a == cell.header as usize + crate::gc::GC_HEADER_SIZE {
                f(cell, Form::Bias);
            }
        }
        return;
    }
    if let Some(cell) = holds {
        let header = cell.header as usize;
        if !(sabotage & NOHEADER != 0 && a < header + 8) {
            let form = if a == header + 8 {
                Form::Start
            } else if a == header {
                Form::Header
            } else {
                Form::Interior
            };
            f(cell, form);
        }
    }
    if let Some(cell) = ends {
        if sabotage & NOEND == 0 {
            f(cell, Form::End);
        }
    }
}

/// Can a pointer of this system carry a tag in its top byte? Bionic and
/// OpenHarmony run AArch64 processes with the top byte ignored, and bionic's
/// `malloc` returns tagged addresses. The page heap and mimalloc map their
/// own, untagged pages.
const TAGGED_POINTERS: bool = cfg!(all(
    target_arch = "aarch64",
    any(target_os = "android", target_env = "ohos")
));

/// The address a raw word stands for: without its top byte where that byte
/// can be a pointer tag. A boxed word is decoded before this is asked.
#[inline]
pub(crate) const fn address_bits(word: u64, tagged_pointers: bool) -> u64 {
    if tagged_pointers {
        word & 0x00FF_FFFF_FFFF_FFFF
    } else {
        word
    }
}

/// [`raw_candidates`] with this target's pointer-tag rule.
#[inline]
pub(crate) fn raw_addresses(word: u64) -> impl Iterator<Item = usize> {
    raw_candidates(word, TAGGED_POINTERS)
        .into_iter()
        .filter(|&a| a != 0)
}

/// Can `word` name anything? No for a word without a heap tag that is no address either (zero,
/// a small or a large number): [`named`] and `noroots::malloc_named` find nothing for it.
#[inline]
pub(crate) fn may_name(word: u64) -> bool {
    crate::value::is_heap_ref_bits(word) || raw_addresses(word).next().is_some()
}

/// Rules NP-3 and NP-4: call `f` for every cell of this thread's page heap
/// that `word` names (none, or up to four for a raw word).
pub fn named(word: u64, f: &mut dyn FnMut(Cell, Form)) {
    named_as(word, TAGGED_POINTERS, f);
}

/// [`named`] with the target's pointer-tag rule given.
#[inline]
pub(crate) fn named_as(word: u64, tagged_pointers: bool, f: &mut dyn FnMut(Cell, Form)) {
    // A growing string does not store the address of its cell as it is.
    let mut boxed = 0;
    if crate::value::is_heap_ref_bits(word) {
        let a = crate::value::heap_ref_addr(word);
        if let Some(cell) = super::cell_of(a) {
            if cell.header as usize + 8 == a {
                f(cell, Form::Boxed);
                boxed = a;
            }
        }
        // With 32-bit pointers the same bits may be two raw words, or an
        // address inside the cell that compiled code left its tag on.
        if cfg!(target_pointer_width = "64") {
            return;
        }
    }
    let sabotage = sabotage();
    for a in raw_candidates(word, tagged_pointers) {
        if a == 0 || a == boxed {
            continue;
        }
        raw(a, false, sabotage, f);
        if sabotage & NOBIAS == 0 {
            if let Some(a) = a.checked_add(perry_abi::RECEIVER_HANDLE_FLOOR) {
                raw(a, true, sabotage, f);
            }
        }
    }
}

/// Sums and maxima over the collections of this thread (compare mode).
#[derive(Clone, Copy)]
pub struct Stats {
    pub collections: u64,
    pub young: u64,
    /// Collections at which build 14 would have run its own stack scan.
    pub alloc_point: u64,
    pub words_sum: u64,
    pub words_max: u64,
    /// Words that named a cell or a malloc object.
    pub cand_sum: u64,
    pub cand_max: u64,
    /// Distinct cells named.
    pub named_sum: u64,
    pub precise_slots: u64,
    pub precise_cells: u64,
    /// Stack-map slots outside `[origin.rsp, top)` (a register location).
    pub precise_outside: u64,
    /// Stack-map roots into the page heap that name no allocated cell.
    pub precise_no_cell: u64,
    /// Cells only the scan named, by form.
    pub extra_roots: [u64; 6],
    pub extra_malloc_roots: u64,
    /// Named cells without a usable header (not marked).
    pub no_header: u64,
    /// Cells and bytes the second trace marked: young after the collection / old after it.
    pub extra_young_cells: u64,
    pub extra_young_bytes: u64,
    pub extra_old_cells: u64,
    pub extra_old_bytes: u64,
    pub extra_young_bytes_max: u64,
    pub extra_old_bytes_max: u64,
    /// The same bytes at collections where build 14 has precise roots only.
    pub extra_bytes_precise_point: u64,
    /// Raw words inside a malloc object but not at its start or header (fulls).
    pub malloc_interior: u64,
    pub scan_ns: u64,
    pub scan_ns_max: u64,
    pub maps_ns: u64,
    pub maps_ns_max: u64,
}

struct StatsCell(UnsafeCell<Stats>);
unsafe impl Sync for StatsCell {}

#[thread_local]
static STATS: StatsCell = StatsCell(UnsafeCell::new(Stats {
    collections: 0,
    young: 0,
    alloc_point: 0,
    words_sum: 0,
    words_max: 0,
    cand_sum: 0,
    cand_max: 0,
    named_sum: 0,
    precise_slots: 0,
    precise_cells: 0,
    precise_outside: 0,
    precise_no_cell: 0,
    extra_roots: [0; 6],
    extra_malloc_roots: 0,
    no_header: 0,
    extra_young_cells: 0,
    extra_young_bytes: 0,
    extra_old_cells: 0,
    extra_old_bytes: 0,
    extra_young_bytes_max: 0,
    extra_old_bytes_max: 0,
    extra_bytes_precise_point: 0,
    malloc_interior: 0,
    scan_ns: 0,
    scan_ns_max: 0,
    maps_ns: 0,
    maps_ns_max: 0,
}));

#[inline]
pub fn stats() -> &'static mut Stats {
    unsafe { &mut *STATS.0.get() }
}

/// The line of `PHEAP_EXIT_REPORT` (compare mode only).
pub fn report() {
    if !comparing() && !scanning() {
        return;
    }

    let s = stats();
    let r = s.extra_roots;
    eprintln!(
        "[noroots-exit] collections={} young={} alloc_point={} words_sum={} words_max={} cand_sum={} cand_max={} named_sum={} \
         precise_slots={} precise_cells={} precise_outside_stack={} precise_no_cell={} \
         extra_roots={} by_form=boxed:{},start:{},header:{},interior:{},end:{},bias:{} extra_malloc_roots={} no_header={} \
         extra_young_cells={} extra_young_bytes={} extra_old_cells={} extra_old_bytes={} extra_young_bytes_max={} extra_old_bytes_max={} \
         extra_bytes_precise_point={} malloc_interior={} scan_ns={} scan_ns_max={} maps_ns={} maps_ns_max={} sabotage={} reg_only={} upper_only={}",
        s.collections,
        s.young,
        s.alloc_point,
        s.words_sum,
        s.words_max,
        s.cand_sum,
        s.cand_max,
        s.named_sum,
        s.precise_slots,
        s.precise_cells,
        s.precise_outside,
        s.precise_no_cell,
        r.iter().sum::<u64>(),
        r[0],
        r[1],
        r[2],
        r[3],
        r[4],
        r[5],
        s.extra_malloc_roots,
        s.no_header,
        s.extra_young_cells,
        s.extra_young_bytes,
        s.extra_old_cells,
        s.extra_old_bytes,
        s.extra_young_bytes_max,
        s.extra_old_bytes_max,
        s.extra_bytes_precise_point,
        s.malloc_interior,
        s.scan_ns,
        s.scan_ns_max,
        s.maps_ns,
        s.maps_ns_max,
        sabotage(),
        REG_ONLY.get(),
        UPPER_ONLY.get()
    );
}
