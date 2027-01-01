//! The words of a cell the marker takes (R-SLOTS): its SLOTS, the words the exact trace takes
//! its references from (`gc/layout_slot_visit.rs`), and no other word of it.
//!
//! What else lies in a cell may name one too: an entry behind the length of an overflow
//! table, the padding of a Rust struct, the words between the last slot and the end of the
//! size class hold what the memory held before, and with a handle provider every small
//! number is an id. Each would keep a dead cell, and what that names, from cycle to cycle.
//!
//! INVARIANT: when the marker is done with a cell, every reference the cell held at t0 is
//! marked. [`open`] takes the bounds once, when the cell comes off the stack. That is enough:
//! a slot of t0 has its word still, or the store that replaced it logged it; and whoever
//! takes a slot out of the bounds (a shorter array, a store that is retired, an entry that
//! is deleted, a state that is forgotten) logs its word first. A slot added since was
//! reachable at t0 from elsewhere, or logged, or names a cell born since.
//!
//! A run of slots is left to the word loop, which may stop inside it; the other slots are
//! visited at once and paid for as words. Objects, arrays and overflow tables, whose runs
//! have no bound in the program text, are opened here; every other kind by its descriptors
//! ([`crate::gc::cmark_cell_slots`]).
//!
//! A snapshot of AsyncLocalStorage and the state of an async resource keep references in a
//! Rust vector (`gc::GcSlotPlace::Outside`). The vector is complete before its cell is born
//! and taken out without an allocation, so no slice meets it half done: a slice runs on the
//! program's thread, inside an allocation. A marker on another thread has to leave these
//! cells to the program's.

use super::*;
use crate::gc::{CellSlots, GC_FLAG_FORWARDED, GcHeader};

/// Bit 0 of an entry of the marker's stack: the keys column of the overflow table at the
/// header, the second run of that cell. Such an entry carries no words above the address.
pub(super) const KEYS: u64 = 1;

/// A cell taken off the stack.
pub(super) struct Open {
    /// The run of slots for the word loop.
    pub cur: usize,
    pub end: usize,
    /// The bytes of the cell behind its header that no run holds. They count as scanned,
    /// for the pace: they are among the old bytes of t0.
    pub rest: usize,
    /// The slots visited already.
    pub cost: usize,
}

type Run = (usize, usize);
const FIRST_FIELD: usize = HEADER + std::mem::size_of::<crate::object::ObjectHeader>();
const META: usize = HEADER + std::mem::offset_of!(crate::object::ObjectHeader, meta);
// The metadata edge and the fields are one run.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(META + 8 == FIRST_FIELD);

/// # Safety
/// `header` is an allocated cell of this heap.
#[inline(always)]
unsafe fn head<'a>(header: usize) -> &'a GcHeader {
    &*(header as *const GcHeader)
}

/// The run of an object that is not forwarded, whose shape gives it `slots` fields.
#[inline(always)]
pub(super) fn object_run(header: usize, slots: usize, stop: usize) -> Run {
    (header + META, (header + FIRST_FIELD + slots * 8).min(stop))
}

/// The slots of the cell of `entry`: one run, and the others visited.
#[inline(never)]
pub(super) fn open(cm: &mut Cm, entry: u64) -> Open {
    let header = pushed_header(entry);
    let first = header + HEADER;
    let stop = match (entry >> LEN_SHIFT) as usize {
        0 => extent(cm, header).max(first),
        words => header + words * 8,
    };
    let empty = (stop, stop);
    let (mut other, mut cost) = (0, 0);
    // SAFETY: a popped cell is allocated until the cycle ends.
    let (ty, flags, size) = unsafe {
        let cell = head(header);
        (cell.obj_type, cell.gc_flags, cell.size as usize)
    };
    let run = if entry & KEYS != 0 {
        // Read again: a table that got shorter since logged what it lost.
        let keys = unsafe { crate::object::overflow::cmark_columns(first).1 };
        let run = (keys.0, keys.1.min(stop));
        let run = widened(cm, header, run, stop);
        // The table's other bytes were counted with its values.
        return Open {
            cur: run.0,
            end: run.1,
            rest: 0,
            cost: 0,
        };
    } else if holds_no_reference(cm, header) {
        empty
    } else if flags & GC_FLAG_FORWARDED != 0 {
        cost = 2;
        grown(cm, ty, header, size)
    } else if crate::gc_type_is_object!(ty) {
        let slots = unsafe { crate::object::shapes::cmark_object_row(first) }.1;
        object_run(header, slots, stop)
    } else if crate::gc_type_is_array!(ty) {
        cost = 1;
        array(cm, header).unwrap_or(empty)
    } else if ty == crate::gc::GC_TYPE_OVERFLOW {
        let (values, keys) = unsafe { crate::object::overflow::cmark_columns(first) };
        if keys.0 != keys.1 {
            cm.stack.push(header as u64 | KEYS);
            // What the pop of that entry counts is no second header.
            other = keys.1 - keys.0 + HEADER;
        }
        values
    } else {
        one_by_one(cm, ty, header, &mut cost).unwrap_or(empty)
    };
    let run = widened(cm, header, (run.0, run.1.min(stop)), stop);
    Open {
        cur: run.0,
        end: run.1,
        rest: (stop - first).saturating_sub(run.1 - run.0 + other),
        cost,
    }
}

/// An array that grew: its first word names the array it is now. The elements moved to a
/// cell born in the cycle, which is never read, so they are read here, in the store it
/// had: the bounds went with the first word, but the store ends with the cell's size, and
/// what no element filled holds a hole.
fn grown(cm: &mut Cm, ty: u8, header: usize, size: usize) -> Run {
    let first = header + HEADER;
    visit_word(cm, load_word(first));
    let end = header + (size & !7);
    if !crate::gc_type_is_array!(ty) {
        return (first + 8, end);
    }
    if cm.sab & SAB_GROWNWORDS != 0 {
        return (end, end);
    }
    let named = std::mem::offset_of!(crate::array::ArrayHeader, named);
    visit_word(cm, load_word(first + named));
    (
        first + std::mem::size_of::<crate::array::ArrayHeader>(),
        end,
    )
}

fn array(cm: &mut Cm, header: usize) -> Option<Run> {
    let array = (header + HEADER) as *mut crate::array::ArrayHeader;
    // SAFETY: a live array that is not forwarded.
    unsafe {
        let layout = head(header)._reserved;
        // The exact trace takes nothing from an array it has no range for.
        let range = crate::array::gc_element_slot_range(array)?;
        let named = (*array).named;
        if !named.is_null() {
            visit_word(cm, named as u64);
        }
        if layout & crate::gc::GC_ARRAY_KEY_ATTRS != 0 {
            visit_word(cm, *crate::array::key_attrs_slot(array));
        }
        // Numbers: the exact trace asks them for handle ids, and only if there are any.
        if !cm.ids_on
            && layout & crate::gc::GC_LAYOUT_STATE_MASK == crate::gc::GC_LAYOUT_POINTER_FREE
        {
            return None;
        }
        Some(range.span())
    }
}

/// Any other kind, by its descriptors: the first run is left to the loop.
#[inline(never)]
fn one_by_one(cm: &mut Cm, ty: u8, header: usize, cost: &mut usize) -> Option<Run> {
    if cm.sab2 & S2_OUTSIDEWORDS != 0 && crate::gc::gc_type_has_outside_slots(ty) {
        return None;
    }
    let mut sink = CellSink::Mark {
        cm,
        run: None,
        cost: 0,
    };
    // SAFETY: a popped cell, on its thread.
    unsafe { crate::gc::cmark_cell_slots(header, &mut sink) };
    if let CellSink::Mark {
        run, cost: words, ..
    } = sink
    {
        *cost += words;
        return run;
    }
    None
}

/// Who takes the slots of a cell ([`crate::gc::cmark_cell_slots`]).
pub(crate) enum CellSink<'a> {
    /// The marker: the first run is left to its loop, the other words are visited and counted.
    Mark {
        cm: &'a mut Cm,
        run: Option<Run>,
        cost: usize,
    },
    /// The detector's list: a slot, and whether it holds a reference ([`check::decide`]).
    Decide(&'a mut Vec<(usize, bool)>),
    /// The t0 copy of the check: a slot and its word ([`copy`]).
    Copy(&'a mut Vec<(usize, u64)>),
}

impl CellSink<'_> {
    #[inline]
    pub(crate) fn take(&mut self, slots: CellSlots) {
        match self {
            CellSink::Mark { cm, run, cost } => {
                let (first, count) = match slots {
                    CellSlots::One(_, word) => {
                        *cost += 1;
                        return visit_word(cm, word);
                    }
                    CellSlots::Run(first, count) => (first, count),
                    CellSlots::Numbers(first, count) if cm.ids_on => (first, count),
                    CellSlots::Numbers(..) => return,
                };
                if run.is_none() {
                    *run = Some((first, first + count * 8));
                    return;
                }
                *cost += count;
                (0..count).for_each(|i| visit_word(cm, load_word(first + i * 8)));
            }
            CellSink::Decide(list) => match slots {
                CellSlots::One(slot, _) => list.push((slot, true)),
                CellSlots::Run(first, n) => list.extend((0..n).map(|i| (first + i * 8, true))),
                CellSlots::Numbers(first, n) => list.extend((0..n).map(|i| (first + i * 8, false))),
            },
            CellSink::Copy(list) => match slots {
                CellSlots::One(slot, word) => list.push((slot, word)),
                CellSlots::Run(first, n) => list.extend(
                    (0..n)
                        .map(|i| first + i * 8)
                        .map(|slot| (slot, load_word(slot))),
                ),
                CellSlots::Numbers(..) => {}
            },
        }
    }
}

/// The sabotage words of R-SLOTS, and the detector's list of what is a slot.
#[inline(always)]
fn widened(cm: &mut Cm, header: usize, run: Run, stop: usize) -> Run {
    if cm.check != 0 {
        check::decide(cm, header, run);
    }
    if cm.sab2 & S2_SLOTWORDS == 0 {
        return run;
    }
    more(cm, header, run, stop)
}
#[cold]
#[inline(never)]
fn more(cm: &Cm, header: usize, (mut cur, mut end): Run, stop: usize) -> Run {
    let ty = type_of(header);
    let first = header + HEADER;
    if cm.sab2 & S2_OVERFLOWALL != 0 && ty == crate::gc::GC_TYPE_OVERFLOW {
        end = cur
            + unsafe { (*(first as *const crate::object::overflow::Table)).capacity } as usize * 8;
    }
    let runs = crate::gc_type_is_object!(ty)
        || crate::gc_type_is_array!(ty)
        || ty == crate::gc::GC_TYPE_OVERFLOW;
    if cm.sab2 & S2_PADDINGWORDS != 0 && !runs {
        (cur, end) = (first, stop);
    }
    if cm.sab2 & S2_COUNTWORDS != 0 {
        // A cell without a run: to its size.
        if cur == end {
            let size = unsafe { head(header) }.size as usize;
            end = (header + (size & !7)).min(stop);
        }
        cur = first;
    }
    if cm.sab2 & S2_CLASSTAIL != 0 {
        cur = cur.min(header + (unsafe { head(header) }.size as usize & !7));
        end = stop;
    }
    (cur, end)
}

/// The slots of the cell at `header` and their words, for the t0 copy of the check: what
/// the marker owes. Of an array that grew, the words [`open`] reads.
pub(super) fn copy(header: usize, list: &mut Vec<(usize, u64)>) {
    // SAFETY: an allocated cell of this heap, on its thread.
    let cell = unsafe { head(header) };
    if cell.gc_flags & GC_FLAG_FORWARDED != 0 {
        let end = header + (cell.size as usize & !7);
        list.extend(
            (header + HEADER..end)
                .step_by(8)
                .map(|slot| (slot, load_word(slot))),
        );
        return;
    }
    unsafe { crate::gc::cmark_cell_slots(header, &mut CellSink::Copy(list)) };
}
