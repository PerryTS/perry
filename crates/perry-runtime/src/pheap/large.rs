//! Large objects (total above 2 KiB): a run of whole pages each.
//!
//! The first page starts with a 16-byte run header, `{npages u32, state u8,
//! slots started u8, pad, dirty bits u64}`; the cell's `GcHeader` follows at +16. No small cell starts at
//! offset 16 of a page, so that offset identifies a large cell.

use super::classes::PAGE;
use super::heap;
use super::region::{FINALIZE, PAGES, Region};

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
/// in the second word of its run header; a longer run keeps them right before
/// its slot bits ([`slot_words`]).
#[inline]
pub fn dirty_words(run: usize) -> (*mut u64, usize) {
    let n = run_pages(run);
    let count = n.div_ceil(64);
    if count == 1 {
        ((run + 8) as *mut u64, 1)
    } else {
        ((slot_words(run) as usize - count * 8) as *mut u64, count)
    }
}

/// An unswept run with this state byte is dead: old, and not in the marker's row.
#[inline]
pub(super) fn dead_unswept(state: u8) -> bool {
    state & (L_MARK | L_FMARK) == L_MARK
}

/// The words of slot bits of one page: one bit per 8 bytes.
pub const SLOT_WORDS: usize = PAGE / 8 / 64;

/// The bytes of a page of a run that are left beside its slot bits.
const PAGE_ROOM: usize = PAGE - SLOT_WORDS * 8;

/// The largest cell (header included) that a run of `n` pages holds: behind
/// it lie the slot bits, and above 64 pages the dirty bits.
#[inline]
pub(super) const fn room(n: usize) -> usize {
    let dirty = if n > 64 { n.div_ceil(64) } else { 0 };
    n * PAGE_ROOM - LARGE_HDR - dirty * 8
}

/// The pages of the smallest run that holds a cell of `total` bytes.
#[inline]
pub(super) fn pages_for(total: usize) -> usize {
    let n = (LARGE_HDR + total).div_ceil(PAGE_ROOM);
    if n > 64 { long_run_pages(total, n) } else { n }
}

/// [`pages_for`] where the run has dirty words of its own. Out of line: as a
/// loop in [`alloc_large`] it made the page count of EVERY birth a value of
/// the loop, recomputed at each use.
#[inline(never)]
fn long_run_pages(total: usize, mut n: usize) -> usize {
    while total > room(n) {
        n += 1;
    }
    n
}

/// The slot bits of `run` (`remset`), the last bytes of the run: bit `i` for
/// the 8 bytes at `run + i * 8`. They hold a value once [`slots_started`]
/// says so.
#[inline]
pub fn slot_words(run: usize) -> *mut u64 {
    (run + run_pages(run) * PAGE_ROOM) as *mut u64
}

/// Byte 5 of the run header: were the slot bits of `run` ever written? Zero
/// at birth.
#[inline]
pub fn slots_started(run: usize) -> *mut u8 {
    (run + 5) as *mut u8
}

/// A cell of `total` bytes (header included) in a page run of its own,
/// uninitialised. `old`: old from birth (the caller writes the header with
/// `GC_FLAG_TENURED`). Never collects.
pub fn alloc_large(total: usize, old: bool, finalize: bool) -> *mut u8 {
    let h = heap();
    let n = pages_for(total);
    // Without the marker no page is unswept, no cycle is open or ends.
    let marker = h.cm.on;
    if marker
        && h.sweeping()
        && h.mode == super::Mode::Idle
        && h.cm.sab & super::cmark::SAB_NOBIRTHSWEEP == 0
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
        // The row the sweep asks which pages owe a hook (`sweep::pages`). A run born
        // before the marker was on is not in it, and enters it when the sweep meets it.
        if marker && n < PAGES {
            Region::of(run).set(FINALIZE, Region::page_index(run));
        }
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
    if old {
        super::old_born(n * PAGE);
    } else if !super::young_enabled() {
        crate::gc::trigger_watermark::retire_trigger_watermark(); // young bytes are read live
    }
    unsafe {
        *(run as *mut u64) = 0;
        *((run + 8) as *mut u64) = 0;
        *(run as *mut u32) = n as u32;
        *run_state(run) = s;
        if n > 64 {
            let (words, count) = dirty_words(run);
            std::ptr::write_bytes(words, 0, count);
        }
        // A finalize cell without a header yet reads as not allocated.
        *((run + LARGE_HDR) as *mut u64) = 0;
    }
    if marker && old {
        super::cmark::born_large(h, run);
    }
    // Old or young: a birth pays for the marker (R-PACE-ROOM).
    if marker && h.cm.phase == super::cmark::Phase::Marking && h.mode == super::Mode::Idle {
        super::cmark::slice(h, n * PAGE);
    }
    (run + LARGE_HDR) as *mut u8
}
