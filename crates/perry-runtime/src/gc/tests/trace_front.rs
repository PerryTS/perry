//! The trace's work list holds what waits, not what was traced (`gc::trace_list`).
use super::super::trace_list::{CELLS, counts};
use super::super::*;
use super::support::*;

const N: usize = 40 * CELLS;

/// Trace from `root` alone: the cells taken and the most blocks the list held.
fn trace(root: usize, keep: bool) -> (usize, usize) {
    let valid = ValidPointerSet::new();
    let mut taken = 0;
    let peak = counts::peak_of(keep, || {
        let mut list = TraceList::new();
        let header = unsafe { header_from_user_ptr(root as *const u8) };
        unsafe { crate::gc::mark_state::set_marked(header) };
        list.push(header);
        while !list.is_empty() {
            taken += drain_trace_worklist_step_remembering::<{ cfg!(test) }>(
                &mut list,
                &valid,
                false,
                usize::MAX,
                None,
            );
        }
    });
    (taken, peak)
}

/// An object whose fields name `children`.
fn parent_of(children: &[usize]) -> usize {
    let (object, fields) = unsafe { alloc_nursery_test_object(children.len() as u32) };
    for (i, &child) in children.iter().enumerate() {
        unsafe { *fields.add(i) = ptr_bits(child) };
    }
    object as usize
}

/// A list of `N` cells: one waits at a time.
fn list_of_cells() -> usize {
    (0..N).fold(parent_of(&[]), |next, _| parent_of(&[next]))
}

#[test]
fn a_linked_list_is_traced_in_one_block() {
    for (keep, blocks) in [(false, 1..2), (true, N / CELLS..N / CELLS + 2)] {
        let _isolation = GcTestIsolationGuard::new();
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let (taken, peak) = trace(list_of_cells(), keep);
        assert_eq!(taken, N + 1);
        assert!(blocks.contains(&peak), "kept: {keep}, {peak} blocks");
    }
}

/// `WIDE` children wait at once, and each has a list of its own behind it: the front stays
/// `WIDE` cells wide while many times as many are traced.
#[test]
fn a_wide_graph_is_traced_in_the_blocks_of_its_front() {
    const WIDE: usize = 4 * CELLS;
    const DEEP: usize = 10;
    let front = WIDE.div_ceil(CELLS) + 1;
    for (keep, blocks) in [
        (false, 1..front + 1),
        (true, WIDE * DEEP / CELLS..usize::MAX),
    ] {
        let _isolation = GcTestIsolationGuard::new();
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let lists: Vec<usize> = (0..WIDE)
            .map(|_| (1..DEEP).fold(parent_of(&[]), |next, _| parent_of(&[next])))
            .collect();
        let groups: Vec<usize> = lists.chunks(100).map(parent_of).collect();
        let (taken, peak) = trace(parent_of(&groups), keep);
        assert_eq!(taken, WIDE * DEEP + groups.len() + 1);
        assert!(blocks.contains(&peak), "kept: {keep}, {peak} blocks");
    }
}
