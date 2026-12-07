//! GCCONC slice 2: an arena object's mark is its block's mark bit, never its
//! header's `GC_FLAG_MARKED`.
//!
//! A rooted old array holds strings with dead neighbours between them. After a
//! full, every held string survives, no arena header carries the header mark,
//! and the sweep left no mark bit set. The sabotaged twin skips one mark-bit set
//! (`arena::mark_sabotage`): the object whose bit was skipped is reached by the
//! trace but reads unmarked at the sweep, so it is swept while reachable, and
//! the survivor count says so.

use super::super::*;
use super::support::*;

/// Returns `(survivors among holder + held, holder + held, header marks seen,
/// mark bits left set)`.
fn collect(sabotaged: bool) -> (usize, usize, usize, usize) {
    std::thread::spawn(move || {
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        unsafe {
            let (holder, elements) = alloc_old_test_array(64);
            let mut root = ptr_bits(holder as usize);
            js_gc_register_global_root(&mut root as *mut u64 as i64);
            let mut held = vec![holder as usize];
            for i in 0..64usize {
                let user = crate::arena::arena_alloc_gc_old(24 + i, 8, GC_TYPE_STRING) as usize;
                *elements.add(i) = string_bits(user);
                held.push(user);
                crate::arena::arena_alloc_gc_old(24, 8, GC_TYPE_STRING);
            }
            if sabotaged {
                crate::arena::mark_sabotage::arm(1);
            }
            let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(
                GcTriggerKind::OldGenBytes,
            ));
            crate::arena::mark_sabotage::arm(0);
            let headers: Vec<*mut GcHeader> = held
                .iter()
                .map(|&u| header_from_user_ptr(u as *const u8) as *mut GcHeader)
                .collect();
            let survived = headers
                .iter()
                .filter(|&&h| matches!((*h).obj_type, GC_TYPE_STRING | GC_TYPE_ARRAY))
                .count();
            let header_marks = headers
                .iter()
                .filter(|&&h| crate::gc::mark_state::is_marked(h))
                .count();
            let bits_left = headers
                .iter()
                .map(|&h| crate::arena::MarkBits::of(h as usize))
                .map(|b| b.count())
                .max()
                .unwrap_or(0);
            (survived, held.len(), header_marks, bits_left)
        }
    })
    .join()
    .expect("mark-bit test thread must not panic")
}

#[test]
fn arena_marks_live_in_the_block_bitmap_and_the_sweep_clears_them() {
    let (survived, held, header_marks, bits_left) = collect(false);
    assert_eq!(survived, held, "every reachable object must survive");
    assert_eq!(header_marks, 0, "no arena header carries GC_FLAG_MARKED");
    assert_eq!(bits_left, 0, "the sweep leaves no mark bit set");
}

#[test]
fn sabotaged_skipped_mark_bit_sweeps_a_reachable_object() {
    let (survived, held, _, _) = collect(true);
    assert!(
        survived < held,
        "a reached object whose mark bit was not set must be swept ({survived}/{held} survived)"
    );
}
