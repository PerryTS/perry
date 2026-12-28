use super::*;

struct Startup {
    objects: u64,
    called: bool,
}

unsafe extern "C" fn check_startup(data: *mut c_void) {
    let startup = &mut *data.cast::<Startup>();
    assert_eq!(
        crate::gc::heap_stats().object_count,
        startup.objects,
        "bootstrap allocated managed adapter state before the module initializer"
    );
    startup.called = true;
}

#[test]
fn bootstrap_runs_the_initializer_before_allocating_a_managed_frame() {
    let _nursery = crate::gc::CopyingNurseryTestGuard::new(0);
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::gc::gc_init();
    let mut startup = Startup {
        objects: crate::gc::heap_stats().object_count,
        called: false,
    };
    unsafe {
        assert!(perry_component_frame_bootstrap(std::ptr::null(), std::ptr::null_mut()).is_null());
        let pointer = perry_component_frame_bootstrap(
            check_startup as *const c_void,
            (&raw mut startup).cast(),
        );
        assert!(startup.called);
        assert!(crate::gc::heap_stats().object_count > startup.objects);
        assert_eq!(perry_component_frame_failed(pointer), 0);
        perry_component_frame_drop(pointer);
    }
}

unsafe extern "C-unwind" fn throw_during_startup(_: *mut c_void) {
    let value = crate::value::js_nanbox_pointer(crate::array::js_array_alloc_with_length(5) as i64);
    crate::exception::test_throw(value);
}
