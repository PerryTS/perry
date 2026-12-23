//! What Node's Agent keeps about its sockets, and the listeners through which
//! it hears of them. `agent.sockets`, `agent.freeSockets` and `agent.requests`
//! are the only record of the pool: what the program adds to them or takes out
//! counts, as in Node. The program can leave any value there, so every access
//! here is an ordinary JavaScript one.

use super::connect::{call_method, request_of};
use super::*;
use perry_ext_net::native_transport as net;
use perry_ffi::{
    js_function_info, runtime_get, runtime_set, JsThis, TransientRootScope, FN_BUILTIN,
};

pub(super) type Rooted = perry_ffi::TransientRootedNanbox;

unsafe extern "C" {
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
fn lists(agent: &Rooted, list: List) -> f64 {
    let name: &'static [u8] = match list {
        List::Sockets => b"sockets",
        List::Free => b"freeSockets",
        List::Requests => b"requests",
    };
    unsafe { connect::get(agent.get(), name) }
}

fn is_object(value: f64) -> bool {
    JsValue::from_bits(value.to_bits()).is_pointer()
}

fn at(agent: &Rooted, list: List, key: &str) -> Option<f64> {
    let object = lists(agent, list);
    if !is_object(object) {
        return None;
    }
    let entry = net::own_get(object, key);
    (unsafe { js_is_truthy(entry) } != 0).then_some(entry)
}

fn drop_if_empty(agent: &Rooted, list: List, key: &str, entry: f64) {
    if length(entry) == 0.0 {
        let scope = TransientRootScope::enter();
        let name = scope.root_nanbox(string_value(key));
        unsafe { js_object_delete_dynamic_value(lists(agent, list), name.get()) };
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
pub(super) fn number(value: f64) -> f64 {
    let value = JsValue::from_bits(value.to_bits());
    if value.is_number() {
        value.to_number()
    } else {
        f64::NAN
    }
}

/// `lists[key]?.length`: 0 without an entry, `NaN` when it is no number.
pub(super) fn len(agent: &Rooted, list: List, key: &str) -> f64 {
    at(agent, list, key).map_or(0.0, length)
}

/// `lists[key] ||= []`. Without the lists this throws, as in Node: a request
/// counted against nothing would wait for ever.
pub(super) fn ensure(agent: &Rooted, list: List, key: &str) -> f64 {
    super::session_cache::check_readable(lists(agent, list), key);
    at(agent, list, key).unwrap_or_else(|| {
        let scope = TransientRootScope::enter();
        let entry = handle_value(unsafe { perry_ffi::js_array_alloc(1) } as Handle);
        let entry = scope.root_nanbox(entry);
        let object = lists(agent, list);
        if is_object(object) {
            net::own_set(object, key, entry.get());
        }
        entry.get()
    })
}

/// `entry.push(value)`.
pub(super) fn append(entry: f64, value: f64) {
    unsafe {
        if is_array(entry) {
            js_arraylike_push(entry, &value, 1);
        } else {
            call_method(entry, "push", &[value]);
        }
    }
}

pub(super) fn push(agent: &Rooted, list: List, key: &str, value: f64) {
    let scope = TransientRootScope::enter();
    let value = scope.root_nanbox(value);
    let entry = ensure(agent, list, key);
    append(entry, value.get());
}

/// `lists[key][0]`, `None` without one.
pub(super) fn first(agent: &Rooted, list: List, key: &str) -> Option<f64> {
    let entry = at(agent, list, key).filter(|&entry| length(entry) > 0.0)?;
    Some(unsafe { js_dyn_index_get(entry, 0.0) })
}

/// Take the first or the last value of `lists[key]`.
pub(super) fn take(agent: &Rooted, list: List, key: &str, first: bool) -> Option<f64> {
    let scope = TransientRootScope::enter();
    let entry = scope.root_nanbox(at(agent, list, key)?);
    let value = scope.root_nanbox(take_end(entry.get(), first));
    drop_if_empty(agent, list, key, entry.get());
    (value.get().to_bits() != TAG_UNDEFINED).then(|| value.get())
}

/// Take `value` out of `lists[key]`.
pub(super) fn remove(agent: &Rooted, list: List, key: &str, value: f64) {
    let scope = TransientRootScope::enter();
    let value = scope.root_nanbox(value);
    let Some(entry) = at(agent, list, key) else {
        return;
    };
    let entry = scope.root_nanbox(entry);
    let index = index_of(entry.get(), value.get());
    if !(index >= 0.0) {
        return;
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
    drop_if_empty(agent, list, key, entry.get());
}

fn has(agent: &Rooted, list: List, key: &str, value: f64) -> bool {
    at(agent, list, key).is_some_and(|entry| index_of(entry, value) >= 0.0)
}

pub(super) fn keys(agent: &Rooted, list: List) -> Vec<String> {
    let scope = TransientRootScope::enter();
    let object = lists(agent, list);
    if !is_object(object) {
        return Vec::new();
    }
    let object = JsValue::from_bits(object.to_bits()).as_pointer::<ObjectHeader>();
    let keys = scope.root_addr(unsafe { js_object_keys(object) } as Handle);
    let array = || keys.get() as *const perry_ffi::ArrayHeader;
    (0..unsafe { perry_ffi::js_array_length(array()) })
        .filter_map(|index| unsafe { perry_ffi::js_array_get(array(), index) }.to_owned_string())
        .collect()
}

/// Destroy every socket of `list`. Their close takes them out of it.
pub(super) fn destroy_all(agent: &Rooted, list: List) {
    let scope = TransientRootScope::enter();
    let mut sockets = Vec::new();
    for key in keys(agent, list) {
        let mut index = 0.0;
        while index < len(agent, list, &key) {
            let entry = at(agent, list, &key).unwrap_or(f64::from_bits(TAG_UNDEFINED));
            sockets.push(scope.root_nanbox(unsafe { js_dyn_index_get(entry, index) }));
            index += 1.0;
        }
    }
    for socket in sockets {
        unsafe { call_method(socket.get(), "destroy", &[]) };
    }
}

/// `agent[name]` as a number, `NaN` for any other value.
pub(super) fn setting(agent: &Rooted, name: &'static [u8]) -> f64 {
    number(unsafe { connect::get(agent.get(), name) })
}

pub(super) fn count(agent: &Rooted, change: f64) {
    let total = setting(agent, b"totalSocketCount") + change;
    unsafe { runtime_set(agent.get(), b"totalSocketCount", total) };
}

// ------------------------------------------------------------------
// The listeners of a socket
// ------------------------------------------------------------------

/// On the state record of an Agent's socket: its `agentRemove` listener, which
/// captures the other three and what they were made with.
const LISTENERS: &str = "httpAgentListeners";

const EVENTS: [&str; 4] = ["free", "close", "timeout", "agentRemove"];

fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

fn capture(closure: *const RawClosureHeader, index: u32) -> f64 {
    unsafe { perry_ffi::closure_capture_f64(closure, index) }
}

fn closure_of(value: f64) -> *const RawClosureHeader {
    JsValue::from_bits(value.to_bits()).as_pointer()
}

/// Node's `installListeners(agent, socket, options)`.
pub(super) fn install_listeners(agent: &Rooted, socket: &Rooted, options: &Rooted) {
    let scope = TransientRootScope::enter();
    let listener = |info, extra: &[Rooted]| {
        let closure = perry_ffi::alloc_closure(info, 3 + extra.len() as u32);
        for (index, value) in [agent, socket, options]
            .into_iter()
            .chain(extra)
            .enumerate()
        {
            unsafe { perry_ffi::set_closure_capture_f64(closure, index as u32, value.get()) };
        }
        scope.root_nanbox(handle_value(closure as Handle))
    };
    let free = listener(js_function_info!(on_free, 0; with_flags(FN_BUILTIN)), &[]);
    let close = listener(js_function_info!(on_close, 1; with_flags(FN_BUILTIN)), &[]);
    let timeout = listener(
        js_function_info!(on_timeout, 0; with_flags(FN_BUILTIN)),
        &[],
    );
    let left = listener(
        js_function_info!(on_remove, 0; with_flags(FN_BUILTIN)),
        &[free, close, timeout],
    );
    for (event, listener) in EVENTS.into_iter().zip([free, close, timeout, left]) {
        let event = scope.root_nanbox(string_value(event));
        unsafe { call_method(socket.get(), "on", &[event.get(), listener.get()]) };
    }
    net::own_set(net::state(socket.get()), LISTENERS, left.get());
}

/// The `agentRemove` listener of an Agent's socket, `undefined` on any other.
fn listeners(socket: f64) -> f64 {
    net::record_get(net::state(socket), LISTENERS)
}

/// Whether an Agent opened `socket` and still has it.
pub(super) fn owned(socket: f64) -> bool {
    listeners(socket).to_bits() != TAG_UNDEFINED
}

fn uninstall_listeners(socket: &Rooted, left: &Rooted) {
    net::own_set(net::state(socket.get()), LISTENERS, undefined());
    for (index, event) in EVENTS.into_iter().enumerate() {
        let scope = TransientRootScope::enter();
        let event = scope.root_nanbox(string_value(event));
        let listener = match index {
            3 => left.get(),
            index => capture(closure_of(left.get()), 3 + index as u32),
        };
        unsafe { call_method(socket.get(), "removeListener", &[event.get(), listener]) };
    }
}

/// `totalSocketCount--; agent.removeSocket(socket, options)`.
unsafe fn leave(closure: *const RawClosureHeader) {
    let scope = TransientRootScope::enter();
    let [agent, socket, options] =
        [0, 1, 2].map(|index| scope.root_nanbox(capture(closure, index)));
    count(&agent, -1.0);
    unsafe { call_method(agent.get(), "removeSocket", &[socket.get(), options.get()]) };
}

unsafe extern "C" fn on_free(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    let scope = TransientRootScope::enter();
    let [agent, socket, options] =
        [0, 1, 2].map(|index| scope.root_nanbox(capture(closure, index)));
    let event = scope.root_nanbox(string_value("free"));
    let args = [event.get(), socket.get(), options.get()];
    unsafe { call_method(agent.get(), "emit", &args) };
    undefined()
}

/// The transport can report the close before the program saw the response, or
/// the part of it, that came first.
unsafe extern "C" fn on_close(closure: *const RawClosureHeader, _: JsThis, _: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let this = scope.root_nanbox(handle_value(closure as Handle));
    if request_on(capture(closure, 1)) != 0 {
        unsafe { crate::js_http_process_pending() };
    }
    unsafe { leave(closure_of(this.get())) };
    undefined()
}

/// The request that is not over on `socket`, an Agent's; 0 without one.
pub(crate) fn request_on(socket: f64) -> Handle {
    let request = request_of(message(socket));
    get_handle::<crate::ClientRequestHandle>(request)
        .filter(|req| {
            req.agent_active && !req.completed && req.socket_handle == raw_address(socket)
        })
        .map_or(0, |_| request)
}

unsafe extern "C" fn on_timeout(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    let scope = TransientRootScope::enter();
    let [agent, socket] = [0, 1].map(|index| scope.root_nanbox(capture(closure, index)));
    let idle = keys(&agent, List::Free)
        .iter()
        .any(|key| has(&agent, List::Free, key, socket.get()));
    if idle {
        unsafe { call_method(socket.get(), "destroy", &[]) };
    }
    undefined()
}

/// `agentRemove`: an upgraded socket is no longer the Agent's.
unsafe extern "C" fn on_remove(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    let scope = TransientRootScope::enter();
    let this = scope.root_nanbox(handle_value(closure as Handle));
    let socket = scope.root_nanbox(capture(closure, 1));
    unsafe { leave(closure_of(this.get())) };
    uninstall_listeners(&socket, &this);
    undefined()
}

/// `socket._httpMessage`: the request on it, `null` while it is idle.
pub(crate) fn message(socket: f64) -> f64 {
    unsafe { runtime_get(socket, b"_httpMessage") }
}

pub(crate) fn set_message(socket: f64, message: f64) {
    unsafe { runtime_set(socket, b"_httpMessage", message) };
}

/// The request on `socket` is over. `current` is whether the socket is still
/// the connection that request had, and not one the program opened on it since.
/// Answers whether the socket closes and its `close` is still to come.
pub(crate) fn release(socket: f64, current: bool, keep: bool) -> bool {
    let scope = TransientRootScope::enter();
    let socket = scope.root_nanbox(socket);
    if !current {
        return is_destroyed(socket.get()) && crate::client_turnloop::close_pending(socket.get());
    }
    if keep {
        let event = string_value("free");
        unsafe { call_method(socket.get(), "emit", &[event]) };
        return false;
    }
    net::destroy(socket.get());
    crate::client_turnloop::close_pending(socket.get())
}

fn is_destroyed(socket: f64) -> bool {
    net::get(socket, "destroyed").to_bits() == JsValue::TRUE.bits()
}

/// Whether `options`, a request's, name the host and port `socket` was opened
/// for. `None` when it is not an Agent's socket.
pub(crate) fn same_peer(socket: f64, options: f64) -> Option<bool> {
    let scope = TransientRootScope::enter();
    let options = scope.root_nanbox(options);
    let left = listeners(socket);
    if left.to_bits() == TAG_UNDEFINED || !is_object(options.get()) {
        return None;
    }
    let opened = scope.root_nanbox(capture(closure_of(left), 2));
    Some([b"host".as_slice(), b"port"].into_iter().all(|name| {
        let [asked, opened] = [&options, &opened]
            .map(|options| super::text(unsafe { runtime_get(options.get(), name) }));
        asked == opened
    }))
}

/// The transport dials again for a request whose kept socket the server had
/// closed: `next` takes the place of `previous`, which the Agent forgets.
pub(crate) fn replace(previous: f64, next: f64) {
    let scope = TransientRootScope::enter();
    let previous = scope.root_nanbox(previous);
    let next = scope.root_nanbox(next);
    let left = scope.root_nanbox(listeners(previous.get()));
    if left.get().to_bits() == TAG_UNDEFINED {
        return;
    }
    let [agent, options] =
        [0, 2].map(|index| scope.root_nanbox(capture(closure_of(left.get()), index)));
    uninstall_listeners(&previous, &left);
    let key = JsValue::from_bits(net::own_get(options.get(), "_agentKey").to_bits());
    let key = key.to_owned_string().unwrap_or_default();
    remove(&agent, List::Sockets, &key, previous.get());
    push(&agent, List::Sockets, &key, next.get());
    install_listeners(&agent, &next, &options);
    let request = scope.root_nanbox(message(previous.get()));
    set_message(next.get(), request.get());
}
