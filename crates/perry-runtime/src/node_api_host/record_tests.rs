//! The records an environment keeps for an addon: how long their bytes count
//! and when they leave.

use super::tests::test_env;
use super::*;
use std::sync::atomic::AtomicUsize;

/// The bytes an addon hands over count as external memory from the buffer's
/// birth until its finalizer is queued, also when the buffer was detached.
#[test]
fn external_bytes_are_counted_until_their_finalizer_is_queued() {
    const LENGTH: usize = 100_000;
    unsafe extern "C" fn release(_env: NapiEnv, _data: *mut c_void, hint: *mut c_void) {
        (*(hint as *const AtomicUsize)).fetch_add(1, Ordering::SeqCst);
    }
    let env = test_env();
    let releases = AtomicUsize::new(0);
    let hint = (&raw const releases).cast_mut().cast::<c_void>();
    let mut bytes = vec![7u8; LENGTH];
    let data = bytes.as_mut_ptr().cast::<c_void>();
    crate::gc::js_gc_collect();
    let before = crate::gc::test_external_side_live_bytes();
    let mut scope = std::ptr::null_mut();
    let mut value = std::ptr::null_mut();
    unsafe {
        assert_eq!(napi_open_handle_scope(env, &mut scope), NapiStatus::Ok);
        let status =
            napi_create_external_buffer(env, LENGTH, data, Some(release), hint, &mut value);
        assert_eq!(status, NapiStatus::Ok);
        let status =
            napi_create_external_arraybuffer(env, data, LENGTH, Some(release), hint, &mut value);
        assert_eq!(status, NapiStatus::Ok);
        assert_eq!(napi_detach_arraybuffer(env, value), NapiStatus::Ok);
        // Without a finalizer nothing is released when the cell dies.
        let status = napi_create_external_buffer(env, LENGTH, data, None, hint, &mut value);
        assert_eq!(status, NapiStatus::Ok);
    }
    assert_eq!(
        crate::gc::test_external_side_live_bytes() - before,
        2 * LENGTH
    );
    assert_eq!(
        unsafe { napi_close_handle_scope(env, scope) },
        NapiStatus::Ok
    );
    crate::gc::js_gc_collect();
    assert_eq!(crate::gc::test_external_side_live_bytes(), before);
    super::metadata::drain_pending_finalizers();
    assert_eq!(releases.load(Ordering::SeqCst), 2);
}
