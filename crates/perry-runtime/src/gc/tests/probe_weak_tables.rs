//! A capped bounded probe leaves no weak table to the untraced retry.

use super::super::copying::bounded_probe_sabotage;
use super::super::promote_in_place::{
    InPlacePromotionTestGuard, bounded_probes_capped, untraced_promotion_cycles,
};
use super::super::*;
use super::support::*;

const NUMBER: u64 = 0x4045_0000_0000_0000; // 42.0

#[derive(Debug)]
struct ProbedMap {
    /// After the untraced promotion the map's value carries a mark bit.
    value_marked: bool,
    /// The full keeps the value of the live key, and its child.
    value_kept: bool,
    child_kept: bool,
}

/// A rooted young WeakMap with one live key. Its value is young and names an
/// old object. Beside it a live chain takes the bounded
/// probe to its cap, so the cohort is promoted untraced; then a full runs.
fn map_through_a_capped_probe(sabotage: u8) -> ProbedMap {
    let _guard = CopyingNurseryTestGuard::new(4);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _promote = InPlacePromotionTestGuard::untraced();
    let _sabotage = bounded_probe_sabotage::Guard::arm(sabotage);
    unsafe {
        let map = crate::weakref::js_weakmap_new();
        js_shadow_slot_set(1, ptr_bits(map as usize));
        let (key, key_fields) = alloc_nursery_test_object(1);
        key_fields.write(NUMBER);
        js_shadow_slot_set(2, ptr_bits(key as usize));
        let (child, child_fields) = alloc_old_test_object(1);
        child_fields.write(NUMBER);
        let (value, value_fields) = alloc_nursery_test_object(1);
        value_fields.write(ptr_bits(child as usize));
        js_shadow_slot_set(3, ptr_bits(value as usize));
        let _ = crate::weakref::js_weakmap_set(
            f64::from_bits(js_shadow_slot_get(1)),
            f64::from_bits(js_shadow_slot_get(2)),
            f64::from_bits(js_shadow_slot_get(3)),
        );
        js_shadow_slot_set(3, 0);
        let mut head = crate::value::TAG_UNDEFINED;
        for _ in 0..20_000 {
            let (link, link_fields) = alloc_nursery_test_object(1);
            link_fields.write(head);
            head = ptr_bits(link as usize);
            js_shadow_slot_set(0, head);
        }

        let (capped, untraced) = (bounded_probes_capped(), untraced_promotion_cycles());
        let trace = collect_minor_trace(GcTriggerKind::Direct);
        assert_copied_minor_trace(&trace, true, CopiedMinorFallbackReason::None, false);
        assert_eq!(
            (
                bounded_probes_capped() - capped,
                untraced_promotion_cycles() - untraced,
            ),
            (1, 1),
            "premise: the probe met its cap and the cohort was promoted untraced"
        );
        assert!(
            crate::arena::pointer_in_old_gen(value as usize),
            "premise: the value is old at its address"
        );
        let value_marked =
            crate::gc::mark_state::is_marked(header_from_user_ptr(value as *const u8));

        let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(
            GcTriggerKind::Direct,
        ));
        let live = crate::gc::mark::heap_objects();
        for slot in 0..4 {
            js_shadow_slot_set(slot, 0);
        }
        ProbedMap {
            value_marked,
            value_kept: live.contains(&(value as usize)),
            child_kept: live.contains(&(child as usize)),
        }
    }
}

#[test]
fn a_capped_probe_leaves_the_weak_queue_empty() {
    let r = map_through_a_capped_probe(0);
    assert!(!r.value_marked, "the promotion leaves no mark: {r:?}");
    assert!(r.value_kept && r.child_kept, "the full keeps both: {r:?}");
}

#[test]
fn the_weak_queue_fixture_notices_a_kept_table() {
    let r = map_through_a_capped_probe(bounded_probe_sabotage::KEEP_WEAK_TABLES);
    assert!(
        r.value_marked && r.value_kept && !r.child_kept,
        "the fixture tells a kept table from an empty queue: {r:?}"
    );
}
