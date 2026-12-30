//! `HeldList` with a scan that reads no stack word and no register, which is
//! what the collector of a wasm program sees of a runtime function. The
//! controls hold the same values the way the list must not: the value of
//! `PlainWords` lies on the Rust heap and nothing names it.

use super::*;
use crate::gc::testing::{collect_rooted_only, collections};

/// A new object as a boxed word, and its address hidden from any scan.
#[inline(never)]
fn object() -> (u64, usize) {
    let object = crate::object::js_object_alloc(0, 1);
    let word = crate::value::js_nanbox_pointer(object as i64).to_bits();
    (word, !(object as usize))
}

fn alive(hidden: usize) -> bool {
    crate::gc::mark::heap_objects().contains(&!hidden)
}

/// Collect twice; the collections must have run.
fn collect() {
    let before = collections();
    collect_rooted_only(2);
    assert!(collections() >= before + 2, "no collection ran");
}

fn linked() -> usize {
    let mut count = 0;
    let mut next = NEWEST.with(Cell::get);
    while let Some(node) = next {
        count += 1;
        next = unsafe { node.as_ref() }.older;
    }
    count
}

#[inline(never)]
fn filled(count: usize, at: &mut Vec<usize>) -> HeldList {
    let mut list = HeldList::new();
    for _ in 0..count {
        let (word, hidden) = object();
        list.push(word);
        at.push(hidden);
    }
    list
}

#[test]
fn a_list_roots_its_words_while_it_grows_moves_and_shrinks() {
    crate::pheap::scan::test_blind_scan();
    let mut at = Vec::new();
    // Returned out of the function (and scope) that made it.
    let mut list = {
        let _scope = crate::gc::RuntimeHandleScope::new();
        filled(3, &mut at)
    };
    collect();
    assert!(at.iter().all(|&a| alive(a)), "returned");
    // Its buffer is reallocated many times, with collections between.
    for _ in 0..4 {
        for _ in 0..20 {
            let (word, hidden) = object();
            list.push(word);
            at.push(hidden);
        }
        collect();
        assert!(at.iter().all(|&a| alive(a)), "grown");
    }
    // The owner moves to the Rust heap and into another function.
    let moved = Box::new(list);
    collect();
    assert!(at.iter().all(|&a| alive(a)), "moved");
    let mut list = *moved;
    assert!(list.pop().is_some());
    list.truncate(1);
    collect();
    assert!(alive(at[0]) && !at[1..].iter().any(|&a| alive(a)), "cut");
    drop(list);
    collect();
    assert!(!alive(at[0]), "a dropped list roots nothing");
}

/// The red control: the same words in a plain `Vec` are lost, so the test
/// above would see a list that is not visited.
#[test]
fn the_same_words_in_a_plain_vec_are_lost() {
    crate::pheap::scan::test_blind_scan();
    let mut at = Vec::new();
    let plain: Vec<u64> = filled(3, &mut at).to_vec();
    collect();
    assert_eq!(plain.len(), 3);
    assert!(!at.iter().any(|&a| alive(a)));
}

#[test]
fn a_lent_buffer_is_read_at_the_collection() {
    crate::pheap::scan::test_blind_scan();
    let buffer: Vec<Cell<u64>> = (0..2)
        .map(|_| Cell::new(crate::value::TAG_UNDEFINED))
        .collect();
    let list = unsafe { HeldList::over(buffer.as_ptr().cast(), buffer.len()) };
    let (word, hidden) = object();
    buffer[1].set(word);
    collect();
    assert!(alive(hidden));
    drop(list);
    collect();
    assert!(!alive(hidden));
}

#[test]
fn lists_die_in_any_order() {
    crate::pheap::scan::test_blind_scan();
    let base = linked();
    let mut at = Vec::new();
    let mut lists: Vec<_> = (0..5).map(|_| Some(filled(1, &mut at))).collect();
    for (dropped, left) in [(2, 4), (4, 3), (0, 2), (1, 1), (3, 0)] {
        lists[dropped] = None;
        assert_eq!(linked(), base + left);
        collect();
        for (list, &a) in lists.iter().zip(&at) {
            assert_eq!(list.is_some(), alive(a));
        }
    }
}

/// A throw abandons lists without dropping them. The landing pad's checkpoint
/// unlinks those and keeps the ones of the catching activation.
#[test]
#[cfg(not(windows))]
fn a_landing_pad_unlinks_the_lists_a_throw_abandoned() {
    use crate::exception::wasm::{js_wasm_eh_checkpoint_save, js_wasm_eh_pad_enter};
    let _lock = crate::gc::global_side_table_test_lock();
    // The lock keeps the thread bare, and the scanner that visits the lists is
    // registered at its start.
    crate::gc::initialize_runtime_fixture();
    crate::pheap::scan::test_blind_scan();
    let base = linked();
    let mut at = Vec::new();
    let mut kept = filled(1, &mut at);
    let mut checkpoint = perry_abi::WasmEhCheckpoint::default();
    unsafe { js_wasm_eh_checkpoint_save(&mut checkpoint) };
    for round in 0..3 {
        let abandoned = std::mem::ManuallyDrop::new(filled(2, &mut at));
        // An older list may still grow after the handler scope was entered.
        let (word, hidden) = object();
        kept.push(word);
        at.push(hidden);
        assert_eq!(linked(), base + 2);
        unsafe { js_wasm_eh_pad_enter(&checkpoint) };
        assert_eq!(linked(), base + 1);
        collect();
        assert!(alive(at[0]) && alive(hidden), "the older list is a root");
        assert!(!alive(at[1 + 3 * round]) && !alive(at[2 + 3 * round]));
        // An owner that is dropped after all does no harm.
        if round == 0 {
            drop(std::mem::ManuallyDrop::into_inner(abandoned));
            assert_eq!(linked(), base + 1);
        }
    }
}
