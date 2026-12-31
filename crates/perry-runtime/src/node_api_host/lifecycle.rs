use super::*;
use crate::async_hook_slots::AsyncResourceIds;
use crate::value::JSValue;
use std::ffi::{c_char, c_void};
use std::sync::Arc;
use std::sync::LazyLock;

pub type NapiCleanupHook = Option<unsafe extern "C" fn(*mut c_void)>;
pub type NapiAsyncCleanupHook =
    Option<unsafe extern "C" fn(NapiAsyncCleanupHookHandle, *mut c_void)>;

pub(crate) struct AsyncContextRecord {
    pub env_serial: u64,
    pub ids: AsyncResourceIds,
}

pub(crate) struct CallbackScopeRecord {
    pub env_serial: u64,
    pub closed: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct CleanupHookRecord {
    pub callback: usize,
    pub argument: usize,
    /// Position in the environment's cleanup queue (`Env::cleanup_order`).
    pub order: u64,
}

pub(crate) struct AsyncCleanupHookRecord {
    pub env_serial: u64,
    pub callback: usize,
    pub argument: usize,
    pub active: bool,
    /// Position in the environment's cleanup queue (`Env::cleanup_order`).
    pub order: u64,
}

pub(crate) struct InstanceDataRecord {
    pub data: usize,
    pub finalizer: Option<super::metadata::FinalizerRecord>,
}

#[repr(C)]
pub struct NapiNodeVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub release: *const c_char,
}

unsafe impl Send for NapiNodeVersion {}
unsafe impl Sync for NapiNodeVersion {}

/// The Node release Perry presents (`perry_abi::node_release`), as Node's
/// `napi_get_node_version` reports its own: `{ major, minor, patch, "node" }`.
static NODE_VERSION: LazyLock<NapiNodeVersion> = LazyLock::new(|| NapiNodeVersion {
    major: perry_abi::node_release::NODE_MAJOR,
    minor: perry_abi::node_release::NODE_MINOR,
    patch: perry_abi::node_release::NODE_PATCH,
    release: c"node".as_ptr(),
});

fn string_value(env: NapiEnv, value: NapiValue) -> Result<String, NapiStatus> {
    let bits = value_bits(env, value)?;
    if !JSValue::from_bits(bits).is_any_string() {
        return Err(NapiStatus::StringExpected);
    }
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let Some((pointer, length)) =
        crate::string::str_bytes_from_jsvalue(f64::from_bits(bits), &mut scratch)
    else {
        return Err(NapiStatus::StringExpected);
    };
    let bytes = if length == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(pointer, length as usize) }
    };
    Ok(String::from_utf8_lossy(bytes).into_owned())
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_async_init(
    env: NapiEnv,
    async_resource: NapiValue,
    async_resource_name: NapiValue,
    result: *mut NapiAsyncContext,
) -> NapiStatus {
    if result.is_null() {
        return set_status(env, NapiStatus::InvalidArg, "result must not be null");
    }
    let resource_bits = if async_resource.is_null() {
        crate::value::TAG_UNDEFINED
    } else {
        match value_bits(env, async_resource) {
            Ok(bits) => bits,
            Err(status) => return set_status(env, status, "resource is not a live handle"),
        }
    };
    let name = match string_value(env, async_resource_name) {
        Ok(name) => name,
        Err(status) => return set_status(env, status, "resource name must be a string"),
    };
    let ids = crate::async_hook_slots::init_resource(&name, f64::from_bits(resource_bits), true);
    let context = with_env_mut(env, |env| {
        let mut record = Box::new(AsyncContextRecord {
            env_serial: env.serial,
            ids,
        });
        let pointer = (&mut *record) as *mut AsyncContextRecord as NapiAsyncContext;
        env.async_context_lookup
            .insert(pointer as usize, env.async_contexts.len());
        env.async_contexts.push(record);
        pointer
    });
    let Some(context) = context else {
        return NapiStatus::InvalidArg;
    };
    *result = context;
    ok(env)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_async_destroy(
    env: NapiEnv,
    context: NapiAsyncContext,
) -> NapiStatus {
    let ids = with_env_mut(env, |env| env.take_async_context(context)).flatten();
    let Some(ids) = ids else {
        return set_status(env, NapiStatus::InvalidArg, "async context is not live");
    };
    match catch_value_call(env, || {
        crate::async_hook_slots::destroy(ids.async_id);
        f64::from_bits(crate::value::TAG_UNDEFINED)
    }) {
        Ok(_) => ok(env),
        Err(status) => status,
    }
}

/// The receiver of a callback as an object. `undefined` and `null` are none:
/// the call ends there, with a `TypeError` pending.
unsafe fn callback_receiver(env: NapiEnv, recv: NapiValue) -> Result<NapiValue, NapiStatus> {
    let bits = value_bits(env, recv)
        .map_err(|status| set_status(env, status, "receiver is not a live handle"))?;
    if matches!(bits, crate::value::TAG_UNDEFINED | crate::value::TAG_NULL) {
        napi_throw_type_error(
            env,
            std::ptr::null(),
            c"Cannot convert undefined or null to object".as_ptr(),
        );
        return Err(set_status(
            env,
            NapiStatus::ObjectExpected,
            "receiver must be an object",
        ));
    }
    let mut object = std::ptr::null_mut();
    match napi_coerce_to_object(env, recv, &mut object) {
        NapiStatus::Ok => Ok(object),
        status => Err(status),
    }
}

/// `napi_make_callback` without a context: async id 0 with the receiver as
/// its resource, an empty `AsyncLocalStorage` and no before or after hook.
unsafe fn make_contextless_callback(
    env: NapiEnv,
    recv: NapiValue,
    function: NapiValue,
    argc: usize,
    argv: *const NapiValue,
    result: *mut NapiValue,
) -> NapiStatus {
    let resource = match value_bits(env, recv) {
        Ok(bits) => bits,
        Err(status) => return set_status(env, status, "receiver is not a live handle"),
    };
    let ids = crate::async_hook_slots::AsyncResourceIds {
        async_id: 0,
        trigger_async_id: 0,
    };
    if let Err(error) = crate::async_hook_slots::try_enter_resource_scope(ids) {
        return store_pending_exception(env, error.value().to_bits());
    }
    crate::async_hook_slots::enter_id_zero(f64::from_bits(resource));
    let call_status = napi_call_function(env, recv, function, argc, argv, result);
    crate::async_hook_slots::unwind_execution_scope();
    let leave = crate::async_hook_slots::try_leave_resource_scope(0);
    if call_status != NapiStatus::Ok {
        return call_status;
    }
    if let Err(error) = leave {
        return store_pending_exception(env, error.value().to_bits());
    }
    ok(env)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_make_callback(
    env: NapiEnv,
    context: NapiAsyncContext,
    recv: NapiValue,
    function: NapiValue,
    argc: usize,
    argv: *const NapiValue,
    result: *mut NapiValue,
) -> NapiStatus {
    let recv = match callback_receiver(env, recv) {
        Ok(recv) => recv,
        Err(status) => return status,
    };
    if context.is_null() {
        return make_contextless_callback(env, recv, function, argc, argv, result);
    }
    let ids = with_env(env, |env| {
        env.async_context(context).map(|record| record.ids)
    })
    .flatten();
    let Some(ids) = ids else {
        return set_status(env, NapiStatus::InvalidArg, "async context is not live");
    };
    if let Err(error) = crate::async_hook_slots::try_enter_resource_scope(ids) {
        return store_pending_exception(env, error.value().to_bits());
    }
    let call_status = napi_call_function(env, recv, function, argc, argv, result);
    let leave = crate::async_hook_slots::try_leave_resource_scope(ids.async_id);
    if call_status != NapiStatus::Ok {
        return call_status;
    }
    if let Err(error) = leave {
        return store_pending_exception(env, error.value().to_bits());
    }
    ok(env)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_open_callback_scope(
    env: NapiEnv,
    resource_object: NapiValue,
    context: NapiAsyncContext,
    result: *mut NapiCallbackScope,
) -> NapiStatus {
    if result.is_null() || (!resource_object.is_null() && value_bits(env, resource_object).is_err())
    {
        return set_status(
            env,
            NapiStatus::InvalidArg,
            "callback scope arguments are invalid",
        );
    }
    if with_env(env, |env| env.async_context(context).is_some()) != Some(true) {
        return set_status(env, NapiStatus::InvalidArg, "async context is not live");
    }
    let scope = with_env_mut(env, |env| {
        let mut record = Box::new(CallbackScopeRecord {
            env_serial: env.serial,
            closed: false,
        });
        let pointer = (&mut *record) as *mut CallbackScopeRecord as NapiCallbackScope;
        env.callback_scope_stack
            .push(env.callback_scope_tokens.len());
        env.callback_scope_tokens.push(record);
        pointer
    });
    let Some(scope) = scope else {
        return NapiStatus::InvalidArg;
    };
    *result = scope;
    ok(env)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_close_callback_scope(
    env: NapiEnv,
    scope: NapiCallbackScope,
) -> NapiStatus {
    if scope.is_null() {
        return set_status(
            env,
            NapiStatus::InvalidArg,
            "callback scope must not be null",
        );
    }
    with_env_mut(env, |env| {
        let Some(&top) = env.callback_scope_stack.last() else {
            return env.set_status(
                NapiStatus::CallbackScopeMismatch,
                "callback scopes must close in LIFO order",
            );
        };
        let Some(record) = env.callback_scope_tokens.get_mut(top).map(Box::as_mut) else {
            return env.set_status(NapiStatus::InvalidArg, "callback scope is unknown");
        };
        if !std::ptr::eq(record, scope.cast::<CallbackScopeRecord>())
            || record.env_serial != env.serial
            || record.closed
        {
            return env.set_status(
                NapiStatus::CallbackScopeMismatch,
                "callback scopes must close in LIFO order",
            );
        }
        record.closed = true;
        env.callback_scope_stack.pop();
        env.set_status(NapiStatus::Ok, "napi_ok")
    })
    .unwrap_or(NapiStatus::InvalidArg)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_set_instance_data(
    env: NapiEnv,
    data: *mut c_void,
    finalize_cb: NapiFinalize,
    finalize_hint: *mut c_void,
) -> NapiStatus {
    let replacement = InstanceDataRecord {
        data: data as usize,
        finalizer: super::metadata::finalizer(finalize_cb, data, finalize_hint),
    };
    let replaced = with_env_mut(env, |env| {
        env.instance_data = Some(replacement);
    });
    if replaced.is_none() {
        return NapiStatus::InvalidArg;
    }
    ok(env)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_get_instance_data(
    env: NapiEnv,
    result: *mut *mut c_void,
) -> NapiStatus {
    if result.is_null() {
        return set_status(env, NapiStatus::InvalidArg, "result must not be null");
    }
    let data = with_env(env, |env| env.instance_data.as_ref().map(|data| data.data));
    let Some(data) = data else {
        return NapiStatus::InvalidArg;
    };
    *result = data.unwrap_or(0) as *mut c_void;
    ok(env)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_add_env_cleanup_hook(
    env: NapiEnv,
    callback: NapiCleanupHook,
    argument: *mut c_void,
) -> NapiStatus {
    let Some(callback) = callback else {
        return set_status(env, NapiStatus::InvalidArg, "cleanup hook must not be null");
    };
    if with_env_mut(env, |env| {
        let order = env.next_cleanup_order();
        env.cleanup_hooks.push(CleanupHookRecord {
            callback: callback as usize,
            argument: argument as usize,
            order,
        });
    })
    .is_none()
    {
        return NapiStatus::InvalidArg;
    }
    ok(env)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_remove_env_cleanup_hook(
    env: NapiEnv,
    callback: NapiCleanupHook,
    argument: *mut c_void,
) -> NapiStatus {
    let Some(callback) = callback else {
        return set_status(env, NapiStatus::InvalidArg, "cleanup hook must not be null");
    };
    let removed = with_env_mut(env, |env| {
        env.cleanup_hooks
            .iter()
            .rposition(|hook| {
                hook.callback == callback as usize && hook.argument == argument as usize
            })
            .map(|index| env.cleanup_hooks.remove(index))
            .is_some()
    });
    match removed {
        Some(true) => ok(env),
        Some(false) => set_status(
            env,
            NapiStatus::InvalidArg,
            "cleanup hook was not registered",
        ),
        None => NapiStatus::InvalidArg,
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_add_async_cleanup_hook(
    env: NapiEnv,
    callback: NapiAsyncCleanupHook,
    argument: *mut c_void,
    result: *mut NapiAsyncCleanupHookHandle,
) -> NapiStatus {
    // The removal handle is optional, as in Node: the hook receives it too.
    let Some(callback) = callback else {
        return set_status(
            env,
            NapiStatus::InvalidArg,
            "async cleanup callback must not be null",
        );
    };
    let handle = with_env_mut(env, |env| {
        let order = env.next_cleanup_order();
        let mut record = Box::new(AsyncCleanupHookRecord {
            env_serial: env.serial,
            callback: callback as usize,
            argument: argument as usize,
            active: true,
            order,
        });
        let pointer = (&mut *record) as *mut AsyncCleanupHookRecord as NapiAsyncCleanupHookHandle;
        env.async_cleanup_lookup
            .insert(pointer as usize, env.async_cleanup_hooks.len());
        env.async_cleanup_hooks.push(record);
        pointer
    });
    let Some(handle) = handle else {
        return NapiStatus::InvalidArg;
    };
    if !result.is_null() {
        *result = handle;
    }
    ok(env)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_remove_async_cleanup_hook(
    handle: NapiAsyncCleanupHookHandle,
) -> NapiStatus {
    let env = current_env();
    with_env_mut(env, |env| {
        let Some(&index) = env.async_cleanup_lookup.get(&(handle as usize)) else {
            return env.set_status(NapiStatus::InvalidArg, "async cleanup hook is unknown");
        };
        let Some(record) = env.async_cleanup_hooks.get_mut(index).map(Box::as_mut) else {
            return env.set_status(NapiStatus::InvalidArg, "async cleanup hook is unknown");
        };
        if record.env_serial != env.serial || !record.active {
            return env.set_status(NapiStatus::InvalidArg, "async cleanup hook is not active");
        }
        record.active = false;
        env.set_status(NapiStatus::Ok, "napi_ok")
    })
    .unwrap_or(NapiStatus::InvalidArg)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_get_node_version(
    env: NapiEnv,
    result: *mut *const NapiNodeVersion,
) -> NapiStatus {
    if result.is_null() {
        return set_status(env, NapiStatus::InvalidArg, "result must not be null");
    }
    *result = &*NODE_VERSION;
    ok(env)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_get_uv_event_loop(
    env: NapiEnv,
    result: *mut *mut c_void,
) -> NapiStatus {
    if result.is_null() {
        return set_status(env, NapiStatus::InvalidArg, "result must not be null");
    }
    *result = std::ptr::null_mut();
    set_status(
        env,
        NapiStatus::GenericFailure,
        "Perry has no libuv event loop; direct uv_* use is unsupported",
    )
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_fatal_exception(env: NapiEnv, error: NapiValue) -> NapiStatus {
    let bits = match value_bits(env, error) {
        Ok(bits) => bits,
        Err(status) => return set_status(env, status, "error is not a live handle"),
    };
    if with_env_mut(env, |env| env.pending_exception_bits = Some(bits)).is_none() {
        return NapiStatus::InvalidArg;
    }
    ok(env)
}

/// One entry of the environment cleanup queue.
enum CleanupStep {
    Hook(usize, usize),
    AsyncHook(usize, usize, usize),
    Close(Arc<super::tsfn::ThreadsafeFunctionInner>),
}

/// Idempotent owning-agent shutdown. Cleanup callbacks and finalizers run only
/// after all internal borrows have been released.
pub fn shutdown_current_env() {
    // A worker that never loaded an addon has no environment to shut down.
    // Do not create one during retirement.
    let env_pointer = NODE_API_ENV.with(|cell| {
        cell.borrow_mut()
            .as_deref_mut()
            .map(|env| env as *mut Env as NapiEnv)
    });
    let Some(env_pointer) = env_pointer else {
        return;
    };
    let state = with_env_mut(env_pointer, |env| {
        if env.shutting_down {
            return None;
        }
        env.shutting_down = true;
        // Node's environment cleanup queue: cleanup hooks, async cleanup hooks
        // and thread-safe functions (each registers its own hook when it is
        // created) run newest first.
        let mut queue = env
            .cleanup_hooks
            .drain(..)
            .map(|hook| (hook.order, CleanupStep::Hook(hook.callback, hook.argument)))
            .collect::<Vec<_>>();
        queue.extend(
            env.async_cleanup_hooks
                .iter()
                .filter(|record| record.active)
                .map(|record| {
                    (
                        record.order,
                        CleanupStep::AsyncHook(
                            record.callback,
                            record.argument,
                            (&**record) as *const _ as usize,
                        ),
                    )
                }),
        );
        queue.extend(
            env.tsfns
                .iter()
                .map(|inner| (inner.cleanup_order(), CleanupStep::Close(Arc::clone(inner)))),
        );
        crate::cold_sort::sort_by_dyn(&mut queue, &mut |a, b| b.0.cmp(&a.0));
        Some((queue, env.instance_data.take()))
    })
    .flatten();
    let Some((queue, instance_data)) = state else {
        return;
    };
    super::async_work::settle_env_async_work(env_pointer);
    for (_, step) in queue {
        match step {
            CleanupStep::Hook(callback, argument) => {
                let callback: unsafe extern "C" fn(*mut c_void) =
                    unsafe { std::mem::transmute(callback) };
                unsafe {
                    callback(argument as *mut c_void);
                }
            }
            CleanupStep::AsyncHook(callback, argument, handle) => {
                let callback: unsafe extern "C" fn(NapiAsyncCleanupHookHandle, *mut c_void) =
                    unsafe { std::mem::transmute(callback) };
                unsafe {
                    callback(
                        handle as NapiAsyncCleanupHookHandle,
                        argument as *mut c_void,
                    );
                }
            }
            CleanupStep::Close(inner) => super::tsfn::close_for_shutdown(&inner),
        }
    }
    // A closed thread-safe function finalizes once its handle closes, after
    // the whole queue ran (Node closes the handles after draining it).
    super::process_pending();
    if let Some(instance_data) = instance_data
        && let Some(finalizer) = instance_data.finalizer
    {
        super::metadata::enqueue_finalizer(finalizer);
    }
    crate::buffer::enqueue_all_foreign_finalizers();
    super::metadata::enqueue_all_object_finalizers();
    super::process_pending();
    // A hook or a finalizer may have queued more.
    super::async_work::settle_env_async_work(env_pointer);
    super::scopes::forget_foreign_releases(env_pointer);
    super::loader::close_loaded_addons(env_pointer);
}
