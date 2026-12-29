//! The null arguments Node takes, and the ones beside them it refuses.

use super::tests::{add_callback, int32, read_int32, test_env};
use super::*;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn async_work_without_a_complete_callback_ends() {
    unsafe extern "C" fn execute(_env: NapiEnv, data: *mut c_void) {
        unsafe { &*data.cast::<AtomicUsize>() }.fetch_add(1, Ordering::SeqCst);
    }
    // Leaked: a work that never ends must not outlive its counter.
    let executed: &AtomicUsize = Box::leak(Box::new(AtomicUsize::new(0)));
    let counter = std::ptr::from_ref(executed).cast_mut().cast::<c_void>();
    let env = test_env();
    let null = std::ptr::null_mut();
    let mut name = null;
    let mut work = std::ptr::null_mut();
    unsafe {
        assert_eq!(
            napi_create_string_utf8(env, c"work".as_ptr(), 4, &mut name),
            NapiStatus::Ok
        );
        assert_eq!(
            napi_create_async_work(env, null, name, None, None, null, &mut work),
            NapiStatus::InvalidArg
        );
        assert_eq!(
            napi_create_async_work(env, null, name, Some(execute), None, counter, &mut work),
            NapiStatus::Ok
        );
        assert_eq!(napi_queue_async_work(env, work), NapiStatus::Ok);
    }
    let mut ended = 0;
    for _ in 0..200 {
        ended += process_pending();
        if ended != 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!((ended, executed.load(Ordering::SeqCst)), (1, 1));
    assert_eq!(unsafe { napi_delete_async_work(env, work) }, NapiStatus::Ok);
}

#[test]
fn remove_wrap_takes_a_null_result() {
    let env = test_env();
    let mut data = 7;
    let mut object = std::ptr::null_mut();
    let null = std::ptr::null_mut();
    unsafe {
        assert_eq!(napi_create_object(env, &mut object), NapiStatus::Ok);
        assert_eq!(
            napi_wrap(env, object, (&raw mut data).cast(), None, null, null.cast()),
            NapiStatus::Ok
        );
        assert_eq!(napi_remove_wrap(env, object, null.cast()), NapiStatus::Ok);
        assert_eq!(
            napi_remove_wrap(env, object, null.cast()),
            NapiStatus::InvalidArg
        );
    }
}

#[test]
fn null_string_data_is_the_empty_string_only_at_length_zero() {
    let env = test_env();
    let mut value = std::ptr::null_mut();
    let null = std::ptr::null();
    unsafe {
        for length in [0, 3, NAPI_AUTO_LENGTH] {
            let expected = if length == 0 {
                NapiStatus::Ok
            } else {
                NapiStatus::InvalidArg
            };
            assert_eq!(
                napi_create_string_utf8(env, null, length, &mut value),
                expected
            );
            assert_eq!(
                napi_create_string_latin1(env, null, length, &mut value),
                expected
            );
            assert_eq!(
                napi_create_string_utf16(env, null.cast(), length, &mut value),
                expected
            );
        }
        assert_eq!(
            napi_create_string_utf16(env, null.cast(), 0, &mut value),
            NapiStatus::Ok
        );
        let mut length = 9;
        assert_eq!(
            napi_get_value_string_utf8(env, value, std::ptr::null_mut(), 0, &mut length),
            NapiStatus::Ok
        );
        assert_eq!(length, 0);
    }
}

#[test]
fn a_callback_needs_no_context_but_a_context_must_be_live() {
    let env = test_env();
    let mut function = std::ptr::null_mut();
    let mut receiver = std::ptr::null_mut();
    let mut result = std::ptr::null_mut();
    let arguments = [int32(env, 2), int32(env, 3)];
    unsafe {
        assert_eq!(napi_create_object(env, &mut receiver), NapiStatus::Ok);
        assert_eq!(
            napi_create_function(
                env,
                c"add".as_ptr(),
                NAPI_AUTO_LENGTH,
                Some(add_callback),
                0x8523usize as *mut c_void,
                &mut function,
            ),
            NapiStatus::Ok
        );
        let mut call = |context: usize, receiver: NapiValue| {
            napi_make_callback(
                env,
                context as NapiAsyncContext,
                receiver,
                function,
                arguments.len(),
                arguments.as_ptr(),
                &mut result,
            )
        };
        assert_eq!(call(0x40, receiver), NapiStatus::InvalidArg);
        assert_eq!(call(0, receiver), NapiStatus::Ok);
        assert_eq!(call(0, arguments[0]), NapiStatus::Ok);
    }
    assert_eq!(read_int32(env, result), 5);
    let mut undefined = std::ptr::null_mut();
    let mut pending = false;
    unsafe {
        assert_eq!(napi_get_undefined(env, &mut undefined), NapiStatus::Ok);
        let null = std::ptr::null_mut();
        assert_eq!(
            napi_make_callback(
                env,
                null,
                undefined,
                function,
                0,
                std::ptr::null(),
                null.cast()
            ),
            NapiStatus::ObjectExpected
        );
        assert_eq!(napi_is_exception_pending(env, &mut pending), NapiStatus::Ok);
    }
    assert!(pending);
}
