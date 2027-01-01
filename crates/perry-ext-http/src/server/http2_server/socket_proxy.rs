//! Node's `session.socket`: a proxy of the session that reads and writes the
//! socket of its connection, and refuses what would break the protocol.

use perry_ffi::{JsThis, RawClosureHeader, TransientRootScope, get_handle, get_handle_mut};

use super::object::{self, handle_of};
use super::*;

unsafe extern "C" {
    fn js_proxy_new(target: f64, handler: f64) -> f64;
    fn js_reflect_get(target: f64, key: f64, receiver: f64) -> f64;
    fn js_reflect_set(target: f64, key: f64, value: f64, receiver: f64) -> f64;
    fn js_object_get_prototype_of(value: f64) -> f64;
    fn js_node_http2_socket_prototype(tls: bool) -> f64;
}

const UNDEFINED: f64 = f64::from_bits(TAG_UNDEFINED);

/// Where the handler of a client's proxy has what the program wrote: the
/// transport of a client is no socket object.
const WRITTEN: &[u8] = b"written";

/// `session.socket`, `undefined` once the session closed.
pub(super) fn of_session(handle: i64) -> f64 {
    match get_handle::<Http2SessionHandle>(handle) {
        None => return UNDEFINED,
        Some(session) if session.close_emitted => return UNDEFINED,
        Some(session) if session.socket_proxy.to_bits() != TAG_UNDEFINED => {
            return session.socket_proxy;
        }
        Some(_) => {}
    }
    let scope = TransientRootScope::enter();
    let session = scope.root_nanbox(object::value(handle));
    let trap = |info| {
        let trap = perry_ffi::alloc_closure(info, 0) as i64;
        scope.root_nanbox(handle_to_pointer_f64(trap))
    };
    let get = trap(perry_ffi::js_function_info!(read, 3));
    let set = trap(perry_ffi::js_function_info!(write, 4));
    let prototype = trap(perry_ffi::js_function_info!(prototype, 1));
    let written = scope.root_nanbox(f64::from_bits(
        perry_ffi::alloc_null_proto_object(&[]).bits(),
    ));
    let value = |root: &perry_ffi::TransientRootedNanbox| JsValue::from_bits(root.get().to_bits());
    let handler = perry_ffi::alloc_null_proto_object(&[
        ("get", value(&get)),
        ("set", value(&set)),
        ("getPrototypeOf", value(&prototype)),
        ("written", value(&written)),
    ]);
    // SAFETY: two live objects.
    let proxy = unsafe { js_proxy_new(session.get(), f64::from_bits(handler.bits())) };
    if let Some(session) = get_handle_mut::<Http2SessionHandle>(handle) {
        session.socket_proxy = proxy;
    }
    proxy
}

/// The socket of a server session, `None` for a client.
fn socket_of(session: i64) -> Option<f64> {
    let socket = super::socket_of_session(session);
    (socket.to_bits() != TAG_UNDEFINED).then_some(socket)
}

fn is_server(session: i64) -> bool {
    get_handle::<Http2SessionHandle>(session).is_some_and(|session| session.session_type == 0)
}

fn unbound() -> f64 {
    perry_ffi::throw_with_code(
        "The socket has been disconnected from the Http2Session",
        "ERR_HTTP2_SOCKET_UNBOUND",
        perry_ffi::ErrorKind::Error,
    )
}

/// The members that are those of the session, and those that are refused.
fn is_of_session(name: &str) -> bool {
    match name {
        "setTimeout" | "ref" | "unref" | "destroy" => true,
        "emit" | "end" | "pause" | "read" | "resume" | "write" | "setEncoding" | "setKeepAlive"
        | "setNoDelay" => perry_ffi::throw_with_code(
            "HTTP/2 sockets should not be directly manipulated (e.g. read and written)",
            "ERR_HTTP2_NO_SOCKET_MANIPULATION",
            perry_ffi::ErrorKind::Error,
        ),
        _ => false,
    }
}

/// A function of `owner` as the program gets it, which does not know the proxy.
fn bound(value: f64, owner: f64) -> f64 {
    // SAFETY: the kind of a live value, then a call of `Function.prototype.bind`.
    unsafe {
        match crate::server::types::js_value_is_closure(value.to_bits() as i64) {
            0 => value,
            _ => perry_ffi::runtime_call(value, b"bind", &[owner]),
        }
    }
}

unsafe extern "C" fn read(
    _: *const RawClosureHeader,
    handler: JsThis,
    session: f64,
    key: f64,
    _: f64,
) -> f64 {
    let scope = TransientRootScope::enter();
    let [session, key, handler] =
        [session, key, handler.as_f64()].map(|value| scope.root_nanbox(value));
    let name = jsvalue_to_owned_string(key.get());
    let handle = handle_of(session.get());
    let owner = match name.as_deref().is_some_and(is_of_session) {
        true => session.get(),
        false => match socket_of(handle) {
            Some(socket) => socket,
            None if is_server(handle) => return unbound(),
            None => return client_member(handle, handler.get(), key.get(), name.as_deref()),
        },
    };
    let owner = scope.root_nanbox(owner);
    // SAFETY: live values.
    let value = unsafe { js_reflect_get(owner.get(), key.get(), owner.get()) };
    bound(value, owner.get())
}

/// A member of the connection of a client, as it is now.
fn client_member(handle: i64, handler: f64, key: f64, name: Option<&str>) -> f64 {
    let scope = TransientRootScope::enter();
    let key = scope.root_nanbox(key);
    let tls = get_handle::<Http2SessionHandle>(handle).is_some_and(|session| session.encrypted);
    // SAFETY: live values.
    let get = |object: f64| unsafe { js_reflect_get(object, key.get(), object) };
    // SAFETY: the handler is the object that `of_session` made.
    let value = get(unsafe { perry_ffi::runtime_get(handler, WRITTEN) });
    if value.to_bits() != TAG_UNDEFINED {
        return value;
    }
    match name {
        None => UNDEFINED,
        // SAFETY: gives a live prototype.
        Some("constructor") => get(unsafe { js_node_http2_socket_prototype(tls) }),
        Some(_) => get(dispatch::client_connection(handle)),
    }
}

unsafe extern "C" fn write(
    _: *const RawClosureHeader,
    handler: JsThis,
    session: f64,
    key: f64,
    value: f64,
    _: f64,
) -> f64 {
    let scope = TransientRootScope::enter();
    let [session, key, value] = [session, key, value].map(|value| scope.root_nanbox(value));
    let handle = handle_of(session.get());
    let name = jsvalue_to_owned_string(key.get());
    let owner = match name.as_deref().is_some_and(is_of_session) {
        true => session.get(),
        false => match socket_of(handle) {
            Some(socket) => socket,
            None if is_server(handle) => return unbound(),
            // SAFETY: as in `client_member`.
            None => unsafe { perry_ffi::runtime_get(handler.as_f64(), WRITTEN) },
        },
    };
    // SAFETY: live values.
    unsafe { js_reflect_set(owner, key.get(), value.get(), owner) };
    bool_value(true)
}

unsafe extern "C" fn prototype(_: *const RawClosureHeader, _: JsThis, session: f64) -> f64 {
    let handle = handle_of(session);
    let tls = get_handle::<Http2SessionHandle>(handle).is_some_and(|session| session.encrypted);
    // SAFETY: a live object, or the prototype of a constructor.
    unsafe {
        match socket_of(handle) {
            Some(socket) => js_object_get_prototype_of(socket),
            None if is_server(handle) => unbound(),
            None => js_node_http2_socket_prototype(tls),
        }
    }
}
