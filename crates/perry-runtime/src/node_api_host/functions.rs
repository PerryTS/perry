use super::*;
use crate::value::JSValue;
use std::ffi::{c_char, c_void};

pub type NapiCallback = Option<unsafe extern "C" fn(NapiEnv, NapiCallbackInfo) -> NapiValue>;

fn callback_info<R>(
    env: NapiEnv,
    info: NapiCallbackInfo,
    f: impl FnOnce(&CallbackInfoRecord) -> R,
) -> Option<R> {
    if info.is_null() {
        return None;
    }
    with_env(env, |env| {
        let address = info as usize;
        if !env.active_callback_infos.contains(&address) {
            return None;
        }
        let info = unsafe { &*info.cast::<CallbackInfoRecord>() };
        (info.env_serial == env.serial).then(|| f(info))
    })
    .flatten()
}

fn current_callback_record(index: usize) -> Option<NativeCallbackRecord> {
    let env = current_env();
    with_env(env, |env| {
        env.callbacks.get(index).map(|record| NativeCallbackRecord {
            callback: record.callback,
            data: record.data,
            module: record.module,
            class: record.class,
        })
    })
    .flatten()
}

/// The receiver an API function of V8 sees: that of a sloppy function.
fn sloppy_receiver(this: f64) -> f64 {
    let value = JSValue::from_bits(this.to_bits());
    if value.is_undefined() || value.is_null() {
        crate::object::js_get_global_this()
    } else {
        crate::object::js_object_coerce(this)
    }
}

extern "C" fn napi_callback_thunk(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    arguments: f64,
) -> f64 {
    let constructing = crate::object::take_construct_callee(closure);
    let env = current_env();
    let callback_index = crate::closure::js_closure_get_capture_ptr(closure, 0).max(0) as usize;
    let Some(callback) = current_callback_record(callback_index) else {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    // The signature of a prototype method: only an object that `[[Construct]]`
    // of the class made is a receiver.
    if let Some(class) = callback.class {
        if class != callback_index {
            if !constructing && !super::metadata::is_of_class(this.0, class) {
                crate::collection_iter::throw_type_error("Illegal invocation");
            }
        } else if constructing {
            super::metadata::set_class(this.0, class);
        }
    }
    let callback_data = callback.data;
    let native_callback: unsafe extern "C" fn(NapiEnv, NapiCallbackInfo) -> NapiValue =
        unsafe { std::mem::transmute(callback.callback) };

    let mut scope = std::ptr::null_mut();
    if unsafe { napi_open_handle_scope(env, &mut scope) } != NapiStatus::Ok {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }

    let mut argument_handles = Vec::new();
    let arguments_ptr =
        crate::value::js_nanbox_get_pointer(arguments) as *const crate::array::ArrayHeader;
    if !arguments_ptr.is_null() {
        let length = crate::array::js_array_length(arguments_ptr);
        argument_handles.reserve(length as usize);
        for index in 0..length {
            let bits = crate::array::js_array_get_f64(arguments_ptr, index).to_bits();
            if let Ok(handle) = add_handle(env, bits) {
                argument_handles.push(handle);
            }
        }
    }
    let this_bits = sloppy_receiver(this.as_f64()).to_bits();
    let this_value = add_handle(env, this_bits).unwrap_or_default();
    let new_target = if constructing {
        add_handle(env, crate::object::js_new_target_get().to_bits()).unwrap_or_default()
    } else {
        std::ptr::null_mut()
    };

    let mut info = Box::new(CallbackInfoRecord {
        env_serial: with_env(env, |env| env.serial).unwrap_or_default(),
        args: argument_handles,
        this_value,
        data: callback_data,
        new_target,
    });
    let info_ptr = (&mut *info) as *mut CallbackInfoRecord as NapiCallbackInfo;
    // The callback runs attributed to the addon that created the function.
    // The switch rides on the borrows this trampoline already takes, so a
    // native call pays no extra environment lookups for it.
    let previous_module = with_env_mut(env, |env| {
        env.active_callback_infos.push(info_ptr as usize);
        let previous = env.active_module;
        if callback.module.is_some() {
            env.active_module = callback.module;
        }
        previous
    })
    .flatten();

    let returned = unsafe { native_callback(env, info_ptr) };
    // A null result is `undefined`; any other result must be a handle that
    // still reads. One that does not is the callback's error, never a silent
    // `undefined`.
    let returned_bits = if returned.is_null() {
        Some(crate::value::TAG_UNDEFINED)
    } else {
        value_bits(env, returned).ok()
    };

    with_env_mut(env, |env| {
        env.active_module = previous_module;
        if let Some(position) = env
            .active_callback_infos
            .iter()
            .rposition(|address| *address == info_ptr as usize)
        {
            env.active_callback_infos.remove(position);
        }
    });
    unsafe { napi_close_handle_scope(env, scope) };
    drop(info);

    let exception = with_env_mut(env, |env| env.pending_exception_bits.take()).flatten();
    if let Some(exception) = exception {
        crate::exception::throw_open(f64::from_bits(exception));
    }
    let Some(returned_bits) = returned_bits else {
        crate::fs::validate::throw_error_with_code(
            "a Node-API callback returned a napi_value that is not a live handle \
             (its slot was reused after its handle scope closed, or it was never a handle)",
            "ERR_INVALID_RETURN_VALUE",
        );
    };
    f64::from_bits(returned_bits)
}

/// Bind the function `create_function` numbered `index` to a native class: a
/// method to the number of its constructor, a constructor to its own.
pub(super) fn bind_class(env: NapiEnv, index: usize, class: usize) {
    with_env_mut(env, |env| env.callbacks[index].class = Some(class));
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_create_function(
    env: NapiEnv,
    utf8name: *const c_char,
    length: usize,
    callback: NapiCallback,
    data: *mut c_void,
    result: *mut NapiValue,
) -> NapiStatus {
    if result.is_null() || callback.is_none() {
        return set_status(
            env,
            NapiStatus::InvalidArg,
            "result and callback must not be null",
        );
    }
    match create_function(env, utf8name, length, callback, data) {
        Ok((function, _)) => {
            *result = function;
            ok(env)
        }
        Err(status) => status,
    }
}

/// The function and the index of its callback record.
pub(super) unsafe fn create_function(
    env: NapiEnv,
    utf8name: *const c_char,
    length: usize,
    callback: NapiCallback,
    data: *mut c_void,
) -> Result<(NapiValue, usize), NapiStatus> {
    let Some(callback) = callback else {
        return Err(set_status(
            env,
            NapiStatus::InvalidArg,
            "callback must not be null",
        ));
    };
    let name = if utf8name.is_null() {
        Vec::new()
    } else {
        let length = if length == NAPI_AUTO_LENGTH {
            std::ffi::CStr::from_ptr(utf8name).to_bytes().len()
        } else {
            length
        };
        if length > i32::MAX as usize {
            return Err(set_status(
                env,
                NapiStatus::InvalidArg,
                "function name length exceeds i32",
            ));
        }
        std::slice::from_raw_parts(utf8name.cast::<u8>(), length).to_vec()
    };
    let callback = callback as usize;
    let Some(callback_index) = with_env_mut(env, |env| {
        let index = env.callbacks.len();
        env.callbacks.push(NativeCallbackRecord {
            callback,
            data: data as usize,
            module: env.active_module,
            class: None,
        });
        index
    }) else {
        return Err(NapiStatus::InvalidArg);
    };

    let closure = crate::closure::js_closure_alloc(
        crate::fn_info!(
            napi_callback_thunk,
            1;
            with_rest_kind(0, crate::closure::FN_REST_SYNTHETIC_ARGUMENTS),
            with_declared(0),
            with_length(0)
        ),
        1,
    );
    crate::closure::closure_set_capture_word(closure, 0, callback_index as i64);
    let handle = add_handle(env, JSValue::pointer(closure.cast()).bits())?;

    if !name.is_empty() {
        let name_ptr = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let name_value = f64::from_bits(JSValue::string_ptr(name_ptr).bits());
        let closure_bits = value_bits(env, handle)?;
        let closure_ptr = JSValue::from_bits(closure_bits).as_pointer::<u8>() as usize;
        crate::closure::closure_define_dynamic_prop(closure_ptr, "name", name_value);
    }
    Ok((handle, callback_index))
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_get_cb_info(
    env: NapiEnv,
    info: NapiCallbackInfo,
    argc: *mut usize,
    argv: *mut NapiValue,
    this_arg: *mut NapiValue,
    data: *mut *mut c_void,
) -> NapiStatus {
    if argc.is_null() && !argv.is_null() {
        return set_status(
            env,
            NapiStatus::InvalidArg,
            "argc is required when argv is provided",
        );
    }
    let capacity = if argc.is_null() { 0 } else { *argc };
    let Some((args, this_value, callback_data)) = callback_info(env, info, |info| {
        (info.args.clone(), info.this_value, info.data)
    }) else {
        return set_status(env, NapiStatus::InvalidArg, "callback info is not active");
    };
    if !argv.is_null() {
        for (index, argument) in args.iter().take(capacity).enumerate() {
            *argv.add(index) = *argument;
        }
        if capacity > args.len() {
            let Ok(undefined) = add_handle(env, crate::value::TAG_UNDEFINED) else {
                return NapiStatus::InvalidArg;
            };
            for index in args.len()..capacity {
                *argv.add(index) = undefined;
            }
        }
    }
    if !argc.is_null() {
        *argc = args.len();
    }
    if !this_arg.is_null() {
        *this_arg = this_value;
    }
    if !data.is_null() {
        *data = callback_data as *mut c_void;
    }
    ok(env)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_get_new_target(
    env: NapiEnv,
    info: NapiCallbackInfo,
    result: *mut NapiValue,
) -> NapiStatus {
    if result.is_null() {
        return set_status(env, NapiStatus::InvalidArg, "result must not be null");
    }
    let Some(new_target) = callback_info(env, info, |info| info.new_target) else {
        return set_status(env, NapiStatus::InvalidArg, "callback info is not active");
    };
    *result = new_target;
    ok(env)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_call_function(
    env: NapiEnv,
    recv: NapiValue,
    function: NapiValue,
    argc: usize,
    argv: *const NapiValue,
    result: *mut NapiValue,
) -> NapiStatus {
    if pending_exception(env).is_some() {
        return set_status(env, NapiStatus::PendingException, "an exception is pending");
    }
    if recv.is_null() || (argc != 0 && argv.is_null()) {
        return set_status(
            env,
            NapiStatus::InvalidArg,
            "invalid receiver or argument vector",
        );
    }
    let Ok(receiver_bits) = value_bits(env, recv) else {
        return set_status(env, NapiStatus::InvalidArg, "receiver is not a live handle");
    };
    let Ok(function_bits) = value_bits(env, function) else {
        return set_status(env, NapiStatus::InvalidArg, "function is not a live handle");
    };
    let mut arguments = Vec::with_capacity(argc);
    for index in 0..argc {
        let handle = *argv.add(index);
        let Ok(bits) = value_bits(env, handle) else {
            return set_status(env, NapiStatus::InvalidArg, "argument is not a live handle");
        };
        arguments.push(f64::from_bits(bits));
    }
    let call_result = catch_value_call(env, || {
        crate::closure::js_native_call_value(
            f64::from_bits(function_bits),
            crate::closure::JsThis(receiver_bits),
            arguments.as_ptr(),
            arguments.len(),
        )
    });
    match call_result {
        Ok(value) => {
            if !result.is_null() {
                let Ok(handle) = add_handle(env, value.to_bits()) else {
                    return NapiStatus::InvalidArg;
                };
                *result = handle;
            }
            ok(env)
        }
        Err(status) => status,
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn napi_new_instance(
    env: NapiEnv,
    constructor: NapiValue,
    argc: usize,
    argv: *const NapiValue,
    result: *mut NapiValue,
) -> NapiStatus {
    if result.is_null() || (argc != 0 && argv.is_null()) {
        return set_status(
            env,
            NapiStatus::InvalidArg,
            "result and argument vector must be valid",
        );
    }
    if pending_exception(env).is_some() {
        return set_status(env, NapiStatus::PendingException, "an exception is pending");
    }
    let Ok(constructor_bits) = value_bits(env, constructor) else {
        return set_status(
            env,
            NapiStatus::InvalidArg,
            "constructor is not a live handle",
        );
    };
    let mut arguments = Vec::with_capacity(argc);
    for index in 0..argc {
        let Ok(bits) = value_bits(env, *argv.add(index)) else {
            return set_status(env, NapiStatus::InvalidArg, "argument is not a live handle");
        };
        arguments.push(f64::from_bits(bits));
    }
    match catch_value_call(env, || {
        crate::object::js_new_function_construct(
            f64::from_bits(constructor_bits),
            arguments.as_ptr(),
            arguments.len(),
        )
    }) {
        Ok(value) => match add_handle(env, value.to_bits()) {
            Ok(handle) => {
                *result = handle;
                ok(env)
            }
            Err(status) => status,
        },
        Err(status) => status,
    }
}
