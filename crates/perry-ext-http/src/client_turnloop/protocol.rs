//! Pure HTTP client framing owned by a Socket's separate parser payload.
//! There are no transport identities, JS values, GC pointers, driver calls or
//! retirement guards here. The rooted Socket runner performs copied effects
//! after this borrow ends, using its existing generational handle capability.

use super::{tls, wire, Outbound, PoolKey};
use crate::PendingHttpEvent;
use bytes::Bytes;
use perry_ffi::Handle;
use turnloop_http::http1;
const MAX_STEPS: usize = 1 << 20;

pub(super) enum Effect {
    Write(Vec<u8>),
    /// The connection takes the request of the exchange.
    Ready(Handle),
    InstallTls(tls::TlsPlan),
    Ciphertext(Vec<u8>),
    Close,
    Deadline(Option<u64>),
    Push(PendingHttpEvent),
    RetireRequest(Handle),
    Park,
    Upgrade {
        request: Handle,
        status: u16,
        reason: String,
        headers: Vec<(String, String)>,
        head: Vec<u8>,
        /// The HTTP/1 minor.
        version: u8,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    /// `tcp_connect` submitted.
    Connecting,
    /// Connected to a proxy; waiting for the `CONNECT` response.
    Tunnel,
    /// Carrying (or about to carry) an exchange.
    Open,
    /// Parked in the pool between exchanges.
    Idle,
    /// `tl::close` submitted; waiting for `NET_CLOSED`.
    Closing,
}

struct ResponseHead {
    status: u16,
    reason: String,
    version: u8,
    headers: Vec<(String, String)>,
}

pub(super) struct Exchange {
    out: Box<Outbound>,
    /// The request asked the server to close.
    closes: bool,
    /// The request asked for an upgrade.
    upgrade: bool,
    head: Option<ResponseHead>,
    /// A `ResponseHead` event has been queued (the drain has an
    /// `IncomingMessage` to fail with `'aborted'`).
    head_delivered: bool,
    trailers: Vec<(String, String)>,
}

pub(super) struct Conn {
    key: PoolKey,
    /// What was dialed — the proxy when proxied — for Node's error messages.
    peer_host: String,
    peer_port: u16,
    pub(super) phase: Phase,
    decoder: http1::Decoder,
    inbuf: Vec<u8>,
    exchange: Option<Exchange>,
    /// The request the socket does not have as a whole yet. It can outlast its
    /// exchange: a server may answer before the body is over.
    writer: Option<Handle>,
    /// The connection is free as soon as `writer` is done.
    parks: bool,
    /// Exchanges this connection has completed.
    served: u32,
    native_tls: bool,
}

fn new_decoder() -> http1::Decoder {
    http1::Decoder::new(http1::Mode::Response, http1::Limits::default())
}

pub(crate) fn dial_host(url: &url::Url) -> Option<String> {
    Some(match url.host()? {
        // The URL holds an IPv4 address in the form `to_string` gives.
        url::Host::Domain(_) | url::Host::Ipv4(_) => url.host_str()?.to_string(),
        url::Host::Ipv6(address) => address.to_string(),
    })
}

/// Node hands over the socket of a CONNECT with any answer to it.
fn is_connect(out: &Outbound) -> bool {
    out.method == "CONNECT"
}

impl Conn {
    pub(super) fn new(out: Outbound, native_tls: bool) -> Self {
        let (peer_host, peer_port) = match &out.proxy {
            Some(proxy) => (
                dial_host(proxy).unwrap_or_default(),
                proxy.port_or_known_default().unwrap_or(80),
            ),
            None => (out.key.host.clone(), out.key.port),
        };
        Self {
            key: out.key.clone(),
            peer_host,
            peer_port,
            phase: Phase::Connecting,
            decoder: new_decoder(),
            inbuf: Vec::new(),
            exchange: None,
            writer: None,
            parks: false,
            served: 0,
            native_tls,
        }
        .with_exchange(out)
    }
    fn with_exchange(mut self, out: Outbound) -> Self {
        self.begin(out);
        self
    }
    fn begin(&mut self, out: Outbound) {
        self.writer = Some(out.request_handle);
        self.exchange = Some(Exchange {
            closes: false,
            upgrade: false,
            head: None,
            head_delivered: false,
            trailers: Vec::new(),
            out: Box::new(out),
        });
    }
    /// Whether `request` may write to the socket.
    pub(super) fn takes(&self, request: Handle) -> bool {
        self.phase == Phase::Open && self.writer == Some(request)
    }
    /// Whether the connection only waits for the rest of `request`.
    pub(super) fn waits_for(&self, request: Handle) -> bool {
        self.parks && self.takes(request)
    }
    pub(super) fn peer(&self) -> (&str, u16) {
        (&self.peer_host, self.peer_port)
    }
    pub(super) fn key(&self) -> &PoolKey {
        &self.key
    }
    pub(super) fn request(&self) -> Option<Handle> {
        self.exchange.as_ref().map(|ex| ex.out.request_handle)
    }
    /// Whether the exchange runs on a socket the program opened.
    pub(super) fn program(&self) -> bool {
        self.exchange.as_ref().is_some_and(|ex| ex.out.program)
    }
    pub(super) fn closing(&self) -> bool {
        self.phase == Phase::Closing
    }
    pub(super) fn reusable(&self) -> bool {
        self.phase == Phase::Idle && self.exchange.is_none()
    }
    #[cfg(test)]
    pub(super) fn idle_for_test(out: Outbound) -> Self {
        let mut conn = Self::new(out, false);
        conn.exchange = None;
        conn.writer = None;
        conn.phase = Phase::Idle;
        conn
    }
    #[cfg(test)]
    pub(super) fn set_key_for_test(&mut self, key: PoolKey) {
        self.key = key;
    }
    pub(super) fn restart(&mut self, out: Outbound) -> Vec<Effect> {
        self.begin(out);
        self.phase = Phase::Open;
        let mut fx = Vec::new();
        if let Some(ms) = self.exchange.as_ref().and_then(|ex| ex.out.timeout_ms) {
            fx.push(Effect::Deadline(Some(ms)));
        }
        take_request(self, &mut fx);
        fx
    }
}

pub(super) fn on_connect(conn: &mut Conn) -> Vec<Effect> {
    let mut fx = Vec::new();
    if conn.phase != Phase::Connecting {
        return fx;
    }
    // Reading starts before anything is written: a loopback peer's reply can
    // be in flight before the write submission returns.
    let tunnel = conn.exchange.as_ref().and_then(|ex| {
        let out = &ex.out;
        (out.key.https)
            .then_some(out.proxy.as_ref())
            .flatten()
            .map(|proxy| {
                let (host, port) = out.tunnel_to();
                wire::connect_head(host, port, proxy)
            })
    });
    if let Some(head) = tunnel {
        conn.phase = Phase::Tunnel;
        conn.decoder.response_to("CONNECT");
        fx.push(Effect::Write(head));
        return fx;
    }
    conn.phase = Phase::Open;
    if conn.key.https && !open_tls(conn, &mut fx) {
        return fx;
    }
    take_request(conn, &mut fx);
    fx
}

fn open_tls(conn: &mut Conn, fx: &mut Vec<Effect>) -> bool {
    if conn.native_tls {
        return true;
    }
    if let Some(plan) = conn.exchange.as_ref().and_then(|ex| ex.out.tls.clone()) {
        conn.native_tls = true;
        fx.push(Effect::InstallTls(plan));
        true
    } else {
        fail_coded(
            conn,
            "https request without a TLS configuration".into(),
            "ERR_SSL_PROTOCOL_ERROR",
            fx,
        );
        false
    }
}

fn take_request(conn: &mut Conn, fx: &mut Vec<Effect>) {
    let Some(ex) = conn.exchange.as_ref() else {
        return;
    };
    if conn.served > 0 && conn.decoder.reset().is_err() {
        // Only a connection the decoder called reusable is ever parked, so
        // this cannot happen; if it does, a fresh decoder is the safe state.
        conn.decoder = new_decoder();
    }
    conn.decoder.response_to(&ex.out.method);
    fx.push(Effect::Ready(ex.out.request_handle));
}

/// The bytes of a rendered head for this connection.
pub(super) fn send_head(conn: &mut Conn, head: Vec<u8>, upgrade: bool, closes: bool) -> Vec<u8> {
    let Some(ex) = conn.exchange.as_mut() else {
        return head;
    };
    ex.upgrade = upgrade;
    ex.closes = closes;
    let out = &ex.out;
    let proxy = out.proxy.as_ref().filter(|_| !out.key.https);
    if proxy.is_none() && out.extra.is_empty() {
        return head;
    }
    let mut extra = out.extra.clone();
    if let Some(credentials) = proxy.and_then(wire::basic_credentials) {
        extra.push(("Proxy-Authorization".to_string(), credentials));
    }
    let target = proxy
        .filter(|_| !out.written)
        .map(|_| wire::absolute_target(&out.url));
    wire::patch_head(&head, target.as_deref(), &extra)
}

/// The socket has the whole request.
pub(super) fn request_sent(conn: &mut Conn, request: Handle) -> Vec<Effect> {
    let mut fx = Vec::new();
    if conn.takes(request) {
        conn.writer = None;
        if std::mem::take(&mut conn.parks) {
            park(conn, &mut fx);
        }
    }
    fx
}

pub(super) fn on_data(conn: &mut Conn, bytes: &[u8]) -> Vec<Effect> {
    let mut fx = Vec::new();
    match conn.phase {
        Phase::Connecting | Phase::Closing => (),
        Phase::Tunnel => tunnel_input(conn, bytes, &mut fx),
        Phase::Open | Phase::Idle => http_input(conn, bytes, &mut fx),
    }
    fx
}

fn tunnel_input(conn: &mut Conn, bytes: &[u8], fx: &mut Vec<Effect>) {
    conn.inbuf.extend_from_slice(bytes);
    for _ in 0..MAX_STEPS {
        let step = match conn.decoder.receive(&conn.inbuf) {
            Ok(step) => step,
            Err(error) => {
                fail_coded(
                    conn,
                    format!("{} {}", error.code, error.message),
                    "ERR_PROXY_TUNNEL",
                    fx,
                );
                return;
            }
        };
        let consumed = step.consumed;
        let outcome = match step.event {
            Some(http1::Event::Head(head)) if (200..300).contains(&head.status) => None,
            Some(http1::Event::Head(head)) => {
                let key = (conn.key.host.as_str(), conn.key.port);
                let (host, port) = conn.exchange.as_ref().map_or(key, |ex| ex.out.tunnel_to());
                Some(Err(format!(
                    "Failed to establish tunnel to {host}:{port}: HTTP/1.{} {} {}",
                    head.version,
                    head.status,
                    wire::reason_phrase(&conn.inbuf[..consumed]),
                )))
            }
            Some(http1::Event::Upgrade) => Some(Ok(())),
            Some(_) => None,
            None if consumed == 0 => return,
            None => None,
        };
        conn.inbuf.drain(..consumed);
        match outcome {
            None => {}
            Some(Err(message)) => {
                fail_coded(conn, message, "ERR_PROXY_TUNNEL", fx);
                return;
            }
            Some(Ok(())) => {
                let leftover = std::mem::take(&mut conn.inbuf);
                conn.decoder = new_decoder();
                conn.phase = Phase::Open;
                if !open_tls(conn, fx) {
                    return;
                }
                take_request(conn, fx);
                if !leftover.is_empty() {
                    fx.push(Effect::Ciphertext(leftover));
                }
                return;
            }
        }
    }
}

fn http_input(conn: &mut Conn, bytes: &[u8], fx: &mut Vec<Effect>) {
    conn.inbuf.extend_from_slice(bytes);
    process(conn, fx);
}

enum Decoded {
    Head(http1::Head, String),
    Informational(http1::Head, String),
    Body(Vec<u8>),
    Trailers(Vec<http1::Header>),
    End,
    Upgrade,
    Nothing,
}

fn process(conn: &mut Conn, fx: &mut Vec<Effect>) {
    for _ in 0..MAX_STEPS {
        if conn.exchange.is_none() {
            // Bytes on a connection with no request in flight: unsolicited
            // data on an idle keep-alive socket, or bytes after a response
            // ended. Neither can be framed; the connection is done.
            if !conn.inbuf.is_empty() {
                close(conn, fx);
            }
            return;
        }
        let step = match conn.decoder.receive(&conn.inbuf) {
            Ok(step) => step,
            Err(error) => {
                fail_protocol(conn, error, fx);
                return;
            }
        };
        let consumed = step.consumed;
        let decoded = match step.event {
            Some(http1::Event::Head(mut head)) => {
                crate::response_headers::preserve_wire_header_names(
                    &mut head.headers,
                    &conn.inbuf[..consumed],
                );
                let reason = wire::reason_phrase(&conn.inbuf[..consumed]);
                Decoded::Head(head, reason)
            }
            Some(http1::Event::Informational(mut head)) => {
                crate::response_headers::preserve_wire_header_names(
                    &mut head.headers,
                    &conn.inbuf[..consumed],
                );
                let reason = wire::reason_phrase(&conn.inbuf[..consumed]);
                Decoded::Informational(head, reason)
            }
            Some(http1::Event::Body(chunk)) => Decoded::Body(chunk.to_vec()),
            Some(http1::Event::Trailers(trailers)) => Decoded::Trailers(trailers),
            Some(http1::Event::End) => Decoded::End,
            Some(http1::Event::Upgrade) => Decoded::Upgrade,
            None => Decoded::Nothing,
        };
        conn.inbuf.drain(..consumed);
        match decoded {
            Decoded::Nothing => {
                if consumed == 0 {
                    return;
                }
            }
            Decoded::Head(head, reason) | Decoded::Informational(head, reason)
                if conn.exchange.as_ref().is_some_and(|ex| is_connect(&ex.out)) =>
            {
                on_head(conn, head, reason, fx);
                on_upgrade(conn, fx);
                return;
            }
            Decoded::Informational(head, reason) => on_informational(conn, head, reason, fx),
            Decoded::Head(head, reason) => on_head(conn, head, reason, fx),
            Decoded::Body(chunk) => on_body(conn, chunk, fx),
            Decoded::Trailers(trailers) => {
                if let Some(ex) = conn.exchange.as_mut() {
                    // The decoder keeps the wire spelling; `res.trailers` keys
                    // are lowercase, as in Node (only `rawTrailers` keeps it).
                    ex.trailers = trailers
                        .into_iter()
                        .map(|h| {
                            (
                                h.name.to_ascii_lowercase(),
                                String::from_utf8_lossy(&h.value).into_owned(),
                            )
                        })
                        .collect();
                }
            }
            Decoded::End => finish(conn, false, fx),
            Decoded::Upgrade => on_upgrade(conn, fx),
        }
    }
}

fn on_informational(conn: &mut Conn, head: http1::Head, reason: String, fx: &mut Vec<Effect>) {
    if let Some(ex) = conn.exchange.as_ref() {
        fx.push(Effect::Push(PendingHttpEvent::Informational {
            request_handle: ex.out.request_handle,
            status: head.status,
            status_message: reason,
            headers: fields(&head),
            http_version: (1, head.version),
        }));
    }
}

fn fields(head: &http1::Head) -> Vec<(String, String)> {
    head.headers
        .iter()
        .map(|h| {
            (
                h.name.clone(),
                String::from_utf8_lossy(&h.value).into_owned(),
            )
        })
        .collect()
}

fn on_head(conn: &mut Conn, head: http1::Head, reason: String, fx: &mut Vec<Effect>) {
    let Some(ex) = conn.exchange.as_mut() else {
        return;
    };
    let headers = fields(&head);
    let status = head.status;
    // The complete head of an answer that hands the socket over is known first.
    if !is_connect(&ex.out) && !(ex.upgrade && status == 101) {
        ex.head_delivered = true;
        fx.push(Effect::Push(PendingHttpEvent::ResponseHead {
            request_handle: ex.out.request_handle,
            status,
            status_message: reason.clone(),
            headers: headers.clone(),
            // `Head::version` is the HTTP/1 minor: 0 for 1.0, 1 for 1.1.
            http_version: (1, head.version),
        }));
    }
    ex.head = Some(ResponseHead {
        status,
        reason,
        version: head.version,
        headers,
    });
}

fn on_body(conn: &mut Conn, chunk: Vec<u8>, fx: &mut Vec<Effect>) {
    if let Some(ex) = conn.exchange.as_ref() {
        fx.push(Effect::Push(PendingHttpEvent::ResponseChunk {
            request_handle: ex.out.request_handle,
            chunk: Bytes::from(chunk),
        }));
    }
}

fn on_upgrade(conn: &mut Conn, fx: &mut Vec<Effect>) {
    let requested = conn.exchange.as_ref().is_some_and(|ex| {
        ex.head
            .as_ref()
            .is_some_and(|head| is_connect(&ex.out) || ex.upgrade && head.status == 101)
    });
    if !requested {
        finish(conn, true, fx);
        return;
    }
    let Some(ex) = take_exchange(conn, fx) else {
        return;
    };
    // `requested` proved this exchange has an answer's head. take_exchange only
    // moves that same exchange and queues owned effects; no JS runs or head
    // mutation occurs between the proof and this extraction.
    let head = ex.head.expect("requested upgrade has its proven head");
    // TLS remains on the Socket. Parser disposal cannot discard the session.
    fx.push(Effect::Upgrade {
        request: ex.out.request_handle,
        status: head.status,
        reason: head.reason,
        headers: head.headers,
        head: std::mem::take(&mut conn.inbuf),
        version: head.version,
    });
    conn.phase = Phase::Closing;
}
fn take_exchange(conn: &mut Conn, fx: &mut Vec<Effect>) -> Option<Exchange> {
    let ex = conn.exchange.take()?;
    fx.push(Effect::Deadline(None));
    fx.push(Effect::RetireRequest(ex.out.request_handle));
    Some(ex)
}

fn finish(conn: &mut Conn, never_reuse: bool, fx: &mut Vec<Effect>) {
    let Some(ex) = take_exchange(conn, fx) else {
        return;
    };
    let reuse = ex.out.reuse
        && !never_reuse
        && !ex.closes
        && conn.decoder.reusable()
        && conn.inbuf.is_empty();
    fx.push(Effect::Push(PendingHttpEvent::ResponseEnd {
        request_handle: ex.out.request_handle,
        trailers: ex.trailers,
    }));
    if !reuse {
        close(conn, fx);
    } else if conn.writer.is_some() {
        conn.parks = true;
    } else {
        park(conn, fx);
    }
}

fn park(conn: &mut Conn, fx: &mut Vec<Effect>) {
    conn.phase = Phase::Idle;
    conn.served = conn.served.saturating_add(1);
    fx.push(Effect::Park);
}

fn close(conn: &mut Conn, fx: &mut Vec<Effect>) {
    if conn.phase != Phase::Closing {
        conn.phase = Phase::Closing;
        fx.push(Effect::Close);
    }
}

fn fail_coded(conn: &mut Conn, message: String, code: &str, fx: &mut Vec<Effect>) {
    if let Some(ex) = take_exchange(conn, fx) {
        fx.push(Effect::Push(PendingHttpEvent::CodedError {
            request_handle: ex.out.request_handle,
            message,
            code: code.to_string(),
        }));
    }
    close(conn, fx);
}

fn fail_protocol(conn: &mut Conn, error: turnloop_http::Error, fx: &mut Vec<Effect>) {
    if let Some(ex) = take_exchange(conn, fx) {
        fx.push(Effect::Push(PendingHttpEvent::CodedError {
            request_handle: ex.out.request_handle,
            message: format!("Parse Error: {}", error.message),
            code: error.code.to_string(),
        }));
    }
    close(conn, fx);
}

fn premature(conn: &mut Conn, fx: &mut Vec<Effect>) {
    let Some(ex) = take_exchange(conn, fx) else {
        close(conn, fx);
        return;
    };
    close(conn, fx);
    report_premature(ex, fx);
}

fn report_premature(ex: Exchange, fx: &mut Vec<Effect>) {
    let request_handle = ex.out.request_handle;
    if ex.head_delivered {
        // Node: the response is `'aborted'`; the drain builds that error from
        // the `IncomingMessage` it already has.
        fx.push(Effect::Push(PendingHttpEvent::Error {
            request_handle,
            error_message: "aborted".to_string(),
        }));
    } else {
        fx.push(Effect::Push(PendingHttpEvent::CodedError {
            request_handle,
            message: "socket hang up".to_string(),
            code: "ECONNRESET".to_string(),
        }));
    }
}

fn eof(conn: &mut Conn, fx: &mut Vec<Effect>) {
    match conn.phase {
        Phase::Closing => return,
        Phase::Idle | Phase::Connecting => {
            close(conn, fx);
            return;
        }
        Phase::Tunnel => {
            premature(conn, fx);
            return;
        }
        Phase::Open => {}
    }
    if conn.exchange.is_none() {
        close(conn, fx);
        return;
    }
    // A body delimited by the close ends here: the decoder turns EOF into
    // `End`, which the next step delivers.
    if conn.decoder.eof().is_ok() {
        process(conn, fx);
    }
    let still_open = conn.exchange.is_some();
    if still_open {
        premature(conn, fx);
    }
}

pub(super) fn on_eof(conn: &mut Conn) -> Vec<Effect> {
    let mut fx = Vec::new();
    eof(conn, &mut fx);
    fx
}

pub(super) fn on_error(conn: &mut Conn, code: &str, syscall: &str, errno: i64) -> Vec<Effect> {
    let mut fx = Vec::new();
    match conn.phase {
        Phase::Closing => return fx,
        Phase::Idle => {
            close(conn, &mut fx);
            return fx;
        }
        Phase::Connecting => {
            // Node's connect-failure message names the peer:
            // `connect ECONNREFUSED 127.0.0.1:1`, `getaddrinfo ENOTFOUND host`.
            let (message, code, syscall, errno) = crate::transport_error::connect_failure(
                code,
                syscall,
                errno,
                &conn.peer_host,
                conn.peer_port,
            );
            if let Some(ex) = take_exchange(conn, &mut fx) {
                fx.push(Effect::Push(PendingHttpEvent::TransportError {
                    request_handle: ex.out.request_handle,
                    message,
                    code,
                    syscall,
                    errno,
                    peer: Some((conn.peer_host.clone(), conn.peer_port)),
                }));
            }
            close(conn, &mut fx);
            return fx;
        }
        Phase::Tunnel | Phase::Open => {}
    }
    if matches!(code, "ECONNRESET" | "EPIPE" | "ECONNABORTED") {
        premature(conn, &mut fx);
        return fx;
    }
    if let Some(ex) = take_exchange(conn, &mut fx) {
        let message = if syscall.is_empty() {
            code.to_string()
        } else {
            format!("{syscall} {code}")
        };
        fx.push(Effect::Push(PendingHttpEvent::TransportError {
            request_handle: ex.out.request_handle,
            message,
            code: code.to_string(),
            syscall: syscall.to_string(),
            errno,
            peer: None,
        }));
    }
    close(conn, &mut fx);
    fx
}

pub(super) fn on_closed(conn: &mut Conn) -> Vec<Effect> {
    let mut fx = Vec::new();
    if let Some(ex) = take_exchange(conn, &mut fx) {
        report_premature(ex, &mut fx);
    }
    conn.phase = Phase::Closing;
    fx
}
pub(super) fn cancel(conn: &mut Conn, request: Handle) -> Vec<Effect> {
    let mut fx = Vec::new();
    if conn.request() == Some(request) || conn.writer == Some(request) {
        drop(take_exchange(conn, &mut fx));
        close(conn, &mut fx);
    }
    fx
}

/// The Socket's explicit close hook cannot enter the driver. It copies the
/// terminal app outcome, then releases this parser before returning.
pub(super) fn on_destroy(conn: &mut Conn, code: &str, message: &str) -> Vec<Effect> {
    let mut fx = Vec::new();
    fail_coded(conn, message.to_owned(), code, &mut fx);
    fx
}

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;
