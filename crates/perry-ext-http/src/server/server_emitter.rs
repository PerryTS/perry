//! The `EventEmitter` members of a server that is a handle: that of
//! `node:http2`, and Bun's.

use perry_ffi::{JsThis, JsValue, TransientRootScope, TransientRootedNanbox, get_handle_mut};

use crate::server::handle_dispatch::{event_arg, js_ext_http_server_is_handle};
use crate::server::http_server::{
    HttpServer, Listener, server_has_event_listener, with_base_server, with_base_server_mut,
};
use crate::server::http2_server::server_stream::function_arg;
use crate::server::http2_server::{Http2SecureServer, bool_value, headers, json_value};
use crate::server::request::{self, handle_to_pointer_f64};
use crate::server::types::TAG_UNDEFINED;

const NEW: &str = "newListener";
const REMOVED: &str = "removeListener";

/// The `createServer` handler becomes the listener that it is in Node, once
/// the program looks at the listeners or changes them.
fn adopt_handler(server: i64) {
    let handler = get_handle_mut::<Http2SecureServer>(server)
        .map(|server| std::mem::take(&mut server.handler))
        .or_else(|| {
            get_handle_mut::<HttpServer>(server).map(|server| std::mem::take(&mut server.handler))
        });
    if let Some(handler) = handler.filter(|handler| *handler != 0) {
        with_base_server_mut(server, |server| {
            server.add_listener("request", handler, false, true);
        });
    }
}

fn listeners_of(server: i64, event: &str) -> Vec<Listener> {
    adopt_handler(server);
    with_base_server(server, |server| server.listeners.get(event).cloned())
        .flatten()
        .unwrap_or_default()
}

/// `'newListener'` or `'removeListener'`, for `callback` of `event`.
fn announce(server: i64, change: &str, event: &str, callback: i64) {
    let is_heard = |server: &HttpServer| server_has_event_listener(server, change);
    if !with_base_server(server, is_heard).unwrap_or(false) {
        return;
    }
    let scope = TransientRootScope::enter();
    let callback = scope.root_nanbox(handle_to_pointer_f64(callback));
    let event = perry_ffi::alloc_string(event);
    let event = f64::from_bits(JsValue::from_string_ptr(event.as_raw()).bits());
    emit(server, change, &[scope.root_nanbox(event), callback]);
}

pub(crate) fn add(server: i64, event: &str, callback: i64, once: bool, first: bool) {
    adopt_handler(server);
    let scope = TransientRootScope::enter();
    let callback = scope.root_addr(callback);
    announce(server, NEW, event, callback.get());
    with_base_server_mut(server, |server| {
        server.add_listener(event, callback.get(), once, first);
    });
}

fn remove(server: i64, event: &str, callback: i64) -> bool {
    adopt_handler(server);
    let removed = with_base_server_mut(server, |server| server.remove_listener(event, callback));
    let Some(listener) = removed.flatten() else {
        return false;
    };
    announce(server, REMOVED, event, listener.callback);
    true
}

/// A `once` wrapper of `rawListeners()` runs: whether its listener was there.
pub(crate) fn remove_raw(server: i64, event: &str, wrapper: i64) -> bool {
    js_ext_http_server_is_handle(server) != 0 && remove(server, event, wrapper)
}

fn events(server: i64) -> Vec<String> {
    adopt_handler(server);
    with_base_server(server, |server| {
        let live = server.listeners.iter().filter(|(_, list)| !list.is_empty());
        live.map(|(name, _)| name.clone()).collect()
    })
    .unwrap_or_default()
}

/// The last registration goes first, and the listeners of `'removeListener'`
/// itself after all others.
fn remove_all(server: i64, event: Option<String>) {
    let mut events = event.map_or_else(|| events(server), |event| vec![event]);
    events.sort_by_key(|event| event == REMOVED);
    for event in events {
        while let Some(last) = listeners_of(server, &event).last() {
            remove(server, &event, last.callback);
        }
    }
}

/// Run the listeners of `event` in order, the `once` ones without their
/// registration from now on; whether there was one. An unheard `'error'`
/// throws its argument.
pub(crate) fn emit(server: i64, event: &str, args: &[TransientRootedNanbox]) -> bool {
    let listeners = listeners_of(server, event);
    with_base_server_mut(server, |server| {
        if let Some(listeners) = server.listeners.get_mut(event) {
            listeners.retain(|it| !it.once);
        }
    });
    if listeners.is_empty() {
        if event == "error" {
            let error = args.first().map(|error| error.get());
            perry_ffi::throw_program_value(error.unwrap_or(f64::from_bits(TAG_UNDEFINED)));
        }
        return false;
    }
    let scope = TransientRootScope::enter();
    let this = handle_to_pointer_f64(server);
    let listeners: Vec<_> = listeners
        .iter()
        .map(|it| (it.once, scope.root_addr(it.callback)))
        .collect();
    for (once, callback) in listeners {
        if once {
            announce(server, REMOVED, event, callback.get());
        }
        let args: Vec<f64> = args.iter().map(|arg| arg.get()).collect();
        let callback = handle_to_pointer_f64(callback.get());
        // SAFETY: the callback and `args` are read from their roots just now,
        // with no collection before the call. `this` is a handle, which never
        // moves.
        unsafe { perry_ffi::call_value(callback, JsThis::from_f64(this), &args) };
    }
    true
}

fn callbacks_array(listeners: &[Listener]) -> f64 {
    let scope = TransientRootScope::enter();
    let value = |it: &Listener| scope.root_nanbox(handle_to_pointer_f64(it.callback));
    headers::array(&listeners.iter().map(value).collect::<Vec<_>>())
}

/// As Node does, a `once` listener is a function that removes itself, and that
/// has the one of the program as `listener`.
fn raw_listeners(server: i64, event: &str) -> f64 {
    for (at, listener) in listeners_of(server, event).iter().enumerate() {
        if !listener.once || listener.raw != 0 {
            continue;
        }
        // Read again: the one before can have moved it.
        let callback = listeners_of(server, event)[at].callback;
        let raw = request::create_im_once_wrapper(server, event, callback);
        with_base_server_mut(server, |server| {
            let listeners = server.listeners.get_mut(event);
            if let Some(listener) = listeners.and_then(|listeners| listeners.get_mut(at)) {
                listener.raw = raw;
            }
        });
    }
    let scope = TransientRootScope::enter();
    let listeners = listeners_of(server, event);
    let raw = |it: &Listener| if it.once { it.raw } else { it.callback };
    let raw = scope.root_addrs(&listeners.iter().map(raw).collect::<Vec<_>>());
    let raw: Vec<_> = raw
        .iter()
        .map(|it| scope.root_nanbox(request::raw_listener(it.get())))
        .collect();
    headers::array(&raw)
}

/// Run `method` of a server, `None` for one that is no emitter's.
pub(crate) fn dispatch(server: i64, method: &str, args: &[f64]) -> Option<f64> {
    let this = handle_to_pointer_f64(server);
    // SAFETY: the arguments of a call are live.
    let event = || unsafe { event_arg(args) };
    let callback = || function_arg("listener", args.get(1).copied());
    Some(match method {
        "on" | "addListener" | "once" | "prependListener" | "prependOnceListener" => {
            let once = matches!(method, "once" | "prependOnceListener");
            let first = method.starts_with("prepend");
            add(server, &event(), callback(), once, first);
            this
        }
        "removeListener" | "off" => {
            remove(server, &event(), callback());
            this
        }
        "removeAllListeners" => {
            let named = args
                .first()
                .is_some_and(|name| name.to_bits() != TAG_UNDEFINED);
            remove_all(server, named.then(event));
            this
        }
        "listenerCount" => {
            let of = args.get(1).copied();
            let of = of.filter(|of| !JsValue::from_bits(of.to_bits()).is_undefined());
            let is_it = |it: &&Listener| {
                of.is_none_or(|of| of.to_bits() == handle_to_pointer_f64(it.callback).to_bits())
            };
            listeners_of(server, &event()).iter().filter(is_it).count() as f64
        }
        "listeners" => callbacks_array(&listeners_of(server, &event())),
        "rawListeners" => raw_listeners(server, &event()),
        // By name, where Node lists them by registration: the record does not
        // keep that order.
        "eventNames" => {
            let mut names = events(server);
            names.sort();
            json_value(&serde_json::json!(names))
        }
        "setMaxListeners" => {
            let limit = crate::client_incoming_emitter::max_listeners_arg(args);
            with_base_server_mut(server, |server| server.max_listeners = limit);
            this
        }
        "getMaxListeners" => with_base_server(server, |server| server.max_listeners)?,
        "emit" => {
            let scope = TransientRootScope::enter();
            let args: Vec<_> = args.iter().map(|arg| scope.root_nanbox(*arg)).collect();
            bool_value(emit(server, &event(), args.get(1..).unwrap_or(&[])))
        }
        _ => return None,
    })
}
