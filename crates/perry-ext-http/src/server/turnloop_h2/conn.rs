//! One turnloop-backed HTTP/2 connection — server or client.
//!
//! The whole session lives on the loop-owning thread: bytes arrive as a
//! `NET_DATA` completion, `turnloop_http::http2::Connection` turns them into
//! events, each event is applied to per-stream state, and the frames the core
//! produced are written back. There is no task, no channel and no cross-thread
//! notify anywhere on that path.
//!
//! ## The receive loop, and its sharp edge
//!
//! `Connection::receive` returns a `Step { consumed, event }` and **both halves
//! can be zero-ish independently**:
//!
//! * `consumed == 0, event == None` — a partial client preface or a partial
//!   frame. The only correct response is to stop and wait for more bytes;
//!   looping on "there is still input" spins forever.
//! * `consumed > 0, event == None` — a SETTINGS **ack**, a PRIORITY frame, an
//!   unknown frame type, or the preface itself. Real progress with nothing to
//!   report, and a host that stops here stalls the connection.
//!
//! So the loop condition is `consumed > 0 || event.is_some()`, which is what
//! `turnloop_http::asynchronous`'s own driver uses. (This is the HTTP/2
//! analogue of the `http1::Decoder` zero-consume `Event::End` trap
//! PerryTS/turnloop#50 records; the shape differs, the lesson does not.)
//!
//! The second edge is `Event::Data { bytes }`, which **borrows the input
//! buffer**. Every event is therefore copied into an owned [`Owned`] before the
//! buffer is drained — which the GC rule wanted anyway, since the bytes have to
//! become a JS `Buffer` eventually.
//!
//! The third is that a `receive` that **errors** has already queued a GOAWAY
//! into `core.output()`. Returning without flushing sends a peer nothing at
//! all, and h2spec asks for that frame by error code on ~60 of its tests.
//!
//! ## The pre-scan, and the three things it recovers
//!
//! Every frame is decoded **twice**: once by [`peek_frame`] here, once by the
//! core. The second decode is the authoritative one; the first exists because
//! three facts a `node:http2` session has to surface did not leave
//! `Connection` when this was written:
//!
//! * **a SETTINGS acknowledgement** — consumed with `event: None`, so
//!   `session.settings(obj, cb)` had nothing to fire its callback on;
//! * **GOAWAY's opaque data** — `Event::Goaway` carried `last_stream` and
//!   `code` only, and Node's `'goaway'` listener receives a third argument;
//! * **the peer's SETTINGS values** — `Event::Settings` was a unit variant, so
//!   `session.remoteSettings` would stay at its defaults forever.
//!
//! **turnloop-http 0.1.0-alpha.7 now carries all three** — `Event::SettingsAck`
//! is an event, `Event::Goaway` has a `debug` field, and `Event::Settings`
//! carries a `SettingsFrame`. The pre-scan was deliberately left in place at
//! that bump rather than unwound: it is also what withholds the frame class
//! described next, and moving three `node:http2`-visible surfaces onto a new
//! source is a behaviour change that wants its own commit and its own h2spec
//! run. Treat the list above as the reason the pre-scan EXISTS, not as a
//! current statement about the core's API.
//!
//! The pre-scan also *withholds* one frame class from the core. `Connection`
//! tracks exactly one outstanding SETTINGS (its own, from the constructor) and
//! answers a second acknowledgement with `protocol("unsolicited SETTINGS
//! ack")`, which is a **connection** error. A `session.settings()` frame is
//! therefore acknowledged by the peer into a core that would kill the session
//! for it, so this module counts the SETTINGS frames it sent out of band and
//! eats exactly that many acks before the core sees them.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use perry_ffi::turnloop_net as tl;
use turnloop_http::http1::Header;
use turnloop_http::http2::{self, Event, HeadersKind, Role};

use crate::server::http2_server::{Http2PendingEvent, origin_frames, push_h2_event};
use crate::server::http2_session_settings::Http2SettingsState;

use super::budget::{PeerBudget, SettingsEntries, WaitingAcks};
use super::stream::{self, H2Stream};
use super::target::Target;
use super::window;

/// Node's `settingsTimeout`: how long a peer has to acknowledge our SETTINGS.
const SETTINGS_TIMEOUT_MS: u64 = 10_000;

/// What the connection's single turnloop deadline currently means.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Timer {
    None,
    /// Waiting for the peer's SETTINGS acknowledgement.
    Settings,
}

/// An [`Event`] with its borrowed bytes copied out, so the input buffer can be
/// drained before the event is applied.
pub(crate) enum Owned {
    Settings,
    Headers {
        stream: u32,
        headers: Vec<Header>,
        end_stream: bool,
        /// Which of the three header blocks this is. The core enforces the
        /// distinction, so this is carried rather than re-derived here.
        kind: HeadersKind,
    },
    Data {
        stream: u32,
        bytes: Vec<u8>,
        end_stream: bool,
    },
    Reset {
        stream: u32,
        code: u32,
    },
    Goaway {
        last_stream: u32,
        code: u32,
    },
    Ping {
        ack: bool,
        data: [u8; 8],
    },
    /// A stream not processed after a graceful GOAWAY. Carried so the match is
    /// exhaustive and the decision is visible; answering it would diverge from
    /// Node, which sends nothing.
    Unprocessed,
    /// The peer acknowledged our SETTINGS. Before turnloop-http 0.1.0-alpha.7
    /// this was a silent step inside the decoder rather than an event, so
    /// nothing here ever observed it; it is carried (and ignored) to keep that
    /// behaviour explicit rather than to start acting on it. The round-trip
    /// timing the ack now makes measurable is unused — `session.ping()` is the
    /// surface Node exposes for that.
    SettingsAck,
    WindowUpdate,
    /// The server promised a response on `promised`. Perry has no surface for a
    /// pushed stream yet, so the promise is declined (see `apply`).
    PushPromise {
        promised: u32,
    },
}

fn own_event(event: Event<'_>) -> Owned {
    match event {
        // alpha.7 gave `Settings` the peer's actual parameters
        // (`SettingsFrame`). Still discarded here: `session.remoteSettings` is
        // served from `stream::on_peer_settings`'s own view of the applied
        // settings, so reading them off the frame would be a second source of
        // the same truth. See the `remoteSettings` note below.
        Event::Settings(_) => Owned::Settings,
        Event::SettingsAck(_) => Owned::SettingsAck,
        Event::Headers {
            stream,
            headers,
            end_stream,
            kind,
        } => Owned::Headers {
            stream,
            headers,
            end_stream,
            kind,
        },
        Event::Data {
            stream,
            bytes,
            end_stream,
        } => Owned::Data {
            stream,
            bytes: bytes.to_vec(),
            end_stream,
        },
        // A stream the peer opened after our graceful GOAWAY, above the last
        // id that GOAWAY named, with nothing sent for it. RFC 9113 §6.8 calls
        // such a stream "not processed" and expects the peer to retry it on a
        // new connection.
        //
        // Node emits NO FRAME AT ALL here — measured against Node 26.5.1 with
        // a raw peer: no RST_STREAM, no GOAWAY, the session stays alive and the
        // request never reaches the application. turnloop-http deliberately
        // does not answer for us, because a frame it emitted could not be
        // un-emitted. So matching Node means doing nothing, and the event is
        // dropped rather than turned into a reset.
        //
        // This is worth stating because the opposite was believed here first:
        // a REFUSED_STREAM reset was proposed on the assumption Node sends one,
        // and measurement against a raw peer showed it does not.
        Event::Unprocessed { .. } => Owned::Unprocessed,
        Event::Reset { stream, code } => Owned::Reset { stream, code },
        // `..` drops alpha.7's new `debug` (RFC 9113 §6.8 Additional Debug
        // Data). Node surfaces it as the `'goaway'` handler's third argument;
        // wiring it through is a behaviour ADDITION, so it is deliberately not
        // done in a dependency bump. See the `Additional Debug Data` note below.
        Event::Goaway {
            last_stream, code, ..
        } => Owned::Goaway { last_stream, code },
        Event::Ping { ack, data } => Owned::Ping { ack, data },
        Event::WindowUpdate { .. } => Owned::WindowUpdate,
        Event::PushPromise { promised, .. } => Owned::PushPromise { promised },
    }
}

/// One HTTP/2 connection, server-side or client-side.
/// The TLS a `http2.connect('https://…')` session needs.
///
/// Deliberately not `rustls` types: the configuration this asks for is
/// "verify this name, offer `h2`", and `perry_ext_net::turnloop_tls_io`'s
/// public client installer is the one place that turns it into a session.
#[derive(Clone, Debug)]
pub(crate) struct ClientTls {
    /// The name verified against the certificate and sent as SNI.
    pub(crate) servername: String,
    /// Node's `rejectUnauthorized`. `false` accepts any certificate.
    pub(crate) verify: bool,
    /// What the secure context of the options decides.
    pub(crate) context: perry_ext_net::ClientContext,
    /// The program's `checkServerIdentity` judges the name instead.
    pub(crate) custom_identity: bool,
}

/// What the options of `http2.connect()` decide.
#[derive(Default)]
pub(crate) struct ClientOptions {
    pub(crate) tls: Option<ClientTls>,
    /// [`perry_ext_net::single_family`] of the options.
    pub(crate) single_family: Option<u8>,
    pub(crate) settings: Http2SettingsState,
    pub(crate) entries: SettingsEntries,
}

pub(crate) struct H2Conn {
    /// A phase-C client transport id; zero for a Socket-owned server codec.
    pub(crate) id: i64,
    /// Whole frames on their way to the transport, oldest first.
    pub(super) wire: Vec<Vec<u8>>,
    pub(super) deadline: Option<Option<u64>>,
    pub(crate) role: Role,
    /// The `Http2SecureServer` handle; zero on a client session.
    pub(crate) server_handle: i64,
    /// The `Http2SessionHandle` this connection is the transport for.
    pub(crate) session_handle: i64,
    /// `None` until the transport is ready (a client before `NET_CONNECT`, or
    /// either side before a TLS handshake completes) and after a fatal error.
    pub(crate) core: Option<http2::Connection>,
    pub(crate) input: Vec<u8>,
    pub(crate) streams: Vec<H2Stream>,
    pub(crate) secure: bool,
    pub(crate) handshaking: bool,
    pub(crate) connecting: bool,
    /// What a `https://` client session installs once the socket is up. Taken
    /// by `on_connect`; `None` on a server connection, whose TLS configuration
    /// belongs to the listener and is installed at accept time instead.
    pub(crate) client_tls: Option<Box<ClientTls>>,
    pub(crate) tls_session: Option<perry_ext_net::turnloop_tls::TlsSession>,
    pub(crate) alpn: Option<Vec<u8>>,
    pub(crate) peer_address: String,
    pub(crate) peer_port: u16,
    /// What the session's `blockList` said of the first address it was asked
    /// about: `Err` has the address that it refused.
    pub(crate) first_address: Option<Result<(), String>>,
    /// The addresses of the peer's name that failed, with the code of each.
    pub(crate) failed_attempts: Vec<(String, tl::Endpoint)>,
    /// Of `failed_attempts`, the error tells only the first of this family (0
    /// for any) when the options ask for one address.
    pub(crate) single_family: Option<u8>,
    pub(crate) timer: Timer,
    pub(crate) draining: bool,
    pub(crate) closing: bool,
    pub(crate) read_eof: bool,
    pub(crate) destroyed: bool,
    /// `session.close()` waits for the client streams that are not open yet.
    pub(crate) shutdown_due: bool,
    /// Counts the placeholder ids of those streams.
    pub(crate) last_pending: u32,
    /// The newest stream the peer opened, or zero.
    pub(crate) last_peer: u32,
    /// The last stream this side opened, zero for none.
    pub(crate) last_own: u32,
    /// The GOAWAY of a `session.close()` is sent.
    pub(crate) said_goodbye: bool,
    /// The last GOAWAY, which Node sends when it destroys the session, is sent.
    pub(crate) said_farewell: bool,
    pub(crate) leaving: Leaving,
    pub(crate) idle: perry_ext_net::native_transport::Inactivity,
    /// The last stream that a GOAWAY of the program named: a later one names
    /// no higher.
    pub(crate) goaway_last: u32,
    /// `allowHTTP1` for a server connection that negotiates `http/1.1`.
    pub(crate) allow_http1: bool,
    pub(crate) settings: Http2SettingsState,
    /// Whether the client preface has been consumed, so [`peek_frame`] may
    /// start reading frame headers out of the buffer. Always true for a client,
    /// which never receives one.
    pub(crate) preface_done: bool,
    /// Whether the core's own constructor SETTINGS has been acknowledged. Until
    /// it has, an ack belongs to the core and must not be eaten.
    pub(crate) core_settings_acked: bool,
    /// SETTINGS frames this module wrote out of band (`session.settings()`)
    /// whose acknowledgement has not arrived. See the module docs.
    pub(crate) owed_settings_acks: u32,
    /// Our preface and first SETTINGS, which leave with the first flush.
    pub(crate) opening: Vec<u8>,
    /// GOAWAY opaque data captured by the pre-scan, for the `'goaway'` event.
    /// `Event::Goaway` gained a `debug` field in turnloop-http alpha.7; this
    /// remains the source (see the module docs' pre-scan note).
    pub(crate) goaway_opaque: Vec<u8>,
    /// The peer's SETTINGS values captured by the pre-scan, for the
    /// `'remoteSettings'` event. `Event::Settings` carries a `SettingsFrame`
    /// since turnloop-http alpha.7; this remains the source (see the module
    /// docs' pre-scan note).
    pub(crate) peer_settings: Option<Http2SettingsState>,
    /// Connection-level frames JS asked for before the transport was ready.
    ///
    /// `http2.connect()` returns a session object synchronously and Node lets
    /// `settings()` / `ping()` / `goaway()` be called on it immediately — which
    /// is what `node-suite/http2/gc/http2-pending-event-callback-rooting.ts` does on its
    /// first tick. Writing such a frame straight to a socket that has not
    /// finished connecting puts it on the wire **before the client preface**,
    /// and the peer answers a connection error.
    pub(crate) pending_controls: Vec<PendingControl>,
    /// The bytes of HTTP/2 that a client got and sent.
    pub(crate) traffic: [u64; 2],
    /// What the peer of a server may still take.
    pub(crate) budget: PeerBudget,
    pub(crate) acks: WaitingAcks,
    pub(super) window: window::Window,
    /// The peer broke a limit that the core does not enforce: the pump stops
    /// here, and the connection ends with this error.
    pub(crate) broken: Option<Broken>,
    pub(super) file_reads: super::file_body::FileReads,
}

/// How far a server is with the socket of a closed session. As in Node it waits
/// for the end of the client: to close while the client still sends would reset
/// the connection, and lose what the client has not read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Leaving {
    #[default]
    No,
    /// The last bytes of a stream and the end are on their way.
    Sending,
    /// The goodbye and the end are.
    Parting,
    /// They left.
    Sent,
}

/// A GOAWAY code, its name and the debug data that tells the peer why.
pub(crate) type Broken = (u32, &'static str, &'static str);

/// A connection-level frame queued until `NET_CONNECT` (and, on a secure
/// client, until ALPN) has produced a core to encode it with.
pub(crate) enum PendingControl {
    Settings(Http2SettingsState),
    Ping([u8; 8]),
    Goaway {
        code: u32,
        last_stream: u32,
        opaque: Vec<u8>,
    },
    /// A whole frame.
    Frame(Vec<u8>),
    Close,
}

/// Whether this connection can encode a frame right now.
pub(crate) fn transport_ready(c: &H2Conn) -> bool {
    c.core.is_some() && !c.connecting && !c.handshaking && !c.destroyed
}

/// Boxed: a check-out moves a pointer.
fn conns() -> &'static Mutex<HashMap<i64, Box<H2Conn>>> {
    static CONNS: OnceLock<Mutex<HashMap<i64, Box<H2Conn>>>> = OnceLock::new();
    CONNS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Ids this module owns, with the session each carries, kept separately from
/// [`conns`] so that [`owns`] stays truthful while a record is checked out by
/// [`with_owned`], and the session is still found at the `NET_CLOSED` of a
/// connection whose record is gone.
fn owned_ids() -> &'static Mutex<HashMap<i64, i64>> {
    static IDS: OnceLock<Mutex<HashMap<i64, i64>>> = OnceLock::new();
    IDS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn owns(id: i64) -> bool {
    owned_ids()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains_key(&id)
}

pub(crate) fn insert(conn: H2Conn) {
    owned_ids()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(conn.id, conn.session_handle);
    conns()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(conn.id, Box::new(conn));
}

fn forget(id: i64) -> Option<Box<H2Conn>> {
    owned_ids()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&id);
    conns()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&id)
}

/// Run `f` over a checked-out connection record.
///
/// The record is **removed** for the duration and put back afterwards, so `f`
/// may call anything — including `write_raw`, which re-enters the table — with
/// no risk of the non-reentrant mutex deadlocking. [`owns`] keeps answering
/// true meanwhile, so a completion that arrives in the middle (it cannot: the
/// sink is not re-entrant) would still route here rather than to P5.
///
/// A record that `f` marked `destroyed` is dropped — but the **id stays owned**
/// until its `NET_CLOSED`. Releasing ownership here instead would hand the
/// remaining completions of a socket this module still has open to P5's HTTP/1.1
/// sink, which has never heard of the id: the terminal completion would reach
/// nobody, the id would never go back to the shared band, and a `perry-ext-http`
/// process that failed one write would leak a handle id per connection (the
/// #6441 exhaustion class). [`release`] is the only release of a live socket:
/// at its `NET_CLOSED`, or when its close reaches no transport.
pub(crate) fn with_owned<R>(id: impl Into<Target>, f: impl FnOnce(&mut H2Conn) -> R) -> Option<R> {
    let id = match id.into() {
        Target::Session(session) => return super::native_server::with_session(session, f),
        Target::Client(id) => id,
    };
    let mut conn = conns()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&id)?;
    let result = f(&mut conn);
    if !conn.destroyed {
        conns()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, conn);
    }
    Some(result)
}

/// Read one field of a connection without checking it out.
pub(crate) fn peek<R>(id: impl Into<Target>, f: impl FnOnce(&H2Conn) -> R) -> Option<R> {
    match id.into() {
        Target::Client(id) => {
            let map = conns().lock().unwrap_or_else(|e| e.into_inner());
            map.get(&id).map(|conn| f(conn))
        }
        Target::Session(session) => super::native_server::peek_session(session, f),
    }
}

// ── Completion routing ──────────────────────────────────────────────────────

/// Called first from P5's sink. Returns true when this completion was HTTP/2's.
pub(crate) fn intercept(c: &tl::NetCompletion) -> bool {
    if !owns(c.id) {
        return false;
    }
    match c.kind {
        tl::NET_CONNECT => on_connect(c.id),
        tl::NET_ATTEMPT if c.user == tl::NET_ATTEMPT_START => {
            // SAFETY: as for the data.
            let address = String::from_utf8_lossy(unsafe { c.bytes() }).into_owned();
            if address_refused(c.id, &address) {
                tl::refuse_attempt();
            }
        }
        tl::NET_ATTEMPT if c.user == tl::NET_ATTEMPT_FAILED => {
            // SAFETY: as for the data; the code is a `'static` string.
            let (bytes, code) = unsafe { (c.bytes(), c.code()) };
            let address = String::from_utf8_lossy(bytes).into_owned();
            let family = if address.contains(':') { 6 } else { 4 };
            let target = tl::Endpoint {
                address,
                port: c.conn as u16,
                family,
            };
            let code = code.unwrap_or("ECONNREFUSED").to_string();
            with_owned(c.id, |conn| conn.failed_attempts.push((code, target)));
        }
        // SAFETY: valid for the duration of this sink call.
        tl::NET_DATA => on_data(c.id, unsafe { c.bytes() }),
        tl::NET_EOF => on_eof(c.id),
        tl::NET_WROTE => {
            with_owned(c.id, |conn| {
                conn.acks.sent();
                stream::announce_drains(conn);
            });
        }
        tl::NET_SHUTDOWN => on_shutdown(c.id),
        tl::NET_CLOSED => on_closed(c.id, c.flags & tl::NET_FLAG_TEARDOWN != 0),
        tl::NET_TIMER => on_timer(c.id),
        tl::NET_ERROR => {
            // SAFETY: same call; both point at `'static` string data.
            let (code, syscall) = unsafe { (c.code(), c.syscall()) };
            on_error(c.id, code, syscall);
        }
        _ => {}
    }
    true
}

/// A listener error. P5's sink owns listener ids it knows; this answers for
/// HTTP/2's, which P5's `on_error` would otherwise treat as a connection.
/// Build the protocol core and queue our own preface + SETTINGS.
pub(super) fn start_core(c: &mut H2Conn) -> bool {
    let most = c.settings.max_concurrent_streams.min(MOST_STREAMS);
    let limits = http2::Limits {
        // The core makes room for so many streams at once, and takes more when
        // its own SETTINGS name more.
        streams: most.clamp(1, 100) as usize,
        frame_size: c.settings.max_frame_size.clamp(16_384, 0xff_ffff) as usize,
        header_list: header_list_limit(&c.settings) as usize,
        ..Default::default()
    };
    let mut named = http2::Settings::new();
    let advertised = advertised_settings(&c.settings, c.role);
    for (id, value) in advertised.named() {
        named.set(id, value);
    }
    named.set(http2::Settings::MAX_CONCURRENT_STREAMS, most);
    if advertised.names(6) {
        let limit = header_list_limit(&advertised);
        named.set(http2::Settings::MAX_HEADER_LIST_SIZE, limit);
    }
    match http2::Connection::with_settings(c.role, limits, &named) {
        Ok(mut core) => {
            // Node fails the session on a PING ack it never asked for.
            core.set_reject_unsolicited_ping_ack(true);
            // The peer hears only of the limits that the program named.
            let _ = core.consume_output(core.output().len());
            let mut head = match c.role {
                Role::Client => http2::PREFACE.to_vec(),
                Role::Server => Vec::new(),
            };
            let settings = super::control::settings_payload(c.role == Role::Client, &advertised);
            if http2::encode_frame(4, 0, 0, &settings, &mut head).is_err() {
                return false;
            }
            c.opening = head;
            c.core = Some(core);
            // Only a server reads a client preface; a client goes straight to
            // frames, so the pre-scan may start immediately.
            c.preface_done = c.role == Role::Client;
            arm_settings_timeout(c);
            true
        }
        Err(_) => false,
    }
}

/// The size of a header list that the core takes: one that fits in 4,096 bytes
/// always passes, and a limit that nobody named is this side's own.
pub(super) fn header_list_limit(advertised: &Http2SettingsState) -> u32 {
    match advertised.names(6) {
        true => advertised.max_header_list_size.max(4_096),
        false => 65_535,
    }
}

/// The SETTINGS this connection's core actually advertises, after `Limits`
/// clamping — what `session.localSettings` must report, rather than the
/// unclamped option object JS passed in.
pub(crate) fn advertised_settings(
    requested: &Http2SettingsState,
    role: Role,
) -> Http2SettingsState {
    let mut out = requested.clone();
    if requested.names(3) {
        out.max_concurrent_streams = requested.max_concurrent_streams.min(MOST_STREAMS);
    }
    out.max_frame_size = requested.max_frame_size.clamp(16_384, 0xff_ffff);
    // Only a client invites pushes; a server never offers them.
    if role == Role::Server {
        out.enable_push = false;
    }
    out
}

/// One frame header read out of the buffer without consuming it.
///
/// `None` for a partial frame, for input the preface has not cleared yet, and
/// for a length the core's own `Limits` would reject — in every one of those
/// the core is the authority and the pre-scan stays out of the way.
fn peek_frame(conn: &H2Conn) -> Option<(u8, u8, u32, usize)> {
    if !conn.preface_done || conn.input.len() < 9 {
        return None;
    }
    let len =
        ((conn.input[0] as usize) << 16) | ((conn.input[1] as usize) << 8) | conn.input[2] as usize;
    if conn.input.len() < 9 + len {
        return None;
    }
    let stream = u32::from_be_bytes([conn.input[5], conn.input[6], conn.input[7], conn.input[8]])
        & 0x7fff_ffff;
    Some((conn.input[3], conn.input[4], stream, len))
}

/// Decode a peer SETTINGS payload into the shape `session.remoteSettings`
/// reports. Unknown identifiers are ignored, exactly as the core ignores them.
fn decode_settings(payload: &[u8]) -> Http2SettingsState {
    let mut out = Http2SettingsState::default();
    out.apply_records(payload);
    out.custom.clear();
    out
}

/// The core searches its streams one by one, so a connection holds no more than
/// this, whatever limit it advertises.
pub(super) const MOST_STREAMS: u32 = 10_000;

fn arm_settings_timeout(c: &mut H2Conn) {
    let Some(core) = c.core.as_mut() else { return };
    let Some(deadline) = Instant::now().checked_add(Duration::from_millis(SETTINGS_TIMEOUT_MS))
    else {
        return;
    };
    core.set_settings_deadline(Some(deadline));
    if c.role == Role::Server {
        c.deadline = Some(Some(SETTINGS_TIMEOUT_MS));
        c.timer = Timer::Settings;
    } else if tl::timer_arm(c.id, super::SUBSYSTEM, SETTINGS_TIMEOUT_MS).is_ok() {
        c.timer = Timer::Settings;
    }
}

// ── Client connect ──────────────────────────────────────────────────────────

/// What `http2.connect('https://…')` offers in ALPN: `h2` alone, which is what
/// Node offers.
///
/// Offering `http/1.1` as well would let a server select it and leave this
/// connection holding a protocol its core cannot speak — there is no HTTP/1.1
/// client on this path to hand it to, the way an accepted connection hands a
/// negotiated `http/1.1` to P5.
///
/// Named rather than written inline at the install so the offer is one thing a
/// test can read; the capability behind it is
/// `perry_ext_net::turnloop_tls_io::install_client_session`, the public client
/// twin of `install_server_session`.
pub(crate) fn client_alpn() -> Vec<Vec<u8>> {
    vec![b"h2".to_vec()]
}

/// `http2.connect('http://host:port')` on the loop, in place of the private
/// `current_thread` tokio runtime the `h2` client built **per session** — and
/// the second one `start_client_request` built **per request** (perry#10327).
///
/// `tls` turns the connection into an `https://` one: the servername to verify
/// and offer as SNI, and whether to verify at all. It is `Some` for exactly the
/// authorities Node would have put TLS under, and it is what makes **ALPN**
/// reachable — `http2.connect('https://…')` may only speak HTTP/2 if the server
/// selected `h2`, and until `perry_ext_net::turnloop_tls_io` grew a public
/// client installer there was no way to ask.
///
/// Returns the connection id, or `None` when the caller must keep the `h2`
/// path. The connect itself is asynchronous: `NET_CONNECT` installs the TLS
/// session (or starts the core, for cleartext).
pub(crate) fn connect_client(
    session_handle: i64,
    host: &str,
    port: u16,
    options: ClientOptions,
) -> Option<i64> {
    let tls = options.tls;
    let id = super::next_id();
    if id == perry_ffi::INVALID_HANDLE {
        return None;
    }
    insert(H2Conn {
        wire: Vec::new(),
        deadline: None,
        id,
        role: Role::Client,
        server_handle: 0,
        session_handle,
        core: None,
        input: Vec::with_capacity(16 * 1024),
        streams: Vec::new(),
        secure: tls.is_some(),
        // A client handshake has not started yet — `on_connect` installs the
        // session once the socket is up — but the flag has to be set here,
        // because `on_data` reads it to decide whether the first bytes are a
        // ServerHello or an HTTP/2 preface.
        handshaking: tls.is_some(),
        connecting: true,
        client_tls: tls.map(Box::new),
        tls_session: None,
        alpn: None,
        // The host until the connect lands and names the real peer; a failed
        // connect's error reports it.
        peer_address: host.to_string(),
        peer_port: port,
        first_address: None,
        failed_attempts: Vec::new(),
        single_family: options.single_family,
        // Node's `maxSessionMemory` default, in bytes.
        timer: Timer::None,
        draining: false,
        closing: false,
        read_eof: false,
        destroyed: false,
        shutdown_due: false,
        last_pending: 0,
        last_peer: 0,
        last_own: 0,
        said_goodbye: false,
        said_farewell: false,
        leaving: Default::default(),
        idle: Default::default(),
        goaway_last: u32::MAX,
        allow_http1: false,
        // What this connection's core will actually advertise, so
        // `clamp_to_core` in `control.rs` has something truthful to clamp a
        // later `session.settings()` against.
        settings: advertised_settings(&options.settings, Role::Client),
        preface_done: false,
        core_settings_acked: false,
        owed_settings_acks: 0,
        opening: Vec::new(),
        goaway_opaque: Vec::new(),
        peer_settings: None,
        pending_controls: Vec::new(),
        traffic: [0; 2],
        budget: PeerBudget {
            entries: options.entries,
            ..Default::default()
        },
        acks: Default::default(),
        window: Default::default(),
        broken: None,
        file_reads: Default::default(),
    });
    // Node sets TCP_NODELAY on an HTTP/2 client socket.
    if block_list(session_handle).is_some() {
        // A rule that the program adds right after the connect counts too.
        let tick = perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(dial_tick, 0; with_flags(perry_ffi::FN_BUILTIN)),
            1,
        );
        // SAFETY: the closure was made just now with room for one capture.
        unsafe {
            perry_ffi::set_closure_capture_f64(tick, 0, id as f64);
            js_queue_next_tick(tick as i64);
        }
    } else if tl::tcp_connect(id, super::SUBSYSTEM, host, port, true).is_err() {
        forget(id);
        perry_ffi::free_handle_id(id);
        return None;
    }
    Some(id)
}

unsafe extern "C" {
    fn js_queue_next_tick(callback: i64);
}

fn block_list(session: i64) -> Option<f64> {
    use crate::server::http2_server::Http2SessionHandle;
    perry_ffi::get_handle::<Http2SessionHandle>(session)
        .map(|session| session.block_list)
        .filter(|list| !perry_ffi::JsValue::from_bits(list.to_bits()).is_undefined())
}

/// Whether the client session's `blockList` refuses an address of its connect.
fn address_refused(id: i64, address: &str) -> bool {
    let Some(list) = peek(id, |conn| conn.session_handle).and_then(block_list) else {
        return false;
    };
    let refused = perry_ext_net::block_list::refused_by(list, address);
    with_owned(id, |conn| {
        conn.first_address.get_or_insert(match refused {
            true => Err(address.to_string()),
            false => Ok(()),
        });
    });
    refused
}

/// The dial of a session with a `blockList`: an IP host is asked about here,
/// each address of a name when its attempt starts.
unsafe extern "C" fn dial_tick(
    closure: *const perry_ffi::RawClosureHeader,
    _: perry_ffi::JsThis,
) -> f64 {
    // SAFETY: `connect_client` made the closure with this capture.
    let id = unsafe { perry_ffi::closure_capture_f64(closure, 0) } as i64;
    let undefined = f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits());
    let target = peek(id, |conn| {
        (!conn.destroyed).then(|| (conn.peer_address.clone(), conn.peer_port))
    });
    let Some((host, port)) = target.flatten() else {
        return undefined;
    };
    // The WASI transport resolves and dials in one step, with no attempt to refuse.
    #[cfg(target_arch = "wasm32")]
    let host = {
        use std::net::ToSocketAddrs;
        let found = (host.as_str(), port).to_socket_addrs();
        found.map_or(host, |mut found| {
            found.next().map_or(String::new(), |at| at.ip().to_string())
        })
    };
    if host.parse::<std::net::IpAddr>().is_ok() && address_refused(id, &host) {
        on_error(id, None, Some("connect"));
    } else if let Err(error) = tl::tcp_connect(id, super::SUBSYSTEM, &host, port, true) {
        on_error(id, Some(&error.code), Some(&error.syscall));
    }
    undefined
}

fn on_connect(id: i64) {
    let local_port = tl::local_address(id).map(|e| e.port).unwrap_or(0);
    let ready = with_owned(id, |c| {
        c.connecting = false;
        c.peer_address = tl::peer_address(id).map(|e| e.address).unwrap_or_default();
        // `local_server_session_event_ready` pairs a loopback client with its
        // server session by the client's local port; without it the server's
        // `'session'` event never fires on an in-process pair.
        crate::server::http2_server::bind_turnloop_client_port(c.session_handle, local_port);
        if c.secure {
            // The TLS handshake starts now; the core waits for ALPN. The
            // configuration is taken rather than cloned — a second connect on
            // the same id cannot happen, and leaving it behind would be a
            // second place the servername could be read from.
            return Started::Tls(c.client_tls.take());
        }
        if start_core(c) {
            Started::Ready
        } else {
            Started::Waiting
        }
    });
    if matches!(ready, Some(Started::Ready)) && refuse_settings(id) {
        return;
    }
    match ready {
        Some(Started::Ready) => {
            if tl::read_start(id).is_err() {
                destroy_connection(id);
                return;
            }
            client_transport_ready(id);
        }
        Some(Started::Tls(tls)) => {
            // Reads start BEFORE the ClientHello goes out: the installer writes
            // it inside the call below, and a ServerHello that arrived before
            // the multishot read was armed would have nowhere to land.
            if tl::read_start(id).is_err() {
                destroy_connection(id);
                return;
            }
            let Some(tls) = tls else {
                destroy_connection(id);
                return;
            };
            let session = perry_ext_net::turnloop_tls::open_client_session(
                &tls.servername,
                tls.verify,
                client_alpn(),
                tls.context,
                tls.custom_identity,
            );
            let output = with_owned(id, |conn| {
                let mut session = session?;
                session.pump();
                if let Some(failure) = session.failure() {
                    return Err(failure.to_owned());
                }
                let output = session.take_output();
                conn.tls_session = Some(session);
                Ok(output)
            });
            match output {
                Some(Err(failure)) => fail_tls(id, &failure),
                Some(Ok(output)) if output.is_empty() || tl::write(id, &output, 0).is_ok() => {}
                _ => destroy_connection(id),
            }
        }
        Some(Started::Waiting) => {
            if tl::read_start(id).is_err() {
                destroy_connection(id);
            }
        }
        None => {}
    }
}

/// As in Node, settings that `http2.connect()` cannot send end the session once
/// it is connected. Whether they did.
fn refuse_settings(id: i64) -> bool {
    use crate::server::http2_server::{message_of, refuse_turnloop_session, settings_error};
    let session = peek(id, |c| c.session_handle).unwrap_or(0);
    let Some(error) = settings_error(session) else {
        return false;
    };
    let message = message_of(error);
    cancel_requests(id, message.as_deref());
    refuse_turnloop_session(session, || settings_error(session).unwrap_or(error));
    destroy_connection(id);
    true
}

/// What `on_connect` decided, so the TLS install happens outside the table
/// borrow: the installer writes to the socket and can destroy the connection.
enum Started {
    /// Cleartext, core running — announce `'connect'`.
    Ready,
    /// Install this client session; ALPN decides the rest.
    Tls(Option<Box<ClientTls>>),
    /// Cleartext, but the core could not start.
    Waiting,
}

/// The transport is up and the core exists: announce `'connect'` and release
/// any `session.request()` calls JS made before this point.
fn client_transport_ready(id: i64) {
    let session = peek(id, |c| c.session_handle).unwrap_or(0);
    let alpn = peek(id, |c| c.alpn.clone()).flatten();
    if session != 0 {
        let protocol = match alpn.as_deref() {
            Some(b"h2") => "h2",
            Some(other) => std::str::from_utf8(other).unwrap_or("h2"),
            None => "h2c",
        };
        crate::server::http2_server::mark_turnloop_client_connected(session, protocol);
    }
    with_owned(id, |c| {
        super::control::drain_pending(c);
        stream::open_pending(c);
    });
    flush_id(id);
    // A close() queued before the connect ends an already idle session now.
    if peek(id, is_drained).unwrap_or(false) {
        graceful_close(id);
    }
}

// ── Data ────────────────────────────────────────────────────────────────────

fn on_data(id: i64, bytes: &[u8]) {
    if !peek(id, |c| c.secure).unwrap_or(false) {
        feed(id, bytes);
        return;
    }
    let received = with_owned(id, |conn| {
        let session = conn.tls_session.as_mut()?;
        session.receive(bytes);
        let progress = session.pump();
        let failure = session.failure().map(str::to_owned);
        let output = session.take_output();
        let text = session.take_plaintext();
        Some((progress, failure, output, text, !session.is_handshaking()))
    })
    .flatten();
    let Some((progress, failure, output, text, ready)) = received else {
        return;
    };
    if let Some(failure) = failure {
        fail_tls(id, &failure);
        return;
    }
    if !output.is_empty() && tl::write(id, &output, 0).is_err() {
        destroy_connection(id);
        return;
    }
    if progress.peer_closed {
        // A TLS close_notify is the readable EOF.
        if !text.is_empty() {
            feed(id, &text);
        }
        on_eof(id);
        return;
    }
    if peek(id, |c| c.handshaking).unwrap_or(false) && ready {
        // `text` is handed over, not dropped. The handshake's last flight and
        // the peer's first application bytes routinely arrive in one read — a
        // TLS 1.3 client sends `Finished` and its request back to back — and an
        // ALPN handoff that kept only `conn.input` would lose the request that
        // decided the handoff. Measured: `curl --http1.1` against
        // `createSecureServer({ allowHTTP1: true })` hung, every time.
        let peer = with_owned(id, |conn| {
            let peer = conn.tls_session.as_ref()?.peer_to_judge()?;
            conn.handshaking = false;
            Some((conn.session_handle, peer))
        });
        if let Some((session, peer)) = peer.flatten() {
            // Without a core what arrives meanwhile waits in the input.
            crate::server::http2_server::queue_turnloop_identity(session, peer);
        } else if !finish_handshake(id, &text) {
            return;
        }
    }
    if !text.is_empty() {
        feed(id, &text);
    }
}

/// ALPN has been decided. Either start the HTTP/2 core, hand the whole
/// connection to P5's HTTP/1.1 server, or refuse it.
///
/// `pending` is the plaintext decrypted by the same `NET_DATA` that completed
/// the handshake; a handoff takes it with the connection, and an HTTP/2
/// connection leaves it to the caller to feed.
///
/// Returns false when the connection is no longer ours.
fn finish_handshake(id: i64, _pending: &[u8]) -> bool {
    if refuse_settings(id) {
        return false;
    }
    let alpn = peek(id, |conn| {
        conn.tls_session
            .as_ref()
            .and_then(|session| session.alpn_protocol())
    })
    .flatten();
    let decision = with_owned(id, |c| {
        c.handshaking = false;
        c.alpn = alpn.clone();
        match alpn.as_deref() {
            // Node's `createSecureServer` speaks HTTP/2 to a peer that asked
            // for it, and so does a peer that offered no ALPN at all on a
            // cleartext-equivalent connection.
            Some(b"h2") | None => {
                if start_core(c) {
                    Handshake::Http2
                } else {
                    Handshake::Refuse
                }
            }
            Some(b"http/1.1") | Some(b"http/1.0") => {
                if c.allow_http1 {
                    Handshake::Http1
                } else {
                    Handshake::Refuse
                }
            }
            Some(_) => Handshake::Refuse,
        }
    });
    match decision {
        Some(Handshake::Http2) => {
            if peek(id, |conn| conn.role == Role::Client).unwrap_or(false) {
                client_transport_ready(id);
            }
            flush_id(id);
            true
        }
        Some(Handshake::Http1) => {
            destroy_connection(id);
            false
        }
        Some(Handshake::Refuse) => {
            destroy_connection(id);
            false
        }
        None => false,
    }
}

/// `checkServerIdentity` took the server: the handshake counts as done.
pub(crate) fn accept_server(id: i64) {
    if peek(id, |conn| conn.core.is_none() && !conn.closing) == Some(true)
        && finish_handshake(id, &[])
    {
        feed(id, &[]);
    }
}

enum Handshake {
    Http2,
    Http1,
    Refuse,
}

/// ALPN chose `http/1.1` on an `http2.createSecureServer({ allowHTTP1: true })`
/// listener. The socket keeps its id, its TLS layer and its outstanding
/// multishot read; only the owning table changes, because both halves are the
/// same subsystem. That is the whole reason this module shares slot 1.
pub(super) fn feed(id: impl Into<Target>, bytes: &[u8]) {
    let id = id.into();
    let ready = with_owned(id, |conn| {
        if conn.leaving != Leaving::No || conn.broken.is_some() {
            return false;
        }
        conn.input.extend_from_slice(bytes);
        conn.traffic[0] += bytes.len() as u64;
        conn.core.is_some() && !conn.destroyed
    });
    if ready == Some(true) {
        pump(id);
    }
}

// ── The receive loop ────────────────────────────────────────────────────────

/// What the pre-scan did with the frame at the head of the input buffer.
#[derive(PartialEq, Eq, Debug)]
enum Prescan {
    /// The frame was taken out of the stream entirely; the core never sees it.
    Consumed,
    /// Nothing was consumed; the core decodes the frame next.
    Pass,
}

/// Read the frame at the head of the buffer for the three facts `Connection`
/// does not surface, and withhold a SETTINGS acknowledgement that belongs to a
/// `session.settings()` frame this module wrote out of band.
///
/// See the module docs for why the second decode is not redundant.
fn prescan(conn: &mut H2Conn) -> Prescan {
    let Some((kind, flags, stream, len)) = peek_frame(conn) else {
        return Prescan::Pass;
    };
    match kind {
        // SETTINGS
        4 if flags & 1 != 0 => {
            if len == 0 && conn.core_settings_acked && conn.owed_settings_acks > 0 {
                conn.owed_settings_acks -= 1;
                conn.input.drain(..9);
                crate::server::http2_server::complete_turnloop_settings(conn.session_handle);
                return Prescan::Consumed;
            }
        }
        4 if !conn.budget.entries.take(len) => {
            conn.input.clear();
            conn.broken = Some((
                11,
                "ENHANCE_YOUR_CALM",
                "SETTINGS: too many setting entries",
            ));
            return Prescan::Consumed;
        }
        4 => {
            conn.peer_settings = Some(decode_settings(&conn.input[9..9 + len]));
        }
        // RST_STREAM. The core's own event also tells of a stream it refused.
        // Each is counted once: the core takes a whole frame in one step.
        3 if conn.role == Role::Server && !conn.budget.resets.take(Instant::now()) => {
            conn.broken = Some((stream::INTERNAL_ERROR, "INTERNAL_ERROR", ""));
        }
        // GOAWAY: everything past the 8-byte header is Node's `opaqueData`.
        7 if len > 8 => {
            conn.goaway_opaque = conn.input[9 + 8..9 + len].to_vec();
        }
        7 => conn.goaway_opaque.clear(),
        origin_frames::ALTSVC | origin_frames::ORIGIN if conn.role == Role::Client => {
            if let Some(received) = origin_frames::decode(kind, stream, &conn.input[9..9 + len]) {
                push_h2_event(Http2PendingEvent::SessionExtension {
                    session_handle: conn.session_handle,
                    received,
                });
            }
        }
        _ => {}
    }
    Prescan::Pass
}

fn pump(id: impl Into<Target>) {
    let id = id.into();
    let in_socket = id.queued_bytes();
    let outcome = with_owned(id, |conn| {
        let mut fatal = None;
        conn.budget.memory.in_socket = in_socket;
        loop {
            if conn.destroyed {
                return Outcome::Gone;
            }
            if prescan(conn) == Prescan::Consumed {
                if let Some(error) = end_broken(conn) {
                    fatal = Some(error);
                    break;
                }
                continue;
            }
            let kind = peek_frame(conn).map(|frame| frame.0);
            let (consumed, event) = {
                let H2Conn { core, input, .. } = &mut *conn;
                let Some(core) = core.as_mut() else {
                    return Outcome::Gone;
                };
                match core.receive(input) {
                    Ok(step) => (step.consumed, step.event.map(own_event)),
                    Err(err) => {
                        // `receive` has already queued the GOAWAY carrying this
                        // error's code. Consume nothing, stop, and let the
                        // caller flush before the connection goes down.
                        fatal = Some((err.code, fault_text(kind, err.message)));
                        (0, None)
                    }
                }
            };
            if let Some((_, text)) = fatal {
                explain_goaway(conn, text);
                break;
            }
            if consumed > 0 {
                conn.input.drain(..consumed);
                if !conn.preface_done && conn.role == Role::Server {
                    // The preface step is the only one that consumes with no
                    // event before any frame has been read.
                    conn.preface_done = true;
                }
            }
            if !conn.core_settings_acked
                && conn
                    .core
                    .as_ref()
                    .is_some_and(|core| core.next_timeout().is_none())
            {
                conn.core_settings_acked = true;
                crate::server::http2_server::mark_turnloop_settings_acked(conn.session_handle);
            }
            let progressed = consumed > 0 || event.is_some();
            if let Some(event) = event {
                if is_acknowledged(&event) && !conn.acks.add() {
                    // As in Node, what waits is dropped, and the GOAWAY is all
                    // that the peer still gets.
                    if let Some(core) = conn.core.as_mut() {
                        let _ = core.consume_output(core.output().len());
                    }
                    conn.broken = Some((stream::INTERNAL_ERROR, FLOODED, ""));
                } else if let (Some(8), Owned::Reset { stream, code }) = (kind, &event) {
                    window::refuse_update(conn, *stream, *code);
                } else if matches!(kind, Some(1 | 9)) && exceeds_told_limit(conn, &event) {
                    take_back(conn, RST_STREAM_LEN);
                    conn.broken = Some((
                        1,
                        "PROTOCOL_ERROR",
                        "request HEADERS: max concurrent streams exceeded",
                    ));
                } else if matches!(kind, Some(1 | 9))
                    && matches!(event, Owned::Reset { .. })
                    && !conn.budget.invalid.add()
                {
                    conn.broken = Some((stream::INTERNAL_ERROR, TOO_MANY_INVALID, ""));
                } else {
                    apply(conn, event);
                }
            }
            if let Some(error) = end_broken(conn) {
                fatal = Some(error);
                break;
            }
            if !progressed {
                break;
            }
        }
        stream::pump_outbox(conn);
        stream::open_pending(conn);
        if in_socket == 0 {
            // No write is ahead of these acknowledgements.
            conn.acks.sent();
        }
        match fatal {
            Some((code, _)) => Outcome::Fatal(code),
            None => {
                if is_drained(conn) {
                    say_farewell(conn);
                }
                Outcome::Ok
            }
        }
    });
    match outcome {
        Some(Outcome::Fatal(code)) => {
            flush_id(id);
            fail_connection(id, code);
            if matches!(code, FLOODED | TOO_MANY_INVALID) && in_socket > 0 {
                // The shutdown waits for a peer that reads; Node does not.
                id.fail(false);
            }
        }
        Some(Outcome::Ok) => {
            flush_id(id);
            with_owned(id, stream::announce_drains);
            settle(id);
        }
        _ => {}
    }
}

/// Tell the peer of a [`Broken`] connection, whose name and text this returns.
fn end_broken(conn: &mut H2Conn) -> Option<(&'static str, &'static str)> {
    let (code, name, text) = conn.broken?;
    super::control::write_goaway(conn, code, 0, text.as_bytes());
    Some((name, text))
}

pub(super) const RST_STREAM_LEN: usize = 13;

/// Node's name for a session with too many [`WaitingAcks`].
pub(crate) const FLOODED: &str = "FLOODED";

/// Node's name for a session with too many [`super::budget::InvalidFrames`].
pub(crate) const TOO_MANY_INVALID: &str = "TOO_MANY_INVALID_FRAMES";

/// Whether the core answered with an acknowledgement.
fn is_acknowledged(event: &Owned) -> bool {
    matches!(event, Owned::Settings | Owned::Ping { ack: false, .. })
}

/// Whether the core refused a stream above the limit that the program set and
/// the peer acknowledged, which nghttp2 takes for an error of the connection.
fn exceeds_told_limit(conn: &H2Conn, event: &Owned) -> bool {
    matches!(event, Owned::Reset { .. })
        && conn.role == Role::Server
        && conn.core_settings_acked
        && conn.settings.names(3)
}

/// Drop the frame of `len` bytes that the core queued last.
pub(super) fn take_back(conn: &mut H2Conn, len: usize) {
    stage(conn);
    if let Some(last) = conn.wire.last_mut() {
        last.truncate(last.len().saturating_sub(len));
    }
    conn.wire.retain(|frames| !frames.is_empty());
}

/// What nghttp2 tells the peer of a frame of `kind` that failed the connection
/// with `message`, or nothing.
fn fault_text(kind: Option<u8>, message: &str) -> &'static str {
    match (kind, message) {
        (Some(0), "DATA on connection") => "DATA: stream_id == 0",
        (Some(0), "unknown or idle stream") => "DATA: stream in idle",
        (Some(1), "HEADERS on connection") => "request HEADERS: stream_id == 0",
        (Some(3), "RST_STREAM on connection") => "RST_STREAM: stream_id == 0",
        (Some(3), "unknown or idle stream") => "RST_STREAM: stream in idle",
        (Some(4), "SETTINGS on stream") => "SETTINGS: stream_id != 0",
        (Some(6), "PING on stream") => "PING: stream_id != 0",
        (Some(7), "GOAWAY on stream") => "GOAWAY: stream_id != 0",
        (Some(8), "zero WINDOW_UPDATE") => window::ZERO,
        (Some(8), "unknown or idle stream") => "WINDOW_UPDATE to idle stream",
        (Some(9), "unexpected CONTINUATION") => "CONTINUATION: unexpected",
        _ => "",
    }
}

/// The GOAWAY that a failed core queued last, with `text` as its debug data.
fn explain_goaway(conn: &mut H2Conn, text: &str) {
    const GOAWAY_LEN: usize = 17;
    if text.is_empty() || conn.role != Role::Server {
        return;
    }
    stage(conn);
    let Some(frames) = conn.wire.last_mut() else {
        return;
    };
    let Some(at) = frames.len().checked_sub(GOAWAY_LEN) else {
        return;
    };
    if frames[at + 3] == 7 {
        let len = (8 + text.len()) as u32;
        frames[at..at + 3].copy_from_slice(&len.to_be_bytes()[1..]);
        frames.extend_from_slice(text.as_bytes());
    }
}

enum Outcome {
    Ok,
    Fatal(&'static str),
    Gone,
}

fn apply(conn: &mut H2Conn, event: Owned) {
    match event {
        Owned::Settings => stream::on_peer_settings(conn),
        Owned::Headers {
            stream: id,
            headers,
            end_stream,
            kind,
        } => stream::on_headers(conn, id, headers, end_stream, kind),
        Owned::Data {
            stream: id,
            bytes,
            end_stream,
        } => stream::on_data(conn, id, bytes, end_stream),
        Owned::Reset { stream: id, code } => stream::on_reset(conn, id, code),
        Owned::Goaway { last_stream, code } => {
            conn.draining = true;
            let opaque = std::mem::take(&mut conn.goaway_opaque);
            stream::on_goaway(conn, last_stream, code, opaque);
        }
        Owned::Ping { ack, data } => stream::on_ping(conn, ack, data),
        // Deliberately nothing: see `Event::Unprocessed` above. Node sends no
        // frame and never surfaces the request, and so do we.
        Owned::Unprocessed => {}
        // Deliberately nothing: turnloop-http applies the acknowledged settings
        // itself, and before alpha.7 made this an event the decoder stepped
        // over it silently. Ignoring it keeps that exact behaviour.
        Owned::SettingsAck => {}
        // The pump retries whatever stalled once it has read every frame: a
        // walk over the streams for each update would let a peer buy a lot of
        // work with a few bytes.
        Owned::WindowUpdate => {}
        // A client may decline any promise with RST_STREAM(CANCEL) (RFC 9113
        // section 8.4.2). Until pushed streams have a JS surface, that is the
        // whole answer; the core has already kept HPACK in step.
        Owned::PushPromise { promised } => {
            if let Some(core) = conn.core.as_mut() {
                let _ = core.reset(promised, 8);
            }
        }
    }
}

/// Whether a connection that ends has no stream left. A `goaway()` of the
/// program alone does not end it.
pub(super) fn is_drained(conn: &H2Conn) -> bool {
    conn.draining && conn.core.as_ref().is_some_and(|core| core.is_drained())
}

/// Post-pump bookkeeping: cancel a satisfied SETTINGS deadline and close a
/// drained connection.
fn settle(id: impl Into<Target>) {
    let id = id.into();
    let action = with_owned(id, |conn| {
        if conn.timer == Timer::Settings
            && conn
                .core
                .as_ref()
                .is_some_and(|core| core.next_timeout().is_none())
        {
            conn.timer = Timer::None;
            if conn.role == Role::Server {
                conn.deadline = Some(None);
            } else {
                let _ = tl::timer_cancel(conn.id);
            }
        }
        is_drained(conn)
    });
    if action == Some(true) {
        graceful_close(id);
    }
}

// ── Writing ─────────────────────────────────────────────────────────────────

/// Hand `core.output()` to the transport and acknowledge it.
///
/// turnloop's `write` copies and queues the whole slice, so a successful
/// submission is a complete one and the acknowledgement is unconditional —
/// which is what lets `consume_output` take the whole buffer in one step.
fn client_tls_write(conn: &mut H2Conn, bytes: &[u8]) -> Result<usize, String> {
    let session = conn.tls_session.as_mut().ok_or("TLS session is closed")?;
    session.write(bytes);
    session.pump();
    if let Some(failure) = session.failure() {
        return Err(failure.to_owned());
    }
    let output = session.take_output();
    if !output.is_empty() {
        tl::write(conn.id, &output, 0).map_err(|failure| failure.message())?;
    }
    Ok(bytes.len())
}

/// Take the frames the core produced, behind those already on their way.
pub(super) fn stage(conn: &mut H2Conn) {
    let Some(core) = conn.core.as_mut() else {
        return;
    };
    if !conn.opening.is_empty() {
        conn.wire.push(std::mem::take(&mut conn.opening));
    }
    let bytes = core.output().to_vec();
    if !bytes.is_empty() {
        let _ = core.consume_output(bytes.len());
        // The core's own frame stays the last one: `take_back` and
        // `explain_goaway` look for it there.
        let bytes = window::take_updates(conn, bytes);
        if !bytes.is_empty() {
            conn.wire.push(bytes);
        }
    }
}

/// The staged frames as one write.
pub(super) fn joined(mut wire: Vec<Vec<u8>>) -> Vec<u8> {
    match wire.len() {
        1 => wire.remove(0),
        _ => wire.concat(),
    }
}

/// A server codec's frames leave with its socket's (`native_server`).
pub(crate) fn flush(conn: &mut H2Conn) {
    stage(conn);
    if conn.role == Role::Server || conn.wire.is_empty() {
        return;
    }
    let bytes = joined(std::mem::take(&mut conn.wire));
    conn.traffic[1] += bytes.len() as u64;
    let written = if conn.secure {
        client_tls_write(conn, &bytes).is_ok()
    } else {
        tl::write(conn.id, &bytes, 0).is_ok()
    };
    if !written {
        conn.destroyed = true;
        let _ = tl::close(conn.id);
    }
}

pub(crate) fn flush_id(id: impl Into<Target>) {
    let id = id.into();
    with_owned(id, flush);
}

/// Write a frame this module encoded itself, **after** everything the core has
/// already queued.
///
/// `Connection` has no API for a second SETTINGS, for
/// `goaway(code, last, opaque)`, or for a WINDOW_UPDATE the host chose, so
/// those frames are hand-encoded (see `control.rs`). Order is the whole point:
/// a raw frame written while `core.output()` still holds bytes would arrive
/// *before* them and interleave two frame streams, which is a protocol error on
/// the peer's side rather than a Perry-side bug that anything here would catch.
pub(crate) fn write_raw(conn: &mut H2Conn, frame: &[u8]) {
    if frame.is_empty() || conn.destroyed {
        return;
    }
    stage(conn);
    conn.wire.push(frame.to_vec());
    flush(conn);
}

// ── Terminal paths ──────────────────────────────────────────────────────────

/// A connection-level protocol failure. The GOAWAY is already on the wire;
/// every still-open stream now gets exactly one terminal event, and the
/// connection closes.
fn fail_connection(id: impl Into<Target>, code: &'static str) {
    let id = id.into();
    use crate::server::http2_server::{codec_error, fail_server_session, nghttp_error};
    match peek(id, |conn| {
        (conn.role, conn.session_handle, conn.preface_done)
    }) {
        Some((Role::Client, session, _)) => {
            crate::server::http2_server::queue_turnloop_protocol_error(session, code);
        }
        Some((Role::Server, session, false)) => fail_server_session(session, || {
            nghttp_error("Received bad client magic byte string", -903.0)
        }),
        // Limits of our own, which no error of Node names.
        Some((Role::Server, _, _)) if matches!(code, "INTERNAL_ERROR" | "SETTINGS_TIMEOUT") => {}
        Some((Role::Server, session, _)) => fail_server_session(session, || codec_error(code)),
        None => {}
    }
    let terminated = with_owned(id, |conn| {
        if let Some(core) = conn.core.as_mut() {
            core.eof();
        }
        let mut ids: Vec<u32> = conn.window.wronged.take().into_iter().collect();
        while let Some(stream_id) = conn
            .core
            .as_mut()
            .and_then(|core| core.poll_failed_stream())
        {
            ids.push(stream_id);
        }
        ids
    })
    .unwrap_or_default();
    for stream_id in terminated {
        with_owned(id, |conn| {
            stream::terminate(conn, stream_id, true);
        });
    }
    end_client_streams(id);
    with_owned(id, |conn| {
        crate::server::http2_server::mark_turnloop_session_closed(conn.session_handle);
    });
    finish_and_close(id);
}

/// A client's streams that the core does not name end with their connection
/// too: those it closed on its side only, and those that never opened.
fn end_client_streams(id: Target) {
    with_owned(id, |conn| {
        if conn.role == Role::Client {
            let left: Vec<u32> = conn.streams.iter().map(|s| s.h2_id).collect();
            for stream_id in left {
                stream::terminate(conn, stream_id, true);
            }
        }
    });
}

/// The last GOAWAY of a session that closes now. Queued with the frames before
/// it, it leaves in the same write.
pub(super) fn say_farewell(conn: &mut H2Conn) {
    if !conn.said_farewell && !conn.closing && transport_ready(conn) {
        conn.said_farewell = true;
        super::control::write_goaway(conn, 0, 0, &[]);
    }
}

/// Every stream of a closed session has finished: like Node, which destroys the
/// session then, send the last GOAWAY and end the write side.
pub(crate) fn graceful_close(id: impl Into<Target>) {
    let id = id.into();
    // A drained connection stays drained, and a second shutdown fails.
    if peek(id, |conn| conn.closing).unwrap_or(false) {
        return;
    }
    let owes = id
        .socket()
        .is_some_and(|socket| perry_ext_net::native_transport::queued_bytes(socket.value()) != 0);
    with_owned(id, |conn| {
        say_farewell(conn);
        crate::server::http2_server::mark_turnloop_session_closed(conn.session_handle);
        if conn.role == Role::Server {
            conn.leaving = match owes {
                true => Leaving::Sending,
                false => Leaving::Parting,
            };
        }
        conn.idle = Default::default();
    });
    finish_and_close(id);
}

/// The end of a server's socket left: whether the socket can close.
pub(super) fn end_left(conn: &mut H2Conn) -> bool {
    if conn.leaving == Leaving::No {
        return true;
    }
    conn.leaving = Leaving::Sent;
    conn.read_eof
}

/// `session.destroy()`: no GOAWAY, no drain.
pub(crate) fn destroy_connection(id: impl Into<Target>) {
    let id = id.into();
    end_connection(id);
    id.fail(false);
}

/// [`destroy_connection`] for `session.destroy()`, whose GOAWAY the peer reads.
/// Windows resets a closed socket that data still arrives at, and the reset
/// takes the GOAWAY from the peer. The end of the shutdown closes instead.
pub(super) fn destroy_after_goaway(id: Target) {
    end_connection(id);
    match id {
        Target::Client(client) if cfg!(windows) && tl::shutdown(client, 0).is_ok() => {}
        _ => id.fail(false),
    }
}

fn end_connection(id: Target) {
    let existed = with_owned(id, |conn| {
        conn.closing = true;
        conn.destroyed = true;
        let session = conn.session_handle;
        let live: Vec<u32> = conn.streams.iter().map(|s| s.h2_id).collect();
        (session, live)
    });
    if let Some((session, live)) = existed {
        for stream_id in live {
            with_owned(id, |conn| {
                stream::terminate(conn, stream_id, true);
            });
        }
        crate::server::http2_server::mark_turnloop_session_closed(session);
    }
    id.cancel_timer();
}

/// End the write side and close once it has drained. turnloop orders a
/// handle's writes ahead of its shutdown, so a completed shutdown means every
/// queued byte — the GOAWAY included — left the process.
fn finish_and_close(id: impl Into<Target>) {
    let id = id.into();
    let secure = with_owned(id, |conn| {
        conn.closing = true;
        conn.timer = Timer::None;
        conn.secure
    });
    id.cancel_timer();
    match (id, secure) {
        (Target::Session(_), Some(_)) => id.shutdown(),
        (Target::Client(client), Some(true)) => {
            let output = with_owned(client, |conn| {
                let session = conn.tls_session.as_mut()?;
                session.close_notify();
                session.pump();
                Some(session.take_output())
            })
            .flatten();
            if output
                .is_none_or(|output| !output.is_empty() && tl::write(client, &output, 0).is_err())
                || tl::shutdown(client, 0).is_err()
            {
                id.destroy();
            }
        }
        (Target::Client(client), Some(false)) => {
            if tl::shutdown(client, 0).is_err() {
                id.destroy();
            }
        }
        (_, None) => id.destroy(),
    }
}

fn on_shutdown(id: i64) {
    // Every queued byte has left; the handle may go.
    let _ = tl::close(id);
}

pub(super) fn on_eof(id: impl Into<Target>) {
    let id = id.into();
    let already = with_owned(id, |conn| {
        std::mem::replace(&mut conn.read_eof, true) || conn.closing
    });
    if peek(id, |conn| conn.leaving == Leaving::Sent) == Some(true) {
        return id.fail(false);
    }
    if already != Some(false) {
        return;
    }
    if peek(id, |conn| conn.role == Role::Client && conn.handshaking).unwrap_or(false) {
        // Node's error for a peer that closes before the handshake completes.
        fail_tls(
            id,
            "ECONNRESET: Client network socket disconnected before secure TLS connection was established",
        );
        return;
    }
    if let Target::Session(session) = id {
        let server = peek(id, |conn| conn.server_handle).unwrap_or(0);
        if super::defer_end(server, session) {
            return;
        }
    }
    end_session(id);
}

/// The peer sends nothing more: abort the streams still open and end the
/// connection, unless it is closing already.
pub(super) fn end_session(id: Target) {
    if peek(id, |conn| conn.closing) != Some(false) {
        return;
    }
    // The transport is gone: the core produces one terminal per open stream.
    with_owned(id, |conn| {
        if let Some(core) = conn.core.as_mut() {
            core.eof();
        }
    });
    let terminated = with_owned(id, |conn| {
        let mut ids = Vec::new();
        while let Some(stream_id) = conn
            .core
            .as_mut()
            .and_then(|core| core.poll_failed_stream())
        {
            ids.push(stream_id);
        }
        ids
    })
    .unwrap_or_default();
    for stream_id in terminated {
        with_owned(id, |conn| {
            stream::terminate(conn, stream_id, true);
        });
    }
    end_client_streams(id);
    with_owned(id, |conn| {
        crate::server::http2_server::mark_turnloop_session_ended(conn.session_handle);
        crate::server::http2_server::mark_turnloop_session_closed(conn.session_handle);
    });
    finish_and_close(id);
}

/// The connection's terminal completion, delivered in the close-callbacks
/// phase: the session it carried is destroyed and emits `'close'` here.
fn on_closed(id: i64, teardown: bool) {
    let session = release(id, teardown);
    // No completion can name this id again, so it goes back to the shared
    // band rather than leaking one per connection.
    perry_ffi::free_handle_id(id);
    if !teardown {
        crate::server::http2_server::emit_session_close(session);
    }
}

/// Release a connection whose transport is gone, returning the session it
/// carried. The ownership entry may be all that is left — an earlier failed
/// write dropped the record — and it still has to go. During agent teardown
/// its streams queue no events: no JS may run for them, here or on another
/// agent's pump.
pub(super) fn release(id: i64, teardown: bool) -> i64 {
    let session = owned_ids()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&id)
        .unwrap_or(0);
    crate::server::http2_server::detach_turnloop_session(session);
    let record = conns()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&id);
    if let Some(mut conn) = record {
        conn.destroyed = true;
        let live: Vec<u32> = conn.streams.iter().map(|s| s.h2_id).collect();
        for stream_id in live.into_iter().filter(|_| !teardown) {
            stream::terminate(&mut conn, stream_id, true);
        }
        crate::server::http2_server::mark_turnloop_session_closed(conn.session_handle);
        if conn.server_handle != 0 {
            crate::server::http_server::turnloop_connection_closed(id);
        }
    }
    session
}

pub(super) fn on_timer(id: impl Into<Target>) {
    let id = id.into();
    let expired = with_owned(id, |conn| {
        if conn.timer != Timer::Settings {
            return false;
        }
        let now = Instant::now();
        let core = conn.core.as_mut();
        let expired = core.and_then(|core| core.handle_timeout(now)).is_some();
        // The one timer of a server's socket can have gone off for its idle
        // timeout.
        match settings_due(conn).filter(|_| !expired && conn.role == Role::Server) {
            Some(at) => {
                let left = at.saturating_duration_since(now).as_millis() as u64;
                conn.deadline = Some(Some(left + 1));
            }
            None => conn.timer = Timer::None,
        }
        expired
    });
    if expired == Some(true) {
        // `handle_timeout` queued the SETTINGS_TIMEOUT GOAWAY.
        flush_id(id);
        fail_connection(id, "SETTINGS_TIMEOUT");
    } else if let Target::Session(session) = id {
        super::native_server::idle(session);
    }
}

/// When the peer has to have acknowledged our SETTINGS.
pub(super) fn settings_due(conn: &H2Conn) -> Option<Instant> {
    let core = conn.core.as_ref()?;
    (conn.timer == Timer::Settings)
        .then(|| core.next_timeout())
        .flatten()
}

/// The TLS session failed: a client session's `'error'` carries the cause
/// before the connection closes, as Node's does.
fn fail_tls(id: impl Into<Target>, failure: &str) {
    let id = id.into();
    if peek(id, |conn| conn.role == Role::Client).unwrap_or(false) {
        let found = peek(id, |conn| {
            let tls = conn.tls_session.as_ref();
            (conn.session_handle, tls.and_then(|tls| tls.other_host()))
        });
        let (session, other_host) = found.unwrap_or_default();
        cancel_requests(
            id,
            Some(&perry_ext_net::turnloop_tls::node_failure(failure).1),
        );
        crate::server::http2_server::queue_turnloop_session_tls_error(session, failure, other_host);
    }
    destroy_connection(id);
}

/// The transport failed before these requests opened. Each is cancelled, and
/// that stream's `'error'` comes before the session's, as in Node.
pub(crate) fn cancel_requests(id: impl Into<Target>, cause: Option<&str>) {
    with_owned(id, |conn| stream::cancel_all_pending(conn, cause));
}

/// The socket failed. The session's `'error'` is the `Error` a `net.Socket`
/// gets for the same failure (`connect ECONNREFUSED 127.0.0.1:1`, with `.code`,
/// `.errno`, `.syscall`, `.address`, `.port`), and each request still queued
/// for the transport is cancelled naming that message.
pub(super) fn on_error(id: impl Into<Target>, code: Option<&str>, syscall: Option<&str>) {
    let id = id.into();
    if syscall == Some("shutdown") && code == Some("ENOTCONN") {
        // The peer closed first, and there is nothing left to end.
        return id.destroy();
    }
    let leaving = peek(id, |conn| conn.leaving);
    if matches!(leaving, Some(Leaving::Sent | Leaving::Parting)) {
        // No stream lost a byte, so the session has no error to tell.
        return id.fail(false);
    }
    let session = peek(id, |conn| conn.session_handle).unwrap_or(0);
    if session != 0 {
        let code = code.unwrap_or("ECONNRESET");
        let syscall = syscall.unwrap_or("read");
        if let Target::Session(_) = id {
            crate::server::http2_server::fail_server_session(session, || {
                perry_ext_net::socket_error_value(syscall, code, None)
            });
            end_connection(id);
            return id.fail(true);
        }
        if let Some(Some(Err(address))) = peek(id, |conn| conn.first_address.clone())
            && syscall == "connect"
        {
            let message = perry_ext_net::block_list::error_message(&address);
            cancel_requests(id, Some(&message));
            crate::server::http2_server::queue_turnloop_session_blocked(session, message);
            return destroy_connection(id);
        }
        let (mut attempts, single) = peek(id, |conn| {
            (conn.failed_attempts.clone(), conn.single_family)
        })
        .unwrap_or_default();
        if let Some(family) = single {
            attempts.retain(|(_, target)| family == 0 || target.family == i32::from(family));
            attempts.truncate(1);
        }
        if syscall == "connect" && attempts.len() > 1 {
            cancel_requests(id, Some(""));
            crate::server::http2_server::queue_turnloop_session_unreachable(session, attempts);
            return destroy_connection(id);
        }
        let attempt = attempts.pop().filter(|_| syscall == "connect");
        let (code, target) = match (&attempt, id) {
            (Some((code, target)), _) => (code.as_str(), Some(target.clone())),
            (None, Target::Client(client)) if syscall == "connect" => {
                (code, connect_target(client))
            }
            _ => (code, None),
        };
        cancel_requests(
            id,
            Some(&perry_ext_net::socket_error_message(
                syscall,
                code,
                target.as_ref(),
            )),
        );
        crate::server::http2_server::queue_turnloop_session_error(session, syscall, code, target);
    }
    destroy_connection(id);
}

/// The peer a failed client connect was attempting: the address the loop
/// tried, else the host the session was given.
fn connect_target(id: i64) -> Option<tl::Endpoint> {
    let port = peek(id, |conn| conn.peer_port)?;
    let address = tl::peer_address(id)
        .map(|peer| peer.address)
        .filter(|address| !address.is_empty())
        .or_else(|| peek(id, |conn| conn.peer_address.clone()))
        .filter(|address| !address.is_empty())?;
    let family = if address.contains(':') { 6 } else { 4 };
    Some(tl::Endpoint {
        address,
        port,
        family,
    })
}

#[cfg(test)]
mod prescan_tests {
    //! The pre-scan is the subtlest thing in this module and h2spec cannot
    //! reach it: h2spec never makes Perry send a second SETTINGS, so nothing in
    //! the conformance run exercises the ack-withholding at all. Getting it
    //! wrong in either direction is a **connection** error — stealing the
    //! core's own acknowledgement leaves `settings_awaiting_ack` set until the
    //! SETTINGS deadline kills the session, and failing to steal ours lets the
    //! core answer `protocol("unsolicited SETTINGS ack")`.

    use super::*;

    fn conn(owed: u32, core_acked: bool) -> H2Conn {
        H2Conn {
            wire: Vec::new(),
            deadline: None,
            id: 0,
            role: Role::Server,
            server_handle: 0,
            // Zero: every glue call this module makes returns early on it, so a
            // pre-scan test touches no handle registry.
            session_handle: 0,
            core: None,
            input: Vec::new(),
            streams: Vec::new(),
            secure: false,
            handshaking: false,
            connecting: false,
            client_tls: None,
            tls_session: None,
            alpn: None,
            peer_address: String::new(),
            peer_port: 0,
            first_address: None,
            failed_attempts: Vec::new(),
            single_family: None,
            timer: Timer::None,
            draining: false,
            closing: false,
            read_eof: false,
            destroyed: false,
            shutdown_due: false,
            last_pending: 0,
            last_peer: 0,
            last_own: 0,
            said_goodbye: false,
            said_farewell: false,
            leaving: Default::default(),
            idle: Default::default(),
            goaway_last: u32::MAX,
            allow_http1: false,
            settings: Http2SettingsState::default(),
            preface_done: true,
            core_settings_acked: core_acked,
            owed_settings_acks: owed,
            opening: Vec::new(),
            goaway_opaque: Vec::new(),
            peer_settings: None,
            pending_controls: Vec::new(),
            traffic: [0; 2],
            budget: PeerBudget::default(),
            acks: Default::default(),
            window: Default::default(),
            broken: None,
            file_reads: Default::default(),
        }
    }

    /// A refused client connect errors the session with `net`'s `Error` for the
    /// same failure, naming the peer, and cancels each request still queued for
    /// the transport with that message as the cause.
    #[test]
    fn a_refused_connect_errors_the_session_with_the_socket_error() {
        use crate::server::http2_server::{H2_PENDING_EVENTS, Http2PendingEvent};
        let session =
            perry_ffi::register_handle(crate::server::http2_server::test_client_session(0));
        let id = perry_ffi::reserve_handle_id();
        let mut connection = conn(0, false);
        connection.id = id;
        connection.connecting = true;
        connection.role = Role::Client;
        connection.session_handle = session;
        connection.peer_address = "127.0.0.1".to_string();
        connection.peer_port = 9;
        insert(connection);
        stream::request(id.into(), i64::MAX - 15_400, Vec::new(), true);

        on_error(id, Some("ECONNREFUSED"), Some("connect"));

        let events = H2_PENDING_EVENTS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let cancel: Vec<&str> = events
            .iter()
            .filter_map(|(_, event)| match event {
                Http2PendingEvent::ClientStreamCancel {
                    stream_handle,
                    cause: Some(cause),
                } if *stream_handle == i64::MAX - 15_400 => Some(cause.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(cancel, vec!["connect ECONNREFUSED 127.0.0.1:9"]);
        let session_error: Vec<String> = events
            .iter()
            .filter_map(|(_, event)| match event {
                Http2PendingEvent::SessionSocketError {
                    session_handle,
                    syscall,
                    code,
                    target,
                } if *session_handle == session => Some(format!(
                    "{syscall} {code} {:?}",
                    target.as_ref().map(|t| (t.address.as_str(), t.port))
                )),
                _ => None,
            })
            .collect();
        assert_eq!(
            session_error,
            vec![r#"connect ECONNREFUSED Some(("127.0.0.1", 9))"#.to_string()]
        );
    }

    #[test]
    fn terminal_client_close_retires_ownership_after_early_codec_disposal() {
        for destroyed_early in [false, true] {
            let id = perry_ffi::reserve_handle_id();
            let mut connection = conn(0, false);
            connection.id = id;
            insert(connection);
            assert!(owns(id));
            if destroyed_early {
                with_owned(id, |connection| connection.destroyed = true);
                assert!(peek(id, |_| ()).is_none());
                assert!(owns(id));
            }
            on_closed(id, false);
            assert!(!owns(id));
            assert!(peek(id, |_| ()).is_none());
        }
    }

    fn frame(kind: u8, flags: u8, stream: u32, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        http2::encode_frame(kind, flags, stream, payload, &mut out).expect("encode");
        out
    }

    #[test]
    fn a_reset_budget_refills_each_second_up_to_its_burst() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut budget = crate::server::turnloop_h2::budget::ResetBudget::new(3, 2);
        let mut taken = |ms, n| (0..n).filter(|_| budget.take(at(ms))).count();
        assert_eq!(taken(0, 5), 3);
        assert_eq!(taken(900, 1), 0);
        assert_eq!(taken(1900, 5), 2);
        // The rest of that second counts for the next.
        assert_eq!(taken(2000, 5), 2);
        assert_eq!(taken(60_000, 9), 3);
    }

    /// The handshake's own acknowledgement belongs to the core. Eating it would
    /// leave `settings_awaiting_ack` set forever and the SETTINGS deadline
    /// would fail the connection ten seconds later, somewhere else entirely.
    #[test]
    fn the_cores_own_ack_is_never_stolen() {
        let mut c = conn(1, false);
        c.input = frame(4, 1, 0, &[]);
        assert!(prescan(&mut c) == Prescan::Pass);
        assert_eq!(c.input.len(), 9, "the ack must still be there for the core");
        assert_eq!(c.owed_settings_acks, 1, "and it must not have been counted");
    }

    /// Exactly as many acknowledgements are withheld as this module sent
    /// SETTINGS frames; the next one belongs to the core again.
    #[test]
    fn exactly_the_owed_acks_are_withheld() {
        let mut c = conn(2, true);
        let ack = frame(4, 1, 0, &[]);
        c.input.extend_from_slice(&ack);
        c.input.extend_from_slice(&ack);
        c.input.extend_from_slice(&ack);
        assert!(prescan(&mut c) == Prescan::Consumed);
        assert_eq!(c.owed_settings_acks, 1);
        assert!(prescan(&mut c) == Prescan::Consumed);
        assert_eq!(c.owed_settings_acks, 0);
        assert!(prescan(&mut c) == Prescan::Pass);
        assert_eq!(c.input.len(), 9, "the third ack is the core's");
    }

    /// Only a frame that the core answers with an acknowledgement counts for
    /// [`WaitingAcks`], and one it refuses does not.
    #[test]
    fn what_the_core_acknowledges_counts() {
        for (kind, len, counts) in [(6, 8, 1), (4, 0, 1), (6, 0, 0), (4, 5, 0), (8, 4, 0)] {
            let mut c = conn(0, true);
            assert!(start_core(&mut c));
            let mut input = http2::PREFACE.to_vec();
            input.extend(frame(4, 0, 0, &[]));
            input.extend(frame(kind, 0, 0, &[1; 8][..len]));
            let core = c.core.as_mut().expect("started");
            let mut acknowledged = 0;
            while let Ok(step) = core.receive(&input) {
                let used = step.consumed;
                let event = step.event.map(own_event);
                acknowledged += usize::from(event.as_ref().is_some_and(is_acknowledged));
                if used == 0 && event.is_none() {
                    break;
                }
                input.drain(..used);
            }
            assert_eq!(acknowledged, 1 + counts, "type {kind}, {len} bytes");
        }
    }

    /// A SETTINGS ack with a payload is a FRAME_SIZE_ERROR, and only the core
    /// can raise it. Swallowing the frame would turn a protocol violation into
    /// silence.
    #[test]
    fn a_malformed_ack_is_left_for_the_core() {
        let mut c = conn(1, true);
        c.input = frame(4, 1, 0, &[0; 6]);
        assert!(prescan(&mut c) == Prescan::Pass);
        assert_eq!(c.input.len(), 15);
        assert_eq!(c.owed_settings_acks, 1);
    }

    /// `session.remoteSettings` comes from the pre-scan, not from the core's
    /// `Event::Settings` (see the module docs' pre-scan note).
    #[test]
    fn peer_settings_values_are_captured() {
        let mut c = conn(0, true);
        let mut payload = Vec::new();
        for (id, value) in [(3u16, 7u32), (4, 1 << 20), (6, 9)] {
            payload.extend_from_slice(&id.to_be_bytes());
            payload.extend_from_slice(&value.to_be_bytes());
        }
        c.input = frame(4, 0, 0, &payload);
        assert!(prescan(&mut c) == Prescan::Pass);
        let seen = c.peer_settings.expect("captured");
        assert_eq!(seen.max_concurrent_streams, 7);
        assert_eq!(seen.initial_window_size, 1 << 20);
        assert_eq!(seen.max_header_list_size, 9);
        // An identifier the peer did not send stays at the protocol default.
        assert_eq!(seen.max_frame_size, 16_384);
        // And the frame is still there for the core, which has its own work to
        // do with these values.
        assert_eq!(c.input.len(), 9 + payload.len());
    }

    /// RFC 9113 §6.8's Additional Debug Data, which this module takes from the
    /// pre-scan rather than from `Event::Goaway`'s alpha.7 `debug` field.
    #[test]
    fn goaway_opaque_data_is_captured_and_cleared() {
        let mut c = conn(0, true);
        let mut payload = vec![0, 0, 0, 5, 0, 0, 0, 2];
        payload.extend_from_slice(b"why");
        c.input = frame(7, 0, 0, &payload);
        assert!(prescan(&mut c) == Prescan::Pass);
        assert_eq!(c.goaway_opaque, b"why");

        // A second GOAWAY with no debug data must not inherit the first's.
        let mut c2 = conn(0, true);
        c2.goaway_opaque = b"stale".to_vec();
        c2.input = frame(7, 0, 0, &[0, 0, 0, 5, 0, 0, 0, 2]);
        assert!(prescan(&mut c2) == Prescan::Pass);
        assert!(c2.goaway_opaque.is_empty());
    }

    /// Before the client preface has been consumed the buffer starts with
    /// `PRI * HTTP/2.0…`, which decodes as a frame header of some absurd kind.
    /// Reading it would be reading noise.
    #[test]
    fn nothing_is_peeked_before_the_preface() {
        let mut c = conn(4, true);
        c.preface_done = false;
        c.input = http2::PREFACE.to_vec();
        c.input.extend_from_slice(&frame(4, 1, 0, &[]));
        assert!(prescan(&mut c) == Prescan::Pass);
        assert_eq!(c.owed_settings_acks, 4);
        assert_eq!(c.input.len(), http2::PREFACE.len() + 9);
    }

    /// A partial frame is nobody's: the host must wait for the rest rather than
    /// act on a length it has not received.
    #[test]
    fn a_partial_frame_is_not_peeked() {
        let mut c = conn(1, true);
        let full = frame(4, 0, 0, &[0, 3, 0, 0, 0, 7]);
        c.input = full[..full.len() - 1].to_vec();
        assert!(prescan(&mut c) == Prescan::Pass);
        assert!(c.peer_settings.is_none());
    }
}

#[cfg(test)]
#[path = "backpressure_tests.rs"]
mod backpressure_tests;
