//! Second half of unit tests for [`super`] (`node_stream.rs`), split out from
//! `node_stream_tests.rs` to keep each test file under the 2000-line gate.
//!
//! Shared fixtures (thread-local capture state, extern "C" listener closures,
//! string/buffer helpers) live in `super::tests` and are re-imported here.

use super::tests::{
    PENDING_WRITE_CALLBACK, READABLE_DATA_CAPTURED, READABLE_END_COUNT, READABLE_READ_CAPTURED,
    READABLE_THIS_MATCHES, STREAM_EVENT_ARG_MATCHES, STREAM_EVENT_ORDER, WRITABLE_CLOSE_COUNT,
    WRITABLE_DRAIN_COUNT, WRITABLE_END_CALLBACK_SNAPSHOT, WRITABLE_FINISH_COUNT, WRITE_CAPTURED,
    capture_close_listener, capture_data_listener, capture_drain_listener,
    capture_end_callback_state, capture_end_listener, capture_expected_arg_listener,
    capture_finish_listener, capture_pause_listener, capture_readable_listener,
    capture_resume_listener, noop_listener, string_value, write_capture, write_capture_pending,
};
use super::*;

/// With `autoDestroy: false` or `emitClose: false` node's pipeline into a sink
/// that the program ended never settles, so no parity case can cover it: here
/// the sink's 'finish' is judged by its source, whatever 'close' does.
#[test]
fn pipeline_sink_that_ends_before_its_source_is_no_success() {
    let scope = crate::gc::RuntimeHandleScope::new();
    let undef = f64::from_bits(TAG_UNDEFINED);
    let source = scope.root_nanbox_f64(js_node_stream_readable_new(undef));
    let middle = scope.root_nanbox_f64(js_node_stream_passthrough_new(undef));
    let sink = scope.root_nanbox_f64(js_node_stream_writable_new(undef));
    let list = |stages: &[f64]| {
        let list = rooted_empty_array(&scope);
        stages
            .iter()
            .for_each(|stage| rooted_array_push(&list, *stage));
        list
    };
    let direct = list(&[source.get_nanbox_f64(), sink.get_nanbox_f64()]);
    let through = list(&[
        source.get_nanbox_f64(),
        middle.get_nanbox_f64(),
        sink.get_nanbox_f64(),
    ]);
    let mark = |stream: f64, slot: Slot| set_hidden_value(stream, slot, f64::from_bits(TAG_TRUE));

    assert!(pipeline_ended_before_its_source(&direct));

    // The middle stage ended its output itself; its input is still open.
    mark(middle.get_nanbox_f64(), hidden_end_emitted_key());
    assert!(!pipeline_ended_before_its_source(&through));
    // The program ended its input.
    mark(middle.get_nanbox_f64(), Slot::WritableEnded);
    assert!(pipeline_ended_before_its_source(&through));

    mark(source.get_nanbox_f64(), hidden_end_emitted_key());
    assert!(!pipeline_ended_before_its_source(&direct));
    assert!(!pipeline_ended_before_its_source(&through));
}

#[test]
fn stream_max_listeners_default_and_override_round_trip() {
    let stream = js_node_stream_passthrough_new(f64::from_bits(TAG_UNDEFINED));
    let get_max = bound_method(stream, b"getMaxListeners");
    let set_max = bound_method(stream, b"setMaxListeners");

    let initial = unsafe {
        crate::closure::js_native_call_value(
            get_max,
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
        )
    };
    assert_eq!(initial, 10.0);

    let returned = unsafe {
        crate::closure::js_native_call_value(
            set_max,
            crate::closure::plain_call_receiver(),
            [25.0].as_ptr(),
            1,
        )
    };
    assert_eq!(returned.to_bits(), stream.to_bits());

    let updated = unsafe {
        crate::closure::js_native_call_value(
            get_max,
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
        )
    };
    assert_eq!(updated, 25.0);

    let other = js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED));
    let other_get = bound_method(other, b"getMaxListeners");
    let other_initial = unsafe {
        crate::closure::js_native_call_value(
            other_get,
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
        )
    };
    assert_eq!(other_initial, 10.0);

    let native_handle = raw_ptr_from_value(other) as i64;
    assert_eq!(js_node_stream_method_get_max_listeners(native_handle), 10.0);
    assert_eq!(
        js_node_stream_method_set_max_listeners(native_handle, 42.0).to_bits(),
        other.to_bits()
    );
    assert_eq!(js_node_stream_method_get_max_listeners(native_handle), 42.0);
}

#[test]
fn stream_event_names_raw_listeners_and_prepend_chainability() {
    let stream = js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED));
    let raw_listeners = bound_method(stream, b"rawListeners");
    let event_names = bound_method(stream, b"eventNames");
    let prepend = bound_method(stream, b"prependListener");

    let raw = unsafe {
        crate::closure::js_native_call_value(
            raw_listeners,
            crate::closure::plain_call_receiver(),
            [string_value("never")].as_ptr(),
            1,
        )
    };
    assert_eq!(
        crate::array::js_array_length(raw_ptr_from_value(raw) as *const crate::array::ArrayHeader),
        0
    );

    let names = unsafe {
        crate::closure::js_native_call_value(
            event_names,
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
        )
    };
    assert_eq!(
        crate::array::js_array_length(raw_ptr_from_value(names) as *const crate::array::ArrayHeader),
        0
    );

    let cb = box_pointer(
        js_closure_alloc(crate::fn_info!(noop_listener, 0; with_declared(0)), 0) as *const u8,
    );
    let returned = unsafe {
        crate::closure::js_native_call_value(
            prepend,
            crate::closure::plain_call_receiver(),
            [string_value("data"), cb].as_ptr(),
            2,
        )
    };
    assert_eq!(returned.to_bits(), stream.to_bits());

    let raw = unsafe {
        crate::closure::js_native_call_value(
            raw_listeners,
            crate::closure::plain_call_receiver(),
            [string_value("data")].as_ptr(),
            1,
        )
    };
    let raw_arr = raw_ptr_from_value(raw) as *const crate::array::ArrayHeader;
    assert_eq!(crate::array::js_array_length(raw_arr), 1);
    assert_eq!(
        crate::array::js_array_get_f64(raw_arr, 0).to_bits(),
        cb.to_bits()
    );

    let names = unsafe {
        crate::closure::js_native_call_value(
            event_names,
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
        )
    };
    let names_arr = raw_ptr_from_value(names) as *const crate::array::ArrayHeader;
    assert_eq!(crate::array::js_array_length(names_arr), 1);
    assert!(string_value_eq(
        crate::array::js_array_get_f64(names_arr, 0),
        b"data"
    ));

    let native = js_node_stream_passthrough_new(f64::from_bits(TAG_UNDEFINED));
    let handle = raw_ptr_from_value(native) as i64;
    let native_raw = js_node_stream_method_raw_listeners(handle, string_value("never"))
        as *const crate::array::ArrayHeader;
    assert_eq!(crate::array::js_array_length(native_raw), 0);
    let native_names =
        js_node_stream_method_event_names(handle) as *const crate::array::ArrayHeader;
    assert_eq!(crate::array::js_array_length(native_names), 1);
    assert!(string_value_eq(
        crate::array::js_array_get_f64(native_names, 0),
        b"prefinish"
    ));
    assert_eq!(
        js_node_stream_method_prepend_listener(handle, string_value("data"), cb).to_bits(),
        native.to_bits()
    );
    assert_eq!(
        js_node_stream_method_listener_count(handle, string_value("data")),
        1.0
    );
}

#[test]
fn stream_listener_count_and_listeners_reflect_data_end_storage() {
    let stream = js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED));
    let on = bound_method(stream, b"on");
    let listener_count = bound_method(stream, b"listenerCount");
    let listeners = bound_method(stream, b"listeners");
    // node: `addListener` IS `on`, one function on the prototype.
    let unbound = |name: &'static [u8]| {
        crate::object::js_object_get_field_by_name_f64(
            raw_ptr_from_value(stream) as *const crate::object::ObjectHeader,
            hidden_key(name),
        )
        .to_bits()
    };
    assert_eq!(unbound(b"on"), unbound(b"addListener"));

    let cb1 = box_pointer(
        js_closure_alloc(crate::fn_info!(noop_listener, 0; with_declared(0)), 0) as *const u8,
    );
    let cb2 = box_pointer(
        js_closure_alloc(crate::fn_info!(noop_listener, 0; with_declared(0)), 0) as *const u8,
    );
    let cb3 = box_pointer(
        js_closure_alloc(crate::fn_info!(noop_listener, 0; with_declared(0)), 0) as *const u8,
    );

    unsafe {
        let _ = crate::closure::js_native_call_value(
            on,
            crate::closure::plain_call_receiver(),
            [string_value("data"), cb1].as_ptr(),
            2,
        );
        let _ = crate::closure::js_native_call_value(
            on,
            crate::closure::plain_call_receiver(),
            [string_value("data"), cb2].as_ptr(),
            2,
        );
        let _ = crate::closure::js_native_call_value(
            on,
            crate::closure::plain_call_receiver(),
            [string_value("end"), cb3].as_ptr(),
            2,
        );
    }

    let count_for = |event: &str| unsafe {
        crate::closure::js_native_call_value(
            listener_count,
            crate::closure::plain_call_receiver(),
            [string_value(event)].as_ptr(),
            1,
        )
    };
    assert_eq!(count_for("data"), 2.0);
    assert_eq!(count_for("end"), 1.0);
    assert_eq!(count_for("error"), 0.0);

    let data_listeners = unsafe {
        crate::closure::js_native_call_value(
            listeners,
            crate::closure::plain_call_receiver(),
            [string_value("data")].as_ptr(),
            1,
        )
    };
    let data_arr = raw_ptr_from_value(data_listeners) as *mut crate::array::ArrayHeader;
    assert_eq!(crate::array::js_array_length(data_arr), 2);
    assert_eq!(
        crate::array::js_array_get_f64(data_arr, 0).to_bits(),
        cb1.to_bits()
    );
    assert_eq!(
        crate::array::js_array_get_f64(data_arr, 1).to_bits(),
        cb2.to_bits()
    );

    crate::array::js_array_set_length(data_arr, 0.0);
    assert_eq!(count_for("data"), 2.0);

    let missing_listeners = unsafe {
        crate::closure::js_native_call_value(
            listeners,
            crate::closure::plain_call_receiver(),
            [string_value("error")].as_ptr(),
            1,
        )
    };
    let missing_arr = raw_ptr_from_value(missing_listeners) as *const crate::array::ArrayHeader;
    assert_eq!(crate::array::js_array_length(missing_arr), 0);

    let native_stream = js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED));
    let native_handle = raw_ptr_from_value(native_stream) as i64;
    let cb4 = box_pointer(
        js_closure_alloc(crate::fn_info!(noop_listener, 0; with_declared(0)), 0) as *const u8,
    );
    let cb5 = box_pointer(
        js_closure_alloc(crate::fn_info!(noop_listener, 0; with_declared(0)), 0) as *const u8,
    );
    let _ = js_node_stream_method_on(native_handle, string_value("data"), cb4);
    let _ = js_node_stream_method_on(native_handle, string_value("data"), cb5);
    assert_eq!(
        js_node_stream_method_listener_count(native_handle, string_value("data")),
        2.0
    );
    let native_arr = js_node_stream_method_listeners(native_handle, string_value("data"))
        as *const crate::array::ArrayHeader;
    assert_eq!(crate::array::js_array_length(native_arr), 2);
}

#[test]
fn pipe_and_unpipe_emit_destination_events_with_source() {
    STREAM_EVENT_ARG_MATCHES.with(|matches| matches.borrow_mut().clear());

    let src = js_node_stream_passthrough_new(f64::from_bits(TAG_UNDEFINED));
    let dest = js_node_stream_passthrough_new(f64::from_bits(TAG_UNDEFINED));
    let dest_handle = raw_ptr_from_value(dest) as i64;
    let dest_obj = raw_ptr_from_value(dest) as *const ObjectHeader;
    let pipe = bound_method(src, b"pipe");
    let unpipe = bound_method(src, b"unpipe");

    let pipe_listener = js_closure_alloc(
        crate::fn_info!(capture_expected_arg_listener, 1; with_declared(1)),
        1,
    );
    crate::closure::js_closure_set_capture_f64(pipe_listener, 0, src);
    let listener = box_pointer(pipe_listener as *const u8);
    let _ = js_node_stream_method_on(dest_handle, string_value("pipe"), listener);
    let _ = js_node_stream_method_on(dest_handle, string_value("unpipe"), listener);

    let ret = unsafe {
        crate::closure::js_native_call_value(
            pipe,
            crate::closure::plain_call_receiver(),
            [dest].as_ptr(),
            1,
        )
    };
    assert_eq!(ret.to_bits(), dest.to_bits());
    assert_eq!(
        js_object_get_field_by_name_f64(
            dest_obj,
            crate::string::js_string_from_bytes(b"readableFlowing".as_ptr(), 15)
        )
        .to_bits(),
        TAG_NULL
    );
    assert_eq!(
        js_object_get_field_by_name_f64(
            raw_ptr_from_value(src) as *const ObjectHeader,
            crate::string::js_string_from_bytes(b"readableFlowing".as_ptr(), 15)
        )
        .to_bits(),
        TAG_TRUE
    );

    let ret = unsafe {
        crate::closure::js_native_call_value(
            unpipe,
            crate::closure::plain_call_receiver(),
            [dest].as_ptr(),
            1,
        )
    };
    assert_eq!(ret.to_bits(), src.to_bits());
    STREAM_EVENT_ARG_MATCHES.with(|matches| {
        assert_eq!(matches.borrow().as_slice(), &[true, true]);
    });
}

#[test]
fn readable_from_pipe_ends_destination() {
    READABLE_END_COUNT.with(|count| *count.borrow_mut() = 0);
    READABLE_THIS_MATCHES.with(|matches| matches.borrow_mut().clear());

    let mut arr = crate::array::js_array_alloc(2);
    arr = crate::array::js_array_push_f64(arr, string_value("a"));
    arr = crate::array::js_array_push_f64(arr, string_value("b"));
    let src = js_node_stream_readable_from(box_pointer(arr as *const u8));
    let dest = js_node_stream_passthrough_new(f64::from_bits(TAG_UNDEFINED));
    let dest_handle = raw_ptr_from_value(dest) as i64;
    let pipe = bound_method(src, b"pipe");

    let data = box_pointer(
        js_closure_alloc(crate::fn_info!(noop_listener, 0; with_declared(0)), 0) as *const u8,
    );
    let end_closure = js_closure_alloc(
        crate::fn_info!(capture_end_listener, 0; with_declared(0)),
        1,
    );
    crate::closure::js_closure_set_capture_f64(end_closure, 0, dest);
    let end = box_pointer(end_closure as *const u8);
    let _ = js_node_stream_method_on(dest_handle, string_value("data"), data);
    let _ = js_node_stream_method_on(dest_handle, string_value("end"), end);

    let ret = unsafe {
        crate::closure::js_native_call_value(
            pipe,
            crate::closure::plain_call_receiver(),
            [dest].as_ptr(),
            1,
        )
    };
    assert_eq!(ret.to_bits(), dest.to_bits());
    let _ = crate::promise::js_promise_run_microtasks();

    READABLE_END_COUNT.with(|count| assert_eq!(*count.borrow(), 1));
    READABLE_THIS_MATCHES.with(|matches| {
        assert_eq!(matches.borrow().as_slice(), &[true]);
    });
}

#[test]
fn readable_from_pipe_chain_ends_tail_destination() {
    READABLE_END_COUNT.with(|count| *count.borrow_mut() = 0);
    READABLE_THIS_MATCHES.with(|matches| matches.borrow_mut().clear());

    let mut arr = crate::array::js_array_alloc(1);
    arr = crate::array::js_array_push_f64(arr, string_value("x"));
    let src = js_node_stream_readable_from(box_pointer(arr as *const u8));
    let middle = js_node_stream_passthrough_new(f64::from_bits(TAG_UNDEFINED));
    let sink = js_node_stream_passthrough_new(f64::from_bits(TAG_UNDEFINED));
    let sink_handle = raw_ptr_from_value(sink) as i64;
    let src_pipe = bound_method(src, b"pipe");
    let middle_pipe = bound_method(middle, b"pipe");

    let sink_data = box_pointer(js_closure_alloc(
        crate::fn_info!(noop_listener, 0; with_declared(0)),
        0,
    ) as *const u8);
    let sink_end_closure = js_closure_alloc(
        crate::fn_info!(capture_end_listener, 0; with_declared(0)),
        1,
    );
    crate::closure::js_closure_set_capture_f64(sink_end_closure, 0, sink);
    let sink_end = box_pointer(sink_end_closure as *const u8);
    let _ = js_node_stream_method_on(sink_handle, string_value("data"), sink_data);
    let _ = js_node_stream_method_on(sink_handle, string_value("end"), sink_end);

    assert_eq!(
        unsafe {
            crate::closure::js_native_call_value(
                src_pipe,
                crate::closure::plain_call_receiver(),
                [middle].as_ptr(),
                1,
            )
        }
        .to_bits(),
        middle.to_bits()
    );
    assert_eq!(
        unsafe {
            crate::closure::js_native_call_value(
                middle_pipe,
                crate::closure::plain_call_receiver(),
                [sink].as_ptr(),
                1,
            )
        }
        .to_bits(),
        sink.to_bits()
    );
    assert_eq!(
        js_object_get_field_by_name_f64(
            raw_ptr_from_value(middle) as *const ObjectHeader,
            crate::string::js_string_from_bytes(b"readableFlowing".as_ptr(), 15)
        )
        .to_bits(),
        TAG_TRUE
    );
    let _ = crate::promise::js_promise_run_microtasks();

    READABLE_END_COUNT.with(|count| assert_eq!(*count.borrow(), 1));
    READABLE_THIS_MATCHES.with(|matches| {
        assert_eq!(matches.borrow().as_slice(), &[true]);
    });
}

#[test]
fn pause_resume_track_readable_flowing_and_events() {
    STREAM_EVENT_ORDER.with(|events| events.borrow_mut().clear());

    let stream = js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED));
    test_install_manual_read(stream);
    let handle = raw_ptr_from_value(stream) as i64;
    let obj = raw_ptr_from_value(stream) as *const ObjectHeader;
    let pause = bound_method(stream, b"pause");
    let resume = bound_method(stream, b"resume");
    let is_paused = bound_method(stream, b"isPaused");

    assert_eq!(
        js_object_get_field_by_name_f64(
            obj,
            crate::string::js_string_from_bytes(b"readableFlowing".as_ptr(), 15)
        )
        .to_bits(),
        TAG_NULL
    );
    assert_eq!(
        unsafe {
            crate::closure::js_native_call_value(
                is_paused,
                crate::closure::plain_call_receiver(),
                std::ptr::null(),
                0,
            )
        }
        .to_bits(),
        TAG_FALSE
    );

    let data = box_pointer(
        js_closure_alloc(crate::fn_info!(noop_listener, 0; with_declared(0)), 0) as *const u8,
    );
    let pause_listener =
        box_pointer(js_closure_alloc(crate::fn_info!(capture_pause_listener, 0), 0) as *const u8);
    let resume_listener =
        box_pointer(js_closure_alloc(crate::fn_info!(capture_resume_listener, 0), 0) as *const u8);
    let _ = js_node_stream_method_on(handle, string_value("pause"), pause_listener);
    let _ = js_node_stream_method_on(handle, string_value("resume"), resume_listener);
    let _ = js_node_stream_method_on(handle, string_value("data"), data);

    assert_eq!(
        js_object_get_field_by_name_f64(
            obj,
            crate::string::js_string_from_bytes(b"readableFlowing".as_ptr(), 15)
        )
        .to_bits(),
        TAG_TRUE
    );
    let ret = unsafe {
        crate::closure::js_native_call_value(
            pause,
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
        )
    };
    assert_eq!(ret.to_bits(), stream.to_bits());
    assert_eq!(
        js_object_get_field_by_name_f64(
            obj,
            crate::string::js_string_from_bytes(b"readableFlowing".as_ptr(), 15)
        )
        .to_bits(),
        TAG_FALSE
    );
    assert_eq!(
        unsafe {
            crate::closure::js_native_call_value(
                is_paused,
                crate::closure::plain_call_receiver(),
                std::ptr::null(),
                0,
            )
        }
        .to_bits(),
        TAG_TRUE
    );
    STREAM_EVENT_ORDER.with(|events| assert_eq!(events.borrow().as_slice(), b"P"));

    let ret = unsafe {
        crate::closure::js_native_call_value(
            resume,
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
        )
    };
    assert_eq!(ret.to_bits(), stream.to_bits());
    assert_eq!(
        js_object_get_field_by_name_f64(
            obj,
            crate::string::js_string_from_bytes(b"readableFlowing".as_ptr(), 15)
        )
        .to_bits(),
        TAG_TRUE
    );
    assert_eq!(
        unsafe {
            crate::closure::js_native_call_value(
                is_paused,
                crate::closure::plain_call_receiver(),
                std::ptr::null(),
                0,
            )
        }
        .to_bits(),
        TAG_FALSE
    );
    STREAM_EVENT_ORDER.with(|events| assert_eq!(events.borrow().as_slice(), b"P"));

    let _ = crate::promise::js_promise_run_microtasks();
    STREAM_EVENT_ORDER.with(|events| assert_eq!(events.borrow().as_slice(), b"PR"));
}

#[test]
fn readable_push_emits_data_with_stream_this_and_deferred_end() {
    READABLE_DATA_CAPTURED.with(|captured| captured.borrow_mut().clear());
    READABLE_THIS_MATCHES.with(|matches| matches.borrow_mut().clear());
    READABLE_END_COUNT.with(|count| *count.borrow_mut() = 0);

    let stream = js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED));
    test_install_manual_read(stream);
    let handle = raw_ptr_from_value(stream) as i64;

    let data_closure = js_closure_alloc(
        crate::fn_info!(capture_data_listener, 1; with_declared(1)),
        1,
    );
    crate::closure::js_closure_set_capture_f64(data_closure, 0, stream);
    let data_listener = box_pointer(data_closure as *const u8);

    let end_closure = js_closure_alloc(
        crate::fn_info!(capture_end_listener, 0; with_declared(0)),
        1,
    );
    crate::closure::js_closure_set_capture_f64(end_closure, 0, stream);
    let end_listener = box_pointer(end_closure as *const u8);

    let _ = js_node_stream_method_on(handle, string_value("data"), data_listener);
    assert_eq!(
        js_node_stream_method_push(handle, string_value("x")).to_bits(),
        TAG_TRUE
    );
    assert_eq!(js_node_stream_method_readable_length(handle), 1.0);
    assert_eq!(
        js_object_get_field_by_name_f64(
            raw_ptr_from_value(stream) as *const ObjectHeader,
            hidden_key(b"readableLength"),
        ),
        1.0
    );
    assert_eq!(
        js_node_stream_method_push(handle, f64::from_bits(TAG_NULL)).to_bits(),
        TAG_FALSE
    );
    let _ = js_node_stream_method_on(handle, string_value("end"), end_listener);

    READABLE_DATA_CAPTURED.with(|captured| {
        assert!(captured.borrow().is_empty());
    });
    READABLE_END_COUNT.with(|count| assert_eq!(*count.borrow(), 0));

    let _ = crate::promise::js_promise_run_microtasks();
    READABLE_DATA_CAPTURED.with(|captured| {
        assert_eq!(captured.borrow().as_slice(), &[b"x".to_vec()]);
    });
    READABLE_END_COUNT.with(|count| assert_eq!(*count.borrow(), 1));
    READABLE_THIS_MATCHES.with(|matches| {
        assert_eq!(matches.borrow().as_slice(), &[true, true]);
    });

    let _ = js_node_stream_method_push(handle, string_value("late"));
    READABLE_DATA_CAPTURED.with(|captured| {
        assert_eq!(captured.borrow().as_slice(), &[b"x".to_vec()]);
    });
}

#[test]
fn readable_read_default_size_drains_buffer_as_buffer_then_null() {
    READABLE_READ_CAPTURED.with(|captured| captured.borrow_mut().clear());

    let stream = js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED));
    let handle = raw_ptr_from_value(stream) as i64;
    let readable_closure = js_closure_alloc(
        crate::fn_info!(capture_readable_listener, 0; with_declared(0)),
        1,
    );
    crate::closure::js_closure_set_capture_f64(readable_closure, 0, stream);

    let _ = js_node_stream_method_push(handle, string_value("abc"));
    let _ = js_node_stream_method_push(handle, f64::from_bits(TAG_NULL));
    let _ = js_node_stream_method_on(
        handle,
        string_value("readable"),
        box_pointer(readable_closure as *const u8),
    );

    let _ = crate::promise::js_promise_run_microtasks();
    READABLE_READ_CAPTURED.with(|captured| {
        assert_eq!(captured.borrow().as_slice(), &[Some(b"abc".to_vec()), None]);
    });
}

#[test]
fn readable_unshift_prepends_chunk_and_returns_hwm_signal() {
    let stream = js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED));
    let handle = raw_ptr_from_value(stream) as i64;

    let _ = js_node_stream_method_push(handle, string_value("world"));
    assert_eq!(
        js_node_stream_method_unshift_encoded(
            handle,
            string_value("hello "),
            f64::from_bits(TAG_UNDEFINED)
        )
        .to_bits(),
        TAG_TRUE
    );
    assert_eq!(js_node_stream_method_readable_length(handle), 11.0);

    // Node v26 `read()` with no size and no decoder returns the head chunk only
    // — one buffer at a time — not the whole concatenated buffer. The unshifted
    // chunk becomes the new head, so the first read yields "hello " and "world"
    // remains for the next read. (internal/streams/readable, howMuchToRead(NaN))
    let head = js_node_stream_method_read(handle, f64::from_bits(TAG_UNDEFINED));
    assert_eq!(stream_test_buffer_bytes(head), b"hello ");
    assert_eq!(js_node_stream_method_readable_length(handle), 5.0);
    let tail = js_node_stream_method_read(handle, f64::from_bits(TAG_UNDEFINED));
    assert_eq!(stream_test_buffer_bytes(tail), b"world");
    assert_eq!(js_node_stream_method_readable_length(handle), 0.0);

    let opts = crate::object::js_object_alloc(0, 1);
    js_object_set_field_by_name(opts, hidden_key(b"highWaterMark"), 2.0);
    let low_hwm = js_node_stream_readable_new(box_pointer(opts as *const u8));
    let low_handle = raw_ptr_from_value(low_hwm) as i64;
    assert_eq!(
        js_node_stream_method_unshift_encoded(
            low_handle,
            string_value("abc"),
            f64::from_bits(TAG_UNDEFINED)
        )
        .to_bits(),
        TAG_FALSE
    );
}

#[test]
fn readable_unshift_after_eof_before_end_prepends_chunk() {
    let stream = js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED));
    let handle = raw_ptr_from_value(stream) as i64;

    let _ = js_node_stream_method_push(handle, string_value("world"));
    let _ = js_node_stream_method_push(handle, f64::from_bits(TAG_NULL));
    assert_eq!(
        js_node_stream_method_unshift_encoded(
            handle,
            string_value("hello "),
            f64::from_bits(TAG_UNDEFINED)
        )
        .to_bits(),
        TAG_TRUE
    );

    // Chunk-at-a-time (no decoder): `read()` returns the unshifted head
    // ("hello ") and leaves "world" for the next read, even though EOF was
    // already signalled via push(null). Matches node v26.
    let head = js_node_stream_method_read(handle, f64::from_bits(TAG_UNDEFINED));
    assert_eq!(stream_test_buffer_bytes(head), b"hello ");
    let tail = js_node_stream_method_read(handle, f64::from_bits(TAG_UNDEFINED));
    assert_eq!(stream_test_buffer_bytes(tail), b"world");
}

fn stream_test_buffer_bytes(value: f64) -> Vec<u8> {
    crate::buffer::bytes::no_gc(|scope| {
        crate::buffer::bytes::bytes(value, scope)
            .map(|bytes| bytes.to_vec())
            .unwrap_or_default()
    })
}

#[test]
fn readable_read_with_size_splits_buffer_and_keeps_remainder() {
    let stream = js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED));
    let handle = raw_ptr_from_value(stream) as i64;

    let _ = js_node_stream_method_push(handle, string_value("abcdef"));
    let _ = js_node_stream_method_push(handle, f64::from_bits(TAG_NULL));
    assert_eq!(js_node_stream_method_readable_length(handle), 6.0);

    let first = js_node_stream_method_read(handle, 3.0);
    assert_eq!(stream_test_buffer_bytes(first), b"abc");
    assert_eq!(js_node_stream_method_readable_length(handle), 3.0);

    let second = js_node_stream_method_read(handle, f64::from_bits(TAG_UNDEFINED));
    assert_eq!(stream_test_buffer_bytes(second), b"def");
    assert_eq!(js_node_stream_method_readable_length(handle), 0.0);
    assert_eq!(
        js_node_stream_method_read(handle, f64::from_bits(TAG_UNDEFINED)).to_bits(),
        TAG_NULL
    );

    let ended = js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED));
    let ended_handle = raw_ptr_from_value(ended) as i64;
    let _ = js_node_stream_method_push(ended_handle, string_value("ab"));
    let _ = js_node_stream_method_push(ended_handle, f64::from_bits(TAG_NULL));
    let larger_than_remaining = js_node_stream_method_read(ended_handle, 100.0);
    assert_eq!(stream_test_buffer_bytes(larger_than_remaining), b"ab");
    assert_eq!(js_node_stream_method_readable_length(ended_handle), 0.0);
}

#[test]
fn destroyed_readable_drops_late_push_data() {
    READABLE_DATA_CAPTURED.with(|captured| captured.borrow_mut().clear());

    let stream = js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED));
    let handle = raw_ptr_from_value(stream) as i64;
    let data_closure = js_closure_alloc(
        crate::fn_info!(capture_data_listener, 1; with_declared(1)),
        1,
    );
    crate::closure::js_closure_set_capture_f64(data_closure, 0, stream);
    let data_listener = box_pointer(data_closure as *const u8);

    let _ = js_node_stream_method_on(handle, string_value("data"), data_listener);
    let _ = js_node_stream_method_destroy(
        handle,
        f64::from_bits(TAG_UNDEFINED),
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    assert_eq!(
        js_node_stream_method_push(handle, string_value("late")).to_bits(),
        TAG_FALSE
    );

    READABLE_DATA_CAPTURED.with(|captured| assert!(captured.borrow().is_empty()));
}

#[test]
fn duplex_allow_half_open_defaults_true_and_honors_false_option() {
    let stream = js_node_stream_duplex_new(f64::from_bits(TAG_UNDEFINED));
    let handle = raw_ptr_from_value(stream) as i64;
    let obj = raw_ptr_from_value(stream) as *const ObjectHeader;
    assert_eq!(
        js_object_get_field_by_name_f64(obj, hidden_key(b"allowHalfOpen")).to_bits(),
        TAG_TRUE
    );
    assert_eq!(
        js_node_stream_method_allow_half_open(handle).to_bits(),
        TAG_TRUE
    );

    let opts = crate::object::js_object_alloc(0, 1);
    js_object_set_field_by_name(
        opts,
        hidden_key(b"allowHalfOpen"),
        f64::from_bits(TAG_FALSE),
    );
    let stream = js_node_stream_duplex_new(box_pointer(opts as *const u8));
    let handle = raw_ptr_from_value(stream) as i64;
    let obj = raw_ptr_from_value(stream) as *const ObjectHeader;
    assert_eq!(
        js_object_get_field_by_name_f64(obj, hidden_key(b"allowHalfOpen")).to_bits(),
        TAG_FALSE
    );
    assert_eq!(
        js_node_stream_method_allow_half_open(handle).to_bits(),
        TAG_FALSE
    );
}

#[test]
fn readable_encoding_tracks_constructor_and_set_encoding() {
    let stream = js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED));
    let handle = raw_ptr_from_value(stream) as i64;
    let obj = raw_ptr_from_value(stream) as *const ObjectHeader;

    assert_eq!(
        js_node_stream_method_readable_encoding(handle).to_bits(),
        TAG_NULL
    );
    assert_eq!(
        js_object_get_field_by_name_f64(obj, hidden_key(b"readableEncoding")).to_bits(),
        TAG_NULL
    );

    assert_eq!(
        js_node_stream_method_set_encoding(handle, string_value("utf8")).to_bits(),
        stream.to_bits()
    );
    assert!(string_value_eq(
        js_node_stream_method_readable_encoding(handle),
        b"utf8"
    ));
    assert!(string_value_eq(
        js_object_get_field_by_name_f64(obj, hidden_key(b"readableEncoding")),
        b"utf8"
    ));

    let opts = crate::object::js_object_alloc(0, 1);
    js_object_set_field_by_name(opts, hidden_key(b"encoding"), string_value("hex"));
    let from_opts = js_node_stream_readable_new(box_pointer(opts as *const u8));
    assert!(string_value_eq(
        js_node_stream_method_readable_encoding(raw_ptr_from_value(from_opts) as i64),
        b"hex"
    ));
}

#[test]
fn stream_object_mode_fields_reflect_defaults_and_options() {
    let readable = js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED));
    let readable_obj = raw_ptr_from_value(readable) as *const ObjectHeader;
    assert_eq!(
        js_object_get_field_by_name_f64(readable_obj, hidden_key(b"readableObjectMode")).to_bits(),
        TAG_FALSE
    );
    assert_eq!(
        js_node_stream_method_readable_object_mode(raw_ptr_from_value(readable) as i64).to_bits(),
        TAG_FALSE
    );

    let writable = js_node_stream_writable_new(f64::from_bits(TAG_UNDEFINED));
    let writable_obj = raw_ptr_from_value(writable) as *const ObjectHeader;
    assert_eq!(
        js_object_get_field_by_name_f64(writable_obj, hidden_key(b"writableObjectMode")).to_bits(),
        TAG_FALSE
    );
    assert_eq!(
        js_node_stream_method_writable_object_mode(raw_ptr_from_value(writable) as i64).to_bits(),
        TAG_FALSE
    );

    let opts = crate::object::js_object_alloc(0, 1);
    js_object_set_field_by_name(opts, hidden_key(b"objectMode"), f64::from_bits(TAG_TRUE));
    let object_readable = js_node_stream_readable_new(box_pointer(opts as *const u8));
    let object_readable_obj = raw_ptr_from_value(object_readable) as *const ObjectHeader;
    assert_eq!(
        js_object_get_field_by_name_f64(object_readable_obj, hidden_key(b"readableObjectMode"))
            .to_bits(),
        TAG_TRUE
    );
    assert_eq!(
        js_node_stream_method_readable_object_mode(raw_ptr_from_value(object_readable) as i64)
            .to_bits(),
        TAG_TRUE
    );
    assert_eq!(
        js_node_stream_method_readable_hwm(raw_ptr_from_value(object_readable) as i64),
        16.0
    );
}

#[test]
fn readable_from_uses_node_object_mode_and_high_water_mark_defaults() {
    let mut default_chunks = crate::array::js_array_alloc(1);
    default_chunks = crate::array::js_array_push_f64(default_chunks, string_value("a"));
    let default_readable = js_node_stream_readable_from(box_pointer(default_chunks as *const u8));
    let default_handle = raw_ptr_from_value(default_readable) as i64;
    assert_eq!(
        js_node_stream_method_readable_object_mode(default_handle).to_bits(),
        TAG_TRUE
    );
    assert_eq!(js_node_stream_method_readable_hwm(default_handle), 1.0);

    let mut byte_chunks = crate::array::js_array_alloc(1);
    byte_chunks = crate::array::js_array_push_f64(byte_chunks, string_value("b"));
    let opts = crate::object::js_object_alloc(0, 2);
    js_object_set_field_by_name(opts, hidden_key(b"objectMode"), f64::from_bits(TAG_FALSE));
    js_object_set_field_by_name(opts, hidden_key(b"highWaterMark"), 1.0);
    let byte_readable = js_node_stream_readable_from_options(
        box_pointer(byte_chunks as *const u8),
        box_pointer(opts as *const u8),
    );
    let byte_handle = raw_ptr_from_value(byte_readable) as i64;
    assert_eq!(
        js_node_stream_method_readable_object_mode(byte_handle).to_bits(),
        TAG_FALSE
    );
    assert_eq!(js_node_stream_method_readable_hwm(byte_handle), 1.0);
}

#[test]
fn writable_corked_counter_tracks_cork_balance() {
    let stream = js_node_stream_writable_new(f64::from_bits(TAG_UNDEFINED));
    let handle = raw_ptr_from_value(stream) as i64;
    let obj = raw_ptr_from_value(stream) as *const ObjectHeader;
    let cork = bound_method(stream, b"cork");
    let uncork = bound_method(stream, b"uncork");

    assert_eq!(js_node_stream_method_writable_corked(handle), 0.0);
    assert_eq!(
        js_object_get_field_by_name_f64(obj, hidden_key(b"writableCorked")),
        0.0
    );

    assert_eq!(
        unsafe {
            crate::closure::js_native_call_value(
                cork,
                crate::closure::plain_call_receiver(),
                std::ptr::null(),
                0,
            )
        }
        .to_bits(),
        TAG_UNDEFINED
    );
    assert_eq!(js_node_stream_method_writable_corked(handle), 1.0);

    let _ = unsafe {
        crate::closure::js_native_call_value(
            cork,
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
        )
    };
    assert_eq!(js_node_stream_method_writable_corked(handle), 2.0);

    let _ = unsafe {
        crate::closure::js_native_call_value(
            uncork,
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
        )
    };
    assert_eq!(js_node_stream_method_writable_corked(handle), 1.0);

    let _ = unsafe {
        crate::closure::js_native_call_value(
            uncork,
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
        )
    };
    let _ = unsafe {
        crate::closure::js_native_call_value(
            uncork,
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
        )
    };
    assert_eq!(js_node_stream_method_writable_corked(handle), 0.0);
    assert_eq!(
        js_object_get_field_by_name_f64(obj, hidden_key(b"writableCorked")),
        0.0
    );

    assert_eq!(js_node_stream_method_cork(handle).to_bits(), TAG_UNDEFINED);
    assert_eq!(js_node_stream_method_writable_corked(handle), 1.0);
    assert_eq!(
        js_node_stream_method_uncork(handle).to_bits(),
        TAG_UNDEFINED
    );
    assert_eq!(js_node_stream_method_writable_corked(handle), 0.0);
}

#[test]
fn writable_backpressure_tracks_length_need_drain_and_drain_event() {
    WRITE_CAPTURED.with(|captured| captured.borrow_mut().clear());
    WRITABLE_DRAIN_COUNT.with(|count| *count.borrow_mut() = 0);
    PENDING_WRITE_CALLBACK.with(|pending| *pending.borrow_mut() = None);

    let opts = crate::object::js_object_alloc(0, 2);
    let closure = js_closure_alloc(
        crate::fn_info!(write_capture_pending, 3; with_declared(3)),
        0,
    );
    js_object_set_field_by_name(
        opts,
        hidden_key(b"write"),
        f64::from_bits(JSValue::pointer(closure as *const u8).bits()),
    );
    js_object_set_field_by_name(opts, hidden_key(b"highWaterMark"), 1.0);

    let stream = js_node_stream_writable_new(box_pointer(opts as *const u8));
    let handle = raw_ptr_from_value(stream) as i64;
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let drain =
        box_pointer(js_closure_alloc(crate::fn_info!(capture_drain_listener, 0), 0) as *const u8);
    let _ = js_node_stream_method_on(handle, string_value("drain"), drain);

    assert_eq!(
        js_node_stream_method_write(handle, string_value("xx"), undefined, undefined).to_bits(),
        TAG_FALSE
    );
    assert_eq!(js_node_stream_method_writable_length(handle), 2.0);
    assert_eq!(
        js_node_stream_method_writable_need_drain(handle).to_bits(),
        TAG_TRUE
    );

    let cb = PENDING_WRITE_CALLBACK.with(|pending| pending.borrow_mut().take().unwrap());
    unsafe {
        let _ = crate::closure::js_native_call_value(
            cb,
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
        );
    }

    assert_eq!(js_node_stream_method_writable_length(handle), 0.0);
    assert_eq!(
        js_node_stream_method_writable_need_drain(handle).to_bits(),
        TAG_FALSE
    );
    WRITABLE_DRAIN_COUNT.with(|count| assert_eq!(*count.borrow(), 1));
}

fn writable_with_held_writes(high_water_mark: f64) -> f64 {
    PENDING_WRITE_CALLBACK.with(|pending| *pending.borrow_mut() = None);
    let opts = crate::object::js_object_alloc(0, 2);
    let closure = js_closure_alloc(
        crate::fn_info!(write_capture_pending, 3; with_declared(3)),
        0,
    );
    let write = f64::from_bits(JSValue::pointer(closure as *const u8).bits());
    js_object_set_field_by_name(opts, hidden_key(b"write"), write);
    js_object_set_field_by_name(opts, hidden_key(b"highWaterMark"), high_water_mark);
    js_node_stream_writable_new(box_pointer(opts as *const u8))
}

fn complete_held_write(error: f64) {
    let cb = PENDING_WRITE_CALLBACK.with(|pending| pending.borrow_mut().take().unwrap());
    let this = crate::closure::plain_call_receiver();
    unsafe { crate::closure::js_native_call_value(cb, this, [error].as_ptr(), 1) };
}

/// A write that fits does not cancel the 'drain' owed to one that did not.
#[test]
fn an_accepted_write_keeps_the_drain_owed() {
    WRITE_CAPTURED.with(|captured| captured.borrow_mut().clear());
    WRITABLE_DRAIN_COUNT.with(|count| *count.borrow_mut() = 0);
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let handle = raw_ptr_from_value(writable_with_held_writes(3.0)) as i64;
    let drain =
        box_pointer(js_closure_alloc(crate::fn_info!(capture_drain_listener, 0), 0) as *const u8);
    let _ = js_node_stream_method_on(handle, string_value("drain"), drain);
    let write = |text: &str| {
        js_node_stream_method_write(handle, string_value(text), undefined, undefined).to_bits()
    };
    assert_eq!(write("aaa"), TAG_FALSE);
    assert_eq!(write("b"), TAG_FALSE);
    complete_held_write(undefined);
    assert_eq!(write("c"), TAG_TRUE);
    complete_held_write(undefined);
    complete_held_write(undefined);
    crate::promise::js_promise_run_microtasks();
    WRITABLE_DRAIN_COUNT.with(|count| assert_eq!(*count.borrow(), 1));
}

/// What a failed write left in the buffer never reaches `_write`.
#[test]
fn end_after_a_failed_write_starts_no_buffered_write() {
    WRITE_CAPTURED.with(|captured| captured.borrow_mut().clear());
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let stream = writable_with_held_writes(8.0);
    let handle = raw_ptr_from_value(stream) as i64;
    set_hidden_value(stream, Slot::DestroyError, string_value("failed"));
    let _ = js_node_stream_method_write(handle, string_value("b"), undefined, undefined);
    let _ = js_node_stream_method_end(handle, undefined);
    PENDING_WRITE_CALLBACK.with(|pending| assert!(pending.borrow().is_none()));
}

#[test]
fn writable_write_returns_true_once_a_sync_callback_cleared_its_length() {
    WRITE_CAPTURED.with(|captured| captured.borrow_mut().clear());

    let opts = crate::object::js_object_alloc(0, 2);
    let closure = js_closure_alloc(crate::fn_info!(write_capture, 3; with_declared(3)), 0);
    js_object_set_field_by_name(
        opts,
        hidden_key(b"write"),
        f64::from_bits(JSValue::pointer(closure as *const u8).bits()),
    );
    js_object_set_field_by_name(opts, hidden_key(b"highWaterMark"), 1.0);

    let stream = js_node_stream_writable_new(box_pointer(opts as *const u8));
    let handle = raw_ptr_from_value(stream) as i64;
    let undefined = f64::from_bits(TAG_UNDEFINED);

    // node: the return is computed after `_write`, whose synchronous callback
    // already gave the length back (`true`, length 0, no drain owed).
    assert_eq!(
        js_node_stream_method_write(handle, string_value("xx"), undefined, undefined).to_bits(),
        TAG_TRUE
    );
    assert_eq!(js_node_stream_method_writable_length(handle), 0.0);
    assert_eq!(
        js_node_stream_method_writable_need_drain(handle).to_bits(),
        TAG_FALSE
    );
    WRITE_CAPTURED.with(|captured| assert_eq!(*captured.borrow(), vec![b"xx".to_vec()]));
}

#[test]
fn writable_end_waits_for_pending_write_before_finish() {
    WRITABLE_FINISH_COUNT.with(|count| *count.borrow_mut() = 0);
    WRITABLE_CLOSE_COUNT.with(|count| *count.borrow_mut() = 0);
    PENDING_WRITE_CALLBACK.with(|pending| *pending.borrow_mut() = None);

    let opts = crate::object::js_object_alloc(0, 1);
    let closure = js_closure_alloc(
        crate::fn_info!(write_capture_pending, 3; with_declared(3)),
        0,
    );
    js_object_set_field_by_name(
        opts,
        hidden_key(b"write"),
        f64::from_bits(JSValue::pointer(closure as *const u8).bits()),
    );

    let stream = js_node_stream_writable_new(box_pointer(opts as *const u8));
    let handle = raw_ptr_from_value(stream) as i64;
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let finish =
        box_pointer(js_closure_alloc(crate::fn_info!(capture_finish_listener, 0), 0) as *const u8);
    let close =
        box_pointer(js_closure_alloc(crate::fn_info!(capture_close_listener, 0), 0) as *const u8);
    let _ = js_node_stream_method_on(handle, string_value("finish"), finish);
    let _ = js_node_stream_method_on(handle, string_value("close"), close);

    let _ = js_node_stream_method_write(handle, string_value("pending"), undefined, undefined);
    let _ = js_node_stream_method_end(handle, f64::from_bits(TAG_UNDEFINED));
    let _ = crate::promise::js_promise_run_microtasks();
    WRITABLE_FINISH_COUNT.with(|count| assert_eq!(*count.borrow(), 0));
    WRITABLE_CLOSE_COUNT.with(|count| assert_eq!(*count.borrow(), 0));

    let cb = PENDING_WRITE_CALLBACK.with(|pending| pending.borrow_mut().take().unwrap());
    unsafe {
        let _ = crate::closure::js_native_call_value(
            cb,
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
        );
    }
    let _ = crate::promise::js_promise_run_microtasks();
    WRITABLE_FINISH_COUNT.with(|count| assert_eq!(*count.borrow(), 1));
    WRITABLE_CLOSE_COUNT.with(|count| assert_eq!(*count.borrow(), 1));
}

#[test]
fn writable_end_callback_runs_before_finish_and_close_events() {
    WRITABLE_FINISH_COUNT.with(|count| *count.borrow_mut() = 0);
    WRITABLE_CLOSE_COUNT.with(|count| *count.borrow_mut() = 0);
    WRITABLE_END_CALLBACK_SNAPSHOT.with(|snapshot| *snapshot.borrow_mut() = None);
    PENDING_WRITE_CALLBACK.with(|pending| *pending.borrow_mut() = None);

    let opts = crate::object::js_object_alloc(0, 1);
    let closure = js_closure_alloc(
        crate::fn_info!(write_capture_pending, 3; with_declared(3)),
        0,
    );
    js_object_set_field_by_name(
        opts,
        hidden_key(b"write"),
        f64::from_bits(JSValue::pointer(closure as *const u8).bits()),
    );

    let stream = js_node_stream_writable_new(box_pointer(opts as *const u8));
    let handle = raw_ptr_from_value(stream) as i64;
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let finish =
        box_pointer(js_closure_alloc(crate::fn_info!(capture_finish_listener, 0), 0) as *const u8);
    let close =
        box_pointer(js_closure_alloc(crate::fn_info!(capture_close_listener, 0), 0) as *const u8);
    let end_cb = js_closure_alloc(crate::fn_info!(capture_end_callback_state, 0), 1);
    js_closure_set_capture_f64(end_cb, 0, stream);
    let end_cb_value = box_pointer(end_cb as *const u8);
    let _ = js_node_stream_method_on(handle, string_value("finish"), finish);
    let _ = js_node_stream_method_on(handle, string_value("close"), close);

    let _ = js_node_stream_method_write(handle, string_value("pending"), undefined, undefined);
    let _ = js_node_stream_method_end3(handle, undefined, undefined, end_cb_value);
    let _ = crate::promise::js_promise_run_microtasks();
    WRITABLE_END_CALLBACK_SNAPSHOT.with(|snapshot| assert!(snapshot.borrow().is_none()));

    let cb = PENDING_WRITE_CALLBACK.with(|pending| pending.borrow_mut().take().unwrap());
    unsafe {
        let _ = crate::closure::js_native_call_value(
            cb,
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
        );
    }
    let _ = crate::promise::js_promise_run_microtasks();

    WRITABLE_END_CALLBACK_SNAPSHOT.with(|snapshot| {
        assert_eq!(*snapshot.borrow(), Some((0, 0, true, false)));
    });
    WRITABLE_FINISH_COUNT.with(|count| assert_eq!(*count.borrow(), 1));
    WRITABLE_CLOSE_COUNT.with(|count| assert_eq!(*count.borrow(), 1));
}

#[test]
fn writable_lifecycle_flags_reflect_end_and_finish() {
    WRITABLE_FINISH_COUNT.with(|count| *count.borrow_mut() = 0);
    WRITABLE_CLOSE_COUNT.with(|count| *count.borrow_mut() = 0);

    let scope = crate::gc::RuntimeHandleScope::new();
    let opts = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 1));
    let closure = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(write_capture, 3; with_declared(3)),
        0,
    ));
    js_object_set_field_by_name(
        opts.get_raw_mut_ptr(),
        hidden_key(b"write"),
        box_pointer(closure.get_raw_const_ptr()),
    );
    let stream = scope.root_nanbox_f64(js_node_stream_writable_new(box_pointer(
        opts.get_raw_const_ptr(),
    )));
    let handle = || raw_ptr_from_value(stream.get_nanbox_f64()) as i64;
    let object = || raw_ptr_from_value(stream.get_nanbox_f64()) as *const ObjectHeader;

    assert_eq!(js_node_stream_method_writable(handle()).to_bits(), TAG_TRUE);
    assert_eq!(
        js_object_get_field_by_name_f64(object(), hidden_key(b"writable")).to_bits(),
        TAG_TRUE
    );
    assert_eq!(
        js_object_get_field_by_name_f64(object(), hidden_key(b"closed")).to_bits(),
        TAG_FALSE
    );
    assert_eq!(
        js_node_stream_method_writable_ended(handle()).to_bits(),
        TAG_FALSE
    );
    assert_eq!(
        js_node_stream_method_writable_finished(handle()).to_bits(),
        TAG_FALSE
    );

    let finish = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(capture_finish_listener, 0),
        0,
    ));
    let close = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(capture_close_listener, 0),
        0,
    ));
    let finish_event = scope.root_nanbox_f64(string_value("finish"));
    let close_event = scope.root_nanbox_f64(string_value("close"));
    let _ = js_node_stream_method_on(
        handle(),
        finish_event.get_nanbox_f64(),
        box_pointer(finish.get_raw_const_ptr()),
    );
    let _ = js_node_stream_method_on(
        handle(),
        close_event.get_nanbox_f64(),
        box_pointer(close.get_raw_const_ptr()),
    );

    let done = scope.root_nanbox_f64(string_value("done"));
    let _ = js_node_stream_method_end(handle(), done.get_nanbox_f64());
    assert_eq!(
        js_node_stream_method_writable(handle()).to_bits(),
        TAG_FALSE
    );
    assert_eq!(
        js_node_stream_method_writable_ended(handle()).to_bits(),
        TAG_TRUE
    );
    assert_eq!(
        js_node_stream_method_writable_finished(handle()).to_bits(),
        TAG_FALSE
    );

    let _ = crate::promise::js_promise_run_microtasks();
    assert_eq!(
        js_node_stream_method_writable_finished(handle()).to_bits(),
        TAG_TRUE
    );
    assert_eq!(
        js_object_get_field_by_name_f64(object(), hidden_key(b"writableFinished")).to_bits(),
        TAG_TRUE
    );
    assert_eq!(
        js_object_get_field_by_name_f64(object(), hidden_key(b"closed")).to_bits(),
        TAG_TRUE
    );
    WRITABLE_FINISH_COUNT.with(|count| assert_eq!(*count.borrow(), 1));
    WRITABLE_CLOSE_COUNT.with(|count| assert_eq!(*count.borrow(), 1));
}

#[test]
fn readable_emit_close_false_suppresses_destroy_close_event() {
    WRITABLE_CLOSE_COUNT.with(|count| *count.borrow_mut() = 0);

    let opts = crate::object::js_object_alloc(0, 1);
    js_object_set_field_by_name(opts, hidden_key(b"emitClose"), f64::from_bits(TAG_FALSE));
    let stream = js_node_stream_readable_new(box_pointer(opts as *const u8));
    let handle = raw_ptr_from_value(stream) as i64;
    let close =
        box_pointer(js_closure_alloc(crate::fn_info!(capture_close_listener, 0), 0) as *const u8);
    let _ = js_node_stream_method_on(handle, string_value("close"), close);

    let _ = js_node_stream_method_destroy(
        handle,
        f64::from_bits(TAG_UNDEFINED),
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    let _ = crate::promise::js_promise_run_microtasks();

    assert_eq!(js_node_stream_method_destroyed(handle).to_bits(), TAG_TRUE);
    assert_eq!(js_node_stream_method_closed(handle).to_bits(), TAG_TRUE);
    WRITABLE_CLOSE_COUNT.with(|count| assert_eq!(*count.borrow(), 0));
}

#[test]
fn readable_auto_destroy_false_does_not_close_after_end() {
    WRITABLE_CLOSE_COUNT.with(|count| *count.borrow_mut() = 0);
    READABLE_END_COUNT.with(|count| *count.borrow_mut() = 0);
    READABLE_DATA_CAPTURED.with(|captured| captured.borrow_mut().clear());

    let opts = crate::object::js_object_alloc(0, 1);
    js_object_set_field_by_name(opts, hidden_key(b"autoDestroy"), f64::from_bits(TAG_FALSE));
    let stream = js_node_stream_readable_new(box_pointer(opts as *const u8));
    let handle = raw_ptr_from_value(stream) as i64;
    let close =
        box_pointer(js_closure_alloc(crate::fn_info!(capture_close_listener, 0), 0) as *const u8);
    let data_closure = js_closure_alloc(
        crate::fn_info!(capture_data_listener, 1; with_declared(1)),
        1,
    );
    crate::closure::js_closure_set_capture_f64(data_closure, 0, stream);
    let data = box_pointer(data_closure as *const u8);
    let end_closure = js_closure_alloc(
        crate::fn_info!(capture_end_listener, 0; with_declared(0)),
        1,
    );
    crate::closure::js_closure_set_capture_f64(end_closure, 0, stream);
    let end = box_pointer(end_closure as *const u8);

    let _ = js_node_stream_method_on(handle, string_value("close"), close);
    let _ = js_node_stream_method_on(handle, string_value("data"), data);
    let _ = js_node_stream_method_on(handle, string_value("end"), end);
    let _ = js_node_stream_method_push(handle, string_value("a"));
    let _ = js_node_stream_method_push(handle, f64::from_bits(TAG_NULL));
    let _ = crate::promise::js_promise_run_microtasks();

    READABLE_DATA_CAPTURED
        .with(|captured| assert_eq!(captured.borrow().as_slice(), &[b"a".to_vec()]));
    READABLE_END_COUNT.with(|count| assert_eq!(*count.borrow(), 1));
    assert_eq!(js_node_stream_method_destroyed(handle).to_bits(), TAG_FALSE);
    assert_eq!(js_node_stream_method_closed(handle).to_bits(), TAG_FALSE);
    WRITABLE_CLOSE_COUNT.with(|count| assert_eq!(*count.borrow(), 0));
}

#[test]
fn stream_destroy_with_error_marks_errored_state() {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED)));
    let destroy = scope.root_nanbox_f64(bound_method(stream.get_nanbox_f64(), b"destroy"));
    let err = scope.root_nanbox_f64(string_value("boom"));
    let error_listener = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(noop_listener, 0; with_declared(0)),
        0,
    ));
    let error_event = scope.root_nanbox_f64(string_value("error"));
    let handle = || raw_ptr_from_value(stream.get_nanbox_f64()) as i64;
    let _ = js_node_stream_method_on(
        handle(),
        error_event.get_nanbox_f64(),
        box_pointer(error_listener.get_raw_const_ptr()),
    );

    assert_eq!(js_node_stream_method_errored(handle()).to_bits(), TAG_NULL);
    let args = [err.get_nanbox_f64()];
    let ret = unsafe {
        crate::closure::js_native_call_value(
            destroy.get_nanbox_f64(),
            crate::closure::plain_call_receiver(),
            args.as_ptr(),
            args.len(),
        )
    };

    assert_eq!(ret.to_bits(), stream.get_nanbox_f64().to_bits());
    // node's `destroy(err)` sets `errored` before it returns; `isErrored` waits
    // for the 'error' event.
    assert_eq!(
        js_node_stream_method_errored(handle()).to_bits(),
        err.get_nanbox_f64().to_bits()
    );
    assert_eq!(
        js_node_stream_is_errored(stream.get_nanbox_f64()).to_bits(),
        TAG_FALSE
    );
    let _ = crate::promise::js_promise_run_microtasks();
    assert_eq!(
        js_node_stream_is_errored(stream.get_nanbox_f64()).to_bits(),
        TAG_TRUE
    );
    assert_eq!(
        js_node_stream_method_errored(handle()).to_bits(),
        err.get_nanbox_f64().to_bits()
    );
}

#[test]
fn readable_pause_native_dispatch_returns_stream() {
    let stream = js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED));
    let handle = raw_ptr_from_value(stream) as i64;

    assert_eq!(
        js_node_stream_method_pause(handle).to_bits(),
        stream.to_bits()
    );
}

#[test]
fn readable_exposes_async_dispose_symbol_method() {
    let stream = js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED));
    let handle = raw_ptr_from_value(stream) as i64;
    let async_dispose = crate::symbol::well_known_symbol("asyncDispose");
    let method = unsafe {
        crate::symbol::js_object_get_symbol_property(
            stream,
            box_pointer(async_dispose as *const u8),
        )
    };

    assert!(is_callable_value(method));
    // G1: `Readable.prototype[Symbol.asyncDispose]`, called on the stream.
    let result = unsafe {
        crate::closure::native_call_value_this(
            method,
            crate::closure::JsThis::from_f64(stream),
            std::ptr::null(),
            0,
        )
    };
    assert_ne!(result.to_bits(), TAG_UNDEFINED);
    assert_eq!(js_node_stream_method_destroyed(handle).to_bits(), TAG_TRUE);
}

#[test]
fn readable_aborted_reflects_destroy_before_end() {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED)));
    let err = scope.root_nanbox_f64(string_value("abort"));
    let error_listener = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(noop_listener, 0; with_declared(0)),
        0,
    ));
    let error_event = scope.root_nanbox_f64(string_value("error"));
    let handle = || raw_ptr_from_value(stream.get_nanbox_f64()) as i64;
    let _ = js_node_stream_method_on(
        handle(),
        error_event.get_nanbox_f64(),
        box_pointer(error_listener.get_raw_const_ptr()),
    );

    assert_eq!(
        js_node_stream_method_readable_aborted(handle()).to_bits(),
        TAG_FALSE
    );
    assert_eq!(
        js_object_get_field_by_name_f64(
            raw_ptr_from_value(stream.get_nanbox_f64()) as *const ObjectHeader,
            hidden_key(b"readableAborted"),
        )
        .to_bits(),
        TAG_FALSE
    );

    let _ = js_node_stream_method_destroy(
        handle(),
        err.get_nanbox_f64(),
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    assert_eq!(
        js_node_stream_method_readable_aborted(handle()).to_bits(),
        TAG_TRUE
    );
    assert_eq!(
        js_object_get_field_by_name_f64(
            raw_ptr_from_value(stream.get_nanbox_f64()) as *const ObjectHeader,
            hidden_key(b"readableAborted"),
        )
        .to_bits(),
        TAG_TRUE
    );
    let _ = crate::promise::js_promise_run_microtasks();
    assert_eq!(
        js_node_stream_method_readable_aborted(handle()).to_bits(),
        TAG_TRUE
    );

    let ended = scope.root_nanbox_f64(js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED)));
    let ended_error_listener = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(noop_listener, 0; with_declared(0)),
        0,
    ));
    let ended_handle = || raw_ptr_from_value(ended.get_nanbox_f64()) as i64;
    let _ = js_node_stream_method_on(
        ended_handle(),
        error_event.get_nanbox_f64(),
        box_pointer(ended_error_listener.get_raw_const_ptr()),
    );
    let _ = js_node_stream_method_push(ended_handle(), f64::from_bits(TAG_NULL));
    let _ = js_node_stream_method_destroy(
        ended_handle(),
        err.get_nanbox_f64(),
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    assert_eq!(
        js_node_stream_method_readable_aborted(ended_handle()).to_bits(),
        TAG_FALSE
    );
}

#[test]
fn stream_native_receiver_methods_update_hidden_state() {
    let scope = crate::gc::RuntimeHandleScope::new();
    let emitting = scope.root_nanbox_f64(js_node_stream_passthrough_new(f64::from_bits(
        TAG_UNDEFINED,
    )));
    let err = scope.root_nanbox_f64(string_value("boom"));
    let error_event = scope.root_nanbox_f64(string_value("error"));
    let emit_listener = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(noop_listener, 0; with_declared(0)),
        0,
    ));
    let emitting_handle = || raw_ptr_from_value(emitting.get_nanbox_f64()) as i64;
    let _ = js_node_stream_method_on(
        emitting_handle(),
        error_event.get_nanbox_f64(),
        box_pointer(emit_listener.get_raw_const_ptr()),
    );

    assert_eq!(
        js_node_stream_method_emit(
            emitting_handle(),
            error_event.get_nanbox_f64(),
            err.get_nanbox_f64(),
        )
        .to_bits(),
        TAG_TRUE
    );
    assert!(js_node_stream_hidden_error_after_read(emitting.get_nanbox_f64()).is_some());

    let ended = scope.root_nanbox_f64(js_node_stream_passthrough_new(f64::from_bits(
        TAG_UNDEFINED,
    )));
    let ended_handle = || raw_ptr_from_value(ended.get_nanbox_f64()) as i64;
    let _ = js_node_stream_method_end(ended_handle(), f64::from_bits(TAG_UNDEFINED));
    assert!(js_node_stream_is_stub_ended_after_read(
        ended.get_nanbox_f64()
    ));

    let destroyed = scope.root_nanbox_f64(js_node_stream_passthrough_new(f64::from_bits(
        TAG_UNDEFINED,
    )));
    let destroy_listener = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(noop_listener, 0; with_declared(0)),
        0,
    ));
    let destroyed_handle = || raw_ptr_from_value(destroyed.get_nanbox_f64()) as i64;
    let _ = js_node_stream_method_on(
        destroyed_handle(),
        error_event.get_nanbox_f64(),
        box_pointer(destroy_listener.get_raw_const_ptr()),
    );
    let _ = js_node_stream_method_destroy(
        destroyed_handle(),
        err.get_nanbox_f64(),
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    assert!(errored_value(destroyed.get_nanbox_f64()).is_some());
    assert!(readable_hidden_error(destroyed.get_nanbox_f64()).is_none());
    let _ = crate::promise::js_promise_run_microtasks();
    assert!(js_node_stream_hidden_error_after_read(destroyed.get_nanbox_f64()).is_some());
}

/// A public native method can receive a different runtime layout as its event map.
#[test]
fn listener_store_follows_the_programs_events_object_and_key() {
    use crate::object::{node_http_prototypes as http, runtime_layouts::incoming_slot};
    crate::gc::initialize_runtime_fixture();
    let scope = crate::gc::RuntimeHandleScope::new();
    let undef = f64::from_bits(TAG_UNDEFINED);
    let req = scope.root_nanbox_f64(unsafe { http::js_node_http_incoming_message_create(undef) });
    unsafe { http::js_node_http_incoming_message_init(req.get_nanbox_f64(), undef) };
    let socket_slot = || {
        let obj = object_ptr_from_value(req.get_nanbox_f64()).unwrap();
        crate::object::js_object_get_field(obj, incoming_slot::SOCKET).bits()
    };
    assert_eq!(socket_slot(), TAG_UNDEFINED);
    let emitter = scope.root_nanbox_f64(js_event_emitter_object_new(undef));
    crate::runtime_state_key!(b"_events")
        .write_value(emitter.get_nanbox_f64(), req.get_nanbox_f64());
    let cb = scope.root_nanbox_f64(box_pointer(
        js_closure_alloc(crate::fn_info!(noop_listener, 0), 0).cast(),
    ));
    let event = scope.root_nanbox_f64(string_value("socket"));
    let register = |listener: f64| {
        js_node_stream_method_on(
            raw_ptr_from_value(emitter.get_nanbox_f64()) as i64,
            event.get_nanbox_f64(),
            listener,
        );
    };
    register(cb.get_nanbox_f64());
    assert_eq!(
        crate::runtime_state_key!(b"socket")
            .read_value(req.get_nanbox_f64())
            .to_bits(),
        cb.get_nanbox_u64()
    );
    assert_eq!(socket_slot(), cb.get_nanbox_u64());

    let next = scope.root_nanbox_f64(box_pointer(
        js_closure_alloc(crate::fn_info!(noop_listener, 0), 0).cast(),
    ));
    let socket_list = || {
        let value = f64::from_bits(socket_slot());
        assert_eq!(crate::array::js_array_is_array(value).to_bits(), TAG_TRUE);
        raw_ptr_from_value(value) as *const crate::array::ArrayHeader
    };
    register(next.get_nanbox_f64());
    assert_eq!(crate::array::js_array_length(socket_list()), 2);
    assert_eq!(
        crate::array::js_array_get_f64(socket_list(), 0).to_bits(),
        cb.get_nanbox_u64()
    );
    assert_eq!(
        crate::array::js_array_get_f64(socket_list(), 1).to_bits(),
        next.get_nanbox_u64()
    );

    register(cb.get_nanbox_f64());
    assert_eq!(crate::array::js_array_length(socket_list()), 3);
    assert_eq!(
        crate::array::js_array_get_f64(socket_list(), 2).to_bits(),
        cb.get_nanbox_u64()
    );
}

#[test]
fn readable_reinitialization_fills_an_incoming_message_hook() {
    use crate::object::node_http_prototypes as http;
    crate::gc::initialize_runtime_fixture();
    let scope = crate::gc::RuntimeHandleScope::new();
    let undef = f64::from_bits(TAG_UNDEFINED);
    let req = scope.root_nanbox_f64(unsafe { http::js_node_http_incoming_message_create(undef) });
    unsafe { http::js_node_http_incoming_message_init(req.get_nanbox_f64(), undef) };
    let own_read = || unsafe {
        crate::runtime_state_key!(b"_read")
            .read_own(object_ptr_from_value(req.get_nanbox_f64()).unwrap())
    };
    assert!(own_read().is_none());
    let opts = scope.root_nanbox_f64(box_pointer(crate::object::js_object_alloc_plain(1).cast()));
    let cb = scope.root_nanbox_f64(box_pointer(
        js_closure_alloc(crate::fn_info!(noop_listener, 0), 0).cast(),
    ));
    crate::runtime_state_key!(b"read").write_value(opts.get_nanbox_f64(), cb.get_nanbox_f64());
    js_node_stream_readable_subclass_init(req.get_nanbox_f64(), opts.get_nanbox_f64());
    assert_eq!(own_read().map(f64::to_bits), Some(cb.get_nanbox_u64()));
}

/// node's `_addListener`: a function plus a listener make the pair carrying
/// `list[kEmitting] = 0`; a third listener grows that list, which keeps it.
#[test]
fn listener_pair_carries_the_emitting_key_and_grows_in_place() {
    crate::gc::initialize_runtime_fixture();
    let scope = crate::gc::RuntimeHandleScope::new();
    let undef = f64::from_bits(TAG_UNDEFINED);
    let emitter = scope.root_nanbox_f64(js_event_emitter_object_new(undef));
    let event = scope.root_nanbox_f64(string_value("x"));
    let listener = || {
        scope.root_nanbox_f64(box_pointer(
            js_closure_alloc(crate::fn_info!(noop_listener, 0), 0).cast(),
        ))
    };
    let (a, b, c) = (listener(), listener(), listener());
    let register = |l: f64| {
        js_node_stream_method_on(
            raw_ptr_from_value(emitter.get_nanbox_f64()) as i64,
            event.get_nanbox_f64(),
            l,
        );
    };
    let list = || {
        let events = crate::runtime_state_key!(b"_events").read_value(emitter.get_nanbox_f64());
        crate::runtime_state_key::read_computed(events, event.get_nanbox_f64())
    };
    let k_emitting = || {
        crate::object::runtime_layouts::runtime_symbol_value(
            &crate::object::runtime_layouts::NP_SYMBOL_K_EMITTING,
        )
    };
    register(a.get_nanbox_f64());
    assert_eq!(list().to_bits(), a.get_nanbox_u64());
    register(b.get_nanbox_f64());
    let pair = list();
    assert_eq!(crate::array::js_array_is_array(pair).to_bits(), TAG_TRUE);
    let arr = raw_ptr_from_value(pair) as *const crate::array::ArrayHeader;
    assert_eq!(crate::array::js_array_length(arr), 2);
    assert_eq!(
        crate::array::js_array_get_f64(arr, 0).to_bits(),
        a.get_nanbox_u64()
    );
    assert_eq!(
        crate::array::js_array_get_f64(arr, 1).to_bits(),
        b.get_nanbox_u64()
    );
    assert_eq!(
        crate::runtime_state_key::read_computed(pair, k_emitting()),
        0.0
    );
    register(c.get_nanbox_f64());
    let grown = list();
    let arr = raw_ptr_from_value(grown) as *const crate::array::ArrayHeader;
    assert_eq!(crate::array::js_array_length(arr), 3);
    assert_eq!(
        crate::array::js_array_get_f64(arr, 2).to_bits(),
        c.get_nanbox_u64()
    );
    assert_eq!(
        crate::runtime_state_key::read_computed(grown, k_emitting()),
        0.0
    );
}
/// node's `list.push(listener)` on a real Array list: the append may move the
/// Array head (a copy plus a forwarding header). The list keeps its identity,
/// and the own slot of `_events` that held the old head now holds the new
/// one (`heal_moved_list`), so `_events[type]` is no stale forwarded head.
#[test]
fn a_listener_list_whose_push_moved_its_head_is_healed_in_the_event_map() {
    crate::gc::initialize_runtime_fixture();
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = crate::gc::RuntimeHandleScope::new();
    let undef = f64::from_bits(TAG_UNDEFINED);
    let emitter = scope.root_nanbox_f64(js_event_emitter_object_new(undef));
    let event = scope.root_nanbox_f64(string_value("x"));
    let register = || {
        let l = scope.root_nanbox_f64(box_pointer(
            js_closure_alloc(crate::fn_info!(noop_listener, 0), 0).cast(),
        ));
        js_node_stream_method_on(
            raw_ptr_from_value(emitter.get_nanbox_f64()) as i64,
            event.get_nanbox_f64(),
            l.get_nanbox_f64(),
        );
    };
    let held = || {
        let events = crate::runtime_state_key!(b"_events").read_value(emitter.get_nanbox_f64());
        crate::runtime_state_key::read_computed(events, event.get_nanbox_f64())
    };
    register();
    register();
    // Below the default limit of 10: no leak warning.
    let mut moved = false;
    for count in 3..=9u32 {
        let before = scope.root_nanbox_f64(held());
        let old = raw_ptr_from_value(before.get_nanbox_f64()) as *const crate::array::ArrayHeader;
        register();
        let now = raw_ptr_from_value(held()) as *const crate::array::ArrayHeader;
        let live = crate::array::clean_arr_ptr(old);
        assert_eq!(
            now, live,
            "_events[type] holds the live head of the one list"
        );
        assert_eq!(crate::array::js_array_length(now), count);
        if live != old {
            moved = true;
            break;
        }
    }
    assert!(
        moved,
        "a push moved the list head (unit tests grow by copy)"
    );
}

/// node's pipeline from an iterable into a finished stream never settles, so
/// no parity case can cover it: the lost chunk is reported here.
#[test]
fn pipeline_chunks_into_a_finished_stream_are_an_error() {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_node_stream_writable_new(f64::from_bits(TAG_UNDEFINED)));
    for slot in [hidden_finish_emitted_key(), Slot::Destroyed] {
        set_hidden_value(stream.get_nanbox_f64(), slot, f64::from_bits(TAG_TRUE));
    }
    let chunk = scope.root_nanbox_f64(string_value("a"));
    let chunks =
        crate::array::js_array_push_f64(crate::array::js_array_alloc(1), chunk.get_nanbox_f64());
    let err = write_pipeline_chunks_to_stream(
        stream.get_nanbox_f64(),
        box_pointer(chunks.cast::<u8>()),
        true,
    )
    .expect_err("the chunk is lost");
    let code = crate::node_submodules::error_own_string(
        JSValue::from_bits(err.to_bits()).as_pointer::<crate::error::ErrorHeader>(),
        "code",
    );
    assert_eq!(code.as_deref(), Some("ERR_STREAM_WRITE_AFTER_END"));

    let none = box_pointer(crate::array::js_array_alloc(0).cast::<u8>());
    assert!(write_pipeline_chunks_to_stream(stream.get_nanbox_f64(), none, true).is_ok());
}

#[path = "node_stream_event_emitter/listener_array_tests.rs"]
mod listener_array_tests;
