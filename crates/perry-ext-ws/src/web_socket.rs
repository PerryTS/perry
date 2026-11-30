//! The connection behind a global WHATWG `WebSocket`.
//!
//! perry-runtime owns the instance (an EventTarget) and its prototype; this
//! module registers the operations the instance calls, opens its connection,
//! and fires the connection's events on it as Event, MessageEvent and
//! CloseEvent objects. The instance is a GC root of its connection until the
//! `close` event has been dispatched.
use super::*;

unsafe extern "C" {
    fn js_web_socket_register_ops(
        connect: extern "C" fn(f64, f64, f64, *mut f64) -> f64,
        ready_state: extern "C" fn(f64) -> f64,
        buffered_amount: extern "C" fn(f64) -> f64,
        send: extern "C" fn(f64, f64),
        close: extern "C" fn(f64, f64, f64),
    );
    fn js_web_socket_fire_open(target: f64, protocol: f64, extensions: f64);
    fn js_web_socket_fire_message(target: f64, data: f64, origin: f64);
    fn js_web_socket_fire_binary_message(target: f64, bytes: *const u8, len: usize, origin: f64);
    fn js_web_socket_fire_error(target: f64);
    fn js_web_socket_retain_buffered_amount(target: f64, amount: f64);
    fn js_web_socket_fire_close(target: f64, was_clean: i32, code: f64, reason: f64);
}

/// The global instance a client connection belongs to.
pub(crate) struct WebSocketTarget {
    /// The instance, NaN-boxed: a root the ws scanner visits.
    pub(crate) object: f64,
    /// The URL's ASCII origin, every message event's `origin`.
    pub(crate) origin: String,
}

fn string_value(text: &str) -> f64 {
    let s = alloc_string(text);
    f64::from_bits(JsValue::from_string_ptr(s.as_raw()).bits())
}

fn string_of(value: f64) -> String {
    server::value_string(JsValue::from_bits(value.to_bits())).unwrap_or_default()
}

/// Called by the instance's constructor through the code generated for
/// `new WebSocket(...)`, so the runtime can reach this crate.
#[unsafe(no_mangle)]
pub extern "C" fn js_ws_install() {
    ensure_runtime_hooks_registered();
}

pub(crate) fn register_ops() {
    unsafe { js_web_socket_register_ops(connect, ready_state, buffered_amount, send, close) };
}

/// Node's URL rules for `new WebSocket(url)`: `http:`/`https:` become
/// `ws:`/`wss:`, and any other scheme, a relative URL or a fragment is a
/// SyntaxError with Node's message. Returns the serialized URL and its origin.
fn web_socket_url(text: &str) -> Result<(String, String), String> {
    let mut url = url::Url::parse(text).map_err(|_| "TypeError: Invalid URL".to_string())?;
    let scheme = match url.scheme() {
        "http" | "ws" => "ws",
        "https" | "wss" => "wss",
        _ => return Err("expected a ws: or wss: url".to_string()),
    };
    if url.fragment().is_some() {
        return Err("hash".to_string());
    }
    url.set_scheme(scheme)
        .map_err(|_| "expected a ws: or wss: url".to_string())?;
    Ok((url.to_string(), url.origin().ascii_serialization()))
}

extern "C" fn connect(url: f64, protocols: f64, target: f64, out: *mut f64) -> f64 {
    let (href, origin) = match web_socket_url(&string_of(url)) {
        Ok(parsed) => parsed,
        Err(message) => {
            unsafe { *out = string_value(&message) };
            return -1.0;
        }
    };
    let protocols: Vec<String> = string_of(protocols)
        .split(',')
        .filter(|name| !name.is_empty())
        .map(String::from)
        .collect();
    let ws_id = allocate_client_id();
    if let Some(client) = WS_CLIENT_LISTENERS.lock().unwrap().get_mut(&ws_id) {
        client.target = Some(WebSocketTarget {
            object: target,
            origin,
        });
    }
    let _ = start_connect(ws_id, &href, protocols, None);
    unsafe { *out = string_value(&href) };
    ws_id as f64
}

extern "C" fn ready_state(id: f64) -> f64 {
    js_ws_ready_state(id as i64)
}

extern "C" fn buffered_amount(id: f64) -> f64 {
    WS_CONNECTIONS
        .lock()
        .unwrap()
        .get(&(id as usize))
        .map_or(0.0, |c| c.buffered_amount as f64)
}

extern "C" fn send(id: f64, data: f64) {
    let Some(outgoing) = outgoing_from_value(data) else {
        return;
    };
    let payload = match &outgoing {
        WsOutgoing::Text(text) => text.len(),
        WsOutgoing::Binary(bytes) => bytes.len(),
        WsOutgoing::Ping(_) | WsOutgoing::Pong(_) => 0,
    };
    account_buffered(id as usize, payload, true);
    send_on(id as usize, outgoing);
}

/// Closing a connection that is not established yet fails it: Node fires
/// `error` and then `close` 1006 before `close()` returns.
extern "C" fn close(id: f64, code: f64, reason: f64) {
    let ws_id = id as usize;
    if !abandon_connecting(ws_id) {
        js_ws_close_with(id as i64, code, reason);
        return;
    }
    deliver(&PendingWsEvent::Error(ws_id, String::new()));
    deliver(&PendingWsEvent::Close(
        ws_id,
        codec::CLOSE_ABNORMAL,
        String::new(),
    ));
}

/// The instance client `ws_id` belongs to, when it is a global WebSocket's.
pub(crate) fn target_of(ws_id: usize) -> Option<(f64, String)> {
    WS_CLIENT_LISTENERS
        .lock()
        .unwrap()
        .get(&ws_id)
        .and_then(|client| client.target.as_ref())
        .map(|target| (target.object, target.origin.clone()))
}

/// Deliver `event` to its global instance. `false` when the connection is not
/// a global WebSocket's, so the caller delivers it to `ws`-style listeners.
pub(crate) fn deliver(event: &PendingWsEvent) -> bool {
    let ws_id = match event {
        PendingWsEvent::Open(id)
        | PendingWsEvent::Message(id, _)
        | PendingWsEvent::Ping(id, _)
        | PendingWsEvent::Pong(id, _)
        | PendingWsEvent::Close(id, _, _)
        | PendingWsEvent::Error(id, _) => *id,
        _ => return false,
    };
    let Some((object, origin)) = target_of(ws_id) else {
        return false;
    };
    let scope = TransientRootScope::enter();
    let target = scope.root_nanbox(object);
    {
        let mut connections = WS_CONNECTIONS.lock().unwrap();
        let connection = connections.get_mut(&ws_id);
        match (event, connection) {
            // A message that arrives after `close()` is dropped, as Node's.
            (PendingWsEvent::Message(..), Some(c)) if c.is_closing => return true,
            // `error` and `close` are dispatched on a CLOSED socket; an error
            // with no close behind it leaves the connection as it is.
            (PendingWsEvent::Error(..) | PendingWsEvent::Close(..), Some(c))
                if c.close_queued || matches!(event, PendingWsEvent::Close(..)) =>
            {
                c.is_open = false;
                c.is_closed = true;
            }
            _ => {}
        }
    }
    match event {
        PendingWsEvent::Open(_) => {
            let protocol = WS_CONNECTIONS
                .lock()
                .unwrap()
                .get(&ws_id)
                .and_then(|c| c.protocol.clone())
                .unwrap_or_default();
            let protocol = scope.root_nanbox(string_value(&protocol));
            let extensions = scope.root_nanbox(string_value(""));
            unsafe { js_web_socket_fire_open(target.get(), protocol.get(), extensions.get()) };
        }
        PendingWsEvent::Message(_, WsPayload::Text(text)) => {
            let data = scope.root_nanbox(string_value(text));
            let origin = scope.root_nanbox(string_value(&origin));
            unsafe { js_web_socket_fire_message(target.get(), data.get(), origin.get()) };
        }
        PendingWsEvent::Message(_, WsPayload::Binary(bytes)) => {
            let origin = scope.root_nanbox(string_value(&origin));
            unsafe {
                js_web_socket_fire_binary_message(
                    target.get(),
                    bytes.as_ptr(),
                    bytes.len(),
                    origin.get(),
                )
            };
        }
        PendingWsEvent::Error(_, _) => unsafe { js_web_socket_fire_error(target.get()) },
        PendingWsEvent::Close(_, code, reason) => {
            let reason = scope.root_nanbox(string_value(reason));
            let was_clean = i32::from(*code != codec::CLOSE_ABNORMAL);
            unsafe {
                js_web_socket_fire_close(target.get(), was_clean, f64::from(*code), reason.get())
            };
            let unwritten = WS_CONNECTIONS
                .lock()
                .unwrap()
                .remove(&ws_id)
                .map_or(0, |c| c.buffered_amount);
            unsafe { js_web_socket_retain_buffered_amount(target.get(), unwritten as f64) };
            WS_CLIENT_LISTENERS.lock().unwrap().remove(&ws_id);
        }
        _ => {}
    }
    true
}

#[cfg(test)]
mod tests {
    use super::web_socket_url;

    #[test]
    fn http_schemes_become_web_socket_schemes_with_their_origin() {
        assert_eq!(
            web_socket_url("http://example.test:8080/chat?room=1"),
            Ok((
                "ws://example.test:8080/chat?room=1".to_string(),
                "ws://example.test:8080".to_string()
            ))
        );
        assert_eq!(
            web_socket_url("https://example.test"),
            Ok((
                "wss://example.test/".to_string(),
                "wss://example.test".to_string()
            ))
        );
    }

    #[test]
    fn a_url_a_web_socket_cannot_open_is_refused_with_nodes_message() {
        assert_eq!(
            web_socket_url("/relative"),
            Err("TypeError: Invalid URL".to_string())
        );
        assert_eq!(
            web_socket_url("ftp://example.test/"),
            Err("expected a ws: or wss: url".to_string())
        );
        assert_eq!(
            web_socket_url("ws://example.test/#x"),
            Err("hash".to_string())
        );
    }
}
