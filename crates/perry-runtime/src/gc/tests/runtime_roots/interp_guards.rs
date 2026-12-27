use super::*;

#[test]
fn active_interpreter_guards_follow_a_moving_minor() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc_register_mutable_root_scanner(crate::dyn_eval::scan_dyn_eval_roots_mut);
    let (obj, _) = unsafe { alloc_nursery_test_object(0) };
    let addr = obj as usize;
    crate::interp_proto_guard::with_interp_callee(f64::from_bits(ptr_bits(addr)), || {
        crate::interp_proto_guard::interp_write_scope(addr, || {
            let trace = collect_minor_trace(GcTriggerKind::Direct);
            assert!(trace.copying_nursery.copied_objects > 0);
            let (callee, target) = crate::interp_proto_guard::interp_words_take();
            assert_ne!(target, 0);
            assert_ne!(target, addr);
            assert_eq!(callee, ptr_bits(target));
        });
    });
}
