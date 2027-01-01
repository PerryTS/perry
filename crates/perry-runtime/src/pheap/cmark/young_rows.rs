//! R-END-READS-YOUNG: the end of a cycle reads which rows the young cells name.
//!
//! INVARIANT: at the end by the marker's row no young cell's shape row is unread. A young
//! cell's words need no reading there ([`super::begin_end`]), but the row it names is no
//! word of it and no edge of t0: the table holds a row weakly, and a birth may take one
//! that no other cell names. So every young cell of the heap is asked for its row, in the
//! stop that ends the cycle: those born since the last collection (`born`, once the runs
//! are closed) and the survivors (`age` without `mark`). A row none has asked for yet gets
//! its carrier note, and its words go to the marker, which scans what they add before a
//! row is retired or an old cell is freed. No program code runs in between, so no birth of
//! a young cell notes its row. A cell born old is no young cell: whoever makes it the row's
//! old carrier notes the row (`shapes::note_carrier_born_old`).
//!
//! No liveness is asked: a young cell that is dead keeps its row, and what only that row
//! holds, until the next cycle. That is at most what the cells of one young window name.
//!
//! Work: the pages the window touched or that hold a survivor, one header and one shape
//! word per cell. Nothing is traced, so nothing is traced twice.

use super::super::region::{SURVIVOR, TOUCHED};
use super::*;

pub(super) fn read(h: &mut Heap) {
    // No shape word: an object without one owes nothing.
    let mut last = 0;
    for k in 0..h.young_large.len() {
        let run = h.young_large[k];
        // SAFETY: a young run is allocated until its own collection.
        unsafe { read_cell(&mut h.cm, run + LARGE_HDR, &mut last) };
    }
    for k in 0..h.regions.len() {
        let s = h.regions[k];
        if s.n != 1 {
            continue;
        }
        let r = Region(s.base);
        for rw in 0..PAGES / 64 {
            let mut pages = unsafe { *r.word(TOUCHED, rw) | *r.word(SURVIVOR, rw) };
            while pages != 0 {
                let pg = Page(r.page_addr(rw * 64 + pages.trailing_zeros() as usize));
                pages &= pages - 1;
                let g = pg.geom();
                let (first, bytes) = (pg.0 + g.hdr_words as usize * 8, g.words as usize * 8);
                for w in 0..g.bw as usize {
                    let mut young =
                        unsafe { (*pg.born(w) | *pg.age(w)) & !(*pg.mark(w) & *pg.age(w)) };
                    while young != 0 {
                        let i = w * 64 + young.trailing_zeros() as usize;
                        young &= young - 1;
                        // SAFETY: a cell handed out and not freed since.
                        unsafe { read_cell(&mut h.cm, first + i * bytes, &mut last) };
                    }
                }
            }
        }
    }
}

/// # Safety
/// `header` is an allocated young cell of this heap.
#[inline(always)]
unsafe fn read_cell(cm: &mut Cm, header: usize, last: &mut u32) {
    if unsafe { crate::object::shapes::cmark_young_row_due(header, last) } {
        unsafe { follow_row(cm, header) };
    }
}
