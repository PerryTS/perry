//! The objects that the program has for a server, a session and a stream. The
//! native state stays in their records; the object names its record through a
//! private slot, and its listeners are in its own `_events`, as in Node.

use perry_ffi::{JsThis, TransientRootScope, get_handle, get_handle_mut};

use super::*;

/// The number of a constructor in perry-runtime's `node_http2.rs`.
#[derive(Clone, Copy)]
#[repr(u32)]
pub(crate) enum Kind {
    Server,
    SecureServer,
    ServerSession,
    ClientSession,
    ServerStream,
    ClientStream,
}

unsafe extern "C" {
    fn js_node_http2_object_create(kind: u32, handle: f64) -> f64;
    fn js_node_http2_object_handle(value: f64) -> f64;
    fn js_node_stream_listeners(
        emitter: f64,
        event: *const u8,
        len: usize,
        out: *mut f64,
        room: usize,
    ) -> usize;
    fn js_node_stream_method_on(emitter: i64, event: f64, listener: f64) -> f64;
    fn js_node_stream_method_once(emitter: i64, event: f64, listener: f64) -> f64;
}

/// Where the record of `handle` keeps its object.
fn slot(handle: i64) -> Option<(Kind, &'static mut f64)> {
    if let Some(stream) = get_handle_mut::<Http2StreamHandle>(handle) {
        let client = stream.state.is_some_and(|state| state.client);
        let kind = match client {
            true => Kind::ClientStream,
            false => Kind::ServerStream,
        };
        return Some((kind, &mut stream.object));
    }
    if let Some(session) = get_handle_mut::<Http2SessionHandle>(handle) {
        let kind = match session.session_type {
            0 => Kind::ServerSession,
            _ => Kind::ClientSession,
        };
        return Some((kind, &mut session.object));
    }
    let server = get_handle_mut::<Http2SecureServer>(handle)?;
    let kind = match server.plaintext {
        true => Kind::Server,
        false => Kind::SecureServer,
    };
    Some((kind, &mut server.base.object))
}

fn is_undefined(value: f64) -> bool {
    value.to_bits() == TAG_UNDEFINED
}

/// What the program has for `handle`. The object of an HTTP/2 record is made
/// the first time it is asked for, which allocates.
pub(crate) fn value(handle: i64) -> f64 {
    match slot(handle) {
        None => handle_to_pointer_f64(handle),
        Some((_, object)) if !is_undefined(*object) => *object,
        Some((kind, _)) => {
            // SAFETY: a boxed handle, which the new object keeps.
            let made =
                unsafe { js_node_http2_object_create(kind as u32, handle_to_pointer_f64(handle)) };
            if let Some((_, object)) = slot(handle) {
                *object = made;
            }
            made
        }
    }
}

/// The record that `value`, an object or a boxed handle, names, or zero.
pub(crate) fn handle_of(value: f64) -> i64 {
    // SAFETY: reads a private slot of a live value.
    let handle = unsafe { js_node_http2_object_handle(value) };
    let named = if is_undefined(handle) { value } else { handle };
    match JsValue::from_bits(named.to_bits()).is_handle() {
        true => (named.to_bits() & PTR_MASK) as i64,
        false => 0,
    }
}

/// The listeners of `event` at this moment, as `rawListeners()` has them: a
/// `once` one removes itself when it runs. An object that does not exist yet
/// has none.
pub(crate) fn listeners_of(object: f64, event: &str) -> Vec<i64> {
    if is_undefined(object) {
        return Vec::new();
    }
    let mut out = [0.0; 4];
    // SAFETY: a live object, and `read` may fill all of `out`.
    let read = |out: &mut [f64]| unsafe {
        js_node_stream_listeners(
            object,
            event.as_ptr(),
            event.len(),
            out.as_mut_ptr(),
            out.len(),
        )
    };
    let count = read(&mut out);
    let address = |listener: &f64| (listener.to_bits() & PTR_MASK) as i64;
    if count <= out.len() {
        let listeners = out[..count].iter().map(address);
        return listeners.filter(|listener| !is_own(*listener)).collect();
    }
    let mut all = vec![0.0; count];
    let count = read(&mut all).min(count);
    let listeners = all[..count].iter().map(address);
    listeners.filter(|listener| !is_own(*listener)).collect()
}

/// [`listeners_of`] for the object of `handle`.
pub(crate) fn listeners(handle: i64, event: &str) -> Vec<i64> {
    slot(handle).map_or_else(Vec::new, |(_, object)| listeners_of(*object, event))
}

/// Whether `object`, or `undefined` for one that does not exist yet, has a
/// listener of `event`.
pub(crate) fn has_listener(object: f64, event: &str) -> bool {
    if event == "connection" {
        // The runtime's own one does not count.
        return !listeners_of(object, event).is_empty();
    }
    let (name, none) = (event.as_ptr(), std::ptr::null_mut());
    // SAFETY: a live object, and nothing is written for no room.
    !is_undefined(object)
        && unsafe { js_node_stream_listeners(object, name, event.len(), none, 0) != 0 }
}

/// [`has_listener`] for the object of `handle`.
pub(crate) fn listens(handle: i64, event: &str) -> bool {
    slot(handle).is_some_and(|(_, object)| has_listener(*object, event))
}

/// `on` or `once` of an object, by the runtime's own emitter.
pub(crate) fn listen(object: f64, event: &str, listener: i64, once: bool) {
    let scope = TransientRootScope::enter();
    let object = scope.root_nanbox(object);
    let listener = scope.root_nanbox(handle_to_pointer_f64(listener));
    let event = string_value(event);
    let emitter = (object.get().to_bits() & PTR_MASK) as i64;
    // SAFETY: every value is live, and nothing allocated since it was read.
    unsafe {
        match once {
            true => js_node_stream_method_once(emitter, event, listener.get()),
            false => js_node_stream_method_on(emitter, event, listener.get()),
        }
    };
}

/// Call `method` of the object of `handle` as the program does.
pub(crate) fn call(handle: i64, method: &'static [u8], args: &[f64]) -> f64 {
    let scope = TransientRootScope::enter();
    let args: Vec<_> = args.iter().map(|arg| scope.root_nanbox(*arg)).collect();
    let object = value(handle);
    let args: Vec<f64> = args.iter().map(|arg| arg.get()).collect();
    // SAFETY: the object and the arguments are live.
    unsafe { perry_ffi::runtime_call(object, method, &args) }
}

/// Node's `connectionListener`: a socket that the program gives to a server.
/// The server's own ones have a session before their `'connection'`, and
/// [`listeners_of`] leaves this listener out for them.
unsafe extern "C" fn connection(_: *const RawClosureHeader, this: JsThis, socket: f64) -> f64 {
    let server = handle_of(this.as_f64());
    if let Some(handed) = crate::server::turnloop_h2::hand_over(server, socket) {
        handed.serve();
    }
    f64::from_bits(TAG_UNDEFINED)
}

pub(crate) static CONNECTION: perry_ffi::JsFunctionInfo =
    perry_ffi::JsFunctionInfo::of(connection as perry_ffi::JsBody1)
        .with_flags(perry_ffi::FN_BUILTIN);

fn is_own(listener: i64) -> bool {
    let closure = listener as *const RawClosureHeader;
    // SAFETY: a stored listener is a live callable, whose header has `info`.
    !closure.is_null() && unsafe { std::ptr::eq((*closure).info, &CONNECTION) }
}

pub(crate) fn is_ours(handle: i64) -> bool {
    get_handle::<Http2StreamHandle>(handle).is_some()
        || get_handle::<Http2SessionHandle>(handle).is_some()
        || get_handle::<Http2SecureServer>(handle).is_some()
}
