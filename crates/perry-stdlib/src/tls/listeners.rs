//! EventEmitter operations shared by TLS servers and their local sockets.

use super::*;
use perry_runtime::closure::{JsThis, call_value};
use perry_runtime::gc::{RootedSlice, RuntimeHandleScope};
use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(PartialEq)]
pub(super) enum EventName {
    Text(Cow<'static, [u8]>),
    // A mutable GC root. Symbols with identical descriptions are distinct keys.
    Symbol(i64),
}

impl From<&'static str> for EventName {
    fn from(name: &'static str) -> Self {
        Self::Text(Cow::Borrowed(name.as_bytes()))
    }
}

unsafe fn event_name(value: f64) -> EventName {
    // Read either string representation directly. In particular, the payload
    // of an inline "error" contains the bytes and length, never an address.
    // Copy bytes verbatim, including WTF-8, before the next allocation.
    let text = |bytes: &[u8]| EventName::Text(Cow::Owned(bytes.to_vec()));
    if let Some(name) = perry_runtime::string::with_string_value_bytes(value, text) {
        return name;
    }
    let key = perry_runtime::object::js_to_property_key(value);
    if let Some(ptr) = pointer_addr(key) {
        return EventName::Symbol(ptr as i64);
    }
    perry_runtime::string::with_string_value_bytes(key, text)
        .expect("ToPropertyKey returns a string or symbol")
}

struct Listener {
    callback: i64,
    once: bool,
    /// Set as a `once` listener runs, so that a nested emit does not repeat it.
    fired: Arc<AtomicBool>,
}

struct Event {
    owner: AgentId,
    name: EventName,
    listeners: Vec<Listener>,
}

// Ordered for eventNames(). The collector can rewrite a symbol in place
// without changing the hash of a map key.
type Listeners = HashMap<i64, Vec<Event>>;
static TLS_LISTENERS: OnceLock<Mutex<Listeners>> = OnceLock::new();

fn listeners() -> &'static Mutex<Listeners> {
    TLS_LISTENERS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn scan_listeners(
    agent: AgentId,
    visitor: &mut perry_runtime::gc::RuntimeRootVisitor<'_>,
) {
    if let Ok(mut all) = listeners().lock() {
        for event in all.values_mut().flatten().filter(|e| e.owner == agent) {
            if let EventName::Symbol(ptr) = &mut event.name {
                visitor.visit_i64_slot(ptr);
            }
            for listener in &mut event.listeners {
                visitor.visit_i64_slot(&mut listener.callback);
            }
        }
    }
}

pub(super) fn retire_listeners(agent: AgentId) {
    listeners()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|_, events| {
            events.retain(|event| event.owner != agent);
            !events.is_empty()
        });
}

pub(super) fn release_listeners(freed: &perry_runtime::arena::thread_exit::FreedRanges) {
    if let Some(all) = TLS_LISTENERS.get() {
        let mut all = all
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        all.retain(|_, events| {
            events.retain_mut(|event| {
                event.listeners.retain(|l| !freed.holds_i64(l.callback));
                !event.listeners.is_empty()
                    && !matches!(event.name, EventName::Symbol(ptr) if freed.holds_i64(ptr))
            });
            !events.is_empty()
        });
    }
}

#[cfg(test)]
pub(super) fn has_listener(handle: i64, cb: i64, once: bool) -> bool {
    listeners()
        .lock()
        .unwrap()
        .get(&handle)
        .is_some_and(|events| {
            events.iter().any(|e| {
                e.listeners
                    .iter()
                    .any(|l| l.callback == cb && (!once || l.once))
            })
        })
}

pub(super) fn register_listener(
    handle: i64,
    name: EventName,
    callback: i64,
    once: bool,
    prepend: bool,
) {
    ensure_tls_gc_scanner_registered();
    flow::listener_added(handle, &name);
    let mut all = listeners().lock().unwrap();
    let events = all.entry(handle).or_default();
    let listener = Listener {
        callback,
        once,
        fired: Arc::default(),
    };
    if let Some(event) = events.iter_mut().find(|e| e.name == name) {
        if prepend {
            event.listeners.insert(0, listener);
        } else {
            event.listeners.push(listener);
        }
    } else {
        events.push(Event {
            owner: current_agent(),
            name,
            listeners: vec![listener],
        });
    }
}

pub(super) fn listens(handle: i64, name: &EventName) -> bool {
    let all = listeners().lock().unwrap();
    all.get(&handle)
        .is_some_and(|events| events.iter().any(|e| &e.name == name))
}

pub(super) fn clear_listeners(handle: i64) {
    listeners().lock().unwrap().remove(&handle);
}

unsafe fn listener_args(value: f64, cb: f64) -> (EventName, i64) {
    if !is_closure_value(cb) {
        throw_type_error(
            "The \"listener\" argument must be of type function",
            "ERR_INVALID_ARG_TYPE",
        );
    }
    // ToPropertyKey can call user code.
    let scope = RuntimeHandleScope::new();
    let cb = scope.root_nanbox_f64(cb);
    let name = event_name(value);
    (name, pointer_addr(cb.get_nanbox_f64()).unwrap() as i64)
}

/// # Safety
/// Call on the thread that owns the TLS handle. All value arguments must
/// be live, NaN-boxed JavaScript values, including the event key.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_server_on(handle: i64, event_bits: i64, cb_bits: i64) -> i64 {
    let (name, cb) = listener_args(f64_from_raw_bits(event_bits), f64_from_raw_bits(cb_bits));
    register_listener(handle, name, cb, false, false);
    handle
}

/// # Safety
/// Call on the thread that owns the TLS handle. All value arguments must
/// be live, NaN-boxed JavaScript values, including the event key.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_server_once(handle: i64, event_bits: i64, cb_bits: i64) -> i64 {
    let (name, cb) = listener_args(f64_from_raw_bits(event_bits), f64_from_raw_bits(cb_bits));
    register_listener(handle, name, cb, true, false);
    handle
}

/// # Safety
/// Call on the thread that owns the TLS handle. All value arguments must
/// be live, NaN-boxed JavaScript values, including the event key.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_server_remove_listener(
    handle: i64,
    event_bits: i64,
    cb_bits: i64,
) -> i64 {
    let (name, cb) = listener_args(f64_from_raw_bits(event_bits), f64_from_raw_bits(cb_bits));
    if let Some(events) = listeners().lock().unwrap().get_mut(&handle) {
        events.retain_mut(|event| {
            if event.name == name {
                if let Some(i) = event.listeners.iter().rposition(|l| l.callback == cb) {
                    event.listeners.remove(i);
                }
            }
            !event.listeners.is_empty()
        });
    }
    flow::listener_removed(handle, Some(&name));
    handle
}

/// # Safety
/// Call on the thread that owns the TLS handle. All value arguments must
/// be live, NaN-boxed JavaScript values, including the event key.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_server_remove_all_listeners(handle: i64, event_bits: i64) -> i64 {
    if event_bits as u64 == TAG_UNDEFINED_BITS {
        clear_listeners(handle);
        flow::listener_removed(handle, None);
    } else {
        let name = event_name(f64_from_raw_bits(event_bits));
        if let Some(events) = listeners().lock().unwrap().get_mut(&handle) {
            events.retain(|e| e.name != name);
        }
        flow::listener_removed(handle, Some(&name));
    }
    handle
}

/// # Safety
/// Call on the thread that owns the TLS handle. All value arguments must
/// be live, NaN-boxed JavaScript values, including the event key.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_server_listener_count(handle: i64, event_bits: i64) -> f64 {
    let name = event_name(f64_from_raw_bits(event_bits));
    listeners()
        .lock()
        .unwrap()
        .get(&handle)
        .and_then(|events| events.iter().find(|e| e.name == name))
        .map_or(0.0, |event| event.listeners.len() as f64)
}

/// # Safety
/// Call on the thread that owns the TLS handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_server_event_names(handle: i64) -> *mut perry_runtime::ArrayHeader {
    let scope = RuntimeHandleScope::new();
    let mut names = Vec::new();
    let mut symbols = perry_runtime::gc::RootedSlice::new();
    // Node's TLS server installs a raw connection listener on its net.Server.
    if is_tls_server_handle(handle) {
        names.push(Cow::Borrowed("connection".as_bytes()));
    }
    if let Some(events) = listeners().lock().unwrap().get(&handle) {
        for event in events {
            match &event.name {
                EventName::Text(name) => {
                    if names.first() != Some(name) {
                        names.push(name.clone());
                    }
                }
                EventName::Symbol(ptr) => {
                    symbols.push(scope.root_nanbox_f64(js_nanbox_pointer(*ptr)))
                }
            }
        }
    }
    // Allocate only after releasing the listener lock. Own string keys
    // precede symbols, even when a symbol was registered first.
    let arr = scope.root_raw_mut_ptr(js_array_alloc((names.len() + symbols.len()) as u32));
    for name in names {
        let value = JSValue::string_ptr(js_string_from_bytes(name.as_ptr(), name.len() as u32));
        arr.set_raw_mut_ptr(js_array_push(arr.get_raw_mut_ptr(), value));
    }
    for symbol in &symbols {
        let value = JSValue::from_bits(symbol.get_nanbox_f64().to_bits());
        arr.set_raw_mut_ptr(js_array_push(arr.get_raw_mut_ptr(), value));
    }
    arr.get_raw_mut_ptr()
}

/// Drop a `once` listener as it runs. Those a throw keeps from running stay.
fn remove_fired(handle: i64, name: &EventName, fired: &Arc<AtomicBool>) {
    if let Some(events) = listeners().lock().unwrap().get_mut(&handle) {
        events.retain_mut(|event| {
            event.listeners.retain(|l| !Arc::ptr_eq(&l.fired, fired));
            !event.listeners.is_empty()
        });
    }
    flow::listener_removed(handle, Some(name));
}

pub(super) unsafe fn emit(handle: i64, name: &EventName, args: &[f64]) -> bool {
    let scope = RuntimeHandleScope::new();
    // Snapshot before invoking JS: a listener changes the next emit only, and
    // one it removes is still rooted here.
    let mut held = RootedSlice::new();
    let callbacks: Vec<_> = {
        let all = listeners().lock().unwrap();
        let Some(event) = all
            .get(&handle)
            .and_then(|events| events.iter().find(|e| &e.name == name))
        else {
            return false;
        };
        let mut root = |l: &Listener| {
            scope
                .root_nanbox_f64(js_nanbox_pointer(l.callback))
                .held(&mut held)
        };
        let once = |l: &Listener| l.once.then(|| l.fired.clone());
        event.listeners.iter().map(|l| (root(l), once(l))).collect()
    };
    let args = scope.root_nanbox_f64_slice(args);
    let this = JsThis::from_f64(nanbox_handle(handle));
    for (cb, once) in callbacks {
        if let Some(fired) = once {
            if fired.swap(true, Ordering::Relaxed) {
                continue;
            }
            remove_fired(handle, name, &fired);
        }
        let values = RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
        call_value(cb.get_nanbox_f64(), this, &values);
    }
    true
}

/// Run a listener from the event loop: what it throws is an uncaught exception,
/// and the events after it still arrive.
pub(super) fn caught(run: impl FnOnce() -> f64) {
    if let Err(error) = perry_runtime::exception::catch_js_throw(run) {
        perry_ext_net::native_transport::uncaught(error);
    }
}

/// `emit` from the event loop.
pub(super) unsafe fn notify(handle: i64, name: &EventName, args: &[f64]) {
    caught(|| {
        if !emit_replaced(handle, name, args) {
            emit(handle, name, args);
        }
        undefined()
    });
}

/// Node announces every event through `this.emit`: call the program's own
/// function if it replaced that method on `handle`.
unsafe fn emit_replaced(handle: i64, name: &EventName, args: &[f64]) -> bool {
    let scope = RuntimeHandleScope::new();
    let args = scope.root_nanbox_f64_slice(args);
    let Some(replaced) = perry_runtime::object::handle_expando::handle_expando_get(handle, "emit")
    else {
        return false;
    };
    let replaced = scope.root_nanbox_f64(replaced);
    let name = match name {
        EventName::Text(name) => f64::from_bits(
            JSValue::string_ptr(js_string_from_bytes(name.as_ptr(), name.len() as u32)).bits(),
        ),
        EventName::Symbol(ptr) => js_nanbox_pointer(*ptr),
    };
    let mut values = RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
    values.insert(0, name);
    let this = JsThis::from_f64(nanbox_handle(handle));
    call_value(replaced.get_nanbox_f64(), this, &values);
    true
}

pub(super) unsafe fn dispatch_event(handle: i64, method: &str, args: &[f64]) -> f64 {
    let key = args.first().copied().unwrap_or_else(undefined);
    let listener = args.get(1).copied().unwrap_or_else(undefined);
    let bits = key.to_bits() as i64;
    let cb = listener.to_bits() as i64;
    match method {
        "on" | "addListener" => js_tls_server_on(handle, bits, cb),
        "once" => js_tls_server_once(handle, bits, cb),
        "prependListener" | "prependOnceListener" => {
            let (name, cb) = listener_args(key, listener);
            register_listener(handle, name, cb, method == "prependOnceListener", true);
            handle
        }
        "off" | "removeListener" => js_tls_server_remove_listener(handle, bits, cb),
        "removeAllListeners" => js_tls_server_remove_all_listeners(handle, bits),
        "listenerCount" => return js_tls_server_listener_count(handle, bits),
        "eventNames" => return js_nanbox_pointer(js_tls_server_event_names(handle) as i64),
        "emit" => {
            let scope = RuntimeHandleScope::new();
            let rest = scope.root_nanbox_f64_slice(args.get(1..).unwrap_or_default());
            let name = event_name(key);
            let values = RuntimeHandleScope::refreshed_nanbox_f64_slice(&rest);
            let handled = emit(handle, &name, &values);
            if !handled && name == "error".into() {
                let error = values.first().copied().unwrap_or_else(undefined);
                if JSValue::from_bits(perry_runtime::error::js_error_is_error(error).to_bits())
                    .as_bool()
                {
                    perry_runtime::exception::throw_open(error);
                }
                let inspected = perry_runtime::builtins::js_util_inspect(error, undefined());
                let text = value_to_string(inspected).unwrap_or_default();
                throw_error(&format!("Unhandled error. ({text})"), "ERR_UNHANDLED_ERROR");
            }
            return f64::from_bits(JSValue::bool(handled).bits());
        }
        _ => return undefined(),
    };
    nanbox_handle(handle)
}
