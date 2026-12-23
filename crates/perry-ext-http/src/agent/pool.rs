//! `agent.sockets`, `agent.freeSockets` and `agent.requests`. Each is one
//! object for the life of the Agent, and the only record of the pool: what the
//! program adds to it or takes out counts, as in Node. The program can leave
//! any value there, so every access here is an ordinary JavaScript one.

use super::connect::call_method;
use super::*;
use perry_ext_net::native_transport as net;
use perry_ffi::{js_function_info, TransientRootScope, FN_BUILTIN};

unsafe extern "C" {
    fn js_object_alloc_null_proto_ordinary(field_count: u32) -> *mut ObjectHeader;
    fn js_object_delete_dynamic_value(object: f64, key: f64) -> i32;
    fn js_object_keys(object: *const ObjectHeader) -> *mut perry_ffi::ArrayHeader;
    fn js_dyn_index_get(value: f64, index: f64) -> f64;
    fn js_array_is_array(value: f64) -> f64;
    fn js_value_length_f64(value: f64) -> f64;
    fn js_value_length_property_f64(value: f64) -> f64;
    fn js_arraylike_push(receiver: f64, args: *const f64, count: i32) -> f64;
    fn js_arraylike_pop(receiver: f64) -> f64;
    fn js_arraylike_shift(receiver: f64) -> f64;
    fn js_arraylike_splice(receiver: f64, args: *const f64, count: i32) -> f64;
    fn js_arraylike_indexOf(receiver: f64, value: f64, from: f64, has_from: i32) -> f64;
}

#[derive(Clone, Copy)]
pub(crate) enum List {
    Sockets,
    Free,
    Requests,
}

/// The object itself: one array per `getName` key.
pub(crate) fn lists(handle: Handle, list: List) -> f64 {
    let known = agent_field(handle, None, |agent| agent.lists[list as usize]);
    known.unwrap_or_else(|| {
        let object = handle_value(unsafe { js_object_alloc_null_proto_ordinary(0) } as Handle);
        if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
            agent.lists[list as usize] = Some(object);
        }
        object
    })
}

fn at(handle: Handle, list: List, key: &str) -> Option<f64> {
    let object = agent_field(handle, None, |agent| agent.lists[list as usize])?;
    let entry = net::own_get(object, key);
    (unsafe { js_is_truthy(entry) } != 0).then_some(entry)
}

fn drop_if_empty(handle: Handle, list: List, key: &str, entry: f64) {
    if length(entry) == 0.0 {
        let scope = TransientRootScope::enter();
        let name = scope.root_nanbox(string_value(key));
        unsafe { js_object_delete_dynamic_value(lists(handle, list), name.get()) };
    }
}

fn is_array(entry: f64) -> bool {
    unsafe { js_array_is_array(entry) }.to_bits() == JsValue::TRUE.bits()
}

/// `entry.length`, `NaN` when it is no number.
fn length(entry: f64) -> f64 {
    // The first answers 0 for what it does not know, a Proxy for one.
    match unsafe { js_value_length_f64(entry) } {
        known if known > 0.0 => known,
        _ => number(unsafe { js_value_length_property_f64(entry) }),
    }
}

/// `entry.indexOf(value)`.
fn index_of(entry: f64, value: f64) -> f64 {
    plain_number(unsafe {
        if is_array(entry) {
            js_arraylike_indexOf(entry, value, 0.0, 0)
        } else {
            call_method(entry, "indexOf", &[value])
        }
    })
}

/// `entry.shift()` or `entry.pop()`.
fn take_end(entry: f64, first: bool) -> f64 {
    unsafe {
        match (is_array(entry), first) {
            (true, true) => js_arraylike_shift(entry),
            (true, false) => js_arraylike_pop(entry),
            (false, true) => call_method(entry, "shift", &[]),
            (false, false) => call_method(entry, "pop", &[]),
        }
    }
}

/// A JS number, `NaN` for any other value.
pub(crate) fn number(value: f64) -> f64 {
    let value = JsValue::from_bits(value.to_bits());
    if value.is_number() {
        value.to_number()
    } else {
        f64::NAN
    }
}

/// `lists[key]?.length`: 0 without an entry, `NaN` when it is no number.
pub(crate) fn len(handle: Handle, list: List, key: &str) -> f64 {
    at(handle, list, key).map_or(0.0, length)
}

/// `lists[key] ||= []`.
pub(crate) fn ensure(handle: Handle, list: List, key: &str) -> f64 {
    at(handle, list, key).unwrap_or_else(|| {
        let scope = TransientRootScope::enter();
        let entry = handle_value(unsafe { perry_ffi::js_array_alloc(1) } as Handle);
        let entry = scope.root_nanbox(entry);
        let object = scope.root_nanbox(lists(handle, list));
        net::own_set(object.get(), key, entry.get());
        entry.get()
    })
}

pub(crate) fn push(handle: Handle, list: List, key: &str, value: f64) {
    let scope = TransientRootScope::enter();
    let value = scope.root_nanbox(value);
    let entry = ensure(handle, list, key);
    unsafe {
        if is_array(entry) {
            js_arraylike_push(entry, &value.get(), 1);
        } else {
            call_method(entry, "push", &[value.get()]);
        }
    }
}

/// Take the first or the last value of `lists[key]`.
pub(crate) fn take(handle: Handle, list: List, key: &str, first: bool) -> Option<f64> {
    let scope = TransientRootScope::enter();
    let entry = scope.root_nanbox(at(handle, list, key)?);
    let value = scope.root_nanbox(take_end(entry.get(), first));
    drop_if_empty(handle, list, key, entry.get());
    (value.get().to_bits() != TAG_UNDEFINED).then(|| value.get())
}

/// Take `value` out of `lists[key]`, and say whether it was there.
pub(crate) fn remove(handle: Handle, list: List, key: &str, value: f64) -> bool {
    let scope = TransientRootScope::enter();
    let Some(entry) = at(handle, list, key) else {
        return false;
    };
    let entry = scope.root_nanbox(entry);
    let index = index_of(entry.get(), value);
    if !(index >= 0.0) {
        return false;
    }
    if index == length(entry.get()) - 1.0 {
        take_end(entry.get(), false);
    } else {
        let args = [index, 1.0];
        unsafe {
            if is_array(entry.get()) {
                js_arraylike_splice(entry.get(), args.as_ptr(), 2);
            } else {
                call_method(entry.get(), "splice", &args);
            }
        }
    }
    drop_if_empty(handle, list, key, entry.get());
    true
}

pub(crate) fn has(handle: Handle, list: List, key: &str, value: f64) -> bool {
    at(handle, list, key).is_some_and(|entry| index_of(entry, value) >= 0.0)
}

pub(crate) fn keys(handle: Handle, list: List) -> Vec<String> {
    let scope = TransientRootScope::enter();
    let object = JsValue::from_bits(lists(handle, list).to_bits()).as_pointer::<ObjectHeader>();
    let keys = scope.root_addr(unsafe { js_object_keys(object) } as Handle);
    let array = || keys.get() as *const perry_ffi::ArrayHeader;
    (0..unsafe { perry_ffi::js_array_length(array()) })
        .filter_map(|index| unsafe { perry_ffi::js_array_get(array(), index) }.to_owned_string())
        .collect()
}

/// Destroy every socket of `list`. Their close takes them out of it.
pub(crate) fn destroy_all(handle: Handle, list: List) {
    let scope = TransientRootScope::enter();
    let mut sockets = Vec::new();
    for key in keys(handle, list) {
        let mut index = 0.0;
        while index < len(handle, list, &key) {
            let entry = at(handle, list, &key).unwrap_or(f64::from_bits(TAG_UNDEFINED));
            sockets.push(scope.root_nanbox(unsafe { js_dyn_index_get(entry, index) }));
            index += 1.0;
        }
    }
    for socket in sockets {
        if net::socket_link(socket.get()).is_ok() {
            net::destroy(socket.get());
        } else {
            unsafe { call_method(socket.get(), "destroy", &[]) };
        }
    }
}

/// Set on a socket that closed before its request was done with it.
const CLOSED: &str = "httpAgentClosed";

/// The request on `socket` is done: take the socket out of `sockets`.
pub(crate) fn finish(handle: Handle, key: &str, socket: f64) {
    let scope = TransientRootScope::enter();
    let socket = scope.root_nanbox(socket);
    let closed = net::record_get(net::state(socket.get()), CLOSED);
    if unsafe { js_is_truthy(closed) } != 0 {
        let undefined = f64::from_bits(TAG_UNDEFINED);
        net::own_set(net::state(socket.get()), CLOSED, undefined);
        count(handle, -1.0);
    }
    remove(handle, List::Sockets, key, socket.get());
}

fn count(handle: Handle, change: f64) {
    if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
        agent.total_sockets += change;
    }
}

/// Count a socket the Agent opened, until it closes or leaves for an upgrade.
pub(crate) fn track(handle: Handle, key: &str, socket: f64) {
    count(handle, 1.0);
    let scope = TransientRootScope::enter();
    let socket = scope.root_nanbox(socket);
    let key = scope.root_nanbox(string_value(key));
    let closed = scope.root_addr(perry_ffi::alloc_closure(
        js_function_info!(socket_closed, 1; with_flags(FN_BUILTIN)),
        3,
    ) as i64);
    let left = scope.root_addr(perry_ffi::alloc_closure(
        js_function_info!(socket_left, 0; with_flags(FN_BUILTIN)),
        1,
    ) as i64);
    unsafe {
        let capture = |index, value| {
            perry_ffi::set_closure_capture_f64(closed.get() as *mut RawClosureHeader, index, value)
        };
        capture(0, handle as f64);
        capture(1, socket.get());
        capture(2, key.get());
        let closed = handle_value(closed.get());
        perry_ffi::set_closure_capture_f64(left.get() as *mut RawClosureHeader, 0, closed);
    }
    net::once(socket.get(), "close", handle_value(closed.get()));
    net::once(socket.get(), "agentRemove", handle_value(left.get()));
}

/// The socket closed. One that still has a request keeps its place until that
/// request ends, which gives it to the next one.
unsafe extern "C" fn socket_closed(
    closure: *const RawClosureHeader,
    _: perry_ffi::JsThis,
    _: f64,
) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let handle = perry_ffi::closure_capture_f64(closure, 0) as Handle;
        let socket = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 1));
        let key = JsValue::from_bits(perry_ffi::closure_capture_f64(closure, 2).to_bits())
            .to_owned_string()
            .unwrap_or_default();
        let undefined = f64::from_bits(TAG_UNDEFINED);
        if socket.get().to_bits() == TAG_UNDEFINED || get_handle::<AgentHandle>(handle).is_none() {
            return undefined;
        }
        if has(handle, List::Sockets, &key, socket.get()) {
            let closed = f64::from_bits(JsValue::TRUE.bits());
            net::own_set(net::state(socket.get()), CLOSED, closed);
        } else {
            count(handle, -1.0);
            remove(handle, List::Free, &key, socket.get());
        }
        undefined
    }
}

/// `agentRemove`: an upgraded socket is no longer the Agent's.
unsafe extern "C" fn socket_left(closure: *const RawClosureHeader, _: perry_ffi::JsThis) -> f64 {
    unsafe {
        let closed = perry_ffi::closure_capture_f64(closure, 0);
        let closed = JsValue::from_bits(closed.to_bits()).as_pointer::<RawClosureHeader>();
        let handle = perry_ffi::closure_capture_f64(closed, 0) as Handle;
        count(handle, -1.0);
        let undefined = f64::from_bits(TAG_UNDEFINED);
        perry_ffi::set_closure_capture_f64(closed as *mut RawClosureHeader, 1, undefined);
        undefined
    }
}
