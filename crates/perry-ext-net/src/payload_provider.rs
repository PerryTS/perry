//! Async provider objects are ordinary JS edges, never SocketFields members.

use super::payload_transport as p;
use perry_ffi::{JsValue, TransientRootScope};

unsafe extern "C" {
    fn js_async_hooks_owned_provider_new(name: *const u8, len: usize, trigger: u64) -> f64;
    fn js_async_hooks_owned_provider_emit_init(resource: f64);
    fn js_async_resource_runtime_async_id(owner: i64) -> u64;
    fn js_async_hooks_owned_provider_destroy(resource: f64);
}

pub(crate) const TCP: &str = "tcpResource";
pub(crate) const CONNECT: &str = "connectResource";
pub(crate) const SHUTDOWN: &str = "shutdownResource";
pub(crate) const WRITE: &str = "writeResource";
pub(crate) const SERVER: &str = "serverResource";

pub(crate) fn new(name: &'static [u8], trigger: u64) -> f64 {
    unsafe { js_async_hooks_owned_provider_new(name.as_ptr(), name.len(), trigger) }
}
pub(crate) fn notify(resource: f64) {
    unsafe {
        js_async_hooks_owned_provider_emit_init(resource);
    }
}
/// The provider's runtime token (not its public serial): a trigger passed to
/// `new` must name the trigger's state so a native hand-off inherits its
/// AsyncLocalStorage context. Use it only while `resource` is reachable.
pub(crate) fn id(resource: f64) -> u64 {
    if !JsValue::from_bits(resource.to_bits()).is_pointer() {
        return 0;
    }
    unsafe { js_async_resource_runtime_async_id(p::raw_owner(resource)) }
}
pub(crate) fn retire(resource: f64) {
    unsafe {
        js_async_hooks_owned_provider_destroy(resource);
    }
}

/// The state edge is installed before init hooks can call JS. The native ids
/// are installed by the caller before notify, with no native borrow across it.
pub(crate) fn publish(state: f64, key: &str, name: &'static [u8], trigger: u64) -> f64 {
    let scope = TransientRootScope::enter();
    let state = scope.root_nanbox(state);
    let resource = scope.root_nanbox(new(name, trigger));
    p::record_set(state.get(), key, resource.get());
    resource.get()
}
pub(crate) fn resource(owner: f64) -> f64 {
    if let Ok(link) = p::server_link(owner) {
        p::record_get(unsafe { p::server_state(link, false) }, SERVER)
    } else if let Ok(link) = p::socket_link(owner) {
        p::record_get(unsafe { p::socket_state(link, false) }, TCP)
    } else {
        p::undefined()
    }
}

/// Call after a write with a callback, or one that makes the program wait for
/// `'drain'`. When the transport did not take it whole, its completion runs in
/// the context it was written in, and so does what is written behind it (Node
/// submits that from the first one's completion). Before the connection it
/// waits for, that is the context of the socket.
pub(crate) fn wrote_in_part(owner: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = super::payload_socket::link(owner.get());
    // SAFETY: the projection ends before an allocation or JS.
    let connecting = unsafe {
        let Ok(payload) = p::socket_ptr(link) else {
            return;
        };
        let fields = &mut (*payload).ext;
        if std::mem::replace(&mut fields.write_resource, true) {
            return;
        }
        fields.connecting
    };
    let state = scope.root_nanbox(super::payload_socket::state(owner.get()));
    if connecting {
        let tcp = p::record_get(state.get(), TCP);
        return p::record_set(state.get(), WRITE, tcp);
    }
    let trigger = id(p::record_get(state.get(), TCP));
    let resource = scope.root_nanbox(publish(state.get(), WRITE, b"WRITEWRAP", trigger));
    notify(resource.get());
}

/// The resource the completions of pending writes run in.
pub(crate) fn write_resource(owner: f64) -> f64 {
    let state = super::payload_socket::state(owner);
    let write = p::record_get(state, WRITE);
    match JsValue::from_bits(write.to_bits()).is_pointer() {
        true => write,
        false => p::record_get(state, TCP),
    }
}

/// Nothing waits for a write any more: answers the resource to retire once its
/// last completion ran.
pub(crate) fn settle_writes(owner: f64) -> f64 {
    let link = super::payload_socket::link(owner);
    // SAFETY: a callback-free native access.
    let held = unsafe {
        p::socket_ptr(link).is_ok_and(|payload| {
            let fields = &mut (*payload).ext;
            fields.write_resource && fields.queued == 0
        })
    };
    if !held || super::payload_socket::owes_callback(owner) {
        return p::undefined();
    }
    // SAFETY: as above.
    unsafe {
        if let Ok(payload) = p::socket_ptr(link) {
            (*payload).ext.write_resource = false;
        }
    }
    let scope = TransientRootScope::enter();
    let state = scope.root_nanbox(super::payload_socket::state(owner));
    let write = scope.root_nanbox(p::record_get(state.get(), WRITE));
    p::record_set(state.get(), WRITE, p::undefined());
    match write.get().to_bits() == p::record_get(state.get(), TCP).to_bits() {
        true => p::undefined(),
        false => write.get(),
    }
}

pub(crate) fn capture_socket(state: f64, record: f64) {
    let scope = TransientRootScope::enter();
    let state = scope.root_nanbox(state);
    let record = scope.root_nanbox(record);
    for key in [TCP, CONNECT, SHUTDOWN, WRITE] {
        let resource = scope.root_nanbox(p::record_get(state.get(), key));
        p::record_set(record.get(), key, resource.get());
        p::record_set(state.get(), key, p::undefined());
    }
}
pub(crate) fn retire_socket(record: f64) {
    let scope = TransientRootScope::enter();
    let record = scope.root_nanbox(record);
    for key in [CONNECT, SHUTDOWN, TCP, WRITE] {
        let resource = scope.root_nanbox(p::record_get(record.get(), key));
        retire(resource.get());
        p::record_set(record.get(), key, p::undefined());
    }
}
