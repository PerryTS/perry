//! HTTP client exchanges run on ordinary net.Socket payloads. Request and
//! Agent app records own the actual objects; their separately owned framing
//! payload contains pure Rust bytes. Socket owns TLS, driver capabilities and
//! deadlines. Upgrade stores the current route without a transfer or retoken.

mod native_client;
mod pool;
mod protocol;
pub(crate) mod proxy;
pub(crate) mod tls;
mod wire;

use crate::agent::{env_proxy, Connection};
use crate::tls_client::TlsOptions;
use crate::{push_event, ClientRequestHandle, PendingHttpEvent};
use perry_ffi::turnloop_net as tl;
use perry_ffi::{Handle, JsValue, TransientRootScope};
pub(crate) use pool::PoolKey;
pub(crate) use protocol::dial_host;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
pub(crate) const SUBSYSTEM: u8 = 6;
const NO_LOOP_CODE: &str = "ENOTSUP";

#[cfg(not(test))]
static ACCEPTED: AtomicU64 = AtomicU64::new(0);
#[cfg(not(test))]
static COMPLETED: AtomicU64 = AtomicU64::new(0);
// Unit fixtures run independent worker agents concurrently and assert exact
// deltas on their own loop thread. Production and integration-test binaries
// retain process-wide telemetry; only unit-test observations are isolated.
#[cfg(test)]
thread_local! {
    static ACCEPTED: AtomicU64 = const { AtomicU64::new(0) };
    static COMPLETED: AtomicU64 = const { AtomicU64::new(0) };
}
static REUSED: AtomicU64 = AtomicU64::new(0);
static HANDSHAKES: AtomicU64 = AtomicU64::new(0);
static TIMED_OUT: AtomicU64 = AtomicU64::new(0);
static RAW_COMPLETED: AtomicU64 = AtomicU64::new(0);
static DEFERRED_FIRED: AtomicU64 = AtomicU64::new(0);

/// Exchanges handed to this module (directly or posted to the loop owner).
pub fn accepted_total() -> u64 {
    #[cfg(not(test))]
    {
        ACCEPTED.load(Ordering::Relaxed)
    }
    #[cfg(test)]
    {
        ACCEPTED.with(|counter| counter.load(Ordering::Relaxed))
    }
}

/// Exchanges whose response was decoded through to its end.
pub fn completed_total() -> u64 {
    #[cfg(not(test))]
    {
        COMPLETED.load(Ordering::Relaxed)
    }
    #[cfg(test)]
    {
        COMPLETED.with(|counter| counter.load(Ordering::Relaxed))
    }
}

/// Exchanges that ran on a pooled (kept-alive) connection.
pub fn reused_total() -> u64 {
    REUSED.load(Ordering::Relaxed)
}

/// TLS handshakes this module completed.
pub fn tls_handshakes_total() -> u64 {
    HANDSHAKES.load(Ordering::Relaxed)
}

/// Exchanges torn down by their deadline.
pub fn timed_out_total() -> u64 {
    TIMED_OUT.load(Ordering::Relaxed)
}

/// Exchanges on caller-supplied Sockets that
/// delivered a response or an upgrade.
pub fn raw_completed_total() -> u64 {
    RAW_COMPLETED.load(Ordering::Relaxed)
}

/// Deferred request timeout callbacks that fired.
pub fn deferred_fired_total() -> u64 {
    DEFERRED_FIRED.load(Ordering::Relaxed)
}

// ── The request ─────────────────────────────────────────────────────────────

/// Which of the four exchange shapes a request is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Streamed response, keep-alive eligible.
    Normal,
    /// `TE: trailers`: the response is buffered so its trailers can be
    /// delivered with it; the connection is closed afterwards.
    Trailers,
    /// `Connection: Upgrade`: a `101` hands the socket to `net`.
    Upgrade,
    /// `Expect: 100-continue`: the head goes out now, the body after the
    /// interim `100`, and `end()` supplies it through [`continue_body`].
    Continue,
}

/// One request, owned, ready to cross to the loop thread.
pub(crate) struct Outbound {
    pub(crate) request_handle: Handle,
    pub(crate) method: String,
    pub(crate) url: url::Url,
    /// The request-target where it is not the path of `url`.
    pub(crate) target: Option<String>,
    pub(crate) headers: HashMap<String, String>,
    pub(crate) body: Vec<u8>,
    pub(crate) timeout_ms: Option<u64>,
    pub(crate) mode: Mode,
    /// The connection may serve another request after this one.
    pub(crate) reuse: bool,
    /// The program opened the connection (`agent::connect`): the exchange runs
    /// on its socket or fails. It never dials and never retries.
    pub(crate) program: bool,
    pub(crate) key: PoolKey,
    /// Set for `https:`.
    pub(crate) tls: Option<tls::TlsPlan>,
    /// Set when `NODE_USE_ENV_PROXY=1` selects a proxy for this URL.
    pub(crate) proxy: Option<url::Url>,
    /// The `CONNECT` target when it is not the URL's: a program's Agent may
    /// change the host it passes to the built-in `createConnection`.
    pub(crate) tunnel: Option<(String, u16)>,
    /// Headers the transport adds after the caller's own (the in-process
    /// HTTPS server's forwarding token).
    pub(crate) extra: Vec<(String, String)>,
    /// Keeps `request_handle` from being reissued while the exchange exists:
    /// a worker's exchange runs on the loop thread, which no trace of the
    /// request's heap sees.
    pub(crate) _request_lease: Option<perry_ffi::NativeRegistrationLease>,
}

impl Outbound {
    /// The host and port a `CONNECT` asks the proxy for.
    fn tunnel_to(&self) -> (&str, u16) {
        self.tunnel
            .as_ref()
            .map_or((&self.key.host, self.key.port), |(host, port)| {
                (host, *port)
            })
    }
}

struct LoopJob(Box<dyn FnOnce() + Send>);

impl perry_ffi::agent_post::AgentJob for LoopJob {
    fn run(self: Box<Self>) {
        (self.0)();
    }
}

fn on_loop(op: impl FnOnce() + Send + 'static) -> bool {
    if available() {
        op();
        return true;
    }
    if !perry_ffi::agent_post::available() {
        return false;
    }
    let mut job = Box::new(LoopJob(Box::new(move || {
        // The owner has registered the sink by definition, but the `Once`
        // must still run on whichever thread first reaches this module.
        let _ = available();
        op();
    })));
    for _ in 0..POST_ATTEMPTS {
        match perry_ffi::agent_post::post_job(job) {
            Ok(()) => return true,
            Err(rejected) if rejected.is_permanent() => return false,
            Err(rejected) => {
                job = rejected.into_job();
                std::thread::yield_now();
            }
        }
    }
    false
}

fn report_no_loop(request_handle: Handle) {
    push_event(PendingHttpEvent::TransportError {
        request_handle,
        message: format!("connect {NO_LOOP_CODE}"),
        code: NO_LOOP_CODE.to_string(),
        syscall: "connect".to_string(),
        errno: tl::errno_for_code(NO_LOOP_CODE) as i64,
        peer: None,
    });
}

// ── Submission (JS thread) ──────────────────────────────────────────────────

/// Everything `dispatch_request_snapshot` knows about a request.
pub(crate) struct Request<'a> {
    pub(crate) request_handle: Handle,
    pub(crate) method: &'a str,
    pub(crate) url: &'a str,
    pub(crate) headers: HashMap<String, String>,
    pub(crate) body: Vec<u8>,
    pub(crate) timeout_ms: Option<u64>,
    pub(crate) agent_handle: Handle,
    pub(crate) tls: &'a TlsOptions,
    pub(crate) continue_mode: bool,
}

/// The shape a request's headers select, using the predicates the three
/// retired bypass modules triggered on.
fn mode_for(headers: &HashMap<String, String>, continue_mode: bool) -> Mode {
    if continue_mode {
        Mode::Continue
    } else if crate::client_upgrade::wants_upgrade(headers) {
        Mode::Upgrade
    } else if wants_trailers(headers) {
        Mode::Trailers
    } else {
        Mode::Normal
    }
}

/// `TE: trailers` as one token of a comma list.
fn wants_trailers(headers: &HashMap<String, String>) -> bool {
    headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("te")
            && value
                .split(',')
                .any(|part| part.trim().eq_ignore_ascii_case("trailers"))
    })
}

/// What a connection must match to carry a request to `url`.
fn pool_key(
    url: &url::Url,
    agent: Handle,
    tls: &TlsOptions,
    proxy: Option<&url::Url>,
) -> Result<PoolKey, String> {
    let https = match url.scheme() {
        "http" => false,
        "https" => true,
        other => return Err(format!("unsupported protocol {other}:")),
    };
    Ok(PoolKey {
        agent,
        https,
        host: protocol::dial_host(url).ok_or_else(|| "missing host".to_string())?,
        port: url
            .port_or_known_default()
            .unwrap_or(if https { 443 } else { 80 }),
        proxy: proxy.map(ToString::to_string),
        tls: if https { tls::identity(tls) } else { 0 },
    })
}

/// Build the owned request. `Err` is the message for a request that cannot be
/// sent at all (an unparseable URL, bad TLS material, an unusable proxy).
fn prepare(mut request: Request<'_>) -> Result<Outbound, String> {
    // The program may have changed the request since its constructor.
    let url = match perry_ffi::get_handle_mut::<ClientRequestHandle>(request.request_handle)
        .and_then(|req| req.surface.parsed_url.take())
        .filter(|url| url.as_str() == request.url)
    {
        Some(url) => url,
        None => url::Url::parse(request.url).map_err(|e| e.to_string())?,
    };
    let (program, pooled) = perry_ffi::get_handle::<ClientRequestHandle>(request.request_handle)
        .map_or((false, None), |req| {
            (
                req.connection != Connection::Native,
                req.agent_active
                    .then(|| f64::from_bits(req.pool_agent_bits)),
            )
        });
    let target = perry_ffi::get_handle::<ClientRequestHandle>(request.request_handle)
        .and_then(|req| req.surface.written_target.clone());
    let scope = TransientRootScope::enter();
    let (proxy, asked) = if program {
        socket_owner(request.request_handle)
            .and_then(env_proxy::dialed)
            .map_or((None, None), |(proxy, asked)| (Some(proxy), asked))
    } else {
        (proxy::proxy_for(&url)?, None)
    };
    let asked = asked.map(|options| scope.root_nanbox(options));
    let key = pool_key(&url, request.agent_handle, request.tls, proxy.as_ref())?;
    let https = key.https;
    let mut tunnel = None;
    let tls = if https {
        // The peer behind the tunnel answers to the options the program gave
        // `createConnection`, which may be stricter than the request's.
        let own = asked.map(|options| unsafe {
            tunnel = env_proxy::target(options.get());
            let mut own = crate::tls_client::parse_tls_options(options.get());
            own.apply_context(options.get());
            perry_ffi::with_handle_mut::<ClientRequestHandle, _, _>(
                request.request_handle,
                |req| req.tls = own.clone(),
            );
            own
        });
        let host = tunnel.as_ref().map_or(&key.host, |(host, _)| host);
        Some(
            tls::plan(own.as_ref().unwrap_or(request.tls), host)?.with_resumption(
                crate::request_agent::resumption(request.request_handle, key.port),
            ),
        )
    } else {
        None
    };
    let mode = mode_for(&request.headers, request.continue_mode);
    let keeps = pooled.is_some_and(crate::agent::connect::keeps_alive);
    let names = |name: &str| name.eq_ignore_ascii_case("connection");
    if !keeps && !request.headers.keys().any(|name| names(name)) {
        request
            .headers
            .insert("Connection".to_string(), "close".to_string());
    }

    // The in-process HTTPS server's forwarding headers, exactly as the reqwest
    // path attached them (`tls_client::register_internal_https_server`).
    let mut extra = Vec::new();
    if https && !program {
        if let Some(token) = crate::tls_client::internal_https_token_for_url(request.url) {
            extra.push(("x-perry-internal-tls-token".to_string(), token));
            if let Some(servername) = request.tls.servername.as_deref() {
                extra.push((
                    "x-perry-tls-servername".to_string(),
                    if servername.is_empty() {
                        "<false>".to_string()
                    } else {
                        servername.to_string()
                    },
                ));
            }
            if let Some(common_name) = request.tls.peer_certificate_cn.as_deref() {
                extra.push(("x-perry-tls-peer-cn".to_string(), common_name.to_string()));
            }
        }
    }

    Ok(Outbound {
        request_handle: request.request_handle,
        method: request.method.to_string(),
        url,
        target,
        headers: request.headers,
        body: request.body,
        // Node treats a zero timeout as "no timeout"; reqwest's zero-length
        // deadline timed the request out immediately.
        timeout_ms: request.timeout_ms.filter(|ms| *ms > 0),
        mode,
        reuse: keeps && mode == Mode::Normal,
        program,
        key,
        tls,
        proxy,
        tunnel,
        extra,
        _request_lease: crate::client_payloads::request_lease(request.request_handle),
    })
}

/// How a request was carried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// Submitted to this thread's own loop.
    Direct,
    /// Posted to the thread that owns this agent's loop.
    Posted,
    /// Refused before submission; a terminal event has been queued.
    Refused,
}

/// Carry a request. Always delivers exactly one terminal event for it.
pub(crate) fn dispatch(request: Request<'_>) -> Route {
    let request_handle = request.request_handle;
    let outbound = match prepare(request) {
        Ok(outbound) => outbound,
        Err(error_message) => {
            let coded = error_message
                .split_once(": ")
                .filter(|(code, _)| code.starts_with("ERR_"));
            push_event(match coded {
                Some((code, message)) => PendingHttpEvent::CodedError {
                    request_handle,
                    code: code.into(),
                    message: message.into(),
                },
                None => PendingHttpEvent::Error {
                    request_handle,
                    error_message,
                },
            });
            return Route::Refused;
        }
    };
    #[cfg(not(test))]
    ACCEPTED.fetch_add(1, Ordering::Relaxed);
    #[cfg(test)]
    ACCEPTED.with(|counter| counter.fetch_add(1, Ordering::Relaxed));
    let direct = available();
    let carried = on_loop(move || start(outbound));
    if !carried {
        report_no_loop(request_handle);
        return Route::Refused;
    }
    if direct {
        Route::Direct
    } else {
        Route::Posted
    }
}

/// Start an exchange on the loop thread.
pub fn available() -> bool {
    native_client::available()
}
const POST_ATTEMPTS: usize = 64;

fn socket_owner(request: Handle) -> Option<f64> {
    perry_ffi::get_handle::<ClientRequestHandle>(request)
        .filter(|req| req.socket_handle != 0)
        .map(|req| f64::from_bits(JsValue::from_object_ptr(req.socket_handle as *mut u8).bits()))
}

fn start(outbound: Outbound) {
    let request = outbound.request_handle;
    let Some(owner) = socket_owner(request) else {
        push_event(PendingHttpEvent::Error {
            request_handle: request,
            error_message: "HTTP request has no assigned Socket".into(),
        });
        return;
    };
    if let Err(message) = native_client::start_on_socket(owner, outbound) {
        push_event(PendingHttpEvent::Error {
            request_handle: request,
            error_message: message,
        });
    }
}

pub(crate) fn continue_body(request: Handle, body: Vec<u8>) {
    let lease = crate::client_payloads::request_lease(request);
    let _ = on_loop(move || {
        let _lease = lease;
        if let Some(owner) = socket_owner(request) {
            native_client::continue_body(owner, request, body);
        }
    });
}
/// Whether the `'close'` of `socket` is still to come.
pub(crate) fn close_pending(socket: f64) -> bool {
    native_client::close_pending(socket)
}

/// A socket the transport dials, not connecting yet.
pub(crate) fn new_socket() -> f64 {
    native_client::new_socket()
}

/// Whether the transport dials `socket`, or did.
pub(crate) fn dials(socket: f64) -> bool {
    native_client::dials(socket)
}

/// Whether `socket` finished an exchange and waits for the next one.
pub(crate) fn idle(socket: f64) -> bool {
    native_client::idle(socket)
}

/// Whether `socket`, new or idle, may carry `request`'s exchange.
pub(crate) fn usable(request: Handle, socket: f64, options: f64) -> bool {
    native_client::usable(request, socket, options)
}

/// Whether `request` leaves `socket` open for another one.
pub(crate) fn kept(request: Handle, socket: f64) -> bool {
    native_client::kept(request, socket)
}

/// Note on a new socket the request it was opened for.
pub(crate) fn opened_for(socket: f64, request: f64) {
    native_client::opened_for(socket, request);
}

/// Take over the errors of a socket: until its exchange starts, a failure is
/// `request`'s.
pub(crate) fn adopt(socket: f64, request: Handle) {
    native_client::adopt(socket, request);
}

/// Whether a request or a pool has `socket`.
pub(crate) fn in_use(socket: f64) -> bool {
    native_client::in_use(socket)
}

pub(crate) fn has_own_identity_check(request: Handle) -> bool {
    native_client::has_own_identity_check(request)
}

pub(crate) fn cancel(request: Handle) {
    crate::agent::connect::discard(request);
    // A posted job may run after the request was collected: the lease keeps
    // its id from naming a newer request meanwhile.
    let lease = crate::client_payloads::request_lease(request);
    let _ = on_loop(move || {
        let _lease = lease;
        if let Some(owner) = socket_owner(request) {
            native_client::cancel(owner, request);
        }
    });
}

/// A deferred request timeout is an ordinary runtime Timeout callback. It
/// owns its callback on the current JS heap; no HTTP timer identity map.
pub(crate) fn arm_request_timeout(request: Handle, ms: u64) {
    unsafe extern "C" {
        fn js_perry_schedule_native_timeout(callback: i64, delay: f64) -> i64;
        fn js_timer_unref(timer: i64);
    }
    let scope = TransientRootScope::enter();
    let callback = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(deferred_timeout, 0; with_flags(perry_ffi::FN_BUILTIN)),
        1,
    ) as i64);
    unsafe {
        perry_ffi::set_closure_capture_f64(
            callback.get() as *mut perry_ffi::RawClosureHeader,
            0,
            crate::client_payloads::handle_capture(request),
        );
        let timer = js_perry_schedule_native_timeout(callback.get(), ms as f64);
        js_timer_unref(timer);
    }
}
unsafe extern "C" fn deferred_timeout(
    closure: *const perry_ffi::RawClosureHeader,
    _: perry_ffi::JsThis,
) -> f64 {
    unsafe {
        let request = crate::client_payloads::capture_handle_at(closure, 0);
        if perry_ffi::get_handle::<ClientRequestHandle>(request).is_some_and(|req| !req.completed) {
            DEFERRED_FIRED.fetch_add(1, Ordering::Relaxed);
            push_event(PendingHttpEvent::Timeout {
                request_handle: request,
            });
        }
        f64::from_bits(JsValue::UNDEFINED.bits())
    }
}

/// Queue a `'timeout'` for `request_handle` in `ms`. For
/// `tests/turnloop_client_exchange.rs`.
pub fn schedule_timeout_for_test(request_handle: Handle, ms: u64) {
    arm_request_timeout(request_handle, ms);
}

#[cfg(test)]
mod tests;
