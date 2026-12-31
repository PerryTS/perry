//! Windows x86-64 native-frame walker (`RtlVirtualUnwind`), the
//! `unwind` module for that target.
//!
//! Split out of `stack_maps.rs` to keep that file under the 2,000-line cap
//! (#10750); pure relocation. The module's doc comment stays on its `mod`
//! declaration in the parent.

use super::*;
use crate::eh::{
    Context, GetCurrentThreadStackLimits, RtlCaptureContext, RtlLookupFunctionEntry,
    RtlVirtualUnwind,
};

const UNW_FLAG_NHANDLER: u32 = 0;
/// The frame's value of a root's base register, or `None` for a register
/// the virtual unwind cannot have restored.
///
/// Register numbers are SysV x86-64 DWARF numbers — LLVM's stack maps use
/// that numbering on every x86-64 OS, Windows included (measured: every
/// probe root arrives as `Indirect [RSP + off]`, DWARF 7). Only the Win64
/// *nonvolatile* set is trustworthy after an unwind step: RtlVirtualUnwind
/// restores exactly what the frame's unwind codes saved, and a nonvolatile
/// register a callee did not save was by definition not modified by it —
/// while a volatile register's `CONTEXT` slot still holds some inner
/// frame's value. Handing one out as a root base would give the collector
/// a wild address it then writes through, so the caller abandons the walk.
fn frame_base(context: &Context, dwarf_reg: u16) -> Option<usize> {
    let value = match dwarf_reg {
        3 => context.rbx,
        4 => context.rsi,
        5 => context.rdi,
        6 => context.rbp,
        ARCH_DWARF_SP => context.rsp,
        12 => context.r12,
        13 => context.r13,
        14 => context.r14,
        15 => context.r15,
        _ => return None,
    };
    Some(value as usize)
}

/// This thread's committed stack bounds, `[low, high)`. Every candidate
/// slot must fall inside them — a mapped root lives in its own frame.
fn stack_limits() -> Option<(usize, usize)> {
    let mut low = 0usize;
    let mut high = 0usize;
    unsafe { GetCurrentThreadStackLimits(&mut low, &mut high) };
    (low != 0 && low < high).then_some((low, high))
}

pub(super) fn visit<F: FnMut(ResolvedRoot)>(
    index: &StackMapIndex,
    visit: &mut F,
) -> NativeStackWalkStats {
    let mut stats = NativeStackWalkStats {
        walks: 1,
        ..NativeStackWalkStats::default()
    };
    let Some((stack_low, stack_high)) = stack_limits() else {
        return stats;
    };
    // Zero-initialised is fine: RtlCaptureContext overwrites the whole
    // structure, ContextFlags included.
    let mut context: Context = unsafe { std::mem::zeroed() };
    unsafe { RtlCaptureContext(&mut context) };

    loop {
        stats.frames_visited = stats.frames_visited.saturating_add(1);
        if let Some(matched) = index.match_records(context.rip as usize) {
            let mut records = index.matched(&matched);
            while let Some(record) = records.next() {
                stats.records_matched = stats.records_matched.saturating_add(1);
                // This walker's contract is abandon-on-anomaly — return
                // before visiting ANY slot the moment one location cannot
                // be resolved and bounds-checked. Pre-validate every base
                // and derived location, then hand the record to the
                // shared visitor with a resolve that can no longer fail.
                let validate = |location: StackMapLocation| -> bool {
                    let Some(base) = frame_base(&context, location.dwarf_reg) else {
                        return false;
                    };
                    let address = if location.offset < 0 {
                        base.checked_sub(location.offset.unsigned_abs() as usize)
                    } else {
                        base.checked_add(location.offset as usize)
                    };
                    let Some(address) = address else {
                        return false;
                    };
                    address >= stack_low
                        && address.saturating_add(std::mem::size_of::<u64>()) <= stack_high
                        && address & (std::mem::align_of::<u64>() - 1) == 0
                };
                let mut roots = record.roots();
                while let Some(location) = roots.next() {
                    let Some(location) = location else {
                        lazy::malformed(record.function_address)
                    };
                    if !validate(location) {
                        return stats;
                    }
                }
                let Some(mut slots) = record.derived_slots() else {
                    lazy::malformed(record.function_address)
                };
                while let Some(location) = slots.next() {
                    let Some(location) = location else {
                        lazy::malformed(record.function_address)
                    };
                    if !validate(location) {
                        return stats;
                    }
                }
                let mut resolve = |location: &StackMapLocation| {
                    let base = frame_base(&context, location.dwarf_reg)?;
                    let address = if location.offset < 0 {
                        base.checked_sub(location.offset.unsigned_abs() as usize)
                    } else {
                        base.checked_add(location.offset as usize)
                    };
                    address.map(|address| (address, base))
                };
                unsafe {
                    visit_record_slots(
                        &record,
                        context.rip as usize,
                        &mut resolve,
                        &mut stats,
                        visit,
                    );
                }
            }
        }

        let mut image_base = 0u64;
        let entry =
            unsafe { RtlLookupFunctionEntry(context.rip, &mut image_base, std::ptr::null_mut()) };
        if entry.is_null() {
            // No unwind info. On Win64 only the innermost frame can be a
            // leaf (a function that has performed a call must carry
            // .pdata), and frame 0 here is this Rust function, which
            // called RtlCaptureContext — so this is either the end of the
            // walkable stack or an unrecognised frame. Do not attempt the
            // leaf `[Rsp]` pop heuristic mid-walk; stop.
            break;
        }
        let previous_sp = context.rsp;
        let mut handler_data: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut establisher_frame = 0u64;
        unsafe {
            RtlVirtualUnwind(
                UNW_FLAG_NHANDLER,
                image_base,
                context.rip,
                entry,
                &mut context,
                &mut handler_data,
                &mut establisher_frame,
                std::ptr::null_mut(),
            );
        }
        if context.rip == 0 {
            // Walked off the outermost frame — the ordinary end.
            break;
        }
        let sp = context.rsp as usize;
        // The stack grows down, so each caller's SP is strictly higher
        // than its callee's. This check is also the loop's termination
        // guarantee: SP increases monotonically and is bounded by the
        // stack top, so the walk cannot cycle.
        if context.rsp <= previous_sp || sp < stack_low || sp >= stack_high || sp & 7 != 0 {
            break;
        }
    }
    stats
}
