//! Session/server registration, connect-ordering machinery, and the
//! client `connect()` + outbound-request path.

use super::*;

use perry_ffi::{
    JsValue, get_handle, get_handle_mut, iter_handle_ids_of, iter_handles_of, register_handle,
};

use crate::server::ensure_gc_scanner_registered;
use crate::server::http2_session_settings::Http2SettingsState;
use crate::server::turnloop_h2::ClientOptions;
use crate::server::turnloop_h2::budget::SettingsEntries;
use crate::server::turnloop_h2::conn::advertised_settings;
use crate::server::types::jsvalue_to_owned_string;

use turnloop_http::http2::Role;

/// Node's `closeAllSessions`: each session ends once its streams have. One
/// whose client is still in the TLS handshake is not a session yet.
pub(crate) fn mark_server_sessions_closed(server_handle: i64) {
    use crate::server::turnloop_h2::{conn, stream, target::Target};
    let mut sessions = Vec::new();
    iter_handle_ids_of::<Http2SessionHandle, _>(|id| {
        if get_handle::<Http2SessionHandle>(id).is_some_and(|session| {
            session.owner_agent == perry_ffi::agent_post::current_agent()
                && session.server_handle == server_handle
                && session.session_type == 0
                && !session.closed
                && !session.destroyed
        }) {
            sessions.push(id);
        }
    });
    for session in sessions {
        let target = Target::Session(session);
        if conn::peek(target, |conn| conn.handshaking) != Some(false) {
            continue;
        }
        if let Some(session) = get_handle_mut::<Http2SessionHandle>(session) {
            session.closed = true;
        }
        stream::session_close(target);
    }
}

/// `session.destroy([error[, code]])`. A code alone brings its own error, and
/// an error alone is an internal one. `undefined` is the default of `error`, a
/// zero code, and so drops `code`; `null` does not.
pub(super) fn destroy_with(handle: i64, args: &[f64]) {
    let given = args.first().copied();
    if given.is_none_or(|error| error.to_bits() == TAG_UNDEFINED) {
        return destroy(handle, None, 0, 0);
    }
    let given = given.filter(|error| !super::controls::is_nullish(*error));
    let code = args.get(1).and_then(|code| numeric_value(*code));
    let (error, code) = match given.map(|error| (error, numeric_value(error))) {
        Some((_, Some(code))) => {
            let code = code as u32;
            ((code != 0).then(|| code_error(code)), code)
        }
        Some((error, None)) => (Some(error), code.map_or(2, |code| code as u32)),
        None => (None, code.map_or(0, |code| code as u32)),
    };
    destroy(handle, error, code, code);
}

/// Node's error of a session that ends with `code`.
pub(super) fn code_error(code: u32) -> f64 {
    let message = format!("Session closed with error code {code}");
    super::server_stream::stream_error(&message, "ERR_HTTP2_SESSION_ERROR")
}

impl Http2SessionHandle {
    /// The code of the peer's GOAWAY, until an error replaces it.
    pub(super) fn goaway_code(&self) -> Option<f64> {
        numeric_value(self.destroy_error)
    }
}

/// The GOAWAY of the peer had `code`. The program can have destroyed the
/// session since, but a socket that failed since does not change its error.
pub(super) fn destroy_by_peer(handle: i64, code: f64) {
    let session = get_handle::<Http2SessionHandle>(handle);
    if session.is_some_and(|session| session.goaway_code() == Some(code)) {
        settle(handle, Some(code_error(code as u32)), code as u32, 0);
    }
}

/// Destroy a session: its streams end with `error` and `code`, its peer gets a
/// GOAWAY with `peer_code`, and `error` comes before its `'close'`.
pub(super) fn destroy(handle: i64, error: Option<f64>, code: u32, peer_code: u32) {
    let session = get_handle::<Http2SessionHandle>(handle);
    if session.is_some_and(|session| !session.destroyed) {
        settle(handle, error, code, peer_code);
    }
}

fn settle(handle: i64, error: Option<f64>, code: u32, peer_code: u32) {
    let turnloop = super::turnloop_conn_of_session(handle);
    let Some(session) = get_handle_mut::<Http2SessionHandle>(handle) else {
        return;
    };
    session.mark_destroyed();
    session.destroy_error = error.unwrap_or(f64::from_bits(TAG_UNDEFINED));
    destroy_streams(handle, error, Some(code), false);
    match turnloop {
        Some(conn) => crate::server::turnloop_h2::control::session_destroy(conn, peer_code),
        None => push_h2_event(Http2PendingEvent::ClientClose {
            session_handle: handle,
        }),
    }
}

/// Destroy the streams of a session before the call returns. `over` is for a
/// session that ended without `destroy()`.
pub(super) fn destroy_streams(session: i64, error: Option<f64>, code: Option<u32>, over: bool) {
    let scope = perry_ffi::TransientRootScope::enter();
    let error = scope.root_nanbox(error.unwrap_or(f64::from_bits(TAG_UNDEFINED)));
    let mut streams = Vec::new();
    iter_handle_ids_of::<Http2StreamHandle, _>(|id| {
        if let Some(stream) = get_handle::<Http2StreamHandle>(id)
            .filter(|stream| stream.session_handle == session && stream.exchange.is_some())
        {
            streams.push((stream.id, id));
        }
    });
    streams.sort_unstable();
    for (_, stream) in streams {
        // The refusal of a program can be a number, which is a code.
        let number = numeric_value(error.get()).map(|code| code as u32);
        let error = number.is_none().then_some(error.get());
        let code = code.or(number);
        super::client_stream::destroy_with_session(stream, error, code, over);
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
) -> f64 {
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
        let callback = if listener != 0 {
            listener
        } else {
            closure_arg(Some(options_f64))
        };
        // Reading the authority or an option can collect and move the others.
        let roots = perry_ffi::TransientRootScope::enter();
        let callback = roots.root_addr(callback);
        let given = JsValue::from_bits(options_f64.to_bits()).is_pointer()
            && closure_arg(Some(options_f64)) == 0;
        let options = roots.root_nanbox(match given {
            true => options_f64,
            false => f64::from_bits(JsValue::UNDEFINED.bits()),
        });
        let authority = authority_text(authority_f64, options.get());
        let secure = authority.starts_with("https:");
        let (host, port, host_port) = parse_authority(&authority);
        // A bad option throws, so the session does not exist yet.
        let undefined = f64::from_bits(JsValue::UNDEFINED.bits());
        let identity = if secure {
            perry_ext_net::identity_callback(options.get())
        } else {
            None
        };
        let judged = identity.is_some();
        let identity = roots.root_nanbox(identity.unwrap_or(undefined));
        let tls = secure.then(|| crate::server::turnloop_h2::ClientTls {
            servername: client_servername(options.get()).unwrap_or_else(|| host.clone()),
            verify: perry_ext_net::reject_unauthorized(options.get()).unwrap_or(true),
            context: perry_ext_net::ClientContext::read(options.get()),
            custom_identity: judged,
        });
        // Node's TLS client does not read it.
        let list = (!secure).then(|| perry_ext_net::block_list::option(options.get()));
        let list = list.flatten().map(|list| roots.root_nanbox(list));
        let most_origins = super::origin_frames::most_origins(options.get());
        let (settings, settings_error) = given_settings(options.get());
        let settings_error = roots.root_nanbox(settings_error);
        let most = perry_ffi::object_field_by_name(
            JsValue::from_bits(options.get().to_bits()),
            "maxSettings",
        );
        let entries = match most.is_number() {
            true => SettingsEntries::new(most.to_number()),
            false => SettingsEntries::default(),
        };
        let single_family = perry_ext_net::single_family(options.get());
        let server_name = tls.as_ref().map_or("", |tls| tls.servername.as_str());
        let origins = super::origin_frames::OriginSet::of_client(server_name, most_origins);
        let local_server_handle = h2_listening_server_for_authority(&host_port).unwrap_or(0);
        let session_handle = register_handle(Http2SessionHandle {
            activity_count: crate::server::http_server::activity::new_session_count(true),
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
            local_settings: advertised_settings(&settings, Role::Client),
            remote_settings: Http2SettingsState::default(),
            object: f64::from_bits(TAG_UNDEFINED),
            close_emitted: false,
            ping_sent: Default::default(),
            settings_sent: Default::default(),
            server_timeout: false,
            closes_last: false,
            identity_callback: closure_arg(Some(identity.get())),
            turnloop_conn: 0,
            destroy_error: f64::from_bits(TAG_UNDEFINED),
            block_list: list.map_or(undefined, |list| list.get()),
            settings_error: settings_error.get(),
            origins,
            goaway: [0.0; 2],
            socket_proxy: f64::from_bits(TAG_UNDEFINED),
        });

        if callback.get() != 0 {
            emitter::add(session_handle, "connect", callback.get(), true, false);
        }
        let options = ClientOptions {
            tls,
            single_family,
            settings,
            entries,
        };

        // Both schemes go on the loop, so concurrent `session.request()` calls are
        // real multiplexed streams. `connect_client` installs the TLS client session
        // for `https://`, with `h2` in ALPN.
        if crate::server::turnloop_h2::enabled()
            && let Some(conn_id) =
                crate::server::turnloop_h2::connect_client(session_handle, &host, port, options)
        {
            bind_turnloop_session(session_handle, conn_id);
            return object::value(session_handle);
        }

        decline_client_session(session_handle);
        object::value(session_handle)
    }
}

/// The `settings` of the options of a client or a server, and what reading them threw or `undefined`.
pub(super) fn given_settings(options: f64) -> (Http2SettingsState, f64) {
    let mut settings = Http2SettingsState::default();
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let given = perry_ffi::object_field_by_name(JsValue::from_bits(options.to_bits()), "settings");
    if !given.is_pointer() {
        return (settings, undefined);
    }
    let read = perry_ffi::catch_throw(|| {
        settings.apply_value(f64::from_bits(given.bits()));
        undefined
    });
    let error = read.err().unwrap_or(undefined);
    (settings, error)
}

/// What the settings of a client threw.
pub(crate) fn settings_error(session: i64) -> Option<f64> {
    let error = get_handle::<Http2SessionHandle>(session)?.settings_error;
    (error.to_bits() != TAG_UNDEFINED).then_some(error)
}

/// The `message` of a thrown object.
pub(crate) fn message_of(thrown: f64) -> Option<String> {
    if !JsValue::from_bits(thrown.to_bits()).is_pointer() {
        return None;
    }
    // SAFETY: a live object, and nothing allocates before the read.
    let message = unsafe { perry_ffi::runtime_get(thrown, b"message") };
    jsvalue_to_owned_string(message)
}

/// The message a session gets when there is no transport for it.
pub(crate) const NO_LOOP_MESSAGE: &str =
    "no event loop on this thread: http2.connect needs a turnloop agent";

/// No loop is reachable from this thread, so there is no transport.
///
/// Every JS agent has a loop, so this is a second thread acting for an agent
/// another thread already owns (a host pump thread; Android's UI thread for
/// `perry-native`), or a host where `Loop::new` failed. There is no fallback
/// transport: the session reports `'error'`.
pub(crate) fn decline_client_session(session_handle: i64) {
    if let Some(session) = get_handle_mut::<Http2SessionHandle>(session_handle) {
        session.connecting = false;
        session.mark_closed();
    }
    push_h2_event(Http2PendingEvent::ClientError {
        session_handle,
        message: NO_LOOP_MESSAGE.to_string(),
        code: None,
        other_host: None,
    });
    push_h2_event(Http2PendingEvent::ClientClose { session_handle });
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

/// `(host, port, host:port)` for an `http2.connect` authority.
///
/// The default port follows the SCHEME: 443 for `https:`, 80 for `http:`.
/// The URL that `authority` names. Throws for a protocol that is neither of the
/// two that Node opens a socket for.
fn authority_text(authority: f64, options: f64) -> String {
    let scope = perry_ffi::TransientRootScope::enter();
    let options = scope.root_nanbox(options);
    let object = scope.root_nanbox(authority);
    let read = |of: &perry_ffi::TransientRootedNanbox, name: &str| {
        let value = JsValue::from_bits(of.get().to_bits());
        value
            .is_pointer()
            .then(|| perry_ffi::object_field_by_name(value, name))
            .and_then(|value| match value.is_number() {
                true => Some(value.to_number().to_string()),
                false => jsvalue_to_owned_string(f64::from_bits(value.bits())),
            })
            .filter(|text| !text.is_empty())
    };
    let text = jsvalue_to_owned_string(authority);
    let given = match &text {
        Some(text) => scheme_of(text).map(str::to_ascii_lowercase),
        None => read(&object, "protocol"),
    };
    let protocol = given
        .clone()
        .or_else(|| read(&options, "protocol"))
        .unwrap_or_else(|| "https:".to_string());
    if !matches!(protocol.as_str(), "http:" | "https:") {
        perry_ffi::throw_with_code(
            &format!("protocol \"{protocol}\" is unsupported."),
            "ERR_HTTP2_UNSUPPORTED_PROTOCOL",
            perry_ffi::ErrorKind::Error,
        );
    }
    if let Some(text) = text {
        return text;
    }
    let host = read(&object, "hostname")
        .or_else(|| read(&object, "host"))
        .unwrap_or_else(|| "localhost".to_string());
    let host = match host.contains(':') && !host.starts_with('[') {
        true => format!("[{host}]"),
        false => host,
    };
    let default = if given.as_deref() == Some("http:") {
        "80"
    } else {
        "443"
    };
    let port = read(&object, "port").unwrap_or_else(|| default.to_string());
    format!("{protocol}//{host}:{port}")
}

/// The scheme of a URL with its colon.
fn scheme_of(url: &str) -> Option<&str> {
    let end = url.find("://")? + 1;
    Some(&url[..end])
}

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
    if let Some(rest) = host_port.strip_prefix('[')
        && let Some(end) = rest.find(']')
    {
        let host = rest[..end].to_string();
        let port = rest[end + 1..]
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(default_port);
        return (host, port, host_port.to_string());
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The options object of `http2.connect(url, { ca })`.
    fn ca_of(ca: JsValue) -> Option<Vec<Vec<u8>>> {
        let scope = perry_ffi::TransientRootScope::enter();
        let ca = scope.root_nanbox(f64::from_bits(ca.bits()));
        let options = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
        unsafe {
            perry_ffi::runtime_set(options.get(), b"ca", ca.get());
            perry_ext_net::ClientContext::read(options.get()).ca
        }
    }

    /// A Buffer, what `fs.readFileSync` returns, gives its bytes and not its JSON.
    #[test]
    fn a_buffer_ca_yields_its_bytes() {
        let pem = b"-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n";
        let value = JsValue::from_object_ptr(perry_ffi::alloc_buffer(pem));
        assert_eq!(ca_of(value), Some(vec![pem.to_vec()]));
    }

    #[test]
    fn only_a_falsy_ca_keeps_the_platform_roots() {
        for absent in [
            JsValue::UNDEFINED,
            JsValue::NULL,
            JsValue::FALSE,
            JsValue::from_number(0.0),
        ] {
            assert_eq!(ca_of(absent), None);
        }
        let empty = JsValue::from_object_ptr(unsafe { perry_ffi::js_array_alloc(0) });
        assert_eq!(ca_of(empty), Some(Vec::new()));
        let empty = JsValue::from_object_ptr(perry_ffi::alloc_buffer(&[]));
        assert_eq!(ca_of(empty), Some(vec![Vec::new()]));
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
            .filter_map(|(_, event)| match event {
                Http2PendingEvent::ClientError {
                    session_handle: h,
                    message,
                    ..
                } if *h == handle => Some(message.clone()),
                _ => None,
            })
            .collect()
    }

    pub(crate) fn client_session(turnloop_conn: i64) -> Http2SessionHandle {
        Http2SessionHandle {
            activity_count: crate::server::http_server::activity::new_session_count(true),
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
            object: f64::from_bits(TAG_UNDEFINED),
            close_emitted: false,
            ping_sent: Default::default(),
            settings_sent: Default::default(),
            server_timeout: false,
            closes_last: false,
            identity_callback: 0,
            turnloop_conn,
            destroy_error: f64::from_bits(TAG_UNDEFINED),
            block_list: f64::from_bits(TAG_UNDEFINED),
            settings_error: f64::from_bits(TAG_UNDEFINED),
            origins: Default::default(),
            goaway: [0.0; 2],
            socket_proxy: f64::from_bits(TAG_UNDEFINED),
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
        assert!(!events.iter().any(|(_, event)| matches!(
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
    /// an `'error'` listener while the transport's close is pending).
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
        emitter::add(handle, "close", listener.get(), false, false);
        emitter::add(handle, "close", once.get(), true, false);
        crate::server::http2_server::pump::emit_close_listeners(handle);
        crate::server::http2_server::pump::emit_close_listeners(handle);
        let calls = |closure: i64| unsafe {
            perry_ffi::closure_capture_f64(closure as *const perry_ffi::RawClosureHeader, 0)
        };
        assert_eq!((calls(listener.get()), calls(once.get())), (1.0, 1.0));
        let session = get_handle::<Http2SessionHandle>(handle).expect("session");
        assert!(session.destroyed);
        assert_eq!(emitter::listeners_of(handle, "close"), [listener.get()]);
    }

    /// A failed TLS handshake reaches the session's `'error'` as Node's
    /// `Error`: the cause code becomes `.code`, not part of a bare string.
    #[test]
    fn a_tls_failure_errors_the_session_with_its_code() {
        let handle = register_handle(client_session(0));
        crate::server::http2_server::queue_turnloop_session_tls_error(
            handle,
            "DEPTH_ZERO_SELF_SIGNED_CERT: self-signed certificate",
            None,
        );
        let events = H2_PENDING_EVENTS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let queued: Vec<(String, Option<String>)> = events
            .iter()
            .filter_map(|(_, event)| match event {
                Http2PendingEvent::ClientError {
                    session_handle: h,
                    message,
                    code,
                    ..
                } if *h == handle => Some((message.clone(), code.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            queued,
            vec![(
                "self-signed certificate".to_string(),
                Some("DEPTH_ZERO_SELF_SIGNED_CERT".to_string())
            )]
        );
    }
}
