//! Async metadata follows its resource and existing native-provider lease.
use super::super::*;
use super::support::*;

#[test]
fn async_resource_state_follows_its_moving_owner_and_dies_with_it() {
    check();
}
fn check() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    crate::async_hooks::reset_for_tests();
    crate::weakref::test_support::clear_weak_holders();
    let storage = crate::async_context::AsyncLocalStoragePayload::default();
    let token = storage.token();
    let store = crate::object::js_object_alloc(0, 1);
    {
        crate::object::js_object_set_field_f64(store, 0, 73.0);
    }
    crate::async_context::enter_with(token, crate::value::js_nanbox_pointer(store as i64));
    let owner = crate::object::js_object_alloc(0, 0);
    let ids = crate::async_hooks::init_resource(
        "owned-state",
        crate::value::js_nanbox_pointer(owner as i64),
        true,
    );
    let serial = crate::async_hooks::public_async_id(ids.async_id);
    assert!(serial > 1);
    crate::async_context::clear_store(token);
    let weak = crate::weakref::js_weakref_new(crate::value::js_nanbox_pointer(store as i64));
    js_shadow_slot_set(0, ptr_bits(owner as usize));
    js_shadow_slot_set(1, ptr_bits(weak as usize));
    let _ = gc_collect_minor();
    let moved = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert!(
        crate::gc::kept_in_place(moved, owner as usize),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(crate::async_hooks::public_async_id(ids.async_id), serial);
    js_gc_collect();
    assert_ne!(
        crate::weakref::js_weakref_deref(f64::from_bits(js_shadow_slot_get(1))).to_bits(),
        crate::value::TAG_UNDEFINED,
        "only the resource's state edge retains its captured store"
    );
    js_shadow_slot_set(0, 0);
    js_gc_collect();
    assert_eq!(
        crate::weakref::js_weakref_deref(f64::from_bits(js_shadow_slot_get(1))).to_bits(),
        crate::value::TAG_UNDEFINED
    );
    assert!(crate::async_hooks::resource_state::get(ids.async_id).is_none());
}

#[test]
fn scheduler_entry_owns_its_job_state() {
    check_scheduler();
}
/// A nextTick/queueMicrotask/timer job's state has one owner: its queue entry.
/// The resource holds no edge back, so a full collection while the job is
/// pending must keep the cell through the entry alone, and the cell dies with
/// the entry once the job is destroyed.
fn check_scheduler() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    crate::async_hooks::reset_for_tests();
    crate::gc::gc_register_mutable_root_scanner_named(
        "test-queued-jobs",
        crate::builtins::scan_queued_microtask_roots_mut,
    );
    crate::async_hooks::test_set_hooks_active(true);
    let resource = crate::object::js_object_alloc(0, 0);
    let resource_value = crate::value::js_nanbox_pointer(resource as i64);
    let ids = crate::async_hooks::init_scheduled_resource("TickObject", resource_value, None);
    let serial = crate::async_hooks::public_async_id(ids.async_id);
    assert!(crate::async_hooks::resource_state::get(ids.async_id).is_some());
    assert_ne!(serial, ids.async_id, "a hooked job gets a state token");
    crate::builtins::test_seed_queued_job_owner(ids.async_id, resource_value);
    js_gc_collect();
    js_gc_collect();
    assert!(
        crate::async_hooks::resource_state::get(ids.async_id).is_some(),
        "the pending job's queue entry must own its state"
    );
    assert_eq!(crate::async_hooks::public_async_id(ids.async_id), serial);
    // Run-and-destroy: the entry is gone and destroy forgot the payload.
    crate::builtins::test_clear_queued_jobs();
    crate::async_hooks::destroy_scheduled(ids.async_id);
    js_gc_collect();
    assert!(
        crate::async_hooks::resource_state::get(ids.async_id).is_none(),
        "the state dies with its last queue entry"
    );
    // Without hooks a job gets a bare serial and no cell at all.
    crate::async_hooks::test_set_hooks_active(false);
    let plain = crate::async_hooks::init_scheduled_resource("TickObject", resource_value, None);
    assert!(crate::async_hooks::resource_state::get(plain.async_id).is_none());
    assert_eq!(
        crate::async_hooks::public_async_id(plain.async_id),
        plain.async_id
    );
    crate::async_hooks::reset_for_tests();
}

#[test]
fn native_provider_state_is_leased_until_destroy() {
    check_native();
}
fn check_native() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    crate::async_hooks::reset_for_tests();
    let id =
        unsafe { crate::async_hooks::js_async_hooks_provider_init(b"native-state".as_ptr(), 12) };
    let serial = crate::async_hooks::public_async_id(id);
    js_gc_collect();
    assert!(
        crate::async_hooks::resource_state::get(id).is_some(),
        "the native lease pin must retain the provider's state"
    );
    assert_eq!(crate::async_hooks::public_async_id(id), serial);
    crate::async_hooks::js_async_hooks_provider_destroy(id);
    js_gc_collect();
    assert!(crate::async_hooks::resource_state::get(id).is_none());
}

/// A state cell is old from birth, so a provider made and destroyed once per
/// request must not have one unless a hook can observe it.
#[test]
fn one_scope_provider_has_a_state_cell_only_under_hooks() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    crate::async_hooks::reset_for_tests();
    let outer = crate::async_hooks::execution_async_id_u64();
    for hooked in [false, true] {
        crate::async_hooks::test_set_hooks_active(hooked);
        let mark = crate::exception::frame_mark();
        let id = unsafe {
            crate::async_hooks::provider_ffi::provider_begin_at(mark, b"one-scope".as_ptr(), 9)
        };
        assert_eq!(
            crate::async_hooks::resource_state::get(id).is_some(),
            hooked
        );
        assert_eq!(crate::async_hooks::execution_async_id_u64(), id);
        let resource = crate::async_hooks::js_async_hooks_execution_async_resource();
        assert!(crate::value::JSValue::from_bits(resource.to_bits()).is_pointer());
        assert_eq!(
            crate::async_hooks::js_async_hooks_execution_async_resource().to_bits(),
            resource.to_bits(),
            "the scope keeps one resource"
        );
        crate::async_hooks::provider_ffi::js_async_hooks_provider_end(id);
        assert_eq!(crate::async_hooks::execution_async_id_u64(), outer);
        js_gc_collect();
        assert!(crate::async_hooks::resource_state::get(id).is_none());
    }
    crate::async_hooks::reset_for_tests();
}

#[test]
fn native_async_context_without_resource_retains_its_captured_store() {
    crate::feature_hooks::js_runtime_install_node_api_host();
    let _guard = crate::gc::tests::support::CopyingNurseryTestGuard::new(1);
    let _triggers =
        crate::gc::tests::support::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = crate::gc::tests::support::ConservativeScanDisabledGuard::new();
    use crate::node_api_host::*;
    crate::node_api_host::reset_env_for_test();
    // The nursery fixture clears production scanners; restore this true C
    // environment owner for the test rather than relying on GC init's latch.
    crate::gc::gc_register_mutable_root_scanner_named(
        "test-node-api",
        crate::node_api_host::scan_node_api_roots_mut,
    );
    let env = current_env();
    crate::weakref::test_support::clear_weak_holders();
    let storage = crate::async_context::AsyncLocalStoragePayload::default();
    let token = storage.token();
    let store = crate::object::js_object_alloc(0, 0);
    crate::async_context::enter_with(token, crate::value::js_nanbox_pointer(store as i64));
    let mut name = std::ptr::null_mut();
    assert_eq!(
        unsafe { napi_create_string_utf8(env, c"native-context".as_ptr(), 14, &mut name) },
        NapiStatus::Ok
    );
    let mut context = std::ptr::null_mut();
    assert_eq!(
        unsafe { napi_async_init(env, std::ptr::null_mut(), name, &mut context) },
        NapiStatus::Ok
    );
    crate::async_context::clear_store(token);
    let weak = crate::weakref::js_weakref_new(crate::value::js_nanbox_pointer(store as i64));
    crate::gc::js_shadow_slot_set(0, crate::value::js_nanbox_pointer(weak as i64).to_bits());
    crate::gc::js_gc_collect();
    assert_ne!(
        crate::weakref::js_weakref_deref(f64::from_bits(crate::gc::js_shadow_slot_get(0)))
            .to_bits(),
        crate::value::TAG_UNDEFINED
    );
    assert_eq!(unsafe { napi_async_destroy(env, context) }, NapiStatus::Ok);
    crate::gc::js_gc_collect();
    assert_eq!(
        crate::weakref::js_weakref_deref(f64::from_bits(crate::gc::js_shadow_slot_get(0)))
            .to_bits(),
        crate::value::TAG_UNDEFINED
    );
}

/// A collection runs the finalize hook of a dead promise only if the promise
/// names a state or a callback context.
#[test]
fn a_dead_promise_owes_its_hook_only_for_a_state_or_a_context() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    crate::async_hooks::reset_for_tests();
    let promise = crate::promise::js_promise_new();
    let plain = unsafe {
        (*promise).async_id = 0;
        let plain = crate::promise::owes_finalize(promise);
        (*promise).async_id = 4242;
        plain || crate::promise::owes_finalize(promise)
    };
    assert!(!plain, "a bare serial is no state");
    let holder = crate::async_context::alloc_snapshot_holder(Default::default());
    unsafe {
        (*promise).callback_context = holder;
        assert!(crate::promise::owes_finalize(promise));
        (*promise).callback_context = std::ptr::null_mut();
    }

    let ids = crate::async_hooks::init_resource(
        "PROMISE",
        crate::value::js_nanbox_pointer(promise as i64),
        true,
    );
    unsafe { (*promise).async_id = ids.async_id };
    assert!(!crate::async_hooks::gc_destroy_work_pending());
    let _ = gc_collect_minor();
    assert!(
        crate::async_hooks::gc_destroy_work_pending(),
        "the dead promise queues its destroy notification"
    );
    crate::async_hooks::reset_for_tests();
}
