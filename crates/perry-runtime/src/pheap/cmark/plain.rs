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
    cm.sab == 0
        && cm.sab2 & S2_SLOTWORDS == 0
        && !cm.ids_on
        && !cm.exact()
        && cm.probe.reads_descriptors()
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

/// What a slice adds to the cycle's sums: bytes marked, bytes scanned, cells scanned.
struct Sums {
    live: usize,
    scanned: usize,
    cells: u64,
}

/// R-LEAF: does no word of the small cell at `header`, marked just now, name a cell? Then
/// it is scanned where it is marked and not pushed.
///
/// INVARIANT: every reference the cell held at t0 is in it now or in the log, and every
/// one stored since was reachable at t0 from elsewhere or names a cell born since. The
/// answer ([`holds_no_reference`]) says that none is in it now. That is all a scan of it
/// at any later time would give; what the cell becomes afterwards (references stored,
/// the array grown into a new cell) is what an old birth of the cycle becomes, which is
/// marked and never scanned either. Asked in slices only, where the pop asks it too: a
/// slice runs at an allocation, not between the log entry of a store and the store
/// (`hand_over` reads the log there, and pushes).
/// No cell that owes more than its words answers yes: an object and an object-meta cell
/// (their row) and a weak holder are no pointer-free types.
#[inline(always)]
fn is_leaf(cm: &Cm, all_arrays: bool, header: usize) -> bool {
    holds_no_reference(cm, header) || all_arrays && crate::gc_type_is_array!(type_of(header))
}

/// R-LEAF in the other loop: the cell pushed last is taken off again if it is a leaf.
#[inline(never)]
pub(super) fn drop_leaf(cm: &mut Cm) {
    let Some(entry) = cm.stack.last() else {
        return;
    };
    let (header, words) = (pushed_header(entry), (entry >> LEN_SHIFT) as usize);
    if words != 0
        && cm.sab2 & S2_COUNTWORDS == 0
        && is_leaf(cm, cm.sab2 & S2_LEAFARRAYS != 0, header)
    {
        cm.stack.pop();
        cm.scanned += words * 8;
        cm.cells += 1;
        if cm.check >= 2 {
            cm.scanned_cells.push(header);
        }
    }
}

/// Mark the old cell `word` names, and push it unless it is a leaf ([`is_leaf`]).
/// The look-up is the filter: a number lies outside the reservation, a word that is no
/// reference names no cell start. So nothing is tested before it.
#[inline(always)]
fn visit(
    cm: &mut Cm,
    probe: &crate::arena::PagedProbe,
    malloc: (usize, usize),
    word: u64,
    all_arrays: bool,
    sums: &mut Sums,
) {
    let header = plain_addr(word).wrapping_sub(HEADER);
    let Some(base) = probe.paged_base(header) else {
        if header.wrapping_sub(malloc.0) <= malloc.1 && header & 7 == 0 {
            visit_malloc(cm, header);
        }
        return;
    };
    let small = header - base < REGION
        && unsafe { AtomicU8::from_ptr(Region(base).kind_ptr(Region::page_index(header))) }
            .load(Relaxed)
            == K_SMALL;
    if !small {
        visit_large(cm, header);
        return;
    }
    let pg = Page::of(header);
    let class = unsafe { AtomicU8::from_ptr((pg.0 + 2) as *mut u8).load(Relaxed) } as usize;
    if class >= SMALL_CLASSES {
        return;
    }
    let g = &GEOM[class];
    let Some(i) = g.cell_at(header - pg.0) else {
        return;
    };
    let (w, b) = (i >> 6, 1u64 << (i & 63));
    if row(pg, g, 3, w).load(Relaxed) & b != 0
        || row(pg, g, 0, w).load(Relaxed) & row(pg, g, 1, w).load(Relaxed) & b == 0
        || row(pg, g, 3, w).fetch_or(b, Relaxed) & b != 0
    {
        return;
    }
    let bytes = g.words as usize * 8;
    sums.live += bytes;
    if is_leaf(cm, all_arrays, header) {
        sums.scanned += bytes;
        sums.cells += 1;
        return;
    }
    cm.stack
        .push(header as u64 | ((g.words as u64) << LEN_SHIFT));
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
    let meta_rows_dropped = cm.sab2 & S2_METAROWS != 0;
    let all_arrays = cm.sab2 & S2_LEAFARRAYS != 0;
    let mut sums = Sums {
        live: 0,
        scanned: 0,
        cells: 0,
    };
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
            sums.scanned += HEADER;
            let words = (entry >> LEN_SHIFT) as usize;
            // SAFETY: a popped cell is allocated until the cycle ends.
            let (ty, flags) = unsafe {
                let cell = &*(header as *const GcHeader);
                (cell.obj_type, cell.gc_flags)
            };
            let object_type = crate::gc_type_is_object!(ty);
            let object = object_type && flags & GC_FLAG_FORWARDED == 0 && words != 0;
            let (given, slots) = if object {
                unsafe { crate::object::shapes::cmark_object_row(header + HEADER) }
            } else {
                (false, 0)
            };
            // R-ROW-ONCE, asked in line: the row most objects name was given to the marker
            // and has its notes. Only an object and an object-meta cell name a row (the first
            // test of `follow_row`): a string, an array or a closure asks for nothing.
            let row_due = if object_type {
                !(object && (rows_given || given))
            } else {
                ty == crate::gc::GC_TYPE_OBJECT_META && !meta_rows_dropped
            };
            if row_due {
                unsafe { follow_row(cm, header) };
            }
            if unsafe { crate::weakref::is_weak_holder_header(header as *mut _) } {
                cm.weak.push(header);
                continue;
            }
            if object {
                sums.cells += 1;
                let bytes = words * 8;
                (cur, end) = slots::object_run(header, slots, header + bytes);
                // The words that are no slot, for the pace: they are among the old bytes of t0.
                sums.scanned += bytes - HEADER - (end - cur);
            } else {
                // The second run of a table is no cell of its own.
                sums.cells += (entry & slots::KEYS == 0) as u64;
                let cell = slots::open(cm, entry);
                (cur, end) = (cell.cur, cell.end);
                sums.scanned += cell.rest;
                budget = budget.saturating_sub(cell.cost);
            }
        }
        let words = ((end - cur) / 8).min(budget);
        let to = cur + words * 8;
        sums.scanned += words * 8;
        budget -= words;
        let cells = sums.cells;
        while cur != to {
            visit(cm, &probe, malloc, load_word(cur), all_arrays, &mut sums);
            cur += 8;
        }
        // A leaf costs its slice what a cell taken off the stack does.
        budget = budget.saturating_sub((sums.cells - cells) as usize);
        if cur != end {
            break false;
        }
    };
    (cm.cur, cm.cur_end) = (cur, end);
    cm.live_bytes += sums.live;
    cm.scanned += sums.scanned;
    cm.cells += sums.cells;
    done
}
