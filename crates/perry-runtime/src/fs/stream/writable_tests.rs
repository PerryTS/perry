//! File-backed Writable: the queue, a failing `_writev` and a destroy in flight.

use super::*;

thread_local! {
    static CALLS: RefCell<Vec<(usize, bool)>> = const { RefCell::new(Vec::new()) };
}

extern "C" fn note_write(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    error: f64,
) -> f64 {
    let index = crate::closure::js_closure_get_capture_f64(closure, 0) as usize;
    CALLS.with(|calls| {
        calls
            .borrow_mut()
            .push((index, crate::value::js_is_truthy(error) != 0))
    });
    undefined_value()
}

extern "C" fn ignore_error(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _error: f64,
) -> f64 {
    undefined_value()
}

/// Queue `count` four-byte writes, each with a callback recording its index.
fn queue_writes<'a>(
    scope: &'a crate::gc::RuntimeHandleScope,
    path: &Path,
    count: usize,
) -> crate::gc::RuntimeHandle<'a> {
    crate::gc::gc_init();
    crate::object::static_shapes::js_shape_run_static_seed();
    let path = scope.root_nanbox_f64(string_value(path.to_str().unwrap().as_bytes()));
    let stream = scope.root_nanbox_f64(js_fs_create_write_stream(
        path.get_nanbox_f64(),
        undefined_value(),
    ));
    for index in 0..count {
        let chunk = scope.root_nanbox_f64(string_value(format!("{index:04}").as_bytes()));
        let callback = scope.root_raw_mut_ptr(js_closure_alloc(crate::fn_info!(note_write, 1), 1));
        callback.with_mut_ptr(|callback| {
            crate::closure::js_closure_set_capture_f64(callback, 0, index as f64)
        });
        let callback = callback.with_mut_ptr(|callback: *mut ClosureHeader| {
            crate::value::js_nanbox_pointer(callback as i64)
        });
        call_js_method2(
            stream.get_nanbox_f64(),
            b"write",
            chunk.get_nanbox_f64(),
            callback,
        );
    }
    stream
}

/// Without a listener the stream's 'error' is an uncaught exception.
fn listen_for_error(scope: &crate::gc::RuntimeHandleScope, stream: &crate::gc::RuntimeHandle<'_>) {
    let event = scope.root_nanbox_f64(string_value(b"error"));
    let listener = js_closure_alloc(crate::fn_info!(ignore_error, 1), 0);
    let listener = crate::value::js_nanbox_pointer(listener as i64);
    call_js_method2(
        stream.get_nanbox_f64(),
        b"on",
        event.get_nanbox_f64(),
        listener,
    );
}

fn register_scanners() {
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    for scanner in [
        crate::object::shapes::scan_shape_table_rekey_mut,
        crate::object::scan_shape_cache_roots_mut,
        crate::object::scan_native_callable_export_roots_mut,
        crate::timer::scan_timer_roots_mut,
        crate::fs::scan_fs_stream_roots_mut,
        // The queues of jobs and ticks: a collection can run before a drain ends.
        crate::promise::scan_promise_roots_mut,
        crate::builtins::scan_queued_microtask_roots_mut,
    ] {
        crate::gc::gc_register_mutable_root_scanner(scanner);
    }
}

fn drain_turns() {
    for _ in 0..8 {
        crate::promise::js_promise_run_microtasks();
        crate::timer::js_callback_timer_tick();
    }
}

fn expected_file(count: usize) -> String {
    (0..count).map(|index| format!("{index:04}")).collect()
}

#[test]
fn a_long_queue_survives_a_collection_and_drains_in_order() {
    // Force a moving minor whose only roots are the registered scanners.
    let _nursery = crate::gc::CopyingNurseryTestGuard::new(0);
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_scanners();
    const COUNT: usize = 2000;
    let path = std::env::temp_dir().join(format!("perry-write-queue-{}", std::process::id()));
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = queue_writes(&scope, &path, COUNT);

    let before = stream.get_nanbox_u64();
    crate::gc::gc_collect_minor();
    assert!(
        crate::gc::kept_in_place(before, stream.get_nanbox_u64()),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );

    drain_turns();
    CALLS.with(|calls| {
        assert!(
            calls
                .borrow()
                .iter()
                .copied()
                .eq((0..COUNT).map(|index| (index, false)))
        )
    });
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        expected_file(COUNT)
    );
    std::fs::remove_file(path).unwrap();
}

#[cfg(unix)]
#[test]
fn a_failing_writev_errors_every_write_in_order() {
    let _lock = crate::gc::global_side_table_test_lock();
    let path = std::env::temp_dir().join(format!("perry-write-fail-{}", std::process::id()));
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = queue_writes(&scope, &path, 6);
    listen_for_error(&scope, &stream);
    // Writes made before the open go out as one `_writev`, which fails with EFBIG.
    // Each test has its own process, so the limit reaches nothing else.
    let limit = libc::rlimit {
        rlim_cur: 10,
        rlim_max: libc::RLIM_INFINITY,
    };
    // SAFETY: plain libc calls with a valid, fully initialized limit.
    unsafe {
        libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
        assert_eq!(libc::setrlimit(libc::RLIMIT_FSIZE, &limit), 0);
    }

    drain_turns();
    CALLS.with(|calls| {
        assert_eq!(
            *calls.borrow(),
            [0, 1, 2, 3, 4, 5].map(|index| (index, true))
        );
    });
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_destroy_during_a_write_closes_the_fd_after_it() {
    let _nursery = crate::gc::CopyingNurseryTestGuard::new(0);
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_scanners();
    let path = std::env::temp_dir().join(format!("perry-write-destroy-{}", std::process::id()));
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = queue_writes(&scope, &path, 3);
    listen_for_error(&scope, &stream);
    let request = || {
        STREAM_REGISTRY.with(|registry| {
            let registry = registry.borrow();
            let state = registry.values().next().expect("the stream is open");
            (state.fd, state.io_pending, state.close_request)
        })
    };
    while !matches!(request(), (Some(_), true, _)) {
        crate::promise::js_promise_run_microtasks();
        if !matches!(request(), (Some(_), true, _)) {
            crate::timer::js_callback_timer_tick();
        }
    }
    call_js_method0(stream.get_nanbox_f64(), b"destroy");
    let (fd, _, before) = request();
    assert!(
        fd.is_some_and(fd_is_registered),
        "the write still needs the fd"
    );
    crate::gc::gc_collect_minor();
    let (_, _, after) = request();
    let callback = |request: Option<(f64, f64)>| request.expect("destroy waits").1.to_bits();
    assert!(
        crate::gc::kept_in_place(callback(before), callback(after)),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );

    drain_turns();
    assert!(!fd.is_some_and(fd_is_registered));
    assert!(STREAM_REGISTRY.with(|registry| registry.borrow().is_empty()));
    // The write in flight lands, but its callbacks learn of the destroy.
    CALLS.with(|calls| assert_eq!(*calls.borrow(), [(0, true), (1, true), (2, true)]));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), expected_file(3));
    std::fs::remove_file(path).unwrap();
}
