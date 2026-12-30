use super::*;

extern "C" fn test_current_async_id(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    crate::async_hooks::js_async_hooks_execution_async_id()
}

#[test]
fn test_async_resource_subclass_run_in_scope_roots_inputs_across_a_resolve_gc() {
    let _async_hook_guard = AsyncHookRuntimeTestGuard::new();
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _verify_evacuation = crate::gc::knob_overrides::VerifyEvacuationTestGuard::on();
    register_runtime_handle_root_scanner_for_tests();

    let resource_type = test_string_value(b"SubclassResource");
    // Resolve the ordinary resource object so the test helper can copy its
    // native ids into the payload it attaches to the subclass receiver.
    let resource_object = crate::async_hooks::js_async_resource_new(
        resource_type,
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    let backing = crate::async_hooks::resolve_async_resource_handle(
        crate::value::js_nanbox_get_pointer(resource_object),
    )
    .expect("a freshly constructed AsyncResource must resolve to its backing");
    let expected_async_id = crate::async_hooks::js_async_resource_async_id(backing);
    let receiver = crate::object::js_object_alloc(0, 1);
    // The helper allocates (a key string, and the meta record the backing word
    // lives in), so it can move the receiver; take the address it hands back.
    let receiver = crate::async_hooks::test_link_async_resource_subclass(receiver, backing);
    let callback = crate::closure::js_closure_alloc(crate::fn_info!(test_current_async_id, 0), 0);

    crate::async_hooks::test_force_next_async_resource_resolve_gc();
    let before = crate::gc::collections_run();
    let result = crate::async_hooks::js_async_resource_run_in_async_scope(
        receiver as i64,
        f64::from_bits(ptr_bits(callback as usize)),
        f64::from_bits(crate::value::TAG_UNDEFINED),
        0,
    );
    let after = crate::gc::collections_run();

    assert!(
        after > before,
        "run_in_async_scope must complete a copying minor before it resolves"
    );
    assert_eq!(result, expected_async_id);
    assert_eq!(crate::async_hooks::execution_async_id_u64(), 0);
}

#[test]
fn test_async_hook_option_lookup_roots_callbacks_across_copied_minor_gc() {
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    crate::gc::testing::poison();
    let _async_hook_guard = AsyncHookRuntimeTestGuard::new();
    let _guard = CopyingNurseryTestGuard::new(0);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();

    // The callbacks and the family prototype live in the callee's own frame
    // while the hook is born, so the subject is the scan of that frame. The
    // test keeps the callback complemented: its own frame names no cell.
    crate::pheap::scan::test_force_scan();
    #[inline(never)]
    fn options_and_hidden_callback() -> (f64, usize) {
        let init =
            crate::closure::js_closure_alloc(crate::fn_info!(test_no_capture_singleton_func, 0), 0);
        (hook_options(&[(b"init", init)]), !(init as usize))
    }
    let (options, hidden) = options_and_hidden_callback();

    force_next_general_arena_alloc_slow();
    arm_birth_collection(&trigger_guard);
    let before = gc_collection_count();
    let scope = RuntimeHandleScope::new();
    let hook = scope.root_nanbox_f64(crate::async_hooks::js_async_hooks_create_hook(options));
    drain_scheduled_minor_gc(before, "async hook option key lookup");

    // Inactive callbacks belong to the ordinary hook's JS-state object, not
    // the delivery list. Publish them only after the rooted object survives
    // the forced collection above.
    crate::async_hooks::js_async_hook_enable(crate::value::js_nanbox_get_pointer(
        hook.get_nanbox_f64(),
    ));

    let (callback, _resource_bits) = crate::async_hooks::test_async_hooks_scanner_snapshot();
    assert!(
        crate::gc::kept_in_place(assert_callable_closure(ptr_bits(callback)), !hidden),
        "the collection must have reached the init callback at its address"
    );
    assert_eq!(assert_callable_closure(ptr_bits(callback)), !hidden);
}

#[test]
fn test_closure_rest_dispatch_roots_args_during_rest_array_alloc_gc() {
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    crate::gc::testing::poison();
    let _async_hook_guard = AsyncHookRuntimeTestGuard::new();
    let _guard = CopyingNurseryTestGuard::new(0);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();

    let closure = crate::closure::js_closure_alloc(
        crate::fn_info!(test_rest_first_value, 1; with_rest(0)),
        0,
    );
    let value = test_string_value(b"rest-dispatch");
    let args = [value];

    force_next_general_arena_alloc_slow();
    arm_birth_collection(&trigger_guard);
    let before = gc_collection_count();
    let result = unsafe {
        crate::closure::js_closure_call_array(
            closure as i64,
            crate::closure::plain_call_receiver(),
            args.as_ptr(),
            1,
        )
    };
    let result_scope = RuntimeHandleScope::new();
    let result_root = result_scope.root_nanbox_f64(result);
    drain_scheduled_minor_gc(before, "rest-array creation");
    assert!(
        crate::gc::kept_in_place(result_root.get_nanbox_f64(), value),
        "the collection must have reached the argument at its address"
    );
    assert_string_value(result_root.get_nanbox_f64(), b"rest-dispatch");
}

#[test]
fn test_bound_timer_dispatch_roots_args_during_async_hook_init_gc() {
    let _async_hook_guard = AsyncHookRuntimeTestGuard::new();
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    gc_register_mutable_root_scanner(crate::async_hooks::scan_async_hooks_roots_mut);
    gc_register_mutable_root_scanner(crate::timer::scan_timer_roots_mut);

    let init_hook = crate::closure::js_closure_alloc(
        crate::fn_info!(test_async_hook_init_force_minor_gc, 4),
        0,
    );
    enable_async_hook(&[(b"init", init_hook)]);

    let timer_callback =
        crate::closure::js_closure_alloc(crate::fn_info!(test_timer_capture_arg, 1), 0);
    let timer_callback_original = timer_callback as usize;
    let arg = test_string_value(b"bound-timer-arg");
    let arg_original = (arg.to_bits() & POINTER_MASK) as usize;

    let module_name = b"timers";
    let namespace =
        crate::object::js_create_native_module_namespace(module_name.as_ptr(), module_name.len());
    let bound = crate::closure::js_closure_alloc(&crate::closure::BOUND_METHOD_INFO, 3);
    crate::closure::js_closure_set_capture_f64(bound, 0, namespace);
    let method = b"setTimeout";
    crate::closure::js_closure_set_capture_ptr(bound, 1, method.as_ptr() as i64);
    crate::closure::js_closure_set_capture_ptr(bound, 2, method.len() as i64);

    let timer_value = crate::closure::js_closure_call3(
        bound,
        crate::closure::plain_call_receiver(),
        f64::from_bits(ptr_bits(timer_callback as usize)),
        0.0,
        arg,
    );

    // #340/#341: the value `setTimeout` hands back is the handle OBJECT, not
    // the registry id, so its payload is an address — resolve the id through
    // the handle instead of masking the bits. The queue below is still keyed by
    // id; that split is the migration.
    let scope = RuntimeHandleScope::new();
    let timer_value = scope.root_nanbox_f64(timer_value);
    // The minor the init hook asked for.
    crate::gc::gc_safepoint_moving_minor();
    let (timer_id, _) = crate::timer::timer_handle_parts(timer_value.get_nanbox_f64())
        .expect("setTimeout must return a branded timer handle");
    let (callback, arg_bits) = crate::timer::test_callback_timer_snapshot(timer_id)
        .expect("scheduled callback timer should remain queued");
    assert_moved_closure_ptr(ptr_bits(callback), timer_callback_original);
    assert_moved_string_value(f64::from_bits(arg_bits), arg_original, b"bound-timer-arg");
    crate::timer::clearTimeout(timer_id);
}

/// A `setTimeout(f, 0)` is a 1 ms timer (node's `Timeout` floor), due once
/// the loop clock has moved past the millisecond it was scheduled in.
fn wait_for_zero_delay_timers() {
    std::thread::sleep(std::time::Duration::from_millis(2));
}

#[test]
fn test_timer_tick_roots_callback_args_and_previous_context_across_hooks() {
    let storage = crate::async_context::AsyncLocalStoragePayload::default();
    let als_handle = storage.token();

    let _async_hook_guard = AsyncHookRuntimeTestGuard::new();
    let _guard = CopyingNurseryTestGuard::new(0);
    let _tenuring =
        crate::gc::tenuring::set_survivals_for_test(crate::gc::tenuring::GC_TENURING_SURVIVALS_MAX);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    gc_register_mutable_root_scanner(crate::async_hooks::scan_async_hooks_roots_mut);
    gc_register_mutable_root_scanner(crate::timer::scan_timer_roots_mut);

    let before_hook = crate::closure::js_closure_alloc(
        crate::fn_info!(test_async_hook_event_force_minor_gc, 1),
        0,
    );
    let after_hook = crate::closure::js_closure_alloc(
        crate::fn_info!(test_async_hook_event_force_minor_gc, 1),
        0,
    );
    enable_async_hook(&[(b"before", before_hook), (b"after", after_hook)]);

    crate::async_context::clear_store(als_handle);
    let callback = crate::closure::js_closure_alloc(crate::fn_info!(test_timer_capture_arg, 1), 0);
    let arg = test_string_value(b"timer-tick-arg");
    let timer_args = [arg];
    let timer_id = unsafe {
        crate::timer::js_set_timeout_callback_args(callback as i64, 0.0, timer_args.as_ptr(), 1)
    };

    let previous = test_string_value(b"timer-previous-context");
    let previous_original = (previous.to_bits() & POINTER_MASK) as usize;
    crate::async_context::enter_with(als_handle, previous);
    TEST_TIMER_ARG_BITS.with(|slot| slot.set(0));
    TEST_TIMER_CALLED.with(|slot| slot.set(false));

    wait_for_zero_delay_timers();
    let before = gc_collection_count();
    assert_eq!(crate::timer::js_callback_timer_tick(), 1);
    drain_scheduled_minor_gc(
        before,
        "timer before/after hooks should trigger copied-minor GC",
    );
    assert!(TEST_TIMER_CALLED.with(|slot| slot.get()));

    let restored = crate::async_context::get_store(als_handle)
        .expect("timer tick should restore previous AsyncLocalStorage context");
    assert_moved_string_value(restored, previous_original, b"timer-previous-context");
    crate::async_context::clear_store(als_handle);
    crate::timer::clearTimeout(timer_id);
}

#[test]
fn test_timer_tick_roots_the_complete_detached_expired_batch() {
    let _async_hook_guard = AsyncHookRuntimeTestGuard::new();
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    gc_register_mutable_root_scanner(crate::timer::scan_timer_roots_mut);

    let collecting_callback =
        crate::closure::js_closure_alloc(crate::fn_info!(test_timer_force_minor_gc, 0), 0);
    let second_callback =
        crate::closure::js_closure_alloc(crate::fn_info!(test_timer_capture_arg, 1), 0);
    let second_callback_original = second_callback as usize;
    let second_arg = test_string_value(b"detached-timer-batch");
    let second_arg_original = (second_arg.to_bits() & POINTER_MASK) as usize;
    let second_args = [second_arg];

    let first_id = crate::timer::js_set_timeout_callback(collecting_callback as i64, 0.0);
    let second_id = unsafe {
        crate::timer::js_set_timeout_callback_args(
            second_callback as i64,
            0.0,
            second_args.as_ptr(),
            1,
        )
    };
    TEST_TIMER_ARG_BITS.with(|slot| slot.set(0));
    TEST_TIMER_CALLED.with(|slot| slot.set(false));
    TEST_TIMER_CALLBACK_PTR.with(|slot| slot.set(0));

    wait_for_zero_delay_timers();
    assert_eq!(crate::timer::js_callback_timer_tick(), 2);
    assert!(TEST_TIMER_CALLED.with(|slot| slot.get()));
    let dispatched_callback = TEST_TIMER_CALLBACK_PTR.with(|slot| slot.get());
    assert!(
        crate::gc::kept_in_place(dispatched_callback, second_callback_original),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(crate::closure::is_closure_ptr(dispatched_callback));
    assert_moved_string_value(
        f64::from_bits(TEST_TIMER_ARG_BITS.with(|slot| slot.get())),
        second_arg_original,
        b"detached-timer-batch",
    );

    crate::timer::clearTimeout(first_id);
    crate::timer::clearTimeout(second_id);
}

#[test]
fn test_next_tick_previous_context_survives_hook_gc() {
    let storage = crate::async_context::AsyncLocalStoragePayload::default();
    let als_handle = storage.token();

    let _async_hook_guard = AsyncHookRuntimeTestGuard::new();
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    gc_register_mutable_root_scanner(crate::async_hooks::scan_async_hooks_roots_mut);
    gc_register_mutable_root_scanner(crate::builtins::scan_queued_microtask_roots_mut);
    gc_register_mutable_root_scanner(crate::async_context::scan_active_context_roots_mut);

    let before_hook = crate::closure::js_closure_alloc(
        crate::fn_info!(test_async_hook_event_force_minor_gc, 1),
        0,
    );
    enable_async_hook(&[(b"before", before_hook)]);

    crate::async_context::clear_store(als_handle);
    let callback =
        crate::closure::js_closure_alloc(crate::fn_info!(test_no_capture_singleton_func, 0), 0);
    crate::builtins::js_queue_next_tick(callback as i64);

    let previous = test_string_value(b"nexttick-previous-context");
    let previous_original = (previous.to_bits() & POINTER_MASK) as usize;
    crate::async_context::enter_with(als_handle, previous);

    let before = gc_collection_count();
    crate::builtins::js_drain_queued_microtasks();
    crate::gc::gc_safepoint_moving_minor();
    drain_scheduled_minor_gc(
        before,
        "nextTick before hook should trigger copied-minor GC",
    );

    let restored = crate::async_context::get_store(als_handle)
        .expect("nextTick should restore previous AsyncLocalStorage context");
    assert_moved_string_value(restored, previous_original, b"nexttick-previous-context");
    crate::async_context::clear_store(als_handle);
}

#[test]
fn test_array_map_runtime_handles_survive_callback_copied_minor_gc() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();

    let input = test_string_value(b"array-map-payload");
    let input_ptr = (input.to_bits() & POINTER_MASK) as usize;
    let source = test_array_from_values(&[input]);
    let callback =
        crate::closure::js_closure_alloc(crate::fn_info!(test_array_identity_force_minor_gc, 2), 0);

    let before = gc_collection_count();
    let result = crate::array::js_array_map(source, callback);
    drain_scheduled_minor_gc(
        before,
        "array.map callback should force copied-minor GC while result is runtime-held",
    );
    assert_eq!(crate::array::js_array_length(result), 1);

    let stored = crate::array::js_array_get(result, 0).bits();
    assert_eq!(stored & TAG_MASK, STRING_TAG);
    let stored_ptr = (stored & POINTER_MASK) as *const crate::StringHeader;
    assert!(
        crate::gc::kept_in_place(stored_ptr as usize, input_ptr),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    unsafe {
        assert_string_bytes(stored_ptr, b"array-map-payload");
    }
}

#[test]
fn test_map_materializers_runtime_handles_survive_copied_minor_gc() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _tenuring =
        crate::gc::tenuring::set_survivals_for_test(crate::gc::tenuring::GC_TENURING_SURVIVALS_MAX);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();

    let key = test_string_value(b"map-key");
    let key_original = (key.to_bits() & POINTER_MASK) as usize;
    let value = test_string_value(b"map-value");
    let value_original = (value.to_bits() & POINTER_MASK) as usize;
    let map = crate::map::js_map_alloc(4);
    crate::map::js_map_set(map, key, value);
    let map_scope = RuntimeHandleScope::new();
    let map_handle = map_scope.root_raw_mut_ptr(map);

    let before = gc_collection_count();
    crate::map::test_force_next_map_helper_gc();
    let entries = crate::map::js_map_entries(map_handle.get_raw_const_ptr());
    drain_scheduled_minor_gc(
        before,
        "Map.entries should force copied-minor GC while helper handles are live",
    );
    assert_eq!(crate::array::js_array_length(entries), 1);
    let pair_bits = crate::array::js_array_get(entries, 0).bits();
    assert_eq!(pair_bits & TAG_MASK, POINTER_TAG);
    let pair = (pair_bits & POINTER_MASK) as *mut crate::array::ArrayHeader;
    assert_moved_string_value(
        crate::array::js_array_get_f64(pair, 0),
        key_original,
        b"map-key",
    );
    assert_moved_string_value(
        crate::array::js_array_get_f64(pair, 1),
        value_original,
        b"map-value",
    );

    crate::map::test_force_next_map_helper_gc();
    let keys = crate::map::js_map_keys(map_handle.get_raw_const_ptr());
    assert_eq!(crate::array::js_array_length(keys), 1);
    assert_moved_string_value(
        crate::array::js_array_get_f64(keys, 0),
        key_original,
        b"map-key",
    );

    crate::map::test_force_next_map_helper_gc();
    let values = crate::map::js_map_values(map_handle.get_raw_const_ptr());
    assert_eq!(crate::array::js_array_length(values), 1);
    assert_moved_string_value(
        crate::array::js_array_get_f64(values, 0),
        value_original,
        b"map-value",
    );
}

#[test]
fn test_map_from_array_runtime_handles_survive_copied_minor_gc() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();

    let key = test_string_value(b"map-from-array-key");
    let key_original = (key.to_bits() & POINTER_MASK) as usize;
    let value = test_string_value(b"map-from-array-value");
    let value_original = (value.to_bits() & POINTER_MASK) as usize;
    let pair = test_pair_array(key, value);
    let input = test_array_from_pair(pair);

    let before = gc_collection_count();
    crate::map::test_force_next_map_helper_gc();
    let map = crate::map::js_map_from_array(input);
    drain_scheduled_minor_gc(
        before,
        "Map-from-array should force copied-minor GC while input and output handles are live",
    );
    assert_eq!(crate::map::js_map_size(map), 1);
    assert_moved_string_value(
        crate::map::js_map_entry_key_at(map, 0),
        key_original,
        b"map-from-array-key",
    );
    assert_moved_string_value(
        crate::map::js_map_entry_value_at(map, 0),
        value_original,
        b"map-from-array-value",
    );
}

#[test]
fn test_structured_clone_map_runtime_handles_survive_nested_copied_minor_gc() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    // Two copying minors may recycle the original address with a different
    // allocation layout. Quarantine it so the address-change assertions below
    // prove relocation rather than depending on backing-store sizes.
    register_runtime_handle_root_scanner_for_tests();
    let outer_key = test_string_value(b"clone-map-outer-key");
    let outer_key_original = (outer_key.to_bits() & POINTER_MASK) as usize;
    let inner_key = test_string_value(b"clone-map-inner-key");
    let inner_key_original = (inner_key.to_bits() & POINTER_MASK) as usize;
    let inner_value = test_string_value(b"clone-map-inner-value");
    let inner_value_original = (inner_value.to_bits() & POINTER_MASK) as usize;

    let inner_map = crate::map::js_map_alloc(4);
    crate::map::js_map_set(inner_map, inner_key, inner_value);
    let outer_map = crate::map::js_map_alloc(4);
    crate::map::js_map_set(
        outer_map,
        outer_key,
        f64::from_bits(ptr_bits(inner_map as usize)),
    );

    let scope = RuntimeHandleScope::new();
    let cloned = scope.root_nanbox_f64(crate::builtins::js_structured_clone(f64::from_bits(
        ptr_bits(outer_map as usize),
    )));
    let before = gc_collection_count();
    let twin = young_leaf();
    let _ = gc_collect_minor();
    let _ = gc_collect_minor();
    assert!(
        gc_collection_count() >= before + 2,
        "nested Map clone must survive two copying minors"
    );
    assert_eq!(
        cell_generation(twin),
        None,
        "the same collections free an unrooted twin"
    );
    let cloned = cloned.get_nanbox_f64();
    // The second minor can promote a live string. Validate its relocated
    // tracked cell rather than requiring it to remain in the nursery.
    let assert_cloned_string = |value: f64, original: usize, expected: &[u8]| {
        let bits = value.to_bits();
        assert_eq!(bits & TAG_MASK, STRING_TAG);
        let ptr = (bits & POINTER_MASK) as *const crate::StringHeader;
        // The clone owns its strings; only the clone roots them.
        assert_ne!(ptr as usize, original, "a clone, not the source string");
        assert!(
            collection_reached(ptr as usize),
            "the clone's string survives through the clone"
        );
        assert!(
            unsafe { crate::value::addr_class::try_read_tracked_gc_header(ptr as usize) }.is_some()
        );
        unsafe {
            assert_string_bytes(ptr, expected);
        }
    };

    let cloned_bits = cloned.to_bits();
    assert_eq!(cloned_bits & TAG_MASK, POINTER_TAG);
    let cloned_map = (cloned_bits & POINTER_MASK) as *mut crate::map::MapHeader;
    assert!(crate::map::is_registered_map(cloned_map as usize));
    assert_eq!(crate::map::js_map_size(cloned_map), 1);
    assert_cloned_string(
        crate::map::js_map_entry_key_at(cloned_map, 0),
        outer_key_original,
        b"clone-map-outer-key",
    );

    let inner_clone_value = crate::map::js_map_entry_value_at(cloned_map, 0);
    let inner_clone_bits = inner_clone_value.to_bits();
    assert_eq!(inner_clone_bits & TAG_MASK, POINTER_TAG);
    let inner_clone = (inner_clone_bits & POINTER_MASK) as *mut crate::map::MapHeader;
    assert!(crate::map::is_registered_map(inner_clone as usize));
    assert_ne!(inner_clone as usize, inner_map as usize);
    assert_eq!(crate::map::js_map_size(inner_clone), 1);
    assert_cloned_string(
        crate::map::js_map_entry_key_at(inner_clone, 0),
        inner_key_original,
        b"clone-map-inner-key",
    );
    assert_cloned_string(
        crate::map::js_map_entry_value_at(inner_clone, 0),
        inner_value_original,
        b"clone-map-inner-value",
    );
}

#[test]
fn test_set_materializers_runtime_handles_survive_copied_minor_gc() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    crate::gc::register_realm_prototype_scanners_for_tests();

    let value = test_string_value(b"set-value");
    let value_original = (value.to_bits() & POINTER_MASK) as usize;
    let set = crate::set::js_set_alloc(4);
    crate::set::js_set_add(set, value);

    let before = gc_collection_count();
    crate::set::test_force_next_set_helper_gc();
    let arr = crate::set::js_set_to_array(set);
    drain_scheduled_minor_gc(
        before,
        "Set-to-array should force copied-minor GC while helper handles are live",
    );
    assert_eq!(crate::array::js_array_length(arr), 1);
    assert_moved_string_value(
        crate::array::js_array_get_f64(arr, 0),
        value_original,
        b"set-value",
    );

    let from_array_value = test_string_value(b"set-from-array");
    let from_array_original = (from_array_value.to_bits() & POINTER_MASK) as usize;
    let input = test_array_from_values(&[from_array_value]);
    crate::set::test_force_next_set_helper_gc();
    let from_array = crate::set::js_set_from_array(input);
    assert_eq!(crate::set::js_set_size(from_array), 1);
    assert_moved_string_value(
        crate::set::js_set_value_at(from_array, 0),
        from_array_original,
        b"set-from-array",
    );

    let iterable = test_string_value(b"ab");
    crate::set::test_force_next_set_helper_gc();
    let from_iterable = crate::set::js_set_from_iterable(iterable);
    assert_eq!(crate::set::js_set_size(from_iterable), 2);
    unsafe {
        let first = crate::set::js_set_value_at(from_iterable, 0);
        let second = crate::set::js_set_value_at(from_iterable, 1);
        assert_string_bytes(
            (first.to_bits() & POINTER_MASK) as *const crate::StringHeader,
            b"a",
        );
        assert_string_bytes(
            (second.to_bits() & POINTER_MASK) as *const crate::StringHeader,
            b"b",
        );
    }
}

/// #11258: an `EventEmitterAsyncResource` subclass links its own `this` to its
/// resource. The link is a hidden field of the public resource object and the emitter's only
/// referent here, so the collection must keep it alive through the live resource and rewrite it
/// to the moved copy -- without the field ever becoming reflectable.
#[test]
fn test_async_resource_event_emitter_link_follows_a_moved_subclass_emitter() {
    const EMITTER_CLASS_ID: u32 = 0x7A11;

    let _async_hook_guard = AsyncHookRuntimeTestGuard::new();
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _verify_evacuation = crate::gc::knob_overrides::VerifyEvacuationTestGuard::on();
    register_runtime_handle_root_scanner_for_tests();

    let scope = RuntimeHandleScope::new();
    let resource_type = test_string_value(b"EventEmitterAsyncResource");
    let resource = crate::async_hooks::js_async_resource_new(
        resource_type,
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    let resource_root = scope.root_nanbox_f64(resource);
    let emitter = crate::object::js_object_alloc(EMITTER_CLASS_ID, 1);
    let emitter_before = emitter as usize;
    crate::async_hooks::set_async_resource_event_emitter(
        (resource_root.get_nanbox_f64().to_bits() & POINTER_MASK) as i64,
        emitter as i64,
    );

    let before = crate::gc::collections_run();
    crate::gc::gc_collect_minor();
    assert!(
        crate::gc::collections_run() > before,
        "the collection under test must be a copying minor"
    );

    let resource_now = (resource_root.get_nanbox_f64().to_bits() & POINTER_MASK) as i64;
    let event_emitter_key = crate::string::js_string_from_bytes(b"eventEmitter".as_ptr(), 12);
    let linked = crate::object::js_object_get_field_by_name_f64(
        resource_now as *const crate::object::ObjectHeader,
        event_emitter_key,
    );
    let emitter_after = (linked.to_bits() & POINTER_MASK) as usize;
    assert!(
        crate::gc::kept_in_place(emitter_after, emitter_before),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(
        unsafe { (*(emitter_after as *const crate::object::ObjectHeader)).class_id },
        EMITTER_CLASS_ID,
        "the rewritten link must name the moved emitter"
    );
    let keys = crate::object::js_object_keys(resource_now as *const crate::object::ObjectHeader);
    assert_eq!(
        crate::array::js_array_length(keys),
        0,
        "the hidden link must not be an enumerable own key"
    );
}
