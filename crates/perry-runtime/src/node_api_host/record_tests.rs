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

/// A deleted reference and a deleted work item leave the lists of their
/// environment; the ones that stay keep their handles.
#[test]
fn deleted_references_and_async_works_leave_their_lists() {
    unsafe extern "C" fn execute(_env: NapiEnv, _data: *mut c_void) {}
    let env = test_env();
    let lengths = || with_env(env, |env| (env.references.len(), env.async_works.len())).unwrap();
    let before = lengths();
    let mut references = Vec::new();
    let mut works = Vec::new();
    unsafe {
        let mut name = std::ptr::null_mut();
        assert_eq!(
            napi_create_string_utf8(env, c"w".as_ptr(), 1, &mut name),
            NapiStatus::Ok
        );
        for index in 0..9 {
            let (mut value, mut reference) = (std::ptr::null_mut(), std::ptr::null_mut());
            assert_eq!(napi_create_int32(env, index, &mut value), NapiStatus::Ok);
            assert_eq!(
                napi_create_reference(env, value, 1, &mut reference),
                NapiStatus::Ok
            );
            references.push(reference);
            let (none, mut work) = (std::ptr::null_mut(), std::ptr::null_mut());
            assert_eq!(
                napi_create_async_work(env, none, name, Some(execute), None, none, &mut work),
                NapiStatus::Ok
            );
            works.push(work);
        }
        for index in (0..9).filter(|index| index % 3 != 1) {
            assert_eq!(
                napi_delete_reference(env, references[index]),
                NapiStatus::Ok
            );
            assert_eq!(napi_delete_async_work(env, works[index]), NapiStatus::Ok);
            assert_eq!(
                napi_delete_reference(env, references[index]),
                NapiStatus::InvalidArg
            );
            assert_eq!(
                napi_delete_async_work(env, works[index]),
                NapiStatus::InvalidArg
            );
        }
        // A new record never answers to a deleted name.
        let mut later = Vec::new();
        for _ in 0..64 {
            let (mut value, mut reference) = (std::ptr::null_mut(), std::ptr::null_mut());
            assert_eq!(napi_create_int32(env, -5, &mut value), NapiStatus::Ok);
            assert_eq!(
                napi_create_reference(env, value, 1, &mut reference),
                NapiStatus::Ok
            );
            later.push(reference);
        }
        for index in (0..9).filter(|index| index % 3 != 1) {
            let mut value = std::ptr::null_mut();
            assert_eq!(
                napi_get_reference_value(env, references[index], &mut value),
                NapiStatus::InvalidArg
            );
        }
        for reference in later {
            assert_eq!(napi_delete_reference(env, reference), NapiStatus::Ok);
        }
        for index in [1usize, 4, 7] {
            let (mut value, mut number) = (std::ptr::null_mut(), -1);
            assert_eq!(
                napi_get_reference_value(env, references[index], &mut value),
                NapiStatus::Ok
            );
            assert_eq!(
                napi_get_value_int32(env, value, &mut number),
                NapiStatus::Ok
            );
            assert_eq!(number as usize, index);
        }
    }
    assert_eq!(lengths(), (before.0 + 3, before.1 + 3));
}
