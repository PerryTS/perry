//! Native bindings for the npm `ws` package — WebSocket client + server.
//!
//! # One codec, one transport, three hosts
//!
//! The protocol lives in [`codec`] and [`handshake`], which wrap
//! `turnloop_websocket`'s sans-I/O state machine and do no I/O at all.
//! [`turnloop_link`] drives it over a connection *someone else owns*, keyed by
//! that owner's handle id, with a per-link [`turnloop_link::Transport`] of
//! function pointers for the bytes. Three owners exist:
//!
//! * [`turnloop_io`] — this crate's own outbound client (`new WebSocket(url)`),
//!   a turnloop `tcp_connect` with a `perry_tls_session` layer for `wss://`.
//! * [`server`] — the standalone `WebSocketServer({ port })`, a
//!   `perry_http_server::Host` whose `on_upgrade` answers the `101`.
//! * `perry-ext-http` — an attached `WebSocketServer({ server })`, on the
//!   connection its own HTTP server already holds.
//!
//! There is no second transport. `tokio-tungstenite` went first (its
//! `WebSocketStream<S>` needed an owned `AsyncRead + AsyncWrite`, which is what
//! made a turnloop connection unservable), and with the protocol sans-I/O the
//! tokio stream driver behind it had nothing left to justify it: the client's
//! `TcpStream::connect`, the standalone server's `TcpListener` accept loop and
//! the per-connection `select!` task are `tcp_connect`, `accept_start` and the
//! completion sink. This crate declares no async runtime.
//!
//! Every agent that owns a turnloop loop — the main thread and each
//! `worker_threads` worker — is a complete WebSocket host: its clients and
//! servers live on its own loop, and the events they raise are queued under
//! that agent and delivered by that agent's own pump, on its own thread. An
//! agent with no loop says so: `new WebSocket(url)` rejects and
//! `new WebSocketServer({port})` raises `'error'` rather than silently doing
//! nothing.
//!
//! Architecture mirrors perry-stdlib's existing copy minus the iOS
//! `NSURLSessionWebSocketTask` delegation path (out of scope for an
//! in-tree port that doesn't depend on `perry-ui-ios`):
//!
//!   - Per-client: no task and no channel. Bytes arrive as completions on the
//!     agent's loop, go through the codec, and leave as `PendingWsEvent`s that
//!     `js_ws_process_pending` dispatches on that agent's own tick.
//!   - Per-server: one multishot `accept_start` inside `perry-http-server`,
//!     which decodes the upgrade request and hands it to [`server`]'s `Host`.
//!   - GC root scanner walks WS_CLIENT_LISTENERS + every
//!     WsServerHandle's listeners, marking every closure pointer
//!     so a malloc-triggered sweep can't free them between
//!     registration and dispatch (issue #35 pattern). Each owner records the
//!     agent whose heap allocated its slots, and a collection visits only
//!     the current agent's.
//!   - Teardown: the agent's retire hook (`retire_agent_state`) drops every
//!     row the agent owns — events, the listening count, connections,
//!     listeners, parent links, protocol state, handles — without queueing or
//!     running anything.
//!
#![deny(unsafe_op_in_unsafe_fn)]
pub mod codec;
mod connect;
mod dispatch;
pub mod handshake;
/// SIMD-widened WebSocket frame (un)masking (RFC 6455 §5.3). See
/// [`mask::apply_mask`] / [`mask::apply_mask_from`]. The hot tungstenite
/// read/write path masks internally with its own `u32`-blocked routine
/// (private, no injection seam), so this module is the masker for any
/// frame bytes perry handles itself — kept byte-identical to the scalar
/// reference and validated by a property test.
pub mod mask;
mod server;
pub use server::*;
mod host_upgrade;
pub mod native_socket;
mod raw_upgrade;
pub use raw_upgrade::register_http_upgrade_reader;
mod turnloop_io;
pub mod turnloop_link;
mod web_socket;
pub use host_upgrade::{accept_http_upgrade, drive_http_upgraded, Refusal, HTTP_SERVER_TRANSPORT};

#[cfg(test)]
mod test_async_shims;
#[cfg(test)]
mod upgrade_tests;

use perry_ffi::{
    alloc_set, alloc_string, gc_register_mutable_root_scanner_named, get_handle_mut,
    iter_handles_of_mut, notify_main_thread, register_agent_event_pump, register_handle, set_add,
    set_delete, take_handle, GcRootVisitor, Handle, JsClosure, JsString, JsValue, RawClosureHeader,
    StringHeader, TransientRootScope,
};
use std::collections::HashMap;
use std::sync::Mutex;

use crate::codec::{Incoming, Message, WsError};

#[cfg(test)]
const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
const TAG_MASK: u64 = 0xFFFF_0000_0000_0000;
const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;

/// #6117 is no longer this crate's problem, and the call that used to be here
/// is gone rather than kept "just in case".
///
/// rustls panics resolving the *process-level* default `CryptoProvider` when
/// both `ring` and `aws-lc-rs` are feature-unified into one link, so this crate
/// used to install one before its first `wss://` handshake. `turnloop_tls`'s
/// `ClientOptions` names its provider explicitly (`turnloop_io::tls_config`),
/// so no default is ever resolved on this path and installing one would only
/// be a claim on a process-wide slot another binding may legitimately want.
unsafe fn read_str(ptr: *const StringHeader) -> Option<String> {
    unsafe {
        if ptr.is_null() {
            return None;
        }
        let h = JsString::from_raw(ptr as *mut StringHeader);
        perry_ffi::read_string(h).map(String::from)
    }
}

// ── Global state ──────────────────────────────────────────────────

struct WsClientHandle;

/// How a connection's bytes reach the wire.
///
/// `Turnloop` carries only the host's connection id, because the host owns the
/// connection and this crate owns the protocol state keyed by it. There is no
/// second transport: the variant that held a tokio task's command channel is
/// gone with the task.
enum WsTransport {
    /// A client whose handshake has not finished. `ws.send(...)` before
    /// `'open'` is queued here rather than dropped, which is what `ws` does
    /// with its own `_sender` queue; the queue is replayed by
    /// [`attach_turnloop_client`] the moment the connection is adopted.
    Connecting(Vec<WsCommand>),
    Turnloop(i64),
    /// The application's traced ownership edge for an attached connection.
    Socket {
        owner: f64,
        agent: u64,
    },
    Closed,
}

struct WsConnection {
    /// The agent whose loop the connection lives on: only that agent's loop is
    /// kept alive by it.
    agent: u64,
    transport: WsTransport,
    messages: Vec<WsPayload>,
    is_open: bool,
    /// #6117 — `close()` was called but the close handshake hasn't finished:
    /// `readyState` reports CLOSING (2).
    is_closing: bool,
    /// #6117 — the connection terminated (close event, IO error, or connect
    /// failure): `readyState` reports CLOSED (3). Distinguishes a dead entry
    /// from a pre-open one (CONNECTING, 0) — both have `is_open == false`.
    is_closed: bool,
    /// The connection's `close` event is queued: a later close is the same one.
    /// A global WebSocket stays OPEN until that event is dispatched, so the
    /// messages queued ahead of it are delivered.
    close_queued: bool,
    /// The subprotocol the server selected in its `101`.
    protocol: Option<String>,
    /// Payload bytes `send` has accepted that the socket has not written yet:
    /// the global WebSocket's `bufferedAmount`.
    buffered_amount: usize,
}

/// An application message on its way out.
#[derive(Clone, Debug)]
pub(crate) enum WsOutgoing {
    Text(String),
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Pong(Vec<u8>),
}

impl WsOutgoing {
    pub(crate) fn into_message(self) -> Message {
        match self {
            WsOutgoing::Text(text) => Message::text(text),
            WsOutgoing::Binary(bytes) => Message::binary(bytes),
            WsOutgoing::Ping(bytes) => Message::Ping(bytes.into()),
            WsOutgoing::Pong(bytes) => Message::Pong(bytes.into()),
        }
    }
}

/// An application message on its way in. Binary is kept as bytes rather than
/// lossily decoded: `String::from_utf8_lossy` replaced every non-UTF-8 byte
/// with U+FFFD, so a `ws` client could not receive a binary payload intact.
#[derive(Clone, Debug)]
pub(crate) enum WsPayload {
    Text(String),
    Binary(Vec<u8>),
}

enum WsCommand {
    Send(WsOutgoing),
    /// `ws.close(code, reason)` — start the closing handshake.
    Close(Option<u16>, String),
    /// `ws.terminate()` — drop the connection without one.
    Terminate,
}

struct WsClientListeners {
    /// The agent whose heap allocated these closures: only that agent's
    /// collections may visit the slots, and only that agent's teardown drops
    /// them.
    agent: u64,
    listeners: HashMap<String, Vec<i64>>,
    /// The global WebSocket instance this connection fires its events on.
    target: Option<web_socket::WebSocketTarget>,
}

impl WsClientListeners {
    /// An empty listener table owned by the calling agent.
    fn new() -> Self {
        Self {
            agent: perry_ffi::agent_post::current_agent(),
            listeners: HashMap::new(),
            target: None,
        }
    }
}

pub struct WsServerHandle {
    /// The agent that created the server: its listeners and `clients` Set live
    /// on that agent's heap, and its listening count is that agent's.
    pub owner_agent: u64,
    /// This server holds one count in `WS_ACTIVE_SERVERS` for `owner_agent`.
    /// Cleared when the count is released, so releasing is idempotent.
    pub counted: bool,
    /// Event name → list of closure pointers.
    pub listeners: HashMap<String, Vec<i64>>,
    pub port: u16,
    pub host: String,
    /// Tagged host receiver, rewritten by the owner agent's GC scanner.
    pub attached_server: Option<u64>,
    pub no_server: bool,
    pub is_listening: bool,
    pub client_ids: Vec<usize>,
    /// The persistent JavaScript `Set` exposed as `WebSocketServer.clients`.
    /// Stored as NaN-boxed bits so the mutable-root scanner can rewrite it
    /// when a moving collection evacuates the Set header.
    pub clients_bits: u64,
    /// The `perry-http-server` listener this server bound, once it has. `None`
    /// for a `noServer` / attached server, and for one whose bind failed.
    pub listener_id: Option<i64>,
}

enum PendingWsEvent {
    Connection(Handle, usize),
    Message(usize, WsPayload),
    /// `ws.on('ping' | 'pong', data)`. The codec answers a ping itself; these
    /// are the JS-visible notifications, which did not exist before — an
    /// inbound control frame used to hit a catch-all and vanish.
    Ping(usize, Vec<u8>),
    Pong(usize, Vec<u8>),
    Close(usize, u16, String),
    Error(usize, String),
    ServerError(Handle, String),
    Listening(Handle),
    /// `wss.close()` finished: fire `'close'`, then retire the handle.
    ServerClose(Handle),
    /// Issue #606 — fired when an outbound client connection succeeds
    /// so `client.on("open", cb)` callbacks fire. Without this, code that
    /// awaits `new Promise(r => client.on("open", () => r()))` hangs
    /// forever even though `is_open=true` was set.
    Open(usize),
}

static WS_CONNECTIONS: std::sync::LazyLock<Mutex<HashMap<usize, WsConnection>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
static WS_CLIENT_PARENT_SERVER: std::sync::LazyLock<Mutex<HashMap<usize, Handle>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
static WS_CLIENT_LISTENERS: std::sync::LazyLock<Mutex<HashMap<usize, WsClientListeners>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
static WS_PENDING_EVENTS: std::sync::LazyLock<
    Mutex<std::collections::VecDeque<(u64, PendingWsEvent)>>,
> = std::sync::LazyLock::new(|| Mutex::new(std::collections::VecDeque::new()));
/// The `'listening'` / `'open'` events `js_ws_process_pending` is delivering
/// right now, innermost last. A drain pops each event before running its
/// listeners, so without this a listener registered *inside* that event's
/// own callback would find it neither queued nor delivered and replay it.
static WS_DISPATCHING: Mutex<Vec<ReplayKey>> = Mutex::new(Vec::new());

/// Bound, listening servers per owning agent: a listening server keeps its
/// own agent's loop alive and no other's.
static WS_ACTIVE_SERVERS: Mutex<Vec<(u64, u32)>> = Mutex::new(Vec::new());

fn active_servers_add(agent: u64) {
    let mut servers = WS_ACTIVE_SERVERS.lock().unwrap();
    match servers.iter_mut().find(|(owner, _)| *owner == agent) {
        Some((_, count)) => *count += 1,
        None => servers.push((agent, 1)),
    }
}

fn active_servers_release(agent: u64) {
    let mut servers = WS_ACTIVE_SERVERS.lock().unwrap();
    if let Some(at) = servers.iter().position(|(owner, _)| *owner == agent) {
        servers[at].1 -= 1;
        if servers[at].1 == 0 {
            servers.swap_remove(at);
        }
    }
}

/// Release the server's listening count, once, to the agent that took it —
/// whichever thread or agent happens to be closing the server.
fn release_server_count(server: &mut WsServerHandle) {
    if std::mem::take(&mut server.counted) {
        active_servers_release(server.owner_agent);
    }
}

fn agent_has_active_servers(agent: u64) -> bool {
    WS_ACTIVE_SERVERS
        .lock()
        .unwrap()
        .iter()
        .any(|(owner, _)| *owner == agent)
}
static WS_RUNTIME_HOOKS_REGISTERED: std::sync::Once = std::sync::Once::new();

unsafe extern "C" {
    fn js_register_handle_property_dispatch_extension(
        f: unsafe extern "C" fn(i64, *const u8, usize, *mut f64) -> i32,
    );
}

/// Install the crate's runtime hooks once: event-pump and keepalive
/// contributors, the mutable-root scanner, and the handle-property dispatch
/// extension that answers dynamic reads on ws handles (#9324).
fn ensure_runtime_hooks_registered() {
    gc_register_mutable_root_scanner_named("perry-ext-ws", scan_ws_roots);
    WS_RUNTIME_HOOKS_REGISTERED.call_once(|| {
        perry_ffi::agent_post::register_retire_hook(retire_agent_state);
        register_agent_event_pump(js_ws_process_pending, js_ws_has_pending);
        unsafe {
            js_register_handle_property_dispatch_extension(js_ext_ws_handle_property_dispatch);
            dispatch::register_method_dispatch();
        };
        web_socket::register_ops();
    });
}

/// Agent teardown: drop every row this agent owns, from every per-agent table.
///
/// The retiring agent's heap is about to go away, so nothing left here could
/// legally be delivered or rooted. It purges, as `perry-ext-http`'s
/// `retire_client_roots` does, and never runs JS and never touches the dying
/// agent's driver (the runtime retires driver capabilities separately).
/// Closing is therefore a state change, not an event: no `'close'` is queued,
/// so no listener can run on another agent's pump.
extern "C" fn retire_agent_state(agent: u64) {
    // Servers first: their handles name the clients they parent.
    let mut servers = Vec::new();
    perry_ffi::iter_handle_ids_of::<WsServerHandle, _>(|id| servers.push(id));
    servers.retain(|id| {
        get_handle_mut::<WsServerHandle>(*id).is_some_and(|server| {
            if server.owner_agent != agent {
                return false;
            }
            release_server_count(server);
            true
        })
    });
    let mut gone: std::collections::HashSet<usize> = std::collections::HashSet::new();
    {
        let mut connections = WS_CONNECTIONS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        connections.retain(|ws_id, connection| {
            let ours = connection.agent == agent;
            if ours {
                gone.insert(*ws_id);
            }
            !ours
        });
    }
    {
        let mut listeners = WS_CLIENT_LISTENERS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        listeners.retain(|ws_id, client| {
            let ours = client.agent == agent;
            if ours {
                gone.insert(*ws_id);
            }
            !ours
        });
    }
    WS_CLIENT_PARENT_SERVER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|ws_id, server| !gone.contains(ws_id) && !servers.contains(server));
    WS_PENDING_EVENTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|(owner, _)| *owner != agent);
    WS_ACTIVE_SERVERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|(owner, _)| *owner != agent);
    turnloop_io::forget_clients(&gone);
    turnloop_link::forget_links(&gone);
    for ws_id in gone {
        let _ = take_handle::<WsClientHandle>(ws_id as Handle);
    }
    for server in servers {
        let _ = take_handle::<WsServerHandle>(server);
    }
}

/// Resolve `WebSocketServer.clients` for an UNTYPED receiver (#9324).
///
/// #9325/#9335 made `clients` a real `Set`, but only through the statically
/// typed lowering (`native_dispatch.rs` needs to know the receiver's class).
/// Every other read lands in the runtime's handle-property dispatcher, and
/// `perry-ext-ws` registered no property surface there at all — so an `any`
/// alias, a computed `wss[key]`, a helper taking the server as an untyped
/// parameter, and every compiled npm package (a published bundle carries no
/// types) all read `undefined`. `for (const ws of wss.clients)` over that
/// `undefined` threw `TypeError: is not iterable` from inside a `setInterval`
/// heartbeat — uncatchable by application code, so the process exited every
/// 30 seconds.
///
/// Also exposes native server/client method values. Unknown members and
/// unrelated handle types fall through to the primary dispatcher.
///
/// # Safety
/// FFI entry; `property_name_ptr` must be valid for `property_name_len` bytes,
/// and `out` must be writable when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_ws_handle_property_dispatch(
    handle: i64,
    property_name_ptr: *const u8,
    property_name_len: usize,
    out: *mut f64,
) -> i32 {
    unsafe { dispatch::property(handle, property_name_ptr, property_name_len, out) }
}

/// Visit the calling agent's ws roots, and only those: every slot below is a
/// heap address, so a collection on one agent must neither rewrite nor mark
/// another agent's. Each table records the agent whose thread allocated the
/// slot's value — the thread that registered the listener or created the
/// server, which is `current_agent()` at that call.
fn scan_ws_roots(visitor: &mut GcRootVisitor<'_>) {
    let current = perry_ffi::agent_post::current_agent();
    if let Ok(mut connections) = WS_CONNECTIONS.lock() {
        for connection in connections.values_mut() {
            if let WsTransport::Socket { owner, agent } = &mut connection.transport {
                if *agent == current {
                    visitor.visit_nanbox_f64_slot(owner);
                }
            }
        }
    }
    if let Ok(mut per_client) = WS_CLIENT_LISTENERS.lock() {
        for client in per_client.values_mut().filter(|c| c.agent == current) {
            if let Some(target) = client.target.as_mut() {
                visitor.visit_nanbox_f64_slot(&mut target.object);
            }
            for cb_vec in client.listeners.values_mut() {
                for cb in cb_vec.iter_mut() {
                    visitor.visit_i64_slot(cb);
                }
            }
        }
    }
    iter_handles_of_mut::<WsServerHandle, _>(|server| {
        if server.owner_agent != current {
            return;
        }
        visitor.visit_nanbox_u64_slot(&mut server.clients_bits);
        if let Some(host) = &mut server.attached_server {
            visitor.visit_nanbox_u64_slot(host);
        }
        for cb_vec in server.listeners.values_mut() {
            for cb in cb_vec.iter_mut() {
                visitor.visit_i64_slot(cb);
            }
        }
    });
}

/// An event a late-registered listener may be owed a replay of.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ReplayKey {
    Listening(Handle),
    Open(usize),
}

impl ReplayKey {
    fn of(event: &PendingWsEvent) -> Option<Self> {
        match event {
            PendingWsEvent::Listening(handle) => Some(Self::Listening(*handle)),
            PendingWsEvent::Open(ws_id) => Some(Self::Open(*ws_id)),
            _ => None,
        }
    }
}

/// Whether the event `key` names has not finished reaching its listeners:
/// still queued, or being delivered right now. Either way a listener
/// registered now needs no replay — a queued event will reach it, and Node
/// does not call a listener added during an emit for that emit.
fn replay_is_pending(key: ReplayKey) -> bool {
    WS_DISPATCHING.lock().unwrap().contains(&key)
        || WS_PENDING_EVENTS.lock().unwrap().iter().any(|(owner, ev)| {
            *owner == perry_ffi::agent_post::current_agent() && ReplayKey::of(ev) == Some(key)
        })
}

/// Marks one event as being delivered for the life of the guard.
struct Dispatching(Option<ReplayKey>);

impl Dispatching {
    fn enter(event: &PendingWsEvent) -> Self {
        let key = ReplayKey::of(event);
        if let Some(key) = key {
            WS_DISPATCHING.lock().unwrap().push(key);
        }
        Self(key)
    }
}

impl Drop for Dispatching {
    fn drop(&mut self) {
        if let Some(key) = self.0 {
            let mut dispatching = WS_DISPATCHING.lock().unwrap();
            if let Some(at) = dispatching.iter().rposition(|k| *k == key) {
                dispatching.remove(at);
            }
        }
    }
}

fn push_ws_event(ev: PendingWsEvent) {
    // Loop completions belong to the heap of the agent that queued them.
    // Another worker pumping the shared queue must not run these callbacks.
    WS_PENDING_EVENTS
        .lock()
        .unwrap()
        .push_back((perry_ffi::agent_post::current_agent(), ev));
    notify_main_thread();
}

/// `ws`'s error `code` for a protocol failure, as `turnloop_websocket` names it.
pub(crate) fn codec_error_message(error: &WsError) -> String {
    format!("{}: {error}", turnloop_websocket::node_error_code(error))
}

/// Queue a decoded message for the main-thread pump.
///
/// Both transports funnel through here so they cannot disagree about ordering,
/// about the pre-listener backlog, or about which events exist.
///
/// **This never runs JS.** The turnloop transport calls it from inside the
/// host's completion dispatch, where running JS would reorder the event loop;
/// the tokio transport calls it from a task. Delivery is `js_ws_process_pending`'s
/// job either way.
pub(crate) fn emit_incoming(ws_id: usize, event: Incoming) {
    match event {
        Incoming::Text(text) => queue_payload(ws_id, WsPayload::Text(text)),
        Incoming::Binary(bytes) => queue_payload(ws_id, WsPayload::Binary(bytes)),
        Incoming::Ping(bytes) => push_ws_event(PendingWsEvent::Ping(ws_id, bytes)),
        Incoming::Pong(bytes) => push_ws_event(PendingWsEvent::Pong(ws_id, bytes)),
        // The close event is raised by `connection_closed` once the transport
        // has finished with the connection, so a listener never sees `'close'`
        // before the answering frame has been written.
        Incoming::Close(_) => {}
    }
}

/// A message is queued as a pending event only once a listener exists; before
/// that it is parked on the connection so the registration site can replay it.
/// That race is real — the transport starts reading the moment the handshake
/// completes, and `wss.on('connection')` runs a tick later.
fn queue_payload(ws_id: usize, payload: WsPayload) {
    let client_has_listener = WS_CLIENT_LISTENERS
        .lock()
        .unwrap()
        .get(&ws_id)
        .map(|l| l.listeners.get("message").is_some_and(|v| !v.is_empty()))
        .unwrap_or(false);
    let server_has_listener = WS_CLIENT_PARENT_SERVER
        .lock()
        .unwrap()
        .get(&ws_id)
        .copied()
        .map(|sh| !listeners_on_server(sh, "message").is_empty())
        .unwrap_or(false);
    if client_has_listener || server_has_listener || web_socket::target_of(ws_id).is_some() {
        push_ws_event(PendingWsEvent::Message(ws_id, payload));
    } else if let Some(c) = WS_CONNECTIONS.lock().unwrap().get_mut(&ws_id) {
        c.messages.push(payload);
    }
}

/// The connection failed. Reported to JS as `ws.on('error')`.
pub(crate) fn connection_error(ws_id: usize, message: &str) {
    push_ws_event(PendingWsEvent::Error(ws_id, message.to_string()));
}

/// The connection is finished, with the status JS should see.
pub(crate) fn connection_closed(ws_id: usize, code: u16, reason: String) {
    let global = web_socket::target_of(ws_id).is_some();
    if let Some(c) = WS_CONNECTIONS.lock().unwrap().get_mut(&ws_id) {
        if c.is_closed || c.close_queued {
            // A close frame and then EOF is one close, not two.
            return;
        }
        c.close_queued = true;
        if !global {
            c.is_open = false;
            c.is_closed = true;
        }
        if matches!(c.transport, WsTransport::Socket { .. }) {
            c.transport = WsTransport::Closed;
        }
    } else {
        return;
    }
    push_ws_event(PendingWsEvent::Close(ws_id, code, reason));
}

/// Register a client whose bytes a turnloop host carries. No channel and no
/// task: `send`/`close` drive the codec inline and hand the bytes back.
pub(crate) fn register_turnloop_client(conn_id: i64) -> usize {
    let ws_id = allocate_client_id();
    // Nothing can have been queued against an id allocated one line ago.
    let _ = attach_turnloop_client(ws_id, conn_id);
    ws_id
}

/// Allocate the JS-visible id for a connection that has not been adopted yet.
///
/// Both openers hand the id out before the handshake finishes — the client so
/// `ws.on('open', …)` can be registered on a connecting socket, the server so a
/// frame pipelined behind the `101` has somewhere to route — so the id exists
/// in `CONNECTING` (readyState 0) for a while, with no connection behind it.
pub(crate) fn allocate_client_id() -> usize {
    ensure_runtime_hooks_registered();
    let ws_id = register_handle(WsClientHandle) as usize;
    WS_CONNECTIONS.lock().unwrap().insert(
        ws_id,
        WsConnection {
            agent: perry_ffi::agent_post::current_agent(),
            transport: WsTransport::Connecting(Vec::new()),
            messages: Vec::new(),
            is_open: false,
            is_closing: false,
            is_closed: false,
            close_queued: false,
            protocol: None,
            buffered_amount: 0,
        },
    );
    WS_CLIENT_LISTENERS
        .lock()
        .unwrap()
        .insert(ws_id, WsClientListeners::new());
    ws_id
}

/// An existing logical WS client retains its actual ordinary Socket edge.
/// This is application ownership, with no new connection lookup or alias.
fn attach_socket_client(ws_id: usize, socket: f64) {
    if let Some(connection) = WS_CONNECTIONS.lock().unwrap().get_mut(&ws_id) {
        connection.transport = WsTransport::Socket {
            owner: socket,
            agent: perry_ffi::agent_post::current_agent(),
        };
        connection.is_open = true;
    }
}

/// Bind an allocated id to the connection that now carries it.
///
/// Returns whatever `ws.send`/`ws.close` queued while it was connecting, for
/// the caller to replay once the protocol link exists.
/// `None` when the connection was abandoned while it was connecting (or is
/// already gone): the caller drops the transport instead of adopting it.
pub(crate) fn attach_turnloop_client(ws_id: usize, conn_id: i64) -> Option<Vec<WsCommand>> {
    let mut map = WS_CONNECTIONS.lock().unwrap();
    let connection = map.get_mut(&ws_id)?;
    if matches!(connection.transport, WsTransport::Closed) {
        return None;
    }
    let queued = match std::mem::replace(&mut connection.transport, WsTransport::Turnloop(conn_id))
    {
        WsTransport::Connecting(queued) => queued,
        WsTransport::Turnloop(_) | WsTransport::Socket { .. } | WsTransport::Closed => Vec::new(),
    };
    connection.is_open = true;
    Some(queued)
}

/// Abandon a connection that is still connecting, so its handshake is never
/// adopted. `false` when it is not connecting.
pub(crate) fn abandon_connecting(ws_id: usize) -> bool {
    {
        let mut map = WS_CONNECTIONS.lock().unwrap();
        let Some(c) = map.get_mut(&ws_id) else {
            return false;
        };
        if c.is_closed || !matches!(c.transport, WsTransport::Connecting(_)) {
            return false;
        }
        c.transport = WsTransport::Closed;
        c.is_closing = true;
        c.close_queued = true;
    }
    true
}

/// Apply one command that was queued before the connection opened.
pub(crate) fn replay_command(conn_id: i64, command: WsCommand) {
    match command {
        WsCommand::Send(outgoing) => {
            turnloop_link::send(conn_id, outgoing);
        }
        WsCommand::Close(code, reason) => {
            turnloop_link::close(conn_id, code, &reason);
        }
        WsCommand::Terminate => {
            turnloop_link::terminate(conn_id);
        }
    }
}

/// The connection is up: `ws.on('open')`.
pub(crate) fn connection_opened(ws_id: usize) {
    push_ws_event(PendingWsEvent::Open(ws_id));
}

/// The connection never opened. `ws` raises `'error'` on a failed connect and
/// `readyState` reports CLOSED (3) rather than CONNECTING (0) afterwards.
pub(crate) fn connection_failed(ws_id: usize, message: &str) {
    match WS_CONNECTIONS.lock().unwrap().get_mut(&ws_id) {
        // Abandoned while connecting: `close()` already fired its error and
        // close events.
        Some(c) if matches!(c.transport, WsTransport::Closed) => return,
        Some(c) => {
            c.is_closed = true;
            c.is_open = false;
            c.close_queued = true;
        }
        // Nothing is left to deliver to.
        None => return,
    }
    push_ws_event(PendingWsEvent::Error(ws_id, message.to_string()));
    push_ws_event(PendingWsEvent::Close(
        ws_id,
        codec::CLOSE_ABNORMAL,
        String::new(),
    ));
}

/// `bytes` more payload is waiting to be written for `ws_id` (`grow`), or has
/// been written.
pub(crate) fn account_buffered(ws_id: usize, bytes: usize, grow: bool) {
    if let Some(c) = WS_CONNECTIONS.lock().unwrap().get_mut(&ws_id) {
        c.buffered_amount = if grow {
            c.buffered_amount + bytes
        } else {
            c.buffered_amount.saturating_sub(bytes)
        };
    }
}

/// The subprotocol the server selected for `ws_id`.
pub(crate) fn connection_protocol(ws_id: usize, protocol: Option<String>) {
    if let Some(c) = WS_CONNECTIONS.lock().unwrap().get_mut(&ws_id) {
        c.protocol = protocol;
    }
}

/// Route one command to the connection, or queue it if it is still connecting.
///
/// The connection borrow is released before the link is touched: `send`/`close`
/// re-enter this crate through `connection_error` / `connection_closed`, and
/// `std::sync::Mutex` is not reentrant.
fn command_on(ws_id: usize, command: WsCommand) {
    enum Target {
        Id(i64),
        Socket(f64),
    }
    let target = {
        let mut map = WS_CONNECTIONS.lock().unwrap();
        match map.get_mut(&ws_id) {
            Some(connection) => match &mut connection.transport {
                WsTransport::Connecting(queued) => {
                    queued.push(command);
                    return;
                }
                WsTransport::Turnloop(id) => Target::Id(*id),
                WsTransport::Socket { owner, agent }
                    if *agent == perry_ffi::agent_post::current_agent() =>
                {
                    Target::Socket(*owner)
                }
                WsTransport::Socket { .. } => return,
                WsTransport::Closed => return,
            },
            None => return,
        }
    };
    match target {
        Target::Id(id) => replay_command(id, command),
        Target::Socket(owner) => native_socket::command(owner, command),
    }
}

/// `ws.send(...)`.
fn send_on(ws_id: usize, outgoing: WsOutgoing) {
    command_on(ws_id, WsCommand::Send(outgoing));
}

/// `ws.close(code, reason)`.
fn close_on(ws_id: usize, code: Option<u16>, reason: &str) {
    // `readyState` is CLOSING (2) until the handshake finishes; the connection
    // is NOT closed yet, and a peer frame may still arrive.
    if let Some(c) = WS_CONNECTIONS.lock().unwrap().get_mut(&ws_id) {
        c.is_closing = true;
    }
    command_on(ws_id, WsCommand::Close(code, reason.to_string()));
}

/// `ws.terminate()` — no closing handshake.
fn terminate_on(ws_id: usize) {
    command_on(ws_id, WsCommand::Terminate);
}

#[inline]
fn client_js_value(ws_id: usize) -> JsValue {
    JsValue::from_handle(ws_id as u64)
}

/// Add a connection to a server's persistent JS-visible clients Set.
///
/// This runs only on the JS/main thread: either while handling
/// `handleUpgrade`, or while draining a queued standalone-server connection.
fn track_server_client(server_handle: Handle, ws_id: usize) {
    let clients_bits = if let Some(server) = get_handle_mut::<WsServerHandle>(server_handle) {
        if !server.client_ids.contains(&ws_id) {
            server.client_ids.push(ws_id);
        }
        server.clients_bits
    } else {
        return;
    };

    // Do not hold a handle-registry guard across a runtime collection point:
    // Set growth can notify the GC, whose ws scanner walks this same registry.
    let updated = set_add(JsValue::from_bits(clients_bits), client_js_value(ws_id));
    if !updated.is_undefined() && updated.bits() != clients_bits {
        if let Some(server) = get_handle_mut::<WsServerHandle>(server_handle) {
            server.clients_bits = updated.bits();
        }
    }
}

/// Remove a connection from its parent server and return that parent for
/// dispatching the server-level close event after the bookkeeping is current.
fn untrack_server_client(ws_id: usize) -> Option<Handle> {
    let parent = WS_CLIENT_PARENT_SERVER.lock().unwrap().remove(&ws_id);
    if let Some(server_handle) = parent {
        let clients_bits = get_handle_mut::<WsServerHandle>(server_handle).map(|server| {
            server.client_ids.retain(|client_id| *client_id != ws_id);
            server.clients_bits
        });
        if let Some(clients_bits) = clients_bits {
            // Keep runtime collection points outside the registry guard; see
            // the matching add path above.
            set_delete(JsValue::from_bits(clients_bits), client_js_value(ws_id));
        }
    }
    parent
}

// ── Client connect ────────────────────────────────────────────────

/// `new WebSocket(url)` — async constructor returning Promise<id>.
///
/// # Safety
/// `url_ptr` must be null or a Perry-runtime `StringHeader`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ws_connect(url_ptr: *const StringHeader) -> *mut perry_ffi::Promise {
    unsafe {
        ensure_runtime_hooks_registered();
        // The runtime's pinned, root-scanned promise handle (#9552) rather than a
        // bare `*mut Promise`: the connect settles from the completion sink, which
        // is a different turn from this call, and a raw pointer parked across it
        // is exactly the unrooted-cache shape `gc_runtime_root_holders.py` exists
        // to catch.
        let token = perry_ffi::JsNativeAsyncCompletion::new();
        let promise = token.promise();
        let Some(url) = read_str(url_ptr) else {
            token.reject_string("Invalid URL");
            return promise;
        };
        let ws_id = allocate_client_id();
        if let Err(message) = start_connect(ws_id, &url, Vec::new(), Some(token)) {
            // `start_connect` has already raised `'error'` on `ws_id`; the promise
            // is this entry point's own contract.
            let _ = message;
        }
        promise
    }
}

/// `js_ws_connect_start(url_nanboxed)` — sync alternative used by codegen sites
/// that don't expect a Promise return.
///
/// The id is allocated synchronously so the caller can register listeners
/// before the connect resolves; the connection is adopted into that id once it
/// completes.
#[unsafe(no_mangle)]
pub extern "C" fn js_ws_connect_start(url_nanboxed: f64) -> f64 {
    ensure_runtime_hooks_registered();
    let bits = url_nanboxed.to_bits();
    let string_tag = 0x7FFF_0000_0000_0000u64;
    let url = if (bits & TAG_MASK) == string_tag {
        let ptr = (bits & POINTER_MASK) as *const StringHeader;
        unsafe { read_str(ptr) }
    } else {
        None
    };
    let Some(url) = url else { return 0.0 };
    let ws_id = allocate_client_id();
    let _ = start_connect(ws_id, &url, Vec::new(), None);
    ws_id as f64
}

/// Parse the URL and submit the connect.
///
/// A failure here is reported the way a failed connect is — `'error'` on the
/// client id, and a rejection on the promise if there is one — rather than
/// thrown, because `new WebSocket('nonsense')` in `ws` yields an object that
/// errors, not a constructor that throws.
fn start_connect(
    ws_id: usize,
    url: &str,
    protocols: Vec<String>,
    token: Option<perry_ffi::JsNativeAsyncCompletion>,
) -> Result<(), String> {
    let refuse = |message: String, token: Option<perry_ffi::JsNativeAsyncCompletion>| {
        let text = format!("WebSocket connect error: {message}");
        connection_failed(ws_id, &text);
        if let Some(token) = token {
            token.reject_string(&text);
        }
        Err(message)
    };
    let target = match connect::parse(url) {
        Ok(target) => target,
        Err(message) => return refuse(message, token),
    };
    if !turnloop_io::available() {
        // The honest answer, not a silent no-op. This thread cannot own a
        // `turnloop::Loop` (a thread that does not run an agent's event loop)
        // and this crate has no second transport to fall back to since the
        // tokio one was deleted.
        return refuse(
            "no event loop on this thread: `ws` needs a turnloop agent".to_string(),
            token,
        );
    }
    // Every failure inside `connect` settles both the event and the promise.
    turnloop_io::connect(ws_id, &target, protocols, Vec::new(), token).map(|_| ())
}

// ── Send / close (client) ─────────────────────────────────────────

/// A JS value as a string, for the places `ws` stringifies its argument.
fn js_string_of(value: JsValue) -> Option<String> {
    if value.is_any_string() {
        return value_string(value);
    }
    if value.is_number() {
        let n = value.to_number();
        return Some(if n.fract() == 0.0 && n.abs() < 1e21 {
            format!("{}", n as i64)
        } else {
            format!("{n}")
        });
    }
    if value.is_bool() {
        return Some(value.to_bool().to_string());
    }
    None
}

/// Read a `ws.send(data)` argument.
///
/// `ws` sends a string as a text frame and anything buffer-shaped as a binary
/// frame; everything else is stringified. Perry used to take only a
/// `StringHeader`, so a `Buffer` argument could not be sent at all.
pub(crate) fn outgoing_from_value(value: f64) -> Option<WsOutgoing> {
    let value = JsValue::from_bits(value.to_bits());
    if value.is_undefined() || value.is_null() {
        return None;
    }
    // A Buffer / TypedArray / ArrayBuffer resolves to its backing bytes; a
    // string does not, which is how the two cases are told apart.
    if !value.is_any_string() {
        if let Some(outgoing) = perry_ffi::bytes::no_gc(|scope| {
            perry_ffi::value_byte_slice(value, scope)
                .map(|bytes| WsOutgoing::Binary(bytes.to_vec()))
        }) {
            return Some(outgoing);
        }
    }
    js_string_of(value).map(WsOutgoing::Text)
}

/// `ws.send(data[, options])`.
///
/// `options.binary` overrides the framing `ws` would infer from the value —
/// `send(buffer, { binary: false })` is a TEXT frame carrying those bytes, and
/// `send(string, { binary: true })` is a binary one. Inferring from the value
/// alone gets the common case right and this one wrong, which is observable on
/// the wire as the opcode.
#[unsafe(no_mangle)]
pub extern "C" fn js_ws_send_value(handle: i64, value: f64, options: f64) {
    let Some(outgoing) = outgoing_from_value(value) else {
        return;
    };
    let outgoing = match binary_option(options) {
        Some(true) => WsOutgoing::Binary(match outgoing {
            WsOutgoing::Text(text) => text.into_bytes(),
            WsOutgoing::Binary(bytes) => bytes,
            other => return send_on(handle as usize, other),
        }),
        Some(false) => WsOutgoing::Text(match outgoing {
            WsOutgoing::Text(text) => text,
            // A forced-text frame must still carry the bytes it was given, and
            // it must be valid UTF-8 to be a legal text frame at all.
            WsOutgoing::Binary(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            other => return send_on(handle as usize, other),
        }),
        None => outgoing,
    };
    send_on(handle as usize, outgoing);
}

/// `options.binary`, when the caller passed an options object with one.
fn binary_option(options: f64) -> Option<bool> {
    let value = JsValue::from_bits(options.to_bits());
    if !value.is_pointer() {
        return None;
    }
    let key = alloc_string("binary");
    let field = unsafe { server::object_field_by_name(value, key.as_raw() as *const StringHeader) };
    if field.is_bool() {
        Some(field.to_bool())
    } else {
        None
    }
}

/// `ws.send(text)` — the string-typed entry point kept for call sites whose
/// argument codegen proved a string.
///
/// # Safety
/// `message_ptr` must be null or a Perry-runtime `StringHeader`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ws_send(handle: i64, message_ptr: *const StringHeader) {
    unsafe {
        let Some(msg) = read_str(message_ptr) else {
            return;
        };
        send_on(handle as usize, WsOutgoing::Text(msg));
    }
}

/// `ws.ping([data])`.
#[unsafe(no_mangle)]
pub extern "C" fn js_ws_ping(handle: i64, value: f64) {
    send_on(handle as usize, WsOutgoing::Ping(control_payload(value)));
}

/// `ws.pong([data])`.
#[unsafe(no_mangle)]
pub extern "C" fn js_ws_pong(handle: i64, value: f64) {
    send_on(handle as usize, WsOutgoing::Pong(control_payload(value)));
}

/// `ws.terminate()` — drop the connection with no closing handshake.
#[unsafe(no_mangle)]
pub extern "C" fn js_ws_terminate(handle: i64) {
    terminate_on(handle as usize);
}

fn control_payload(value: f64) -> Vec<u8> {
    match outgoing_from_value(value) {
        Some(WsOutgoing::Text(text)) => text.into_bytes(),
        Some(WsOutgoing::Binary(bytes)) => bytes,
        _ => Vec::new(),
    }
}

/// `ws.close()` / `wss.close()`.
#[unsafe(no_mangle)]
pub extern "C" fn js_ws_close(handle: i64) {
    js_ws_close_with(handle, undefined(), undefined())
}

/// `ws.close(code, reason)`.
///
/// Both arguments reach the wire now. They used to be dropped entirely — the
/// FFI took none and the frame was always `Close(None)` — so a peer could never
/// observe an application close code.
#[unsafe(no_mangle)]
pub extern "C" fn js_ws_close_with(handle: i64, code: f64, reason: f64) {
    if get_handle_mut::<WsServerHandle>(handle).is_some() {
        // `wss.close([cb])`. The first argument is a callback, not a close
        // code: a server has no close frame. It used to be dropped, so
        // `wss.close(() => …)` never ran and a program that awaited it hung.
        js_ws_server_close_with(handle, code);
        return;
    }
    let (code, reason) = close_args(code, reason);
    close_on(handle as usize, code, &reason);
}

/// `ws`'s own validation: a code must be 1000 or in 3000..=4999, and a reason
/// without a code is ignored rather than sent as 1005.
fn close_args(code: f64, reason: f64) -> (Option<u16>, String) {
    let code_value = JsValue::from_bits(code.to_bits());
    let code = Some(code_value)
        .filter(|v| v.is_number())
        .map(|v| v.to_number())
        .filter(|n| n.is_finite())
        .map(|n| n as i64)
        .filter(|n| *n == 1000 || (3000..=4999).contains(n))
        .map(|n| n as u16);
    let reason = if code.is_some() {
        js_string_of(JsValue::from_bits(reason.to_bits())).unwrap_or_default()
    } else {
        String::new()
    };
    (code, reason)
}

/// # Safety
// `js_ws_send_to_client_i64` / `js_ws_close_client_i64` /
// `js_ws_on_client_i64` are the Phase 4 receiver-method variants.
// Receivers from NATIVE_MODULE_TABLE dispatch arrive as raw i64
// (already unboxed via the POINTER_TAG mask), so these helpers
// take `i64` directly — same shape as `js_ws_send` / `js_ws_close`
// / `js_ws_on` but they exist as separate symbols so the codegen
// dispatch table can pin Client-class entries without colliding
// with the existing receiver-less / module-method-call entries.

/// Issue #577 Phase 4 — `wsId.send(msg)` on an upgrade-path Client.
///
/// # Safety
/// `message_ptr` must be null or a Perry-runtime `StringHeader`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ws_send_client_i64(handle: i64, message_ptr: *const StringHeader) {
    unsafe {
        let Some(msg) = read_str(message_ptr) else {
            return;
        };
        send_on(handle as usize, WsOutgoing::Text(msg));
    }
}

/// Issue #577 Phase 4 — `wsId.send(data)` on an upgrade-path Client, for any
/// value shape.
#[unsafe(no_mangle)]
pub extern "C" fn js_ws_send_value_client_i64(handle: i64, value: f64, options: f64) {
    js_ws_send_value(handle, value, options)
}

/// Issue #577 Phase 4 — `wsId.close([code, reason])` on an upgrade-path Client.
#[unsafe(no_mangle)]
pub extern "C" fn js_ws_close_client_i64(handle: i64) {
    close_on(handle as usize, None, "");
}

/// Issue #577 Phase 4 — `wsId.close(code, reason)` on an upgrade-path Client.
#[unsafe(no_mangle)]
pub extern "C" fn js_ws_close_with_client_i64(handle: i64, code: f64, reason: f64) {
    let (code, reason) = close_args(code, reason);
    close_on(handle as usize, code, &reason);
}

/// Issue #577 Phase 4 — `wsId.on(event, cb)` on an upgrade-path Client.
///
/// # Safety
/// `event_name_ptr` must be null or a Perry-runtime `StringHeader`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ws_on_client_i64(
    handle: i64,
    event_name_ptr: *const StringHeader,
    callback_ptr: i64,
) -> i64 {
    unsafe {
        ensure_runtime_hooks_registered();
        let Some(event_name) = read_str(event_name_ptr) else {
            return handle;
        };
        if callback_ptr == 0 {
            return handle;
        }
        let ws_id = handle as usize;
        {
            let mut g = WS_CLIENT_LISTENERS.lock().unwrap();
            let entry = g.entry(ws_id).or_insert_with(WsClientListeners::new);
            entry
                .listeners
                .entry(event_name.clone())
                .or_default()
                .push(callback_ptr);
        }
        // Issue #577 Phase 4 — drain any messages that arrived before this
        // listener was registered (race window: IO loop reads frames as
        // soon as the WS handshake completes, but TS-side
        // `wsId.on('message', cb)` only runs once the upgrade event
        // fires). Republish queued messages as PendingWsEvents so the
        // next `js_ws_process_pending` tick fires this freshly-registered
        // listener against them.
        if event_name == "message" {
            let queued: Vec<WsPayload> =
                if let Some(c) = WS_CONNECTIONS.lock().unwrap().get_mut(&ws_id) {
                    std::mem::take(&mut c.messages)
                } else {
                    Vec::new()
                };
            for msg in queued {
                push_ws_event(PendingWsEvent::Message(ws_id, msg));
            }
        }
        handle
    }
}

/// `message_ptr` must be null or a Perry-runtime `StringHeader`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ws_send_to_client(handle_f64: f64, message_ptr: *const StringHeader) {
    unsafe {
        let Some(msg) = read_str(message_ptr) else {
            return;
        };
        send_on(decode_client_id(handle_f64), WsOutgoing::Text(msg));
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_ws_close_client(handle_f64: f64) {
    close_on(decode_client_id(handle_f64), None, "");
}

// ── Accessors ─────────────────────────────────────────────────────

#[unsafe(no_mangle)]
pub extern "C" fn js_ws_is_open(handle: i64) -> f64 {
    let id = handle as usize;
    WS_CONNECTIONS
        .lock()
        .unwrap()
        .get(&id)
        .map(|c| if c.is_open { 1.0 } else { 0.0 })
        .unwrap_or(0.0)
}

/// #6117 — `ws.readyState` per npm-ws semantics: CONNECTING=0, OPEN=1,
/// CLOSING=2, CLOSED=3. An id with no map entry is CLOSED — either the
/// entry was cleaned up after close, or the promise-path connect failed
/// before an entry was ever created.
#[unsafe(no_mangle)]
pub extern "C" fn js_ws_ready_state(handle: i64) -> f64 {
    let id = handle as usize;
    match WS_CONNECTIONS.lock().unwrap().get(&id) {
        Some(c) if c.is_closed => 3.0,
        Some(c) if c.is_closing => 2.0,
        Some(c) if c.is_open => 1.0,
        Some(_) => 0.0,
        None => 3.0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_ws_message_count(handle: i64) -> f64 {
    let id = handle as usize;
    WS_CONNECTIONS
        .lock()
        .unwrap()
        .get(&id)
        .map(|c| c.messages.len() as f64)
        .unwrap_or(0.0)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_ws_receive(handle: i64) -> *mut StringHeader {
    let id = handle as usize;
    let mut g = WS_CONNECTIONS.lock().unwrap();
    if let Some(c) = g.get_mut(&id) {
        if !c.messages.is_empty() {
            let msg = c.messages.remove(0);
            return alloc_string(&payload_text(&msg)).as_raw();
        }
    }
    std::ptr::null_mut()
}

/// `js_ws_receive` / `js_ws_wait_for_message` are Perry-only string APIs that
/// predate binary support, so a binary payload is rendered lossily for them —
/// and only for them. Every `ws`-shaped path delivers a `Buffer`.
fn payload_text(payload: &WsPayload) -> String {
    match payload {
        WsPayload::Text(text) => text.clone(),
        WsPayload::Binary(bytes) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// `js_ws_wait_for_message(handle, timeout_ms)` — block up to
/// `timeout_ms` milliseconds for a buffered message; returns the
/// message string or null on timeout.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ws_wait_for_message(handle: i64, timeout_ms: f64) -> *mut StringHeader {
    let id = handle as usize;
    let timeout = std::time::Duration::from_millis(timeout_ms.max(0.0) as u64);
    let start = std::time::Instant::now();
    loop {
        if let Some(c) = WS_CONNECTIONS.lock().unwrap().get_mut(&id) {
            if !c.messages.is_empty() {
                let msg = c.messages.remove(0);
                return alloc_string(&payload_text(&msg)).as_raw();
            }
        }
        if start.elapsed() >= timeout {
            return std::ptr::null_mut();
        }
        // Unified single-thread model: the WS reader task only advances while the
        // main thread drives the runtime, so drive one bounded tick here (which
        // runs the reader and delivers messages) instead of `std::thread::sleep`,
        // which would block this thread and never let a message arrive.
        perry_ffi::run_pending(10);
    }
}

/// Helper: extract i64 handle from a NaN-boxed JsValue (server
/// handle as POINTER_TAG-tagged f64) OR a plain f64 number (client
/// ws_id). Used at JS-side dispatch points where the handle could be
/// either.
#[unsafe(no_mangle)]
pub extern "C" fn js_ws_handle_to_i64(val_f64: f64) -> i64 {
    let bits = val_f64.to_bits();
    if (bits & TAG_MASK) == perry_ffi::JsValue::from_handle(0).bits() {
        (bits & POINTER_MASK) as i64
    } else {
        val_f64 as i64
    }
}

/// Register an event listener. Routes to server-handle listeners or
/// per-client-id listeners based on which registry the handle is in.
///
/// # Safety
/// `event_name_ptr` must be null or a Perry-runtime `StringHeader`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ws_on(
    handle: i64,
    event_name_ptr: *const StringHeader,
    callback_ptr: i64,
) -> i64 {
    unsafe {
        ensure_runtime_hooks_registered();
        let Some(event_name) = read_str(event_name_ptr) else {
            return handle;
        };
        if callback_ptr == 0 {
            return handle;
        }
        // Client and server ids share the handle allocator, so routing is unambiguous.
        let ws_id = handle as usize;
        let is_client = WS_CONNECTIONS.lock().unwrap().contains_key(&ws_id);
        if !is_client {
            if let Some(server) = get_handle_mut::<WsServerHandle>(handle) {
                // If the server has already bound and its `Listening` event has
                // already been drained, re-emit it so a late-registered callback
                // fires on the next event-loop pump instead of never.
                //
                // Only once drained: the standalone server binds synchronously
                // and queues `Listening` in its constructor, so a listener
                // registered in the same tick is reached by that event, and a
                // replay on top of it fired every `'listening'` listener twice
                // (#11309).
                let already_listening = event_name == "listening"
                    && server.is_listening
                    && !replay_is_pending(ReplayKey::Listening(handle));
                server
                    .listeners
                    .entry(event_name)
                    .or_insert_with(Vec::new)
                    .push(callback_ptr);
                if already_listening {
                    push_ws_event(PendingWsEvent::Listening(handle));
                }
                return handle;
            }
        }
        // Issue #606: same race fix as listening — if the client has
        // already opened by the time the user registers an "open"
        // handler, re-emit the event so the late-registered callback
        // fires on the next pump tick.
        let already_open = event_name == "open"
            && WS_CONNECTIONS
                .lock()
                .unwrap()
                .get(&ws_id)
                .map(|c| c.is_open)
                .unwrap_or(false)
            && !replay_is_pending(ReplayKey::Open(ws_id));
        let replay_messages = event_name == "message";
        let mut g = WS_CLIENT_LISTENERS.lock().unwrap();
        let entry = g.entry(ws_id).or_insert_with(WsClientListeners::new);
        entry
            .listeners
            .entry(event_name)
            .or_default()
            .push(callback_ptr);
        drop(g);
        if already_open {
            push_ws_event(PendingWsEvent::Open(ws_id));
        }
        // Replay whatever arrived before this listener existed. `js_ws_on_client_i64`
        // has always done this; `js_ws_on` had not, which is the same race seen from
        // the other receiver convention and it is reachable now: on the turnloop
        // transport a frame pipelined behind the handshake is decoded inside the
        // sink, one pump tick BEFORE `wss.on('connection')` runs and registers this
        // listener.
        if replay_messages {
            let queued: Vec<WsPayload> =
                if let Some(c) = WS_CONNECTIONS.lock().unwrap().get_mut(&ws_id) {
                    std::mem::take(&mut c.messages)
                } else {
                    Vec::new()
                };
            for msg in queued {
                push_ws_event(PendingWsEvent::Message(ws_id, msg));
            }
        }
        handle
    }
}

// ── Server ────────────────────────────────────────────────────────

#[unsafe(no_mangle)]
pub extern "C" fn js_ws_server_close(handle: i64) {
    js_ws_server_close_with(handle, undefined())
}

/// `wss.close([cb])`.
///
/// The callback is registered as a `'close'` listener rather than stashed in
/// the pending queue, which is deliberate: `WsServerHandle::listeners` is
/// walked by `scan_ws_roots`, so the closure pointer is a rooted slot a moving
/// collection rewrites. A raw closure address parked in `WS_PENDING_EVENTS`
/// would be exactly the unrooted-cache shape `gc_runtime_root_holders.py`
/// exists to catch — and that queue's freedom from JS values is what lets it
/// have no scanner at all.
///
/// The handle is NOT taken here. It used to be, which destroyed the listener
/// map and the `clients` Set before anything could fire `'close'`; the drain
/// takes it after the listeners have run.
#[unsafe(no_mangle)]
pub extern "C" fn js_ws_server_close_with(handle: i64, callback: f64) {
    let callback_ptr = {
        let value = JsValue::from_bits(callback.to_bits());
        if value.is_pointer() {
            (value.bits() & POINTER_MASK) as i64
        } else {
            0
        }
    };
    // Scoped: `push_ws_event` notifies the main thread and the shutdown send
    // wakes the accept loop, and neither may run while a handle-registry
    // borrow is live (the same rule `track_server_client` follows).
    let shutdown = {
        let Some(server) = get_handle_mut::<WsServerHandle>(handle) else {
            return;
        };
        if callback_ptr != 0 {
            server
                .listeners
                .entry("close".to_string())
                .or_default()
                .push(callback_ptr);
        }
        server.is_listening = false;
        // The count goes back to the agent that took it, not to this caller.
        release_server_count(server);
        server.listener_id.take()
    };
    if let Some(listener_id) = shutdown {
        // Stop accepting. In-flight connections finish, which is what the
        // accept loop's `shutdown_rx` arm did — it broke out of `select!` and
        // left every spawned per-client task running.
        perry_http_server::close_listener(listener_id);
    }
    push_ws_event(PendingWsEvent::ServerClose(handle));
}

/// Adopt a connection whose WebSocket handshake a host crate has already
/// completed — `perry-ext-http`'s hyper upgrade path.
///
/// The host keeps the connection and supplies a [`turnloop_link::Transport`]
/// of function pointers for its bytes, exactly as `perry-ext-http`'s turnloop
/// server does; `conn_id` is whatever id that host keys its own state by, and
/// this crate only ever hands it back.
///
/// This replaces `register_upgraded_stream<S: AsyncRead + AsyncWrite>`, and the
/// difference is the whole of group E on this side. That signature was the
/// last thing in this crate that required an async runtime: it took an owned
/// tokio stream and spawned a task to drive it. The protocol never needed
/// either — it needs bytes in and bytes out — so the task moved to the one
/// crate that still has a runtime to spawn it on, and `perry-ext-ws` stopped
/// declaring tokio.
///
/// `leftover` is whatever arrived in the same read as the handshake: already
/// frame data, and dropping it loses the peer's first message.
///
/// Returns the assigned `ws_id`. The caller fires whatever `'connection'` /
/// `'upgrade'` listeners are appropriate; this does not push a
/// `PendingWsEvent::Connection`.
pub fn adopt_host_connection(
    conn_id: i64,
    transport: turnloop_link::Transport,
    leftover: &[u8],
) -> i64 {
    ensure_runtime_hooks_registered();
    turnloop_link::adopt_with(conn_id, transport, codec::Role::Server, leftover)
}

/// Validate an upgrade request and return the headers a `101` must carry, so a
/// host crate does not need a WebSocket library of its own to answer one.
///
/// `request_headers` is the request's header list, in any case. `protocols` is
/// the server's offered subprotocol list in preference order.
///
/// This replaces the hyper path's hand-rolled `derive_accept_key` + literal
/// header block, which validated *nothing*: it checked neither
/// `Sec-WebSocket-Version` nor `Upgrade: websocket`, and a missing
/// `Sec-WebSocket-Key` produced an empty accept value rather than a refusal.
///
/// (`turnloop_websocket` does not re-export `derive_accept_key`, so a host that
/// wants only the one header cannot get it; going through `accept` is better
/// anyway, because it is the validation too.)
pub fn accept_headers(
    method: &str,
    target: &str,
    request_headers: &[(String, String)],
    protocols: &[&str],
) -> Result<Vec<(String, String)>, String> {
    let head = turnloop_link::request_head(method, target, 1, request_headers);
    let (response, _) = turnloop_websocket::accept(&head, protocols).map_err(|e| e.to_string())?;
    Ok(response
        .headers
        .into_iter()
        .map(|h| (h.name, String::from_utf8_lossy(&h.value).into_owned()))
        .collect())
}

/// `wss.handleUpgrade(req, socket, head, cb)` completes a raw HTTP upgrade.
/// Legacy hosts may instead supply a connection whose 101 is already sent.
/// Track the client before invoking the callback; connection emission belongs
/// to the callback, as in ws. Pipelined head bytes use the normal event queue.
///
/// # Safety
/// `cb`, when non-zero, must be a valid NaN-boxed / raw closure pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ws_handle_upgrade(
    server_handle: i64,
    req_f64: f64,
    ws_id_f64: f64,
    head_f64: f64,
    cb: i64,
) {
    unsafe {
        ensure_runtime_hooks_registered();
        let scope = perry_ffi::TransientRootScope::enter();
        let cb = scope.root_addr((cb as u64 & POINTER_MASK) as i64);
        let req = scope.root_nanbox(req_f64);
        if get_handle_mut::<WsServerHandle>(server_handle).is_none() {
            return;
        }
        let ws_id = if perry_ext_net::native_transport::socket_link(ws_id_f64).is_ok() {
            let Some(id) = raw_upgrade::accept(req.get(), ws_id_f64, head_f64) else {
                return;
            };
            id
        } else {
            let id = decode_client_id(ws_id_f64);
            if !WS_CONNECTIONS.lock().unwrap().contains_key(&id) {
                return;
            }
            id
        };
        WS_CLIENT_PARENT_SERVER
            .lock()
            .unwrap()
            .insert(ws_id, server_handle);
        track_server_client(server_handle, ws_id);
        // ws delegates connection emission to the callback. Emitting again here
        // duplicates the usual `wss.emit("connection", ws, req)` idiom.
        if cb.get() != 0 {
            let closure = JsClosure::from_raw(cb.get() as *const RawClosureHeader);
            let _ = closure.call2(
                perry_ffi::JsThis::UNDEFINED,
                f64::from_bits(client_js_value(ws_id).bits()),
                req.get(),
            );
        }
    }
}

// ── Event-loop tick ───────────────────────────────────────────────

/// A `Buffer` holding these bytes, for the JS side of a binary frame.
fn buffer_value(bytes: &[u8]) -> f64 {
    let buffer = perry_ffi::alloc_buffer(bytes);
    f64::from_bits(perry_ffi::JsValue::from_object_ptr(buffer as usize as *mut u8).bits())
}

/// A message payload as JS sees it: a string for text, a `Buffer` for binary.
fn payload_value(payload: &WsPayload) -> f64 {
    match payload {
        WsPayload::Text(text) => {
            let s = alloc_string(text);
            f64::from_bits(JsValue::from_string_ptr(s.as_raw()).bits())
        }
        WsPayload::Binary(bytes) => buffer_value(bytes),
    }
}

/// Drain pending events and dispatch to user-registered listeners.
/// Called by perry-codegen's main-thread event-loop pump.
#[unsafe(no_mangle)]
pub extern "C" fn js_ws_process_pending() -> i32 {
    // One event at a time, and only the ones queued before this drain began:
    // an event a listener queues is delivered on the next tick, as it was when
    // the whole batch was taken at once. Popping singly is what keeps the rest
    // of the batch visible to `replay_is_pending` while each listener runs.
    let agent = perry_ffi::agent_post::current_agent();
    let batch = WS_PENDING_EVENTS
        .lock()
        .unwrap()
        .iter()
        .filter(|(owner, _)| *owner == agent)
        .count();
    if batch == 0 {
        return 0;
    }
    let mut fired = 0;
    for _ in 0..batch {
        let ev = {
            let mut pending = WS_PENDING_EVENTS.lock().unwrap();
            pending
                .iter()
                .position(|(owner, _)| *owner == agent)
                .and_then(|index| pending.remove(index))
        };
        let Some((_, ev)) = ev else {
            break;
        };
        let _dispatching = Dispatching::enter(&ev);
        if web_socket::deliver(&ev) {
            fired += 1;
            continue;
        }
        match ev {
            PendingWsEvent::Connection(server_handle, client_id) => {
                let scope = TransientRootScope::enter();
                let listeners = scope.root_addrs(&listeners_on_server(server_handle, "connection"));
                // Match `ws`: clients is current before the user-visible
                // `connection` callback fires.
                track_server_client(server_handle, client_id);
                let client = scope.root_nanbox(f64::from_bits(client_js_value(client_id).bits()));
                for cb in listeners {
                    if cb.get() != 0 {
                        let closure =
                            unsafe { JsClosure::from_raw(cb.get() as *const RawClosureHeader) };
                        // Use the same handle value as the clients Set and
                        // manual-upgrade callback, including dynamic dispatch.
                        let _ =
                            unsafe { closure.call1(perry_ffi::JsThis::UNDEFINED, client.get()) };
                        fired += 1;
                    }
                }
            }
            PendingWsEvent::Message(ws_id, payload) => {
                let scope = TransientRootScope::enter();
                let listeners = scope.root_addrs(&listeners_on_client(ws_id, "message"));
                let server_dispatch = if listeners.is_empty() {
                    WS_CLIENT_PARENT_SERVER
                        .lock()
                        .unwrap()
                        .get(&ws_id)
                        .copied()
                        .map(|handle| scope.root_addrs(&listeners_on_server(handle, "message")))
                } else {
                    None
                };
                // `ws` hands a text frame to JS as a string and a binary frame
                // as a Buffer, and passes `isBinary` as the second argument.
                // Perry used to deliver every frame as a string, with a binary
                // payload run through `String::from_utf8_lossy` — which is not
                // a representation choice but data loss: every non-UTF-8 byte
                // became U+FFFD and could not be recovered.
                let is_binary = matches!(payload, WsPayload::Binary(_));
                let message = scope.root_nanbox(payload_value(&payload));
                let binary_f64 = f64::from_bits(JsValue::from_bool(is_binary).bits());
                if !listeners.is_empty() {
                    for cb in listeners {
                        if cb.get() != 0 {
                            let closure =
                                unsafe { JsClosure::from_raw(cb.get() as *const RawClosureHeader) };
                            let _ = unsafe {
                                closure.call2(
                                    perry_ffi::JsThis::UNDEFINED,
                                    message.get(),
                                    binary_f64,
                                )
                            };
                            fired += 1;
                        }
                    }
                } else {
                    // #746 follow-up: server-level `wss.on('message',
                    // (ws, data) => ...)` parity with perry-stdlib::ws.
                    if let Some(listeners) = server_dispatch {
                        let client =
                            scope.root_nanbox(f64::from_bits(client_js_value(ws_id).bits()));
                        for cb in listeners {
                            if cb.get() != 0 {
                                let closure = unsafe {
                                    JsClosure::from_raw(cb.get() as *const RawClosureHeader)
                                };
                                let _ = unsafe {
                                    closure.call2(
                                        perry_ffi::JsThis::UNDEFINED,
                                        client.get(),
                                        message.get(),
                                    )
                                };
                                fired += 1;
                            }
                        }
                    }
                }
            }
            PendingWsEvent::Ping(ws_id, data) => {
                let scope = TransientRootScope::enter();
                let listeners = scope.root_addrs(&listeners_on_client(ws_id, "ping"));
                if !listeners.is_empty() {
                    let value = scope.root_nanbox(buffer_value(&data));
                    for cb in listeners {
                        if cb.get() != 0 {
                            let closure =
                                unsafe { JsClosure::from_raw(cb.get() as *const RawClosureHeader) };
                            let _ =
                                unsafe { closure.call1(perry_ffi::JsThis::UNDEFINED, value.get()) };
                            fired += 1;
                        }
                    }
                }
            }
            PendingWsEvent::Pong(ws_id, data) => {
                let scope = TransientRootScope::enter();
                let listeners = scope.root_addrs(&listeners_on_client(ws_id, "pong"));
                if !listeners.is_empty() {
                    let value = scope.root_nanbox(buffer_value(&data));
                    for cb in listeners {
                        if cb.get() != 0 {
                            let closure =
                                unsafe { JsClosure::from_raw(cb.get() as *const RawClosureHeader) };
                            let _ =
                                unsafe { closure.call1(perry_ffi::JsThis::UNDEFINED, value.get()) };
                            fired += 1;
                        }
                    }
                }
            }
            PendingWsEvent::Close(ws_id, code, reason) => {
                let scope = TransientRootScope::enter();
                // The upstream `ws` package installs its tracking listener
                // before handing the socket to user code, so user close
                // callbacks observe the client as already removed.
                let parent = untrack_server_client(ws_id);
                let listeners = scope.root_addrs(&listeners_on_client(ws_id, "close"));
                let server_listeners = if listeners.is_empty() {
                    parent.map(|handle| scope.root_addrs(&listeners_on_server(handle, "close")))
                } else {
                    None
                };
                if !listeners.is_empty() {
                    // `ws.on('close', (code, reason) => ...)`. Both arguments
                    // used to be `undefined`: the queue carried them and the
                    // drain destructured them into `_code`/`_reason` and called
                    // the listener with no arguments at all.
                    let code_f64 = f64::from_bits(JsValue::from_number(code as f64).bits());
                    let reason_string = alloc_string(&reason);
                    let reason_value = scope.root_nanbox(f64::from_bits(
                        JsValue::from_string_ptr(reason_string.as_raw()).bits(),
                    ));
                    for cb in listeners {
                        if cb.get() != 0 {
                            let closure =
                                unsafe { JsClosure::from_raw(cb.get() as *const RawClosureHeader) };
                            let _ = unsafe {
                                closure.call2(
                                    perry_ffi::JsThis::UNDEFINED,
                                    code_f64,
                                    reason_value.get(),
                                )
                            };
                            fired += 1;
                        }
                    }
                } else {
                    // #746 follow-up: server-level `wss.on('close',
                    // (ws) => ...)` parity with perry-stdlib::ws.
                    if let Some(listeners) = server_listeners {
                        let client =
                            scope.root_nanbox(f64::from_bits(client_js_value(ws_id).bits()));
                        for cb in listeners {
                            if cb.get() != 0 {
                                let closure = unsafe {
                                    JsClosure::from_raw(cb.get() as *const RawClosureHeader)
                                };
                                let _ = unsafe {
                                    closure.call1(perry_ffi::JsThis::UNDEFINED, client.get())
                                };
                                fired += 1;
                            }
                        }
                    }
                }
                WS_CONNECTIONS.lock().unwrap().remove(&ws_id);
                WS_CLIENT_LISTENERS.lock().unwrap().remove(&ws_id);
            }
            PendingWsEvent::Error(ws_id, err) => {
                let scope = TransientRootScope::enter();
                let listeners = scope.root_addrs(&listeners_on_client(ws_id, "error"));
                let s = alloc_string(&err);
                let error =
                    scope.root_nanbox(f64::from_bits(JsValue::from_string_ptr(s.as_raw()).bits()));
                for cb in listeners {
                    if cb.get() != 0 {
                        let closure =
                            unsafe { JsClosure::from_raw(cb.get() as *const RawClosureHeader) };
                        let _ = unsafe { closure.call1(perry_ffi::JsThis::UNDEFINED, error.get()) };
                        fired += 1;
                    }
                }
            }
            PendingWsEvent::ServerError(server_handle, err) => {
                let scope = TransientRootScope::enter();
                let listeners = scope.root_addrs(&listeners_on_server(server_handle, "error"));
                let s = alloc_string(&err);
                let error =
                    scope.root_nanbox(f64::from_bits(JsValue::from_string_ptr(s.as_raw()).bits()));
                for cb in listeners {
                    if cb.get() != 0 {
                        let closure =
                            unsafe { JsClosure::from_raw(cb.get() as *const RawClosureHeader) };
                        let _ = unsafe { closure.call1(perry_ffi::JsThis::UNDEFINED, error.get()) };
                        fired += 1;
                    }
                }
            }
            PendingWsEvent::Listening(server_handle) => {
                let scope = TransientRootScope::enter();
                let listeners = scope.root_addrs(&listeners_on_server(server_handle, "listening"));
                for cb in listeners {
                    if cb.get() != 0 {
                        let closure =
                            unsafe { JsClosure::from_raw(cb.get() as *const RawClosureHeader) };
                        let _ = unsafe { closure.call0(perry_ffi::JsThis::UNDEFINED) };
                        fired += 1;
                    }
                }
            }
            PendingWsEvent::ServerClose(server_handle) => {
                let scope = TransientRootScope::enter();
                let listeners = scope.root_addrs(&listeners_on_server(server_handle, "close"));
                for cb in listeners {
                    if cb.get() != 0 {
                        let closure =
                            unsafe { JsClosure::from_raw(cb.get() as *const RawClosureHeader) };
                        let _ = unsafe { closure.call0(perry_ffi::JsThis::UNDEFINED) };
                        fired += 1;
                    }
                }
                // Retire the handle only once its listeners have run.
                let _ = take_handle::<WsServerHandle>(server_handle);
            }
            PendingWsEvent::Open(ws_id) => {
                let scope = TransientRootScope::enter();
                let listeners = scope.root_addrs(&listeners_on_client(ws_id, "open"));
                for cb in listeners {
                    if cb.get() != 0 {
                        let closure =
                            unsafe { JsClosure::from_raw(cb.get() as *const RawClosureHeader) };
                        let _ = unsafe { closure.call0(perry_ffi::JsThis::UNDEFINED) };
                        fired += 1;
                    }
                }
            }
        }
    }
    fired
}

#[unsafe(no_mangle)]
pub extern "C" fn js_ws_has_pending() -> i32 {
    let agent = perry_ffi::agent_post::current_agent();
    if WS_PENDING_EVENTS
        .lock()
        .unwrap()
        .iter()
        .any(|(owner, _)| *owner == agent)
    {
        return 1;
    }
    if agent_has_active_servers(agent) {
        return 1;
    }
    let any_live = WS_CONNECTIONS
        .lock()
        .unwrap()
        .values()
        .any(|c| c.agent == agent && connection_is_live(c));
    if any_live {
        1
    } else {
        0
    }
}

/// Whether this connection should keep the event loop alive.
///
/// A CONNECTING client counts: its handshake is in flight and its `'open'` or
/// `'error'` has not been queued yet, so `is_open` alone would let the loop
/// exit out from under a `new WebSocket(url)`.
///
/// `!is_closed` is the other half, and it is not decoration. A connect that
/// FAILS leaves the transport `Connecting` — there was never a connection to
/// attach — so testing the transport alone reports the process live for ever
/// after one refused `new WebSocket(url)`.
fn connection_is_live(c: &WsConnection) -> bool {
    !c.is_closed && (c.is_open || matches!(c.transport, WsTransport::Connecting(_)))
}

fn listeners_on_client(ws_id: usize, event: &str) -> Vec<i64> {
    WS_CLIENT_LISTENERS
        .lock()
        .unwrap()
        .get(&ws_id)
        .and_then(|l| l.listeners.get(event).cloned())
        .unwrap_or_default()
}

fn listeners_on_server(handle: Handle, event: &str) -> Vec<i64> {
    perry_ffi::with_handle::<WsServerHandle, _, _>(handle, |s| {
        s.listeners.get(event).cloned().unwrap_or_default()
    })
    .unwrap_or_default()
}

#[cfg(test)]
mod agent_event_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod static_record_layout_tests {
    #[test]
    fn static_layout_binding_records_keep_all_declared_properties() {
        perry_ffi::initialize_runtime_fixture();
        let roots = perry_ffi::TransientRootScope::enter();
        let record =
            roots.root_addr(perry_ffi::runtime_layouts::RECORD_F37_0::alloc_record() as i64);
        for slot in 0..3 {
            assert_eq!(
                unsafe {
                    perry_ffi::js_object_get_field(
                        record.get() as *const perry_ffi::ObjectHeader,
                        slot,
                    )
                }
                .bits(),
                perry_ffi::JsValue::UNDEFINED.bits()
            );
        }
    }
}
