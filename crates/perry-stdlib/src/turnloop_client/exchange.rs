//! The per-request state machine: connect, handshake, encode, decode, redirect,
//! decompress, deliver.
//!
//! Everything here runs on the loop-owning thread, either from `submit` (the
//! caller's own thread, before the first turn) or from the completion sink
//! (inside `dispatch_staged`, after a turn has returned). Nothing here runs JS:
//! a finished response is pushed onto the engine's `pending` list and the sink
//! is called by `drain_pending` once the tables are no longer borrowed.

use std::sync::atomic::Ordering;
use std::time::Instant;

use perry_runtime::turnloop_net as tl;
use turnloop_http::client::{self as tlc, Acquire, PoolKey};
use turnloop_http::http1;

use super::content_decoding::{apply_default_accept_encoding, ContentDecoder};
use super::{
    deliver, flush_emissions, Conn, Delivery, Engine, Outcome, Req, ResponseOut, BODY_LIMIT,
    CONNECTED, DECODED, ENGINE, REDIRECTS, REUSED, SUBSYSTEM, TUNNELS,
};

/// A transport failure in the shape `fetch` reports it: Node's `cause.code`,
/// the message, and the `syscall` when one is known.
#[derive(Clone, Debug)]
pub(crate) struct ClientError {
    /// Node's `cause.code`. `&'static str` because that is what
    /// `register_error_code_pub` takes, and every producer on this path —
    /// `turnloop::Error`, `turnloop_net::NodeError`, `turnloop_tls::
    /// node_error_code` — already has one.
    pub(crate) code: &'static str,
    pub(crate) message: String,
    pub(crate) syscall: Option<&'static str>,
    /// Set for an `AbortSignal` cancellation, which rejects with the
    /// signal's reason rather than a `TypeError` with a cause.
    pub(crate) aborted: bool,
    /// The abort bridge's handle of that reason (`abort_bridge`); 0: none
    /// (a cancellation posted from another thread), an `AbortError`.
    pub(crate) abort_reason: usize,
}

impl ClientError {
    pub(super) fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            syscall: None,
            aborted: false,
            abort_reason: 0,
        }
    }

    pub(super) fn aborted(abort_reason: usize) -> Self {
        Self {
            code: "ABORT_ERR",
            message: "This operation was aborted".into(),
            syscall: None,
            aborted: true,
            abort_reason,
        }
    }
}

/// The shared outbound TLS configuration (see `turnloop_tls_client`).
pub(super) fn tls_config() -> Option<&'static turnloop_tls::ClientConfig> {
    crate::turnloop_tls_client::client_config()
}

/// `PERRY_P6_DEBUG=1` prints one line per transport decision. Off by default
/// and asserted off by `debug_tracing_is_off_by_default`.
pub(super) fn tracing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("PERRY_P6_DEBUG")
            .map(|v| matches!(v.as_str(), "1" | "on" | "true"))
            .unwrap_or(false)
    })
}

macro_rules! trace {
    ($($arg:tt)*) => {
        if tracing() {
            eprintln!("[p6-http] {}", format!($($arg)*));
        }
    };
}

fn pool_key(request: &tlc::Request, proxy: Option<&url::Url>) -> PoolKey {
    PoolKey::new(&request.url, proxy)
}

/// The routing decision for one request: where to dial, and whether the socket
/// has to be tunnelled before the request can go out.
///
/// `turnloop_http::client::Route` owns the policy (which form the request line
/// takes, what the CONNECT head looks like, whether a 2xx means "upgrade now").
/// This module owns only the transport.
fn route_for(request: &tlc::Request, proxy: Option<&url::Url>) -> tlc::Route {
    tlc::Route::new(request.url.clone(), proxy.cloned())
}

// ── Starting a request ─────────────────────────────────────────────────────

/// The socket's peer `(host, port)` and the host TLS names (SNI and the
/// certificate check) for a request to `url`.
///
/// The peer is the PROXY when one is configured. An `https` target behind one
/// needs a CONNECT tunnel first; an `http` target does not — its request line
/// just becomes absolute-form, which `Route::request_head` handles. TLS runs
/// with the ORIGIN inside the tunnel, so its name is always the target's host,
/// never the proxy's (#15624).
fn unbracketed_host(url: &url::Url) -> String {
    match url.host() {
        Some(url::Host::Ipv6(addr)) => addr.to_string(),
        _ => url.host_str().unwrap_or("").to_string(),
    }
}

pub(super) fn peer_and_tls_host(url: &url::Url, proxy: Option<&url::Url>) -> (String, u16, String) {
    let origin_host = unbracketed_host(url);
    match proxy {
        Some(p) => (
            unbracketed_host(p),
            p.port_or_known_default().unwrap_or(80),
            origin_host,
        ),
        None => (
            origin_host.clone(),
            url.port_or_known_default().unwrap_or(80),
            origin_host,
        ),
    }
}

/// Acquire a connection for `id` and begin (or queue) its exchange.
pub(super) fn start(id: u64) {
    ENGINE.with(|e| start_locked(&mut e.borrow_mut(), id));
}

fn start_locked(engine: &mut Engine, id: u64) {
    // Redirects rewrite the request URL without going through `prepare`.
    // Check the destination (not the proxy) before acquiring any connection.
    if let Some(Err(error)) = engine
        .requests
        .get(&id)
        .map(|req| super::port_policy::check(&req.request.url))
    {
        deliver(
            engine,
            id,
            Outcome::Err(ClientError::new(error.code, error.message)),
        );
        return;
    }
    // Everything the pool decision needs is copied out first: `acquire` takes
    // `&mut Engine` and a live borrow of the request map would outlive it.
    let Some((key, host, port, tls_host, secure, proxy, tunnelled)) =
        engine.requests.get(&id).map(|req| {
            let proxy = req.proxy.clone();
            let (host, port, tls_host) = peer_and_tls_host(&req.request.url, proxy.as_ref());
            let secure = req.request.url.scheme() == "https";
            (
                pool_key(&req.request, proxy.as_ref()),
                host,
                port,
                tls_host,
                secure,
                proxy,
                secure && req.proxy.is_some(),
            )
        })
    else {
        return;
    };
    let now = Instant::now();
    match engine.pool().acquire(&key, now) {
        Acquire::Reuse(pool_id) => {
            trace!("acquire reuse pool_id={pool_id:?} origin={}", key.origin);
            let Some(conn_id) = engine
                .conns
                .iter()
                .find(|(_, c)| c.pool_id == pool_id && !c.closing)
                .map(|(id, _)| *id)
            else {
                // The pool believes a connection exists that this table does
                // not have. Release the reservation and take a fresh one rather
                // than hanging: a lost socket must not strand the request.
                let _ = engine.pool().release(pool_id, false, now);
                let _ = engine.pool().closed(pool_id);
                start_locked(engine, id);
                return;
            };
            REUSED.fetch_add(1, Ordering::Relaxed);
            cancel_idle_timer(engine, conn_id);
            let _ = tl::set_ref(conn_id, true);
            attach(engine, conn_id, id);
            send_head(engine, conn_id);
        }
        Acquire::Connect(pool_id) => {
            trace!("acquire connect pool_id={pool_id:?} origin={}", key.origin);
            let conn_id = engine.alloc_id();
            let tls = if secure {
                let Some(config) = tls_config() else {
                    let _ = engine.pool().closed(pool_id);
                    deliver(
                        engine,
                        id,
                        Outcome::Err(ClientError::new(
                            "ERR_SSL_PROTOCOL_ERROR",
                            "TLS client configuration unavailable",
                        )),
                    );
                    return;
                };
                let name = match crate::turnloop_tls_client::server_name(&tls_host) {
                    Ok(name) => name,
                    Err(message) => {
                        let _ = engine.pool().closed(pool_id);
                        deliver(
                            engine,
                            id,
                            Outcome::Err(ClientError::new("ERR_TLS_CERT_ALTNAME_INVALID", message)),
                        );
                        return;
                    }
                };
                match crate::turnloop_tls_client::TlsClientSession::new(config, name) {
                    Ok(session) => Some(Box::new(session)),
                    Err(message) => {
                        let _ = engine.pool().closed(pool_id);
                        deliver(
                            engine,
                            id,
                            Outcome::Err(ClientError::new("ERR_SSL_PROTOCOL_ERROR", message)),
                        );
                        return;
                    }
                }
            } else {
                None
            };
            engine.conns.insert(
                conn_id,
                Conn {
                    pool_id,
                    key,
                    tls,
                    http: tlc::Http1Connection::new(http1::Limits::default()),
                    input: Vec::new(),
                    request: Some(id),
                    idle_timer: None,
                    closing: false,
                    used: false,
                    proxy,
                    tunnel: tunnelled.then(|| {
                        Box::new(super::Tunnel {
                            http: tlc::Http1Connection::new(http1::Limits::default()),
                            input: Vec::new(),
                        })
                    }),
                },
            );
            if let Some(req) = engine.requests.get_mut(&id) {
                req.conn = Some(conn_id);
            }
            // `nodelay = true` matches what the tokio client path set on every
            // socket it created (`SocketState`'s `set_nodelay(true)`), and what
            // reqwest's hyper connector sets by default.
            if let Err(err) = tl::tcp_connect_host(conn_id, SUBSYSTEM, &host, port, true) {
                engine.conns.remove(&conn_id);
                let _ = engine.pool().closed(pool_id);
                deliver(
                    engine,
                    id,
                    Outcome::Err(from_node_error(err.code, err.syscall)),
                );
            }
        }
        Acquire::Wait => {
            trace!("acquire wait origin={}", key.origin);
            engine
                .waiting
                .entry(key.origin.clone())
                .or_default()
                .push_back(id);
        }
    }
}

fn attach(engine: &mut Engine, conn_id: i64, req_id: u64) {
    if let Some(conn) = engine.conns.get_mut(&conn_id) {
        conn.request = Some(req_id);
        // A reused connection carries nothing over: this client never
        // pipelines, so anything still buffered would be a server that answered
        // a request it was not asked. Clearing it is what makes the next
        // response's head start at byte zero.
        conn.input.clear();
    }
    if let Some(req) = engine.requests.get_mut(&req_id) {
        req.conn = Some(conn_id);
        req.head = None;
        req.body.clear();
        req.decoded.clear();
        req.decoder = None;
        req.streaming = false;
    }
}

/// Encode the request head (and body) onto the connection and flush it.
fn send_head(engine: &mut Engine, conn_id: i64) {
    let Engine {
        conns, requests, ..
    } = &mut *engine;
    let Some(conn) = conns.get_mut(&conn_id) else {
        return;
    };
    let Some(req_id) = conn.request else { return };
    let Some(req) = requests.get_mut(&req_id) else {
        return;
    };
    if conn.tls.as_ref().is_some_and(|s| s.is_handshaking()) {
        // The head is written once `NET_DATA` reports the handshake done; the
        // TLS session would buffer it, but keeping the codec untouched until
        // then is what makes `Http1Connection::start`'s "one request in flight"
        // check meaningful.
        return;
    }
    let mut head = route_for(&req.request, conn.proxy.as_ref()).request_head(&req.request, None);
    // Perry's reqwest client has always set a default `User-Agent`
    // (`fetch_client_builder`), because endpoints that reject anonymous
    // requests are common — `api.github.com` is the canonical one, and it is
    // what #236 was about. A caller's own header wins, exactly as reqwest's
    // `RequestBuilder::header` overrode the client-level value.
    if !head
        .headers
        .iter()
        .any(|h| h.name.eq_ignore_ascii_case("user-agent"))
    {
        head.headers.push(http1::Header::new(
            "user-agent",
            concat!("perry/", env!("CARGO_PKG_VERSION")).as_bytes(),
        ));
    }
    // undici's default `Accept-Encoding`, per hop (#10475). Without it a server
    // that negotiates compression never compresses for Perry, which is what
    // hid the missing decoding for so long.
    apply_default_accept_encoding(&mut head, req.request.url.scheme() == "https");
    // Let the encoder synthesize framing: a caller-supplied `content-length` or
    // `transfer-encoding` either duplicates it or conflicts with the body we
    // actually hold, and `Encoder::start` rejects the conflict outright.
    head.headers.retain(|h| {
        !h.name.eq_ignore_ascii_case("content-length")
            && !h.name.eq_ignore_ascii_case("transfer-encoding")
        // `expect` is refused by `fetch` before it reaches here
        // (`fetch::forbidden_header_failure`), matching undici. Stripping it
        // as a defence in depth would be wrong: `Http1Connection::start`
        // reads `expect: 100-continue` on a non-empty body as "park the
        // upload", `can_send_body()` goes false and the next `send_body`
        // fails `UND_ERR_INVALID_ARG "request body is not writable"` — a
        // failure whose message names the body, not the header, which is
        // what made this hard to see. A `node:http` client must implement
        // the real handshake instead; that is `continue_client.rs`.
    });
    let body = std::mem::take(&mut req.request.body);
    let length = body_length(&req.request.method, body.len());
    let result = conn
        .http
        .start(&head, length, None, None)
        .and_then(|()| {
            if matches!(length, http1::BodyLength::Empty) {
                Ok(())
            } else {
                conn.http.send_body(&body)
            }
        })
        .and_then(|()| conn.http.finish_body(&[]));
    req.request.body = body;
    if let Err(e) = result {
        let error = ClientError::new(e.code, e.message);
        deliver(engine, req_id, Outcome::Err(error));
        close_conn(engine, conn_id);
        return;
    }
    flush(engine, conn_id);
}

fn body_length(method: &str, len: usize) -> http1::BodyLength {
    if len > 0 {
        return http1::BodyLength::Known(len as u64);
    }
    // A bodyless GET/HEAD/OPTIONS/DELETE sends no `content-length`; a bodyless
    // POST/PUT/PATCH sends `content-length: 0`. That is what both Node's fetch
    // and reqwest put on the wire.
    match method {
        "GET" | "HEAD" | "OPTIONS" | "DELETE" | "TRACE" => http1::BodyLength::Empty,
        _ => http1::BodyLength::Known(0),
    }
}
