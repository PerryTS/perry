//! Session/server registration, connect-ordering machinery, and the
//! client `connect()` + outbound-request path.

use super::*;

use std::collections::HashMap;

use perry_ffi::{
    get_handle, get_handle_mut, iter_handle_ids_of, iter_handles_of, register_handle, JsValue,
};

use crate::server::ensure_gc_scanner_registered;
use crate::server::http2_session_settings::Http2SettingsState;
use crate::server::types::jsvalue_to_owned_string;

pub(crate) fn mark_server_sessions_closed(server_handle: i64) {
    let mut sessions = Vec::new();
    iter_handle_ids_of::<Http2SessionHandle, _>(|id| {
        if get_handle::<Http2SessionHandle>(id).is_some_and(|session| {
            session.owner_agent == perry_ffi::agent_post::current_agent()
                && session.server_handle == server_handle
        }) {
            sessions.push(id);
        }
    });
    for session in sessions {
        // Resolve the logical session's Socket edge before marking it
        // destroyed; codec cleanup owns the terminal protocol updates.
        crate::server::turnloop_h2::control::session_destroy(
            crate::server::turnloop_h2::target::Target::Session(session),
        );
        if let Some(session) = get_handle_mut::<Http2SessionHandle>(session) {
            session.mark_closed();
        }
    }
}

pub(crate) fn h2_listening_server_for_authority(authority: &str) -> Option<i64> {
    let (_, port, _) = parse_authority(authority);
    let mut matched = None;
    iter_handle_ids_of::<Http2SecureServer, _>(|server_id| {
        if matched.is_some() {
            return;
        }
        if get_handle::<Http2SecureServer>(server_id)
            .map(|server| server.base.listening && server.base.bound_port == port)
            .unwrap_or(false)
        {
            matched = Some(server_id);
        }
    });
    matched
}

pub(crate) fn local_server_handle_for_client(session_handle: i64) -> Option<i64> {
    let session = get_handle::<Http2SessionHandle>(session_handle)?;
    if session.session_type != 1 {
        return None;
    }
    if session.server_handle != 0 {
        return Some(session.server_handle);
    }
    h2_listening_server_for_authority(&session.authority)
}

fn has_active_server_session(server_handle: i64) -> bool {
    let mut active = false;
    iter_handles_of::<Http2SessionHandle, _>(|session| {
        if session.server_handle == server_handle && !session.closed && !session.destroyed {
            active = true;
        }
    });
    active
}

#[allow(dead_code)] // retained: server-session listener probe
fn server_has_session_listener(server_handle: i64) -> bool {
    get_handle::<Http2SecureServer>(server_handle)
        .map(|server| crate::server::server::server_has_event_listener(&server.base, "session"))
        .unwrap_or(false)
}

#[allow(dead_code)] // retained: server-session emit bookkeeping
fn has_emitted_server_session(server_handle: i64) -> bool {
    let mut emitted = false;
    iter_handles_of::<Http2SessionHandle, _>(|session| {
        if session.server_handle == server_handle
            && session.session_event_emitted
            && !session.closed
            && !session.destroyed
        {
            emitted = true;
        }
    });
    emitted
}

pub(crate) fn local_client_connect_ready(session_handle: i64) -> bool {
    let Some(server_handle) = local_server_handle_for_client(session_handle) else {
        return true;
    };
    // The client `connect` only needs the server session to be ACTIVE (the
    // handshake established), not for the server's `session` EVENT to have
    // fired — Node emits that event after the client connect. Gating on the
    // emitted event forced a `session`-before-`connect` order that Node never
    // produces.
    has_active_server_session(server_handle)
}

pub(crate) fn local_server_session_event_ready(server_session_handle: i64) -> bool {
    let Some(server_session) = get_handle::<Http2SessionHandle>(server_session_handle) else {
        return true;
    };
    if server_session.session_type != 0
        || server_session.server_handle == 0
        || server_session.connection_port == 0
    {
        return true;
    }
    let server_handle = server_session.server_handle;
    let connection_port = server_session.connection_port;
    let mut ready = true;
    iter_handles_of::<Http2SessionHandle, _>(|session| {
        if session.session_type == 1
            && session.server_handle == server_handle
            && session.connection_port == connection_port
            && !session.closed
            && !session.destroyed
            && !session.connect_event_emitted
        {
            ready = false;
        }
    });
    ready
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http2_connect(
    authority_f64: f64,
    options_f64: f64,
    listener: i64,
) -> i64 {
    unsafe {
        ensure_gc_scanner_registered();
        // node's `assertIsObject(authority, 'authority', ['string', 'Object', 'URL'])`.
        let value = perry_ffi::JsValue::from_bits(authority_f64.to_bits());
        if !(value.is_undefined() || value.is_any_string() || value.is_pointer()) {
            perry_ffi::throw_with_code(
            "The \"authority\" argument must be of type string or an instance of Object or URL.",
            "ERR_INVALID_ARG_TYPE",
            perry_ffi::ErrorKind::TypeError,
        );
        }
        let authority = jsvalue_to_owned_string(authority_f64)
            .unwrap_or_else(|| "http://localhost:80".to_string());
        let callback = if listener != 0 {
            listener
        } else {
            closure_arg(Some(options_f64))
        };
        let secure = authority.starts_with("https:");
        let (host, port, host_port) = parse_authority(&authority);
        let local_server_handle = h2_listening_server_for_authority(&host_port).unwrap_or(0);
        let mut listeners = HashMap::new();
        if callback != 0 {
            listeners
                .entry("connect".to_string())
                .or_insert_with(Vec::new)
                .push(callback);
        }
        let session_handle = register_handle(Http2SessionHandle {
            activity_count: crate::server::server::activity::new_session_count(true),
            socket_value: f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits()),
            socket_incarnation: None,
            owner_agent: perry_ffi::agent_post::current_agent(),
            server_handle: local_server_handle,
            connection_port: 0,
            session_event_emitted: false,
            connect_event_emitted: false,
            session_type: 1,
            connected: false,
            encrypted: secure,
            // Replaced by whatever ALPN selected once the handshake completes; the
            // placeholder is what a cleartext session keeps.
            alpn_protocol: "h2c".to_string(),
            connecting: true,
            closed: false,
            destroyed: false,
            pending_settings_ack: false,
            authority: host_port,
            local_settings: Http2SettingsState::default(),
            remote_settings: Http2SettingsState::default(),
            local_window_size: 65_535,
            listeners,
            close_callbacks: Vec::new(),
            close_emitted: false,
            pending_callbacks: Vec::new(),
            ping_sent: Default::default(),
            settings_sent: Default::default(),
            timeout_callback: 0,
            turnloop_conn: 0,
        });

        // Both schemes go on the loop. That removed **two** private
        // `current_thread` tokio runtimes — one built here per session, one built
        // in `start_client_request` per request (perry#10327) — and makes
        // concurrent `session.request()` calls real multiplexed streams instead of
        // a race for a single `h2::client::SendRequest`.
        //
        // `https://` kept the `h2` path only for want of a public TLS client
        // installer on a turnloop socket, and `perry_ext_net::turnloop_tls_io`
        // grew one (`install_client_session`), so `connect_client` installs a real
        // client session with `h2` in ALPN. The `h2` path it replaced had never
        // worked for `https://` anyway: `parse_authority` returned port 80 for
        // every scheme and the connect opened a CLEARTEXT socket, so the HTTP/2
        // preface went to a TLS listener and the peer answered
        // `InvalidContentType`.
        if crate::server::turnloop_h2::enabled() {
            // Each option read can collect and move the options object.
            let roots = perry_ffi::TransientRootScope::enter();
            let options = roots.root_nanbox(options_f64);
            let tls = secure.then(|| crate::server::turnloop_h2::ClientTls {
                servername: client_servername(options.get()).unwrap_or_else(|| host.clone()),
                verify: client_reject_unauthorized(options.get()),
                ca: client_ca_material(options.get()),
            });
            if let Some(conn_id) =
                crate::server::turnloop_h2::connect_client(session_handle, &host, port, tls)
            {
                bind_turnloop_session(session_handle, conn_id);
                return session_handle;
            }
        }

        decline_client_session(session_handle);
        session_handle
    }
}

/// The message a session gets when there is no transport for it.
pub(crate) const NO_LOOP_MESSAGE: &str =
    "no event loop on this thread: http2.connect needs a turnloop agent";

/// No loop is reachable from this thread, so there is no transport.
///
/// Since turnloop P9 gave every JS agent a loop, that leaves a second thread
/// acting for an agent another thread already owns (a host pump thread;
/// Android's UI thread for `perry-native`), and a host where `Loop::new`
/// failed.
///
/// The `h2` client that used to stand here is gone rather than kept. It built a
/// private `current_thread` runtime per session and a *second* one per request;
/// it ignored `secure` entirely, so `https://` got a CLEARTEXT socket and an
/// HTTP/2 preface sent at a TLS listener; and nothing exercised it. Saying so
/// on `'error'` is the `perry-ext-ws` rule — a real narrowing, written down in
/// `changelog.d/`, rather than a fallback nobody runs.
pub(crate) fn decline_client_session(session_handle: i64) {
    if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
        session.connecting = false;
        session.mark_closed();
    }
    push_h2_event(Http2PendingEvent::ClientError {
        handle: session_handle,
        message: NO_LOOP_MESSAGE.to_string(),
        code: None,
    });
    push_h2_event(Http2PendingEvent::ClientClose { session_handle });
}

/// `options.rejectUnauthorized` for `http2.connect`, defaulting to Node's own
/// `true`.
///
/// `options` may not be an object at all: `http2.connect(authority, listener)`
/// puts the callback in this argument, and a lookup on a function answers
/// `undefined` — which is the same as "unset", so no special case is needed.
unsafe fn client_reject_unauthorized(options: f64) -> bool {
    let value = perry_ffi::object_field_by_name(
        JsValue::from_bits(options.to_bits()),
        "rejectUnauthorized",
    );
    if value.is_undefined() || value.is_null() {
        return true;
    }
    value.to_bool()
}

/// `options.servername`: the name sent as SNI and verified against the
/// certificate in place of the authority's host. Anything but a non-empty
/// string falls back to the host.
unsafe fn client_servername(options: f64) -> Option<String> {
    let value =
        perry_ffi::object_field_by_name(JsValue::from_bits(options.to_bits()), "servername");
    if !value.is_any_string() {
        return None;
    }
    jsvalue_to_owned_string(f64::from_bits(value.bits())).filter(|name| !name.is_empty())
}

/// `options.ca` — a PEM string, a Buffer, or an array of either.
///
/// Node's `ca` REPLACES the platform roots rather than adding to them, so an
/// absent option has to stay an empty list here and mean "keep the defaults"
/// downstream; returning a single empty blob would trust nothing.
unsafe fn client_ca_material(options: f64) -> Vec<Vec<u8>> {
    unsafe {
        let value = perry_ffi::object_field_by_name(JsValue::from_bits(options.to_bits()), "ca");
        if value.is_undefined() || value.is_null() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let array = value.as_pointer::<perry_ffi::ArrayHeader>();
        if !array.is_null() && is_js_array(value) {
            let len = perry_ffi::js_array_length(array);
            for index in 0..len {
                out.push(pem_bytes(perry_ffi::js_array_get(array, index)));
            }
            return out;
        }
        out.push(pem_bytes(value));
        out
    }
}

unsafe fn is_js_array(value: JsValue) -> bool {
    unsafe {
        unsafe extern "C" {
            fn js_array_is_array(value: f64) -> f64;
        }
        JsValue::from_bits(js_array_is_array(f64::from_bits(value.bits())).to_bits()).to_bool()
    }
}

/// One PEM blob, from a string or a Buffer; any other value is an empty blob, so
/// a bad `ca` trusts nothing rather than falling back to the platform roots.
///
/// The Buffer read goes through the **canonical runtime registry**: this crate
/// is a separately linked archive and cannot see a Buffer the program runtime
/// allocated, which is exactly what `fs.readFileSync` returns.
unsafe fn pem_bytes(value: JsValue) -> Vec<u8> {
    // `jsvalue_to_owned_string` answers an object with its JSON, not its bytes.
    if value.is_any_string() {
        return jsvalue_to_owned_string(f64::from_bits(value.bits()))
            .unwrap_or_default()
            .into_bytes();
    }
    perry_ffi::bytes::no_gc(|scope| perry_ffi::bytes::borrow(value, scope).map(<[u8]>::to_vec))
        .unwrap_or_default()
}

/// `(host, port, host:port)` for an `http2.connect` authority.
///
/// The default port follows the SCHEME. It used to be 80 unconditionally, which
/// is why `http2.connect('https://example.com')` opened a cleartext socket to
/// port 80 — the failure the h2c lane recorded as
/// `received corrupt message of type InvalidContentType`.
pub(crate) fn parse_authority(authority: &str) -> (String, u16, String) {
    let default_port = if authority.starts_with("https://") {
        443
    } else {
        80
    };
    let without_scheme = authority
        .strip_prefix("http://")
        .or_else(|| authority.strip_prefix("https://"))
        .unwrap_or(authority);
    let host_port = without_scheme.split('/').next().unwrap_or(without_scheme);
    if let Some(rest) = host_port.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            let host = rest[..end].to_string();
            let port = rest[end + 1..]
                .strip_prefix(':')
                .and_then(|p| p.parse::<u16>().ok())
                .unwrap_or(default_port);
            return (host, port, host_port.to_string());
        }
    }
    let mut parts = host_port.rsplitn(2, ':');
    let maybe_port = parts.next().unwrap_or("");
    let maybe_host = parts.next();
    if let (Some(host), Ok(port)) = (maybe_host, maybe_port.parse::<u16>()) {
        (host.to_string(), port, host_port.to_string())
    } else {
        (host_port.to_string(), default_port, host_port.to_string())
    }
}

pub(crate) fn parse_headers_object(value: f64) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let v = JsValue::from_bits(value.to_bits());
    if !v.is_pointer() {
        return out;
    }
    let Some(json) = perry_ffi::json_stringify(v) else {
        return out;
    };
    let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&json) else {
        return out;
    };
    let Some(obj) = parsed.as_object() else {
        return out;
    };
    for (key, value) in obj {
        let value = value
            .as_str()
            .map(|s| s.to_string())
            .unwrap_or_else(|| value.to_string().trim_matches('"').to_string());
        out.insert(key.to_ascii_lowercase(), value);
    }
    out
}

/// The HEADERS block for `session.request(headers)` on the turnloop path.
///
/// RFC 9113 §8.3 is strict about this in a way the `h2` path never had to be,
/// because `h2` built the block from a `Request` object: pseudo-headers come
/// first and in no particular order among themselves but **before** every
/// regular field, every name is lowercase, and `:method` / `:scheme` / `:path`
/// are mandatory. `turnloop_http::http2::validate_headers` rejects a block that
/// breaks any of it — as a connection error — so the defaults Node applies are
/// applied here rather than left to the caller.
fn client_request_headers(stream_handle: i64, session_handle: i64) -> Vec<(String, String)> {
    let requested = get_handle::<Http2StreamHandle>(stream_handle)
        .map(|stream| stream.request_headers.clone())
        .unwrap_or_default();
    let authority = get_handle::<Http2SessionHandle>(session_handle)
        .map(|session| session.authority.clone())
        .unwrap_or_default();
    let pick = |name: &str, fallback: &str| {
        requested
            .get(name)
            .filter(|value| !value.is_empty())
            .cloned()
            .unwrap_or_else(|| fallback.to_string())
    };
    let mut out = vec![
        (":method".to_string(), pick(":method", "GET")),
        (":scheme".to_string(), pick(":scheme", "http")),
        (":path".to_string(), pick(":path", "/")),
    ];
    let authority = pick(":authority", &authority);
    if !authority.is_empty() {
        out.push((":authority".to_string(), authority));
    }
    let mut regular: Vec<(String, String)> = requested
        .iter()
        .filter(|(name, _)| !name.starts_with(':'))
        .map(|(name, value)| (name.to_ascii_lowercase(), value.clone()))
        .collect();
    // `request_headers` is a `HashMap`, so its iteration order is not stable
    // across runs and an unordered header block would make every byte-for-byte
    // parity comparison flaky.
    regular.sort();
    out.extend(regular);
    out
}

/// Node's `options.endStream` for `session.request(headers, options)`: unset,
/// it is true for the methods without a payload (`isPayloadMeaningless`).
pub(crate) fn client_request_ends_stream(
    request_headers: &HashMap<String, String>,
    options: f64,
) -> bool {
    let explicit =
        perry_ffi::object_field_by_name(JsValue::from_bits(options.to_bits()), "endStream");
    if explicit.is_bool() {
        return explicit.to_bool();
    }
    let method = request_headers
        .get(":method")
        .map(String::as_str)
        .unwrap_or("GET");
    matches!(
        method,
        "GET" | "HEAD" | "DELETE" | "OPTIONS" | "CONNECT" | "TRACE"
    )
}

pub(crate) fn start_client_request(stream_handle: i64, body: Vec<u8>) {
    match get_handle_mut::<Http2StreamHandle>(stream_handle) {
        Some(stream) if stream.request_started => {
            if !body.is_empty() {
                super::queue_turnloop_stream_error(stream_handle, "ERR_STREAM_WRITE_AFTER_END");
            }
            return;
        }
        Some(stream) => stream.request_started = true,
        None => {}
    }
    // On turnloop the stream opens on this thread, on the session's existing
    // connection. No runtime, no thread, no `SendRequest` to race for.
    if let Some((session_handle, conn_id)) = get_handle::<Http2StreamHandle>(stream_handle)
        .map(|stream| stream.session_handle)
        // A destroyed session's connection takes no new stream.
        .filter(|&session| !get_handle::<Http2SessionHandle>(session).is_some_and(|s| s.destroyed))
        .and_then(|session| super::turnloop_conn_of_session(session).map(|conn| (session, conn)))
    {
        let headers = client_request_headers(stream_handle, session_handle);
        crate::server::turnloop_h2::stream::request(conn_id, stream_handle, headers, body);
        return;
    }
    // The session is not on turnloop, so it never connected:
    // `js_node_http2_connect` already errored it. The `h2` `SendRequest` that
    // used to be reached here — through a *second* private `current_thread`
    // runtime, one per request — is gone with it, so say the same thing on the
    // stream rather than hanging.
    push_h2_event(Http2PendingEvent::ClientError {
        handle: stream_handle,
        message: "HTTP/2 session is not connected".to_string(),
        code: None,
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// `http2.connect(url, { ca: fs.readFileSync(path) })` hands over a Buffer,
    /// and its bytes are the PEM, not the Buffer's JSON.
    #[test]
    fn a_buffer_ca_yields_its_bytes() {
        let pem = b"-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n";
        let value = JsValue::from_object_ptr(perry_ffi::alloc_buffer(pem));
        assert!(
            !value.is_any_string(),
            "fixture must be a Buffer, not a string"
        );
        assert_eq!(unsafe { pem_bytes(value) }, pem.to_vec());
    }

    /// An empty Buffer or a non-PEM value stays an empty blob: an explicit
    /// `ca` never falls back to the platform roots.
    #[test]
    fn an_empty_or_invalid_ca_trusts_nothing() {
        let empty = JsValue::from_object_ptr(perry_ffi::alloc_buffer(&[]));
        assert_eq!(unsafe { pem_bytes(empty) }, Vec::<u8>::new());
        assert_eq!(
            unsafe { pem_bytes(JsValue::from_bits(1.0f64.to_bits())) },
            Vec::<u8>::new()
        );
    }

    /// The events queued for one handle, without draining the global queue —
    /// these tests run in the same process as every other test in this crate
    /// and must not consume each other's events.
    fn errors_for(handle: i64) -> Vec<String> {
        let events = H2_PENDING_EVENTS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        events
            .iter()
            .filter_map(|event| match event {
                Http2PendingEvent::ClientError {
                    handle: h, message, ..
                } if *h == handle => Some(message.clone()),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn client_session(turnloop_conn: i64) -> Http2SessionHandle {
        Http2SessionHandle {
            activity_count: crate::server::server::activity::new_session_count(true),
            socket_value: f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits()),
            socket_incarnation: None,
            owner_agent: perry_ffi::agent_post::current_agent(),
            server_handle: 0,
            connection_port: 0,
            session_event_emitted: false,
            connect_event_emitted: false,
            session_type: 1,
            connected: false,
            encrypted: true,
            alpn_protocol: "h2c".to_string(),
            connecting: true,
            closed: false,
            destroyed: false,
            pending_settings_ack: false,
            authority: "example.invalid:443".to_string(),
            local_settings: Http2SettingsState::default(),
            remote_settings: Http2SettingsState::default(),
            local_window_size: 65_535,
            listeners: HashMap::new(),
            close_callbacks: Vec::new(),
            close_emitted: false,
            pending_callbacks: Vec::new(),
            ping_sent: Default::default(),
            settings_sent: Default::default(),
            timeout_callback: 0,
            turnloop_conn,
        }
    }

    /// `http2.connect('https://…')` may speak HTTP/2 only if the server selects
    /// `h2`, so the offer is the whole point of having a client installer. It
    /// must be `h2` ALONE: with `http/1.1` in the list a server could select it
    /// and leave the connection holding a protocol this path cannot speak.
    #[test]
    fn the_https_client_offers_h2_and_only_h2() {
        assert_eq!(
            crate::server::turnloop_h2::conn::client_alpn(),
            vec![b"h2".to_vec()]
        );
    }

    /// The subject assertion for everything below: turnloop is genuinely the
    /// HTTP/2 client transport in this binary.
    ///
    /// `turnloop_net::sink_installed` exists so a "turnloop carried this" claim
    /// cannot pass with nothing listening. Asking `enabled()` also *performs*
    /// the registration, so the two are asked in that order.
    ///
    /// This is not decoration. It was written expecting the opposite — that a
    /// cargo-test thread owns no loop — and failed, which is how the decline
    /// tests below came to assert their fixtures rather than the environment.
    ///
    /// Asked on a thread of an agent this test mints (#11597). A libtest
    /// thread acts for the PRIMARY agent, whose one route slot belongs to
    /// whichever test thread asked first, for as long as that thread lives,
    /// so asking from one here answered no whenever another test held it.
    #[test]
    fn turnloop_is_live_as_the_http2_client_transport() {
        let (enabled, sink) = std::thread::spawn(|| {
            let agent = perry_runtime::agent::enter_worker_agent();
            let enabled = crate::server::turnloop_h2::enabled();
            let sink =
                perry_ffi::turnloop_net::sink_installed(crate::server::turnloop_h2::SUBSYSTEM);
            perry_runtime::agent::retire_agent(agent);
            (enabled, sink)
        })
        .join()
        .expect("the asking thread does not panic");
        assert!(
            enabled,
            "a thread that owns its agent's loop does reach it; if that stops \
             being true the two decline tests below are the only HTTP/2 client \
             coverage left and must be re-read"
        );
        assert!(
            sink,
            "enabled() answered yes with no completion sink installed"
        );
    }

    /// A client session with no transport is ERRORED, not left connecting.
    ///
    /// This is what stands where the `h2` fallback stood, so the thing worth
    /// pinning is that the session does not sit in `connecting` forever.
    #[test]
    fn a_session_with_no_loop_is_errored_rather_than_left_connecting() {
        let handle = register_handle(client_session(0));
        assert!(
            get_handle::<Http2SessionHandle>(handle)
                .map(|s| s.connecting)
                .unwrap_or(false),
            "fixture must start connecting, or the assertion below is vacuous"
        );
        assert!(errors_for(handle).is_empty());

        decline_client_session(handle);

        let session = get_handle::<Http2SessionHandle>(handle).expect("session");
        assert!(
            !session.connecting,
            "a declined session must stop connecting"
        );
        assert!(session.closed && session.destroyed);
        assert_eq!(errors_for(handle), vec![NO_LOOP_MESSAGE.to_string()]);
    }

    /// A server session's transport finishing queues no `'close'` and does
    /// not destroy it: both belong to its socket's `'close'`, so the event
    /// runs in the close-callbacks phase, once.
    #[test]
    fn a_server_session_waits_for_its_socket_to_close() {
        let mut server = client_session(0);
        server.session_type = 0;
        let handle = register_handle(server);
        crate::server::http2_server::mark_turnloop_session_closed(handle);
        let session = get_handle::<Http2SessionHandle>(handle).expect("session");
        assert!(!session.closed && !session.destroyed);
        let events = H2_PENDING_EVENTS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        assert!(!events.iter().any(|event| matches!(
            event,
            Http2PendingEvent::ClientClose { session_handle, .. } if *session_handle == handle
        )));
    }

    extern "C" fn count_call(
        closure: *const perry_ffi::RawClosureHeader,
        _: perry_ffi::JsThis,
    ) -> f64 {
        unsafe {
            let count = perry_ffi::closure_capture_f64(closure, 0);
            perry_ffi::set_closure_capture_f64(closure as *mut _, 0, count + 1.0);
        }
        0.0
    }

    static COUNT_CALL: perry_ffi::JsFunctionInfo =
        perry_ffi::JsFunctionInfo::of(count_call as perry_ffi::JsBody0);

    /// A session emits `'close'` once, however many paths owe it (a
    /// `close()` then a `destroy()` with no transport, or a `destroy()` from
    /// an `'error'` listener while the transport's close is pending). A
    /// `close(cb)` callback is removed from the listeners before it runs.
    #[test]
    fn a_session_emits_close_once() {
        let scope = perry_ffi::TransientRootScope::enter();
        let counter = || {
            let closure = scope.root_addr(perry_ffi::alloc_closure(&COUNT_CALL, 1) as i64);
            unsafe { perry_ffi::set_closure_capture_f64(closure.get() as *mut _, 0, 0.0) };
            closure
        };
        let (listener, once) = (counter(), counter());
        let handle = register_handle(client_session(0));
        if let Some(session) = get_handle_mut::<Http2SessionHandle>(handle) {
            session
                .listeners
                .insert("close".into(), vec![listener.get(), once.get()]);
            session.close_callbacks.push(once.get());
        }
        crate::server::http2_server::pump::emit_close_listeners(handle);
        crate::server::http2_server::pump::emit_close_listeners(handle);
        let calls = |closure: i64| unsafe {
            perry_ffi::closure_capture_f64(closure as *const perry_ffi::RawClosureHeader, 0)
        };
        assert_eq!((calls(listener.get()), calls(once.get())), (1.0, 1.0));
        let session = get_handle::<Http2SessionHandle>(handle).expect("session");
        assert_eq!(session.listeners["close"], vec![listener.get()]);
        assert!(session.close_callbacks.is_empty() && session.destroyed);
    }

    /// A `close(cb)` removes only its own entry, the last registered: the
    /// same function added earlier with `on('close', cb)` stays, in order.
    #[test]
    fn a_close_callback_removes_only_its_own_listener() {
        let mut session = client_session(0);
        let (shared, other) = (i64::MAX - 15_530, i64::MAX - 15_531);
        session
            .listeners
            .insert("close".into(), vec![shared, other, shared]);
        session.close_callbacks.push(shared);
        assert_eq!(session.take_close_listeners(), [shared, other, shared]);
        assert_eq!(session.listeners["close"], [shared, other]);
        assert!(session.close_callbacks.is_empty());
    }

    /// A failed TLS handshake reaches the session's `'error'` as Node's
    /// `Error`: the cause code becomes `.code`, not part of a bare string.
    #[test]
    fn a_tls_failure_errors_the_session_with_its_code() {
        let handle = register_handle(client_session(0));
        crate::server::http2_server::queue_turnloop_session_tls_error(
            handle,
            "DEPTH_ZERO_SELF_SIGNED_CERT: invalid peer certificate: UnknownIssuer",
        );
        let events = H2_PENDING_EVENTS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let queued: Vec<(String, Option<String>)> = events
            .iter()
            .filter_map(|event| match event {
                Http2PendingEvent::ClientError {
                    handle: h,
                    message,
                    code,
                } if *h == handle => Some((message.clone(), code.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            queued,
            vec![(
                "invalid peer certificate: UnknownIssuer".to_string(),
                Some("DEPTH_ZERO_SELF_SIGNED_CERT".to_string())
            )]
        );
    }

    /// A request cancelled before its stream opened gets Node's
    /// `ERR_HTTP2_STREAM_CANCEL`, naming the session's failure, and is closed.
    #[test]
    fn a_cancelled_pending_request_errors_with_the_cancel_code() {
        let session_handle = register_handle(client_session(0));
        let stream_handle = register_handle(Http2StreamHandle {
            session_handle,
            id: 0,
            pending: true,
            closed: false,
            destroyed: false,
            aborted: false,
            rst_code: 0,
            headers_sent: false,
            sent_headers: Vec::new(),
            request_headers: HashMap::new(),
            listeners: HashMap::new(),
            encoding: None,
            response_status: 0,
            response_headers: Vec::new(),
            turnloop_conn: 0,
            turnloop_responded: false,
            request_started: true,
            close_queued: false,
        });
        crate::server::http2_server::queue_turnloop_stream_cancel(stream_handle, "ECONNREFUSED");
        let events = H2_PENDING_EVENTS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let queued: Vec<(String, Option<String>)> = events
            .iter()
            .filter_map(|event| match event {
                Http2PendingEvent::ClientError {
                    handle: h,
                    message,
                    code,
                } if *h == stream_handle => Some((message.clone(), code.clone())),
                _ => None,
            })
            .collect();
        drop(events);
        assert_eq!(
            queued,
            vec![(
                "The pending stream has been canceled (caused by: ECONNREFUSED)".to_string(),
                Some("ERR_HTTP2_STREAM_CANCEL".to_string())
            )]
        );
        assert!(get_handle::<Http2StreamHandle>(stream_handle).is_some_and(|s| s.closed));
        assert_eq!(
            events_for(stream_handle),
            vec!["error", "close"],
            "Node emits the cancelled stream's 'close' after its 'error'"
        );
    }

    /// The kinds of the events queued for one stream, in order.
    fn events_for(stream_handle: i64) -> Vec<&'static str> {
        let events = H2_PENDING_EVENTS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        events
            .iter()
            .filter_map(|event| match event {
                Http2PendingEvent::ClientData {
                    stream_handle: h, ..
                } if *h == stream_handle => Some("data"),
                Http2PendingEvent::ClientEnd { stream_handle: h } if *h == stream_handle => {
                    Some("end")
                }
                Http2PendingEvent::ClientStreamClose { stream_handle: h }
                    if *h == stream_handle =>
                {
                    Some("close")
                }
                Http2PendingEvent::ClientError { handle: h, .. } if *h == stream_handle => {
                    Some("error")
                }
                _ => None,
            })
            .collect()
    }

    fn stream_of(session_handle: i64) -> i64 {
        register_handle(Http2StreamHandle {
            session_handle,
            id: 1,
            pending: false,
            closed: false,
            destroyed: false,
            aborted: false,
            rst_code: 0,
            headers_sent: true,
            sent_headers: Vec::new(),
            request_headers: HashMap::new(),
            listeners: HashMap::new(),
            encoding: None,
            response_status: 200,
            response_headers: Vec::new(),
            turnloop_conn: 0,
            turnloop_responded: false,
            request_started: true,
            close_queued: false,
        })
    }

    /// A client stream whose response completed emits `'close'` after `'end'`,
    /// and only once however many times the transport retires it.
    #[test]
    fn a_completed_client_stream_closes_once_after_end() {
        let stream_handle = stream_of(register_handle(client_session(0)));
        crate::server::http2_server::queue_turnloop_client_body(
            stream_handle,
            b"ok".to_vec(),
            Vec::new(),
        );
        crate::server::http2_server::mark_turnloop_stream_closed(stream_handle);
        crate::server::http2_server::mark_turnloop_stream_closed(stream_handle);
        assert_eq!(events_for(stream_handle), vec!["data", "end", "close"]);
    }

    /// A server stream's `'close'` is not queued on this path.
    #[test]
    fn a_server_stream_queues_no_client_close() {
        let mut session = client_session(0);
        session.session_type = 0;
        let stream_handle = stream_of(register_handle(session));
        crate::server::http2_server::mark_turnloop_stream_closed(stream_handle);
        assert!(events_for(stream_handle).is_empty());
    }

    /// The per-request half of the deleted `h2` fallback: `session.request()` on
    /// a session that is not on turnloop used to build a SECOND private
    /// `current_thread` runtime and take an `h2::client::SendRequest`. With that
    /// gone the stream must be errored, not silently dropped — a dropped one
    /// hangs the program, which is the failure mode a deleted fallback is most
    /// likely to introduce.
    #[test]
    fn a_request_on_a_transportless_session_errors_its_stream() {
        let session_handle = register_handle(client_session(0));
        let stream_handle = register_handle(Http2StreamHandle {
            session_handle,
            id: 0,
            pending: true,
            closed: false,
            destroyed: false,
            aborted: false,
            rst_code: 0,
            headers_sent: false,
            sent_headers: Vec::new(),
            request_headers: HashMap::new(),
            listeners: HashMap::new(),
            encoding: None,
            response_status: 0,
            response_headers: Vec::new(),
            turnloop_conn: 0,
            turnloop_responded: false,
            request_started: false,
            close_queued: false,
        });
        assert!(
            super::super::turnloop_conn_of_session(session_handle).is_none(),
            "fixture must start with no turnloop connection, or the assertion below is vacuous"
        );

        start_client_request(stream_handle, Vec::new());

        assert_eq!(
            errors_for(stream_handle),
            vec!["HTTP/2 session is not connected".to_string()]
        );
    }

    /// `session.request()` for a bodyless method sends its request without an
    /// `end()` from the caller, as Node's default `endStream` does (#14681),
    /// and the caller's later `end()` does not open a second stream.
    ///
    /// The transportless session makes "the request was started" observable:
    /// every start errors the stream, so the count of errors is the count of
    /// starts.
    #[test]
    fn a_bodyless_request_starts_without_end_and_only_once() {
        let session_handle = register_handle(client_session(0));
        let method = b"request";
        // No headers object: `:method` defaults to GET.
        let stream_value = unsafe {
            super::super::dispatch::js_ext_http2_session_dispatch_method(
                session_handle,
                method.as_ptr(),
                method.len(),
                std::ptr::null(),
                0,
            )
        };
        let stream_value = JsValue::from_bits(stream_value.to_bits());
        assert!(
            stream_value.is_handle(),
            "request() must answer a stream handle"
        );
        let stream_handle = (stream_value.bits() & 0x0000_FFFF_FFFF_FFFF) as i64;
        assert!(
            get_handle::<Http2StreamHandle>(stream_handle).is_some(),
            "fixture must yield a stream handle, or the assertions below are vacuous"
        );
        assert_eq!(
            errors_for(stream_handle),
            vec!["HTTP/2 session is not connected".to_string()],
            "a GET must start at request(), before any end()"
        );

        let end = b"end";
        unsafe {
            super::super::dispatch::js_ext_http2_stream_dispatch_method(
                stream_handle,
                end.as_ptr(),
                end.len(),
                std::ptr::null(),
                0,
            );
        }
        assert_eq!(
            errors_for(stream_handle).len(),
            1,
            "end() after an endStream request must not start it again"
        );

        start_client_request(stream_handle, b"payload".to_vec());
        assert_eq!(
            errors_for(stream_handle).last().map(String::as_str),
            Some("ERR_STREAM_WRITE_AFTER_END"),
            "data after an ended request is reported, not dropped"
        );
    }

    #[test]
    fn only_bodyless_methods_end_the_stream_by_default() {
        let undefined = f64::from_bits(JsValue::UNDEFINED.bits());
        let with_method =
            |method: &str| HashMap::from([(":method".to_string(), method.to_string())]);
        assert!(client_request_ends_stream(&HashMap::new(), undefined));
        for method in ["GET", "HEAD", "DELETE", "OPTIONS", "CONNECT", "TRACE"] {
            assert!(
                client_request_ends_stream(&with_method(method), undefined),
                "{method}"
            );
        }
        for method in ["POST", "PUT", "PATCH"] {
            assert!(
                !client_request_ends_stream(&with_method(method), undefined),
                "{method}"
            );
        }
    }
}
