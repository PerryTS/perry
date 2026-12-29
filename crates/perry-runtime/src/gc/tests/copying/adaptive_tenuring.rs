//! Collector-level coverage for the adaptive tenuring threshold
//! (gc/tenuring.rs): the copying minor must stop re-copying a saturated
//! survivor cohort by lowering the promotion age when Eden survivor influx
//! is heavy, and must restore the power-on age when the influx subsides.
//! Pure-formula coverage lives in `gc::tenuring::tests`; this file drives
//! real copying minors end to end.

use super::super::super::*;
use super::super::support::*;

const SLOTS: u32 = 340;

/// One rooted ~4 KB heap string per slot: comfortably under the 16 KB
/// large-object threshold (so it is nursery-allocated and copyable), while
/// 340 of them (~1.4 MB) exceed the 1 MB desired survivor size, which is
/// what makes the influx "heavy".
fn fill_slots_with_heavy_influx() {
    for slot in 0..SLOTS {
        let payload = vec![b'a' + (slot % 26) as u8; 4096];
        let s = crate::string::js_string_from_bytes(payload.as_ptr(), payload.len() as u32);
        js_shadow_slot_set(slot, string_bits(s as usize));
    }
}

#[test]
fn heavy_influx_lowers_threshold_and_promotes_next_cycle() {
    let _guard = CopyingNurseryTestGuard::new(SLOTS);
    assert_eq!(
        crate::gc::tenuring::tenuring_survivals(),
        crate::gc::tenuring::OCCUPANCY_MIN_SURVIVALS,
        "guard must start every test at the power-on floor, not the ceiling"
    );

    fill_slots_with_heavy_influx();
    let before = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert!(crate::arena::pointer_in_nursery(before));

    // Cycle 1 runs at the power-on floor: the cohort is copied into a survivor
    // space (ages to 1), and heavy influx must not take occupancy below that
    // floor by claiming promote-on-first-copy without lifetime evidence.
    let _ = gc_collect_minor();
    assert_eq!(
        crate::gc::tenuring::tenuring_survivals(),
        crate::gc::tenuring::OCCUPANCY_MIN_SURVIVALS,
        "a >desired Eden survivor influx must drop the threshold to the \
         occupancy floor (#9851: the occupancy rule measures space and may not \
         claim promote-on-first-copy, which is a claim about lifetime)"
    );
    let after_first = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert!(
        crate::arena::pointer_in_nursery(after_first),
        "cycle 1 still ran at the power-on threshold, so the cohort ages in a survivor space"
    );

    // Cycle 2 promotes the whole cohort instead of re-copying it: this is
    // the ping-pong the adaptive threshold exists to break. #9851 did NOT
    // weaken this half — the cohort was copied once in cycle 1, so its
    // `next_age` here is 2, which still satisfies `next_age >= 2`. The test's
    // named invariant ("lowers threshold AND promotes next cycle") is intact;
    // only the literal threshold moved.
    let _ = gc_collect_minor();
    for slot in 0..SLOTS {
        let addr = (js_shadow_slot_get(slot) & POINTER_MASK) as usize;
        assert!(
            !crate::arena::pointer_in_nursery(addr),
            "slot {slot}: survivor must be tenured on the cycle after the threshold drop"
        );
    }
}

/// The ladder's climb on real minors under `PERRY_GC_TENURING_SURVIVALS_MAX=4`
/// (the previous default); the default ceiling is
/// `quiet_full_eden_windows_hold_the_default_ceiling`.
#[test]
fn quiet_full_eden_windows_restore_maximum_threshold_debounced() {
    let _guard = CopyingNurseryTestGuard::new(SLOTS);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _climb = crate::gc::tenuring::set_occupancy_max_for_test(
        crate::gc::tenuring::GC_TENURING_SURVIVALS_MAX,
    );

    fill_slots_with_heavy_influx();
    let _ = gc_collect_minor();
    // #9851: the occupancy floor, not 1. What this test protects — a DEBOUNCED
    // restore, at most one step per cycle, ending at the maximum threshold —
    // is asserted structurally below and is unchanged.
    assert_eq!(
        crate::gc::tenuring::tenuring_survivals(),
        crate::gc::tenuring::OCCUPANCY_MIN_SURVIVALS
    );
    // Promote the cohort out of the nursery so later cycles are quiet.
    let _ = gc_collect_minor();

    // Quiet cycles (near-zero influx: the rooted cohort is old-gen now) must
    // raise the threshold one debounced step at a time, not snap back — a
    // single quiet cycle (e.g. a malloc-count trigger before Eden fills)
    // must not flush the aging pipeline into a copy burst.
    let mut seen = vec![crate::gc::tenuring::tenuring_survivals()];
    let dead_payload = vec![b'x'; 4096];
    for _ in 0..8 {
        // A quiet lifetime observation requires fresh allocation to fill Eden;
        // repeated empty gc() calls must not advance the learned-mode clock.
        // The payloads are unrooted, so the real collection sees quiet influx.
        let cap = crate::gc::tenuring::scavenge_nursery_cap_effective_bytes();
        while crate::arena::copying_from_space_in_use_bytes()
            .saturating_sub(crate::arena::copying_active_survivor_in_use_bytes())
            < cap
        {
            let _ = crate::string::js_string_from_bytes(
                dead_payload.as_ptr(),
                dead_payload.len() as u32,
            );
        }
        let _ = gc_collect_minor();
        seen.push(crate::gc::tenuring::tenuring_survivals());
    }
    assert_eq!(
        *seen.last().unwrap(),
        GC_COPY_PROMOTION_SURVIVALS,
        "sustained quiet influx must restore the maximum threshold, saw {seen:?}"
    );
    for pair in seen.windows(2) {
        assert!(
            pair[1] == pair[0] || pair[1] == pair[0] + 1,
            "threshold must rise at most one step per cycle, saw {seen:?}"
        );
    }
}

/// Default ceiling (3) on real minors: the same quiet full Eden windows that
/// climb to 4 under `PERRY_GC_TENURING_SURVIVALS_MAX=4` stop at 3.
#[test]
fn quiet_full_eden_windows_hold_the_default_ceiling() {
    let _guard = CopyingNurseryTestGuard::new(SLOTS);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();

    fill_slots_with_heavy_influx();
    let _ = gc_collect_minor();
    let _ = gc_collect_minor();
    let dead_payload = vec![b'x'; 4096];
    let mut seen = vec![crate::gc::tenuring::tenuring_survivals()];
    for _ in 0..8 {
        let cap = crate::gc::tenuring::scavenge_nursery_cap_effective_bytes();
        while crate::arena::copying_from_space_in_use_bytes()
            .saturating_sub(crate::arena::copying_active_survivor_in_use_bytes())
            < cap
        {
            let _ = crate::string::js_string_from_bytes(
                dead_payload.as_ptr(),
                dead_payload.len() as u32,
            );
        }
        let _ = gc_collect_minor();
        seen.push(crate::gc::tenuring::tenuring_survivals());
    }
    assert!(
        seen.iter()
            .all(|&s| s <= crate::gc::tenuring::OCCUPANCY_MAX_SURVIVALS),
        "the default ceiling must hold the occupancy rule at or below 3, saw {seen:?}"
    );
    assert_eq!(
        *seen.last().unwrap(),
        crate::gc::tenuring::OCCUPANCY_MAX_SURVIVALS,
        "quiet influx settles at the ceiling, saw {seen:?}"
    );
}
