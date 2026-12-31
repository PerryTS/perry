//! The end of an environment while async work of its addon runs.
use super::tests::test_env;
use super::*;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
struct Calls {
    started: AtomicUsize,
    returned: AtomicUsize,
    completed: AtomicUsize,
}

unsafe extern "C" fn slow_execute(_env: NapiEnv, data: *mut c_void) {
    let calls = unsafe { &*data.cast::<Calls>() };
    calls.started.fetch_add(1, Ordering::SeqCst);
    std::thread::sleep(std::time::Duration::from_millis(150));
    calls.returned.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn slow_complete(_env: NapiEnv, _status: NapiStatus, data: *mut c_void) {
    let calls = unsafe { &*data.cast::<Calls>() };
    calls.completed.fetch_add(1, Ordering::SeqCst);
}

/// Each work item is completed once, and before the environment ends.
#[test]
fn shutdown_waits_for_a_running_execute_and_completes_it_once() {
    let calls: &'static Calls = Box::leak(Box::default());
    let env = test_env();
    let mut name = std::ptr::null_mut();
    assert_eq!(
        unsafe { napi_create_string_utf8(env, c"slow".as_ptr(), 4, &mut name) },
        NapiStatus::Ok
    );
    let mut work = std::ptr::null_mut();
    unsafe {
        assert_eq!(
            napi_create_async_work(
                env,
                std::ptr::null_mut(),
                name,
                Some(slow_execute),
                Some(slow_complete),
                std::ptr::from_ref(calls).cast_mut().cast(),
                &mut work,
            ),
            NapiStatus::Ok
        );
        assert_eq!(napi_queue_async_work(env, work), NapiStatus::Ok);
    }
    while calls.started.load(Ordering::SeqCst) == 0 {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    super::shutdown_current_env();
    assert_eq!(calls.returned.load(Ordering::SeqCst), 1);
    assert_eq!(calls.completed.load(Ordering::SeqCst), 1);
    // The delivery of the pool comes later and must not complete it again.
    for _ in 0..20 {
        crate::event_pump::js_loop_turn_bounded(0);
        process_pending();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(calls.completed.load(Ordering::SeqCst), 1);
}
