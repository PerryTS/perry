use super::*;

#[test]
fn cancelled_deferred_destroy_notifications_are_removed_and_rejected_at_enqueue() {
    crate::gc::gc_init();
    crate::async_hooks::reset_for_tests();
    let owner = JobDomain::new();
    let scope = RuntimeHandleScope::new();
    // Enabling a hook makes the Promise retain a real async resource state.
    let log = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        crate::array::js_array_alloc(8) as i64,
    ));
    let options = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
    let cb = scope.root_raw_mut_ptr(callback(log.get_nanbox_f64(), 55.0));
    let key = scope.root_string_ptr(crate::string::js_string_from_bytes(b"destroy".as_ptr(), 7));
    crate::object::js_object_set_field_by_name(
        options.get_raw_mut_ptr(),
        key.get_raw_const_ptr(),
        crate::value::js_nanbox_pointer(
            cb.get_raw_mut_ptr::<crate::closure::ClosureHeader>() as i64
        ),
    );
    let hook = scope.root_nanbox_f64(crate::async_hooks::js_async_hooks_create_hook(
        crate::value::js_nanbox_pointer(
            options.get_raw_mut_ptr::<crate::object::ObjectHeader>() as i64
        ),
    ));
    crate::async_hooks::js_async_hook_enable(crate::value::js_nanbox_get_pointer(
        hook.get_nanbox_f64(),
    ));
    let p = scope.root_raw_mut_ptr(owner.run(|| crate::promise::js_promise_new()));
    let id = unsafe { (*p.get_raw_mut_ptr::<crate::promise::Promise>()).async_id };
    crate::async_hooks::enqueue_gc_destroy(id);
    owner.run(|| assert!(crate::async_hooks::gc_destroy_work_pending()));
    owner.cancel();
    crate::promise::discard_cancelled_guest_jobs();
    crate::async_hooks::enqueue_gc_destroy(id);
    assert_eq!(crate::async_hooks::drain_gc_destroy_queue(), 0);
    assert!(values(log.get_nanbox_f64()).is_empty());
    crate::async_hooks::js_async_hook_disable(crate::value::js_nanbox_get_pointer(
        hook.get_nanbox_f64(),
    ));
    crate::async_hooks::reset_for_tests();
}
