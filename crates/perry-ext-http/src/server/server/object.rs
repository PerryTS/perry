//! node:http.Server's ordinary receiver. Its transport belongs to net.Server.
//! HTTP's native state belongs to a private child of the same receiver.
use super::{constructor, object_handle, HttpServer};
use perry_ext_net::native_transport as net;
use perry_ffi::{
    native_payload as payload, native_stream, JsThis, JsValue, RawClosureHeader, TransientRootScope,
};

static VTABLE: native_stream::PayloadVTable = native_stream::payload_vtable::<HttpServer>(None);
static FAMILY: payload::PayloadFamily = payload::PayloadFamily::new::<HttpServer>(
    perry_ffi::native_class_ids::HTTP_SERVER_STATE,
    "HttpServerState",
    false,
    &VTABLE,
);

unsafe extern "C" {
    fn js_node_http_server_state_create(owner: f64) -> f64;
    fn js_node_http_server_state_get(owner: f64) -> f64;
    fn js_node_http_server_birth() -> f64;
    fn js_node_http_is_server_instance(receiver: f64) -> f64;
    fn js_is_truthy(v: f64) -> i32;
    fn js_throw_type_error_immutable_write(kind: u32, key: *const u8, len: usize) -> !;

}

fn undefined() -> f64 {
    f64::from_bits(JsValue::UNDEFINED.bits())
}

pub(crate) fn value(addr: i64) -> f64 {
    f64::from_bits(JsValue::from_object_ptr(addr as *mut u8).bits())
}

pub(super) fn child(owner: f64) -> f64 {
    unsafe { js_node_http_server_state_get(owner) }
}

pub(crate) fn state(addr: i64) -> Option<*mut HttpServer> {
    if (addr as usize) < perry_ffi::RECEIVER_HANDLE_FLOOR {
        return None;
    }
    let child = unsafe { js_node_http_server_state_get(value(addr)) };
    unsafe { payload::get_attached::<HttpServer>(child, &VTABLE).map(|p| p as *mut HttpServer) }
}

pub(crate) fn message_class(owner: &perry_ffi::TransientRootedNanbox, response: bool) -> f64 {
    unsafe {
        let key = if response {
            constructor::js_http_server_response_key()
        } else {
            constructor::js_http_server_incoming_key()
        };
        constructor::js_reflect_get(owner.get(), key, owner.get())
    }
}

pub(in crate::server) fn new_server(first: f64, second: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let first = scope.root_nanbox(first);
    let second = scope.root_nanbox(second);
    let owner = scope.root_nanbox(unsafe { js_node_http_server_birth() });
    init(owner.get(), first.get(), second.get());
    owner.get()
}

pub(in crate::server) fn call_server(receiver: f64, first: f64, second: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(receiver);
    let first = scope.root_nanbox(first);
    let second = scope.root_nanbox(second);
    if !JsValue::from_bits(unsafe { js_node_http_is_server_instance(owner.get()) }.to_bits())
        .to_bool()
    {
        return new_server(first.get(), second.get());
    }
    init(owner.get(), first.get(), second.get());
    undefined()
}

fn closure(info: &'static perry_ffi::JsFunctionInfo) -> f64 {
    value(perry_ffi::alloc_closure(info, 0) as i64)
}

fn init(owner: f64, first: f64, second: f64) {
    super::ensure_gc_scanner_registered();
    constructor::with_options(
        owner,
        first,
        second,
        |owner, mut state, listener, options| {
            let scope = TransientRootScope::enter();
            let child =
                scope.root_nanbox(unsafe { js_node_http_server_state_create(owner.value()) });
            if let Some(existing) =
                unsafe { payload::get_attached::<HttpServer>(child.get(), &VTABLE) }
            {
                // Outstanding work retains its native queue metadata and traced child slots.
                std::mem::swap(&mut existing.pending, &mut state.pending);
                std::mem::swap(&mut existing.in_flight, &mut state.in_flight);
                std::mem::swap(
                    &mut existing.pending_client_errors,
                    &mut state.pending_client_errors,
                );
                std::mem::swap(
                    &mut existing.free_exchange_slots,
                    &mut state.free_exchange_slots,
                );
                state.next_exchange_slot = existing.next_exchange_slot;
                *existing = state;
            } else if !unsafe {
                payload::attach(
                    child.get(),
                    &FAMILY,
                    state,
                    std::mem::size_of::<HttpServer>(),
                )
            } {
                unsafe { js_throw_type_error_immutable_write(1, b"_handle".as_ptr(), 7) };
            }
            if !net::init_http_server(owner.value()) {
                unsafe { js_throw_type_error_immutable_write(1, b"_handle".as_ptr(), 7) };
            }
            if unsafe { js_is_truthy(listener.get()) } != 0 {
                owner.on("request", listener.get());
            }
            owner.set("httpAllowHalfOpen", f64::from_bits(JsValue::FALSE.bits()));
            owner.on(
                "connection",
                closure(perry_ffi::js_function_info!(connection, 1)),
            );
            owner.on(
                "listening",
                closure(perry_ffi::js_function_info!(listening, 0)),
            );
            owner.set("timeout", 0.0);
            owner.set("maxHeadersCount", f64::from_bits(JsValue::NULL.bits()));
            owner.set("maxRequestsPerSocket", 0.0);
            owner.symbol(
                constructor::js_http_server_unique_key,
                options.unique_headers(),
            );
        },
    );
}

unsafe extern "C" fn connection(_: *const RawClosureHeader, this: JsThis, socket: f64) -> f64 {
    crate::server::turnloop_serve::start_http_connection(socket, this.as_f64());
    undefined()
}

unsafe extern "C" fn listening(_: *const RawClosureHeader, this: JsThis) -> f64 {
    perry_ext_ws::attached_server_listening(object_handle(this.as_f64()));
    undefined()
}

unsafe extern "C" fn close(_: *const RawClosureHeader, this: JsThis, cb: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(this.as_f64());
    let cb = scope.root_nanbox(cb);
    super::signal_connections_close(object_handle(owner.get()), true);
    net::close_server_with_callback(owner.get(), cb.get())
}

unsafe extern "C" fn close_all(_: *const RawClosureHeader, this: JsThis) -> f64 {
    super::signal_connections_close(object_handle(this.as_f64()), false);
    undefined()
}

unsafe extern "C" fn close_idle(_: *const RawClosureHeader, this: JsThis) -> f64 {
    super::signal_connections_close(object_handle(this.as_f64()), true);
    undefined()
}

unsafe extern "C" fn set_timeout(
    _: *const RawClosureHeader,
    this: JsThis,
    msecs: f64,
    cb: f64,
) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(this.as_f64());
    let cb = scope.root_nanbox(cb);
    unsafe { perry_ffi::runtime_set(owner.get(), b"timeout", msecs) };
    if unsafe { js_is_truthy(cb.get()) } != 0 {
        let event = perry_ffi::alloc_string("timeout");
        let event = f64::from_bits(JsValue::from_string_ptr(event.as_raw()).bits());
        unsafe { perry_ffi::runtime_call(owner.get(), b"on", &[event, cb.get()]) };
    }
    owner.get()
}

pub(in crate::server) unsafe fn install_prototype(proto: f64) {
    let scope = TransientRootScope::enter();
    let proto = scope.root_nanbox(proto);
    macro_rules! method {
        ($name:literal, $body:ident, $n:tt, $length:literal) => {
            unsafe { payload::prototype_method(object_handle(proto.get()) as *mut _, $name,
                perry_ffi::js_function_info!($body, $n; with_flags(perry_ffi::FN_BUILTIN)), $length) }
        };
    }
    method!("close", close, 1, 0);
    method!("closeAllConnections", close_all, 0, 0);
    method!("closeIdleConnections", close_idle, 0, 0);
    method!("setTimeout", set_timeout, 2, 2);
}
