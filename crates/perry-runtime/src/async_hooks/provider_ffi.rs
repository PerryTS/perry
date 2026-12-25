//! Exception-safe callback bridges for separately linked async providers.

use super::{
    destroy, init_resource, init_resource_with_trigger, try_enter_resource_scope,
    try_leave_resource_scope, AsyncResourceIds,
};

/// A native provider whose metadata lifetime follows an ordinary GC object.
/// The binding holds this object in JS state; its Rust payload holds only the
/// existing async ids. No socket registry or native owner address is created.
///
/// # Safety
/// type_ptr/type_len is UTF-8 valid for this call. MAX selects the current
/// execution id; every other trigger is passed through unchanged.
pub unsafe extern "C" fn js_async_hooks_owned_provider_new(
    type_ptr: *const u8,
    type_len: usize,
    trigger_async_id: u64,
) -> f64 {
    if type_ptr.is_null() {
        return super::TAG_UNDEFINED_F64;
    }
    let name = std::str::from_utf8_unchecked(std::slice::from_raw_parts(type_ptr, type_len));
    let trigger = if trigger_async_id == u64::MAX {
        super::execution_async_id_u64()
    } else {
        trigger_async_id
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    // Match the existing native-provider resource's observable prototype.
    let owner = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        crate::object::js_object_alloc_null_proto(0, 0) as i64,
    ));
    let payload = super::AsyncResourcePayload {
        ids: AsyncResourceIds {
            async_id: 0,
            trigger_async_id: trigger,
        },
    };
    if !crate::native_payload::attach_to_object(
        owner.get_nanbox_f64(),
        &super::ASYNC_RESOURCE_FAMILY,
        payload,
        std::mem::size_of::<super::AsyncResourcePayload>(),
    ) {
        return super::TAG_UNDEFINED_F64;
    }
    let kind = super::resource_state::Owner::Resource;
    let ids = if matches!(name, "WRITEWRAP" | "SHUTDOWNWRAP") {
        // A request belongs to the code that makes it, which has no execution
        // id after an `await`. Only a handle inherits from its trigger then.
        let _publication = crate::gc::GcSuppressScope::new();
        let context = crate::async_context::capture_context();
        super::init_metadata_in(context, name, owner.get_nanbox_f64(), trigger, kind)
    } else {
        super::init_resource_metadata(name, owner.get_nanbox_f64(), true, trigger, kind)
    };
    let raw = crate::value::js_nanbox_get_pointer(owner.get_nanbox_f64());
    if let Some(payload) = super::resource_payload(raw) {
        payload.ids = ids;
    }
    let _ = super::swap_resource_value(ids.async_id, super::TAG_UNDEFINED_F64);
    owner.get_nanbox_f64()
}

/// Emit init after the binding has published the provider as an ordinary JS
/// edge and copied its ids into native fields. An init hook can then close or
/// reopen the owner without leaving work that mutates its old native state.
pub extern "C" fn js_async_hooks_owned_provider_emit_init(resource: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let resource = scope.root_nanbox_f64(resource);
    let raw = crate::value::js_nanbox_get_pointer(resource.get_nanbox_f64());
    let Some(ids) = (unsafe { super::resource_payload(raw) }).map(|payload| payload.ids) else {
        return;
    };
    let name =
        super::resource_state::get(ids.async_id).map(|meta| unsafe { (*meta).type_name.clone() });
    if let Some(name) = name {
        super::emit_init(
            ids.async_id,
            &name,
            ids.trigger_async_id,
            resource.get_nanbox_f64(),
        );
    }
}

/// Run a native event in an owned provider's scope, including temporary
/// executionAsyncResource publication. Restore context and that publication
/// before returning an exception to the outer native event boundary.
pub(crate) fn owned_provider_scope(
    resource: f64,
    callback: impl FnOnce() -> f64,
) -> Result<f64, crate::exception::Caught> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(resource);
    owned_provider_scope_rooted(&scope, &owner, callback)
}

/// Share the event boundary's roots; before/after hooks may move its inputs.
pub(crate) fn owned_provider_scope_rooted(
    scope: &crate::gc::RuntimeHandleScope,
    owner: &crate::gc::RuntimeHandle<'_>,
    callback: impl FnOnce() -> f64,
) -> Result<f64, crate::exception::Caught> {
    if !crate::value::JSValue::from_bits(owner.get_nanbox_f64().to_bits()).is_pointer() {
        return crate::exception::catch_thrown(callback);
    }
    let raw = crate::value::js_nanbox_get_pointer(owner.get_nanbox_f64());
    let Some(ids) = (unsafe { super::resource_payload(raw) }).map(|payload| payload.ids) else {
        return crate::exception::catch_thrown(callback);
    };
    let previous = scope.root_nanbox_f64(super::swap_resource_value(
        ids.async_id,
        owner.get_nanbox_f64(),
    ));
    let outcome = super::try_run_resource_scope(ids, callback);
    // A returned exception/result may itself move while another native cleanup
    // runs, so keep it in the same handle scope until publication is restored.
    let value = match outcome {
        Ok(value) => Ok(scope.root_nanbox_f64(value)),
        Err(error) => Err(error.root(&scope)),
    };
    let _ = super::swap_resource_value(ids.async_id, previous.get_nanbox_f64());
    if value.is_err() {
        Err(value.as_ref().err().unwrap().caught())
    } else {
        Ok(value.ok().unwrap().get_nanbox_f64())
    }
}

/// End a JS-owned native provider after its terminal event. A hook exception
/// cannot retain its metadata; like other async-hook exceptions it is fatal.
pub extern "C" fn js_async_hooks_owned_provider_destroy(resource: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(resource);
    if !crate::value::JSValue::from_bits(owner.get_nanbox_f64().to_bits()).is_pointer() {
        return;
    }
    let raw = crate::value::js_nanbox_get_pointer(owner.get_nanbox_f64());
    let Some(id) = (unsafe { super::resource_payload(raw) }).map(|payload| payload.ids.async_id)
    else {
        return;
    };
    let outcome = crate::exception::catch_thrown(|| {
        destroy(id);
        super::TAG_UNDEFINED_F64
    });
    if let Err(error) = outcome {
        super::resource_state::forget(id);
        crate::exception::exit_on_uncaught(error.value());
    }
}

extern "C" fn deferred_destroy_step(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let captured = crate::closure::js_closure_get_capture_f64(closure, 0);
    let async_id = if crate::value::JSValue::from_bits(captured.to_bits()).is_pointer() {
        captured.to_bits() & crate::value::POINTER_MASK
    } else {
        captured as u64
    };
    let remaining = crate::closure::js_closure_get_capture_f64(closure, 1) as u32;
    if remaining == 0 {
        destroy(async_id);
    } else {
        schedule_deferred_destroy_step(async_id, remaining - 1);
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn schedule_deferred_destroy_step(async_id: u64, remaining: u32) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let captured = scope.root_nanbox_f64(if super::resource_state::get(async_id).is_some() {
        crate::value::js_nanbox_pointer(async_id as i64)
    } else {
        async_id as f64
    });
    let callback = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
        crate::fn_info!(deferred_destroy_step, 0; with_declared(0)),
        2,
    ));
    callback.with_mut_ptr(|callback| {
        crate::closure::js_closure_set_capture_f64(callback, 0, captured.get_nanbox_f64());
        crate::closure::js_closure_set_capture_f64(callback, 1, remaining as f64);
        crate::timer::schedule_native_immediate(callback as i64, &[], "Immediate");
    });
}

/// Retire a native provider after a fixed number of check phases. libuv handle
/// close callbacks do not fire synchronously with APIs such as `unwatchFile`
/// or one-shot zlib completion, so their destroy hooks must remain observable
/// only after the corresponding close turns have run.
pub fn defer_destroy_after_check_turns(async_id: u64, check_turns: u32) {
    if async_id == 0 {
        return;
    }
    if check_turns == 0 {
        destroy(async_id);
    } else {
        schedule_deferred_destroy_step(async_id, check_turns - 1);
    }
}

fn provider_ids(async_id: u64) -> AsyncResourceIds {
    let trigger_async_id = super::resource_state::get(async_id)
        .map(|meta| unsafe { (*meta).trigger_async_id })
        .unwrap_or(0);
    AsyncResourceIds {
        async_id,
        trigger_async_id,
    }
}

/// C ABI used by separately-linked native providers such as perry-ext-zlib.
pub unsafe extern "C" fn js_async_hooks_provider_init(type_ptr: *const u8, type_len: usize) -> u64 {
    if type_ptr.is_null() {
        return 0;
    }
    let type_name = std::str::from_utf8_unchecked(std::slice::from_raw_parts(type_ptr, type_len));
    if !super::hooks_active() {
        // No `init` hook receives the resource: `resource_state::resource`
        // makes it for the first `executionAsyncResource()` that asks.
        let id = super::init_resource_metadata(
            type_name,
            f64::from_bits(crate::value::TAG_HOLE),
            true,
            super::execution_async_id_u64(),
            super::resource_state::Owner::Scheduler,
        )
        .async_id;
        super::resource_state::acquire_native_lease(id, super::TAG_UNDEFINED_F64);
        return id;
    }
    let resource = crate::object::js_object_alloc_null_proto(0, 0);
    let id = init_resource(
        type_name,
        crate::value::js_nanbox_pointer(resource as i64),
        true,
    )
    .async_id;
    super::resource_state::acquire_native_lease(id, super::resource_state::resource(id));
    id
}

pub unsafe extern "C" fn js_async_hooks_provider_init_with_trigger(
    type_ptr: *const u8,
    type_len: usize,
    trigger_async_id: u64,
) -> u64 {
    if type_ptr.is_null() {
        return 0;
    }
    let type_name = std::str::from_utf8_unchecked(std::slice::from_raw_parts(type_ptr, type_len));
    let resource = crate::object::js_object_alloc_null_proto(0, 0);
    let id = init_resource_with_trigger(
        type_name,
        crate::value::js_nanbox_pointer(resource as i64),
        true,
        trigger_async_id,
    )
    .async_id;
    super::resource_state::acquire_native_lease(id, super::resource_state::resource(id));
    id
}

pub extern "C" fn js_async_hooks_provider_enter(async_id: u64) {
    if let Err(error) = try_enter_resource_scope(provider_ids(async_id)) {
        crate::exception::rethrow_caught(error);
    }
}

pub extern "C" fn js_async_hooks_provider_leave(async_id: u64) {
    if let Err(error) = try_leave_resource_scope(async_id) {
        crate::exception::rethrow_caught(error);
    }
}

pub extern "C" fn js_async_hooks_provider_destroy(async_id: u64) {
    destroy(async_id);
}

pub extern "C" fn js_async_hooks_provider_defer_destroy(async_id: u64, check_turns: u32) {
    defer_destroy_after_check_turns(async_id, check_turns);
}

/// Run an external-provider callback while guaranteeing that the provider
/// scope is restored before a JS exception resumes unwinding into generated
/// code. Rust `Drop` guards cannot provide this guarantee because Perry's JS
/// exception transport deliberately skips runtime Rust cleanup frames.
pub unsafe extern "C" fn js_async_hooks_provider_run_catching(
    async_id: u64,
    callback: unsafe extern "C" fn(*mut std::ffi::c_void) -> f64,
    data: *mut std::ffi::c_void,
) -> f64 {
    provider_run_catching(async_id, DestroyPolicy::Never, callback, data)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DestroyPolicy {
    Never,
    Always(u32),
    OnError(u32),
}

/// Variant used by terminal external-provider events. Teardown is scheduled
/// after scope restoration and before a caught JavaScript exception is
/// rethrown, so a throwing listener cannot strand the resource.
pub unsafe extern "C" fn js_async_hooks_provider_run_catching_deferred_destroy(
    async_id: u64,
    check_turns: u32,
    callback: unsafe extern "C" fn(*mut std::ffi::c_void) -> f64,
    data: *mut std::ffi::c_void,
) -> f64 {
    provider_run_catching(async_id, DestroyPolicy::Always(check_turns), callback, data)
}

/// Schedule terminal teardown only when scope entry, the callback, or scope
/// exit throws. This lets a multi-phase provider protect an early phase while
/// leaving its normal destroy timing to the final phase.
pub unsafe extern "C" fn js_async_hooks_provider_run_catching_deferred_destroy_on_error(
    async_id: u64,
    check_turns: u32,
    callback: unsafe extern "C" fn(*mut std::ffi::c_void) -> f64,
    data: *mut std::ffi::c_void,
) -> f64 {
    provider_run_catching(
        async_id,
        DestroyPolicy::OnError(check_turns),
        callback,
        data,
    )
}

unsafe fn provider_run_catching(
    async_id: u64,
    destroy_policy: DestroyPolicy,
    callback: unsafe extern "C" fn(*mut std::ffi::c_void) -> f64,
    data: *mut std::ffi::c_void,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    if let Err(error) = try_enter_resource_scope(provider_ids(async_id)) {
        let error = error.root(&scope);
        if let DestroyPolicy::Always(turns) | DestroyPolicy::OnError(turns) = destroy_policy {
            defer_destroy_after_check_turns(async_id, turns);
        }
        crate::exception::rethrow_caught(error.caught());
    }
    let outcome = crate::exception::catch_thrown(|| callback(data));
    let result = match outcome {
        Ok(value) => Ok(scope.root_nanbox_f64(value)),
        Err(error) => Err(error.root(&scope)),
    };
    let leave = try_leave_resource_scope(async_id);
    let leave_result = leave.err().map(|error| error.root(&scope));
    if let DestroyPolicy::Always(turns) = destroy_policy {
        defer_destroy_after_check_turns(async_id, turns);
    } else if let DestroyPolicy::OnError(turns) = destroy_policy {
        if result.is_err() || leave_result.is_some() {
            defer_destroy_after_check_turns(async_id, turns);
        }
    }
    if result.is_err() {
        crate::exception::rethrow_caught(result.as_ref().err().unwrap().caught());
    }
    if leave_result.is_some() {
        crate::exception::rethrow_caught(leave_result.as_ref().unwrap().caught());
    }
    result.ok().unwrap().get_nanbox_f64()
}

/// Provider callback wrapper for external EventEmitter-style dispatch. It
/// additionally roots the listener receiver for the duration of the callback
/// and can retire a one-shot provider before propagating a JavaScript
/// exception. `callback` makes its own JS calls and passes them the receiver
/// itself: nothing here binds `this` for it.
pub unsafe extern "C" fn js_async_hooks_provider_run_catching_with_this(
    async_id: u64,
    this_value: f64,
    destroy_after: i32,
    callback: unsafe extern "C" fn(*mut std::ffi::c_void) -> f64,
    data: *mut std::ffi::c_void,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let _receiver_root = scope.root_nanbox_f64(this_value);
    if let Err(error) = try_enter_resource_scope(provider_ids(async_id)) {
        let error = error.root(&scope);
        if destroy_after != 0 {
            let _ = crate::exception::catch_thrown(|| {
                destroy(async_id);
                f64::from_bits(crate::value::TAG_UNDEFINED)
            });
        }
        crate::exception::rethrow_caught(error.caught());
    }
    let outcome = crate::exception::catch_thrown(|| callback(data));
    let result = match outcome {
        Ok(value) => Ok(scope.root_nanbox_f64(value)),
        Err(error) => Err(error.root(&scope)),
    };
    let leave = try_leave_resource_scope(async_id);
    let leave_result = leave.err().map(|error| error.root(&scope));
    let destroy_outcome = (destroy_after != 0).then(|| {
        crate::exception::catch_thrown(|| {
            destroy(async_id);
            f64::from_bits(crate::value::TAG_UNDEFINED)
        })
    });
    let destroy_result = match destroy_outcome {
        Some(Err(error)) => Some(error.root(&scope)),
        _ => None,
    };
    if result.is_err() {
        crate::exception::rethrow_caught(result.as_ref().err().unwrap().caught());
    }
    if leave_result.is_some() {
        crate::exception::rethrow_caught(leave_result.as_ref().unwrap().caught());
    }
    if destroy_result.is_some() {
        crate::exception::rethrow_caught(destroy_result.as_ref().unwrap().caught());
    }
    result.ok().unwrap().get_nanbox_f64()
}

pub(crate) fn provider_enter_at(mark: usize, async_id: u64) {
    if let Err(error) = super::scopes::try_enter_resource_scope_at(mark, provider_ids(async_id)) {
        crate::exception::rethrow_caught(error);
    }
}

/// Create a provider whose whole life is one scope, and enter that scope.
/// Without an enabled hook it gets ids only: a state cell is old from birth,
/// so one per request would fill the old generation.
pub(crate) unsafe fn provider_begin_at(mark: usize, type_ptr: *const u8, type_len: usize) -> u64 {
    if super::hooks_active() {
        let id = js_async_hooks_provider_init(type_ptr, type_len);
        provider_enter_at(mark, id);
        return id;
    }
    let ids = super::reserve_resource_ids(super::execution_async_id_u64());
    if let Err(error) = super::scopes::try_enter_unobserved_scope_at(mark, ids) {
        crate::exception::rethrow_caught(error);
    }
    ids.async_id
}

/// Leave and destroy a provider made by [`provider_begin_at`].
pub extern "C" fn js_async_hooks_provider_end(async_id: u64) {
    js_async_hooks_provider_leave(async_id);
    super::destroy_scheduled(async_id);
}
