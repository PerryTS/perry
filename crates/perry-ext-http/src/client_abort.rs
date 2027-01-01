//! AbortSignal wiring for ClientRequest.

use super::*;

unsafe extern "C" {
    fn js_abort_signal_resolve_ptr(value: f64) -> *mut ObjectHeader;
    fn js_abort_signal_is_aborted(signal: *mut ObjectHeader) -> i32;
    fn js_abort_signal_add_listener(signal: *mut ObjectHeader, event_type: f64, listener: f64);
    fn js_abort_signal_remove_listener(signal: *mut ObjectHeader, event_type: f64, listener: f64);
    fn js_abort_error_value() -> f64;
}

/// Whether `value` is an `AbortSignal`.
pub(crate) fn is_signal(value: f64) -> bool {
    // SAFETY: a live value.
    JsValue::from_bits(value.to_bits()).is_pointer()
        && unsafe { !js_abort_signal_resolve_ptr(value).is_null() }
}

fn abort_event_value() -> f64 {
    f64::from_bits(JsValue::from_string_ptr(alloc_string("abort").as_raw()).bits())
}

extern "C" fn request_signal_listener(
    closure: *const RawClosureHeader,
    _this: perry_ffi::JsThis,
) -> f64 {
    let request_handle = unsafe { crate::client_payloads::capture_handle_at(closure, 0) };
    push_event(PendingHttpEvent::SignalAbort { request_handle });
    f64::from_bits(TAG_UNDEFINED)
}

pub(crate) unsafe fn attach_request_signal(request_handle: Handle, options: f64) {
    unsafe {
        let signal_value =
            perry_ffi::object_field_by_name(JsValue::from_bits(options.to_bits()), "signal");
        if signal_value.is_undefined() || signal_value.is_null() {
            return;
        }
        let scope = perry_ffi::TransientRootScope::enter();
        let signal_value = scope.root_nanbox(f64::from_bits(signal_value.bits()));
        let signal = js_abort_signal_resolve_ptr(signal_value.get());
        if signal.is_null() {
            return;
        }
        if js_abort_signal_is_aborted(signal) != 0 {
            push_event(PendingHttpEvent::SignalAbort { request_handle });
            return;
        }
        with_handle_mut::<ClientRequestHandle, _, _>(request_handle, |request| {
            request.has_signal = true;
        });

        let listener =
            perry_ffi::alloc_closure(perry_ffi::js_function_info!(request_signal_listener, 0), 1);
        if listener.is_null() {
            return;
        }
        perry_ffi::set_closure_capture_f64(
            listener,
            0,
            crate::client_payloads::handle_capture(request_handle),
        );
        let listener_value = scope.root_nanbox(f64::from_bits(
            perry_ffi::JsValue::from_object_ptr(listener as usize as *mut u8).bits(),
        ));
        let event_value = scope.root_nanbox(abort_event_value());
        let signal = js_abort_signal_resolve_ptr(signal_value.get());
        js_abort_signal_add_listener(signal, event_value.get(), listener_value.get());
        with_handle_mut::<ClientRequestHandle, _, _>(request_handle, |request| {
            request.abort_signal_bits = signal_value.get().to_bits();
            request.abort_listener_bits = listener_value.get().to_bits();
        });
    }
}

pub(crate) unsafe fn cleanup_request_signal(request_handle: Handle) {
    unsafe {
        let Some((signal_bits, listener_bits)) =
            with_handle_mut::<ClientRequestHandle, _, _>(request_handle, |request| {
                let values = (request.abort_signal_bits, request.abort_listener_bits);
                request.abort_signal_bits = 0;
                request.abort_listener_bits = 0;
                values
            })
        else {
            return;
        };
        if signal_bits == 0 || listener_bits == 0 {
            return;
        }
        let scope = perry_ffi::TransientRootScope::enter();
        let signal_value = scope.root_nanbox(f64::from_bits(signal_bits));
        let listener_value = scope.root_nanbox(f64::from_bits(listener_bits));
        let event_value = scope.root_nanbox(abort_event_value());
        let signal = js_abort_signal_resolve_ptr(signal_value.get());
        if !signal.is_null() {
            js_abort_signal_remove_listener(signal, event_value.get(), listener_value.get());
        }
    }
}

pub(crate) unsafe fn handle_request_signal_abort(request_handle: Handle) {
    unsafe {
        let (already_done, socket_due) =
            with_handle_mut::<ClientRequestHandle, _, _>(request_handle, |request| {
                let was = request.completed;
                request.completed = true;
                (was, request.socket_due)
            })
            .unwrap_or((true, false));
        cleanup_request_signal(request_handle);
        if already_done {
            return;
        }
        let error = js_abort_error_value();
        if socket_due {
            if let Some(request) = get_handle_mut::<ClientRequestHandle>(request_handle) {
                request.program_error_bits = error.to_bits();
            }
            return;
        }
        if let Some(request) = get_handle_mut::<ClientRequestHandle>(request_handle) {
            request.program_error_bits = error.to_bits();
        }
        if let Some((pooled, socket)) = get_handle_mut::<ClientRequestHandle>(request_handle)
            .map(|request| (request.agent_active, request.socket_handle))
            && !pooled
            && socket != 0
            && let Some(socket) = crate::current_request_socket(request_handle)
        {
            perry_ext_net::native_transport::destroy(socket.value());
        }
        agent::connect::discard(request_handle);
        end_request(request_handle);
    }
}
