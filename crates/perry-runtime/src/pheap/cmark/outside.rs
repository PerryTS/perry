//! Cells whose references do not all lie in their own words (R-WORDS).
//!
//! INVARIANT: when the marker is done with a cell, every reference the cell held at t0 is
//! marked. The word loop gives that for a cell that holds its references in its words. A
//! snapshot of AsyncLocalStorage and the state of an async resource keep theirs in a Rust
//! vector (`gc::GcSlotPlace::Outside`): for those the marker takes the slots from the
//! descriptor walk every stop uses, all of them when the cell comes off the stack.
//!
//! Why that is enough, by when the program touches the vector:
//! - before the marker reads the cell: what is taken out is logged first
//!   (`async_hooks::resource_state::forget`), and the drop of the cell itself is logged by
//!   the slot that named it. Its memory stays until the end of the cycle, so the vector is
//!   still there when the marker comes;
//! - while it reads: it cannot. A slice runs on the program's thread, inside an allocation,
//!   and the vector is complete before its cell is born and taken out without one. A
//!   marker on another thread has to leave these cells to the program's;
//! - after it has read: a store put in then was reachable at t0 from elsewhere, or logged,
//!   or born since, as for any slot;
//! - a cell born during the cycle is marked and never read, by the same argument.

use super::*;

/// The marker's visit of every slot of `header`. Returns their number, which the slice
/// pays for: it is no part of `scanned`, the share of the old bytes of t0.
#[inline(never)]
pub(super) fn visit_slots(cm: &mut Cm, header: usize) -> usize {
    let mut slots = 0;
    if cm.sab2 & S2_OUTSIDEWORDS == 0 {
        for_each(header, &mut |word| {
            slots += 1;
            visit_word(cm, word);
        });
    }
    slots
}

/// The words of the slots of `header`, if some lie outside the cell. A cell without a
/// header word is none (a free slot of the t0 copy's walk is never named).
pub(super) fn for_each(header: usize, visit: &mut dyn FnMut(u64)) {
    if crate::gc::gc_type_has_outside_slots(type_of(header)) {
        // SAFETY: an allocated cell of this heap, on its thread.
        unsafe { crate::gc::cmark_slot_words(header, visit) };
    }
}
