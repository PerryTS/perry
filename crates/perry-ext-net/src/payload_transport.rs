//! Socket and listener ownership for link-routed transports.
//!
//! Rust owns bytes, codec state and driver capabilities. Ordinary JS state
//! owns callbacks, the server edge, parser/codec objects and terminal caches.
//! No object address or JS value is retained in these Rust fields.

use perry_ffi::native_payload::{self as np, OwnerLink, PayloadFamily, PayloadMiss};
use perry_ffi::turnloop_net::{self as tl, TransportPayload};
use perry_ffi::{JsValue, ObjectHeader, TransientRootScope};
use std::collections::VecDeque;
use std::net::SocketAddr;

pub(crate) const SOCKET_CLASS_ID: u32 = perry_ffi::native_class_ids::NET_SOCKET;
pub(crate) const SERVER_CLASS_ID: u32 = perry_ffi::native_class_ids::NET_SERVER;

static SOCKET_VTABLE: perry_ffi::native_stream::PayloadVTable =
    perry_ffi::native_stream::payload_vtable::<SocketPayload>(None);
pub(crate) static SOCKET: PayloadFamily =
    PayloadFamily::new::<SocketPayload>(SOCKET_CLASS_ID, "Socket", true, &SOCKET_VTABLE)
        .with_constructor_length(1)
        .with_installer(super::payload_prototype::install_socket);
static SERVER_VTABLE: perry_ffi::native_stream::PayloadVTable =
    perry_ffi::native_stream::payload_vtable::<ServerPayload>(None);
pub(crate) static SERVER: PayloadFamily =
    PayloadFamily::new::<ServerPayload>(SERVER_CLASS_ID, "Server", true, &SERVER_VTABLE)
        .with_constructor_length(2)
        .with_installer(super::payload_prototype::install_server);

pub(crate) type SocketPayload = TransportPayload<SocketFields>;
pub(crate) type ServerPayload = TransportPayload<ServerFields>;

#[derive(Default)]
pub(crate) struct SocketFields {
    /// A TLSSocket wrapper owns its JS state; its parent Socket owns the
    /// physical transport. The parent itself is an ordinary JS state edge.
    pub tls_parent: bool,
    pub local: Option<SocketAddr>,
    pub peer: Option<SocketAddr>,
    pub host: String,
    pub port: u16,
    /// The addresses a hostname connect reports through `'lookup'`.
    pub wanted: super::payload_lookup::Wanted,
    /// The `setEncoding` Buffer tag, and the bytes its last chunk left over.
    pub encoding: Option<i32>,
    pub undecoded: Vec<u8>,
    /// The `setDefaultEncoding` Buffer tag.
    pub default_encoding: i32,
    pub timeout_ms: u64,
    /// The HTTP server runs its own limits on this socket's one timer, so
    /// activity only records its time here ([`super::native_transport::inactivity_due`]).
    pub shared_deadline: bool,
    /// The limit the timer is set for ([`super::native_transport::deadline_arm_at`]).
    /// `None` when that is not known: whoever moves the timer otherwise clears it.
    pub timer_at: Option<std::time::Instant>,
    pub active_at: Option<std::time::Instant>,
    /// The timeout was set since [`super::native_transport::forget_timeout_set`].
    pub timeout_set: bool,
    /// The bytes that waited to be sent when the timeout last ended.
    pub stuck_bytes: usize,
    pub tcp_async_id: u64,
    pub connect_async_id: u64,
    pub shutdown_async_id: u64,
    pub connecting: bool,
    /// The last `connect()` named a path.
    pub pipe: bool,
    pub opened: bool,
    pub read_ended: bool,
    pub read_end_emitted: bool,
    pub write_ended: bool,
    pub shutdown_done: bool,
    pub read_started: bool,
    /// The buffer reached the high-water mark and the transport read stopped.
    pub read_stopped: bool,
    pub paused: bool,
    pub flowing: Option<bool>,
    /// Coalesce resume requests until the scheduled nextTick runs.
    pub resume_scheduled: bool,
    pub need_drain: bool,
    /// The state holds the [`super::payload_provider::WRITE`] resource.
    pub write_resource: bool,
    pub bytes_read: u64,
    /// The bytes of the writes that completed.
    pub bytes_written: u64,
    /// The bytes that the transport took, which it may still have to send.
    pub submitted: u64,
    /// The program got data.
    pub did_read: bool,
    pub queued: usize,
    pub callback_seq: u64,
    pub cork_depth: u32,
    pub cork_bytes: Vec<u8>,
    pub cork_users: Vec<u64>,
    pub coalesced_users: VecDeque<(u64, Vec<u64>)>,
    pub extra_end_users: Vec<u64>,
    /// `end()` on a transport that cannot half-close (a pipe, FIFO or tty):
    /// the end user, completed once the writes ahead of it are acknowledged.
    pub drain_end: Option<u64>,
    pub read_buffer: VecDeque<u8>,
    pub raw_consumer: bool,
    pub raw_error: Option<String>,
    pub tls: Option<Box<TlsLayer>>,
    pub direct_tls: Option<DirectTls>,
    pub held_tls_writes: Vec<(Vec<u8>, u64)>,
    pub held_tls_end: Option<u64>,
    pub type_of_service: u8,
    /// `writableHighWaterMark`, `None` for the default.
    pub write_high_water: Option<usize>,
    /// The program asked for the address of the peer, which outlives the
    /// connection only then.
    pub peer_asked: bool,
    pub bun: bool,
    /// Explicit-close cleanup for a separately owned protocol payload.
    /// This is a static code pointer, never JS or a heap address. Its target
    /// may release the parser/codec payload but may not run JS or the driver.
    /// Drop of SocketFields does not invoke it: GC traces the ordinary edge.
    pub close_codec: Option<unsafe fn(f64)>,
}

/// The sans-I/O session and its byte accounting. The upgrade promise and
/// checkServerIdentity callback are fields of the owner's JS state.
pub(crate) struct TlsLayer {
    pub session: Box<dyn TlsSessionOps>,
    /// Runs the session after a socket event. Set by the install functions,
    /// so the plain socket paths reach the TLS driver only through a layer.
    pub drive: fn(f64, bool),
    pub servername: String,
    pub verify: bool,
    pub config: crate::TlsClientConfigData,
    pub cipher_written: u64,
    pub cipher_acked: u64,
    pub pending: VecDeque<TlsWrite>,
    pub pending_shutdown: Option<u64>,
    pub secure_emitted: bool,
    /// Data came with the end of the handshake and waits for the `secure`
    /// listeners. Their writes drive the layer too, and must not report the
    /// peer's end ahead of it.
    pub data_waits: bool,
    /// The client's `checkServerIdentity` step is running: nothing encrypted
    /// for the peer leaves until it accepted.
    pub verifying: bool,
    /// Ciphertext withheld while `verifying`; dropped with a refused peer.
    pub held: Vec<u8>,
    pub closing: bool,
    pub server: bool,
    /// When a server gives up on a client that is still handshaking. Its own
    /// clock: neither a received byte nor `socket.setTimeout` moves it.
    pub handshake_deadline: Option<std::time::Instant>,
    /// Holds what the client sends until the server's callbacks answered.
    pub asking: Option<SocketAsking>,
}
pub(crate) struct SocketAsking {
    pub state: Box<crate::Asking>,
    /// Takes the received bytes. Like `TlsLayer::drive`, set by the install
    /// function: only a TLS server links the reader of its callbacks' contexts.
    pub receive: fn(f64, OwnerLink, &[u8], bool),
}
/// The session operations the socket's TLS layer drives. Only the TLS install
/// functions create a session, so a program without TLS reaches none of them.
pub(crate) trait TlsSessionOps {
    fn retained_bytes(&self) -> usize;
    /// What `getSession()` gives out, kept for a connection with these terms.
    fn keep_session(&mut self, terms: crate::tls::sessions::Terms) -> Option<[u8; 32]>;
    fn receive(&mut self, ciphertext: &[u8]);
    fn write(&mut self, plaintext: &[u8]);
    fn close_notify(&mut self);
    /// The most plaintext of a record.
    fn set_max_fragment(&mut self, size: usize);
    fn close_sent(&self) -> bool;
    /// Whether a write is not encrypted yet.
    fn writes_wait(&self) -> bool;
    fn pump(&mut self) -> crate::turnloop_tls::Progress;
    fn take_output(&mut self) -> Vec<u8>;
    fn take_plaintext(&mut self) -> Vec<u8>;
    fn failure(&self) -> Option<&str>;
    /// The server's side of the connection.
    fn accepted(&self) -> Option<&std::sync::Arc<crate::Accepted>>;
    /// The callbacks of the server answered: the handshake can begin.
    fn start(&mut self) -> Result<(), String>;
    fn export_keying_material(
        &self,
        length: usize,
        label: &[u8],
        context: Option<&[u8]>,
    ) -> Result<Vec<u8>, perry_tls_session::exporter::ExportError>;
    fn other_host(&self) -> Option<crate::turnloop_tls::OtherHost>;
    fn handshake_facts(
        &self,
        servername: &str,
        verify: bool,
        data: Option<&crate::TlsClientConfigData>,
    ) -> crate::tls::HandshakeFacts;
}

/// `tls.connect` on a socket that is still connecting: the client session
/// begins once the transport connects. `begin` starts it (installs the client
/// session and replays the held writes); `tls.connect` sets it.
pub(crate) struct DirectTls {
    pub servername: String,
    pub verify: bool,
    pub config: crate::TlsClientConfigData,
    pub begin: fn(f64, DirectTls),
}

/// A TLS server's handshake configuration. It installs the server session on
/// each accepted socket, so a plain server reaches no TLS code.
pub(crate) trait TlsAcceptor {
    fn install(&self, socket: f64) -> Result<(), String>;
}

pub(crate) struct TlsWrite {
    pub user: u64,
    pub plain_len: usize,
    pub mark: Option<u64>,
}

#[derive(Default)]
pub(crate) struct ServerFields {
    #[cfg(any(unix, windows))]
    pub cluster: Option<perry_ffi::turnloop_net::ClusterRegistration>,
    pub local: Option<SocketAddr>,
    pub path: Option<String>,
    pub socket_file: Option<crate::listen_args::SocketFile>,
    pub async_id: u64,
    pub allow_half_open: bool,
    pub pause_on_connect: bool,
    pub listening: bool,
    /// The HTTPS delegate owns a sans-I/O configuration, never a JS value.
    pub tls_config: Option<std::sync::Arc<dyn TlsAcceptor>>,
}

impl SocketFields {
    fn retained_bytes(&self) -> usize {
        use std::mem::size_of;
        self.host.capacity()
            + self.undecoded.capacity()
            + self.cork_bytes.capacity()
            + self.cork_users.capacity() * size_of::<u64>()
            + self.coalesced_users.capacity() * size_of::<(u64, Vec<u64>)>()
            + self
                .coalesced_users
                .iter()
                .map(|(_, users)| users.capacity() * size_of::<u64>())
                .sum::<usize>()
            + self.extra_end_users.capacity() * size_of::<u64>()
            + self.read_buffer.capacity()
            + self.raw_error.as_ref().map_or(0, String::capacity)
            + self.direct_tls.as_ref().map_or(0, |direct| {
                direct.servername.capacity() + direct.config.retained_bytes()
            })
            + self.held_tls_writes.capacity() * size_of::<(Vec<u8>, u64)>()
            + self
                .held_tls_writes
                .iter()
                .map(|(bytes, _)| bytes.capacity())
                .sum::<usize>()
            + self.tls.as_ref().map_or(0, |tls| {
                size_of::<TlsLayer>()
                    + tls.session.retained_bytes()
                    + tls.servername.capacity()
                    + tls.config.retained_bytes()
                    + tls
                        .asking
                        .as_ref()
                        .map_or(0, |it| it.state.retained_bytes())
                    + tls.pending.capacity() * size_of::<TlsWrite>()
            })
    }
}

/// Temporary binding cleanup, never stored in a payload. Its caller roots
/// the owner until this guard drops. Native event callbacks catch JS throws
/// before returning here; release/reopen is checked again at cleanup.
pub(crate) struct AccountSocket(pub OwnerLink);
pub(crate) struct AccountServer(pub OwnerLink);
impl Drop for AccountServer {
    fn drop(&mut self) {
        unsafe {
            account_server(self.0);
        }
    }
}
impl Drop for AccountSocket {
    fn drop(&mut self) {
        unsafe {
            account_socket(self.0);
        }
    }
}

pub(crate) unsafe fn account_socket(link: OwnerLink) {
    unsafe {
        let Ok(payload) = socket_ptr(link) else {
            return;
        };
        account_socket_proven(&mut *payload, link);
    }
}
/// Restate retained bytes without repeating a live payload proof.
pub(crate) unsafe fn account_socket_proven(payload: &mut SocketPayload, link: OwnerLink) {
    unsafe {
        let fields = payload.ext.retained_bytes();
        let bytes = std::mem::size_of::<SocketPayload>()
            + fields
            + tl::link_retained_bytes(&mut payload.core, link);
        np::link_set_external_bytes(link, &SOCKET, bytes);
    }
}
pub(crate) unsafe fn account_server(link: OwnerLink) {
    unsafe {
        let Ok(payload) = server_ptr(link) else {
            return;
        };
        let fields = (*payload).ext.path.as_ref().map_or(0, String::capacity);
        #[cfg(any(unix, windows))]
        let fields = fields
            + (*payload)
                .ext
                .cluster
                .as_ref()
                .map_or(0, |token| token.retained_bytes);
        let core = std::ptr::addr_of_mut!((*payload).core);
        let bytes = std::mem::size_of::<ServerPayload>()
            + fields
            + tl::link_retained_bytes(&mut *core, link);
        np::link_set_external_bytes(link, &SERVER, bytes);
    }
}

unsafe extern "C" {
    fn js_event_emitter_subclass_init(owner: f64, options: f64) -> f64;
    fn js_object_set_field_by_name(
        object: *mut ObjectHeader,
        key: *const perry_ffi::StringHeader,
        value: f64,
    );
}

pub(crate) fn undefined() -> f64 {
    f64::from_bits(JsValue::UNDEFINED.bits())
}
pub(crate) fn boxed_addr(addr: i64) -> f64 {
    f64::from_bits(JsValue::from_object_ptr(addr as *mut u8).bits())
}
pub(crate) fn raw_owner(owner: f64) -> i64 {
    JsValue::from_bits(owner.to_bits()).as_pointer::<u8>() as i64
}

/// Allocate before any driver submission, so every token names this cell
/// from the first connect, resolve, accept-install or read onward.
pub(crate) fn alloc_socket(route: u8, fields: SocketFields) -> f64 {
    super::payload_io::register();
    let scope = TransientRootScope::enter();
    let bytes = std::mem::size_of::<SocketPayload>() + fields.retained_bytes();
    let owner = scope.root_nanbox(unsafe {
        np::alloc_in(
            &SOCKET,
            "net",
            SocketPayload::new(route, fields),
            bytes,
            &[],
        )
    });
    unsafe {
        js_event_emitter_subclass_init(owner.get(), undefined());
    }
    owner.get()
}
pub(crate) fn alloc_server(route: u8, fields: ServerFields) -> f64 {
    super::payload_io::register();
    let scope = TransientRootScope::enter();
    let bytes =
        std::mem::size_of::<ServerPayload>() + fields.path.as_ref().map_or(0, String::capacity);
    let owner = scope.root_nanbox(unsafe {
        np::alloc_in(
            &SERVER,
            "net",
            ServerPayload::new(route, fields),
            bytes,
            &[],
        )
    });
    unsafe {
        js_event_emitter_subclass_init(owner.get(), undefined());
    }
    owner.get()
}

/// Back a source subclass's actual receiver. No temporary native owner is
/// allocated or aliased, and attach preserves its class and prototype.
pub(crate) fn attach_socket(owner: f64, route: u8, fields: SocketFields) -> bool {
    super::payload_io::register();
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    // A subclass can be the family's first instance. Adopt and install the
    // canonical prototype before attaching its cell, just as alloc_in does.
    np::prototype(&SOCKET, "net");
    let bytes = std::mem::size_of::<SocketPayload>() + fields.retained_bytes();
    if !unsafe {
        np::attach_to_object(
            owner.get(),
            &SOCKET,
            SocketPayload::new(route, fields),
            bytes,
        )
    } {
        return false;
    }
    unsafe {
        js_event_emitter_subclass_init(owner.get(), undefined());
    }
    true
}
pub(crate) fn attach_server(owner: f64, route: u8, fields: ServerFields) -> bool {
    super::payload_io::register();
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    np::prototype(&SERVER, "net");
    let bytes =
        std::mem::size_of::<ServerPayload>() + fields.path.as_ref().map_or(0, String::capacity);
    if !unsafe {
        np::attach_to_object(
            owner.get(),
            &SERVER,
            ServerPayload::new(route, fields),
            bytes,
        )
    } {
        return false;
    }
    unsafe {
        js_event_emitter_subclass_init(owner.get(), undefined());
    }
    true
}

pub(crate) fn socket_link(owner: f64) -> Result<OwnerLink, PayloadMiss> {
    np::receiver_link(owner, &SOCKET)
}
pub(crate) fn server_link(owner: f64) -> Result<OwnerLink, PayloadMiss> {
    np::receiver_link(owner, &SERVER)
}

/// # Safety
/// A rooted owner or an outstanding driver ref keeps this checked cell alive.
/// End each projected borrow before JS, release or reopen.
pub(crate) unsafe fn socket_ptr(link: OwnerLink) -> Result<*mut SocketPayload, PayloadMiss> {
    unsafe { np::link_payload_ptr(link, &SOCKET) }
}
pub(crate) unsafe fn server_ptr(link: OwnerLink) -> Result<*mut ServerPayload, PayloadMiss> {
    unsafe { np::link_payload_ptr(link, &SERVER) }
}

pub(crate) fn own_get(owner: f64, key: &str) -> f64 {
    f64::from_bits(perry_ffi::object_field_by_name(JsValue::from_bits(owner.to_bits()), key).bits())
}
pub(crate) fn record_get(owner: f64, key: &str) -> f64 {
    f64::from_bits(perry_ffi::object_record_field(JsValue::from_bits(owner.to_bits()), key).bits())
}
pub(crate) fn own_set(owner: f64, key: &str, value: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let value = scope.root_nanbox(value);
    let key = scope.root_addr(perry_ffi::alloc_string(key).as_raw() as i64);
    unsafe {
        js_object_set_field_by_name(
            JsValue::from_bits(owner.get().to_bits()).as_pointer(),
            key.get() as *const perry_ffi::StringHeader,
            value.get(),
        );
    }
}

/// Set an opaque binding record. Existing data keys use the ordinary slot
/// barrier without allocating a key; only the record's birth adds keys.
pub(crate) fn record_set(record: f64, key: &str, value: f64) {
    if !unsafe {
        perry_ffi::object_record_set(
            JsValue::from_bits(record.to_bits()),
            key,
            JsValue::from_bits(value.to_bits()),
        )
    } {
        own_set(record, key, value);
    }
}

/// The fields a kind of record is born with: one added later costs a layout of
/// its own and a generic store.
pub(crate) struct RecordShape {
    /// In groups, so that a caller can name one of them.
    keys: &'static [&'static [&'static str]],
    packed: std::sync::OnceLock<(Vec<u8>, u32)>,
}

impl RecordShape {
    pub(crate) const fn new(keys: &'static [&'static [&'static str]]) -> Self {
        Self {
            keys,
            packed: std::sync::OnceLock::new(),
        }
    }

    /// A record of this shape, each field `undefined`. The caller roots it.
    pub(crate) fn birth(&self) -> f64 {
        let (packed, id) = self
            .packed
            .get_or_init(|| perry_ffi::build_object_shape(&self.keys.concat()));
        // SAFETY: the packed names live as long as the shape.
        boxed_addr(unsafe {
            perry_ffi::js_object_alloc_with_shape(
                *id,
                self.keys.iter().map(|keys| keys.len()).sum::<usize>() as u32,
                packed.as_ptr(),
                packed.len() as u32,
            )
        } as i64)
    }
}

/// JS state follows the owner through moving collections and survives release.
/// Callers root the result before any later allocation.
pub(crate) unsafe fn socket_state(link: OwnerLink, create: bool) -> f64 {
    unsafe { np::link_js_state(link, &SOCKET, create) }
}
pub(crate) unsafe fn server_state(link: OwnerLink, create: bool) -> f64 {
    unsafe { np::link_js_state(link, &SERVER, create) }
}

/// Disjoint projection of the opaque core. No borrow of SocketFields remains
/// alive while the driver runs or a completion reaches a binding sink.
pub(crate) unsafe fn socket_core(link: OwnerLink) -> Result<*mut tl::TransportCore, PayloadMiss> {
    unsafe { Ok(std::ptr::addr_of_mut!((*socket_ptr(link)?).core)) }
}
pub(crate) unsafe fn server_core(link: OwnerLink) -> Result<*mut tl::TransportCore, PayloadMiss> {
    unsafe { Ok(std::ptr::addr_of_mut!((*server_ptr(link)?).core)) }
}

pub(crate) unsafe fn reopen_socket(link: OwnerLink, route: u8) -> Result<(), np::AttachMiss> {
    unsafe {
        np::attach_link(
            link,
            &SOCKET,
            SocketPayload::new(route, SocketFields::default()),
            std::mem::size_of::<SocketPayload>(),
        )
    }
}
pub(crate) unsafe fn reopen_server(
    link: OwnerLink,
    route: u8,
    fields: ServerFields,
) -> Result<(), np::AttachMiss> {
    unsafe {
        let bytes =
            std::mem::size_of::<ServerPayload>() + fields.path.as_ref().map_or(0, String::capacity);
        np::attach_link(link, &SERVER, ServerPayload::new(route, fields), bytes)
    }
}

/// Route changes keep the same handle, multishot read and cell. The caller
/// owns the ordinary parser/codec edge and releases it after this store.
pub(crate) unsafe fn set_route(link: OwnerLink, route: u8) -> Result<(), tl::NetError> {
    unsafe {
        let core = socket_core(link).map_err(|_| tl::NetError {
            code: "EBADF".into(),
            syscall: "route".into(),
            errno: -9,
            no_loop: false,
        })?;
        tl::link_set_route(&mut *core, link, route)
    }
}

// Dropping any field above is memory-only. Driver close belongs to explicit
// methods; TransportCore::drop never dereferences a driver or a thread-local.
const _: () = assert!(std::mem::offset_of!(SocketPayload, core) == 0);
const _: () = assert!(std::mem::offset_of!(ServerPayload, core) == 0);
