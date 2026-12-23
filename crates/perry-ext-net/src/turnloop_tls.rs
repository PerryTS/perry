//! A completion-driven TLS session over a turnloop socket (P5).
//!
//! `tokio_rustls` owns its transport and its own task; a turnloop socket has
//! neither. This is the same rustls state machine driven from the *outside*:
//! the caller feeds it ciphertext as `NET_DATA` completions arrive, takes the
//! ciphertext it wants written, and reads back plaintext — all on the loop
//! thread, inside the dispatch call.
//!
//! The record processing is `turnloop_tls`'s unbuffered core
//! (`rustls::unbuffered`, re-exported by that crate along with the Node
//! error-code mapping). `turnloop_tls::asynchronous::TlsStream` is the
//! futures-io shape of the identical state machine; it is not used here
//! because it needs a `turnloop_io::ExecutorHandle`, and Perry drives its own
//! `turnloop::Loop` (see `docs/turnloop/p5-report.md`, "Why sans-I/O").
//!
//! # Why this unblocks `socket.upgradeToTLS`
//!
//! P1 left every TLS-upgradable socket on tokio because `upgradeToTLS` hands a
//! live `TcpStream` to `tokio_rustls` mid-stream and turnloop does not expose
//! its descriptor. With TLS running *above* the turnloop socket rather than
//! beside it, no descriptor has to move: the same handle keeps carrying bytes
//! and a [`TlsSession`] is installed on top of it. turnloop's descriptor
//! handoff (`Detached::into_fd`, issue #35) would solve the same problem by
//! moving the socket out to tokio; this solves it by never leaving.
//!
//! # GC
//!
//! A session holds only owned `Vec<u8>`s — no JS value, no heap pointer, no GC
//! root. Plaintext is copied into a JS value by the caller's sink, on the
//! owning thread, exactly as a plaintext read already was (P1's rule).

use std::sync::Arc;

use turnloop_tls::rustls::{
    self,
    unbuffered::{ConnectionState, EncodeError, UnbufferedStatus},
};

/// Retained ciphertext scratch. One TLS record is at most ~16 KiB plus
/// overhead; 64 KiB covers a handshake flight without reallocating.
const SCRATCH_CAPACITY: usize = 64 * 1024;
/// Hard cap on unparsed ciphertext, so a peer that never completes a record
/// cannot grow the buffer without bound.
const INPUT_LIMIT: usize = 1024 * 1024;
/// Hard cap on decrypted plaintext the caller has not taken yet. The caller
/// drains it inside the same dispatch, so this only bounds a pathological turn.
const PLAINTEXT_LIMIT: usize = 8 * 1024 * 1024;
/// Ceiling on growing the scratch for one oversized handshake flight. A
/// certificate chain larger than this is not a chain worth completing.
const SCRATCH_LIMIT: usize = 4 * 1024 * 1024;

/// What the caller must know after [`TlsSession::pump`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// The handshake completed during this pump. Reported exactly once.
    pub handshake_done: bool,
    /// The peer sent `close_notify`; no more plaintext will arrive.
    pub peer_closed: bool,
}

/// Retained buffers, separate from the rustls connection so the state returned
/// by `process_tls_records` (which borrows the connection) and the buffers can
/// be held at once.
struct Buffers {
    input: Vec<u8>,
    scratch: Vec<u8>,
    scratch_len: usize,
    out: Vec<u8>,
    plain: Vec<u8>,
    deferred: Vec<u8>,
    transmitted: bool,
    want_close: bool,
    close_sent: bool,
    peer_closed: bool,
    /// rustls asked for a larger output buffer than `scratch` has (a big
    /// certificate chain). Applied before the next `process`, which then hands
    /// back the same `EncodeTlsData` state and succeeds.
    grow_scratch: Option<usize>,
    failed: Option<String>,
}

/// One step's outcome.
enum Action {
    /// Call again.
    Progress,
    /// Nothing more can happen until more ciphertext arrives.
    Blocked,
}

trait Endpoint {
    type Data;
    fn process<'c, 'i>(&'c mut self, input: &'i mut [u8]) -> UnbufferedStatus<'c, 'i, Self::Data>;
    fn handshaking(&self) -> bool;
    fn alpn(&self) -> Option<&[u8]>;
    fn certificates(&self) -> Option<&[rustls::pki_types::CertificateDer<'static>]>;
}

impl Endpoint for rustls::client::UnbufferedClientConnection {
    type Data = rustls::client::ClientConnectionData;
    fn process<'c, 'i>(&'c mut self, input: &'i mut [u8]) -> UnbufferedStatus<'c, 'i, Self::Data> {
        self.process_tls_records(input)
    }
    fn handshaking(&self) -> bool {
        self.is_handshaking()
    }
    fn alpn(&self) -> Option<&[u8]> {
        self.alpn_protocol()
    }
    fn certificates(&self) -> Option<&[rustls::pki_types::CertificateDer<'static>]> {
        self.peer_certificates()
    }
}

impl Endpoint for rustls::server::UnbufferedServerConnection {
    type Data = rustls::server::ServerConnectionData;
    fn process<'c, 'i>(&'c mut self, input: &'i mut [u8]) -> UnbufferedStatus<'c, 'i, Self::Data> {
        self.process_tls_records(input)
    }
    fn handshaking(&self) -> bool {
        self.is_handshaking()
    }
    fn alpn(&self) -> Option<&[u8]> {
        self.alpn_protocol()
    }
    fn certificates(&self) -> Option<&[rustls::pki_types::CertificateDer<'static>]> {
        self.peer_certificates()
    }
}

/// Reports the name each ClientHello asks for. rustls exposes a server's SNI
/// only on its buffered connection; certificate selection sees it on both.
#[derive(Debug)]
struct SniObserver {
    inner: Arc<dyn rustls::server::ResolvesServerCert>,
    requested: Arc<std::sync::OnceLock<String>>,
}

impl rustls::server::ResolvesServerCert for SniObserver {
    fn resolve(
        &self,
        hello: rustls::server::ClientHello<'_>,
    ) -> Option<Arc<rustls::sign::CertifiedKey>> {
        if let Some(name) = hello.server_name() {
            let _ = self.requested.set(name.to_owned());
        }
        self.inner.resolve(hello)
    }

    fn only_raw_public_keys(&self) -> bool {
        self.inner.only_raw_public_keys()
    }
}

enum Session {
    Client(Box<rustls::client::UnbufferedClientConnection>),
    Server(Box<rustls::server::UnbufferedServerConnection>),
}

/// One TLS connection's state, driven by the host.
pub struct TlsSession {
    session: Session,
    /// The name a client verifies its peer against; a server has none.
    server_name: Option<rustls::pki_types::ServerName<'static>>,
    /// The SNI a server's client sent; never set on a client session.
    requested_name: Arc<std::sync::OnceLock<String>>,
    buffers: Buffers,
    handshaking: bool,
    handshake_reported: bool,
}

impl TlsSession {
    /// Native allocations directly retained by the sans-I/O session. Shared
    /// rustls configuration belongs to its configuration owner, not each link.
    pub fn retained_bytes(&self) -> usize {
        let buffers = &self.buffers;
        let connection = match &self.session {
            Session::Client(conn) => std::mem::size_of_val(&**conn),
            Session::Server(conn) => std::mem::size_of_val(&**conn),
        };
        connection
            + buffers.input.capacity()
            + buffers.scratch.capacity()
            + buffers.out.capacity()
            + buffers.plain.capacity()
            + buffers.deferred.capacity()
            + buffers.failed.as_ref().map_or(0, String::capacity)
    }

    /// A client session for `socket.upgradeToTLS` / `tls.connect`.
    pub fn client(
        config: Arc<rustls::ClientConfig>,
        server_name: rustls::pki_types::ServerName<'static>,
    ) -> Result<Self, String> {
        let conn = rustls::client::UnbufferedClientConnection::new(config, server_name.clone())
            .map_err(|e| node_message(&e))?;
        Ok(Self::with(
            Session::Client(Box::new(conn)),
            Some(server_name),
        ))
    }

    /// A server session for an accepted `https` / `tls` connection.
    pub fn server(config: Arc<rustls::ServerConfig>) -> Result<Self, String> {
        let requested = Arc::new(std::sync::OnceLock::new());
        let mut config = (*config).clone();
        config.cert_resolver = Arc::new(SniObserver {
            inner: config.cert_resolver.clone(),
            requested: requested.clone(),
        });
        let conn = rustls::server::UnbufferedServerConnection::new(Arc::new(config))
            .map_err(|e| node_message(&e))?;
        let mut session = Self::with(Session::Server(Box::new(conn)), None);
        session.requested_name = requested;
        Ok(session)
    }

    fn with(session: Session, server_name: Option<rustls::pki_types::ServerName<'static>>) -> Self {
        Self {
            session,
            server_name,
            requested_name: Arc::default(),
            buffers: Buffers {
                input: Vec::with_capacity(16 * 1024),
                scratch: vec![0; SCRATCH_CAPACITY],
                scratch_len: 0,
                out: Vec::with_capacity(8 * 1024),
                plain: Vec::with_capacity(16 * 1024),
                deferred: Vec::new(),
                transmitted: false,
                want_close: false,
                close_sent: false,
                peer_closed: false,
                grow_scratch: None,
                failed: None,
            },
            handshaking: true,
            handshake_reported: false,
        }
    }

    /// The negotiated ALPN protocol, once the handshake has completed.
    pub fn alpn_protocol(&self) -> Option<Vec<u8>> {
        match &self.session {
            Session::Client(c) => c.alpn().map(<[u8]>::to_vec),
            Session::Server(s) => s.alpn().map(<[u8]>::to_vec),
        }
    }

    /// The peer's certificate chain, leaf first, DER-encoded.
    pub fn peer_certificates(&self) -> Option<Vec<Vec<u8>>> {
        let chain = match &self.session {
            Session::Client(c) => c.certificates(),
            Session::Server(s) => s.certificates(),
        }?;
        Some(chain.iter().map(|c| c.as_ref().to_vec()).collect())
    }

    /// The name a client session verifies its peer against, which an HTTPS
    /// request keeps when it sends no SNI.
    pub fn server_name(&self) -> Option<&rustls::pki_types::ServerName<'static>> {
        self.server_name.as_ref()
    }

    /// The SNI host name a server session's client asked for.
    pub fn requested_server_name(&self) -> Option<&str> {
        self.requested_name.get().map(String::as_str)
    }

    pub fn is_client(&self) -> bool {
        matches!(self.session, Session::Client(_))
    }

    pub fn is_handshaking(&self) -> bool {
        self.handshaking
    }

    pub fn resumed(&self) -> bool {
        let kind = match &self.session {
            Session::Client(c) => c.handshake_kind(),
            Session::Server(s) => s.handshake_kind(),
        };
        kind == Some(rustls::HandshakeKind::Resumed)
    }

    /// `"TLSv1.2"` / `"TLSv1.3"`, or `""` before the version is known. The
    /// string Node reports from `socket.getProtocol()`.
    pub fn protocol_version(&self) -> &'static str {
        let version = match &self.session {
            Session::Client(c) => c.protocol_version(),
            Session::Server(s) => s.protocol_version(),
        };
        match version {
            Some(rustls::ProtocolVersion::TLSv1_2) => "TLSv1.2",
            Some(rustls::ProtocolVersion::TLSv1_3) => "TLSv1.3",
            _ => "",
        }
    }

    /// Negotiated suite names used by the ordinary Socket inspection surface.
    pub fn cipher_names(&self) -> Option<(String, String)> {
        let suite = match &self.session {
            Session::Client(c) => c.negotiated_cipher_suite(),
            Session::Server(s) => s.negotiated_cipher_suite(),
        }?;
        let standard = format!("{:?}", suite.suite()).replace("TLS13_", "TLS_");
        let openssl = match standard.as_str() {
            "TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256" => "ECDHE-RSA-AES128-GCM-SHA256",
            "TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384" => "ECDHE-RSA-AES256-GCM-SHA384",
            "TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256" => "ECDHE-ECDSA-AES128-GCM-SHA256",
            "TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384" => "ECDHE-ECDSA-AES256-GCM-SHA384",
            "TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256" => "ECDHE-RSA-CHACHA20-POLY1305",
            "TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256" => "ECDHE-ECDSA-CHACHA20-POLY1305",
            other => other,
        }
        .to_owned();
        Some((openssl, standard))
    }

    pub fn peer_closed(&self) -> bool {
        self.buffers.peer_closed
    }

    /// The terminal failure, if the session has one. A failed session produces
    /// no further plaintext and refuses writes. The string is Node's cause
    /// code followed by rustls's own text.
    pub fn failure(&self) -> Option<&str> {
        self.buffers.failed.as_deref()
    }

    /// Hand ciphertext that arrived on the socket to the session.
    pub fn receive(&mut self, ciphertext: &[u8]) {
        let b = &mut self.buffers;
        if b.failed.is_some() {
            return;
        }
        if b.input.len() + ciphertext.len() > INPUT_LIMIT {
            b.failed = Some("ERR_SSL_PROTOCOL_ERROR: TLS input limit".to_string());
            return;
        }
        b.input.extend_from_slice(ciphertext);
    }

    /// Queue application data. It is encrypted as soon as the handshake allows,
    /// so a `socket.write()` issued during the handshake is not lost.
    pub fn write(&mut self, plaintext: &[u8]) {
        let b = &mut self.buffers;
        if b.failed.is_some() || b.want_close || b.close_sent {
            return;
        }
        b.deferred.extend_from_slice(plaintext);
    }

    /// Ask for `close_notify` to be sent once queued writes have been encrypted.
    pub fn close_notify(&mut self) {
        if self.buffers.failed.is_none() {
            self.buffers.want_close = true;
        }
    }

    /// Whether `close_notify` has been encoded into the output.
    pub fn close_sent(&self) -> bool {
        self.buffers.close_sent
    }

    /// Take the ciphertext that must be written to the socket.
    pub fn take_output(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.buffers.out)
    }

    /// Whether any ciphertext is waiting to be written.
    pub fn has_output(&self) -> bool {
        !self.buffers.out.is_empty()
    }

    /// Take the decrypted application data received so far.
    pub fn take_plaintext(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.buffers.plain)
    }

    /// Run the state machine until it blocks. Bounded: every iteration either
    /// consumes input, produces output, or reaches a terminal/blocked state,
    /// and the two `TransmitTlsData` iterations alternate on `transmitted`.
    pub fn pump(&mut self) -> Progress {
        let mut progress = Progress::default();
        if self.buffers.failed.is_some() {
            return progress;
        }
        // A bound no correct handshake approaches. It exists so a rustls state
        // this code did not anticipate cannot spin the event loop forever.
        for _ in 0..4096 {
            let action = match &mut self.session {
                Session::Client(c) => step(c.as_mut(), &mut self.buffers),
                Session::Server(s) => step(s.as_mut(), &mut self.buffers),
            };
            if self.buffers.failed.is_some() || matches!(action, Action::Blocked) {
                break;
            }
        }
        progress.peer_closed = self.buffers.peer_closed;
        let still = match &self.session {
            Session::Client(c) => c.handshaking(),
            Session::Server(s) => s.handshaking(),
        };
        if self.handshaking && !still && self.buffers.failed.is_none() {
            self.handshaking = false;
            if !self.handshake_reported {
                self.handshake_reported = true;
                progress.handshake_done = true;
            }
        }
        progress
    }
}

fn step<E: Endpoint>(tls: &mut E, b: &mut Buffers) -> Action {
    if let Some(required) = b.grow_scratch.take() {
        // Applied here rather than inside the arm below, where `b` is already
        // borrowed by the rustls state.
        flush_scratch(b);
        b.scratch.resize(required, 0);
    }
    let UnbufferedStatus { discard, state } = tls.process(&mut b.input);
    let mut discard = discard;
    let action = match state {
        Err(error) => {
            b.failed = Some(node_message(&error));
            Action::Blocked
        }
        Ok(ConnectionState::EncodeTlsData(mut encode)) => {
            match encode.encode(&mut b.scratch[b.scratch_len..]) {
                Ok(n) => {
                    b.scratch_len += n;
                    Action::Progress
                }
                // A handshake flight bigger than the retained scratch — a large
                // certificate chain. Ask for the size rustls named and retry;
                // failing here instead would refuse the connection outright.
                Err(EncodeError::InsufficientSize(required)) => {
                    if required.required_size > SCRATCH_LIMIT {
                        b.failed = Some("ERR_SSL_PROTOCOL_ERROR: TLS output limit".to_string());
                        Action::Blocked
                    } else {
                        b.grow_scratch = Some(required.required_size);
                        Action::Progress
                    }
                }
                Err(e) => {
                    b.failed = Some(format!("ERR_SSL_PROTOCOL_ERROR: {e:?}"));
                    Action::Blocked
                }
            }
        }
        Ok(ConnectionState::TransmitTlsData(transmit)) => {
            if b.transmitted {
                transmit.done();
                b.transmitted = false;
            } else {
                // turnloop orders a handle's writes, so moving the encoded
                // bytes into the caller's output queue *is* the transmission
                // as far as ordering goes: nothing encrypted afterwards can
                // overtake them. The caller submits `take_output()` before the
                // next completion is processed.
                flush_scratch(b);
                b.transmitted = true;
            }
            Action::Progress
        }
        Ok(ConnectionState::ReadTraffic(mut read)) => {
            if let Some(record) = read.next_record() {
                match record {
                    Ok(record) => {
                        discard += record.discard;
                        if b.plain.len() + record.payload.len() > PLAINTEXT_LIMIT {
                            b.failed =
                                Some("ERR_SSL_PROTOCOL_ERROR: TLS plaintext limit".to_string());
                        } else {
                            b.plain.extend_from_slice(record.payload);
                        }
                    }
                    Err(e) => b.failed = Some(node_message(&e)),
                }
            }
            Action::Progress
        }
        Ok(ConnectionState::WriteTraffic(mut write)) => {
            if !b.deferred.is_empty() {
                // rustls writes the whole record from offset zero, so the
                // scratch must be free first.
                flush_scratch(b);
                let n = b.deferred.len().min(16384);
                match write.encrypt(&b.deferred[..n], &mut b.scratch) {
                    Ok(len) => {
                        b.scratch_len = len;
                        b.deferred.drain(..n);
                        flush_scratch(b);
                        Action::Progress
                    }
                    Err(e) => {
                        b.failed = Some(format!("ERR_SSL_PROTOCOL_ERROR: {e:?}"));
                        Action::Blocked
                    }
                }
            } else if b.want_close && !b.close_sent {
                flush_scratch(b);
                match write.queue_close_notify(&mut b.scratch) {
                    Ok(len) => {
                        b.scratch_len = len;
                        b.close_sent = true;
                        flush_scratch(b);
                        Action::Progress
                    }
                    Err(e) => {
                        b.failed = Some(format!("ERR_SSL_PROTOCOL_ERROR: {e:?}"));
                        Action::Blocked
                    }
                }
            } else {
                Action::Blocked
            }
        }
        Ok(ConnectionState::BlockedHandshake) => Action::Blocked,
        Ok(ConnectionState::PeerClosed) => {
            b.peer_closed = true;
            Action::Blocked
        }
        Ok(ConnectionState::Closed) => {
            b.peer_closed = true;
            Action::Blocked
        }
        Ok(_) => {
            // `ReadEarlyData` and any state added by a later rustls. Early data
            // is not enabled on either config, so reaching one is a bug, not a
            // peer behaviour: fail the connection rather than spin.
            b.failed = Some("ERR_SSL_PROTOCOL_ERROR: unsupported TLS state".to_string());
            Action::Blocked
        }
    };
    if discard > 0 {
        b.input.drain(..discard.min(b.input.len()));
    }
    // Records encoded during a handshake step are published to the caller even
    // when rustls did not ask for a transmit yet; the ordering guarantee above
    // makes that safe and it keeps the output moving in one turn.
    if b.scratch_len > 0 && !b.transmitted {
        flush_scratch(b);
    }
    action
}

fn flush_scratch(b: &mut Buffers) {
    if b.scratch_len == 0 {
        return;
    }
    b.out.extend_from_slice(&b.scratch[..b.scratch_len]);
    b.scratch_len = 0;
}

/// Node's cause code plus the cause's text, the shape `net`/`tls` already
/// reports for a handshake failure. The text is Node's where the error carries
/// what Node builds it from, and rustls's own otherwise.
pub fn node_message(error: &rustls::Error) -> String {
    let text = match error {
        rustls::Error::InvalidCertificate(rustls::CertificateError::NotValidForNameContext {
            expected,
            presented,
        }) => altname_reason(expected, presented),
        _ => crate::tls::node_cause(error).map(|(_, text)| text.to_string()),
    };
    let text = text.unwrap_or_else(|| error.to_string());
    format!("{}: {text}", node_code(error))
}

/// The reason Node's `tls.checkServerIdentity` gives for a name the certificate
/// does not cover, rebuilt from the names rustls reports. `presented` holds
/// webpki's `Debug` form of each subjectAltName entry (`DnsName("a")`,
/// `IpAddress(1.2.3.4)`, `UniformResourceIdentifier("u")`); Node lists them in
/// OpenSSL's `subjectaltname` spelling. An entry webpki keeps no value for (an
/// email address, a directory name) is left out. `None` when Node's reason
/// names the subject CN (a certificate without a DNS name), which rustls does
/// not report.
fn altname_reason(
    expected: &rustls::pki_types::ServerName<'_>,
    presented: &[String],
) -> Option<String> {
    let inner = |name: &str, head: &str| {
        let rest = name.strip_prefix(head)?;
        rest.strip_suffix("\")")
            .or_else(|| rest.strip_suffix(')'))
            .map(str::to_owned)
    };
    let (mut has_dns, mut ips, mut altnames) = (false, Vec::new(), Vec::new());
    for name in presented {
        if let Some(host) = inner(name, "DnsName(\"") {
            has_dns = true;
            altnames.push(format!("DNS:{host}"));
        } else if let Some(ip) = inner(name, "IpAddress(") {
            // OpenSSL prints an IPv6 SAN as eight `%X` groups; Node's IP list
            // holds the canonical form.
            match ip.parse::<std::net::IpAddr>() {
                Ok(std::net::IpAddr::V6(v6)) => {
                    let groups: Vec<String> =
                        v6.segments().iter().map(|g| format!("{g:X}")).collect();
                    altnames.push(format!("IP Address:{}", groups.join(":")));
                    ips.push(v6.to_string());
                }
                _ => {
                    altnames.push(format!("IP Address:{ip}"));
                    ips.push(ip);
                }
            }
        } else if let Some(uri) = inner(name, "UniformResourceIdentifier(\"") {
            altnames.push(format!("URI:{uri}"));
        }
    }
    match expected {
        rustls::pki_types::ServerName::IpAddress(ip) => Some(format!(
            "IP: {} is not in the cert's list: {}",
            std::net::IpAddr::from(*ip),
            ips.join(", ")
        )),
        rustls::pki_types::ServerName::DnsName(host) if has_dns => Some(format!(
            "Host: {}. is not in the cert's altnames: {}",
            // Node drops a fully qualified name's own dot before adding one.
            host.as_ref().trim_end_matches('.'),
            altnames.join(", ")
        )),
        _ => None,
    }
}

/// Parse a Node `servername` into the rustls type, keeping Node's error text.
///
/// An IP literal is a valid `ServerName` but must not be sent as SNI; rustls
/// handles that itself once the name is built from the address.
pub fn server_name(name: &str) -> Result<rustls::pki_types::ServerName<'static>, String> {
    rustls::pki_types::ServerName::try_from(name.to_string())
        .map_err(|_| format!("ERR_TLS_CERT_ALTNAME_INVALID: invalid servername {name:?}"))
}

/// A [`TlsSession::failure`] as Node's `err.code` and `err.message`. Node
/// reports a handshake failure as an `Error` carrying `.code` and OpenSSL's
/// text; rustls has its own text, so the codes Node users test for get Node's
/// words and anything else keeps rustls's.
pub fn node_failure(failure: &str) -> (&str, String) {
    let (code, rustls_message) = failure
        .split_once(':')
        .unwrap_or(("ERR_TLS_HANDSHAKE_FAILED", failure));
    let rustls_message = rustls_message.trim_start();
    let message = match code {
        "DEPTH_ZERO_SELF_SIGNED_CERT" => "self-signed certificate".to_string(),
        "UNABLE_TO_VERIFY_LEAF_SIGNATURE" => "unable to verify the first certificate".to_string(),
        "CERT_HAS_EXPIRED" => "certificate has expired".to_string(),
        "CERT_NOT_YET_VALID" => "certificate is not yet valid".to_string(),
        "CERT_REVOKED" => "certificate revoked".to_string(),
        "ERR_TLS_CERT_ALTNAME_INVALID" => {
            format!("Hostname/IP does not match certificate's altnames: {rustls_message}")
        }
        _ => rustls_message.to_string(),
    };
    (code, message)
}

/// Node's cause code alone, for `err.code`.
pub fn node_code(error: &rustls::Error) -> &'static str {
    crate::tls::node_cause(error)
        .map(|(code, _)| code)
        .unwrap_or_else(|| turnloop_tls::node_error_code(error))
}

/// Construct a pure client codec for an independently owned phase-C transport.
/// The caller stores this session in its existing connection record and owns
/// all driver submissions; this function has no transport or JS side effects.
/// Without a `ca` the platform's roots are trusted; an empty one trusts nothing.
pub fn open_client_session(
    servername: &str,
    verify: bool,
    alpn: Vec<Vec<u8>>,
    ca: Option<Vec<Vec<u8>>>,
) -> Result<TlsSession, String> {
    let config = crate::tls::TlsClientConfigData::for_alpn(alpn, ca);
    let config = crate::tls::build_client_config(verify, Some(&config))?;
    TlsSession::client(config, server_name(servername)?)
}

#[cfg(test)]
mod node_failure_tests {
    use super::{altname_reason, node_failure};
    use rustls::pki_types::ServerName;

    #[test]
    fn node_codes_get_node_text() {
        assert_eq!(
            node_failure("UNABLE_TO_VERIFY_LEAF_SIGNATURE: x"),
            (
                "UNABLE_TO_VERIFY_LEAF_SIGNATURE",
                "unable to verify the first certificate".to_string()
            )
        );
        assert_eq!(
            node_failure("ERR_SSL_PROTOCOL_ERROR: rustls text"),
            ("ERR_SSL_PROTOCOL_ERROR", "rustls text".to_string())
        );
        assert_eq!(
            node_failure("no code"),
            ("ERR_TLS_HANDSHAKE_FAILED", "no code".to_string())
        );
    }

    // Node 26.12.1 on a leaf with SANs DNS:localhost, IP:10.0.0.1, IP:::1,
    // URI:spiffe://x/y, email:a@b.c (webpki reports the email as `Unsupported`).
    #[test]
    fn altname_reason_is_node_check_server_identity_text() {
        let presented: Vec<String> = [
            "DnsName(\"localhost\")",
            "IpAddress(10.0.0.1)",
            "IpAddress(0::1)",
            "UniformResourceIdentifier(\"spiffe://x/y\")",
            "Unsupported(0x01)",
        ]
        .map(str::to_string)
        .to_vec();
        let dns = ServerName::try_from("example.com").unwrap();
        assert_eq!(
            altname_reason(&dns, &presented).unwrap(),
            "Host: example.com. is not in the cert's altnames: DNS:localhost, \
             IP Address:10.0.0.1, IP Address:0:0:0:0:0:0:0:1, URI:spiffe://x/y"
        );
        let ip = ServerName::try_from("127.0.0.1").unwrap();
        assert_eq!(
            altname_reason(&ip, &presented).unwrap(),
            "IP: 127.0.0.1 is not in the cert's list: 10.0.0.1, ::1"
        );
        // Node names the subject CN here; rustls does not report it.
        assert_eq!(
            altname_reason(&dns, &["IpAddress(10.0.0.1)".to_string()]),
            None
        );
    }
}
