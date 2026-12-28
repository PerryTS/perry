use super::*;

unsafe fn promise_in_frame(owner: *mut c_void, slot: u32) -> *mut crate::promise::Promise {
    JSValue::from_bits(super::frame(owner).get(slot).to_bits())
        .as_pointer::<crate::promise::Promise>()
        .cast_mut()
}

#[test]
fn promise_poll_handles_pending_rejection_and_preserves_the_original_error_through_gc_and_cleanup()
{
    let _nursery = crate::gc::CopyingNurseryTestGuard::new(0);
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuate = crate::gc::knob_overrides::ForcedEvacuationTestGuard::on();
    crate::gc::gc_init();
    unsafe {
        let owner = perry_component_frame_new();
        let promise = super::frame(owner).add(crate::value::js_nanbox_pointer(
            crate::promise::js_promise_new() as i64,
        ));
        let mut output = u32::MAX;
        assert_eq!(
            perry_component_frame_promise_poll(owner, promise, &mut output),
            0
        );
        let input = perry_component_frame_new();
        let reason = perry_component_frame_object(input);
        let number = perry_component_frame_number(input, 123.0);
        perry_component_frame_set(input, reason, b"marker".as_ptr(), 6, number);
        let unhandled = crate::promise::rejection::unhandled_rejection_count();
        crate::promise::js_promise_reject(
            promise_in_frame(owner, promise),
            super::frame(input).get(reason),
        );
        assert_eq!(
            crate::promise::rejection::unhandled_rejection_count(),
            unhandled,
            "the C observer handles rejection even before it settles"
        );
        perry_component_frame_drop(input);
        crate::gc::gc_collect_minor();
        assert_eq!(
            perry_component_frame_promise_poll(owner, promise, &mut output),
            -1
        );
        assert_eq!(output, 0);
        assert_eq!(
            super::frame(owner).error().unwrap().to_bits(),
            (*promise_in_frame(owner, promise)).reason.to_bits()
        );
        crate::gc::gc_collect_minor();
        // Invalid cleanup must not overwrite the already recorded rejection.
        assert_eq!(
            perry_component_frame_promise_poll(owner, u32::MAX, std::ptr::null_mut()),
            -1
        );
        assert_eq!(
            super::frame(owner).error().unwrap().to_bits(),
            (*promise_in_frame(owner, promise)).reason.to_bits()
        );
        assert_eq!(
            field(super::frame(owner).error().unwrap(), b"marker"),
            123.0
        );
        perry_component_frame_drop(owner);
    }
}

#[test]
fn promise_poll_reports_invalid_c_output_type_and_slot_without_crossing_the_c_error_boundary() {
    crate::gc::gc_init();
    unsafe {
        for kind in 0..3 {
            let owner = perry_component_frame_new();
            let value = perry_component_frame_number(owner, 42.0);
            let mut output = 123;
            let status = match kind {
                0 => perry_component_frame_promise_poll(owner, value, std::ptr::null_mut()),
                1 => perry_component_frame_promise_poll(owner, value, &mut output),
                _ => perry_component_frame_promise_poll(owner, u32::MAX, &mut output),
            };
            assert_eq!(status, -1);
            assert_eq!(perry_component_frame_failed(owner), 1);
            assert_eq!(output, if kind == 0 { 123 } else { 0 });
            let error = super::frame(owner).error().unwrap();
            let message = crate::error::js_error_get_message(
                JSValue::from_bits(error.to_bits())
                    .as_pointer::<crate::error::ErrorHeader>()
                    .cast_mut(),
            );
            let message = string(crate::value::js_nanbox_string(message as i64));
            assert!(
                message.contains(match kind {
                    0 => "Missing component Promise output slot",
                    1 => "Expected a Promise in the component frame",
                    _ => "Invalid component frame slot",
                }),
                "{message}"
            );
            perry_component_frame_drop(owner);
        }
    }
}

extern "C-unwind" fn returned_array(
    closure: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let jobs = scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, 0));
    let result = scope.root_raw_mut_ptr(crate::array::js_array_alloc_with_length(1));
    // A numeric address is only a movement witness, not another managed root
    // for the returned array. The frame must retain and rewrite the real value.
    crate::array::js_array_set_f64(
        array(jobs.get_nanbox_f64()),
        1,
        result.get_raw_mut_ptr::<crate::array::ArrayHeader>() as usize as f64,
    );
    crate::value::js_nanbox_pointer(result.get_raw_mut_ptr::<crate::array::ArrayHeader>() as i64)
}

extern "C-unwind" fn record_checkpoint_job(
    closure: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let jobs = scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, 0));
    crate::gc::gc_collect_minor();
    let count = crate::array::js_array_get_f64(array(jobs.get_nanbox_f64()), 0);
    crate::array::js_array_set_f64(array(jobs.get_nanbox_f64()), 0, count + 1.0);
    undefined()
}

#[test]
fn scalar_limits_and_errors_never_unwind_through_the_adapter() {
    unsafe {
        let frame = perry_component_frame_new();
        let unsigned = perry_component_frame_u64(frame, u64::MAX);
        let signed = perry_component_frame_s64(frame, i64::MIN);
        assert_eq!(perry_component_frame_get_u64(frame, unsigned), u64::MAX);
        assert_eq!(perry_component_frame_get_s64(frame, signed), i64::MIN);
        assert_eq!(perry_component_frame_failed(frame), 0);
        assert_eq!(perry_component_frame_get_s64(frame, unsigned), 0);
        assert_eq!(perry_component_frame_failed(frame), 1);
        let first_error = super::frame(frame).error().unwrap();
        // A failed frame is inert and retains the first error.
        assert_eq!(perry_component_frame_object(frame), 0);
        assert_eq!(
            super::frame(frame).error().unwrap().to_bits(),
            first_error.to_bits()
        );
        perry_component_frame_drop(frame);

        let frame = perry_component_frame_new();
        let number = perry_component_frame_number(frame, 256.0);
        assert_eq!(
            perry_component_frame_get_integer(frame, number, 0.0, 255.0),
            0.0
        );
        assert_eq!(perry_component_frame_failed(frame), 1);
        perry_component_frame_drop(frame);
    }
}

#[test]
fn adapter_copies_strings_bytes_and_unicode_scalars() {
    unsafe {
        let frame = perry_component_frame_new();
        let data = [0, 127, 255];
        let bytes = perry_component_frame_bytes(frame, data.as_ptr(), data.len());
        let mut out = [0; 3];
        assert_eq!(perry_component_frame_bytes_len(frame, bytes), 3);
        perry_component_frame_bytes_copy(frame, bytes, out.as_mut_ptr(), out.len());
        assert_eq!(out, data);
        let character = perry_component_frame_char(frame, 0x1f30d);
        assert_eq!(perry_component_frame_get_char(frame, character), 0x1f30d);
        assert_eq!(perry_component_frame_failed(frame), 0);
        // Invalid Unicode is an adapter error, not a replacement character.
        perry_component_frame_char(frame, 0xd800);
        assert_eq!(perry_component_frame_failed(frame), 1);
        perry_component_frame_drop(frame);
    }
}

#[test]
fn guest_frame_growth_publishes_live_heads_and_keeps_all_slots_traced() {
    let _nursery = crate::gc::CopyingNurseryTestGuard::new(0);
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuate = crate::gc::knob_overrides::ForcedEvacuationTestGuard::on();
    crate::gc::gc_init();
    let mut frame = Frame::allocate_guest_frame();
    for n in 0..1025 {
        let value =
            crate::value::js_nanbox_pointer(crate::array::js_array_alloc_with_length(n % 7) as i64);
        assert_eq!(frame.add(value), n + 1);
        // The frame owns this live private array; this only inspects its
        // tracked header to reject a pre-growth forwarding stub.
        let header = unsafe {
            crate::value::addr_class::try_read_tracked_gc_header(array(frame.values()) as usize)
        }
        .unwrap();
        assert_eq!(
            unsafe { header.as_ref().gc_flags } & crate::gc::GC_FLAG_FORWARDED,
            0,
            "an owned frame must publish each grown array head"
        );
        if n % 127 == 0 {
            crate::gc::gc_collect_minor();
        }
    }
    crate::gc::gc_collect_minor();
    for n in 0..1025 {
        assert_eq!(
            crate::array::js_array_length(array(frame.get(n + 1))),
            n % 7
        );
    }
}

#[test]
fn guest_frame_drop_after_cell_teardown_never_resolves_its_stale_link() {
    crate::gc::gc_init();
    let domain = crate::async_context::job_domain::JobDomain::new();
    let mut deferred = Box::new(Frame::allocate_guest_frame());
    let pointer = (&raw mut *deferred).cast();
    assert!(domain.run(|| unsafe { perry_component_frame_import_begin(pointer) }) > 0);
    let frames = [
        Box::new(Frame::allocate_guest_frame()),
        unsafe { Box::from_raw(perry_component_frame_task_new().cast::<Frame>()) },
        deferred,
    ];
    for mut frame in frames {
        let alive = Arc::downgrade(&frame.alive);
        unsafe {
            crate::native_handle::finalize_native_handle_at_teardown(
                frame.owner_link().0 as *mut crate::native_handle::NativeHandleHeader,
            );
            assert!(!frame.alive.load(Ordering::Acquire));
            // The real teardown unmaps the cell. Release its test-only pin while
            // storage is still mapped, then poison the inert post-teardown token.
            payload::link_unref(frame.owner_link());
        }
        frame.owner = FrameOwner::Ready(OwnerLink(usize::MAX));
        // Loan retirement must also remain native-only after teardown. Even
        // poisoned slot metadata may be dropped without resolving the owner.
        frame.committed_borrows.push((u32::MAX, u32::MAX));
        drop(frame);
        assert!(
            alive.upgrade().is_none(),
            "both native anchor references must be released"
        );
    }
}

#[test]
fn copying_an_invalid_slot_fails_only_the_destination_and_preserves_its_first_error() {
    crate::gc::gc_init();
    unsafe {
        let source = perry_component_frame_new();
        let destination = perry_component_frame_new();
        assert_eq!(perry_component_frame_copy(destination, source, u32::MAX), 0);
        assert_eq!(perry_component_frame_failed(source), 0);
        assert_eq!(perry_component_frame_failed(destination), 1);
        let error = super::frame(destination).error().unwrap().to_bits();
        assert_eq!(perry_component_frame_copy(destination, source, u32::MAX), 0);
        assert_eq!(super::frame(destination).error().unwrap().to_bits(), error);
        perry_component_frame_drop(destination);
        perry_component_frame_drop(source);
    }
}
