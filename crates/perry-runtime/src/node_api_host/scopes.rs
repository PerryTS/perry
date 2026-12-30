use super::*;
use std::ffi::{c_char, c_void};
use std::sync::Mutex;

#[derive(Clone, Copy)]
enum Release {
    Unref,
    Delete,
}

struct ForeignRelease {
    env: usize,
    reference: usize,
    release: Release,
}

/// References that an addon gave up on a thread that is not their own.
/// node-addon-api ends the process when such a call fails, and Node lets it
/// pass, so the owner does the work at its next turn.
static FOREIGN_RELEASES: Mutex<Vec<ForeignRelease>> = Mutex::new(Vec::new());

fn foreign_releases() -> std::sync::MutexGuard<'static, Vec<ForeignRelease>> {
    FOREIGN_RELEASES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn release_on_owner(env: NapiEnv, reference: NapiRef, release: Release) -> NapiStatus {
    if env.is_null() || reference.is_null() {
        return NapiStatus::InvalidArg;
    }
    foreign_releases().push(ForeignRelease {
        env: env as usize,
        reference: reference as usize,
        release,
    });
    crate::event_pump::js_notify_main_thread();
    NapiStatus::Ok
}

/// Drop what is queued for `env`: when it ends, and again when a new one takes
/// its address, as an addon thread may release after the end.
pub(super) fn forget_foreign_releases(env: NapiEnv) {
    foreign_releases().retain(|entry| entry.env != env as usize);
}

/// Carry out what other threads released of this thread's environment.
pub(super) fn drain_foreign_releases() -> i32 {
    let mut ready = Vec::new();
    {
        let mut queue = foreign_releases();
        if queue.is_empty() {
            return 0;
        }
        queue.retain(|entry| {
            let own = with_env(entry.env as NapiEnv, |_| ()).is_some();
            if own {
                ready.push((entry.env, entry.reference, entry.release));
            }
            !own
        });
    }
    for &(env, reference, release) in &ready {
        let (env, reference) = (env as NapiEnv, reference as NapiRef);
        unsafe {
            match release {
                Release::Unref => napi_reference_unref(env, reference, std::ptr::null_mut()),
                Release::Delete => napi_delete_reference(env, reference),
            };
        }
    }
    ready.len() as i32
}

fn open_scope(env: NapiEnv, escapable: bool, result: *mut *mut c_void) -> NapiStatus {
    if result.is_null() {
        return set_status(env, NapiStatus::InvalidArg, "result must not be null");
    }
    enter(env, |env| {
        unsafe { *result = env.open_handle_scope(escapable) };
        env.set_status(NapiStatus::Ok, "napi_ok")
    })
}

fn close_scope(env: NapiEnv, scope: *mut c_void, escapable: bool) -> NapiStatus {
    if scope.is_null() {
        return set_status(env, NapiStatus::InvalidArg, "scope must not be null");
    }
    with_env_mut(env, |env| {
        let Some(record) = env.innermost_scope(scope) else {
            return env.set_status(
                NapiStatus::HandleScopeMismatch,
                "handle scopes must close in LIFO order",
            );
        };
        if record.escapable != escapable {
            return env.set_status(
                NapiStatus::HandleScopeMismatch,
                "handle scope kind mismatch",
            );
        }
        env.close_innermost_scope();
        env.set_status(NapiStatus::Ok, "napi_ok")
    })
    .unwrap_or(NapiStatus::InvalidArg)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_open_handle_scope(
    env: NapiEnv,
    result: *mut NapiHandleScope,
) -> NapiStatus {
    open_scope(env, false, result)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_close_handle_scope(
    env: NapiEnv,
    scope: NapiHandleScope,
) -> NapiStatus {
    close_scope(env, scope, false)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_open_escapable_handle_scope(
    env: NapiEnv,
    result: *mut NapiEscapableHandleScope,
) -> NapiStatus {
    open_scope(env, true, result)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_close_escapable_handle_scope(
    env: NapiEnv,
    scope: NapiEscapableHandleScope,
) -> NapiStatus {
    close_scope(env, scope, true)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_escape_handle(
    env: NapiEnv,
    scope: NapiEscapableHandleScope,
    escapee: NapiValue,
    result: *mut NapiValue,
) -> NapiStatus {
    if scope.is_null() || result.is_null() {
        return set_status(
            env,
            NapiStatus::InvalidArg,
            "scope and result must not be null",
        );
    }
    let Ok(bits) = value_bits(env, escapee) else {
        return set_status(env, NapiStatus::InvalidArg, "escapee is not a live handle");
    };
    let escaped = with_env_mut(env, |env| {
        let Some(record) = env.innermost_scope(scope) else {
            return Err(NapiStatus::HandleScopeMismatch);
        };
        if !record.escapable {
            return Err(NapiStatus::HandleScopeMismatch);
        }
        if record.escaped {
            return Err(NapiStatus::EscapeCalledTwice);
        }
        record.escaped = true;
        // The parent's reserved slot, just below this scope's base.
        let reserved = record.base - 1;
        Ok(env.write_slot(reserved, bits))
    });
    match escaped {
        Some(Ok(handle)) => {
            *result = handle;
            ok(env)
        }
        Some(Err(NapiStatus::EscapeCalledTwice)) => set_status(
            env,
            NapiStatus::EscapeCalledTwice,
            "an escapable handle scope may escape only once",
        ),
        Some(Err(status)) => set_status(env, status, "handle scope mismatch"),
        None => NapiStatus::InvalidArg,
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_create_reference(
    env: NapiEnv,
    value: NapiValue,
    initial_refcount: u32,
    result: *mut NapiRef,
) -> NapiStatus {
    if result.is_null() {
        return set_status(env, NapiStatus::InvalidArg, "result must not be null");
    }
    let Ok(bits) = value_bits(env, value) else {
        return set_status(env, NapiStatus::InvalidArg, "value is not a live handle");
    };
    let weak = initial_refcount == 0 && weak_reference_target(bits);
    let reference = with_env_mut(env, |env| {
        let mut record = Box::new(ReferenceRecord {
            env_serial: env.serial,
            value_bits: bits,
            weak,
            refcount: initial_refcount,
            deleted: false,
            finalizer_link: None,
        });
        let ptr = (&mut *record) as *mut ReferenceRecord as NapiRef;
        env.reference_lookup
            .insert(ptr as usize, env.references.len());
        env.references.push(record);
        ptr
    });
    let Some(reference) = reference else {
        return NapiStatus::InvalidArg;
    };
    *result = reference;
    ok(env)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_delete_reference(
    env: NapiEnv,
    reference: NapiRef,
) -> NapiStatus {
    let deleted = with_env_mut(env, |env| {
        let Some(reference) = env.reference_mut(reference) else {
            return Err(env.set_status(NapiStatus::InvalidArg, "reference is not live"));
        };
        let finalizer_link = reference.finalizer_link.take();
        reference.deleted = true;
        reference.value_bits = crate::value::TAG_UNDEFINED;
        reference.weak = false;
        Ok(finalizer_link)
    });
    match deleted {
        Some(Ok(link)) => {
            if let Some((holder, id)) = link {
                super::metadata::cancel_finalizer_link(holder, id);
            }
            ok(env)
        }
        Some(Err(status)) => status,
        None => release_on_owner(env, reference, Release::Delete),
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_reference_ref(
    env: NapiEnv,
    reference: NapiRef,
    result: *mut u32,
) -> NapiStatus {
    with_env_mut(env, |env| {
        let Some(reference) = env.reference_mut(reference) else {
            return env.set_status(NapiStatus::InvalidArg, "reference is not live");
        };
        if reference.weak {
            // node: a collected weak reference stays empty and answers 0.
            if crate::value::JSValue::from_bits(reference.value_bits).is_undefined() {
                if !result.is_null() {
                    *result = 0;
                }
                return env.set_status(NapiStatus::Ok, "napi_ok");
            }
            // The weak target becomes strong through a read: shade it (#7900).
            crate::gc::gc_weak_read_shade(reference.value_bits);
        }
        let Some(next) = reference.refcount.checked_add(1) else {
            return env.set_status(NapiStatus::GenericFailure, "reference count overflow");
        };
        reference.weak = false;
        reference.refcount = next;
        if !result.is_null() {
            *result = reference.refcount;
        }
        env.set_status(NapiStatus::Ok, "napi_ok")
    })
    .unwrap_or(NapiStatus::InvalidArg)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_reference_unref(
    env: NapiEnv,
    reference: NapiRef,
    result: *mut u32,
) -> NapiStatus {
    with_env_mut(env, |env| {
        let Some(reference) = env.reference_mut(reference) else {
            return env.set_status(NapiStatus::InvalidArg, "reference is not live");
        };
        if reference.refcount == 0 {
            return env.set_status(
                NapiStatus::GenericFailure,
                "reference count is already zero",
            );
        }
        reference.refcount -= 1;
        if reference.refcount == 0 {
            reference.weak = weak_reference_target(reference.value_bits);
        }
        if !result.is_null() {
            *result = reference.refcount;
        }
        env.set_status(NapiStatus::Ok, "napi_ok")
    })
    .unwrap_or_else(|| {
        // Only the owner may read the count.
        if !result.is_null() {
            *result = 0;
        }
        release_on_owner(env, reference, Release::Unref)
    })
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_get_reference_value(
    env: NapiEnv,
    reference: NapiRef,
    result: *mut NapiValue,
) -> NapiStatus {
    if result.is_null() {
        return set_status(env, NapiStatus::InvalidArg, "result must not be null");
    }
    let record = with_env(env, |env| {
        env.reference(reference)
            .map(|record| (record.value_bits, record.weak))
    });
    let Some(Some((bits, weak))) = record else {
        return set_status(env, NapiStatus::InvalidArg, "reference is not live");
    };
    if weak {
        if crate::value::JSValue::from_bits(bits).is_undefined() {
            *result = std::ptr::null_mut();
            return ok(env);
        }
        // A weak target handed out as a handle is a strong read (#7900).
        crate::gc::gc_weak_read_shade(bits);
    }
    let Ok(handle) = add_handle(env, bits) else {
        return NapiStatus::InvalidArg;
    };
    *result = handle;
    ok(env)
}

fn weak_reference_target(bits: u64) -> bool {
    let value = f64::from_bits(bits);
    unsafe {
        crate::object::object_ops::value_is_object_like(value)
            || crate::symbol::js_is_symbol(value) != 0
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_throw(env: NapiEnv, error: NapiValue) -> NapiStatus {
    let Ok(bits) = value_bits(env, error) else {
        return set_status(env, NapiStatus::InvalidArg, "error is not a live handle");
    };
    if with_env_mut(env, |env| env.pending_exception_bits = Some(bits)).is_none() {
        return NapiStatus::InvalidArg;
    }
    ok(env)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_is_exception_pending(
    env: NapiEnv,
    result: *mut bool,
) -> NapiStatus {
    if result.is_null() {
        return set_status(env, NapiStatus::InvalidArg, "result must not be null");
    }
    *result = pending_exception(env).is_some();
    ok(env)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_get_and_clear_last_exception(
    env: NapiEnv,
    result: *mut NapiValue,
) -> NapiStatus {
    if result.is_null() {
        return set_status(env, NapiStatus::InvalidArg, "result must not be null");
    }
    let pending = with_env_mut(env, |env| env.pending_exception_bits.take());
    let Some(pending) = pending else {
        return NapiStatus::InvalidArg;
    };
    *result = match pending {
        Some(bits) => add_handle(env, bits).expect("validated environment disappeared"),
        None => std::ptr::null_mut(),
    };
    ok(env)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_fatal_error(
    location: *const c_char,
    location_len: usize,
    message: *const c_char,
    message_len: usize,
) -> ! {
    fn bytes(ptr: *const c_char, len: usize) -> String {
        if ptr.is_null() {
            return String::new();
        }
        let len = if len == NAPI_AUTO_LENGTH {
            unsafe { std::ffi::CStr::from_ptr(ptr).to_bytes().len() }
        } else {
            len
        };
        String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len) })
            .into_owned()
    }
    eprintln!(
        "Perry Node-API fatal error at {}: {}",
        bytes(location, location_len),
        bytes(message, message_len)
    );
    std::process::abort()
}
