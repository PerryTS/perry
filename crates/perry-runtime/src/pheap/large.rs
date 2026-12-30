//! Large objects (total above 2 KiB): a run of whole pages each.
//!
//! The first page starts with a 16-byte run header, `{npages u32, state u8,
//! pad}`; the cell's `GcHeader` follows at +16. No small cell starts at
//! offset 16 of a page, so that offset identifies a large cell.

use super::classes::PAGE;
use super::heap;

pub const LARGE_HDR: usize = 16;
pub const L_MARK: u8 = 1;
pub const L_AGE: u8 = 2;
pub const L_BORN: u8 = 4;
/// The kind has a finalize hook.
pub const L_FINALIZE: u8 = 8;
/// The run's cell was pinned (see `page::F_PINNED`).
pub const L_PINNED: u8 = 16;
/// The full marker's bit (`cmark`; 32 is `poison::L_ZOMBIE`). Set with `fetch_or`.
pub const L_FMARK: u8 = 64;

#[inline]
pub fn run_pages(run: usize) -> usize {
    unsafe { *(run as *const u32) as usize }
}
#[inline]
pub fn run_state(run: usize) -> *mut u8 {
    (run + 4) as *mut u8
}

/// The dirty bits of `run` (`remset`): one per page of the run, bit `i` for
/// page `i`, as `(first word, words)`. A run of at most 64 pages keeps them
/// in the second word of its run header; a longer run keeps them in its last
/// bytes, behind the cell ([`alloc_large`] sizes the run for them).
#[inline]
pub fn dirty_words(run: usize) -> (*mut u64, usize) {
    let n = run_pages(run);
    let count = n.div_ceil(64);
    if count == 1 {
        ((run + 8) as *mut u64, 1)
    } else {
        ((run + n * PAGE - count * 8) as *mut u64, count)
    }
}

/// An unswept run with this state byte is dead: old, and not in the marker's row.
#[inline]
pub(super) fn dead_unswept(state: u8) -> bool {
    state & (L_MARK | L_FMARK) == L_MARK
}

/// A cell of `total` bytes (header included) in a page run of its own,
/// uninitialised. `old`: old from birth (the caller writes the header with
/// `GC_FLAG_TENURED`). Never collects.
pub fn alloc_large(total: usize, old: bool, finalize: bool) -> *mut u8 {
    let h = heap();
    let mut n = (LARGE_HDR + total).div_ceil(PAGE);
    // A run above 64 pages ends with its dirty bits (`dirty_words`).
    while n > 64 && LARGE_HDR + total + n.div_ceil(64) * 8 > n * PAGE {
        n += 1;
    }
    if h.sweeping() && h.mode == super::Mode::Idle && h.cm.sab & super::cmark::SAB_NOBIRTHSWEEP == 0
    {
        super::sweep::on_birth(h, n);
        super::sweep::owe(h, n * PAGE);
    }
    let run = h.take_run(n);
    let mut s = L_BORN;
    // THE BIRTH RULE: a run born while a collection runs is kept by its pass.
    // One born inside the end of a marking cycle stays young.
    if h.mode != super::Mode::Idle && !h.judge && !h.sabotage_births {
        s |= L_MARK;
        h.births_in_gc += 1;
    }
    if finalize {
        s |= L_FINALIZE;
    }
    h.born += n * PAGE;
    h.born_large += super::large_share(n);
    if old {
        s = (s & !L_FMARK) | L_MARK | L_AGE;
        h.old_bytes += n * PAGE;
    } else {
        h.young_large.push(run);
        h.young_bytes += n * PAGE;
    }
    if old || !super::young_enabled() {
        crate::gc::trigger_watermark::retire_trigger_watermark(); // a trigger input moved (old bytes; young bytes are read live)
    }
    unsafe {
        *(run as *mut u64) = 0;
        *((run + 8) as *mut u64) = 0;
        *(run as *mut u32) = n as u32;
        *run_state(run) = s;
        let (words, count) = dirty_words(run);
        for w in 0..count {
            *words.add(w) = 0;
        }
        // A finalize cell without a header yet reads as not allocated.
        *((run + LARGE_HDR) as *mut u64) = 0;
    }
    if old {
        super::cmark::born_large(h, run);
    }
    // Old or young: a birth pays for the marker (R-PACE-ROOM).
    if h.cm.phase == super::cmark::Phase::Marking && h.mode == super::Mode::Idle {
        super::cmark::slice(h, n * PAGE);
    }
    (run + LARGE_HDR) as *mut u8
}
