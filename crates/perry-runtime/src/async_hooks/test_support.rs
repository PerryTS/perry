use super::*;

pub fn reset_for_tests() {
    HOOKS.with(|hooks| hooks.borrow_mut().clear());
    GC_DESTROY_QUEUE.with(|queue| queue.borrow_mut().clear());
    ASYNC_WRAP_PROVIDERS.with(|c| c.set(0));
    TOP_LEVEL_RESOURCE.with(|c| c.set(0));
    HOOKS_ACTIVE.with(|c| c.set(0));
    PROMISE_HOOKS_ACTIVE.with(|c| c.set(0));
    NEXT_ASYNC_ID.with(|c| c.set(2));
    CURRENT_EXECUTION_ID.with(|c| c.set(0));
    CURRENT_TRIGGER_ID.with(|c| c.set(0));
    EXECUTION_STACK.with(|s| s.borrow_mut().clear());
    CURRENT_EXECUTION_RESOURCE.with(|c| c.set(crate::value::TAG_UNDEFINED));
}

/// Mark hooks enabled without registering a callback, so scheduler jobs get
/// state cells and no hook runs.
pub(crate) fn test_set_hooks_active(active: bool) {
    ANY_HOOK_ENABLED.arm();
    HOOKS_ACTIVE.with(|c| c.set(usize::from(active)));
}

pub(crate) fn test_seed_async_hooks_scanner_roots(callback: *const ClosureHeader, resource: f64) {
    reset_for_tests();
    HOOKS.with(|hooks| {
        hooks.borrow_mut().push(HookRecord {
            callbacks: HookCallbacks {
                init: callback,
                before: callback,
                after: callback,
                destroy: callback,
                promise_resolve: callback,
            },
            enabled: true,
            track_promises: true,
            occupied: true,
            order: 1,
            object: 0,
        })
    });
    ANY_HOOK_ENABLED.arm();
    ANY_PROMISE_HOOK_ENABLED.arm();
    HOOKS_ACTIVE.with(|c| c.set(1));
    PROMISE_HOOKS_ACTIVE.with(|c| c.set(1));
    // The scanner fixture exercises the true C bootstrap singleton, rather
    // than planting a fake resource address into an owner metadata table.
    TOP_LEVEL_RESOURCE.with(|c| c.set(resource.to_bits()));
}

pub(crate) fn test_async_hooks_scanner_snapshot() -> (usize, u64) {
    let callback = HOOKS.with(|hooks| {
        hooks
            .borrow()
            .first()
            .map_or(0, |hook| hook.callbacks.init as usize)
    });
    let resource_bits = TOP_LEVEL_RESOURCE.with(Cell::get);
    (callback, resource_bits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owned_native_provider_publishes_resource_and_restores_context_after_throw() {
        reset_for_tests();
        let storage = crate::async_context::AsyncLocalStoragePayload::default();
        let token = storage.token();
        crate::async_context::enter_with(token, 11.0);
        let scope = crate::gc::RuntimeHandleScope::new();
        let resource = scope.root_nanbox_f64(unsafe {
            provider_ffi::js_async_hooks_owned_provider_new(b"TCPWRAP".as_ptr(), 7, u64::MAX)
        });
        let raw = crate::value::js_nanbox_get_pointer(resource.get_nanbox_f64());
        let ids = unsafe { resource_payload(raw) }.unwrap().ids;
        assert_eq!(
            resource_state::resource(ids.async_id).to_bits(),
            TAG_UNDEFINED_F64.to_bits(),
            "the owning provider is not retained by its own weak identity slot"
        );
        crate::async_context::enter_with(token, 22.0);
        let outcome = provider_ffi::owned_provider_scope(resource.get_nanbox_f64(), || {
            assert_eq!(execution_async_id_u64(), ids.async_id);
            assert_eq!(crate::async_context::get_store(token), Some(11.0));
            assert_eq!(
                js_async_hooks_execution_async_resource().to_bits(),
                resource.get_nanbox_f64().to_bits()
            );
            crate::exception::test_throw(41.0)
        });
        assert_eq!(outcome.unwrap_err().value(), 41.0);
        assert_eq!(execution_async_id_u64(), 0);
        assert!(EXECUTION_STACK.with(|stack| stack.borrow().is_empty()));
        assert_eq!(crate::async_context::get_store(token), Some(22.0));
        assert_eq!(
            resource_state::resource(ids.async_id).to_bits(),
            TAG_UNDEFINED_F64.to_bits()
        );
        provider_ffi::js_async_hooks_owned_provider_destroy(resource.get_nanbox_f64());
        provider_ffi::js_async_hooks_owned_provider_destroy(resource.get_nanbox_f64());
        assert!(!resource_tracked_for_test(ids.async_id));
        crate::async_context::clear_store(token);
        reset_for_tests();
    }

    #[test]
    fn closing_a_provider_payload_does_not_release_its_live_objects_owned_state() {
        reset_for_tests();
        let scope = crate::gc::RuntimeHandleScope::new();
        let resource = scope.root_nanbox_f64(unsafe {
            provider_ffi::js_async_hooks_owned_provider_new(b"TCPWRAP".as_ptr(), 7, u64::MAX)
        });
        let raw = crate::value::js_nanbox_get_pointer(resource.get_nanbox_f64());
        let id = unsafe { resource_payload(raw) }.unwrap().ids.async_id;
        assert!(resource_tracked_for_test(id));
        assert!(
            crate::native_payload::close_attached::<AsyncResourcePayload>(
                resource.get_nanbox_f64(),
                &ASYNC_RESOURCE_FAMILY
            )
        );
        assert!(
            resource_tracked_for_test(id),
            "the live object still owns its GC state after native payload close"
        );
        reset_for_tests();
    }

    #[test]
    fn disabled_hooks_release_payloads_and_retire_callback_records() {
        reset_for_tests();
        let scope = crate::gc::RuntimeHandleScope::new();
        let options = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
        for _ in 0..500 {
            let hook = scope.root_nanbox_f64(js_async_hooks_create_hook(
                options.with_mut_ptr::<ObjectHeader, _>(|options| {
                    crate::value::js_nanbox_pointer(options as i64)
                }),
            ));
            assert!(HOOKS.with(|hooks| hooks.borrow().is_empty()));
            js_async_hook_enable(crate::value::js_nanbox_get_pointer(hook.get_nanbox_f64()));
            assert_eq!(HOOKS.with(|hooks| hooks.borrow().len()), 1);
            js_async_hook_disable(crate::value::js_nanbox_get_pointer(hook.get_nanbox_f64()));
            assert!(HOOKS.with(|hooks| hooks.borrow().is_empty()));
            assert!(matches!(
                unsafe {
                    crate::native_payload::payload_mut::<AsyncHookPayload>(
                        hook.get_nanbox_f64(),
                        &ASYNC_HOOK_FAMILY,
                    )
                },
                Err(crate::native_payload::PayloadMiss::Closed)
            ));
            js_async_hook_enable(crate::value::js_nanbox_get_pointer(hook.get_nanbox_f64()));
            js_async_hook_disable(crate::value::js_nanbox_get_pointer(hook.get_nanbox_f64()));
            assert!(HOOKS.with(|hooks| hooks.borrow().is_empty()));
        }
        reset_for_tests();
    }

    #[test]
    fn an_attached_payload_of_another_family_is_foreign_even_after_close() {
        reset_for_tests();
        let scope = crate::gc::RuntimeHandleScope::new();
        let hook = scope.root_nanbox_f64(crate::native_payload::alloc(
            &ASYNC_HOOK_FAMILY,
            AsyncHookPayload { index: usize::MAX },
            0,
            &[],
        ));
        for close in [false, true] {
            if close {
                crate::native_payload::close(hook.get_nanbox_f64(), &ASYNC_HOOK_FAMILY);
            }
            assert!(matches!(
                unsafe {
                    crate::native_payload::payload_mut_attached::<AsyncResourcePayload>(
                        hook.get_nanbox_f64(),
                        &ASYNC_RESOURCE_FAMILY,
                    )
                },
                Err(crate::native_payload::PayloadMiss::Foreign)
            ));
            assert!(
                !crate::native_payload::close_attached::<AsyncResourcePayload>(
                    hook.get_nanbox_f64(),
                    &ASYNC_RESOURCE_FAMILY,
                )
            );
        }
    }

    extern "C" fn throwing_lifecycle_hook(
        _closure: *const ClosureHeader,
        _this: crate::closure::JsThis,
        _async_id: f64,
    ) -> f64 {
        crate::exception::test_throw(73.0)
    }

    fn enable_throwing_lifecycle_hook(before_phase: bool) {
        let callback = js_closure_alloc(crate::fn_info!(throwing_lifecycle_hook, 1), 0);
        let mut callbacks = HookCallbacks::empty();
        if before_phase {
            callbacks.before = callback;
        } else {
            callbacks.after = callback;
        }
        HOOKS.with(|hooks| {
            hooks.borrow_mut().push(HookRecord {
                callbacks,
                enabled: true,
                track_promises: false,
                occupied: true,
                order: 1,
                object: 0,
            })
        });
        ANY_HOOK_ENABLED.arm();
        HOOKS_ACTIVE.with(|c| c.set(1));
    }

    // #7680: no lock needed here anymore. The per-test globals isolate this
    // thread's reset and resource-id sequence from concurrent tests.
    #[test]
    fn resource_ids_are_monotonic_even_without_hooks() {
        reset_for_tests();
        let a = init_resource("A", TAG_UNDEFINED_F64, true);
        let b = init_resource("B", TAG_UNDEFINED_F64, true);
        assert!(a.async_id > 1);
        assert_eq!(public_async_id(b.async_id), public_async_id(a.async_id) + 1);
    }

    #[test]
    fn before_after_restore_execution_ids() {
        reset_for_tests();
        let ids = init_resource("A", TAG_UNDEFINED_F64, true);
        before(ids.async_id, ids.trigger_async_id);
        assert_eq!(execution_async_id_u64(), ids.async_id);
        after(ids.async_id);
        assert_eq!(execution_async_id_u64(), 0);
    }

    #[test]
    fn resource_scope_restores_context_when_lifecycle_hooks_throw() {
        for before_phase in [true, false] {
            let storage = crate::async_context::AsyncLocalStoragePayload::default();
            let store = storage.token();
            reset_for_tests();
            crate::async_context::clear_store(store);
            crate::async_context::enter_with(store, 11.0);
            let ids = init_resource("throwing-scope", TAG_UNDEFINED_F64, true);
            crate::async_context::enter_with(store, 22.0);
            enable_throwing_lifecycle_hook(before_phase);

            let mut completion_ran = false;
            let outcome = try_run_resource_scope(ids, || {
                completion_ran = true;
                TAG_UNDEFINED_F64
            });

            assert_eq!(outcome.unwrap_err().value().to_bits(), 73.0f64.to_bits());
            assert_eq!(completion_ran, !before_phase);
            assert_eq!(execution_async_id_u64(), 0);
            assert!(EXECUTION_STACK.with(|stack| stack.borrow().is_empty()));
            assert_eq!(crate::async_context::get_store(store), Some(22.0));
            crate::async_context::clear_store(store);
        }
        reset_for_tests();
    }

    #[test]
    fn resource_scope_prefers_completion_error_over_after_error() {
        reset_for_tests();
        let ids = init_resource("double-faulting-scope", TAG_UNDEFINED_F64, true);
        enable_throwing_lifecycle_hook(false);

        let outcome = try_run_resource_scope(ids, || crate::exception::test_throw(41.0));

        assert_eq!(outcome.unwrap_err().value().to_bits(), 41.0f64.to_bits());
        assert_eq!(execution_async_id_u64(), 0);
        assert!(EXECUTION_STACK.with(|stack| stack.borrow().is_empty()));
        reset_for_tests();
    }

    #[test]
    fn track_promises_filters_hooks_and_activity() {
        reset_for_tests();
        let mut callbacks = HookCallbacks::empty();
        callbacks.init = std::ptr::NonNull::<ClosureHeader>::dangling().as_ptr();
        HOOKS.with(|hooks| {
            hooks.borrow_mut().extend([
                HookRecord {
                    callbacks,
                    enabled: false,
                    track_promises: false,
                    occupied: true,
                    order: 1,
                    object: 0,
                },
                HookRecord {
                    callbacks,
                    enabled: false,
                    track_promises: true,
                    occupied: true,
                    order: 2,
                    object: 0,
                },
            ])
        });
        let suppressed_value = crate::native_payload::alloc(
            &ASYNC_HOOK_FAMILY,
            AsyncHookPayload { index: 0 },
            std::mem::size_of::<AsyncHookPayload>(),
            &[],
        );
        let tracked_value = crate::native_payload::alloc(
            &ASYNC_HOOK_FAMILY,
            AsyncHookPayload { index: 1 },
            std::mem::size_of::<AsyncHookPayload>(),
            &[],
        );
        let suppressed = crate::value::js_nanbox_get_pointer(suppressed_value);
        let tracked = crate::value::js_nanbox_get_pointer(tracked_value);
        js_async_hook_enable(suppressed);
        assert!(hooks_active());
        assert!(!promise_hooks_active());
        js_async_hook_enable(tracked);
        assert!(promise_hooks_active());
        assert_eq!(enabled_callbacks(false).len(), 2);
        assert_eq!(enabled_callbacks(true).len(), 1);
        js_async_hook_disable(tracked);
        assert!(hooks_active());
        assert!(!promise_hooks_active());
        js_async_hook_disable(suppressed);
        assert!(!hooks_active());
        reset_for_tests();
    }

    #[test]
    fn async_hooks_state_survives_a_foreign_reset_for_tests() {
        reset_for_tests();
        let ids = init_resource("survivor", TAG_UNDEFINED_F64, true);
        assert!(resource_tracked_for_test(ids.async_id));
        std::thread::spawn(reset_for_tests)
            .join()
            .expect("the clearing thread panicked");
        assert!(resource_tracked_for_test(ids.async_id));
        assert!(NEXT_ASYNC_ID.with(Cell::get) > public_async_id(ids.async_id));
        reset_for_tests();
    }

    #[test]
    fn native_async_resource_accepts_string_and_symbol_expandos() {
        reset_for_tests();
        let type_ptr = js_string_from_bytes(b"ExpandoResource".as_ptr(), 15);
        let type_value = crate::value::js_nanbox_string(type_ptr as i64);
        // #10926: `js_async_resource_new` hands JS the ordinary handle OBJECT
        // now, not the raw backing. The subject here is still the NATIVE
        // backing's expando side table, so resolve through the same entry
        // point every caller uses and keep going with the backing.
        let resource_object = js_async_resource_new(type_value, TAG_UNDEFINED_F64);
        let handle =
            resolve_async_resource_handle(crate::value::js_nanbox_get_pointer(resource_object))
                .expect("a freshly constructed AsyncResource must resolve to its backing");
        let resource = crate::value::js_nanbox_pointer(handle);
        let symbol = unsafe { crate::symbol::js_symbol_new_empty() };
        unsafe {
            crate::symbol::js_object_set_symbol_property(resource, symbol, TAG_UNDEFINED_F64);
        }
        crate::value::js_dyn_index_set(resource, symbol, 41.0);
        assert_eq!(
            unsafe { crate::symbol::js_object_get_symbol_property(resource, symbol) }.to_bits(),
            41.0f64.to_bits()
        );
        let name_ptr = js_string_from_bytes(b"label".as_ptr(), 5);
        let name = crate::value::js_nanbox_string(name_ptr as i64);
        crate::proxy::js_put_value_set(resource, name, 42.0, resource, 1);
        assert_eq!(
            crate::object::js_object_get_field_by_name_f64(handle as *const ObjectHeader, name_ptr)
                .to_bits(),
            42.0f64.to_bits()
        );
        reset_for_tests();
    }
}
