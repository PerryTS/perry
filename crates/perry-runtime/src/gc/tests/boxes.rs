use super::support::*;
use crate::gc::*;

#[test]
fn gc_box_unreachable_closure_cycle_is_reclaimed_without_release() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let cell = crate::r#box::js_box_alloc_bits(crate::value::TAG_UNDEFINED as i64);
    let closure = crate::closure::js_closure_alloc(std::ptr::null(), 1);
    crate::closure::js_closure_set_box_capture_ptr(closure, 0, cell as i64);
    crate::r#box::js_box_set_bits(cell, ptr_bits(closure as usize) as i64);
    js_shadow_slot_set(0, ptr_bits(closure as usize));
    gc_collect_minor();
    let live_closure = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let live_cell = (crate::closure::js_closure_get_capture_bits(live_closure as *const _, 0)
        as u64
        & crate::value::POINTER_MASK) as usize;
    assert!(heap_objects().contains(&live_cell));
    js_shadow_slot_set(0, crate::value::TAG_UNDEFINED);
    gc_collect_inner();
    let live = heap_objects();
    assert!(
        !live.contains(&live_cell),
        "no registry may keep the cell alive"
    );
    assert!(
        !live.contains(&live_closure),
        "cell/closure cycles must die"
    );
}
