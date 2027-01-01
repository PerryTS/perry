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
//! `turnloop::Loop`.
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

use perry_tls_session::exporter::{ExportError, Exporter};

use crate::server_tls::{Accepted, ServerTls};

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
    /// The most plaintext of a record.
    max_fragment: usize,
    transmitted: bool,
    want_close: bool,
    close_sent: bool,
    peer_closed: bool,
    /// rustls asked for a larger output buffer than `scratch` has (a big
    /// certificate chain). Applied before the next `process`, which then hands
    /// back the same `EncodeTlsData` state and succeeds.
    grow_scratch: Option<usize>,
    failed: Option<String>,
    /// The certificate of the server that `failed` says is another host's.
    other_host: Option<Vec<u8>>,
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

enum Session {
    Client(Box<rustls::client::UnbufferedClientConnection>),
    Server(Box<rustls::server::UnbufferedServerConnection>),
    /// A server that still asks the program what to handshake with.
    Unstarted,
}

/// One TLS connection's state, driven by the host.
pub struct TlsSession {
    session: Session,
    /// The name a client verifies its peer against; a server has none.
    server_name: Option<rustls::pki_types::ServerName<'static>>,
    /// The server's side of the connection; a client session has none.
    accepted: Option<Arc<Accepted>>,
    /// What a client whose program judges the server's name asks it with.
    asked: Option<Box<Asked>>,
    /// What `getSession()` gives out; only a client of `tls.connect` has it.
    pub(crate) resumable: Option<Box<crate::tls::sessions::Resumable>>,
    exporter: Exporter,
    buffers: Buffers,
    handshaking: bool,
    handshake_reported: bool,
}

fn server_connection(mut config: Arc<rustls::ServerConfig>) -> Result<(Session, Exporter), String> {
    let exporter = Exporter::server(&mut config);
    let conn =
        rustls::server::UnbufferedServerConnection::new(config).map_err(|e| node_message(&e))?;
    Ok((Session::Server(Box::new(conn)), exporter))
}

impl TlsSession {
    /// Native allocations directly retained by the sans-I/O session. Shared
    /// rustls configuration belongs to its configuration owner, not each link.
    pub fn retained_bytes(&self) -> usize {
        let buffers = &self.buffers;
        let connection = match &self.session {
            Session::Client(conn) => std::mem::size_of_val(&**conn),
            Session::Server(conn) => std::mem::size_of_val(&**conn),
            Session::Unstarted => 0,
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
        mut config: Arc<rustls::ClientConfig>,
        server_name: rustls::pki_types::ServerName<'static>,
    ) -> Result<Self, String> {
        let exporter = Exporter::client(&mut config);
        let conn = rustls::client::UnbufferedClientConnection::new(config, server_name.clone())
            .map_err(|e| node_message(&e))?;
        Ok(Self::with(
            Session::Client(Box::new(conn)),
            Some(server_name),
            exporter,
        ))
    }

    /// A server session for an accepted `https` / `tls` connection. One whose
    /// server has callbacks begins with [`TlsSession::start`].
    pub fn server(tls: &Arc<ServerTls>) -> Result<Self, String> {
        let accepted = tls.accepted();
        let mut session = if tls.asks() {
            Self::with(Session::Unstarted, None, Exporter::default())
        } else {
            Self::server_over(accepted.config())?
        };
        session.accepted = Some(accepted);
        Ok(session)
    }

    /// The callbacks of the server answered: the handshake can begin.
    pub fn start(&mut self) -> Result<(), String> {
        if let Some(accepted) = &self.accepted {
            (self.session, self.exporter) = server_connection(accepted.config())?;
        }
        Ok(())
    }

    /// A server session that vouches for no client.
    pub(crate) fn server_over(config: Arc<rustls::ServerConfig>) -> Result<Self, String> {
        let (session, exporter) = server_connection(config)?;
        Ok(Self::with(session, None, exporter))
    }

    fn with(
        session: Session,
        server_name: Option<rustls::pki_types::ServerName<'static>>,
        exporter: Exporter,
    ) -> Self {
        Self {
            session,
            server_name,
            accepted: None,
            asked: None,
            resumable: None,
            exporter,
            buffers: Buffers {
                input: Vec::with_capacity(16 * 1024),
                scratch: vec![0; SCRATCH_CAPACITY],
                scratch_len: 0,
                out: Vec::with_capacity(8 * 1024),
                plain: Vec::with_capacity(16 * 1024),
                deferred: Vec::new(),
                max_fragment: 16_384,
                transmitted: false,
                want_close: false,
                close_sent: false,
                peer_closed: false,
                grow_scratch: None,
                failed: None,
                other_host: None,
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
            Session::Unstarted => None,
        }
    }

    /// The peer's certificate chain, leaf first, DER-encoded.
    pub fn peer_certificates(&self) -> Option<Vec<Vec<u8>>> {
        let chain = match &self.session {
            Session::Client(c) => c.certificates(),
            Session::Server(s) => s.certificates(),
            Session::Unstarted => None,
        }?;
        Some(chain.iter().map(|c| c.as_ref().to_vec()).collect())
    }

    /// The name a client session verifies its peer against, which an HTTPS
    /// request keeps when it sends no SNI.
    pub fn server_name(&self) -> Option<&rustls::pki_types::ServerName<'static>> {
        self.server_name.as_ref()
    }

    /// The server a `checkServerIdentity` has to judge, once the handshake is
    /// done. As in Node it is asked only about a chain that verified.
    pub fn peer_to_judge(&self) -> Option<PeerToJudge> {
        let asked = self.asked.as_deref()?;
        let facts = crate::tls::HandshakeFacts::from_session(
            self,
            &asked.host,
            asked.rejects,
            Some(&asked.config),
        );
        facts.authorized.then(|| PeerToJudge {
            host: asked.host.clone(),
            rejects: asked.rejects,
            certificate: facts.peer,
            issuers: facts.issuers,
        })
    }

    pub(crate) fn accepted(&self) -> Option<&Arc<Accepted>> {
        self.accepted.as_ref()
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
            Session::Unstarted => None,
        };
        kind == Some(rustls::HandshakeKind::Resumed)
    }

    /// `"TLSv1.2"` / `"TLSv1.3"`, or `""` before the version is known. The
    /// string Node reports from `socket.getProtocol()`.
    pub fn protocol_version(&self) -> &'static str {
        let version = match &self.session {
            Session::Client(c) => c.protocol_version(),
            Session::Server(s) => s.protocol_version(),
            Session::Unstarted => None,
        };
        match version {
            Some(rustls::ProtocolVersion::TLSv1_2) => "TLSv1.2",
            Some(rustls::ProtocolVersion::TLSv1_3) => "TLSv1.3",
            _ => "",
        }
    }

    /// Negotiated suite names used by the ordinary Socket inspection surface.
    pub fn cipher_names(&self) -> Option<(String, String)> {
        Some(perry_tls_session::cipher_names(self.suite()?.suite()))
    }

    fn suite(&self) -> Option<rustls::SupportedCipherSuite> {
        match &self.session {
            Session::Client(c) => c.negotiated_cipher_suite(),
            Session::Server(s) => s.negotiated_cipher_suite(),
            Session::Unstarted => None,
        }
    }

    /// `socket.exportKeyingMaterial()`.
    pub fn export_keying_material(
        &self,
        length: usize,
        label: &[u8],
        context: Option<&[u8]>,
    ) -> Result<Vec<u8>, ExportError> {
        let suite = self.suite().filter(|_| !self.handshaking);
        self.exporter.export(suite, length, label, context)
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

    /// Set when the session failed because the certificate is another host's.
    pub fn other_host(&self) -> Option<OtherHost> {
        Some(OtherHost {
            host: self.server_name.as_ref()?.to_str().into_owned(),
            certificate: self.buffers.other_host.clone()?,
        })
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
        if self.is_client() {
            self.exporter.server_sent(ciphertext);
        }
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

    pub(crate) fn set_max_fragment(&mut self, size: usize) {
        self.buffers.max_fragment = size;
    }

    /// Whether bytes of [`TlsSession::write`] are not encrypted yet.
    pub fn writes_wait(&self) -> bool {
        !self.buffers.deferred.is_empty()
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
        let out = std::mem::take(&mut self.buffers.out);
        if !self.is_client() {
            self.exporter.server_sent(&out);
        }
        out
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
        // A write takes one step for each record.
        for _ in 0..4096 + self.buffers.deferred.len() / self.buffers.max_fragment {
            let action = match &mut self.session {
                Session::Client(c) => step(c.as_mut(), &mut self.buffers),
                Session::Server(s) if perry_tls_session::needs_header(s, &self.buffers.input) => {
                    break;
                }
                Session::Server(s) => step(s.as_mut(), &mut self.buffers),
                Session::Unstarted => break,
            };
            if self.buffers.failed.is_some() || matches!(action, Action::Blocked) {
                break;
            }
        }
        if let Session::Server(s) = &mut self.session
            && self.buffers.failed.is_some()
        {
            drain_alert(s.as_mut(), &mut self.buffers);
        }
        progress.peer_closed = self.buffers.peer_closed;
        let still = match &self.session {
            Session::Client(c) => c.handshaking(),
            Session::Server(s) => s.handshaking(),
            Session::Unstarted => true,
        };
        if self.handshaking && !still && self.buffers.failed.is_none() {
            self.handshaking = false;
            // TLS 1.3, or a server that issued none: let the configuration go.
            self.resumable.take_if(|it| !it.has_session());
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
            b.other_host = perry_tls_session::verify::name_mismatch(&error)
                .map(|mismatch| mismatch.leaf.clone());
            b.failed = Some(match perry_tls_session::not_tls_code(&error, &b.input) {
                Some(code) => format!("{code}: {error}"),
                None => node_message(&error),
            });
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
                let n = b.deferred.len().min(b.max_fragment);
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

/// The alert that tells a refused client why. rustls queues it in the call that
/// returns the error, and gives it out in the next ones.
fn drain_alert(tls: &mut rustls::server::UnbufferedServerConnection, b: &mut Buffers) {
    flush_scratch(b);
    // Without queued output `process` would read the rejected input again.
    while tls.wants_write() {
        let UnbufferedStatus { discard, state } = tls.process(&mut b.input);
        match state {
            Ok(ConnectionState::EncodeTlsData(mut encode)) => {
                let Ok(length) = encode.encode(&mut b.scratch) else {
                    return;
                };
                b.out.extend_from_slice(&b.scratch[..length]);
            }
            Ok(ConnectionState::TransmitTlsData(transmit)) => transmit.done(),
            _ => return,
        }
        b.input.drain(..discard.min(b.input.len()));
    }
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
    let text = perry_tls_session::verify::node_text(error);
    format!("{}: {text}", node_code(error))
}

/// A server refused because its certificate is for other hosts.
#[derive(Clone, Debug)]
pub struct OtherHost {
    pub host: String,
    pub certificate: Vec<u8>,
}

impl OtherHost {
    /// What `tls.checkServerIdentity` returns for it.
    pub fn error(&self) -> Option<f64> {
        unsafe extern "C" {
            fn js_tls_identity_error(
                host: *const u8,
                host_len: usize,
                certificate: *const u8,
                certificate_len: usize,
            ) -> f64;
        }
        // SAFETY: both slices live through the call.
        let error = unsafe {
            js_tls_identity_error(
                self.host.as_ptr(),
                self.host.len(),
                self.certificate.as_ptr(),
                self.certificate.len(),
            )
        };
        Some(error).filter(|it| perry_ffi::JsValue::from_bits(it.to_bits()).is_pointer())
    }
}

struct Asked {
    host: String,
    rejects: bool,
    config: crate::tls::TlsClientConfigData,
}

/// A server with a verified chain, whose name the program judges.
pub struct PeerToJudge {
    host: String,
    /// Whether a refusal ends the connection (`rejectUnauthorized`).
    pub rejects: bool,
    certificate: Vec<u8>,
    issuers: crate::PeerIssuers,
}

impl PeerToJudge {
    /// What `callback(host, certificate)` returns, or `Err` with what it threw.
    pub fn ask(&self, callback: f64) -> Result<f64, f64> {
        unsafe extern "C" {
            fn js_tls_ask_identity(
                callback: f64,
                host: *const u8,
                host_len: usize,
                certificate: *const u8,
                certificate_len: usize,
                sent: *const u8,
                sent_len: usize,
                trusted: *const u8,
                trusted_len: usize,
                default_roots: i32,
                threw: &mut i32,
            ) -> f64;
        }
        let mut threw = 0;
        let (host, certificate) = (self.host.as_bytes(), &self.certificate);
        let (sent, trusted) = (&self.issuers.sent, &self.issuers.trusted);
        // SAFETY: every slice lives through the call.
        let answer = unsafe {
            js_tls_ask_identity(
                callback,
                host.as_ptr(),
                host.len(),
                certificate.as_ptr(),
                certificate.len(),
                sent.as_ptr(),
                sent.len(),
                trusted.as_ptr(),
                trusted.len(),
                i32::from(self.issuers.trusts_default_roots),
                &mut threw,
            )
        };
        if threw != 0 { Err(answer) } else { Ok(answer) }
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

/// A [`node_message`] as Node's `err.code` and `err.message`.
pub fn node_failure(failure: &str) -> (&str, String) {
    let (code, text) = failure
        .split_once(':')
        .unwrap_or(("ERR_TLS_HANDSHAKE_FAILED", failure));
    (code, text.trim_start().to_owned())
}

pub use perry_tls_session::verify::node_code;

/// Construct a pure client codec for an independently owned phase-C transport.
/// The caller stores this session in its existing connection record and owns
/// all driver submissions; this function has no transport or JS side effects.
/// With `custom_identity` the caller must ask the program about
/// [`TlsSession::peer_to_judge`] before it uses the connection.
pub fn open_client_session(
    servername: &str,
    verify: bool,
    alpn: Vec<Vec<u8>>,
    context: crate::ClientContext,
    custom_identity: bool,
) -> Result<TlsSession, String> {
    let data = crate::tls::TlsClientConfigData::for_alpn(alpn, context, custom_identity);
    let data = data.with_verifier();
    let config = crate::tls::build_client_config(verify, Some(&data))?;
    let mut session = TlsSession::client(config, server_name(servername)?)?;
    session.asked = custom_identity.then(|| {
        Box::new(Asked {
            host: servername.to_owned(),
            rejects: verify,
            config: data,
        })
    });
    Ok(session)
}

#[cfg(test)]
mod node_failure_tests {
    use super::node_failure;

    #[test]
    fn a_failure_is_its_code_and_text() {
        assert_eq!(
            node_failure("ERR_SSL_PROTOCOL_ERROR: rustls text"),
            ("ERR_SSL_PROTOCOL_ERROR", "rustls text".to_string())
        );
        assert_eq!(
            node_failure("no code"),
            ("ERR_TLS_HANDSHAKE_FAILED", "no code".to_string())
        );
    }
}
