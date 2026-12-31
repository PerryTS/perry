//! The word loop of a plain slice.
//!
//! The steps of `step_in` in the same order, for a slice nothing special is asked of: no
//! handle provider, no check mode, no sabotage word, and the reservation was there at t0.
//! What cannot change while a slice runs is in locals: the descriptors, the range of the
//! malloc rows, the position in the cell and the sums. The calls it makes out of line
//! (`follow_row`, `visit_malloc`, `take_log`) push and mark; none of them reads the
//! position or the sums.

use super::*;
use crate::gc::{GC_FLAG_FORWARDED, GcHeader};

/// Is `step` a plain slice? Asked once per slice.
#[inline(always)]
pub(super) fn is_plain(cm: &Cm) -> bool {
    cm.sab == 0 && !cm.ids_on && !cm.exact() && cm.probe.reads_descriptors()
}

/// The address `word` names ([`word_addr`]); the shifted form is out of the way, because
/// hardly any word has it.
#[inline(always)]
fn plain_addr(word: u64) -> usize {
    if crate::value::is_growing_string_bits(word) {
        return shifted_addr(word);
    }
    (word & ADDRESS_BITS) as usize
}
#[cold]
#[inline(never)]
fn shifted_addr(word: u64) -> usize {
    word_addr(word)
}

/// Mark and push the old cell `word` names. Returns the bytes of a small one that is new.
/// The look-up is the filter: a number lies outside the reservation, a word that is no
/// reference names no cell start. So nothing is tested before it.
#[inline(always)]
fn visit(
    cm: &mut Cm,
    probe: &crate::arena::PagedProbe,
    malloc: (usize, usize),
    word: u64,
) -> usize {
    let header = plain_addr(word).wrapping_sub(HEADER);
    let Some(base) = probe.paged_base(header) else {
        if header.wrapping_sub(malloc.0) <= malloc.1 && header & 7 == 0 {
            visit_malloc(cm, header);
        }
        return 0;
    };
    let small = header - base < REGION
        && unsafe { AtomicU8::from_ptr(Region(base).kind_ptr(Region::page_index(header))) }
            .load(Relaxed)
            == K_SMALL;
    if !small {
        visit_large(cm, header);
        return 0;
    }
    let pg = Page::of(header);
    let class = unsafe { AtomicU8::from_ptr((pg.0 + 2) as *mut u8).load(Relaxed) } as usize;
    if class >= SMALL_CLASSES {
        return 0;
    }
    let g = &GEOM[class];
    let Some(i) = g.cell_at(header - pg.0) else {
        return 0;
    };
    let (w, b) = (i >> 6, 1u64 << (i & 63));
    if row(pg, g, 3, w).load(Relaxed) & b != 0
        || row(pg, g, 0, w).load(Relaxed) & row(pg, g, 1, w).load(Relaxed) & b == 0
        || row(pg, g, 3, w).fetch_or(b, Relaxed) & b != 0
    {
        return 0;
    }
    cm.stack
        .push(header as u64 | ((g.words as u64) << LEN_SHIFT));
    g.words as usize * 8
}
/// A word into a page that is no small one.
#[inline(never)]
fn visit_large(cm: &mut Cm, header: usize) {
    if let Some(t) = target(cm, header, true) {
        shade_in(cm, t, true);
    }
}

/// Scan at most `budget` words ([`step`]).
#[inline(never)]
pub(super) fn step_plain(cm: &mut Cm, mut budget: usize) -> bool {
    let probe = cm.probe;
    // An empty range has its low end above every header, and no width.
    let (low, high) = cm.malloc_range;
    let malloc = (low, high.saturating_sub(low));
    let rows_given = cm.sab2 & S2_PLAINROWS != 0;
    let (mut cur, mut end) = (cm.cur, cm.cur_end);
    let (mut live, mut scanned, mut cells) = (0usize, 0usize, 0u64);
    let done = loop {
        if cur == end {
            if !cm.inbox.is_empty() {
                take_log(cm);
            }
            if budget == 0 && !cm.stack.is_empty() {
                break false;
            }
            let Some(entry) = cm.stack.pop() else {
                break true;
            };
            let header = pushed_header(entry);
            budget = budget.saturating_sub(1);
            scanned += HEADER;
            let words = (entry >> LEN_SHIFT) as usize;
            // SAFETY: a popped cell is allocated until the cycle ends.
            let (ty, flags) = unsafe {
                let cell = &*(header as *const GcHeader);
                (cell.obj_type, cell.gc_flags)
            };
            let object =
                crate::gc_type_is_object!(ty) && flags & GC_FLAG_FORWARDED == 0 && words != 0;
            // R-ROW-ONCE, asked in line: the row most objects name was given to the marker
            // and has its notes.
            if !object
                || !(rows_given
                    || unsafe { crate::object::shapes::cmark_row_given(header + HEADER) })
            {
                unsafe { follow_row(cm, header) };
            }
            if unsafe { crate::weakref::is_weak_holder_header(header as *mut _) } {
                cm.weak.push(header);
                continue;
            }
            cells += 1;
            if object {
                // The first word holds two ids and no reference.
                end = header + words * 8;
                cur = header + HEADER + 8;
                scanned += 8;
            } else {
                cur = header + HEADER;
                end = match words {
                    0 => extent(cm, header).max(cur),
                    words => header + words * 8,
                };
                if crate::gc::gc_type_has_outside_slots(ty) {
                    budget = budget.saturating_sub(outside::visit_slots(cm, header));
                }
                if holds_no_reference(cm, header) {
                    // Read, for the pace: these bytes are among the old bytes of t0.
                    scanned += end - cur;
                    cur = end;
                    continue;
                }
            }
        }
        let words = ((end - cur) / 8).min(budget);
        let to = cur + words * 8;
        scanned += words * 8;
        budget -= words;
        while cur != to {
            live += visit(cm, &probe, malloc, load_word(cur));
            cur += 8;
        }
        if cur != end {
            break false;
        }
    };
    (cm.cur, cm.cur_end) = (cur, end);
    cm.live_bytes += live;
    cm.scanned += scanned;
    cm.cells += cells;
    done
}
