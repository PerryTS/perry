//! Event delivery through ordinary emitter properties and nextTick captures.

use super::payload_transport::{boxed_addr, raw_owner, undefined};
use perry_ffi::{JsThis, JsValue, RawClosureHeader, TransientRootScope};

unsafe extern "C" {
    fn js_perry_event_emit_span_rooted(
        scope: usize,
        resource: usize,
        owner: usize,
        event: *const u8,
        event_len: usize,
        args: *const f64,
        len: usize,
    ) -> f64;
    fn js_node_stream_listener_count_fast(owner: f64, event: *const u8, len: usize) -> i64;
    fn js_string_new_sso(data: *const u8, len: u32) -> f64;
    fn js_perry_event_emit_span_in_resource(
        resource: f64,
        owner: f64,
        event: *const u8,
        event_len: usize,
        args: *const f64,
        len: usize,
    ) -> f64;
    fn js_perry_event_emit_method_in_resource(
        resource: f64,
        owner: f64,
        args: *const f64,
        len: usize,
    ) -> f64;
    fn js_perry_event_call_in_resource(
        resource: f64,
        callback: f64,
        receiver: f64,
        args: *const f64,
        len: usize,
    ) -> f64;
    fn js_perry_event_uncaught(error: f64) -> f64;
    fn js_node_stream_method_listener_count(owner: i64, event: f64) -> f64;
    fn js_queue_next_tick(callback: i64);
}

pub(crate) fn string(text: &str) -> f64 {
    unsafe { js_string_new_sso(text.as_ptr(), text.len() as u32) }
}

/// The array is a traced JS object, including during allocation and callback
/// reentry. No Rust snapshot of callbacks or argument pointers is retained.
fn argument_array(scope: &TransientRootScope, args: &[f64]) -> perry_ffi::TransientRootedAddr {
    let args: Vec<_> = args.iter().map(|&arg| scope.root_nanbox(arg)).collect();
    let mut array = scope.root_addr(unsafe { perry_ffi::js_array_alloc(args.len() as u32) } as i64);
    for arg in args {
        let updated = unsafe {
            perry_ffi::js_array_push(
                array.get() as *mut perry_ffi::ArrayHeader,
                JsValue::from_bits(arg.get().to_bits()),
            )
        };
        array = scope.root_addr(updated as i64);
    }
    array
}

pub(crate) fn emit(owner: f64, event: &str, args: &[f64]) -> f64 {
    // Provider resolution is a callback-free read of an ordinary state edge.
    emit_in(super::payload_provider::resource(owner), owner, event, args)
}

pub(crate) fn emit_in(resource: f64, owner: f64, event: &str, args: &[f64]) -> f64 {
    unsafe {
        js_perry_event_emit_span_in_resource(
            resource,
            owner,
            event.as_ptr(),
            event.len(),
            args.as_ptr(),
            args.len(),
        )
    }
}

pub(crate) fn emit_rooted(
    scope: &TransientRootScope,
    resource: &perry_ffi::TransientRootedNanbox,
    owner: &perry_ffi::TransientRootedNanbox,
    event: &str,
    args: &[f64],
) -> f64 {
    unsafe {
        js_perry_event_emit_span_rooted(
            scope.runtime_token(),
            resource.runtime_token(),
            owner.runtime_token(),
            event.as_ptr(),
            event.len(),
            args.as_ptr(),
            args.len(),
        )
    }
}

pub(crate) fn listener_count(owner: f64, event: &str) -> usize {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let event = string(event);
    let result = unsafe { js_node_stream_method_listener_count(raw_owner(owner.get()), event) };
    JsValue::from_bits(result.to_bits()).to_number().max(0.0) as usize
}

/// Ordinary own-data emitter shapes need neither allocation nor field roots.
pub(crate) fn listener_count_fast(owner: f64, event: &str) -> Option<usize> {
    let count = unsafe { js_node_stream_listener_count_fast(owner, event.as_ptr(), event.len()) };
    (count >= 0).then_some(count as usize)
}

pub(crate) fn server_emit_in(resource: f64, owner: f64, args: &[f64]) {
    // SAFETY: the runtime roots the name and payload before entering JS.
    unsafe { js_perry_event_emit_method_in_resource(resource, owner, args.as_ptr(), args.len()) };
}

unsafe extern "C" fn server_tick(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    // SAFETY: queue_server_in captures the receiver, event, optional error
    // and provider. Only the provider is needed after dispatch.
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = perry_ffi::closure_capture_f64(closure, 0);
        let event = perry_ffi::closure_capture_f64(closure, 1);
        let error = perry_ffi::closure_capture_f64(closure, 2);
        let resource = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 3));
        let terminal = perry_ffi::closure_capture_f64(closure, 4) == 1.0;
        if JsValue::from_bits(error.to_bits()).is_undefined() {
            server_emit_in(resource.get(), owner, &[event]);
        } else {
            server_emit_in(resource.get(), owner, &[event, error]);
        }
        if terminal {
            super::payload_provider::retire(resource.get());
        }
    }
    undefined()
}

unsafe extern "C" fn listening_tick(closure: *const RawClosureHeader, this: JsThis) -> f64 {
    // A close between listen and emitListeningNT cancels the notification.
    unsafe {
        let owner = perry_ffi::closure_capture_f64(closure, 0);
        if JsValue::from_bits(super::payload_server::get(owner, "listening").to_bits()).to_bool() {
            server_tick(closure, this);
        }
    }
    undefined()
}

pub(crate) fn queue_server(owner: f64, event: &str, error: Option<f64>) {
    queue_server_in(
        super::payload_provider::resource(owner),
        owner,
        event,
        error,
        false,
    );
}

pub(crate) fn queue_server_in(
    resource: f64,
    owner: f64,
    event: &str,
    error: Option<f64>,
    terminal: bool,
) {
    let info = if event == "listening" {
        perry_ffi::js_function_info!(listening_tick, 0; with_flags(perry_ffi::FN_BUILTIN))
    } else {
        perry_ffi::js_function_info!(server_tick, 0; with_flags(perry_ffi::FN_BUILTIN))
    };
    schedule_emit(
        info,
        resource,
        owner,
        event,
        error.unwrap_or_else(undefined),
        terminal,
    );
}

unsafe extern "C" fn emit_tick(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    // SAFETY: queue_emit captures the provider, receiver, argument count
    // and all values (including the name). No allocation in JS until the
    // runtime has rooted the arguments.
    unsafe {
        let resource = perry_ffi::closure_capture_f64(closure, 0);
        let owner = perry_ffi::closure_capture_f64(closure, 1);
        let count = perry_ffi::closure_capture_f64(closure, 2) as u32;
        let values: Vec<_> = (0..count)
            .map(|i| perry_ffi::closure_capture_f64(closure, 3 + i))
            .collect();
        js_perry_event_emit_method_in_resource(resource, owner, values.as_ptr(), values.len());
    }
    undefined()
}

/// Capture the owner and arguments, never the method: a replacement
/// installed before nextTick must see the event.
pub(crate) fn queue_emit(owner: f64, event: &str, args: &[f64]) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let resource = scope.root_nanbox(super::payload_provider::resource(owner.get()));
    let args: Vec<_> = args.iter().map(|&arg| scope.root_nanbox(arg)).collect();
    let event = scope.root_nanbox(string(event));
    let callback = perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(emit_tick, 0; with_flags(perry_ffi::FN_BUILTIN)),
        4 + args.len() as u32,
    );
    // SAFETY: all captures fit the freshly allocated closure.
    unsafe {
        perry_ffi::set_closure_capture_f64(callback, 0, resource.get());
        perry_ffi::set_closure_capture_f64(callback, 1, owner.get());
        perry_ffi::set_closure_capture_f64(callback, 2, (1 + args.len()) as f64);
        perry_ffi::set_closure_capture_f64(callback, 3, event.get());
        for (i, arg) in args.iter().enumerate() {
            perry_ffi::set_closure_capture_f64(callback, 4 + i as u32, arg.get());
        }
        js_queue_next_tick(callback as i64);
    }
}

fn schedule_emit(
    info: &'static perry_ffi::JsFunctionInfo,
    resource: f64,
    owner: f64,
    event: &str,
    payload: f64,
    terminal: bool,
) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let resource = scope.root_nanbox(resource);
    let payload = scope.root_nanbox(payload);
    let event = scope.root_nanbox(string(event));
    let callback = scope.root_addr(perry_ffi::alloc_closure(info, 5) as i64);
    unsafe {
        let callback_ptr = callback.get() as *mut RawClosureHeader;
        perry_ffi::set_closure_capture_f64(callback_ptr, 0, owner.get());
        perry_ffi::set_closure_capture_f64(callback_ptr, 1, event.get());
        perry_ffi::set_closure_capture_f64(callback_ptr, 2, payload.get());
        perry_ffi::set_closure_capture_f64(callback_ptr, 3, resource.get());
        perry_ffi::set_closure_capture_f64(callback_ptr, 4, if terminal { 1.0 } else { 0.0 });
        js_queue_next_tick(callback.get());
    }
}

unsafe extern "C" fn call_tick(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 0));
        let callback = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 1));
        let array = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 2));
        let array_ptr =
            JsValue::from_bits(array.get().to_bits()).as_pointer::<perry_ffi::ArrayHeader>();
        let len = perry_ffi::js_array_length(array_ptr);
        let args: Vec<_> = (0..len)
            .map(|index| {
                scope.root_nanbox(f64::from_bits(
                    perry_ffi::js_array_get(array_ptr, index).bits(),
                ))
            })
            .collect();
        let args: Vec<_> = args.iter().map(|arg| arg.get()).collect();
        let resource = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 3));
        call_in(resource.get(), callback.get(), JsThis::UNDEFINED, &args);
        let _ = owner;
        undefined()
    }
}

pub(crate) fn queue_call(owner: f64, callback: f64, args: &[f64]) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let callback = scope.root_nanbox(callback);
    let args = argument_array(&scope, args);
    let resource = scope.root_nanbox(super::payload_provider::resource(owner.get()));
    let job = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(call_tick, 0; with_flags(perry_ffi::FN_BUILTIN)),
        4,
    ) as i64);
    unsafe {
        let job_ptr = job.get() as *mut RawClosureHeader;
        perry_ffi::set_closure_capture_f64(job_ptr, 0, owner.get());
        perry_ffi::set_closure_capture_f64(job_ptr, 1, callback.get());
        perry_ffi::set_closure_capture_f64(job_ptr, 2, boxed_addr(args.get()));
        perry_ffi::set_closure_capture_f64(job_ptr, 3, resource.get());
        js_queue_next_tick(job.get());
    }
}

/// Raise an `'error'` event that has no listener as an uncaught exception.
pub(crate) fn uncaught(error: f64) {
    // SAFETY: The runtime boundary roots the live value before any allocation.
    unsafe { js_perry_event_uncaught(error) };
}

pub(crate) fn call(callback: f64, this: JsThis, args: &[f64]) -> f64 {
    call_in(undefined(), callback, this, args)
}
pub(crate) fn call_in(resource: f64, callback: f64, this: JsThis, args: &[f64]) -> f64 {
    // The runtime boundary roots every input before any allocation or hook.
    unsafe {
        js_perry_event_call_in_resource(
            resource,
            callback,
            this.as_f64(),
            args.as_ptr(),
            args.len(),
        )
    }
}
