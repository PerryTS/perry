//! The x86-64 Linux root walk: frames stepped by kind, not by the system
//! unwinder.
//!
//! `_Unwind_Backtrace` costs one `_Unwind_Find_FDE` search plus a libgcc CFI
//! interpretation for every frame, ~1,570 instructions, and most frames of a
//! collection's stack are not JS at all: the collector's own Rust frames
//! above the poll and the C start frames below `main`. This walk avoids all
//! three costs.
//!
//! * **Start.** A scan made while an entry offers its caller frame
//!   ([`super::super::walk_origin`]) starts there, at the JS frame that called
//!   the poll or `gc()`. Otherwise the walk starts at its own frame.
//! * **JS frame** (a pc `match_records` finds records for): its roots resolve
//!   against its exact `rbp` (FP-based) and `sp` (SP-based: its stack pointer
//!   at the call, the callee's CFA). It steps by its frame record, two loads:
//!   every generated function is `"frame-pointer"="non-leaf"` and a frame on
//!   the stack is at a call. A record based on any other register fails the
//!   walk closed, and so does a frame whose map size contradicts its record.
//! * **Any other frame** (Rust, a shim, libc, an addon) steps by its unwind
//!   row through the owned direct decoder ([`crate::eh_walker::gc_cfi_step`]):
//!   one `.eh_frame_hdr` search in the object `_dl_find_object` names. Only
//!   `rsp`, `rbp` and the return address are tracked; nothing outlives the
//!   walk. A row the decoder cannot follow fails the walk closed.
//! * **Hole.** A frame in this image without an unwind row ends neither walk:
//!   leaf functions have no FDE, so a wrong one among them would hide every
//!   frame outward of it. The fallback aborts there ([`RootFrames::lost_frames`]).
//! * **End.** After `main`'s frame, or at the worker base trap
//!   `perry_trap_call_base`: everything outward of either is the C runtime or
//!   std's thread start. Both ranges are resolved once with the index; a frame
//!   costs two compares. A thread entered some other way ends where its
//!   tables do, as before.
//!
//! Every frame is validated (aligned, strictly outward, below the stack top)
//! before any of its slots is visited. Failing closed returns `None` and the
//! caller re-walks through the system unwinder; the slots visited so far were
//! real slots of validated frames, and visiting a slot twice is idempotent.

use super::*;
use crate::eh_walker::{
    GcCfiObject, GcCfiScratch, GcCfiStep, gc_cfi_hole, gc_cfi_object, gc_cfi_step,
};

const DWARF_REG_RBP: u16 = 6;

/// What the walk needs of the image, resolved once with the index: the
/// frames outward of which no JS can run (`main`'s and the worker base
/// trap's, as `(start, end)` code ranges from the unwind tables; empty where
/// a function is absent, as in a unit test), and the runtime's own object,
/// whose unwind tables every Rust frame's step searches.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct RootFrames {
    ranges: [(usize, usize); 2],
    runtime: GcCfiObject,
}

impl RootFrames {
    pub(super) fn resolve() -> Self {
        let main = crate::eh_walker::executable_main() as usize;
        let base = crate::exception::worker_base_shim_addr();
        let extent = |address: usize| {
            if address == 0 {
                return (0, 0);
            }
            crate::eh_walker::cfi_function_extent(address as u64)
                .map_or((0, 0), |(start, end)| (start as usize, end as usize))
        };
        Self {
            ranges: [extent(main), extent(base)],
            runtime: gc_cfi_object(Self::resolve as fn() -> Self as usize as u64),
        }
    }

    #[cfg(test)]
    pub(super) fn of(ranges: [(usize, usize); 2]) -> Self {
        Self {
            ranges,
            ..Self::resolve()
        }
    }

    /// Whether the frame with return address `pc` is a root frame. The call
    /// is what lies inside the function: a final call that never returns has
    /// its return address at the end, on whatever the linker put there.
    #[inline(always)]
    pub(super) fn contains(&self, pc: usize) -> bool {
        let site = pc.wrapping_sub(1);
        let [(a, b), (c, d)] = self.ranges;
        site.wrapping_sub(a) < b.wrapping_sub(a) || site.wrapping_sub(c) < d.wrapping_sub(c)
    }

    /// Whether a walk whose outermost frame returns to `pc` lost the frames
    /// beyond it. It did unless it `passed_root`, left this image, or ended at
    /// a frame the tables mark outermost.
    pub(super) fn lost_frames(&self, passed_root: bool, pc: usize) -> bool {
        !passed_root && gc_cfi_hole(pc as u64, &self.runtime)
    }
}

// Sabotage for `stack_maps_frame_walk_tests.rs`: skip the frame one CFI step
// lands on, so the agreement test can show it catches a walk that loses a
// frame.
#[cfg(test)]
crate::perry_thread_local! {
    pub(super) static SKIP_ONE_CFI_STEP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[inline(always)]
fn walk_trace_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    cfg!(perry_diagnostics)
        && *crate::once_init::get_or_init(&ON, || {
            crate::gc::env_flag_enabled("PERRY_GC_STACKMAP_TRACE")
        })
}

// One body for every visitor: not generic, so each collector phase's scan
// does not carry its own copy of the walk.
#[inline(never)]
pub(super) fn visit(
    index: &StackMapIndex,
    visit: &mut dyn FnMut(ResolvedRoot),
) -> Option<NativeStackWalkStats> {
    let top = crate::native_stack::stack_top();
    if top == 0 {
        return None;
    }
    let origin = super::super::walk_origin::offered();
    let (mut pc, mut sp, mut fp) = match origin {
        Some(origin) => (origin.pc, origin.sp, origin.fp),
        None => {
            // This frame stays live for the whole walk, so its own registers
            // are a valid start; it is stepped by its unwind row like any
            // Rust frame.
            let here = crate::eh_walker::capture_here();
            (
                here.pc as usize,
                here.regs[crate::eh_walker::SP_INDEX] as usize,
                here.regs[crate::eh_walker::FP_INDEX] as usize,
            )
        }
    };
    let low = sp;
    let mut stats = NativeStackWalkStats {
        walks: 1,
        fp_walks: 1,
        ..NativeStackWalkStats::default()
    };
    let mut scratch = GcCfiScratch::default();
    let roots = &index.root_frames;
    let trace = walk_trace_enabled();
    loop {
        if sp & 7 != 0 || sp >= top || pc == 0 {
            return None;
        }
        stats.frames_visited = stats.frames_visited.saturating_add(1);
        let is_root = roots.contains(pc);
        if let Some(matched) = index.match_records(pc) {
            // A JS frame. Its record and its frame size are checked before
            // any slot of it is visited.
            if fp & 7 != 0 || fp < sp || fp.checked_add(16)? > top {
                return None;
            }
            // The map's frame size covers the frame from `sp` up to and
            // including the saved `rbp`: equal for a fixed frame, smaller
            // when the frame realigns or adjusts `sp` around the call. More
            // means this `rbp` is not this frame's.
            if let Some(size) = index.frame_size(&matched) {
                if sp.checked_add(size as usize)? > fp + 8 {
                    return None;
                }
            }
            let mut foreign_base = false;
            let mut records = index.matched(&matched);
            while let Some(record) = records.next() {
                stats.records_matched = stats.records_matched.saturating_add(1);
                let mut resolve = |location: &StackMapLocation| {
                    let base = match location.dwarf_reg {
                        DWARF_REG_RBP => fp,
                        ARCH_DWARF_SP => sp,
                        _ => {
                            foreign_base = true;
                            return None;
                        }
                    };
                    let address = if location.offset < 0 {
                        base.checked_sub(location.offset.unsigned_abs() as usize)
                    } else {
                        base.checked_add(location.offset as usize)
                    };
                    address.map(|address| (address, base))
                };
                unsafe {
                    visit_record_slots(&record, pc, &mut resolve, &mut stats, visit);
                }
                // A base this walk cannot reconstruct (a realigned frame's
                // base pointer): the unwinder resolves every register.
                if foreign_base {
                    return None;
                }
            }
            if trace {
                eprintln!(
                    "[gc-stackmap-walk] fast frame {} ip={pc:#x} js",
                    stats.frames_visited
                );
            }
            if is_root {
                break;
            }
            // SAFETY: `fp..fp+16` was bounds-checked above.
            let (caller_fp, caller_pc) =
                unsafe { (*(fp as *const usize), *((fp + 8) as *const usize)) };
            stats.record_steps = stats.record_steps.saturating_add(1);
            if caller_pc == 0 {
                // No compiled function starts a thread.
                return None;
            }
            pc = caller_pc;
            sp = fp + 16;
            fp = caller_fp;
            continue;
        }
        if trace {
            eprintln!(
                "[gc-stackmap-walk] fast frame {} ip={pc:#x} cfi",
                stats.frames_visited
            );
        }
        if is_root {
            break;
        }
        stats.cfi_steps = stats.cfi_steps.saturating_add(1);
        match gc_cfi_step(
            pc as u64,
            sp as u64,
            fp as u64,
            low as u64,
            top as u64,
            &roots.runtime,
            &mut scratch,
        ) {
            GcCfiStep::Caller {
                pc: caller_pc,
                rsp,
                rbp,
            } => {
                if rsp as usize <= sp {
                    return None;
                }
                pc = caller_pc as usize;
                sp = rsp as usize;
                fp = rbp as usize;
                #[cfg(test)]
                if SKIP_ONE_CFI_STEP.with(|skip| skip.replace(false)) {
                    match gc_cfi_step(
                        pc as u64,
                        sp as u64,
                        fp as u64,
                        low as u64,
                        top as u64,
                        &roots.runtime,
                        &mut scratch,
                    ) {
                        GcCfiStep::Caller { pc: next, rsp, rbp } => {
                            pc = next as usize;
                            sp = rsp as usize;
                            fp = rbp as usize;
                        }
                        _ => return None,
                    }
                }
            }
            GcCfiStep::Outermost => break,
            GcCfiStep::Unreadable => return None,
        }
    }
    if trace {
        eprintln!(
            "[gc-stackmap-walk] fast walk frames={} records={} cfi_steps={} record_steps={} origin={}",
            stats.frames_visited,
            stats.records_matched,
            stats.cfi_steps,
            stats.record_steps,
            origin.is_some()
        );
    }
    Some(stats)
}

/// STEP VII-2 diagnostic (`PHEAP_KEEPS=class`): `f(pc, sp, fp, function)` for
/// every frame from this one outward, stepped as [`visit`] steps them;
/// `function` is 0 for a frame without stack-map records. A frame occupies
/// `[sp, the next frame's sp)`. False: the walk stopped before the outermost frame.
#[inline(never)]
pub(in crate::gc) fn diag_frames(f: &mut dyn FnMut(usize, usize, usize, usize)) -> bool {
    let published = stack_maps();
    let index = &published.index;
    let top = crate::native_stack::stack_top();
    if top == 0 {
        return false;
    }
    let here = crate::eh_walker::capture_here();
    let (mut pc, mut sp, mut fp) = (
        here.pc as usize,
        here.regs[crate::eh_walker::SP_INDEX] as usize,
        here.regs[crate::eh_walker::FP_INDEX] as usize,
    );
    let low = sp;
    let mut scratch = GcCfiScratch::default();
    let roots = &index.root_frames;
    loop {
        if sp & 7 != 0 || sp >= top || pc == 0 {
            return false;
        }
        let is_root = roots.contains(pc);
        if let Some(matched) = index.match_records(pc) {
            if fp & 7 != 0 || fp < sp || fp + 16 > top {
                return false;
            }
            let function = index
                .matched(&matched)
                .next()
                .map_or(1, |record| record.function_address);
            f(pc, sp, fp, function);
            if is_root {
                return true;
            }
            let (caller_fp, caller_pc) =
                unsafe { (*(fp as *const usize), *((fp + 8) as *const usize)) };
            if caller_pc == 0 {
                return false;
            }
            pc = caller_pc;
            sp = fp + 16;
            fp = caller_fp;
            continue;
        }
        f(pc, sp, fp, 0);
        if is_root {
            return true;
        }
        match gc_cfi_step(
            pc as u64,
            sp as u64,
            fp as u64,
            low as u64,
            top as u64,
            &roots.runtime,
            &mut scratch,
        ) {
            GcCfiStep::Caller {
                pc: caller_pc,
                rsp,
                rbp,
            } => {
                if rsp as usize <= sp {
                    return false;
                }
                pc = caller_pc as usize;
                sp = rsp as usize;
                fp = rbp as usize;
            }
            GcCfiStep::Outermost => return true,
            GcCfiStep::Unreadable => return false,
        }
    }
}

/// STEP VII-2 diagnostic: `f(dwarf register, offset)` for every root location
/// of every stack-map record of the function at `function`.
pub(in crate::gc) fn diag_function_slots(function: usize, f: &mut dyn FnMut(u16, i32)) {
    let published = stack_maps();
    for entry in published
        .index
        .functions
        .iter()
        .filter(|entry| entry.address == function)
    {
        let bytes = entry.bytes();
        let mut walk =
            lazy::RecordWalk::new(bytes, bytes.len(), entry.stream_at(), entry.record_count);
        while let lazy::Step::Record(payload) = walk.next() {
            let record = lazy::DecodedRecord {
                bytes,
                blob_end: bytes.len(),
                function_address: entry.address,
                payload,
            };
            let mut locations = record.roots();
            while let Some(Some(location)) = locations.next() {
                f(location.dwarf_reg, location.offset);
            }
        }
    }
}
