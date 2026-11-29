//! Owned single-phase stack walker for the exception transport (#7302
//! follow-up): the fast path that replaces `_Unwind_RaiseException`'s
//! two-phase, decode-every-frame-every-throw walk.
//!
//! Why it exists: the system unwinder re-decodes CFI for every frame on
//! every throw, twice (search + cleanup). Perry knows the throw target
//! before it starts (the handler stack is the search result), and throw
//! paths repeat — so a single-phase walk over a **per-PC row cache** turns
//! the second and every later throw through a call site into a few loads
//! per frame instead of a DWARF evaluation.
//!
//! Phasing (each phase verified against the system unwinder before the
//! next builds on it):
//!   W0 (this file): capture the register context, decode `.eh_frame` via
//!       `gimli` with a per-PC cache, step the stack — and prove the frame
//!       chain matches `_Unwind_Backtrace` exactly (differential test).
//!   W1: predict the landing (pad PC + CFA) for a real throw and assert
//!       the prediction inside the personality while the system unwinder
//!       still performs the transfer.
//!   W2: direct register-install transfer + fallback to the system
//!       unwinder for undecodable frames (with a liveness counter), then
//!       flip `js_throw`'s raise path.
//!
//! Targets: aarch64 (Mach-O compact unwind + DWARF, ELF DWARF) and x86_64
//! ELF. The arch part is only the tracked register set and the
//! capture/install asm; image discovery is per object format. Where no
//! image is found (Intel macOS, iOS, Android, 32-bit, WASI) the walker
//! reports unavailable and the system unwinder carries every throw — same
//! observable behavior, slower path. Windows x64 runs the same algorithm
//! over the OS decoder (`eh_windows.rs`, `try_fast_transport`).

use std::sync::{Mutex, OnceLock};

use gimli::{
    BaseAddresses, CfaRule, EhFrame, NativeEndian, RegisterRule, UnwindContext, UnwindSection,
};

#[cfg(not(target_arch = "x86_64"))]
mod arch {
    /// Registers the walker tracks on aarch64: the callee-saved integer set
    /// (x19..x28), fp, lr, sp, and the callee-saved float halves d8..d15.
    ///
    /// The float registers are never needed to *step* (no CFA rule routes
    /// through one), but they must be restored when we install a context
    /// ourselves — a handler frame holding a live `f64` in d8..d15 across the
    /// `try` would otherwise resume with a stale value. Silent numeric
    /// corruption, so they are tracked from the start rather than bolted on.
    /// Indices: 0..=9 → x19..x28, 10 → fp(x29), 11 → lr(x30), 12 → sp,
    /// 13..=20 → d8..d15.
    pub(crate) const N_TRACKED: usize = 21;
    pub(crate) const FP: usize = 10;
    pub(crate) const LR: usize = 11;
    pub(crate) const SP: usize = 12;
    pub(crate) const D0: usize = 13;
    /// lr is a real register: a frame whose row does not reload it (a leaf)
    /// leaves the caller's return address live in it.
    pub(crate) const RA_IS_COLUMN: bool = false;

    /// Map a DWARF register number (aarch64) to a tracked index.
    /// X0..X30 = 0..30, SP = 31, V0..V31 = 64..95 (so d8 = 72).
    pub(crate) fn dwarf_to_idx(reg: u16) -> Option<usize> {
        match reg {
            19..=28 => Some(reg as usize - 19),
            29 => Some(FP),
            30 => Some(LR),
            31 => Some(SP),
            72..=79 => Some(D0 + (reg as usize - 72)),
            _ => None,
        }
    }
}

#[cfg(target_arch = "x86_64")]
mod arch {
    /// Registers the walker tracks on x86_64 SysV: the callee-saved set
    /// (rbx, rbp, r12..r15; SysV has no callee-saved vector registers), rsp,
    /// and the return-address column. Indices: 0 → rbx, 1 → rbp,
    /// 2..=5 → r12..r15, 6 → rsp, 7 → return address.
    pub(crate) const N_TRACKED: usize = 8;
    pub(crate) const FP: usize = 1;
    pub(crate) const LR: usize = 7;
    pub(crate) const SP: usize = 6;
    pub(crate) const D0: usize = 0; // no tracked float registers
    /// The return address is a CFI column, not a register: every frame's row
    /// must reload it (from CFA-8). It is cleared before the reloads, so a
    /// row without that rule (the outermost frame's "undefined") ends the
    /// walk at pc 0 instead of repeating the callee's pc.
    pub(crate) const RA_IS_COLUMN: bool = true;

    /// Map a DWARF register number (x86_64) to a tracked index.
    /// rax 0, rdx 1, rcx 2, rbx 3, rsi 4, rdi 5, rbp 6, rsp 7, r8..r15 8..15,
    /// return address 16.
    pub(crate) fn dwarf_to_idx(reg: u16) -> Option<usize> {
        match reg {
            3 => Some(0),
            6 => Some(FP),
            12..=15 => Some(2 + (reg as usize - 12)),
            7 => Some(SP),
            16 => Some(LR),
            _ => None,
        }
    }
}

pub(crate) use arch::N_TRACKED;
use arch::{dwarf_to_idx, D0, FP, LR, RA_IS_COLUMN, SP};

/// Register context at a point in the walk (indices: see `arch`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WalkRegs {
    pub regs: [u64; N_TRACKED],
    pub pc: u64,
}

/// Largest stack span the walk will consider plausible (8 MB is the
/// default main-thread stack on macOS; perry worker threads are smaller).
/// Anything beyond this from the starting SP is a misdecode, not a frame.
const MAX_STACK_SPAN: u64 = 64 * 1024 * 1024;

// ---------------------------------------------------------------------------
// Context capture and install.
// ---------------------------------------------------------------------------

#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
mod capture {
    /// Layout must match the store order in `perry_eh_capture_context`
    /// and the load order in `perry_eh_install_context`: the tracked set in
    /// `arch` index order (`N_TRACKED` slots).
    #[repr(C)]
    pub struct RawCtx {
        pub x: [u64; super::N_TRACKED],
    }

    unsafe extern "C" {
        /// Stores the tracked register set of its CALLER into `out` (it is a
        /// leaf without a frame). Returns the return address (the capture
        /// call site in the caller) so the walk starts in the caller.
        pub fn perry_eh_capture_context(out: *mut RawCtx) -> u64;

        /// Install `ctx` and jump to `pad`: restores the callee-saved
        /// registers, sets sp, passes the exception object and a zero
        /// selector in the two registers a `landingpad` reads, then
        /// branches. Never returns.
        pub fn perry_eh_install_context(ctx: *const RawCtx, pad: u64, exc: u64) -> !;
    }

    /// Mach-O prefixes every C symbol with an underscore; ELF does not. The
    /// asm below defines these two symbols by hand, so it has to spell the
    /// prefix itself — hardcoding Mach-O's built a runtime that cannot LINK on
    /// aarch64 Linux (`undefined reference to perry_eh_capture_context`, the
    /// declaration resolving to the unprefixed name while the definition
    /// carried the prefix).
    #[cfg(target_vendor = "apple")]
    macro_rules! eh_sym {
        ($name:literal) => {
            concat!("_", $name)
        };
    }
    #[cfg(not(target_vendor = "apple"))]
    macro_rules! eh_sym {
        ($name:literal) => {
            $name
        };
    }

    #[cfg(target_arch = "aarch64")]
    core::arch::global_asm!(
        ".p2align 2",
        concat!(".globl ", eh_sym!("perry_eh_capture_context")),
        concat!(eh_sym!("perry_eh_capture_context"), ":"),
        "stp x19, x20, [x0, #0]",
        "stp x21, x22, [x0, #16]",
        "stp x23, x24, [x0, #32]",
        "stp x25, x26, [x0, #48]",
        "stp x27, x28, [x0, #64]",
        "stp x29, x30, [x0, #80]",
        "mov x9, sp",
        "str x9, [x0, #96]",
        "stp d8, d9, [x0, #104]",
        "stp d10, d11, [x0, #120]",
        "stp d12, d13, [x0, #136]",
        "stp d14, d15, [x0, #152]",
        "mov x0, x30",
        "ret",
        // ---- install ----
        // x0 = ctx, x1 = pad, x2 = exception object.
        // Load sp and pad into scratch registers BEFORE clobbering the
        // callee-saved file, then move sp last: once sp moves, the ctx
        // pointer must already be in a register we are not restoring.
        ".p2align 2",
        concat!(".globl ", eh_sym!("perry_eh_install_context")),
        concat!(eh_sym!("perry_eh_install_context"), ":"),
        "ldr x9, [x0, #96]", // target sp
        "mov x10, x1",       // target pad
        "mov x11, x2",       // exception object
        "ldp d8, d9,   [x0, #104]",
        "ldp d10, d11, [x0, #120]",
        "ldp d12, d13, [x0, #136]",
        "ldp d14, d15, [x0, #152]",
        "ldp x19, x20, [x0, #0]",
        "ldp x21, x22, [x0, #16]",
        "ldp x23, x24, [x0, #32]",
        "ldp x25, x26, [x0, #48]",
        "ldp x27, x28, [x0, #64]",
        "ldp x29, x30, [x0, #80]",
        "mov sp, x9",
        "mov x0, x11", // landingpad's {ptr, _}
        "mov x1, #0",  // landingpad's {_, i32 selector}
        "br x10",
    );

    // x86_64 SysV. Capture: rdi = out; on entry [rsp] is the return address
    // into the caller and the caller's rsp after the call is rsp + 8. The
    // callee-saved registers still hold the caller's values (this is a leaf
    // that touches none of them).
    // Install: rdi = ctx, rsi = pad, rdx = exception object. The landing pad
    // reads its {ptr, i32} pair from rax/rdx (eh.rs UNWIND_DATA_REG). rsp
    // moves last, after every load through rdi.
    #[cfg(target_arch = "x86_64")]
    core::arch::global_asm!(
        ".p2align 4",
        concat!(".globl ", eh_sym!("perry_eh_capture_context")),
        concat!(eh_sym!("perry_eh_capture_context"), ":"),
        "mov [rdi], rbx",
        "mov [rdi + 8], rbp",
        "mov [rdi + 16], r12",
        "mov [rdi + 24], r13",
        "mov [rdi + 32], r14",
        "mov [rdi + 40], r15",
        "lea rax, [rsp + 8]",
        "mov [rdi + 48], rax",
        "mov rax, [rsp]",
        "mov [rdi + 56], rax",
        "ret",
        ".p2align 4",
        concat!(".globl ", eh_sym!("perry_eh_install_context")),
        concat!(eh_sym!("perry_eh_install_context"), ":"),
        "mov rcx, rsi", // target pad
        "mov rax, rdx", // landingpad's {ptr, _}
        "mov rbx, [rdi]",
        "mov rbp, [rdi + 8]",
        "mov r12, [rdi + 16]",
        "mov r13, [rdi + 24]",
        "mov r14, [rdi + 32]",
        "mov r15, [rdi + 40]",
        "mov rsp, [rdi + 48]",
        "xor edx, edx", // landingpad's {_, i32 selector}
        "jmp rcx",
    );
}

/// Capture the register context of the CALLING function at this point: the
/// asm is a frameless leaf, so the walk starts in the caller's own frame
/// (pc = the capture call site's return address, sp = the caller's sp).
///
/// Always inlined: the walk reads the saved registers of every frame it
/// steps through, starting with the one that captured. That frame must
/// still be live while the walk runs, so the capture cannot sit in a helper
/// frame that has already returned (its slots would be reused by the walk).
#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
#[inline(always)]
pub(crate) fn capture_here() -> WalkRegs {
    let mut raw = capture::RawCtx { x: [0; N_TRACKED] };
    let ret_addr = unsafe { capture::perry_eh_capture_context(&mut raw) };
    WalkRegs {
        regs: raw.x,
        pc: ret_addr,
    }
}

// ---------------------------------------------------------------------------
// .eh_frame discovery (Mach-O; ELF arm lands with the Linux arm).
// ---------------------------------------------------------------------------

struct EhFrameImage {
    /// Runtime address of the `__eh_frame` section.
    eh_frame_addr: u64,
    bytes: &'static [u8],
    /// Runtime address of `__text` (BaseAddresses wants it for pc-rel).
    text_addr: u64,
    /// First address past `__text`; used to select the owning image for a PC.
    text_end: u64,
    /// Sorted (function_start, function_end, fde_offset) index, built once.
    fde_index: Vec<(u64, u64, gimli::EhFrameOffset)>,
    /// Image load address (mach header) — compact-unwind offsets are
    /// relative to it.
    // the stored function addresses already include it after parse_unwind_info; nothing reads the
    // field
    #[allow(dead_code)]
    image_base: u64,
    /// Sorted (function_addr, compact encoding) — one entry per function,
    /// flattened from `__unwind_info`'s second-level pages. On macOS this
    /// is the AUTHORITATIVE index: functions expressible compactly have NO
    /// .eh_frame FDE, and DWARF-mode entries carry their FDE's section
    /// offset in the low 24 bits.
    compact_index: Vec<(u64, u32)>,
    /// Sorted (function_addr, lsda_addr) from the LSDA index arrays.
    lsda_index: Vec<(u64, u64)>,
    /// Runtime addresses of the indirect personality slots in compact-unwind
    /// index order (encoding values use one-based indices).
    personality_slots: Vec<u64>,
    /// ELF: the image's `.eh_frame_hdr` (PT_GNU_EH_FRAME), whose sorted
    /// binary-search table is the FDE index — no walk over every FDE at
    /// startup (`fde_index` stays empty).
    hdr: Option<gimli::ParsedEhFrameHdr<gimli::EndianSlice<'static, NativeEndian>>>,
    /// Runtime address of `.eh_frame_hdr` (0 without one).
    hdr_addr: u64,
    /// The `.eh_frame_hdr` segment's bytes (empty without one), for the
    /// `Error.stack` capture's direct table search (`eh_walker_trace.rs`).
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    hdr_bytes: &'static [u8],
}

// arm64 compact-unwind encoding (mach-o/compact_unwind_encoding.h).
const CU_MODE_MASK: u32 = 0x0F00_0000;
const CU_MODE_FRAMELESS: u32 = 0x0200_0000;
const CU_MODE_DWARF: u32 = 0x0300_0000;
const CU_MODE_FRAME: u32 = 0x0400_0000;
const CU_PERSONALITY_MASK: u32 = 0x3000_0000;
const CU_PERSONALITY_SHIFT: u32 = 28;
const CU_DWARF_SECTION_OFFSET: u32 = 0x00FF_FFFF;
const CU_FRAMELESS_STACK_SIZE_MASK: u32 = 0x00FF_F000;
/// (mask bit, first tracked idx of the pair). d-pairs advance the save
/// cursor but are not tracked until the W2 install phase.
const CU_X_PAIRS: [(u32, usize); 5] = [(0x001, 0), (0x002, 2), (0x004, 4), (0x008, 6), (0x010, 8)];
const CU_D_PAIRS: [(u32, usize); 4] = [
    (0x100, D0),
    (0x200, D0 + 2),
    (0x400, D0 + 4),
    (0x800, D0 + 6),
];

/// Parse `__unwind_info` into flat sorted (function, encoding) + LSDA
/// indexes. Mirrors the layout libunwind's UnwindCursor reads.
#[cfg(any(test, target_os = "macos"))]
fn parse_unwind_info(ui: &[u8], image_base: u64) -> (Vec<(u64, u32)>, Vec<(u64, u64)>, Vec<u64>) {
    fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
        let end = offset.checked_add(2)?;
        Some(u16::from_le_bytes(bytes.get(offset..end)?.try_into().ok()?))
    }

    fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
        let end = offset.checked_add(4)?;
        Some(u32::from_le_bytes(bytes.get(offset..end)?.try_into().ok()?))
    }

    fn table_range(
        bytes_len: usize,
        offset: usize,
        count: usize,
        width: usize,
    ) -> Option<std::ops::Range<usize>> {
        let byte_len = count.checked_mul(width)?;
        let end = offset.checked_add(byte_len)?;
        (end <= bytes_len).then_some(offset..end)
    }

    // Every offset and count below comes from an untrusted Mach-O section.
    // Parse transactionally: any invalid range discards all three indexes
    // rather than publishing a valid-looking prefix from malformed metadata.
    (|| -> Option<(Vec<(u64, u32)>, Vec<(u64, u64)>, Vec<u64>)> {
        if ui.len() < 28 || read_u32(ui, 0)? != 1 {
            return None;
        }
        let common_off = read_u32(ui, 4)? as usize;
        let common_count = read_u32(ui, 8)? as usize;
        let personality_off = read_u32(ui, 12)? as usize;
        let personality_count = read_u32(ui, 16)? as usize;
        let index_off = read_u32(ui, 20)? as usize;
        let index_count = read_u32(ui, 24)? as usize;

        let common_range = table_range(ui.len(), common_off, common_count, 4)?;
        let mut common = Vec::with_capacity(common_count);
        for offset in common_range.step_by(4) {
            common.push(read_u32(ui, offset)?);
        }

        let personality_range = table_range(ui.len(), personality_off, personality_count, 4)?;
        let mut personalities = Vec::with_capacity(personality_count);
        // Each entry is an image-relative address of a GOT slot. The slot is
        // rebound by dyld and contains the callable personality address.
        for offset in personality_range.step_by(4) {
            personalities.push(image_base.checked_add(read_u32(ui, offset)? as u64)?);
        }

        table_range(ui.len(), index_off, index_count, 12)?;
        let mut funcs = Vec::new();
        let mut lsdas = Vec::new();
        for i in 0..index_count.saturating_sub(1) {
            let entry = index_off.checked_add(i.checked_mul(12)?)?;
            let next_entry = index_off.checked_add((i + 1).checked_mul(12)?)?;
            let page_off = read_u32(ui, entry.checked_add(4)?)? as usize;
            let lsda_start = read_u32(ui, entry.checked_add(8)?)? as usize;
            let lsda_end = read_u32(ui, next_entry.checked_add(8)?)? as usize;
            let lsda_len = lsda_end.checked_sub(lsda_start)?;
            if lsda_len % 8 != 0 {
                return None;
            }
            let lsda_range = table_range(ui.len(), lsda_start, lsda_len / 8, 8)?;
            for offset in lsda_range.step_by(8) {
                lsdas.push((
                    image_base.checked_add(read_u32(ui, offset)? as u64)?,
                    image_base.checked_add(read_u32(ui, offset.checked_add(4)?)? as u64)?,
                ));
            }

            if page_off == 0 {
                continue;
            }
            let kind = read_u32(ui, page_off)?;
            match kind {
                2 => {
                    table_range(ui.len(), page_off, 1, 8)?;
                    let entries_field = page_off.checked_add(4)?;
                    let count_field = page_off.checked_add(6)?;
                    let entries_offset =
                        page_off.checked_add(read_u16(ui, entries_field)? as usize)?;
                    let count = read_u16(ui, count_field)? as usize;
                    let entries = table_range(ui.len(), entries_offset, count, 8)?;
                    for offset in entries.step_by(8) {
                        funcs.push((
                            image_base.checked_add(read_u32(ui, offset)? as u64)?,
                            read_u32(ui, offset.checked_add(4)?)?,
                        ));
                    }
                }
                3 => {
                    table_range(ui.len(), page_off, 1, 12)?;
                    let fn_base = read_u32(ui, entry)? as u64;
                    let entries_field = page_off.checked_add(4)?;
                    let entry_count_field = page_off.checked_add(6)?;
                    let encodings_field = page_off.checked_add(8)?;
                    let encoding_count_field = page_off.checked_add(10)?;
                    let entries_offset =
                        page_off.checked_add(read_u16(ui, entries_field)? as usize)?;
                    let entry_count = read_u16(ui, entry_count_field)? as usize;
                    let encodings_offset =
                        page_off.checked_add(read_u16(ui, encodings_field)? as usize)?;
                    let encoding_count = read_u16(ui, encoding_count_field)? as usize;
                    let entries = table_range(ui.len(), entries_offset, entry_count, 4)?;
                    let encodings = table_range(ui.len(), encodings_offset, encoding_count, 4)?;
                    for offset in entries.step_by(4) {
                        let raw = read_u32(ui, offset)?;
                        let idx = (raw >> 24) as usize;
                        let enc = if idx < common.len() {
                            common[idx]
                        } else {
                            let local_idx = idx.checked_sub(common.len())?;
                            if local_idx >= encoding_count {
                                return None;
                            }
                            read_u32(ui, encodings.start.checked_add(local_idx.checked_mul(4)?)?)?
                        };
                        let function_offset = fn_base.checked_add((raw & 0x00FF_FFFF) as u64)?;
                        funcs.push((image_base.checked_add(function_offset)?, enc));
                    }
                }
                _ => return None,
            }
        }
        crate::cold_sort::sort_by_u64_key(&mut funcs, |entry| entry.0);
        crate::cold_sort::sort_by_u64_key(&mut lsdas, |entry| entry.0);
        Some((funcs, lsdas, personalities))
    })()
    .unwrap_or_default()
}

#[cfg(test)]
mod unwind_info_tests {
    use super::parse_unwind_info;

    fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn assert_empty(parsed: (Vec<(u64, u32)>, Vec<(u64, u64)>, Vec<u64>)) {
        assert!(parsed.0.is_empty());
        assert!(parsed.1.is_empty());
        assert!(parsed.2.is_empty());
    }

    fn regular_page() -> Vec<u8> {
        let mut bytes = vec![0; 68];
        put_u32(&mut bytes, 0, 1);
        put_u32(&mut bytes, 4, 28); // common encodings, empty
        put_u32(&mut bytes, 12, 28); // personalities, empty
        put_u32(&mut bytes, 20, 28); // two first-level entries
        put_u32(&mut bytes, 24, 2);
        put_u32(&mut bytes, 32, 52); // regular second-level page
        put_u32(&mut bytes, 36, 52); // empty LSDA range
        put_u32(&mut bytes, 48, 52);
        put_u32(&mut bytes, 52, 2); // regular page kind
        put_u16(&mut bytes, 56, 8); // entries start after header
        put_u16(&mut bytes, 58, 1);
        put_u32(&mut bytes, 60, 0x10);
        put_u32(&mut bytes, 64, 0x0400_0000);
        bytes
    }

    #[test]
    fn parses_a_valid_regular_page() {
        let parsed = parse_unwind_info(&regular_page(), 0x1000);
        assert_eq!(parsed.0, vec![(0x1010, 0x0400_0000)]);
        assert!(parsed.1.is_empty());
        assert!(parsed.2.is_empty());
    }

    #[test]
    fn rejects_overflowing_header_table_ranges() {
        let mut bytes = vec![0; 28];
        put_u32(&mut bytes, 0, 1);
        put_u32(&mut bytes, 4, u32::MAX);
        put_u32(&mut bytes, 8, u32::MAX);
        assert_empty(parse_unwind_info(&bytes, 0));
    }

    #[test]
    fn rejects_out_of_bounds_first_level_index() {
        let mut bytes = vec![0; 40];
        put_u32(&mut bytes, 0, 1);
        put_u32(&mut bytes, 4, 28);
        put_u32(&mut bytes, 12, 28);
        put_u32(&mut bytes, 20, 28);
        put_u32(&mut bytes, 24, 2);
        assert_empty(parse_unwind_info(&bytes, 0));
    }

    #[test]
    fn rejects_out_of_bounds_lsda_and_page_ranges_transactionally() {
        let mut bad_lsda = regular_page();
        put_u32(&mut bad_lsda, 36, 80);
        put_u32(&mut bad_lsda, 48, 88);
        assert_empty(parse_unwind_info(&bad_lsda, 0));

        let mut bad_page = regular_page();
        put_u16(&mut bad_page, 58, 2);
        assert_empty(parse_unwind_info(&bad_page, 0));
    }
}

/// Mach-O (arm64 macOS). The compact-unwind decoding below is arm64's
/// encoding, so Intel macOS reports no images (system unwinder).
#[cfg(target_os = "macos")]
fn find_eh_frame_images() -> Vec<EhFrameImage> {
    if cfg!(not(target_arch = "aarch64")) {
        return Vec::new();
    }
    use core::ffi::{c_char, c_ulong};
    unsafe extern "C" {
        fn _dyld_image_count() -> u32;
        fn _dyld_get_image_header(idx: u32) -> *const libc::c_void;
        fn getsectiondata(
            mhp: *const libc::c_void,
            segname: *const c_char,
            sectname: *const c_char,
            size: *mut c_ulong,
        ) -> *mut u8;
    }
    // Generated code, the runtime, and stdlib can be separate eagerly-loaded
    // images. Index every currently loaded image so a walk can cross those
    // boundaries and still select the CFI/LSDA belonging to each PC.
    let mut images = Vec::new();
    let n = unsafe { _dyld_image_count() };
    for i in 0..n {
        let hdr = unsafe { _dyld_get_image_header(i) };
        if hdr.is_null() {
            continue;
        }
        let mut size: core::ffi::c_ulong = 0;
        let eh =
            unsafe { getsectiondata(hdr, c"__TEXT".as_ptr(), c"__eh_frame".as_ptr(), &mut size) };
        if eh.is_null() || size == 0 {
            continue;
        }
        let mut tsize: core::ffi::c_ulong = 0;
        let text =
            unsafe { getsectiondata(hdr, c"__TEXT".as_ptr(), c"__text".as_ptr(), &mut tsize) };
        if text.is_null() || tsize == 0 {
            continue;
        }
        let mut usize_: core::ffi::c_ulong = 0;
        let ui = unsafe {
            getsectiondata(
                hdr,
                c"__TEXT".as_ptr(),
                c"__unwind_info".as_ptr(),
                &mut usize_,
            )
        };
        let bytes = unsafe { core::slice::from_raw_parts(eh as *const u8, size as usize) };
        let (compact_index, lsda_index, personality_slots) = if ui.is_null() || usize_ == 0 {
            (Vec::new(), Vec::new(), Vec::new())
        } else {
            let ui_bytes = unsafe { core::slice::from_raw_parts(ui as *const u8, usize_ as usize) };
            parse_unwind_info(ui_bytes, hdr as u64)
        };
        images.push(EhFrameImage {
            eh_frame_addr: eh as u64,
            bytes,
            text_addr: text as u64,
            text_end: (text as u64).saturating_add(tsize as u64),
            fde_index: Vec::new(),
            image_base: hdr as u64,
            compact_index,
            lsda_index,
            personality_slots,
            hdr: None,
            hdr_addr: 0,
            #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
            hdr_bytes: &[],
        });
    }
    images
}

/// ELF (Linux): every loaded object with a PT_GNU_EH_FRAME segment. The
/// `.eh_frame_hdr` names `.eh_frame`; its length is bounded by the end of
/// the PT_LOAD segment holding it (the section ends in a zero terminator,
/// and FDEs are only ever read at offsets the header table names).
#[cfg(target_os = "linux")]
fn find_eh_frame_images() -> Vec<EhFrameImage> {
    unsafe extern "C" fn each(
        info: *mut libc::dl_phdr_info,
        _size: libc::size_t,
        data: *mut libc::c_void,
    ) -> libc::c_int {
        let images = unsafe { &mut *(data as *mut Vec<EhFrameImage>) };
        let info = unsafe { &*info };
        if info.dlpi_phdr.is_null() || info.dlpi_phnum == 0 {
            return 0;
        }
        let base = info.dlpi_addr as u64;
        let phdrs =
            unsafe { core::slice::from_raw_parts(info.dlpi_phdr, info.dlpi_phnum as usize) };
        let mut hdr_seg = None;
        let mut text = (u64::MAX, 0u64);
        for ph in phdrs {
            let lo = base.wrapping_add(ph.p_vaddr as u64);
            let hi = lo.wrapping_add(ph.p_memsz as u64);
            if ph.p_type == libc::PT_GNU_EH_FRAME {
                hdr_seg = Some((lo, ph.p_memsz as u64));
            } else if ph.p_type == libc::PT_LOAD && ph.p_flags & libc::PF_X != 0 {
                text = (text.0.min(lo), text.1.max(hi));
            }
        }
        let Some((hdr_addr, hdr_len)) = hdr_seg else {
            return 0;
        };
        if text.0 >= text.1 || hdr_len == 0 {
            return 0;
        }
        let hdr_bytes: &'static [u8] =
            unsafe { core::slice::from_raw_parts(hdr_addr as *const u8, hdr_len as usize) };
        let hdr_bases = BaseAddresses::default().set_eh_frame_hdr(hdr_addr);
        let Ok(parsed) = gimli::EhFrameHdr::new(hdr_bytes, NativeEndian).parse(&hdr_bases, 8)
        else {
            return 0;
        };
        let gimli::Pointer::Direct(eh_frame_addr) = parsed.eh_frame_ptr() else {
            return 0;
        };
        if parsed.table().is_none() {
            return 0;
        }
        // The read-only PT_LOAD that holds .eh_frame bounds the slice.
        let Some(load_end) = phdrs.iter().find_map(|ph| {
            let lo = base.wrapping_add(ph.p_vaddr as u64);
            let hi = lo.wrapping_add(ph.p_memsz as u64);
            (ph.p_type == libc::PT_LOAD && eh_frame_addr >= lo && eh_frame_addr < hi).then_some(hi)
        }) else {
            return 0;
        };
        let bytes: &'static [u8] = unsafe {
            core::slice::from_raw_parts(
                eh_frame_addr as *const u8,
                (load_end - eh_frame_addr) as usize,
            )
        };
        images.push(EhFrameImage {
            eh_frame_addr,
            bytes,
            text_addr: text.0,
            text_end: text.1,
            fde_index: Vec::new(),
            image_base: base,
            compact_index: Vec::new(),
            lsda_index: Vec::new(),
            personality_slots: Vec::new(),
            hdr: Some(parsed),
            hdr_addr,
            #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
            hdr_bytes,
        });
        0
    }
    let mut images: Vec<EhFrameImage> = Vec::new();
    unsafe { libc::dl_iterate_phdr(Some(each), &mut images as *mut _ as *mut libc::c_void) };
    images
}

/// No supported image format: the walker reports unavailable and the system
/// unwinder carries every throw.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn find_eh_frame_images() -> Vec<EhFrameImage> {
    Vec::new()
}

// ---------------------------------------------------------------------------
// Row cache + stepping.
// ---------------------------------------------------------------------------

/// One decoded unwind row: everything needed to step a frame, cached per
/// call-site PC. `cfa = regs[cfa_reg] + cfa_off`; each (idx, off) pair
/// reloads tracked register `idx` from `cfa + off`; the caller's pc is the
/// restored lr; the caller's sp is the CFA.
#[derive(Clone, Debug)]
pub(crate) struct StepRow {
    cfa_reg: usize,
    cfa_off: i64,
    reloads: Vec<(usize, i64)>,
    /// `DW_CFA_GNU_args_size` at this pc: bytes of outgoing arguments the
    /// caller pushed for this call. A landing pad in this frame expects
    /// them popped, so the installed sp is the callee's CFA plus this (what
    /// libgcc's `uw_install_context` does). Always 0 on aarch64.
    args_size: u64,
}

/// Everything the walk needs at one call site (a return address minus 1),
/// decoded once and cached: how to step out of the frame, and whether the
/// frame is a Perry handler for this call site.
#[derive(Clone, Debug)]
pub(crate) struct Site {
    row: Option<StepRow>,
    handler: Handler,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Handler {
    /// Not a Perry frame, or no landing pad covers the call site.
    None,
    /// A Perry personality frame whose LSDA maps the call site to `pad`.
    /// `func_start` identifies the function (worker-base handoff check).
    Pad { pad: u64, func_start: u64 },
    /// A Perry frame whose LSDA could not be parsed: the walk declines, and
    /// the system unwinder reports it exactly as it does today.
    Undecodable,
}

/// Diff-mode decode diagnostics; always returns None.
fn diag_decline(pc: u64, why: &str) -> Option<StepRow> {
    if std::env::var("PERRY_EH_WALKER").as_deref() == Ok("diff") {
        eprintln!("perry: eh-walker diff: decode declined at {pc:#x}: {why}");
    }
    None
}

type DecodedFde = gimli::FrameDescriptionEntry<gimli::EndianSlice<'static, NativeEndian>>;

#[cfg(test)]
static SITE_FDE_READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

struct WalkerImage {
    image: EhFrameImage,
    eh_frame: EhFrame<gimli::EndianSlice<'static, NativeEndian>>,
    bases: BaseAddresses,
}

pub(crate) struct Walker {
    images: Vec<WalkerImage>,
    sites: std::collections::HashMap<u64, Site, crate::fast_hash::AHashState>,
    /// `image_generation()` when `images` was enumerated.
    generation: ImageGeneration,
    /// Text range of the image that holds this code. It is never unloaded
    /// while the walker can run (the walker would go with it), so a pc inside
    /// it needs no loader-generation check; `(0, 0)` when no image covers it.
    own_text: (u64, u64),
}

static WALKER: OnceLock<Option<Mutex<Walker>>> = OnceLock::new();

/// The loaded-object set's version. glibc bumps `dlpi_adds` on every
/// dlopen and `dlpi_subs` on every dlclose that unmaps an object, so two
/// equal readings mean no object came or went between them. Targets whose
/// loader keeps no such counters (macOS, non-glibc) report a constant: their
/// image set is fixed at the first walk.
type ImageGeneration = (u64, u64);

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn image_generation() -> ImageGeneration {
    unsafe extern "C" fn each(
        info: *mut libc::dl_phdr_info,
        _size: libc::size_t,
        data: *mut libc::c_void,
    ) -> libc::c_int {
        let info = unsafe { &*info };
        unsafe { *(data as *mut ImageGeneration) = (info.dlpi_adds as u64, info.dlpi_subs as u64) };
        // The counters are process-wide and identical in every callback.
        1
    }
    let mut generation: ImageGeneration = (0, 0);
    unsafe { libc::dl_iterate_phdr(Some(each), &mut generation as *mut _ as *mut libc::c_void) };
    generation
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn image_generation() -> ImageGeneration {
    (0, 0)
}

fn walker() -> Option<&'static Mutex<Walker>> {
    WALKER
        .get_or_init(|| Walker::build().map(Mutex::new))
        .as_ref()
}

/// Lock the walker with its image index current: if objects were loaded or
/// unloaded since the index was built, rebuild it (and drop every cached
/// site, which referred to the old images) before any frame is read. A
/// range of an unloaded object is never walked.
fn locked_walker() -> Option<WalkerLock> {
    let mut guard = walker()?.lock().ok()?;
    guard.refresh();
    Some(WalkerLock {
        guard,
        #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
        _funnel: crate::snap_census::funnel_enter(crate::snap_census::Funnel::Unwind),
    })
}

/// The walker held by this thread. In the instrumented cohort it also holds
/// the census `Unwind` funnel, so a native read the walker itself causes (an
/// allocation inside the walk reading the clock) is classed as the walker's
/// and never walks the stack again under the lock. Fields drop in order: the
/// lock is released before the funnel closes.
struct WalkerLock {
    guard: std::sync::MutexGuard<'static, Walker>,
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    _funnel: crate::snap_census::FunnelScope,
}

impl std::ops::Deref for WalkerLock {
    type Target = Walker;
    fn deref(&self) -> &Walker {
        &self.guard
    }
}

impl std::ops::DerefMut for WalkerLock {
    fn deref_mut(&mut self) -> &mut Walker {
        &mut self.guard
    }
}

/// Run `f` while this thread holds the walker (census unit tests).
#[cfg(all(
    test,
    perry_gc_instruments,
    target_os = "linux",
    target_arch = "x86_64"
))]
pub(crate) fn with_walker_locked<R>(f: impl FnOnce() -> R) -> R {
    let _held = locked_walker().expect("walker");
    f()
}

/// Lock the walker for a frame walk. The walk reads frames only through
/// [`Walker::site`], which checks the loader generation before it reads a
/// call site outside the walker's own image; frames inside it (compiled code
/// and the runtime, in a Perry executable) cannot belong to an unloaded
/// object, so a throw through them reads no loader state.
///
/// In the instrumented cohort the walk holds the census `Unwind` funnel as
/// [`locked_walker`] does: a throw decodes call-frame rows under this lock,
/// an allocation there can read the clock, and that census row must not walk
/// the stack again under the same lock (SNAPK7: the Supabase census run
/// waited on it forever, js_throw -> find_handler -> decode_fde_row ->
/// mimalloc arena free -> clock_gettime -> capture -> lock).
#[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
fn locked_walker_for_walk() -> Option<std::sync::MutexGuard<'static, Walker>> {
    walker()?.lock().ok()
}

#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
fn locked_walker_for_walk() -> Option<WalkerLock> {
    let guard = walker()?.lock().ok()?;
    Some(WalkerLock {
        guard,
        _funnel: crate::snap_census::funnel_enter(crate::snap_census::Funnel::Unwind),
    })
}

impl Walker {
    fn build() -> Option<Walker> {
        // Read before enumerating: an object that arrives mid-build leaves
        // the stored generation behind the loader's, so the next walk
        // rebuilds again.
        let generation = image_generation();
        let mut images = Vec::new();
        for mut image in find_eh_frame_images() {
            let eh_frame = EhFrame::new(image.bytes, NativeEndian);
            let bases = BaseAddresses::default()
                .set_eh_frame(image.eh_frame_addr)
                .set_text(image.text_addr);
            // Index every FDE once: (start, end, offset), sorted by start.
            // ELF images index through .eh_frame_hdr, whose table
            // entries are relative to the header itself.
            if image.hdr.is_some() {
                let bases = bases.set_eh_frame_hdr(image.hdr_addr);
                images.push(WalkerImage {
                    image,
                    eh_frame,
                    bases,
                });
                continue;
            }
            let mut entries = eh_frame.entries(&bases);
            let mut index = Vec::new();
            while let Ok(Some(entry)) = entries.next() {
                if let gimli::CieOrFde::Fde(partial) = entry {
                    if let Ok(fde) = partial.parse(EhFrame::cie_from_offset) {
                        index.push((
                            fde.initial_address(),
                            fde.initial_address() + fde.len(),
                            fde.offset().into(),
                        ));
                    }
                }
            }
            crate::cold_sort::sort_by_u64_key(&mut index, |e| e.0);
            image.fde_index = index;
            images.push(WalkerImage {
                image,
                eh_frame,
                bases,
            });
        }
        if images.is_empty() {
            return None;
        }
        let own = Walker::build as *const () as usize as u64;
        let own_text = images
            .iter()
            .find(|i| own >= i.image.text_addr && own < i.image.text_end)
            .map_or((0, 0), |i| (i.image.text_addr, i.image.text_end));
        Some(Walker {
            own_text,
            images,
            sites: std::collections::HashMap::default(),
            generation,
        })
    }

    /// Rebuild the image index when the loaded-object set changed.
    fn refresh(&mut self) {
        if image_generation() == self.generation {
            return;
        }
        match Walker::build() {
            Some(fresh) => *self = fresh,
            None => {
                self.images.clear();
                self.sites.clear();
                self.own_text = (0, 0);
                self.generation = image_generation();
            }
        }
    }
}

impl Walker {
    fn image_for(&self, pc: u64) -> Option<&WalkerImage> {
        self.images
            .iter()
            .find(|image| pc >= image.image.text_addr && pc < image.image.text_end)
    }

    /// Decode (or fetch cached) everything known about call site `site`.
    /// A site outside the walker's own image may belong to an object loaded
    /// or unloaded since the index was built: the index is made current
    /// first, so neither a stale site nor an unloaded range is read.
    fn site(&mut self, site: u64) -> &Site {
        if !(site >= self.own_text.0 && site < self.own_text.1) {
            self.refresh();
        }
        let images = &self.images;
        self.sites.entry(site).or_insert_with(|| {
            match images
                .iter()
                .find(|image| site >= image.image.text_addr && site < image.image.text_end)
            {
                Some(image) => image.decode_site(site),
                None => Site {
                    row: diag_decline(site, "no image covers pc"),
                    handler: Handler::None,
                },
            }
        })
    }
}

impl WalkerImage {
    fn header_fde(&self, pc: u64) -> Result<DecodedFde, &'static str> {
        #[cfg(test)]
        SITE_FDE_READS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let table = self
            .image
            .hdr
            .as_ref()
            .and_then(|hdr| hdr.table())
            .ok_or("no .eh_frame_hdr table")?;
        table
            .fde_for_address(&self.eh_frame, &self.bases, pc, EhFrame::cie_from_offset)
            .map_err(|_| "no FDE covers pc")
    }

    fn decode_site(&self, pc: u64) -> Site {
        // Row and handler describe the same call site. Keep their common
        // FDE local; only the existing decoded Site survives this call.
        if self.image.compact_index.is_empty() && self.image.hdr.is_some() {
            return match self.header_fde(pc) {
                Ok(fde) => Site {
                    row: self.decode_fde_row(pc, &fde),
                    handler: Self::handler_for_lsda(pc, Self::fde_lsda(&fde)),
                },
                Err(why) => Site {
                    row: diag_decline(pc, why),
                    handler: Handler::None,
                },
            };
        }
        Site {
            row: self.decode_row(pc),
            handler: self.handler_for(pc),
        }
    }

    fn decode_row(&self, pc: u64) -> Option<StepRow> {
        // Compact unwind is authoritative on macOS: FRAME/FRAMELESS
        // functions have no .eh_frame FDE at all, and DWARF-mode entries
        // carry their FDE's section offset.
        if !self.image.compact_index.is_empty() {
            let ci = &self.image.compact_index;
            let pos = ci.partition_point(|e| e.0 <= pc);
            if pos == 0 {
                return diag_decline(pc, "below compact index");
            }
            let (_fstart, enc) = ci[pos - 1];
            return match enc & CU_MODE_MASK {
                CU_MODE_FRAME => {
                    // stp fp, lr, [sp, #-16]!; mov fp, sp — CFA = fp+16;
                    // saved fp at [fp] (cfa-16), lr at [fp+8] (cfa-8); csr
                    // singles descend from fp-8 (cfa-24) in mask-bit order
                    // (libunwind CompactUnwinder stepWithCompactEncodingFrame).
                    let mut reloads = vec![(FP, -16i64), (LR, -8i64)];
                    let mut loc: i64 = -24;
                    for (bit, idx0) in CU_X_PAIRS {
                        if enc & bit != 0 {
                            reloads.push((idx0, loc));
                            reloads.push((idx0 + 1, loc - 8));
                            loc -= 16;
                        }
                    }
                    for (bit, idx0) in CU_D_PAIRS {
                        if enc & bit != 0 {
                            reloads.push((idx0, loc));
                            reloads.push((idx0 + 1, loc - 8));
                            loc -= 16;
                        }
                    }
                    Some(StepRow {
                        cfa_reg: FP,
                        cfa_off: 16,
                        reloads,
                        args_size: 0,
                    })
                }
                CU_MODE_FRAMELESS => {
                    // CFA = sp + stacksize; csrs at the top of the frame,
                    // descending; lr is live in the register (a frameless
                    // function that calls must save lr and would not be
                    // encoded frameless).
                    let stack = (((enc & CU_FRAMELESS_STACK_SIZE_MASK) >> 12) as i64) * 16;
                    let mut reloads = Vec::new();
                    let mut loc: i64 = -8;
                    for (bit, idx0) in CU_X_PAIRS {
                        if enc & bit != 0 {
                            reloads.push((idx0, loc));
                            reloads.push((idx0 + 1, loc - 8));
                            loc -= 16;
                        }
                    }
                    for (bit, idx0) in CU_D_PAIRS {
                        if enc & bit != 0 {
                            reloads.push((idx0, loc));
                            reloads.push((idx0 + 1, loc - 8));
                            loc -= 16;
                        }
                    }
                    Some(StepRow {
                        cfa_reg: SP,
                        cfa_off: stack,
                        reloads,
                        args_size: 0,
                    })
                }
                CU_MODE_DWARF => {
                    let off = gimli::EhFrameOffset::from((enc & CU_DWARF_SECTION_OFFSET) as usize);
                    self.decode_dwarf_row(pc, off)
                }
                _ => diag_decline(pc, "compact mode 0 (no unwind info)"),
            };
        }
        if self.image.hdr.is_some() {
            return match self.header_fde(pc) {
                Ok(fde) => self.decode_fde_row(pc, &fde),
                Err(why) => diag_decline(pc, why),
            };
        }
        // No __unwind_info and no .eh_frame_hdr: linear FDE index.
        let idx = &self.image.fde_index;
        let pos = idx.partition_point(|e| e.0 <= pc);
        if pos == 0 {
            return diag_decline(pc, "below index");
        }
        let (start, end, offset) = idx[pos - 1];
        if pc < start || pc >= end {
            return diag_decline(pc, "no FDE covers pc");
        }
        self.decode_dwarf_row(pc, offset)
    }

    fn decode_dwarf_row(&self, pc: u64, offset: gimli::EhFrameOffset) -> Option<StepRow> {
        let Ok(fde) = self
            .eh_frame
            .fde_from_offset(&self.bases, offset, EhFrame::cie_from_offset)
        else {
            return diag_decline(pc, "FDE parse failed");
        };
        self.decode_fde_row(pc, &fde)
    }

    fn decode_fde_row(
        &self,
        pc: u64,
        fde: &gimli::FrameDescriptionEntry<gimli::EndianSlice<'static, NativeEndian>>,
    ) -> Option<StepRow> {
        let mut ctx = UnwindContext::new();
        let Ok(row) = fde.unwind_info_for_address(&self.eh_frame, &self.bases, &mut ctx, pc) else {
            return diag_decline(pc, "no unwind row for pc");
        };
        let (cfa_reg, cfa_off) = match row.cfa() {
            CfaRule::RegisterAndOffset { register, offset } => {
                let Some(r) = dwarf_to_idx(register.0) else {
                    return diag_decline(pc, "CFA register untracked");
                };
                (r, *offset)
            }
            CfaRule::Expression(_) => return diag_decline(pc, "CFA is a DWARF expression"),
        };
        let mut reloads = Vec::new();
        for &(reg, ref rule) in row.registers() {
            let Some(idx) = dwarf_to_idx(reg.0) else {
                continue;
            };
            match rule {
                RegisterRule::Offset(off) => reloads.push((idx, *off)),
                RegisterRule::SameValue | RegisterRule::Undefined => {}
                _ => return diag_decline(pc, "unsupported register rule"),
            }
        }
        Some(StepRow {
            cfa_reg,
            cfa_off,
            reloads,
            args_size: row.saved_args_size(),
        })
    }
}

impl Walker {
    /// Step one frame: given the register state AT `regs.pc`, produce the
    /// caller's state. None = undecodable (caller falls back).
    #[cfg(test)]
    pub(crate) fn step(&mut self, regs: &WalkRegs, stack_low: u64) -> Option<WalkRegs> {
        // The stored pc is a return address: the relevant row is the one
        // covering the call instruction.
        let row = self.site(regs.pc.wrapping_sub(1)).row.as_ref()?;
        step_with(row, regs, stack_low)
    }
}

/// The CFA of the frame `regs` describes, under `row` (its row at the call
/// site).
fn frame_cfa(row: &StepRow, regs: &WalkRegs) -> Option<u64> {
    let base = regs.regs[row.cfa_reg];
    Some((base as i64).checked_add(row.cfa_off)? as u64)
}

fn step_with(row: &StepRow, regs: &WalkRegs, stack_low: u64) -> Option<WalkRegs> {
    let cfa = frame_cfa(row, regs)?;

    // FAIL-SAFE, NOT FAIL-DANGEROUS. A misdecoded row yields a bogus
    // CFA, and every reload below is a raw dereference — an unchecked
    // walk turns a decoding gap into a wild read (observed: this walker
    // segfaulted stepping libtest's frames, whose shapes the compiled-
    // program path never produces). Declining costs the speedup for one
    // throw; the system unwinder then carries it with identical
    // semantics. So: the CFA must move monotonically UP a plausible
    // stack, and every slot we read must lie inside the region between
    // the walk's starting SP and that ceiling.
    if cfa <= regs.regs[SP] || cfa <= stack_low {
        return None;
    }
    let ceiling = stack_low.checked_add(MAX_STACK_SPAN)?;
    if cfa > ceiling {
        return None;
    }

    let mut next = *regs;
    if RA_IS_COLUMN {
        next.regs[LR] = 0;
    }
    for &(idx, off) in &row.reloads {
        let addr = (cfa as i64).checked_add(off)? as u64;
        if addr < stack_low || addr >= ceiling || addr % 8 != 0 {
            return None;
        }
        next.regs[idx] = unsafe { core::ptr::read(addr as *const u64) };
    }
    next.regs[SP] = cfa;
    next.pc = next.regs[LR];
    Some(next)
}

/// Walk from the current call site upward, collecting up to `max` frame
/// PCs (return addresses). Returns None if the walker is unavailable on
/// this platform/build.
#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
#[inline(never)]
#[cfg(test)]
pub(crate) fn walk_pcs_from_here(max: usize) -> Option<Vec<u64>> {
    let mut regs = capture_here();
    let mut guard = locked_walker_for_walk()?;
    let stack_low = regs.regs[SP];
    let mut pcs = Vec::with_capacity(max.min(64));
    while pcs.len() < max {
        pcs.push(regs.pc);
        match guard.step(&regs, stack_low) {
            Some(next) => {
                // Terminate on a non-progressing or clearly-bottom frame.
                if next.pc == 0 || next.regs[SP] <= regs.regs[SP] && next.pc == regs.pc {
                    break;
                }
                regs = next;
            }
            None => break,
        }
    }
    Some(pcs)
}

/// Start of the function containing `pc`, from the `.eh_frame_hdr` FDE that
/// covers it: an exact extent, which the `Error.stack` name registry (starts
/// only) does not have. `None` when no ELF table covers `pc` (Mach-O compact
/// unwind may coalesce neighbouring functions, so it is not asked), and the
/// caller keeps its own bound. Cold: called only when a `.stack` is rendered.
pub(crate) fn function_start_for(pc: u64) -> Option<u64> {
    let walker = locked_walker()?;
    let image = walker.image_for(pc)?;
    image_function_start(image, pc)
}

fn image_function_start(image: &WalkerImage, pc: u64) -> Option<u64> {
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    if let Some(start) = trace::direct_function_start(&image.image, pc) {
        return start;
    }
    gimli_function_start(image, pc)
}

#[cfg(test)]
static FUNCTION_START_GIMLI_FALLBACKS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

fn gimli_function_start(image: &WalkerImage, pc: u64) -> Option<u64> {
    #[cfg(test)]
    FUNCTION_START_GIMLI_FALLBACKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let hdr = image.image.hdr.as_ref()?;
    let table = hdr.table()?;
    let fde = table
        .fde_for_address(&image.eh_frame, &image.bases, pc, EhFrame::cie_from_offset)
        .ok()?;
    Some(fde.initial_address())
}

// Error.stack capture through the unwind tables on the one target whose
// runtime keeps no frame-pointer chain (see the module docs).
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[path = "eh_walker_trace.rs"]
mod trace;
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
pub(crate) use trace::{capture_js_return_addresses, capture_return_addresses};
#[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
pub(crate) use trace::{
    cfi_function_extent, executable_main, gc_cfi_object, gc_cfi_step, module_name, GcCfiObject,
    GcCfiScratch, GcCfiStep,
};
/// Indices of the stack and frame pointer in [`WalkRegs::regs`].
#[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
pub(crate) const SP_INDEX: usize = SP;
#[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
pub(crate) const FP_INDEX: usize = FP;

#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
pub(crate) fn walk_pcs_from_here(_max: usize) -> Option<Vec<u64>> {
    None
}

// ---------------------------------------------------------------------------
// W1: landing prediction, verified against the system unwinder per throw.
// ---------------------------------------------------------------------------

/// `PERRY_EH_WALKER=diff` — before every raise, run the owned walk to
/// predict (landing-pad pc, handler CFA) and stash it; the personality's
/// install branch calls [`verify_prediction`] with the system unwinder's
/// answer and aborts on mismatch. Zero work when unset (one lazy bool).
fn diff_mode() -> bool {
    static MODE: OnceLock<bool> = OnceLock::new();
    *crate::once_init::get_or_init(&MODE, || {
        let mode = std::env::var("PERRY_EH_WALKER");
        let on = matches!(mode.as_deref(), Ok("diff"));
        if on || matches!(mode.as_deref(), Ok("stats")) {
            // Report the tally at exit, so a run that verified nothing —
            // or that silently stopped taking the fast path — says so out
            // loud instead of looking clean.
            extern "C" fn at_exit() {
                report_diff_stats();
                report_stats();
            }
            unsafe { libc::atexit(at_exit) };
        }
        on
    })
}

/// (predicted pad pc, predicted CFA at the handler frame). Cleared on
/// verification so a stale prediction can never carry to a later throw.
///
/// A native `#[thread_local]`, not `thread_local!`: `perry_eh_personality`
/// reads it, and the personality is a Leaf. std's `LocalKey::with` reads the
/// value through the key's accessor *pointer*, which stays an indirect call
/// wherever rustc leaves the `with` instantiation out of line (prod's codegen
/// units do), and the GC call-effects analyzer must treat that as reaching JS.
/// A const, drop-free value needs no accessor: one thread-pointer-relative
/// load, valid from the thread's first instruction.
#[thread_local]
static PREDICTION: core::cell::Cell<Option<(u64, u64)>> = core::cell::Cell::new(None);

impl WalkerImage {
    /// The Perry handler verdict for call site `site` (a return address
    /// minus 1): the landing pad the frame's LSDA maps it to, if the frame
    /// carries Perry's personality.
    fn handler_for(&self, site: u64) -> Handler {
        Self::handler_for_lsda(site, self.lsda_for(site))
    }

    fn handler_for_lsda(site: u64, lsda: Option<(u64, u64)>) -> Handler {
        let Some((lsda, func_start)) = lsda else {
            return Handler::None;
        };
        match unsafe {
            crate::eh_lsda::find_landing_pad_in_lsda(
                lsda as *const u8,
                site as usize,
                func_start as usize,
            )
        } {
            Ok(Some(pad)) => Handler::Pad {
                pad: pad as u64,
                func_start,
            },
            Ok(None) => Handler::None,
            Err(()) => Handler::Undecodable,
        }
    }

    fn is_perry_personality(&self, encoding: u32) -> bool {
        let index = ((encoding & CU_PERSONALITY_MASK) >> CU_PERSONALITY_SHIFT) as usize;
        let Some(&slot) = index
            .checked_sub(1)
            .and_then(|index| self.image.personality_slots.get(index))
        else {
            return false;
        };
        let resolved = unsafe { core::ptr::read(slot as *const usize) };
        resolved == crate::eh::perry_eh_personality as *const () as usize
    }

    fn lsda_for(&self, pc: u64) -> Option<(u64, u64)> {
        // On macOS the compact-unwind LSDA index is authoritative: it
        // covers FRAME/FRAMELESS `try` functions, which have no FDE at all
        // (89% of our functions are DWARF-mode, but the try-containing
        // ones are exactly the frame-shaped minority).
        if !self.image.compact_index.is_empty() {
            let ci = &self.image.compact_index;
            let pos = ci.partition_point(|e| e.0 <= pc);
            if pos == 0 {
                return None;
            }
            let (fstart, encoding) = ci[pos - 1];
            // A DWARF-mode entry may leave its personality index and LSDA
            // flag zero: Apple ld copies them into the compact word, ld64.lld
            // keeps them only in the FDE (CIE personality, FDE LSDA). Both
            // are valid, so read them from the FDE the entry points at.
            if encoding & CU_MODE_MASK == CU_MODE_DWARF && encoding & CU_PERSONALITY_MASK == 0 {
                let off = gimli::EhFrameOffset::from((encoding & CU_DWARF_SECTION_OFFSET) as usize);
                let fde = self
                    .eh_frame
                    .fde_from_offset(&self.bases, off, EhFrame::cie_from_offset)
                    .ok()?;
                return Self::fde_lsda(&fde);
            }
            // Other languages also use non-zero LSDA actions for termination
            // shims and catches. Only Perry's personality describes a JS
            // handler that the single-phase transport may enter directly.
            if !self.is_perry_personality(encoding) {
                return None;
            }
            let li = &self.image.lsda_index;
            let lpos = li.partition_point(|e| e.0 <= fstart);
            if lpos == 0 {
                return None;
            }
            let (lfunc, lsda) = li[lpos - 1];
            // The LSDA array is per-function and sparse: an entry only
            // belongs to this frame if it names this exact function.
            if lfunc != fstart {
                return None;
            }
            return Some((lsda, fstart));
        }
        let fde = match self.image.hdr.as_ref() {
            Some(_) => self.header_fde(pc).ok()?,
            None => {
                let idx = &self.image.fde_index;
                let pos = idx.partition_point(|e| e.0 <= pc);
                if pos == 0 {
                    return None;
                }
                let (start, end, offset) = idx[pos - 1];
                if pc < start || pc >= end {
                    return None;
                }
                self.eh_frame
                    .fde_from_offset(&self.bases, offset, EhFrame::cie_from_offset)
                    .ok()?
            }
        };
        Self::fde_lsda(&fde)
    }

    fn fde_lsda(fde: &DecodedFde) -> Option<(u64, u64)> {
        let start = fde.initial_address();
        let personality = match fde.personality()? {
            gimli::Pointer::Direct(address) => address as usize,
            gimli::Pointer::Indirect(slot) => unsafe { core::ptr::read(slot as *const usize) },
        };
        if personality != crate::eh::perry_eh_personality as *const () as usize {
            return None;
        }
        match fde.lsda() {
            Some(gimli::Pointer::Direct(addr)) => Some((addr, start)),
            _ => None,
        }
    }
}

/// The handler a walk found: its landing pad and the register context to
/// enter it with (sp already adjusted for the call site's args_size).
struct Landing {
    pad: u64,
    regs: WalkRegs,
    /// The handler frame's sp at the call site (its callee's CFA), before
    /// the args_size adjustment: what the personality's `_Unwind_GetCFA`
    /// reports for the frame under both libgcc and Apple's libunwind (diff
    /// mode compares it).
    call_sp: u64,
}

/// Walk from `start` and find the throw's landing: the first Perry frame
/// whose LSDA maps its call site to a landing pad — the frame the
/// personality would pick in the system unwinder's search phase, including
/// its worker-base handoff rule.
///
/// The caller passes the starting context so the walk begins at ITS frame
/// (`capture_here()` is inlined into the caller), which stays live while
/// the walk reads its saved registers. The walker mutex is released before
/// returning, which matters for the install path: jumping away while
/// holding it would strand the guard and deadlock every later throw.
#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
fn find_handler(start: WalkRegs) -> Option<Landing> {
    let mut guard = locked_walker_for_walk()?;
    let handoff = crate::exception::worker_base_handoff_pending();
    let stack_low = start.regs[SP];
    let mut regs = start;
    for _ in 0..4096 {
        // The stored pc is a return address; the call site is pc-1.
        let site = guard.site(regs.pc.wrapping_sub(1));
        match site.handler {
            Handler::Pad { pad, func_start }
                if !handoff || func_start as usize == crate::exception::worker_base_shim_addr() =>
            {
                // The pad's frame state: its callee-saved registers as the
                // steps restored them, sp = the callee's CFA plus the call's
                // pushed-argument bytes.
                let row = site.row.as_ref()?;
                let call_sp = regs.regs[SP];
                let mut regs = regs;
                regs.regs[SP] = call_sp.checked_add(row.args_size)?;
                return Some(Landing { pad, regs, call_sp });
            }
            Handler::Undecodable => return None,
            _ => {}
        }
        let next = site
            .row
            .as_ref()
            .and_then(|row| step_with(row, &regs, stack_low));
        match next {
            Some(next) => regs = next,
            None => {
                if diff_mode() {
                    // Name the frame the decoder declined.
                    let mut info: libc::Dl_info = unsafe { core::mem::zeroed() };
                    let name = if unsafe { libc::dladdr(regs.pc as *const _, &mut info) } != 0
                        && !info.dli_sname.is_null()
                    {
                        unsafe { core::ffi::CStr::from_ptr(info.dli_sname) }
                            .to_string_lossy()
                            .into_owned()
                    } else {
                        "<unknown>".to_string()
                    };
                    eprintln!(
                        "perry: eh-walker: step declined at pc={:#x} ({name})",
                        regs.pc
                    );
                }
                return None;
            }
        }
        if regs.pc == 0 {
            return None;
        }
    }
    None
}

/// Diff-mode prediction: (pad, frame identity) for the throw about to be
/// raised. The identity is what the personality's `_Unwind_GetCFA` returns
/// for the handler frame (see [`Landing::call_sp`]).
#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
#[inline(never)]
fn predict_landing() -> Option<(u64, u64)> {
    let start = capture_here();
    let landing = find_handler(start)?;
    Some((landing.pad, landing.call_sp))
}

#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
fn predict_landing() -> Option<(u64, u64)> {
    None
}

per_test_global! {
    /// Throws carried by the owned walker, and throws that fell back to the
    /// system unwinder. Reported by [`report_stats`]: a fallback rate that
    /// creeps toward 100% would otherwise be invisible — the program stays
    /// correct and merely loses the speedup, which is exactly the kind of
    /// silent regression that makes an optimization look permanent while it
    /// has actually stopped happening.
    pub(crate) static FAST_TRANSPORTS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
}
per_test_global! {
    pub(crate) static FALLBACKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
}

/// `PERRY_EH_WALKER=off` reverts to the system unwinder for every throw
/// (bisection escape hatch). Any other value — including unset — uses the
/// owned transport where it can, falling back per-throw where it cannot.
fn fast_transport_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *crate::once_init::get_or_init(&ON, || {
        !matches!(
            std::env::var("PERRY_EH_WALKER").as_deref(),
            Ok("off") | Ok("0") | Ok("system")
        )
    })
}

/// Attempt the owned single-phase transport for the throw in progress.
///
/// On success this NEVER RETURNS: it restores the handler frame's
/// callee-saved registers and stack pointer and branches to its landing
/// pad — the same state transition `_URC_INSTALL_CONTEXT` performs, minus
/// the search phase, minus re-decoding every frame, and minus the cleanup
/// phase's visits to the frames in between (whose cleanups, under the
/// panic=unwind test harness, are Rust's abort-on-unwind guards).
///
/// Returns (normally) when the walk could not carry the throw, in which
/// case the caller raises through the system unwinder. Correctness is
/// identical on both paths; only speed differs.
#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
#[inline(never)]
pub(crate) fn try_fast_transport(exception_object: u64) {
    use std::sync::atomic::Ordering::Relaxed;
    crate::gc::allocation_pacing::forbid_throw_in_collection();
    // Diff mode is a VERIFICATION mode: the system unwinder must perform
    // the transfer so the personality can compare its answer with our
    // prediction. Installing here would bypass the very check being run.
    if diff_mode() || !fast_transport_enabled() {
        FALLBACKS.fetch_add(1, Relaxed);
        return;
    }
    let start = capture_here();
    // The walker mutex is released inside `find_handler`, before we jump.
    let Some(landing) = find_handler(start) else {
        FALLBACKS.fetch_add(1, Relaxed);
        return;
    };
    FAST_TRANSPORTS.fetch_add(1, Relaxed);
    let ctx = capture::RawCtx {
        x: landing.regs.regs,
    };
    unsafe { capture::perry_eh_install_context(&ctx, landing.pad, exception_object) }
}

#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
pub(crate) fn try_fast_transport(_exception_object: u64) {
    FALLBACKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// Transport tally, printed when `PERRY_EH_WALKER=diff|stats`.
pub(crate) fn report_stats() {
    use std::sync::atomic::Ordering::Relaxed;
    eprintln!(
        "perry: eh-walker: fast={} fallback={}",
        FAST_TRANSPORTS.load(Relaxed),
        FALLBACKS.load(Relaxed)
    );
}

/// Throws whose prediction was checked against the system unwinder, and
/// throws where the walk declined. Reported by [`report_diff_stats`] so a
/// silent run can never be mistaken for a verified one — the same
/// "assert the subject was live" rule the GC gates learned the hard way
/// (#7024/#7025).
pub(crate) static DIFF_VERIFIED: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
pub(crate) static DIFF_DECLINED: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// Called by `js_throw` immediately before the raise (diff mode only).
pub(crate) fn predict_before_raise() {
    if !diff_mode() {
        return;
    }
    let p = predict_landing();
    if p.is_none() {
        DIFF_DECLINED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        eprintln!("perry: eh-walker diff: NO PREDICTION for this throw (walk failed)");
    }
    PREDICTION.set(p);
}

/// Print the diff-mode tally at process exit. A run that reports
/// `verified=0` proves nothing, however green it looks.
pub(crate) fn report_diff_stats() {
    if !diff_mode() {
        return;
    }
    use std::sync::atomic::Ordering::Relaxed;
    eprintln!(
        "perry: eh-walker diff: verified={} declined={}",
        DIFF_VERIFIED.load(Relaxed),
        DIFF_DECLINED.load(Relaxed)
    );
}

/// Called by the personality's install branch with the system unwinder's
/// answer. Mismatch = walker bug — abort with both answers in hand.
pub(crate) fn verify_prediction(actual_pad: u64, actual_cfa: u64) {
    if !diff_mode() {
        return;
    }
    let Some((pad, cfa)) = PREDICTION.take() else {
        return; // walk declined (already reported); system carries the throw
    };
    if pad != actual_pad || cfa != actual_cfa {
        eprintln!(
            "perry: FATAL: eh-walker misprediction:\n  pad: ours {pad:#x} vs system {actual_pad:#x}\n  cfa: ours {cfa:#x} vs system {actual_cfa:#x}"
        );
        std::process::abort();
    }
    DIFF_VERIFIED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(all(
    test,
    any(
        all(target_arch = "aarch64", target_os = "macos"),
        all(
            target_os = "linux",
            any(target_arch = "x86_64", target_arch = "aarch64")
        )
    )
))]
mod tests {
    use super::*;

    /// Collect frame PCs via the SYSTEM unwinder (_Unwind_Backtrace) —
    /// the oracle the owned walk must match.
    fn system_pcs(max: usize) -> Vec<u64> {
        use crate::eh::UnwindContext;
        use core::ffi::{c_int, c_void};
        unsafe extern "C" {
            fn _Unwind_Backtrace(
                trace: unsafe extern "C" fn(*mut UnwindContext, *mut c_void) -> c_int,
                arg: *mut c_void,
            ) -> c_int;
            fn _Unwind_GetIP(ctx: *mut UnwindContext) -> usize;
        }
        unsafe extern "C" fn cb(ctx: *mut UnwindContext, arg: *mut c_void) -> c_int {
            let v = unsafe { &mut *(arg as *mut Vec<u64>) };
            unsafe { v.push(_Unwind_GetIP(ctx) as u64) };
            0
        }
        let mut v: Vec<u64> = Vec::with_capacity(max);
        unsafe {
            _Unwind_Backtrace(cb, &mut v as *mut Vec<u64> as *mut c_void);
        }
        v
    }

    /// W0 differential: the owned walk must reproduce the system
    /// unwinder's frame chain over the frames both can see.
    ///
    /// The two captures happen at slightly different depths (each helper
    /// adds its own frame), so compare from the first COMMON pc onward.
    #[test]
    #[inline(never)]
    fn owned_walk_matches_system_backtrace() {
        let Some(ours) = walk_pcs_from_here(64) else {
            panic!("walker unavailable on the primary dev platform");
        };
        let sys = system_pcs(80);
        assert!(
            ours.len() >= 4,
            "owned walk saw only {} frames: {:x?}",
            ours.len(),
            ours
        );
        // The two captures sit at different call sites inside this test
        // fn, so the chains only share frames from the test's CALLER
        // upward. Anchor on the first pc present in both, then require a
        // 1:1 match to the bottom of the shorter chain.
        let (i0, j0) = ours
            .iter()
            .enumerate()
            .find_map(|(i, p)| sys.iter().position(|q| q == p).map(|j| (i, j)))
            .unwrap_or_else(|| panic!("no common anchor\nours: {ours:x?}\nsys: {sys:x?}"));
        let common = (ours.len() - i0).min(sys.len() - j0);
        assert!(
            common >= 4,
            "too little overlap ({common})\nours: {ours:x?}\nsys: {sys:x?}"
        );
        for k in 0..common {
            assert_eq!(
                ours[i0 + k],
                sys[j0 + k],
                "divergence at frame {k}\nours: {ours:x?}\nsys:  {sys:x?}"
            );
        }
    }

    /// The `Error.stack` capture (unwind tables, no cache, no frame
    /// pointers) must reproduce the system unwinder's chain exactly, from
    /// the first frame both see to the bottom of the stack. Run through a
    /// three-deep Rust chain so the frames it steps are runtime-shaped.
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    #[test]
    #[inline(never)]
    fn trace_capture_matches_system_backtrace() {
        #[inline(never)]
        fn leaf() -> (Vec<u64>, Vec<u64>) {
            let mut out = [0usize; 64];
            let n = capture_return_addresses(&mut out, crate::native_stack::stack_top());
            let ours = out[..n].iter().map(|pc| *pc as u64).collect();
            (ours, system_pcs(80))
        }
        #[inline(never)]
        fn middle() -> (Vec<u64>, Vec<u64>) {
            let r = leaf();
            std::hint::black_box(r)
        }
        let (ours, sys) = std::hint::black_box(middle());
        assert!(
            ours.len() >= 4,
            "trace saw only {} frames: {ours:x?}",
            ours.len()
        );
        // ours[0] and the system walk's own leaf entry are two different
        // call sites inside `leaf`; the chains are shared from its caller up.
        let (i0, j0) = ours
            .iter()
            .enumerate()
            .find_map(|(i, p)| sys.iter().position(|q| q == p).map(|j| (i, j)))
            .unwrap_or_else(|| panic!("no common anchor\nours: {ours:x?}\nsys: {sys:x?}"));
        assert!(
            i0 <= 1,
            "the trace lost frames before the anchor\nours: {ours:x?}\nsys: {sys:x?}"
        );
        let common = (ours.len() - i0).min(sys.len() - j0);
        assert!(
            common >= 4,
            "too little overlap ({common})\nours: {ours:x?}\nsys: {sys:x?}"
        );
        for k in 0..common {
            assert_eq!(
                ours[i0 + k],
                sys[j0 + k],
                "divergence at frame {k}\nours: {ours:x?}\nsys:  {sys:x?}"
            );
        }
    }

    /// The `Error` walk (`capture_js_return_addresses`) offers the
    /// classifier exactly the frames the full walk steps, in order, from the
    /// origin's caller up to the executable's `main`, and names each one's
    /// function by its FDE start. The classifier here accepts nothing, so
    /// every frame is stepped by its row (this Rust binary keeps no frame
    /// records to step any other way). The names are checked on the frames
    /// this test owns, from the origin's caller up to this function's own
    /// frame: the harness frames beneath it are not ours to describe (under
    /// panic=abort rustc emits no FDE for the test binary's generated `main`).
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    #[test]
    #[inline(never)]
    fn js_capture_offers_every_frame_up_to_main() {
        #[inline(never)]
        fn leaf() -> (Vec<(u64, u64)>, Vec<u64>) {
            let top = crate::native_stack::stack_top();
            let origin = capture_here();
            let mut offered = Vec::new();
            let mut out = [0usize; 1];
            let kept = capture_js_return_addresses(origin, &mut out, top, |pc, start| {
                offered.push((pc, start));
                false
            });
            assert_eq!(kept, 0);
            let mut full = [0usize; 64];
            let n = capture_return_addresses(&mut full, top);
            (offered, full[..n].iter().map(|pc| *pc as u64).collect())
        }
        #[inline(never)]
        fn middle() -> (Vec<(u64, u64)>, Vec<u64>) {
            let r = leaf();
            std::hint::black_box(r)
        }
        let (offered, full) = std::hint::black_box(middle());
        assert!(offered.len() >= 3, "offered only {offered:x?}");
        // The full walk starts one frame deeper (inside `leaf`); both share
        // the chain from `leaf`'s caller up.
        let j0 = full
            .iter()
            .position(|pc| *pc == offered[0].0)
            .unwrap_or_else(|| panic!("no anchor\noffered: {offered:x?}\nfull: {full:x?}"));
        let this_test = js_capture_offers_every_frame_up_to_main as fn() as usize as u64;
        let own = offered
            .iter()
            .position(|(pc, _)| function_start_for(pc - 1) == Some(this_test))
            .unwrap_or_else(|| {
                panic!("the walk never reached the test's own frame\noffered: {offered:x?}")
            });
        assert!(
            own >= 1,
            "middle's frame is missing below the test's\noffered: {offered:x?}"
        );
        for (k, (pc, start)) in offered.iter().enumerate() {
            assert_eq!(
                *pc,
                full[j0 + k],
                "frame {k}\noffered: {offered:x?}\nfull: {full:x?}"
            );
            if k <= own {
                assert_eq!(
                    Some(*start),
                    function_start_for(pc - 1),
                    "frame {k}: the offered start is not the FDE's"
                );
            }
        }
        let main = trace::executable_main();
        // On the main thread the walk ends at `main`; on a test thread
        // (no `main` beneath it) it runs to the bottom with the full walk.
        let main_at = full[j0..]
            .iter()
            .position(|pc| function_start_for(pc - 1) == Some(main));
        match main_at {
            Some(at) => assert_eq!(
                offered.len(),
                at + 1,
                "the walk must end at the executable's main\noffered: {offered:x?}\nfull: {full:x?}"
            ),
            None => assert_eq!(
                offered.len(),
                full.len() - j0,
                "the walk must reach the bottom\noffered: {offered:x?}\nfull: {full:x?}"
            ),
        }
    }

    /// Cache behavior: a second walk over the same path must be served
    /// from the row cache (same result, and the cache is populated).
    #[test]
    #[inline(never)]
    fn second_walk_hits_cache_and_agrees() {
        let _loader = crate::test_support::loaded_objects_test_lock();
        let a = walk_pcs_from_here(32).expect("walker");
        let b = walk_pcs_from_here(32).expect("walker");
        // The chains differ only at THIS function's frame (two distinct
        // call sites → two return addresses); everything above it must be
        // identical.
        assert_eq!(a.len(), b.len());
        let diff: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
        assert!(
            diff.len() <= 1,
            "chains diverge beyond the caller frame: {diff:?}\na: {a:x?}\nb: {b:x?}"
        );
        let w = walker().unwrap();
        let cached = w.lock().unwrap().sites.len();
        assert!(cached >= a.len() - 1, "cache unpopulated: {cached}");
    }

    /// The image index follows the loaded-object set: an object dlopen'ed
    /// after the index was built is covered by the next walk, and one that
    /// was dlclose'd leaves no range behind.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    #[test]
    fn image_index_follows_dlopen_and_dlclose() {
        let _loader = crate::test_support::loaded_objects_test_lock();
        use std::ffi::CStr;

        /// An executable address of the loaded object whose path ends in
        /// `name`, from the loader's own list.
        fn text_addr_of(name: &str) -> Option<u64> {
            struct Query<'a> {
                name: &'a str,
                found: Option<u64>,
            }
            unsafe extern "C" fn each(
                info: *mut libc::dl_phdr_info,
                _size: libc::size_t,
                data: *mut libc::c_void,
            ) -> libc::c_int {
                let q = unsafe { &mut *(data as *mut Query) };
                let info = unsafe { &*info };
                if info.dlpi_name.is_null() {
                    return 0;
                }
                let path = unsafe { std::ffi::CStr::from_ptr(info.dlpi_name) }.to_string_lossy();
                if !path.ends_with(q.name) {
                    return 0;
                }
                let phdrs = unsafe {
                    core::slice::from_raw_parts(info.dlpi_phdr, info.dlpi_phnum as usize)
                };
                // Only an object the walker can index (unwind table + text).
                if !phdrs.iter().any(|ph| ph.p_type == libc::PT_GNU_EH_FRAME) {
                    return 0;
                }
                for ph in phdrs {
                    if ph.p_type == libc::PT_LOAD && ph.p_flags & libc::PF_X != 0 {
                        q.found = Some((info.dlpi_addr as u64).wrapping_add(ph.p_vaddr as u64));
                        return 1;
                    }
                }
                0
            }
            let mut q = Query { name, found: None };
            unsafe { libc::dl_iterate_phdr(Some(each), &mut q as *mut _ as *mut libc::c_void) };
            q.found
        }

        // Small system libraries that no Rust test binary links, tried in
        // turn: the first that loads and carries unwind tables is used.
        let candidates: [(&CStr, &str); 5] = [
            (c"libnss_compat.so.2", "libnss_compat.so.2"),
            (c"libnss_hesiod.so.2", "libnss_hesiod.so.2"),
            (c"libnss_systemd.so.2", "libnss_systemd.so.2"),
            (c"libz.so.1", "libz.so.1"),
            (c"libutil.so.1", "libutil.so.1"),
        ];
        // Make sure the index exists (what the first throw does).
        drop(locked_walker().expect("walker"));
        let mut opened = None;
        for (cname, name) in candidates {
            let handle = unsafe { libc::dlopen(cname.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
            if handle.is_null() {
                continue;
            }
            match text_addr_of(name) {
                Some(addr) => {
                    opened = Some((handle, addr));
                    break;
                }
                None => {
                    unsafe { libc::dlclose(handle) };
                }
            }
        }
        let (handle, addr) =
            opened.expect("one of the candidate system libraries must be loadable and indexable");

        let before = image_generation();
        // A walk reads loader state only at a site outside the walker's own
        // image: a site of its own code leaves the index as it was, a site of
        // the opened object makes it current before it is read.
        {
            let mut guard = locked_walker_for_walk().expect("walker");
            let stale = guard.generation;
            let _ = guard.site(Walker::build as *const () as usize as u64);
            assert_eq!(
                guard.generation, stale,
                "a site in the walker's own image read the loader state"
            );
            let _ = guard.site(addr);
            assert_eq!(
                guard.generation, before,
                "a site of the opened object did not refresh the index"
            );
            assert!(
                guard.image_for(addr).is_some(),
                "opened object {addr:#x} not indexed by the walk"
            );
        }
        let (generation, indexed) = {
            let guard = locked_walker().expect("walker");
            (guard.generation, guard.image_for(addr).is_some())
        };
        assert_eq!(generation, before, "refresh left a stale generation");
        assert!(
            indexed,
            "dlopen'ed object {addr:#x} is not indexed after refresh"
        );

        assert_eq!(unsafe { libc::dlclose(handle) }, 0);
        let after = image_generation();
        assert_ne!(after, before, "dlclose did not change the loader counters");
        {
            let mut guard = locked_walker_for_walk().expect("walker");
            let _ = guard.site(addr);
            assert_eq!(
                guard.generation, after,
                "a site in the closed range did not refresh the index"
            );
            assert!(
                guard.image_for(addr).is_none(),
                "closed range {addr:#x} still indexed by the walk"
            );
        }
        let (generation, indexed) = {
            let guard = locked_walker().expect("walker");
            (guard.generation, guard.image_for(addr).is_some())
        };
        assert_eq!(generation, after);
        assert!(
            !indexed,
            "range of the dlclose'd object {addr:#x} is still indexed"
        );
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "eh_walker_site_tests.rs"]
mod site_tests;
