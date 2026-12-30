use super::tests::test_env;
use super::*;

/// node-addon-api ends the process when a release fails, and an addon may
/// destroy its references in the `execute` half of async work.
#[test]
fn a_reference_released_on_another_thread_is_released_by_its_owner() {
    let env = test_env();
    let mut value = std::ptr::null_mut();
    let mut reference = std::ptr::null_mut();
    unsafe {
        assert_eq!(napi_create_object(env, &mut value), NapiStatus::Ok);
        assert_eq!(
            napi_create_reference(env, value, 3, &mut reference),
            NapiStatus::Ok
        );
    }
    let foreign = |delete: bool| {
        let (env, reference) = (env as usize, reference as usize);
        std::thread::spawn(move || {
            let (env, reference) = (env as NapiEnv, reference as NapiRef);
            let mut count = 9;
            let status = unsafe {
                if delete {
                    napi_delete_reference(env, reference)
                } else {
                    napi_reference_unref(env, reference, &mut count)
                }
            };
            (status, count)
        })
        .join()
        .unwrap()
    };
    let mut count = 0;

    assert_eq!(foreign(false), (NapiStatus::Ok, 0));
    process_pending();
    assert_eq!(
        unsafe { napi_reference_unref(env, reference, &mut count) },
        NapiStatus::Ok
    );
    assert_eq!(count, 1, "the owner carried out the other thread's release");

    assert_eq!(foreign(true).0, NapiStatus::Ok);
    process_pending();
    assert_eq!(
        unsafe { napi_reference_ref(env, reference, &mut count) },
        NapiStatus::InvalidArg,
        "the reference is gone"
    );
}
