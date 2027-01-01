use super::*;
use crate::interp_proto_guard::{
    ADDS_ONLY, holder_in_mode, interp_words_take, interp_write_scope, with_interp_callee,
};

#[test]
fn active_interpreter_guards_follow_a_moving_minor() {
    check_moved_guards(0);
}

#[test]
fn indirect_interpreter_guards_keep_their_mode_across_a_moving_minor() {
    check_moved_guards(ADDS_ONLY);
}

fn check_moved_guards(mode: usize) {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc_register_mutable_root_scanner(crate::dyn_eval::scan_dyn_eval_roots_mut);
    let (obj, _) = unsafe { alloc_nursery_test_object(0) };
    let addr = obj as usize;
    with_interp_callee(f64::from_bits(ptr_bits(addr)), mode, || {
        interp_write_scope(holder_in_mode(addr, mode), || {
            let trace = collect_minor_trace(GcTriggerKind::Direct);
            assert_young_collection(&trace);
            let (callee, target) = interp_words_take();
            let moved = target & !ADDS_ONLY;
            assert_ne!(moved, 0);
            assert!(
                crate::gc::kept_in_place(moved, addr),
                "the guard word alone keeps the object"
            );
            assert_eq!(target & ADDS_ONLY, mode);
            assert_eq!(callee, ptr_bits(moved) | mode as u64);
        });
    });
}
