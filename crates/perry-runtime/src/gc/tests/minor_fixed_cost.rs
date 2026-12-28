//! #11549 direction 2: the fixed per-minor cost of two tables that a copying
//! minor used to walk whole on every pass.
//!
//! * The intern table (8192 slots) is weak and invalidated before heap changes;
//!   atoms are immortal image leaves. Neither has a root scanner.
//! * The two array-tail transition tables (2 x 8192 slots) are skipped
//!   outright while no entry has ever been published on the thread.
//!
//! The witnesses check reachability, movement and image lifetime. Existing
//! array-tail and small-string controls still check their skip prerequisites.

use super::super::*;
use super::support::*;
use crate::codegen_abi::LayoutWord;

/// Leaves both tables empty however the test exits, including by the
/// expected panic of a negative-control test.
struct ClearTablesOnDrop;

impl Drop for ClearTablesOnDrop {
    fn drop(&mut self) {
        crate::string::test_clear_intern_table();
        crate::object::array_tail_transition::test_clear();
    }
}

fn fnv(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Weak runtime entries release old strings on full sweep as well.
#[test]
fn weak_intern_does_not_keep_an_old_string_alive() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _clear = ClearTablesOnDrop;
    let bytes = b"minor-fixed-cost-old-weak-intern";
    let hash = fnv(bytes);
    let old = crate::arena::arena_alloc_gc_old(64, 8, GC_TYPE_STRING) as *mut crate::StringHeader;
    unsafe {
        crate::string::test_init_string_bytes(old, bytes);
    }
    crate::string::js_string_intern(old, hash);
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
    assert_eq!(crate::string::test_intern_slot_ptr(hash), 0);
    // The classifier accepts any plausible header; ask the exact oracle.
    assert!(!heap_objects().contains(&(old as usize)));
}

/// Negative control for the array-tail skip: an entry published without arming
/// `array_tail_occupied` is caught where the skip relies on the flag.
#[test]
#[should_panic(expected = "without arming the flag first")]
fn array_tail_publish_without_arming_is_caught() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _clear = ClearTablesOnDrop;
    crate::object::array_tail_transition::test_clear();
    crate::object::array_tail_transition::test_publish_without_arming(LayoutWord(3));
    crate::object::array_tail_transition::test_prune();
}

/// The skip's positive half: with nothing published the scan and the prune
/// visit nothing, and once the production writer has armed the flag they walk
/// the tables again.
#[test]
fn array_tail_tables_are_skipped_only_while_unarmed() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _clear = ClearTablesOnDrop;
    crate::object::array_tail_transition::test_clear();
    assert!(!crate::object::array_tail_transition::test_tables_may_hold_entries());
    let _ = gc_collect_minor();
    assert!(!crate::object::array_tail_transition::test_tables_may_hold_entries());
    crate::object::array_tail_transition::test_arm_and_publish(LayoutWord(3));
    assert!(crate::object::array_tail_transition::test_tables_may_hold_entries());
    crate::object::array_tail_transition::test_clear();
}

/// The small-int cache is skipped by a minor outright. Its
/// real entries (longlived, pinned) satisfy the skip's precondition.
#[test]
fn small_string_caches_hold_only_pinned_non_young_strings() {
    let _guard = CopyingNurseryTestGuard::new(0);
    // Fill a few entries through the production writers.
    let _ = crate::string::js_number_to_string(7.0);
    let _ = crate::string::js_number_to_string(200.0);
    let _ = gc_collect_minor();
    crate::string::debug_assert_small_string_caches_not_minor_relevant();
}

/// Negative control: a writer that publishes a young string into the cache breaks
/// the precondition of the minor skip, and the check says so.
#[test]
#[should_panic(expected = "not a pinned non-young string")]
fn small_int_cache_writer_publishing_a_young_string_is_caught() {
    let _guard = CopyingNurseryTestGuard::new(0);
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            crate::string::test_write_small_int_cache_slot(255, std::ptr::null_mut());
        }
    }
    let _restore = Restore;
    let young = young_leaf() as *mut crate::StringHeader;
    crate::string::test_write_small_int_cache_slot(255, young);
    crate::string::debug_assert_small_string_caches_not_minor_relevant();
}
