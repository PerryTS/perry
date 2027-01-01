//! node:http.Server's ordinary receiver. Its transport belongs to net.Server.
//! HTTP's native state belongs to a private child of the same receiver.
use super::{HttpServer, constructor, object_handle};
use perry_ext_net::native_transport as net;
use perry_ffi::{
    JsThis, JsValue, RawClosureHeader, TransientRootScope, native_payload as payload, native_stream,
};

/// Its drop updates the shared activity count.
impl perry_ffi::native_stream::Payload for HttpServer {
    const RELEASE: perry_ffi::native_stream::ReleaseKind =
        perry_ffi::native_stream::ReleaseKind::Foreign;
}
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
    fn js_node_http_server_birth(secure: bool) -> f64;
    fn js_http_server_message_class(server: f64, response: bool) -> f64;
    fn js_http_is_default_message_class(class: f64, response: bool) -> bool;
    fn js_node_http_is_server_instance(receiver: f64, secure: bool) -> f64;
    fn js_is_truthy(v: f64) -> i32;
    fn js_https_server_install_async_dispose(proto: f64);
    fn js_server_install_async_dispose(proto: f64, http: bool);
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

const FINISH_LISTENER: &str = "responseFinish";

/// Keep the listener on the traced server child, never on a response it can retain.
pub(in crate::server) fn response_finish_listener(owner: f64) -> f64 {
    net::record_get(child(owner), FINISH_LISTENER)
}

fn install_finish_listener(child: &perry_ffi::TransientRootedNanbox) {
    let listener = super::super::response_payload::shared_res_on_finish_listener();
    define(child, FINISH_LISTENER, listener);
}

/// Define an own field: an inherited setter must not see the private child.
fn define(child: &perry_ffi::TransientRootedNanbox, name: &str, value: f64) {
    unsafe extern "C" {
        fn js_object_literal_define(object: f64, key: f64, value: f64) -> f64;
    }
    let scope = TransientRootScope::enter();
    let value = scope.root_nanbox(value);
    let key = scope.root_nanbox(constructor::key(name));
    unsafe { js_object_literal_define(child.get(), key.get(), value.get()) };
}

const TLS_CALLBACKS: [&str; 2] = ["sniCallback", "alpnCallback"];

/// The `SNICallback` and the `ALPNCallback` of an HTTPS server that asks
/// one of them, not rooted.
pub(in crate::server) fn tls_callbacks(owner: f64) -> [f64; 2] {
    let scope = TransientRootScope::enter();
    let child = scope.root_nanbox(child(owner));
    TLS_CALLBACKS
        .map(|name| scope.root_nanbox(net::record_get(child.get(), name)))
        .map(|it| it.get())
}

pub(crate) fn state(addr: i64) -> Option<*mut HttpServer> {
    state_and_child(addr).map(|(server, _)| server)
}

/// Both results belong to the same callback-free window. Reproject after
/// allocation or JS: the child can move and a constructor can replace state.
pub(super) fn state_and_child(addr: i64) -> Option<(*mut HttpServer, f64)> {
    if (addr as usize) < perry_ffi::RECEIVER_HANDLE_FLOOR {
        return None;
    }
    let child = child(value(addr));
    unsafe {
        payload::get_attached::<HttpServer>(child, &VTABLE).map(|p| (p as *mut HttpServer, child))
    }
}

/// The program's message class of `owner`, `None` for the realm's own: its
/// construct is the message's native birth.
pub(crate) fn message_class(
    owner: &perry_ffi::TransientRootedNanbox,
    response: bool,
) -> Option<f64> {
    let class = unsafe { js_http_server_message_class(owner.get(), response) };
    (!unsafe { js_http_is_default_message_class(class, response) }).then_some(class)
}

pub(in crate::server) fn new_server(first: f64, second: f64, secure: bool) -> f64 {
    let scope = TransientRootScope::enter();
    let first = scope.root_nanbox(first);
    let second = scope.root_nanbox(second);
    let owner = scope.root_nanbox(unsafe { js_node_http_server_birth(secure) });
    init(owner.get(), first.get(), second.get(), secure);
    owner.get()
}

pub(in crate::server) fn call_server(receiver: f64, first: f64, second: f64, secure: bool) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(receiver);
    let first = scope.root_nanbox(first);
    let second = scope.root_nanbox(second);
    if !JsValue::from_bits(
        unsafe { js_node_http_is_server_instance(owner.get(), secure) }.to_bits(),
    )
    .to_bool()
    {
        return new_server(first.get(), second.get(), secure);
    }
    init(owner.get(), first.get(), second.get(), secure);
    undefined()
}

fn closure(info: &'static perry_ffi::JsFunctionInfo) -> f64 {
    value(perry_ffi::alloc_closure(info, 0) as i64)
}

fn init(owner: f64, first: f64, second: f64, secure: bool) {
    super::ensure_gc_scanner_registered();
    constructor::with_options(
        owner,
        first,
        second,
        |owner, mut state, listener, options| {
            let scope = TransientRootScope::enter();
            // Node's http.Server does not read it.
            let list = secure.then(|| perry_ext_net::block_list::option(options.value()));
            let list = list.flatten().map(|list| scope.root_nanbox(list));
            let callbacks = secure.then(|| {
                let (tls, callbacks) =
                    crate::server::https_server::configure(options.value(), |name, value| {
                        owner.set(name, value)
                    });
                let asks = tls.config.asks();
                state.tls = Some(Box::new(tls));
                asks.then(|| callbacks.map(|it| scope.root_nanbox(it)))
            });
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
            if JsValue::from_bits(net::record_get(child.get(), FINISH_LISTENER).to_bits())
                .is_undefined()
            {
                install_finish_listener(&child);
            }
            for (name, callback) in TLS_CALLBACKS
                .iter()
                .zip(callbacks.flatten().iter().flatten())
            {
                define(&child, name, callback.get());
            }
            if !net::init_http_server(owner.value()) {
                unsafe { js_throw_type_error_immutable_write(1, b"_handle".as_ptr(), 7) };
            }
            perry_ext_net::block_list::install(owner.value(), list.map(|list| list.get()));
            if unsafe { js_is_truthy(listener.get()) } != 0 {
                owner.on("request", listener.get());
            }
            owner.set("httpAllowHalfOpen", f64::from_bits(JsValue::FALSE.bits()));
            if secure {
                use crate::server::https_server as https;
                owner.on(
                    "connection",
                    closure(perry_ffi::js_function_info!(https::handshake, 1)),
                );
                owner.on(
                    "tlsClientError",
                    closure(perry_ffi::js_function_info!(https::client_error, 2)),
                );
            }
            owner.on(
                if secure {
                    "secureConnection"
                } else {
                    "connection"
                },
                closure(perry_ffi::js_function_info!(connection, 1)),
            );
            owner.on(
                "listening",
                if secure {
                    closure(perry_ffi::js_function_info!(
                        crate::server::https_server::listening,
                        0
                    ))
                } else {
                    closure(perry_ffi::js_function_info!(listening, 0))
                },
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

pub(in crate::server) unsafe extern "C" fn listening(
    _: *const RawClosureHeader,
    this: JsThis,
) -> f64 {
    let scope = TransientRootScope::enter();
    let this = scope.root_nanbox(this.as_f64());
    super::limits::start_checking(this.get());
    perry_ext_ws::attached_server_listening(object_handle(this.get()));
    undefined()
}

pub(in crate::server) unsafe extern "C" fn close(
    _: *const RawClosureHeader,
    this: JsThis,
    cb: f64,
) -> f64 {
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

/// Install a prototype method as Node's `Class.prototype.name = function` does:
/// enumerable.
/// # Safety
/// `proto` is a live prototype object and `info` describes its method's body.
pub(crate) unsafe fn enumerable_method(
    proto: f64,
    name: &str,
    info: &'static perry_ffi::JsFunctionInfo,
    length: u32,
) {
    let scope = TransientRootScope::enter();
    let proto = scope.root_nanbox(proto);
    unsafe {
        payload::prototype_method(object_handle(proto.get()) as *mut _, name, info, length);
        let method =
            perry_ffi::object_field_by_name(JsValue::from_bits(proto.get().to_bits()), name);
        payload::PayloadPrototype::from_raw(object_handle(proto.get()) as *mut _).data(
            name,
            f64::from_bits(method.bits()),
            true,
            true,
            true,
        );
    }
}

pub(in crate::server) unsafe fn install_prototype(proto: f64, secure: bool) {
    let scope = TransientRootScope::enter();
    let proto = scope.root_nanbox(proto);
    // Each member is declared on `node:http.Server.prototype`
    // (prototype_objects.rs): an undeclared one reads absent to wpfacts.
    let method = |name, info, length| unsafe { enumerable_method(proto.get(), name, info, length) };
    let close_info = if secure {
        perry_ffi::fn_info!(#[realm("node:https.Server.prototype.close", effects = {
            calls(native("node:net.Server.prototype.close"), this = this, args = [arg(0)]);
            returns(this)
        })] reference export crate::server::https_server::close, 1; with_flags(perry_ffi::FN_BUILTIN))
    } else {
        perry_ffi::fn_info!(#[realm("node:http.Server.prototype.close", effects = {
            calls(native("node:net.Server.prototype.close"), this = this, args = [arg(0)]);
            returns(this)
        })] reference export crate::server::http_server::object::close, 1; with_flags(perry_ffi::FN_BUILTIN))
    };
    if !secure {
        method("close", close_info, 0);
    }
    method(
        "closeAllConnections",
        perry_ffi::fn_info!(#[realm("node:http.Server.prototype.closeAllConnections")] reference export crate::server::http_server::object::close_all, 0; with_flags(perry_ffi::FN_BUILTIN)),
        0,
    );
    method(
        "closeIdleConnections",
        perry_ffi::fn_info!(#[realm("node:http.Server.prototype.closeIdleConnections")] reference export crate::server::http_server::object::close_idle, 0; with_flags(perry_ffi::FN_BUILTIN)),
        0,
    );
    method(
        "setTimeout",
        perry_ffi::fn_info!(#[realm("node:http.Server.prototype.setTimeout")] reference export crate::server::http_server::object::set_timeout, 2; with_flags(perry_ffi::FN_BUILTIN)),
        2,
    );
    if secure {
        method("close", close_info, 0);
        unsafe { js_https_server_install_async_dispose(proto.get()) };
    } else {
        unsafe { js_server_install_async_dispose(proto.get(), true) };
    }
}

/// `server.emit(...args)` from the pump: whether a listener took the event. A
/// throwing listener did, and its throw is an uncaught exception.
pub(crate) fn emit(server: f64, args: &[f64]) -> bool {
    unsafe extern "C" {
        fn js_is_truthy(value: f64) -> i32;
    }
    let emitted = unsafe {
        crate::server::bun_server::call_catching(|| perry_ffi::runtime_call(server, b"emit", args))
    };
    if let Some(error) = emitted.thrown {
        perry_ext_net::native_transport::uncaught(error);
        return true;
    }
    unsafe { js_is_truthy(emitted.value) != 0 }
}

#[test]
fn recycled_pending_pairs_preserve_fifo_and_parked_words_across_reinitialization() {
    use super::{exchanges, with_base_server};
    perry_ffi::initialize_runtime_fixture();
    // SAFETY: The current agent's runtime fixture owns the native HTTP hooks.
    unsafe { crate::server::native_dispatch::js_ext_http_nm_install() };
    let roots = TransientRootScope::enter();
    let undefined = f64::from_bits(JsValue::UNDEFINED.bits());
    let owner = roots.root_nanbox(new_server(undefined, undefined, false));
    let handle = || object_handle(owner.get());
    let queue = |id: f64| {
        super::queue_server_pending(super::HttpPendingRequest {
            exchange_slot: None,
            server_handle: handle(),
            request: id,
            response: -id,
            route: None,
            h2_stream_handle: 0,
            h2_stream_headers: Vec::new(),
            hostless: false,
            expect: crate::server::http_server::Expect::Nothing,
        });
    };
    let pop = |id: f64| {
        let next = super::take_server_pending(handle()).expect("queued request");
        assert_eq!(next.server_handle, handle());
        assert_eq!((next.request, next.response), (id, -id));
    };
    let parked = exchanges::save(owner, 10.0, 20.0);
    queue(1.0);
    queue(2.0);
    pop(1.0);
    init(owner.get(), undefined, undefined, false);
    queue(3.0);
    assert_eq!(
        with_base_server(handle(), |s| s.next_exchange_slot),
        Some(3)
    );
    pop(2.0);
    pop(3.0);
    assert!(super::take_server_pending(handle()).is_none());
    assert_eq!(exchanges::take(owner.get(), parked), (10.0, 20.0));
    exchanges::finish(owner.get());
}
