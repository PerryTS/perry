//! Snapshot rule for operations that overwrite or move the words of an
//! existing cell: while a full cycle marks, the old words are in the SATB log
//! before the first write (`satb_log_range`). `satb_droppers` holds the
//! lost-object fixtures of the droppers; these assert the logged words of the
//! bulk operations.

use super::super::barrier::satb::satb_logged_for_tests;
use super::super::*;
use super::support::*;

/// `n` distinct old objects as pointer words.
unsafe fn old_words(n: usize) -> Vec<u64> {
    (0..n)
        .map(|_| ptr_bits(alloc_old_test_object(0).0 as usize))
        .collect()
}

unsafe fn array_of(words: &[u64]) -> *mut crate::array::ArrayHeader {
    let mut arr = crate::array::js_array_alloc(words.len() as u32);
    for &word in words {
        arr = crate::array::js_array_push_f64(arr, f64::from_bits(word));
    }
    arr
}

fn assert_logged(words: &[u64], what: &str) {
    let log = satb_logged_for_tests();
    for (i, word) in words.iter().enumerate() {
        assert!(log.contains(word), "{what}: old word {i} is not in the log");
    }
}

#[test]
fn fill_logs_every_element_it_overwrites() {
    let _guard = GcTestIsolationGuard::new();
    incremental_mark_barrier_disable();
    unsafe {
        let words = old_words(3);
        let arr = array_of(&words);
        crate::array::js_array_fill(arr, 0.0);
        assert!(satb_logged_for_tests().is_empty(), "logged with no cycle");
        let arr = array_of(&words);
        let valid_ptrs = ValidPointerSet::new();
        let _marking = IncrementalMarkBarrierTestGuard::new(&valid_ptrs);
        let arr = crate::array::js_array_fill(arr, 0.0);
        assert_eq!(crate::array::js_array_get_f64(arr, 2), 0.0);
        assert_logged(&words, "fill");
    }
}

#[test]
fn reverse_logs_the_elements_it_swaps() {
    let _guard = GcTestIsolationGuard::new();
    incremental_mark_barrier_disable();
    unsafe {
        let words = old_words(4);
        let arr = array_of(&words);
        let valid_ptrs = ValidPointerSet::new();
        let _marking = IncrementalMarkBarrierTestGuard::new(&valid_ptrs);
        let arr = crate::array::js_array_reverse(arr);
        assert_eq!(crate::array::js_array_get_f64(arr, 0).to_bits(), words[3]);
        assert_logged(&words, "reverse");
    }
}

#[test]
fn splice_logs_the_removed_run_and_the_tail_it_moves() {
    let _guard = GcTestIsolationGuard::new();
    incremental_mark_barrier_disable();
    unsafe {
        let words = old_words(4);
        let arr = array_of(&words);
        let valid_ptrs = ValidPointerSet::new();
        let _marking = IncrementalMarkBarrierTestGuard::new(&valid_ptrs);
        let mut out = arr;
        crate::array::js_array_splice(arr, 0, 1, std::ptr::null(), 0, &mut out);
        assert_eq!((*out).length, 3);
        assert_eq!(crate::array::js_array_get_f64(out, 0).to_bits(), words[1]);
        // words[0] is the removed element; words[1..] moved one slot down.
        assert_logged(&words, "splice");
    }
}

#[test]
fn map_compaction_logs_the_entries_it_moves() {
    let _guard = GcTestIsolationGuard::new();
    incremental_mark_barrier_disable();
    unsafe {
        let words = old_words(16);
        let mut map = crate::map::js_map_alloc(16);
        for (i, &word) in words.iter().enumerate() {
            map = crate::map::js_map_set(map, i as f64, f64::from_bits(word));
        }
        let valid_ptrs = ValidPointerSet::new();
        let _marking = IncrementalMarkBarrierTestGuard::new(&valid_ptrs);
        // The ninth delete leaves 7 live of 16 used: the entries are compacted.
        for i in 0..9 {
            assert_eq!(crate::map::js_map_delete(map, i as f64), 1);
        }
        assert_eq!((*map).used, 7, "premise: the map compacted");
        assert_eq!(crate::map::js_map_get(map, 15.0).to_bits(), words[15]);
        // The survivors' values moved down inside the entries buffer.
        assert_logged(&words[9..], "map compaction");
    }
}

#[test]
fn the_named_delete_step_logs_the_deleted_slot_and_the_run_it_moves() {
    let _guard = GcTestIsolationGuard::new();
    incremental_mark_barrier_disable();
    unsafe {
        let key = |name: &str| crate::string::intern_ascii_literal(name.as_bytes()) as *mut _;
        let names = ["sdrop_a", "sdrop_b", "sdrop_c", "sdrop_d"];
        let words = old_words(4);
        let obj = crate::object::js_object_alloc_null_proto(0, names.len() as u32);
        for (name, &word) in names.iter().zip(&words) {
            crate::object::js_object_set_field_by_name(obj, key(name), f64::from_bits(word));
        }
        let valid_ptrs = ValidPointerSet::new();
        let _marking = IncrementalMarkBarrierTestGuard::new(&valid_ptrs);
        // `delete o.k` with a key the program text names: the shape step.
        assert_eq!(
            crate::object::js_object_delete_named_value(
                f64::from_bits(ptr_bits(obj as usize)),
                key("sdrop_b")
            ),
            1
        );
        assert_eq!(
            crate::object::js_object_get_field_by_name(obj, key("sdrop_d")).bits(),
            words[3]
        );
        // words[1] is the deleted value; words[2] and words[3] moved one slot down.
        assert_logged(&words[1..], "delete step");
    }
}
